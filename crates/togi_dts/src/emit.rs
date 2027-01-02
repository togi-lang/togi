use std::{
  cell::Cell,
  collections::{BTreeMap, BTreeSet},
};

use togi_db::{Db, Package, SourceFile};
use togi_hir::ModuleItemTree;
use togi_types::DeclKey;

mod ctx;
mod decls;
mod effects;
mod jsx_source;
mod render;
mod tags;
mod types;
mod util;

/// Emits one module's `.d.ts` text, or `None` while the module has any
/// error diagnostic (the same gate as JavaScript emission).
#[salsa::tracked(returns(clone))]
pub fn emit_dts(db: &dyn Db, package: Package, file: SourceFile) -> Option<String> {
  if togi_types::module_diagnostics(db, package, file)
    .iter()
    .any(|diagnostic| !diagnostic.is_warning())
  {
    return None;
  }
  let tree = togi_hir::module_item_tree(db, file);
  let mut ctx = Ctx::new(db, package, file, tree);
  Some(ctx.render())
}

/// Per-emission shared state: the module being rendered and the
/// cross-module name mapping (declaration -> TypeScript name).
struct Ctx<'a> {
  db: &'a dyn Db,
  package: Package,
  file: SourceFile,
  module: String,
  tree: &'a ModuleItemTree,
  /// Foreign declaration -> the name this file imports it under.
  imports: BTreeMap<DeclKey, String>,
  /// `export { local as exported }` specifiers of this module.
  listed: BTreeMap<String, String>,
  /// Exported names a declaration item already covers.
  emitted: BTreeSet<String>,
  /// Exported names already emitted by a named `export { … } from`
  /// in this module, so companion re-exports never duplicate an
  /// identifier across specifiers or statements.
  emitted_exports: rustc_hash::FxHashSet<String>,
  /// `jsxImportSource` from the nearest `tsconfig.json`, when the
  /// project configures one (ADR-0018); `None` renders `Jsx` as
  /// self-contained `unknown`.
  jsx_import_source: Option<String>,
  /// Local name the JSX runtime's `JSX` namespace is imported under.
  jsx_alias: String,
  /// Whether a rendered signature actually referenced `Jsx`.
  jsx_used: Cell<bool>,
  /// Every user-written name in this module (codegen's rename set).
  all_user_names: BTreeSet<String>,
  /// Seed module bindings (`fn` js names, import locals) mapped to
  /// their emitted JavaScript names (reserved words renamed).
  module_js_names: BTreeMap<String, String>,
  /// Top-level `let` bindings mapped to their emitted JavaScript
  /// names, in binding order (later bindings shadow earlier ones).
  let_js_names: BTreeMap<String, String>,
}
