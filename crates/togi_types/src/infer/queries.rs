use std::sync::Arc;

use super::{
  BTreeMap,
  BodyTypes,
  Checker,
  Db,
  EffectRow,
  ExternProvenance,
  FxHashSet,
  ImportBindingKind,
  Item,
  ItemId,
  Package,
  SourceFile,
  Statement,
  Type,
  call_graph_sccs,
  compute_scc_rows,
  expr::JsConversion,
  item_signature,
  lookup::{ArgProv, TracedCall},
  pattern_names,
};

/// Infers one item's body. See the module docs for this round's scope.
///
/// Cycle recovery is a safety net, not the mechanism: the call-graph
/// SCC ([`call_graph_sccs`]) already refuses to propagate inferred
/// returns through recursive cycles, but a reference shape the scoped
/// walker and the checker disagree on (arbitrary mutated input) must
/// degrade to an empty body instead of panicking — the robustness
/// property test feeds exactly such inputs through emission.
#[salsa::tracked(
  returns(ref),
  cycle_fn = infer_body_cycle_fn,
  cycle_initial = infer_body_cycle_initial
)]
pub fn infer_body(db: &dyn Db, package: Package, file: SourceFile, item: ItemId) -> BodyTypes {
  let body = togi_hir::function_body(db, file, item);
  let mut checker = Checker::new(db, package, file, item, body);
  checker.run()
}

/// The provisional body types while a query cycle through this item is
/// being resolved: empty (no types, no issues) until the cycle head
/// computes a real value.
fn infer_body_cycle_initial(
  _db: &dyn Db,
  _id: salsa::Id,
  _last: Option<&BodyTypes>,
  _package: Package,
  _file: SourceFile,
  _item: ItemId,
) -> BodyTypes {
  BodyTypes::default()
}

/// Accepts the value computed under the provisional cycle input; the
/// iteration converges as soon as it stops changing.
fn infer_body_cycle_fn(
  _db: &dyn Db,
  _cycle: &salsa::Cycle,
  _last: &BodyTypes,
  value: BodyTypes,
  _package: Package,
  _file: SourceFile,
  _item: ItemId,
) -> BodyTypes {
  value
}

/// The return type another body should see for `item`: its annotation
/// when written, else (when the item is not in a cyclic component of
/// the module's call graph) its inferred return type. `None` when the
/// type is undiscoverable here — a member of a recursive cycle without
/// an annotation (the body itself reports `togi/recursive-inference`),
/// or a non-function item. Callers instantiate generic parameters and
/// fall back to a fresh variable for `None`, so a cyclic call graph
/// never forms a salsa query cycle through this query.
#[salsa::tracked(
  returns(clone),
  cycle_fn = fn_return_type_cycle_fn,
  cycle_initial = fn_return_type_cycle_initial
)]
pub fn fn_return_type(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> Option<Type> {
  let signature = item_signature(db, package, file, item);
  if signature.name.is_empty() {
    return None;
  }
  if let Some(return_type) = &signature.return_type {
    return Some(return_type.clone());
  }
  let index = u32::try_from(item.index()).unwrap_or(u32::MAX);
  let cyclic = call_graph_sccs(db, package, file)
    .iter()
    .any(|(item_index, _, cyclic)| *item_index == index && *cyclic);
  if cyclic {
    return None;
  }
  infer_body(db, package, file, item).return_type.clone()
}

/// While a query cycle through this function is being resolved, no
/// return type is discoverable yet (same safety net as
/// [`infer_body_cycle_initial`]).
#[allow(
  clippy::option_option,
  reason = "salsa's cycle_initial signature is fixed"
)]
fn fn_return_type_cycle_initial(
  _db: &dyn Db,
  _id: salsa::Id,
  _last: Option<&Option<Type>>,
  _package: Package,
  _file: SourceFile,
  _item: ItemId,
) -> Option<Type> {
  None
}

/// Accepts the computed return type once the cycle converges.
#[allow(clippy::ref_option, reason = "salsa's cycle_fn signature is fixed")]
fn fn_return_type_cycle_fn(
  _db: &dyn Db,
  _cycle: &salsa::Cycle,
  _last: &Option<Type>,
  value: Option<Type>,
  _package: Package,
  _file: SourceFile,
  _item: ItemId,
) -> Option<Type> {
  value
}

/// The effect row another body should see for `item`: its declared
/// row when written, else its inferred performed row (pruned to
/// concrete effects and declared effect parameters). A recursive
/// group shares one row: a cyclic component's row is the union of its
/// members' performed rows, computed SCC-wise by
/// [`compute_scc_rows`] without a query cycle through `infer_body`.
#[salsa::tracked(
  returns(clone),
  cycle_fn = fn_effect_row_cycle_fn,
  cycle_initial = fn_effect_row_cycle_initial
)]
pub fn fn_effect_row(db: &dyn Db, package: Package, file: SourceFile, item: ItemId) -> EffectRow {
  let signature = item_signature(db, package, file, item);
  if signature.name.is_empty() {
    return EffectRow::empty();
  }
  if let Some(row) = &signature.effects {
    return row.clone();
  }
  let index = u32::try_from(item.index()).unwrap_or(u32::MAX);
  let sccs = call_graph_sccs(db, package, file);
  if let Some((component, true)) = sccs
    .iter()
    .find(|(item_index, _, _)| *item_index == index)
    .map(|(_, component, cyclic)| (*component, *cyclic))
  {
    let members: Vec<ItemId> = sccs
      .iter()
      .filter(|(_, member_component, _)| *member_component == component)
      .map(|(item_index, _, _)| ItemId(*item_index))
      .collect();
    return compute_scc_rows(db, package, file, &members)
      .get(&item)
      .cloned()
      .unwrap_or_default();
  }
  infer_body(db, package, file, item)
    .effect_row
    .clone()
    .unwrap_or_default()
}

/// While a query cycle through this function is being resolved, its
/// row is provisionally pure (see [`fn_effect_row_cycle_fn`]).
fn fn_effect_row_cycle_initial(
  _db: &dyn Db,
  _id: salsa::Id,
  _last: Option<&EffectRow>,
  _package: Package,
  _file: SourceFile,
  _item: ItemId,
) -> EffectRow {
  EffectRow::empty()
}

/// Accepts the computed row once the cycle converges.
#[allow(clippy::ref_option, reason = "salsa's cycle_fn signature is fixed")]
fn fn_effect_row_cycle_fn(
  _db: &dyn Db,
  _cycle: &salsa::Cycle,
  _last: &EffectRow,
  value: EffectRow,
  _package: Package,
  _file: SourceFile,
  _item: ItemId,
) -> EffectRow {
  value
}

/// Every name any module-level `let` binds, shared module-wide
/// through salsa: the set is a pure function of the module tree
/// and its lowered top-level bodies, computed once per file
/// instead of once per name a cross-body scan meets.
#[salsa::tracked(returns(clone))]
pub fn module_let_bindings(db: &dyn Db, file: SourceFile) -> Arc<FxHashSet<String>> {
  let tree = togi_hir::module_item_tree(db, file);
  let mut names = FxHashSet::default();
  for item in &tree.items {
    let Item::TopLevel(top) = item else {
      continue;
    };
    let body = togi_hir::function_body(db, file, top.id);
    for statement in &body.statements {
      if let Statement::Let { pattern, .. } = statement {
        names.extend(pattern_names(body, *pattern));
      }
    }
  }
  Arc::new(names)
}

/// Every module-level binding site by name, in source order: the
/// non-method `fn` declarations and the top-level items whose `let`
/// statements bind the name. Shared module-wide through salsa (like
/// [`module_let_bindings`]) so a lookup visits only the items that
/// can bind its name instead of scanning — and probing the body of —
/// every item in the file. The index depends only on the module tree
/// and lowered HIR bodies, never on inference, so it cannot form a
/// salsa cycle through `infer_body`/`fn_return_type`.
#[salsa::tracked(returns(clone))]
pub fn module_binding_candidates(
  db: &dyn Db,
  file: SourceFile,
) -> Arc<BTreeMap<String, Vec<ItemId>>> {
  let tree = togi_hir::module_item_tree(db, file);
  let mut candidates: BTreeMap<String, Vec<ItemId>> = BTreeMap::new();
  for item in &tree.items {
    match item {
      Item::Function(fn_item) if !fn_item.is_method() => {
        candidates
          .entry(fn_item.name.clone())
          .or_default()
          .push(fn_item.id);
      },
      Item::TopLevel(top) => {
        let body = togi_hir::function_body(db, file, top.id);
        let mut bound_here: Vec<String> = Vec::new();
        for statement in &body.statements {
          if let Statement::Let { pattern, .. } = statement {
            for name in pattern_names(body, *pattern) {
              if !bound_here.contains(&name) {
                bound_here.push(name);
              }
            }
          }
        }
        for name in bound_here {
          candidates.entry(name).or_default().push(top.id);
        }
      },
      _ => {},
    }
  }
  Arc::new(candidates)
}

/// One import binding of a module, keyed by its local name in
/// [`module_import_bindings`]: the import's source specifier, the
/// exported name it imports, and which import form introduced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleImportBinding {
  pub source: Option<String>,
  pub imported: String,
  pub kind: ImportBindingKind,
}

/// Every import binding of a module by local name, in source order,
/// shared module-wide through salsa (like
/// [`module_binding_candidates`]) so an import lookup is a map hit
/// instead of a scan of every item in the file on every extern
/// call — a JS global such as `console` misses in O(1). Repeated
/// entries for one local name keep source order, so callers keep
/// the first-match semantics of the scans this replaces (and the
/// first entry carrying a source, where a scan skipped
/// source-less imports). The index depends only on the module
/// tree, never on inference, so it cannot form a salsa cycle
/// through `infer_body`/`fn_return_type`.
#[salsa::tracked(returns(clone))]
pub fn module_import_bindings(
  db: &dyn Db,
  file: SourceFile,
) -> Arc<BTreeMap<String, Vec<ModuleImportBinding>>> {
  let tree = togi_hir::module_item_tree(db, file);
  let mut bindings: BTreeMap<String, Vec<ModuleImportBinding>> = BTreeMap::new();
  for item in &tree.items {
    let Item::Import(import) = item else {
      continue;
    };
    for binding in &import.bindings {
      bindings
        .entry(binding.local.clone())
        .or_default()
        .push(ModuleImportBinding {
          source: import.source.clone(),
          imported: binding.imported.clone(),
          kind: binding.kind,
        });
    }
  }
  Arc::new(bindings)
}

/// The unchecked-conversion taint of the module-level binding
/// `name` computed with `budget` remaining cross-body hops (the
/// depth-16 budget of the original per-checker scan, keyed here so
/// every body in the module shares one computation per
/// `(name, budget)`).
#[salsa::tracked(returns(clone))]
#[allow(
  clippy::needless_pass_by_value,
  reason = "salsa tracked inputs are stored by value"
)]
pub fn module_binding_taint_q(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  name: String,
  budget: u32,
) -> Option<JsConversion> {
  let checker = Checker::module_scan(db, package, file);
  checker.compute_module_binding_taint(&name, 16usize.saturating_sub(budget as usize))
}

/// The dep provenance of the module-level binding `name` computed
/// with `budget` remaining depth (see `module_binding_taint_q`).
#[salsa::tracked(returns(clone))]
#[allow(
  clippy::needless_pass_by_value,
  reason = "salsa tracked inputs are stored by value"
)]
pub fn module_binding_provenance_q(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  name: String,
  budget: u32,
) -> Option<ExternProvenance> {
  let checker = Checker::module_scan(db, package, file);
  checker.compute_module_binding_provenance(&name, 16usize.saturating_sub(budget as usize))
}

/// The traced call provenance of the module-level closure binding
/// `name` called with `args` at fold `depth`, shared module-wide:
/// `None` is `Untraced`, `Some(prov)` is `Traced(prov)`. Callers
/// only query it with var-free argument types (see
/// `module_closure_call`), so the key is checker-independent; the
/// `Hash` bound salsa puts on inputs keeps the key honest.
#[salsa::tracked(returns(clone))]
#[allow(
  clippy::needless_pass_by_value,
  reason = "salsa tracked inputs are stored by value"
)]
#[allow(
  clippy::option_option,
  reason = "outer None encodes Untraced, inner carries the traced provenance"
)]
pub fn module_closure_prov_q(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  name: String,
  args: Vec<ArgProv>,
  depth: u32,
) -> Option<Option<ExternProvenance>> {
  let checker = Checker::module_scan(db, package, file);
  let memo = std::rc::Rc::new(std::cell::RefCell::new(rustc_hash::FxHashMap::default()));
  match checker.module_closure_call_compute(&name, &args, depth as usize, &memo) {
    TracedCall::Untraced => None,
    TracedCall::Traced(prov) => Some(prov),
  }
}
