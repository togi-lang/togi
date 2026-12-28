use super::{
  BTreeMap,
  BTreeSet,
  Body,
  Checker,
  Db,
  DeclKey,
  EffectRow,
  Item,
  ItemId,
  MAX_DEPTH,
  ModuleItemTree,
  Package,
  Pattern,
  PatternId,
  SourceFile,
  Statement,
  Type,
  TypeData,
  item_signature,
  walk_expr,
  walk_statements,
};

/// The union of two rows (concrete effects and row variables,
/// duplicates collapsed), declaration order preserved.
pub(super) fn union_rows(a: &EffectRow, b: &EffectRow) -> EffectRow {
  let mut row = a.clone();
  for app in &b.effects {
    if !row.effects.contains(app) {
      row.effects.push(app.clone());
    }
  }
  for var in &b.vars {
    if !row.vars.contains(var) {
      row.vars.push(var.clone());
    }
  }
  row
}

/// The first pair of *different* effects sharing one name in `row`
/// (`(name, first declaration, clashing declaration)`), if any: such
/// a row cannot be an evidence object, which is keyed by effect name
/// (ADR-0007).
pub(super) fn effect_name_clash(row: &EffectRow) -> Option<(String, DeclKey, DeclKey)> {
  for (index, app) in row.effects.iter().enumerate() {
    if app.is_native() {
      continue;
    }
    if let Some(other) = row.effects[.. index]
      .iter()
      .find(|other| !other.is_native() && other.name == app.name && other.decl != app.decl)
    {
      return Some((app.name.clone(), other.decl.clone(), app.decl.clone()));
    }
  }
  None
}

/// Every function row embedded in `ty` (at any depth), outermost
/// first — for the effect-name-clash scan in [`Checker::run`].
pub(super) fn collect_function_rows(ty: &Type, out: &mut Vec<EffectRow>) {
  match ty.data() {
    TypeData::Function {
      params,
      ret,
      effects,
    } => {
      out.push(effects.clone());
      for param in params {
        collect_function_rows(param, out);
      }
      collect_function_rows(ret, out);
    },
    TypeData::Record { fields, .. } =>
      for (_, field_ty) in fields {
        collect_function_rows(field_ty, out);
      },
    TypeData::Tuple(elems) | TypeData::Union(elems) =>
      for elem in elems {
        collect_function_rows(elem, out);
      },
    TypeData::Array(elem) | TypeData::Set(elem) => {
      collect_function_rows(elem, out);
    },
    TypeData::Map(key, value) => {
      collect_function_rows(key, out);
      collect_function_rows(value, out);
    },
    TypeData::Promise(elem) => collect_function_rows(elem, out),
    TypeData::Nominal { args, .. } =>
      for arg in args {
        collect_function_rows(arg, out);
      },
    _ => {},
  }
}

/// Computes the shared performed row of a recursive SCC by fixpoint:
/// each member is checked directly (not through the `infer_body`
/// query, so no cycle forms) with the group's current rows as
/// overrides for intra-group calls, until the rows stop growing. A
/// member's declared row, when written, is part of its row.
pub(super) fn compute_scc_rows(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  members: &[ItemId],
) -> BTreeMap<ItemId, EffectRow> {
  let mut rows: BTreeMap<ItemId, EffectRow> = members
    .iter()
    .map(|member| {
      (
        *member,
        item_signature(db, package, file, *member)
          .effects
          .clone()
          .unwrap_or_default(),
      )
    })
    .collect();
  for _ in 0 ..= members.len() {
    let mut next = rows.clone();
    for member in members {
      let body = togi_hir::function_body(db, file, *member);
      let mut checker = Checker::new(db, package, file, *member, body);
      checker.scc_overrides = Some(rows.clone());
      let types = checker.run();
      let mut row = types.effect_row.unwrap_or_default();
      if let Some(declared) = &item_signature(db, package, file, *member).effects {
        row = union_rows(&row, declared);
      }
      next.insert(*member, row);
    }
    if next == rows {
      break;
    }
    rows = next;
  }
  rows
}

/// The strongly connected components of a module's name-reference graph
/// (functions and top-level `let`s, by item index): `(item index,
/// component id, is cyclic)`. Cyclic components — mutually recursive
/// functions, usually — cannot have their return types inferred from
/// bodies alone, so [`fn_return_type`] refuses to propagate through
/// them; the bodies report `togi/recursive-inference` instead.
///
/// Edges are name references not shadowed by a local binding, collected
/// by a scoped walk over body arenas (no inference runs here).
#[salsa::tracked(returns(clone))]
pub fn call_graph_sccs(db: &dyn Db, _package: Package, file: SourceFile) -> Vec<(u32, u32, bool)> {
  let tree = togi_hir::module_item_tree(db, file);
  // Nodes: body-bearing items, in item order.
  let nodes: Vec<ItemId> = tree
    .items
    .iter()
    .filter_map(|item| match item {
      Item::Function(_) | Item::TopLevel(_) | Item::ExportDefault(_) => Some(item.id()),
      _ => None,
    })
    .collect();
  let position: BTreeMap<usize, usize> = nodes
    .iter()
    .enumerate()
    .map(|(index, item)| (item.index(), index))
    .collect();
  let targets = name_targets(db, file, tree);
  let mut edges: Vec<BTreeSet<usize>> = Vec::new();
  for item_id in &nodes {
    let body = togi_hir::function_body(db, file, *item_id);
    let mut bound: BTreeSet<String> = body.params.iter().map(|param| param.name.clone()).collect();
    let mut item_edges: BTreeSet<usize> = BTreeSet::new();
    walk_statements(
      body,
      &body.statements,
      &mut bound,
      &targets,
      &mut item_edges,
      0,
    );
    if let Some(tail) = body.tail {
      walk_expr(body, tail, &bound, &targets, &mut item_edges, 0);
    }
    let mapped: BTreeSet<usize> = item_edges
      .iter()
      .filter_map(|index| position.get(index).copied())
      .collect();
    edges.push(mapped);
  }
  let edge_lists: Vec<Vec<usize>> = edges
    .iter()
    .map(|set| set.iter().copied().collect())
    .collect();
  let mut tarjan = Tarjan::new(edge_lists);
  tarjan.run();
  let mut result: Vec<(u32, u32, bool)> = Vec::new();
  for (pos, item) in nodes.iter().enumerate() {
    let component = &tarjan.components[usize::try_from(tarjan.component_of[pos]).unwrap_or(0)];
    let cyclic = component.len() > 1
      || component
        .first()
        .is_some_and(|&member| edges[member].contains(&member));
    result.push((
      u32::try_from(item.index()).unwrap_or(u32::MAX),
      tarjan.component_of[pos],
      cyclic,
    ));
  }
  result
}

/// Name targets for the call graph: functions by name, top-level
/// `let`s by bound name (first definition wins, as in resolution).
pub(super) fn name_targets(
  db: &dyn Db,
  file: SourceFile,
  tree: &ModuleItemTree,
) -> BTreeMap<String, usize> {
  let mut targets: BTreeMap<String, usize> = BTreeMap::new();
  for item in &tree.items {
    match item {
      Item::Function(fn_item) => {
        // Methods are referenced qualified (`Type::name`), never by
        // their plain name.
        let key = fn_item.receiver.as_ref().map_or_else(
          || fn_item.name.clone(),
          |receiver| format!("{}::{}", receiver.base_name(), fn_item.name),
        );
        targets.entry(key).or_insert_with(|| fn_item.id.index());
      },
      Item::TopLevel(_) | Item::ExportDefault(_) => {
        let body = togi_hir::function_body(db, file, item.id());
        for statement in &body.statements {
          if let Statement::Let { pattern, .. } = statement {
            for name in pattern_names(body, *pattern) {
              targets.entry(name).or_insert_with(|| item.id().index());
            }
          }
        }
      },
      _ => {},
    }
  }
  targets
}

/// Tarjan's strongly-connected-components algorithm (recursive;
/// modules are small), over node indices `0..count`.
pub(super) struct Tarjan {
  edges: Vec<Vec<usize>>,
  index: Vec<Option<u32>>,
  lowlink: Vec<u32>,
  on_stack: Vec<bool>,
  stack: Vec<usize>,
  next: u32,
  component_of: Vec<u32>,
  components: Vec<Vec<usize>>,
}

impl Tarjan {
  pub(super) fn new(edges: Vec<Vec<usize>>) -> Self {
    let count = edges.len();
    Self {
      edges,
      index: vec![None; count],
      lowlink: vec![0; count],
      on_stack: vec![false; count],
      stack: Vec::new(),
      next: 0,
      component_of: vec![0; count],
      components: Vec::new(),
    }
  }

  pub(super) fn run(&mut self) {
    for v in 0 .. self.edges.len() {
      if self.index[v].is_none() {
        self.strongconnect(v);
      }
    }
  }

  pub(super) fn strongconnect(&mut self, v: usize) {
    self.index[v] = Some(self.next);
    self.lowlink[v] = self.next;
    self.next += 1;
    self.stack.push(v);
    self.on_stack[v] = true;
    for &w in &self.edges[v].clone() {
      if self.index[w].is_none() {
        self.strongconnect(w);
        self.lowlink[v] = self.lowlink[v].min(self.lowlink[w]);
      } else if self.on_stack[w] {
        self.lowlink[v] = self.lowlink[v].min(self.index[w].unwrap_or(u32::MAX));
      }
    }
    if self.lowlink[v] == self.index[v].unwrap_or(u32::MAX) {
      let id = u32::try_from(self.components.len()).unwrap_or(u32::MAX);
      let mut component = Vec::new();
      while let Some(w) = self.stack.pop() {
        self.on_stack[w] = false;
        self.component_of[w] = id;
        component.push(w);
        if w == v {
          break;
        }
      }
      self.components.push(component);
    }
  }
}

/// The names a pattern binds.
pub(super) fn pattern_names(body: &Body, id: PatternId) -> Vec<String> {
  pub(super) fn collect(body: &Body, id: PatternId, out: &mut Vec<String>, depth: usize) {
    if depth > MAX_DEPTH {
      return;
    }
    let Some(pattern) = body.patterns.get(id.index()) else {
      return;
    };
    match pattern {
      Pattern::Bind { name, .. } | Pattern::Identifier { name, .. } => out.push(name.clone()),
      Pattern::Tuple(subs) | Pattern::Or(subs) =>
        for sub in subs {
          collect(body, *sub, out, depth + 1);
        },
      Pattern::Array(elems) =>
        for elem in elems {
          match elem {
            togi_hir::ArrayPatternElement::Pattern(sub) => collect(body, *sub, out, depth + 1),
            togi_hir::ArrayPatternElement::Rest(Some(sub)) => {
              collect(body, *sub, out, depth + 1);
            },
            togi_hir::ArrayPatternElement::Rest(None) => {},
          }
        },
      Pattern::Record { fields, .. } =>
        for field in fields {
          collect(body, field.pattern, out, depth + 1);
        },
      Pattern::PathVariant { fields, .. } =>
        for field in fields {
          collect(body, field.pattern, out, depth + 1);
        },
      Pattern::Range { start, end, .. } => {
        collect(body, *start, out, depth + 1);
        collect(body, *end, out, depth + 1);
      },
      Pattern::Wildcard | Pattern::Rest | Pattern::Literal(_) | Pattern::Unsupported { .. } => {},
    }
  }
  let mut names = Vec::new();
  collect(body, id, &mut names, 0);
  names
}

/// Records an edge for an unshadowed reference to a target name.
pub(super) fn note_reference(
  name: &str,
  bound: &BTreeSet<String>,
  targets: &BTreeMap<String, usize>,
  edges: &mut BTreeSet<usize>,
) {
  let _ = note_reference_found(name, bound, targets, edges);
}

/// Like [`note_reference`], reporting whether a target was found.
pub(super) fn note_reference_found(
  name: &str,
  bound: &BTreeSet<String>,
  targets: &BTreeMap<String, usize>,
  edges: &mut BTreeSet<usize>,
) -> bool {
  if bound.contains(name) {
    return false;
  }
  targets.get(name).is_some_and(|index| {
    edges.insert(*index);
    true
  })
}
