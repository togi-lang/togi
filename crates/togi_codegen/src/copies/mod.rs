//! ADR-0006 path copies: a pure per-body plan plus the one emission
//! helper that carries it out.
//!
//! The plan ([`compute_plan`]) is computed from a body before emission:
//! for every binding name it records the *written shape* — the field /
//! element paths written through that name anywhere in the body (every
//! index counts as "all elements"), plus the writes themselves with
//! their execution positions, so liveness can drop a copy no later
//! write can observe. Module-level bindings union the writes of every
//! body in the module ([`module_copies`]), because a top-level
//! `let mut` is written by later top-level statements.
//!
//! Emission ([`mod@emit`]) consults the plan at the places a value
//! enters or leaves a `mut` root and copies only along the planned
//! shape: `xs.slice()`, `{ ...x, a: x.a.slice() }`,
//! `xs.map(x => ({ ...x }))`. Nothing outside this module copies.

mod emit;
mod leaving;

use std::{
  collections::{BTreeMap, BTreeSet},
  rc::Rc,
};

pub use emit::CopyKind;
use togi_hir::{Body, Expr, ExprId, IfCondition, Statement};
use togi_types::RetentionSummary;

/// One step of a written path: a field/key, or any element.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
  /// `x.name`
  Field(String),
  /// `x[i]`, any element.
  Elem,
}

/// The container a write implies at a shape node, used when the
/// value's type carries no information (an unannotated parameter):
/// `push` implies an array, `set` a map, `add` a set, a field write a
/// record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
  Array,
  Map,
  Set,
  Record,
}

impl Hint {
  fn of_method(name: &str) -> Option<Self> {
    Some(match name {
      "push" | "pop" | "shift" | "unshift" | "splice" | "sort" | "reverse" | "fill"
      | "copyWithin" => Self::Array,
      "add" => Self::Set,
      "set" => Self::Map,
      _ => return None,
    })
  }
}

/// The written shape of one binding: which containers at or below each
/// written path are mutated in place, and to what depth.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrittenShape {
  /// The container here is mutated in place: a mutating method on it,
  /// or a slot stored into it.
  pub self_written: bool,
  /// Everything below here may be written (a `mut self` method call):
  /// copy the whole value along its type.
  pub deep: bool,
  /// The implied container kind, when the type is uninformed.
  pub hint: Option<Hint>,
  /// Written paths below here, by first step.
  pub children: BTreeMap<Step, Self>,
}

impl WrittenShape {
  /// Whether copying along this shape is a no-op.
  #[must_use]
  pub fn is_empty(&self) -> bool {
    !self.self_written && !self.deep && self.children.values().all(Self::is_empty)
  }

  /// The child shape for `step`, creating it.
  pub fn child_mut(&mut self, step: &Step) -> &mut Self {
    self.children.entry(step.clone()).or_default()
  }

  /// Records a slot store at `path` (non-empty): the container at the
  /// parent path is written. A store at the root itself is a rebind,
  /// which mutates no container and records nothing.
  pub fn record_slot(&mut self, path: &[Step]) {
    if path.is_empty() {
      return;
    }
    let mut node = self;
    for step in &path[.. path.len() - 1] {
      node = node.child_mut(step);
    }
    node.self_written = true;
    node.child_mut(&path[path.len() - 1]);
  }

  /// Records an in-place mutation of the container at `path`
  /// (`path.push(..)`, `path.set(..)`, …).
  pub fn record_mutating(&mut self, path: &[Step], hint: Option<Hint>) {
    let mut node = self;
    for step in path {
      node = node.child_mut(step);
    }
    node.self_written = true;
    if node.hint.is_none() {
      node.hint = hint;
    }
  }

  /// Records that everything at or below `path` may be written.
  pub fn record_deep(&mut self, path: &[Step]) {
    let mut node = self;
    for step in path {
      node = node.child_mut(step);
    }
    node.deep = true;
  }

  /// The shape below `path`: what a copy of the value at `path` must
  /// cover so later writes through it stay apart. Empty when `path`
  /// was never written through.
  #[must_use]
  pub fn below(&self, path: &[Step]) -> Self {
    let mut node = self.clone();
    for step in path {
      if node.deep {
        return Self {
          deep: true,
          ..Self::default()
        };
      }
      match node.children.get(step) {
        Some(child) => node = child.clone(),
        None => return Self::default(),
      }
    }
    node
  }

  /// Merges `other` into `self`.
  pub fn union(&mut self, other: &Self) {
    self.self_written |= other.self_written;
    self.deep = self.deep || other.deep;
    if self.hint.is_none() {
      self.hint = other.hint;
    }
    for (step, child) in &other.children {
      self.child_mut(step).union(child);
    }
  }

  /// Places `sub` at `path` (a retention result place or a leaving
  /// path), unioning with whatever is already there.
  pub fn place(&mut self, path: &[Step], sub: &Self) {
    if path.is_empty() {
      self.union(sub);
      return;
    }
    self.child_mut(&path[0]).place(&path[1 ..], sub);
  }

  /// Whether any child shape is non-empty.
  #[must_use]
  pub fn has_children(&self) -> bool {
    self.children.values().any(|child| !child.is_empty())
  }
}

/// One recorded write through a binding, for liveness: the container
/// path it mutates (the parent of a slot store, or the receiver of a
/// mutating method), its execution position, and the loops enclosing
/// it.
#[derive(Debug, Clone)]
pub struct WriteRec {
  pub root: String,
  pub container: Vec<Step>,
  pub pos: usize,
  pub loops: Vec<u32>,
}

/// The copy plan of one body.
#[derive(Debug, Clone, Default)]
pub struct BodyPlan {
  /// Written shapes by binding name.
  pub shapes: BTreeMap<String, WrittenShape>,
  /// Every write through a binding, in execution order.
  pub writes: Vec<WriteRec>,
  /// Execution-order position of each expression, by arena index.
  pub order: BTreeMap<u32, usize>,
  /// The loop-body blocks enclosing each expression, by arena index.
  pub loops_of: BTreeMap<u32, Vec<u32>>,
  /// This body's position among the module's items, when it is a
  /// top-level body (module writes in later items are "later").
  pub item_index: Option<usize>,
  /// What the whole module writes, for liveness across top-level
  /// statements and into functions.
  pub module: Rc<ModuleCopies>,
  /// The expressions whose value a function, closure or `handle`
  /// returns, by arena index (see [`result_leaves`]).
  pub results: BTreeSet<u32>,
}

/// The writes to a module's top-level `mut` names, from every body.
#[derive(Debug, Default)]
pub struct ModuleCopies {
  /// Written shapes by name, unioned over the bodies.
  pub shapes: BTreeMap<String, WrittenShape>,
  /// Each write, with the position of its item in the module.
  pub writes: Vec<(usize, WriteRec)>,
}

/// Collects [`ModuleCopies`]. Only module-level `mut` names count: a local
/// of a function must not inherit writes to a same-named local elsewhere.
#[must_use]
pub fn module_copies(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  file: togi_db::SourceFile,
) -> ModuleCopies {
  let tree = togi_hir::module_item_tree(db, file);
  let mut mut_names = BTreeSet::new();
  for item in &tree.items {
    let togi_hir::Item::TopLevel(top) = item else {
      continue;
    };
    for pattern in &togi_hir::function_body(db, file, top.id).patterns {
      if let togi_hir::Pattern::Bind {
        name,
        mutable: true,
      }
      | togi_hir::Pattern::Identifier {
        name,
        mutable: true,
      } = pattern
      {
        mut_names.insert(name);
      }
    }
  }
  let mut module = ModuleCopies::default();
  if mut_names.is_empty() {
    return module;
  }
  for (index, item) in tree.items.iter().enumerate() {
    if !matches!(
      item,
      togi_hir::Item::Function(_) | togi_hir::Item::TopLevel(_) | togi_hir::Item::ExportDefault(_)
    ) {
      continue;
    }
    let body = togi_hir::function_body(db, file, item.id());
    // `.0` on a one-field newtype is transparent here too: the
    // module union is what a later top-level body's copies read.
    let types = togi_types::infer_body(db, package, file, item.id());
    let type_of: BTreeMap<u32, togi_types::Type> = types
      .expr_types
      .iter()
      .map(|(id, ty)| (id.0, ty.clone()))
      .collect();
    let mut newtype_cache: BTreeMap<(String, String), bool> = BTreeMap::new();
    let transparent: BTreeSet<u32> = body
      .exprs
      .iter()
      .enumerate()
      .filter_map(|(index, expr)| {
        let Expr::Member { object, name } = expr else {
          return None;
        };
        if togi_hir::parse_tuple_index(name) != Some(0) {
          return None;
        }
        let togi_types::TypeData::Nominal { decl, .. } = type_of.get(&object.0)?.data() else {
          return None;
        };
        let key = (decl.module.clone(), decl.name.clone());
        let is_newtype = *newtype_cache.entry(key).or_insert_with(|| {
          togi_db::package_file(db, package, decl.module.clone()).is_some_and(|decl_file| {
            togi_hir::module_item_tree(db, decl_file)
              .items
              .iter()
              .any(|decl_item| {
                matches!(decl_item, togi_hir::Item::Struct(s) if s.name == decl.name
                  && s.fields.len() == 1 && s.fields[0].name.is_none())
              })
          })
        });
        is_newtype.then(|| u32::try_from(index).ok()).flatten()
      })
      .collect();
    let plan = compute_plan(body, &BTreeSet::new(), &BTreeSet::new(), &transparent);
    for (name, shape) in plan.shapes {
      if mut_names.contains(&name) {
        module.shapes.entry(name).or_default().union(&shape);
      }
    }
    module.writes.extend(
      plan
        .writes
        .into_iter()
        .filter(|write| mut_names.contains(&write.root))
        .map(|write| (index, write)),
    );
  }
  module
}

/// The per-body copy state the emitter carries.
#[derive(Debug, Default)]
pub struct CopiesState {
  /// The current body's plan.
  pub plan: Option<BodyPlan>,
  /// The module's own facts, computed once per module.
  pub module: Option<Rc<ModuleCopies>>,
  /// Retention summaries of the current body's calls resolvable to a
  /// togi function or method, by call arena index.
  pub retentions: BTreeMap<u32, RetentionSummary>,
  /// The entering-copy context of the mutating-method call whose
  /// arguments are lowering now: the shape below the slot each
  /// entering argument is copied along, by argument index.
  pub call_entry: Option<(WrittenShape, std::collections::BTreeSet<usize>)>,
  /// Written-argument indices of the call lowering now whose
  /// leaving copy the callee's retention summary makes unnecessary
  /// (the argument is not kept; result places copy at their own
  /// transfer sites).
  pub call_prune: std::collections::BTreeSet<usize>,
  /// What a pattern subject was read from, set around
  /// `emit_pattern_bindings` by callers that know the subject
  /// expression, so a leaf binding can copy along the leaving
  /// shape below its path.
  pub pattern_subject: Option<(PatternSubject, Option<ExprId>)>,
}

/// What a pattern subject expression reads: a binding access path,
/// or (for a call result like `ys.at(0)`) its leaving shape.
#[derive(Debug, Clone)]
pub enum PatternSubject {
  Root(String, Vec<Step>),
  Shape(WrittenShape),
}

/// The access path of `id` from a binding root: `x.a[i]` is
/// `("x", [Field("a"), Elem])`. `None` when the path does not start at
/// a bare name. `is_transparent` reports a member expression (by its
/// own id, its object's id, and
/// its name) that adds no step — `.0` on a one-field newtype, whose
/// runtime value is its payload (ADR-0021). Such a value written
/// through (`a.0.x = …`) records the path below the newtype against
/// the root binding, never an element step.
#[must_use]
pub fn access_path_filtered(
  body: &Body,
  id: ExprId,
  is_transparent: &dyn Fn(ExprId, ExprId, &str) -> bool,
) -> Option<(String, Vec<Step>)> {
  let mut steps = Vec::new();
  let mut cur = id;
  loop {
    match body.exprs.get(cur.index())? {
      Expr::Name(name) => {
        steps.reverse();
        return Some((name.clone(), steps));
      },
      Expr::Member { object, name } => {
        if !is_transparent(cur, *object, name) {
          steps.push(if togi_hir::is_tuple_index_name(name) {
            Step::Elem
          } else {
            Step::Field(name.clone())
          });
        }
        cur = *object;
      },
      Expr::Index { object, .. } => {
        steps.push(Step::Elem);
        cur = *object;
      },
      _ => return None,
    }
  }
}

/// The child expressions of `id` in evaluation order (patterns carry
/// no expressions; `Block`s go through statements instead, handled by
/// the plan walker).
#[must_use]
pub fn expr_children(body: &Body, id: ExprId) -> Vec<ExprId> {
  let mut out = Vec::new();
  let mut push_cond = |cond: &IfCondition| match cond {
    IfCondition::Expr(expr) => out.push(*expr),
    IfCondition::Let { value, .. } => out.push(*value),
  };
  match body.exprs.get(id.index()) {
    Some(
      Expr::Binary { left, right, .. }
      | Expr::Pipe { left, right }
      | Expr::Index {
        object: left,
        index: right,
      },
    ) => out.extend([*left, *right]),
    Some(Expr::Unary { arg, .. }) => out.push(*arg),
    Some(Expr::Array(elems) | Expr::Tuple(elems)) => out.extend(elems.iter().copied()),
    Some(Expr::Record { fields }) =>
      for field in fields {
        out.push(match field {
          togi_hir::RecordField::Field { value, .. } | togi_hir::RecordField::Spread(value) =>
            *value,
        });
      },
    Some(Expr::Template { exprs, tag, .. }) => {
      out.extend(tag.iter().copied());
      out.extend(exprs.iter().copied());
    },
    Some(Expr::If {
      condition,
      then_branch,
      else_branch,
    }) => {
      push_cond(condition);
      out.push(*then_branch);
      out.extend(*else_branch);
    },
    Some(Expr::Range { start, end, .. }) => out.extend([*start, *end]),
    Some(Expr::New { callee, args }) => {
      out.push(*callee);
      out.extend(args.iter().copied());
    },
    Some(
      Expr::Unsafe(inner)
      | Expr::Propagate(inner)
      | Expr::Try(inner)
      | Expr::Await(inner)
      | Expr::Spread(inner),
    ) => out.push(*inner),
    Some(Expr::Match { subject, arms }) => {
      out.push(*subject);
      for arm in arms {
        out.extend(arm.guard);
        out.push(arm.body);
      }
    },
    Some(Expr::Return(value)) => out.extend(*value),
    Some(Expr::Member { object, .. }) => out.push(*object),
    Some(Expr::Call { callee, args, .. }) => {
      out.push(*callee);
      for arg in args {
        out.push(call_arg_value(arg));
      }
    },
    Some(Expr::Closure { body, .. }) => out.push(*body),
    Some(Expr::Handle { expr, clauses }) => {
      out.push(*expr);
      for clause in clauses {
        out.push(match clause {
          togi_hir::HandlerClause::Operation { body, .. }
          | togi_hir::HandlerClause::Return { body, .. } => *body,
        });
      }
    },
    Some(Expr::Jsx {
      tag,
      attributes,
      children,
    }) => {
      if let togi_hir::JsxTag::Component(expr) = tag {
        out.push(*expr);
      }
      out.extend(attributes.iter().map(togi_hir::JsxAttribute::value));
      out.extend(children.iter().copied());
    },
    Some(
      Expr::Block { .. }
      | Expr::Break
      | Expr::Continue
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::ImportMeta
      | Expr::Unsupported { .. },
    )
    | None => {},
  }
  out
}

/// The value expression of one call argument.
#[must_use]
pub const fn call_arg_value(arg: &togi_hir::CallArg) -> ExprId {
  match arg {
    togi_hir::CallArg::Positional(value)
    | togi_hir::CallArg::Spread(value)
    | togi_hir::CallArg::Named { value, .. } => *value,
  }
}

struct Walker<'a> {
  body: &'a Body,
  mut_self_calls: &'a BTreeSet<u32>,
  js_receivers: &'a BTreeSet<u32>,
  /// Member expression ids that are `.0` on a one-field newtype: a
  /// transparent (zero-step) access, recording no `Step::Elem`.
  transparent: &'a BTreeSet<u32>,
  shapes: BTreeMap<String, WrittenShape>,
  writes: Vec<WriteRec>,
  order: BTreeMap<u32, usize>,
  loops_of: BTreeMap<u32, Vec<u32>>,
  counter: usize,
  loop_stack: Vec<u32>,
}

impl Walker<'_> {
  fn record_slot_write(&mut self, target: ExprId) {
    let Some((root, path)) = access_path_filtered(self.body, target, &|member, _, _| {
      self.transparent.contains(&member.0)
    }) else {
      return;
    };
    if path.is_empty() {
      return;
    }
    self
      .shapes
      .entry(root.clone())
      .or_default()
      .record_slot(&path);
    let container = path[.. path.len() - 1].to_vec();
    let pos = self.order.get(&target.0).copied().unwrap_or(usize::MAX);
    self.writes.push(WriteRec {
      root,
      container,
      pos,
      loops: self.loop_stack.clone(),
    });
  }

  fn record_call_writes(&mut self, id: ExprId, callee: ExprId) {
    let Some(Expr::Member { object, name }) = self.body.exprs.get(callee.index()).cloned() else {
      return;
    };
    let pos = self.order.get(&id.0).copied().unwrap_or(usize::MAX);
    if self.mut_self_calls.contains(&id.0) {
      if let Some((root, path)) = access_path_filtered(self.body, object, &|member, _, _| {
        self.transparent.contains(&member.0)
      }) {
        self
          .shapes
          .entry(root.clone())
          .or_default()
          .record_deep(&path);
        self.writes.push(WriteRec {
          root,
          container: path,
          pos,
          loops: self.loop_stack.clone(),
        });
      }
      return;
    }
    if self.js_receivers.contains(&object.0)
      || !togi_types::MUTATING_COLLECTION_METHODS.contains(&name.as_str())
    {
      return;
    }
    let Some((root, path)) = access_path_filtered(self.body, object, &|member, _, _| {
      self.transparent.contains(&member.0)
    }) else {
      return;
    };
    self
      .shapes
      .entry(root.clone())
      .or_default()
      .record_mutating(&path, Hint::of_method(&name));
    self.writes.push(WriteRec {
      root,
      container: path,
      pos,
      loops: self.loop_stack.clone(),
    });
  }

  fn stmt(&mut self, stmt: &Statement) {
    match stmt {
      Statement::Let {
        init, else_block, ..
      } => {
        self.expr(*init);
        if let Some(else_id) = else_block {
          self.expr(*else_id);
        }
      },
      Statement::Assign { target, value, .. } => {
        self.expr(*target);
        self.record_slot_write(*target);
        self.expr(*value);
      },
      Statement::Expr(expr) | Statement::Return(Some(expr)) => self.expr(*expr),
      Statement::Return(None)
      | Statement::Break
      | Statement::Continue
      | Statement::Unsupported { .. } => {},
      Statement::LocalFn { definition, .. } => self.expr(*definition),
      Statement::For { iterable, body, .. } => {
        match iterable {
          togi_hir::ForIterable::Expr(expr) => self.expr(*expr),
          togi_hir::ForIterable::Range { start, end, .. } => {
            self.expr(*start);
            self.expr(*end);
          },
        }
        self.loop_stack.push(body.0);
        self.expr(*body);
        self.loop_stack.pop();
      },
      Statement::While { condition, body } => {
        match condition {
          IfCondition::Expr(expr) | IfCondition::Let { value: expr, .. } => self.expr(*expr),
        }
        self.loop_stack.push(body.0);
        self.expr(*body);
        self.loop_stack.pop();
      },
    }
  }

  fn expr(&mut self, id: ExprId) {
    if self.order.contains_key(&id.0) {
      return;
    }
    self.order.insert(id.0, self.counter);
    self.counter += 1;
    self.loops_of.insert(id.0, self.loop_stack.clone());
    match self.body.exprs.get(id.index()).cloned() {
      Some(Expr::Block { statements, tail }) => {
        for stmt in &statements {
          self.stmt(stmt);
        }
        if let Some(tail) = tail {
          self.expr(tail);
        }
      },
      Some(Expr::Closure { body, .. }) => {
        self.expr(body);
      },
      Some(Expr::Call { callee, .. }) => {
        self.record_call_writes(id, callee);
        for child in expr_children(self.body, id) {
          self.expr(child);
        }
      },
      Some(_) =>
        for child in expr_children(self.body, id) {
          self.expr(child);
        },
      None => {},
    }
  }
}

/// Computes the written shapes of one body (its own writes only).
/// `transparent` holds member expression ids that are `.0` on a
/// one-field newtype (zero-step accesses; see
/// [`access_path_filtered`]).
#[must_use]
pub fn body_shapes(body: &Body, transparent: &BTreeSet<u32>) -> BTreeMap<String, WrittenShape> {
  compute_plan(body, &BTreeSet::new(), &BTreeSet::new(), transparent).shapes
}

/// Computes the plan of one body: its own written shapes, and the writes
/// with positions and loop nesting for liveness.
///
/// `mut_self_calls` are call arena indices whose callee is a method
/// with a `mut self` receiver; `js_receivers` are receiver arena
/// indices whose type is a live JavaScript collection (never copied
/// into). Both come from the body's inference in `resolved.rs`.
#[must_use]
pub fn compute_plan(
  body: &Body,
  mut_self_calls: &BTreeSet<u32>,
  js_receivers: &BTreeSet<u32>,
  transparent: &BTreeSet<u32>,
) -> BodyPlan {
  let mut walker = Walker {
    body,
    mut_self_calls,
    js_receivers,
    transparent,
    shapes: BTreeMap::new(),
    writes: Vec::new(),
    order: BTreeMap::new(),
    loops_of: BTreeMap::new(),
    counter: 0,
    loop_stack: Vec::new(),
  };
  // Body parameters' `#[requires]`/`#[ensures]` clauses evaluate in
  // the parameter scope; their exprs share the arena harmlessly.
  for stmt in &body.statements {
    walker.stmt(stmt);
  }
  if let Some(tail) = body.tail {
    walker.expr(tail);
  }
  BodyPlan {
    shapes: walker.shapes,
    writes: walker.writes,
    order: walker.order,
    loops_of: walker.loops_of,
    item_index: None,
    module: Rc::default(),
    results: BTreeSet::new(),
  }
}

/// The expressions whose value leaves the function, closure or `handle`
/// they stand in, through any `if`, `match` or block around them. A value
/// read from a `mut` root declared further out leaves that root there, and
/// only there is the root known: the caller may be anywhere.
///
/// A literal or constructor is not listed, because each value stored in it
/// is copied where it is stored.
#[must_use]
pub fn result_leaves(body: &Body, is_function: bool) -> BTreeSet<u32> {
  let mut pending: Vec<ExprId> = Vec::new();
  let returned = |statements: &[Statement], pending: &mut Vec<ExprId>| {
    pending.extend(statements.iter().filter_map(|statement| match statement {
      Statement::Return(value) => *value,
      _ => None,
    }));
  };
  returned(&body.statements, &mut pending);
  if is_function {
    pending.extend(body.tail);
  }
  for expr in &body.exprs {
    match expr {
      Expr::Closure { body, .. } => pending.push(*body),
      Expr::Return(value) => pending.extend(*value),
      Expr::Block { statements, .. } => returned(statements, &mut pending),
      Expr::Handle { expr, clauses } => {
        pending.push(*expr);
        pending.extend(clauses.iter().map(|clause| match clause {
          togi_hir::HandlerClause::Operation { body, .. }
          | togi_hir::HandlerClause::Return { body, .. } => *body,
        }));
      },
      _ => {},
    }
  }
  let mut leaves = BTreeSet::new();
  let mut seen = BTreeSet::new();
  while let Some(id) = pending.pop() {
    if !seen.insert(id.0) {
      continue;
    }
    match body.exprs.get(id.index()) {
      Some(Expr::Block { tail, .. }) => pending.extend(*tail),
      Some(Expr::Unsafe(inner)) => pending.push(*inner),
      Some(Expr::If {
        then_branch,
        else_branch,
        ..
      }) => {
        pending.push(*then_branch);
        pending.extend(*else_branch);
      },
      Some(Expr::Match { arms, .. }) => pending.extend(arms.iter().map(|arm| arm.body)),
      Some(Expr::Array(elements) | Expr::Tuple(elements))
        if !elements
          .iter()
          .any(|element| matches!(body.exprs.get(element.index()), Some(Expr::Spread(_)))) => {},
      Some(Expr::Record { fields })
        if !fields
          .iter()
          .any(|field| matches!(field, togi_hir::RecordField::Spread(_))) => {},
      Some(_) => {
        leaves.insert(id.0);
      },
      None => {},
    }
  }
  leaves
}

#[cfg(test)]
mod tests {
  use super::{Hint, Step, WrittenShape};

  fn field(name: &str) -> Step {
    Step::Field(name.to_owned())
  }

  #[test]
  fn slot_write_marks_parent_container() {
    let mut shape = WrittenShape::default();
    shape.record_slot(&[field("a"), Step::Elem]);
    let below_a = shape.below(&[field("a")]);
    assert!(
      below_a.self_written,
      "a's container is written by a[i] = .."
    );
    assert!(below_a.children.contains_key(&Step::Elem));
    assert!(shape.below(&[field("a"), Step::Elem]).is_empty());
  }

  #[test]
  fn root_rebind_records_nothing() {
    let mut shape = WrittenShape::default();
    shape.record_slot(&[]);
    assert!(shape.is_empty());
  }

  #[test]
  fn mutating_call_marks_receiver_container() {
    let mut shape = WrittenShape::default();
    shape.record_mutating(&[field("items")], Some(Hint::Array));
    let below = shape.below(&[field("items")]);
    assert!(below.self_written);
    assert_eq!(below.hint, Some(Hint::Array));
    assert!(shape.below(&[field("other")]).is_empty());
  }

  #[test]
  fn element_field_write_shapes_all_elements() {
    let mut shape = WrittenShape::default();
    shape.record_slot(&[Step::Elem, field("n")]);
    let elem = shape.below(&[Step::Elem]);
    assert!(elem.self_written);
    assert!(elem.below(&[field("n")]).is_empty());
    assert!(!elem.is_empty());
  }
}
