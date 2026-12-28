use super::{
  BTreeMap,
  BTreeSet,
  BUILTIN_TYPES,
  Binding,
  BindingKind,
  Body,
  BodySourceMap,
  ConstructorTarget,
  CtorEnv,
  Db,
  Diagnostic,
  EffectEnv,
  ExprId,
  Item,
  ItemId,
  JS_GLOBAL_TYPES,
  ModuleItemTree,
  Package,
  PatternId,
  ResolvedBody,
  ResolvedExpr,
  ResolvedPattern,
  SourceFile,
  Statement,
  TextRange,
  WriteRoot,
  WriteRootKind,
  ctor_env,
  declared_type_names,
  effect_env,
  function_body_with_source_map,
  local_type_generic_params,
  module_item_tree_with_source_map,
  pattern_binds,
};

/// Resolves one body: its parameters, statements and tail expression,
/// classifying every constructor use (see [`ResolvedBody`]). Depends on
/// the importing module's own item tree, the position-free item trees
/// and export tables of the modules it imports constructors from, and
/// this body's lowering — never on those modules' bodies.
#[salsa::tracked(returns(ref))]
pub fn resolve_body(db: &dyn Db, package: Package, file: SourceFile, item: ItemId) -> ResolvedBody {
  resolve_with_root_ranges(db, package, file, item).0
}

/// [`resolve_body`] plus where each write root's binding is declared.
/// The ranges stay out of [`ResolvedBody`] so that moving code does not
/// invalidate type inference.
#[allow(
  clippy::too_many_lines,
  reason = "seeding the module scope, type scope and per-body resolver in one place"
)]
pub(super) fn resolve_with_root_ranges(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> (ResolvedBody, BTreeMap<ExprId, TextRange>) {
  let with = function_body_with_source_map(db, file, item);
  let body = &with.body;
  let map = &with.source_map;
  let tree_with = module_item_tree_with_source_map(db, file);
  let tree = &tree_with.tree;
  let from_path = file.path(db).to_owned();

  let (env, import_kinds) = ctor_env(db, package, &from_path, tree);
  let effects = effect_env(db, package, tree, file);

  // Module-level value bindings are visible in every body regardless of
  // order: `fn` names and import locals.
  let mut module_scope: BTreeMap<String, Binding> = BTreeMap::new();
  for module_item in &tree.items {
    match module_item {
      Item::Function(module_item) if !module_item.is_method() => {
        module_scope.insert(module_item.name.clone(), Binding {
          mutable: false,
          kind: BindingKind::Value,
          root: WriteRootKind::Item,
          top_level: false,
          closure_depth: 0,
          range: None,
        });
      },
      Item::Import(module_item) =>
        for binding in &module_item.bindings {
          let kind = import_kinds
            .get(&binding.local)
            .copied()
            .unwrap_or(BindingKind::Value);
          module_scope.insert(binding.local.clone(), Binding {
            mutable: false,
            kind,
            root: WriteRootKind::Item,
            top_level: false,
            closure_depth: 0,
            range: None,
          });
        },
      Item::Function(_)
      | Item::Struct(_)
      | Item::Enum(_)
      | Item::TypeAlias(_)
      | Item::Effect(_)
      | Item::EffectAlias(_)
      | Item::TopLevel(_)
      | Item::ExportNamed(_)
      | Item::ExportAll(_)
      | Item::ExportDefault(_)
      | Item::Unsupported(_) => {},
    }
  }
  // Top-level `let`s execute in order: a top-level statement body sees the
  // ones before it; a `fn` body (called later, if at all) sees them all.
  let visible_before = match item.get(tree) {
    Some(Item::TopLevel(_)) => Some(item),
    _ => None,
  };
  for (name, mutable, range) in top_level_lets(db, package, file, tree, visible_before) {
    module_scope.insert(name, Binding {
      mutable,
      kind: BindingKind::Value,
      root: WriteRootKind::Let,
      top_level: true,
      closure_depth: 0,
      range,
    });
  }

  let mut type_scope = declared_type_names(tree);
  type_scope.extend(BUILTIN_TYPES.iter().map(|name| (*name).to_owned()));
  type_scope.extend(JS_GLOBAL_TYPES.iter().map(|name| (*name).to_owned()));
  type_scope.insert("Async".to_owned());
  type_scope.insert("Js".to_owned());
  // The `std` prelude effects (ADR-0016/0030) are always in scope.
  for (name, _) in super::STD_EFFECTS {
    type_scope.insert((*name).to_owned());
  }
  type_scope.extend(body.generic_params.iter().cloned());
  // A method body also sees its receiver type's generic parameters.
  if let Some(Item::Function(fn_item)) = item.get(tree)
    && let Some(receiver) = &fn_item.receiver
  {
    type_scope.extend(local_type_generic_params(tree, receiver.base_name()));
  }

  let mut resolver = Resolver {
    db,
    package,
    file,
    tree,
    body,
    map,
    env: &env,
    effects,
    scopes: vec![module_scope],
    type_scope,
    diagnostics: Vec::new(),
    exprs: Vec::new(),
    patterns: Vec::new(),
    expr_candidates: Vec::new(),
    pattern_candidates: Vec::new(),
    ctor_exprs: BTreeSet::new(),
    pattern_binds: None,
    depth: 0,
    depth_exceeded_reported: false,
    closure_depth: 0,
    capture_boundaries: Vec::new(),
    in_function: matches!(item.get(tree), Some(Item::Function(_))),
    pattern_root: WriteRootKind::Pattern,
    write_roots: Vec::new(),
    write_root_ranges: BTreeMap::new(),
    fetch_handled: false,
  };
  resolver.push_scope();
  for (index, param) in body.params.iter().enumerate() {
    let range = map.param_ranges.get(index).copied();
    resolver.bind_param(param, range);
  }
  // Contracts (ADR-0029) resolve in the parameter scope; `ensures`
  // clauses additionally see `result` (the return value), which
  // shadows a parameter of the same name in that scope only.
  for clause in &body.requires {
    resolver.expr(clause.expr);
  }
  if !body.ensures.is_empty() {
    resolver.push_scope();
    resolver.bind_with_range("result", false, None, WriteRootKind::Param);
    for clause in &body.ensures {
      resolver.expr(clause.expr);
    }
    resolver.pop_scope();
  }
  // Refinement predicates (ADR-0029) resolve in the parameter scope
  // with `self` bound to the guarded value: the parameter itself, or
  // the return value (`result`) for a return refinement.
  for guard in &body.refinements {
    resolver.push_scope();
    resolver.bind_with_range("self", false, None, WriteRootKind::Param);
    resolver.expr(guard.expr);
    resolver.pop_scope();
  }
  resolver.hoist_local_fns(&body.statements);
  for statement in &body.statements {
    resolver.statement(statement);
  }
  if let Some(tail) = body.tail {
    resolver.expr(tail);
  }
  let resolution = ResolvedBody {
    diagnostics: resolver.diagnostics,
    exprs: resolver.exprs,
    patterns: resolver.patterns,
    expr_candidates: resolver.expr_candidates,
    pattern_candidates: resolver.pattern_candidates,
    write_roots: resolver.write_roots,
  };
  (resolution, resolver.write_root_ranges)
}

/// The bindings top-level `let` statements introduce, in execution order
/// (later bindings shadow earlier ones). With `before`, only items ahead
/// of that top-level item count. A pattern resolution classified as a
/// bare variant binds nothing.
pub(super) fn top_level_lets(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &ModuleItemTree,
  before: Option<ItemId>,
) -> Vec<(String, bool, Option<TextRange>)> {
  let mut lets: Vec<(String, bool, Option<TextRange>)> = Vec::new();
  for item in &tree.items {
    if let Some(before) = before
      && item.id().index() >= before.index()
    {
      break;
    }
    if !matches!(item, Item::TopLevel(_)) {
      continue;
    }
    let with = function_body_with_source_map(db, file, item.id());
    let body = &with.body;
    let resolved = resolve_body(db, package, file, item.id());
    let classified: BTreeMap<PatternId, ResolvedPattern> =
      resolved.patterns.iter().cloned().collect();
    for statement in &body.statements {
      if let Statement::Let { pattern, .. } = statement {
        lets.extend(pattern_binds(
          body,
          *pattern,
          &classified,
          &with.source_map.pattern_ranges,
        ));
      }
    }
  }
  lets
}

pub(super) struct Resolver<'a> {
  pub(super) db: &'a dyn Db,
  pub(super) package: Package,
  /// The module being resolved (for method-path origins).
  pub(super) file: SourceFile,
  /// This module's item tree (for import tracing).
  pub(super) tree: &'a ModuleItemTree,
  pub(super) body: &'a Body,
  pub(super) map: &'a BodySourceMap,
  pub(super) env: &'a CtorEnv,
  pub(super) effects: EffectEnv,
  pub(super) scopes: Vec<BTreeMap<String, Binding>>,
  pub(super) type_scope: BTreeSet<String>,
  pub(super) diagnostics: Vec<Diagnostic>,
  pub(super) exprs: Vec<(ExprId, ResolvedExpr)>,
  pub(super) patterns: Vec<(PatternId, ResolvedPattern)>,
  pub(super) expr_candidates: Vec<(ExprId, Vec<ConstructorTarget>)>,
  pub(super) pattern_candidates: Vec<(PatternId, Vec<ConstructorTarget>)>,
  pub(super) ctor_exprs: BTreeSet<ExprId>,
  /// Names bound by the pattern currently being bound, for duplicate
  /// detection within that one pattern; `None` outside `bind_pattern`.
  pub(super) pattern_binds: Option<BTreeMap<String, TextRange>>,
  pub(super) depth: usize,
  /// Whether the depth guard already reported `togi/depth-exceeded`
  /// for this body (one report per body, not one per deep node).
  pub(super) depth_exceeded_reported: bool,
  pub(super) closure_depth: usize,
  /// The closure or handler-clause boundaries enclosing the current
  /// point, innermost last; parallel to `closure_depth`.
  pub(super) capture_boundaries: Vec<crate::WriteCapture>,
  /// Whether the body belongs to a `fn`, not to top-level code.
  pub(super) in_function: bool,
  /// How the names of the pattern being bound are bound.
  pub(super) pattern_root: WriteRootKind,
  /// See [`ResolvedBody::write_roots`].
  pub(super) write_roots: Vec<(ExprId, WriteRoot)>,
  /// Where each recorded root's binding is declared.
  pub(super) write_root_ranges: BTreeMap<ExprId, TextRange>,
  /// Whether the current expression is handled by a `fetch` clause
  /// with no declared row in between (see `classify_name`).
  pub(super) fetch_handled: bool,
}
