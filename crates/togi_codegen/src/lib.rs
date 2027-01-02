//! JavaScript code generation: HIR → oxc AST → printed JS with a source map.
//!
//! The `emit_js` query is the only emission path. It refuses to emit while
//! the module has any diagnostic (syntax errors included), so an
//! `Unsupported` HIR node can never reach output: unsupported constructs are
//! errors, not wrong code. Output contains no helper functions (ADR-0014)
//! except the shared `ctl` trampoline helper(s), emitted once per module
//! that uses `ctl` handles, and no host paths (ADR-0033): the source map names the package-relative
//! `.tg` path from the `SourceFile` input. All CST spans come from the HIR
//! source maps, never from the position-free HIR itself.
//!
//! Three codegen concerns shape this file:
//!
//! * **Flattening.** `if`/blocks/`unsafe` in value position cannot be a
//!   JavaScript expression, so they are flattened into statements assigning
//!   a fresh temporary (`let _t0; if (c) { _t0 = a } …`), threaded through
//!   a statement sink. A two-branch `if` whose parts are pure expressions
//!   becomes `?:` instead. `.try`/`?` there write their result straight
//!   to the caller's temporary instead of chaining through their own,
//!   and a branch that is a single `if` prints as `else if`. Temporaries
//!   are `_t0`, `_t1`, …, skipping every name the user wrote anywhere
//!   in the module.
//! * **Renaming.** JavaScript forbids redeclaring a `let` in one scope, but
//!   togi `let` shadows (`let x = 1` then `let x = x + 1`). Codegen tracks
//!   scopes mirroring the JS blocks it emits and renames later same-scope
//!   bindings deterministically (`x`, then `x$1`, …), rewriting every
//!   reference through the scope stack.
//! * **Number spelling.** Numbers are oxc `NumericLiteral`s, and oxc's
//!   JavaScript printer prints the `f64`, not the source spelling
//!   (`1_000` → `1e3`, `0xFF` → `255`). The value is the same; keeping the
//!   spelling is not worth a non-literal AST node.
//! * **Async.** `.await` lowers to an oxc `AwaitExpression` evaluated in
//!   whatever statement sink is current, so an await inside `.try` stays
//!   inside the `try` block and catches the rejection (ADR-0013). A
//!   `fn` or closure whose own body (not nested closures) contains an
//!   await is emitted `async`; top-level awaits stay top-level.
//! * **Self-tail-calls.** A non-`async` top-level or local `fn` (methods
//!   included) with a tail-position self-call, simple identifier
//!   parameters the body never captures in a closure, and no `handle`
//!   or `.try` around the call is emitted as a `_tco: while (true)`
//!   loop: each tail self-call evaluates its arguments into
//!   temporaries, assigns them to the parameters, and `continue`s the
//!   labelled loop (user `break`/`continue` still target their own
//!   loops), so deep tail recursion cannot overflow the stack. Any
//!   other function emits exactly as before.
//! * **Effects.** `fn` operations emit by evidence passing (ADR-0007):
//!   a function whose row contains a handled (non-native) effect or an
//!   effect variable takes a trailing `$h` handlers parameter — an
//!   object keyed by effect name, each value an object of operation
//!   functions — performing `log(x)` emits `$h.Log.log(x)`, a call to
//!   an effectful callee passes the current `$h`, and `handle` builds
//!   `{ ...$h, Log: { log: (message) => … } }` in a block (clause
//!   bodies run with the outer evidence). Every function value —
//!   declared, local, closure, method, partial application — whose
//!   row needs evidence takes the parameter, so the handler nearest
//!   the call wins; only a value handed to JavaScript is bound to
//!   the evidence in scope at that sink (ADR-0016). No runtime
//!   helpers (ADR-0014). The intended
//!   `.d.ts` shape (emission is out of scope here): the trailing
//!   parameter declared as
//!   `handlers: { Log: { log(message: string): void } }`.

use std::{
  cell::RefCell,
  collections::{BTreeMap, BTreeSet},
  fmt::Write as _,
};

use oxc_allocator::{Allocator, GetAllocator};
use oxc_ast::{ast::Statement, builder::AstBuilder};
use togi_db::{Db, Diagnostic, Package, SourceFile};
use togi_hir::{self, Item};

mod analysis;
mod capture;
mod closures;
mod contracts;
mod copies;
mod derive;
mod effects;
mod emitter;
mod exports;
mod expr;
mod items;
mod loops;
mod patterns;
mod resolved;
mod scope;
mod stmt;
mod tco;
mod tsconfig;

use derive::{
  decode::decode_expr,
  derived::{derived_functions, reserve_local_derived_names},
};
pub use effects::driver_need::{DriverNeed, DriverReason, ctl_driver_needs};
use emitter::{Emitter, PolyTarget, none_name_prefix, row_needs_evidence, std_name_prefix};
use expr::jsx::jsx_helper_name;
use items::print_program;
use scope::{collect_used_names, collect_user_names, final_module_scope, seed_module_scope};
use tsconfig::jsx_config_for_file;

/// The result of emitting one module.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct EmitOutput {
  /// The JavaScript source, or `None` when the module has diagnostics.
  pub code: Option<String>,
  /// The source map JSON, present exactly when `code` is.
  pub source_map: Option<String>,
  /// Whether the code preserves native JSX (`"jsx": "preserve"` and
  /// the module contains JSX), so outputs are written as `.jsx`.
  pub jsx_preserved: bool,
}

impl EmitOutput {
  /// The output file extension: `jsx` for preserved JSX, else `js`.
  #[must_use]
  pub const fn extension(&self) -> &'static str {
    if self.jsx_preserved { "jsx" } else { "js" }
  }
}

/// The `togi/unsupported` diagnostics for effect code codegen still
/// cannot emit: performing, valuing or handling a `ctl` operation
/// (ADR-0016). `fn` operations and `handle` emit by evidence passing
/// (ADR-0007, see the module docs), so they produce no diagnostics
/// here; emission refuses while any of these exist.
#[salsa::tracked(returns(clone))]
pub fn effect_codegen_diagnostics(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
) -> Vec<Diagnostic> {
  let tree = togi_hir::module_item_tree(db, file);
  let mut diagnostics = variant_plan(db, package, file, tree).diagnostics;
  for item in &tree.items {
    if !matches!(
      item,
      Item::Function(_) | Item::TopLevel(_) | Item::ExportDefault(_)
    ) {
      continue;
    }
    let types = togi_types::infer_body(db, package, file, item.id());
    if types.effect_uses.is_empty() {
      continue;
    }
    let with = togi_hir::function_body_with_source_map(db, file, item.id());
    for (expr, message) in &types.effect_uses {
      let range = with
        .source_map
        .expr_ranges
        .get(expr.index())
        .copied()
        .unwrap_or_else(|| togi_syntax::TextRange::empty(togi_syntax::TextSize::from(0)));
      diagnostics.push(Diagnostic::unsupported(message.clone(), range));
    }
  }
  diagnostics
}

/// Whether importing this module runs effectful top-level code
/// (ADR-0016).
///
/// Any top-level statement body or `export default` item whose
/// performed effect row is non-empty counts. Function declarations
/// alone are not effectful — they run only when called — and a
/// closure merely defined at top level performs nothing until
/// called, so neither counts.
#[must_use]
pub fn module_has_effectful_top_level(db: &dyn Db, package: Package, file: SourceFile) -> bool {
  let tree = togi_hir::module_item_tree(db, file);
  tree.items.iter().any(|item| {
    matches!(item, Item::TopLevel(_) | Item::ExportDefault(_))
      && togi_types::infer_body(db, package, file, item.id())
        .effect_row
        .as_ref()
        .is_some_and(|row| !row.is_empty())
  })
}

/// Emits a module's JavaScript (and source map) from its HIR.
///
/// Returns no code while `togi_types::module_diagnostics` contains an
/// error for the file (syntax, lifting, resolution and type
/// diagnostics; warnings such as unreachable arms do not stop it).
#[salsa::tracked(returns(clone))]
pub fn emit_js(db: &dyn Db, package: Package, file: SourceFile) -> EmitOutput {
  emit_js_inner(db, package, file, false)
}

/// Emits a module's JavaScript in test mode (ADR-0032): `#[test]`
/// functions are emitted as exported `$test_<name>` functions instead
/// of being omitted, so `togi test` can run them.
#[salsa::tracked(returns(clone))]
pub fn emit_js_test(db: &dyn Db, package: Package, file: SourceFile) -> EmitOutput {
  emit_js_inner(db, package, file, true)
}

#[allow(
  clippy::too_many_lines,
  reason = "the gate checks plus the per-item emission dispatch in one query"
)]
fn emit_js_inner(db: &dyn Db, package: Package, file: SourceFile, test_mode: bool) -> EmitOutput {
  if togi_types::module_diagnostics(db, package, file)
    .iter()
    .any(|diagnostic| !diagnostic.is_warning())
  {
    return EmitOutput::default();
  }
  if !effect_codegen_diagnostics(db, package, file).is_empty() {
    return EmitOutput::default();
  }
  let allocator = Allocator::default();
  let builder = AstBuilder::new(&allocator);
  let source_owned = file.text(db).to_owned();
  let source_text = builder.allocator().alloc_str(&source_owned);

  let tree = togi_hir::module_item_tree_with_source_map(db, file);
  let all_user_names = collect_user_names(db, file, &tree.tree);
  let final_module_scope = final_module_scope(db, package, file, &tree.tree, &all_user_names);
  let none_prefix = none_name_prefix(&all_user_names);
  let std_prefix = std_name_prefix(&all_user_names);
  let all_user_names_for_variants = all_user_names.clone();
  let plan = variant_plan(db, package, file, &tree.tree);
  let mut emitter = Emitter {
    builder,
    emitted_exports: rustc_hash::FxHashSet::default(),
    temp_counter: 0,
    scopes: vec![seed_module_scope(&tree.tree, &all_user_names)],
    jsx_helper: jsx_helper_name("_jsx", &all_user_names),
    jsxs_helper: jsx_helper_name("_jsxs", &all_user_names),
    fragment_helper: jsx_helper_name("_Fragment", &all_user_names),
    all_user_names,
    final_module_scope,
    package,
    from_path: file.path(db).to_owned(),
    used_names: collect_used_names(db, package, file, &tree.tree),
    expr_resolved: BTreeMap::new(),
    pattern_resolved: BTreeMap::new(),
    exhaustive_matches: BTreeSet::new(),
    propagates: BTreeMap::new(),
    intrinsic_calls: BTreeMap::new(),
    some_payloads: BTreeMap::new(),
    decode_calls: BTreeMap::new(),
    decode_helpers: Vec::new(),
    expr_types: BTreeMap::new(),
    body_param_types: Vec::new(),
    pattern_types: BTreeMap::new(),
    method_calls: BTreeMap::new(),
    method_values: BTreeMap::new(),
    helper_imports: derive::HelperImports::default(),
    decode_temps: BTreeMap::new(),
    guard_paths: BTreeMap::new(),
    guard_depth: 0,
    evidence: None,
    async_resume: None,
    in_gen: false,
    ctl_effect_decls: BTreeSet::new(),
    tco: None,
    callee: None,
    handle_effects: BTreeMap::new(),
    ctl_handle_effects: BTreeMap::new(),
    operation_arities: BTreeMap::new(),
    jsx_used: false,
    jsxs_used: false,
    fragment_used: false,
    normalize_option_return: false,
    ensures: Vec::new(),
    refinement_returns: Vec::new(),
    jsx_import_source: jsx_config_for_file(package.root(db), file.path(db)).import_source,
    jsx_preserve: jsx_config_for_file(package.root(db), file.path(db)).preserve,
    jsx_preserved_used: false,
    contract_fn_name: String::new(),
    test_mode,
    eq_shapes: BTreeMap::new(),
    ord_shapes: BTreeMap::new(),
    inspect_nominals: BTreeSet::new(),
    hash_nominals: BTreeSet::new(),
    bound_calls: BTreeMap::new(),
    bound_values: BTreeMap::new(),
    bound_param_names: BTreeMap::new(),
    plain_object_nominals: BTreeSet::new(),
    newtype_nominals: BTreeSet::new(),
    invariant_newtype_self: false,
    copy_shapes: BTreeMap::new(),
    copies: crate::copies::CopiesState::default(),
    pattern_use_ctx: None,
    none_prefix,
    none_levels: RefCell::new(BTreeSet::new()),
    std_prefix,
    std_imports: RefCell::new(BTreeSet::new()),
    exit_symbol_used: RefCell::new(false),
    exit_use_ctl: Vec::new(),
    variant: togi_types::ConcreteMode::Direct,
    in_async_gen: false,
    call_conventions: BTreeMap::new(),
    value_conventions: BTreeMap::new(),
    poly_targets: BTreeMap::new(),
    local_fn_modes: BTreeMap::new(),
    alias_init_modes: BTreeMap::new(),
    plan_targets: plan.targets_map(),
    plan_alias_inits: plan.alias_inits.clone(),
    plan_local_modes: BTreeMap::new(),
    awaited_call: None,
    variant_imports: Vec::new(),
    variant_import_locals: BTreeMap::new(),
    variant_import_taken: all_user_names_for_variants,
    exit_region: crate::emitter::ExitRegion::TOP,
    exit_loops: Vec::new(),
    exit_next: 1,
    match_break_traps: Vec::new(),
    tail_resume_calls: BTreeSet::new(),
    gen_resume: None,
    inline_ctl: Vec::new(),
    suppress_delegate_call: None,
    force_bind_evidence: 0,
    native_callback: None,
    used_leave_vars: BTreeSet::new(),
    bounds_frames: Vec::new(),
  };
  // This module's own derived helpers (`Type$eq`, …) claim their
  // names before any body lowers, so a same-named helper imported
  // from another module is aliased apart from the local declaration.
  reserve_local_derived_names(&tree.tree, &mut emitter.helper_imports);

  let mut statements: Vec<Statement<'_>> = Vec::new();
  for (item_index, item) in tree.tree.items.iter().enumerate() {
    match item {
      Item::Function(fn_item) => {
        if fn_item.is_test && !test_mode {
          continue;
        }
        let saved = std::mem::replace(&mut emitter.scopes[0], emitter.final_module_scope.clone());
        emitter.set_resolved(db, file, fn_item.id);
        let with = togi_hir::function_body_with_source_map(db, file, fn_item.id);
        let fn_row = togi_types::fn_effect_row(db, package, file, fn_item.id);
        let needs_evidence = row_needs_evidence(&fn_row);
        let is_poly = crate::emitter::signature_is_poly(db, package, file, fn_item.id);
        let concrete = plan
          .concrete
          .get(&u32::try_from(item_index).unwrap_or(u32::MAX))
          .copied()
          .unwrap_or_else(|| concrete_of_row(db, package, &fn_row));
        let saved_normalize = emitter.normalize_option_return;
        let listed = tree.tree.items.iter().any(|item| {
          matches!(item, Item::ExportNamed(named)
          if named.source.is_none()
            && named.specifiers.iter().any(|s| {
              s.name == fn_item.name || s.name == fn_item.js_name()
            }))
        });
        emitter.normalize_option_return = (fn_item.is_exported_value(&tree.tree) || listed)
          && togi_types::fn_return_type(db, package, file, fn_item.id)
            .is_some_and(|ty| ty.option_inner().is_some());
        // ADR-0016 emission consequence: an exported function whose
        // row performs nothing (no effects, no row variables) is
        // annotated `/* @__NO_SIDE_EFFECTS__ */` in the emitted
        // JavaScript, so downstream bundlers tree-shake it.
        let pure_export = !fn_item.is_method()
          && (fn_item.is_exported_value(&tree.tree) || listed)
          && fn_row.effects.is_empty()
          && fn_row.vars.is_empty();
        // ADR-0007: a polymorphic function lowers once per needed
        // variant (exported ones: every join); a concrete function
        // lowers once, at its row's convention.
        let modes: Vec<togi_types::ConcreteMode> = if is_poly && !(fn_item.is_test && test_mode) {
          togi_types::ConcreteMode::ALL
            .iter()
            .copied()
            .filter(|mode| {
              plan
                .needed
                .get(&u32::try_from(item_index).unwrap_or(u32::MAX))
                .is_some_and(|needed| needed.contains(mode))
            })
            .collect()
        } else {
          vec![concrete]
        };
        let export_decl = fn_item.is_exported_value(&tree.tree);
        for mode in &modes {
          let function_statements = emitter.lower_function(
            fn_item,
            &tree.tree,
            &with.body,
            &with.source_map,
            &tree.source_map,
            needs_evidence,
            *mode,
            concrete,
            is_poly,
            export_decl,
            pure_export && *mode == concrete,
          );
          statements.extend(function_statements);
        }
        // Suffixed variants of a merely listed (`export { f }`)
        // function are named exports too.
        if is_poly && listed && !export_decl {
          let names: Vec<String> = modes
            .iter()
            .filter(|mode| **mode != concrete)
            .map(|mode| emitter::variant_name(&fn_item.js_name(), *mode, concrete))
            .collect();
          if !names.is_empty() {
            statements.push(emitter.export_names_statement(
              oxc_span::Span::new(0, 0),
              &names.iter().map(String::as_str).collect::<Vec<_>>(),
            ));
          }
        }
        emitter.normalize_option_return = saved_normalize;
        emitter.scopes[0] = saved;
      },
      Item::TopLevel(top_level) => {
        emitter.set_resolved(db, file, top_level.id);
        let with = togi_hir::function_body_with_source_map(db, file, top_level.id);
        for (index, stmt) in with.body.statements.iter().enumerate() {
          // A pattern `let`'s following statements are the rest of
          // this body plus the later top-level items' bodies (each
          // top-level statement is its own body, and a later `fn`
          // body may capture the binding).
          let pattern_let = match stmt {
            togi_hir::Statement::Let { pattern, .. } =>
              !matches!(
                with.body.pattern(*pattern),
                togi_hir::Pattern::Bind { .. } | togi_hir::Pattern::Identifier { .. }
              ) || emitter.pattern_is_ctor(*pattern),
            _ => false,
          };
          let use_ctx = pattern_let.then(|| emitter::PatternUseCtx::Following {
            statements: with.body.statements[index + 1 ..].to_vec(),
            tail: with.body.tail,
            bodies: tree.tree.items[item_index + 1 ..]
              .iter()
              .filter_map(|next| match next {
                Item::TopLevel(next_top) =>
                  Some(togi_hir::function_body(db, file, next_top.id).clone()),
                Item::Function(next_fn) =>
                  Some(togi_hir::function_body(db, file, next_fn.id).clone()),
                _ => None,
              })
              .collect(),
          });
          let saved_use_ctx = std::mem::replace(&mut emitter.pattern_use_ctx, use_ctx);
          emitter.lower_statement_into(&with.body, &with.source_map, stmt, &mut statements);
          emitter.pattern_use_ctx = saved_use_ctx;
        }
      },
      Item::Import(import_item) => {
        if let Some(statement) = emitter.lower_import(db, import_item, &tree.source_map) {
          statements.push(statement);
        }
      },
      Item::ExportNamed(named) => {
        if let Some(statement) = emitter.lower_export_named(db, named, &tree.tree, &tree.source_map)
        {
          statements.push(statement);
        }
      },
      Item::ExportAll(all) => {
        if let Some(statement) = emitter.lower_export_all(all, &tree.source_map) {
          statements.push(statement);
        }
      },
      Item::ExportDefault(default_item) => {
        emitter.set_resolved(db, file, default_item.id);
        let with = togi_hir::function_body_with_source_map(db, file, default_item.id);
        statements.extend(emitter.lower_export_default(
          default_item,
          &with.body,
          &with.source_map,
          &tree.source_map,
        ));
      },
      Item::Struct(_)
      | Item::Enum(_)
      | Item::TypeAlias(_)
      | Item::Effect(_)
      | Item::EffectAlias(_)
      | Item::Unsupported(_) => {},
    }
  }

  // The derived/decode string bodies are generated before printing
  // so their cross-module imports join the module imports as real
  // AST (deduplicated against the method imports and each other)
  // and their static none depths join the cached-marker consts
  // emitted right after the imports — never by rewriting printed
  // text, which would corrupt user string literals and the
  // source map's line numbers.
  let mut none_levels = emitter.used_none_levels();
  // The derived helpers share the emitter's import registry, so a
  // helper referenced both directly and through a derived type
  // resolves to one local binding (aliased when a same-named helper
  // from another module was imported first).
  let (derived, helper_imports) = derived_functions(
    db,
    package,
    file,
    &tree.tree,
    &emitter.none_prefix,
    &mut none_levels,
    std::mem::take(&mut emitter.helper_imports),
  );
  emitter.helper_imports = helper_imports;
  let mut helpers = String::new();
  if !emitter.decode_helpers.is_empty() {
    let current = file.path(db).to_owned();
    for (name, ty) in &emitter.decode_helpers.clone() {
      let label = ty.to_string();
      let code_expr = decode_expr(
        db,
        package,
        ty,
        "raw",
        &label,
        &current,
        &mut emitter.helper_imports,
        &emitter.none_prefix,
        &mut none_levels,
      );
      let _ = writeln!(
        helpers,
        "function {name}(raw) {{\n  return {code_expr};\n}}"
      );
    }
  }
  // The directive prologue (maximal leading string literals) lifts
  // out of the user statements so it prints ahead of the synthesized
  // imports below; see `take_directive_prologue`.
  let directives = emitter.take_directive_prologue(&mut statements);
  let mut program: Vec<Statement<'_>> = Vec::new();
  if let Some(statement) = emitter.jsx_import_statement() {
    program.push(statement);
  }
  for (module, names) in emitter.helper_imports.by_module() {
    program.push(emitter.method_import_statement(&module, &names));
  }
  for (source, exported, local) in emitter.variant_imports.clone() {
    program.push(emitter.variant_import_statement(
      oxc_span::Span::new(0, 0),
      &source,
      &exported,
      &local,
    ));
  }
  if let Some(statement) = emitter.std_import_statement() {
    program.push(statement);
  }
  let top_span = oxc_span::Span::new(0, 0);
  for level in &none_levels {
    program.push(emitter.none_const_statement(top_span, *level));
  }
  if emitter.exit_symbol_is_used() {
    program.push(emitter.exit_symbol_statement(top_span));
  }
  program.extend(statements);
  let jsx_preserved = emitter.jsx_preserve && file.kind(db) == togi_syntax::FileKind::Tgx;
  let mut output = print_program(
    &emitter.builder,
    directives,
    program,
    source_text,
    source_owned.len(),
    file.path(db),
    jsx_preserved,
  );
  if let Some(code) = output.code.as_mut() {
    let appended = format!("{derived}{helpers}");
    if !appended.is_empty() {
      let marker = "//# sourceMappingURL=";
      match code.rfind(marker) {
        Some(at) => code.insert_str(at, &appended),
        None => code.push_str(&appended),
      }
    }
  }
  output
}

/// The single name an expression spells (`Name` or a one-segment
/// `Path`), if any.
fn single_name_of(expr: Option<&togi_hir::Expr>) -> Option<String> {
  match expr {
    Some(togi_hir::Expr::Name(name)) => Some(name.clone()),
    Some(togi_hir::Expr::Path(segments)) if segments.len() == 1 => Some(segments[0].clone()),
    _ => None,
  }
}

/// The concrete convention of a declared row (ADR-0007).
fn concrete_of_row(
  db: &dyn Db,
  package: Package,
  row: &togi_types::EffectRow,
) -> togi_types::ConcreteMode {
  togi_types::FnConvention {
    is_async: row
      .effects
      .iter()
      .any(|app| app.is_native() && app.name == "Async"),
    is_ctl: row
      .effects
      .iter()
      .any(|app| togi_types::effect_has_ctl(db, package, &app.decl)),
    enclosing: false,
  }
  .concrete()
}

/// The module-wide variant plan (ADR-0007, ticket 03): which
/// variants of each same-module polymorphic function this module
/// needs, each body's named-polymorphic references, and the
/// variant of each top-level alias initializer.
struct VariantPlan {
  /// Modes to emit per same-module item index.
  needed: BTreeMap<u32, BTreeSet<togi_types::ConcreteMode>>,
  /// Declared-row concrete convention per function item index.
  concrete: BTreeMap<u32, togi_types::ConcreteMode>,
  /// Per item index: expression arena index -> polymorphic target.
  targets: BTreeMap<u32, BTreeMap<u32, PolyTarget>>,
  /// `(item index, initializer expression)` -> alias variant.
  alias_inits: BTreeMap<(u32, u32), togi_types::ConcreteMode>,
  /// Alias-at-two-conventions diagnostics.
  diagnostics: Vec<Diagnostic>,
}

impl VariantPlan {
  fn targets_map(&self) -> BTreeMap<u32, BTreeMap<u32, PolyTarget>> {
    self.targets.clone()
  }
}

/// Import information for one import binding: enough to name its
/// polymorphic variants.
#[derive(Clone)]
struct ImportInfo {
  source: String,
  exported: String,
  concrete: togi_types::ConcreteMode,
  is_poly: bool,
}

/// The join of the conventions of every function row in `ty`,
/// for the variant plan (see `Emitter::convention_of_type`).
fn convention_of_type_at(
  db: &dyn Db,
  package: Package,
  ty: &togi_types::Type,
) -> togi_types::FnConvention {
  let join = |a: &mut togi_types::FnConvention, b: togi_types::FnConvention| {
    a.is_async |= b.is_async;
    a.is_ctl |= b.is_ctl;
    a.enclosing |= b.enclosing;
  };
  match ty.data() {
    togi_types::TypeData::Function {
      params,
      ret,
      effects,
    } => {
      let mut joined = togi_types::FnConvention {
        is_async: effects
          .effects
          .iter()
          .any(|app| app.is_native() && app.name == "Async"),
        is_ctl: effects
          .effects
          .iter()
          .any(|app| togi_types::effect_has_ctl(db, package, &app.decl)),
        enclosing: effects
          .vars
          .iter()
          .any(|var| matches!(var, togi_types::EffectVar::Param { .. })),
      };
      for param in params {
        let c = convention_of_type_at(db, package, param);
        join(&mut joined, c);
      }
      let c = convention_of_type_at(db, package, ret);
      join(&mut joined, c);
      joined
    },
    togi_types::TypeData::Array(elem) | togi_types::TypeData::Set(elem) =>
      convention_of_type_at(db, package, elem),
    togi_types::TypeData::Promise(inner) => convention_of_type_at(db, package, inner),
    togi_types::TypeData::Map(key, value) => {
      let mut joined = convention_of_type_at(db, package, key);
      let c = convention_of_type_at(db, package, value);
      join(&mut joined, c);
      joined
    },
    togi_types::TypeData::Tuple(elems) | togi_types::TypeData::Union(elems) => {
      let mut joined = togi_types::FnConvention::default();
      for elem in elems {
        let c = convention_of_type_at(db, package, elem);
        join(&mut joined, c);
      }
      joined
    },
    togi_types::TypeData::Record { fields, .. } => {
      let mut joined = togi_types::FnConvention::default();
      for (_, field_ty) in fields {
        let c = convention_of_type_at(db, package, field_ty);
        join(&mut joined, c);
      }
      joined
    },
    togi_types::TypeData::Nominal { args, .. } => {
      let mut joined = togi_types::FnConvention::default();
      for arg in args {
        let c = convention_of_type_at(db, package, arg);
        join(&mut joined, c);
      }
      joined
    },
    _ => togi_types::FnConvention::default(),
  }
}

/// Computes the variant plan for one module (see [`VariantPlan`]).
/// One body's references for the variant fixpoint.
struct BodyRefs {
  refs: Vec<(u32, togi_types::FnConvention)>,
  alias_uses: Vec<(String, togi_types::FnConvention)>,
}

/// Whether a recorded method value names an effect-polymorphic
/// method (its declaring item found by JavaScript name).
fn method_value_is_poly(db: &dyn Db, package: Package, value: &togi_types::MethodValue) -> bool {
  let Some(origin) = togi_db::package_file(db, package, value.module.clone()) else {
    return false;
  };
  let origin_tree = togi_hir::module_item_tree(db, origin);
  origin_tree.items.iter().any(|origin_item| {
    matches!(origin_item, Item::Function(f)
      if f.js_name() == value.js_name
        && crate::emitter::signature_is_poly(db, package, origin, f.id))
  })
}

#[allow(
  clippy::too_many_lines,
  reason = "the plan passes bundled like the module emission gate"
)]
fn variant_plan(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
) -> VariantPlan {
  use togi_types::ConcreteMode;
  // Same-module polymorphic functions and methods, by name.
  let mut local_poly: BTreeMap<String, (u32, String, ConcreteMode)> = BTreeMap::new();
  let mut method_item_by_js: BTreeMap<String, u32> = BTreeMap::new();
  let mut concrete: BTreeMap<u32, ConcreteMode> = BTreeMap::new();
  let mut is_poly_item: BTreeMap<u32, bool> = BTreeMap::new();
  let mut exported_all: BTreeSet<u32> = BTreeSet::new();
  for (index, item) in tree.items.iter().enumerate() {
    let Item::Function(fn_item) = item else {
      continue;
    };
    let idx = u32::try_from(index).unwrap_or(u32::MAX);
    let row = togi_types::fn_effect_row(db, package, file, fn_item.id);
    let mode = concrete_of_row(db, package, &row);
    concrete.insert(idx, mode);
    is_poly_item.insert(
      idx,
      crate::emitter::signature_is_poly(db, package, file, fn_item.id),
    );
    method_item_by_js.insert(fn_item.js_name(), idx);
    if is_poly_item[&idx] && !fn_item.is_method() {
      local_poly.insert(fn_item.name.clone(), (idx, fn_item.js_name(), mode));
    }
    let listed = tree.items.iter().any(|other| {
      matches!(other, Item::ExportNamed(named) if named.source.is_none()
        && named.specifiers.iter().any(|sp| sp.name == fn_item.name || sp.name == fn_item.js_name()))
    });
    if fn_item.is_exported_value(tree) || listed {
      exported_all.insert(idx);
    }
  }
  // Default-exported polymorphic functions emit every join too.
  for item in &tree.items {
    if let Item::ExportDefault(default_item) = item {
      let body = togi_hir::function_body(db, file, default_item.id);
      if let Some(tail) = body.tail
        && let Some(name) = single_name_of(body.exprs.get(tail.index()))
        && let Some((idx, _, _)) = local_poly.get(&name)
      {
        exported_all.insert(*idx);
      }
    }
  }
  // Import bindings and namespace modules.
  let mut import_infos: BTreeMap<String, ImportInfo> = BTreeMap::new();
  let mut namespaces: BTreeMap<String, SourceFile> = BTreeMap::new();
  for item in &tree.items {
    let Item::Import(import_item) = item else {
      continue;
    };
    let Some(source) = import_item.source.as_deref() else {
      continue;
    };
    for binding in &import_item.bindings {
      if let Some(module) =
        togi_types::signatures::namespace_module(db, package, tree, file, &binding.local)
      {
        namespaces.insert(binding.local.clone(), module);
      }
      if binding.kind == togi_hir::ImportBindingKind::Namespace {
        continue;
      }
      let info = import_info_for(db, package, file, source, binding);
      if let Some(info) = info
        && info.is_poly
      {
        import_infos.insert(binding.local.clone(), info);
      }
    }
  }
  // Top-level alias names, folded in source order (the last
  // binding wins), as the old marking walk did.
  let mut top_alias_names: BTreeSet<String> = BTreeSet::new();
  {
    let mut known_poly: BTreeSet<String> = local_poly.keys().cloned().collect();
    known_poly.extend(import_infos.keys().cloned());
    for item in &tree.items {
      let Item::TopLevel(top_level) = item else {
        continue;
      };
      let top_body = togi_hir::function_body(db, file, top_level.id);
      let top_types = togi_types::infer_body(db, package, file, top_level.id);
      for statement in &top_body.statements {
        let togi_hir::Statement::Let {
          pattern,
          init,
          ty: None,
          ..
        } = statement
        else {
          continue;
        };
        let Some(name) = (match top_body.patterns.get(pattern.index()) {
          Some(
            togi_hir::Pattern::Bind { name, .. } | togi_hir::Pattern::Identifier { name, .. },
          ) => Some(name.clone()),
          _ => None,
        }) else {
          continue;
        };
        let denotes_poly = match top_body.exprs.get(init.index()) {
          Some(togi_hir::Expr::Name(value)) => known_poly.contains(value),
          Some(togi_hir::Expr::Path(segments)) =>
            segments.len() == 1 && known_poly.contains(&segments[0]),
          Some(togi_hir::Expr::Member { object, name }) => {
            // A method value (`bx.app`) denotes the polymorphic
            // method inference recorded for this initializer.
            let method_value_poly = top_types
              .method_values
              .iter()
              .any(|(id, value)| *id == *init && method_value_is_poly(db, package, value));
            method_value_poly
              || matches!(top_body.exprs.get(object.index()), Some(togi_hir::Expr::Name(ns))
              if !namespaces.get(ns).is_none_or(|module| {
                let mut visited = BTreeSet::new();
                let Some((origin_file, origin_name)) = togi_types::signatures::export_origin(
                  db, package, *module, name, &mut visited,
                ) else { return false };
                let origin_tree = togi_hir::module_item_tree(db, origin_file);
                !origin_tree.items.iter().any(|origin_item| {
                  matches!(origin_item, Item::Function(f) if !f.is_method() && f.name == origin_name
                    && crate::emitter::signature_is_poly(db, package, origin_file, f.id))
                })
              }))
          },
          _ => false,
        };
        if denotes_poly {
          known_poly.insert(name.clone());
          top_alias_names.insert(name);
        } else {
          known_poly.remove(&name);
          top_alias_names.remove(&name);
        }
      }
    }
  }

  // Per-body analysis.
  let mut targets: BTreeMap<u32, BTreeMap<u32, PolyTarget>> = BTreeMap::new();
  let mut body_refs: BTreeMap<u32, BodyRefs> = BTreeMap::new();
  // Top-level alias definitions: name -> (item index, init expr index, target item, init alias).
  let mut alias_defs: BTreeMap<String, (u32, u32, Option<u32>, Option<String>)> = BTreeMap::new();
  for (index, item) in tree.items.iter().enumerate() {
    let idx = u32::try_from(index).unwrap_or(u32::MAX);
    let item_id = item.id();
    let body = togi_hir::function_body(db, file, item_id);
    let resolved = togi_hir::resolve_body(db, package, file, item_id);
    let types = togi_types::infer_body(db, package, file, item_id);
    let expr_resolved: BTreeMap<u32, togi_hir::ResolvedExpr> = resolved
      .exprs
      .iter()
      .map(|(id, r)| (id.0, r.clone()))
      .collect();
    let classified: BTreeMap<togi_hir::PatternId, togi_hir::ResolvedPattern> =
      resolved.patterns.iter().cloned().collect();
    let analysis = analyze_body_poly_refs(&BodyAnalysisInput {
      db,
      package,
      body,
      expr_resolved: &expr_resolved,
      classified: &classified,
      value_conventions: &types
        .value_conventions
        .iter()
        .map(|(id, vc)| (id.0, *vc))
        .collect(),
      method_values: &types
        .method_values
        .iter()
        .map(|(id, value)| (id.0, value.clone()))
        .collect(),
      local_poly: &local_poly,
      import_infos: &import_infos,
      namespaces: &namespaces,
      top_alias_names: &top_alias_names,
    });
    // Callee -> call map for this body.
    let mut callee_to_call: BTreeMap<u32, u32> = BTreeMap::new();
    for (expr_index, expr) in body.exprs.iter().enumerate() {
      if let togi_hir::Expr::Call { callee, .. } = expr {
        callee_to_call.insert(callee.0, u32::try_from(expr_index).unwrap_or(u32::MAX));
      }
    }
    let call_convs: BTreeMap<u32, togi_types::FnConvention> = types
      .call_conventions
      .iter()
      .map(|(id, c)| (id.0, *c))
      .collect();
    let value_convs: BTreeMap<u32, togi_types::ValueConvention> = types
      .value_conventions
      .iter()
      .map(|(id, vc)| (id.0, *vc))
      .collect();
    let expr_types_map: BTreeMap<u32, togi_types::Type> = types
      .expr_types
      .iter()
      .map(|(id, ty)| (id.0, ty.clone()))
      .collect();
    let convention_at = |expr_idx: u32, is_callee: bool| -> togi_types::FnConvention {
      // A named polymorphic target resolves by the join of its
      // whole instantiated signature (see `Emitter::call_mode`).
      if analysis.targets.contains_key(&expr_idx)
        && let Some(ty) = expr_types_map.get(&expr_idx)
      {
        return convention_of_type_at(db, package, ty);
      }
      if is_callee
        && let Some(call_idx) = callee_to_call.get(&expr_idx)
        && let Some(conv) = call_convs.get(call_idx)
      {
        return *conv;
      }
      if let Some(vc) = value_convs.get(&expr_idx) {
        return vc.slot.unwrap_or(vc.own);
      }
      // Fall back to the target's concrete bits.
      analysis
        .targets
        .get(&expr_idx)
        .map_or_else(togi_types::FnConvention::default, |target| {
          let concrete = target.concrete();
          togi_types::FnConvention {
            is_async: concrete.is_async(),
            is_ctl: concrete.is_ctl(),
            enclosing: false,
          }
        })
    };
    let mut refs: Vec<(u32, togi_types::FnConvention)> = Vec::new();
    for (expr_idx, target) in &analysis.targets {
      let target_item = match target {
        PolyTarget::Local { base, .. } => method_item_by_js.get(base).copied(),
        PolyTarget::Method {
          js_name, module, ..
        } if *module == file.path(db) => method_item_by_js.get(js_name).copied(),
        _ => None,
      };
      if let Some(target_item) = target_item {
        let is_callee = callee_to_call.contains_key(expr_idx);
        refs.push((target_item, convention_at(*expr_idx, is_callee)));
      }
    }
    // Alias uses at a top-level alias initializer are not uses for
    // mode purposes: the receiving alias's mode flows back instead.
    let mut alias_init_exprs: BTreeSet<u32> = BTreeSet::new();
    if let Item::TopLevel(_) = item {
      for statement in &body.statements {
        if let togi_hir::Statement::Let {
          pattern,
          init,
          ty: None,
          ..
        } = statement
          && let Some(name) = (match body.patterns.get(pattern.index()) {
            Some(
              togi_hir::Pattern::Bind { name, .. } | togi_hir::Pattern::Identifier { name, .. },
            ) => Some(name.clone()),
            _ => None,
          })
        {
          let init_idx = init.0;
          let target_item = match analysis.targets.get(&init_idx) {
            Some(PolyTarget::Local { base, .. }) => method_item_by_js.get(base).copied(),
            Some(PolyTarget::Method {
              js_name, module, ..
            }) if *module == file.path(db) => method_item_by_js.get(js_name).copied(),
            _ => None,
          };
          let init_alias = match body.exprs.get(init.index()) {
            Some(togi_hir::Expr::Name(n)) if top_alias_names.contains(n) => Some(n.clone()),
            Some(togi_hir::Expr::Path(segments))
              if segments.len() == 1 && top_alias_names.contains(&segments[0]) =>
              Some(segments[0].clone()),
            _ => None,
          };
          if target_item.is_some() || init_alias.is_some() {
            alias_init_exprs.insert(init_idx);
            alias_defs.insert(name, (idx, init_idx, target_item, init_alias));
          } else {
            alias_defs.remove(&name);
          }
        }
      }
    }
    let mut alias_uses: Vec<(String, togi_types::FnConvention)> = Vec::new();
    for expr_idx in &analysis.alias_uses {
      if alias_init_exprs.contains(expr_idx) {
        continue;
      }
      if let Some(name) = single_name_of(body.exprs.get(*expr_idx as usize)) {
        let is_callee = callee_to_call.contains_key(expr_idx);
        alias_uses.push((name, convention_at(*expr_idx, is_callee)));
      }
    }
    targets.insert(idx, analysis.targets.clone());
    body_refs.insert(idx, BodyRefs { refs, alias_uses });
  }

  // The fixpoint over needed variants and alias modes.
  let joins_of = |concrete_mode: ConcreteMode| -> BTreeSet<ConcreteMode> {
    ConcreteMode::ALL
      .iter()
      .map(|mode| concrete_mode.join(*mode))
      .collect()
  };
  let mut needed: BTreeMap<u32, BTreeSet<ConcreteMode>> = BTreeMap::new();
  for (idx, poly) in &is_poly_item {
    if *poly {
      let mut modes = BTreeSet::new();
      modes.insert(concrete[idx]);
      if exported_all.contains(idx) {
        modes = joins_of(concrete[idx]);
      }
      needed.insert(*idx, modes);
    }
  }
  let mut alias_modes: BTreeMap<String, BTreeSet<ConcreteMode>> = BTreeMap::new();
  loop {
    let mut changed = false;
    for (idx, refs) in &body_refs {
      let ctx_modes: Vec<ConcreteMode> = if is_poly_item.get(idx).copied().unwrap_or(false) {
        needed
          .get(idx)
          .map_or_else(Vec::new, |modes| modes.iter().copied().collect())
      } else if let Some(mode) = concrete.get(idx) {
        vec![*mode]
      } else {
        vec![ConcreteMode::Direct]
      };
      for (target_item, convention) in &refs.refs {
        let Some(modes) = needed.get_mut(target_item) else {
          continue;
        };
        for ctx in &ctx_modes {
          if modes.insert(convention.effective(*ctx)) {
            changed = true;
          }
        }
      }
      for (alias_name, convention) in &refs.alias_uses {
        let entry = alias_modes.entry(alias_name.clone()).or_default();
        for ctx in &ctx_modes {
          if entry.insert(convention.effective(*ctx)) {
            changed = true;
          }
        }
      }
    }
    // Alias chains: an initializer alias takes the receiving
    // alias's modes.
    for (name, (_, _, _, init_alias)) in &alias_defs {
      if let Some(init_alias) = init_alias
        && let Some(modes) = alias_modes.get(name).cloned()
      {
        let entry = alias_modes.entry(init_alias.clone()).or_default();
        for mode in modes {
          if entry.insert(mode) {
            changed = true;
          }
        }
      }
    }
    // A named target flows into its alias initializer at the
    // alias's mode.
    for (name, (_, _, target_item, _)) in &alias_defs {
      if let Some(target_item) = target_item
        && let Some(modes) = needed.get_mut(target_item)
      {
        let alias_set = alias_modes.get(name).cloned().unwrap_or_default();
        for mode in alias_set {
          if modes.insert(mode) {
            changed = true;
          }
        }
      }
    }
    if !changed {
      break;
    }
  }

  // Alias initializer variants and diagnostics.
  let mut alias_inits: BTreeMap<(u32, u32), ConcreteMode> = BTreeMap::new();
  let mut diagnostics: Vec<Diagnostic> = Vec::new();

  for (name, (item_idx, init_idx, target_item, init_alias)) in &alias_defs {
    let modes = alias_modes.get(name).cloned().unwrap_or_default();
    let mode = if modes.len() == 1 {
      modes.iter().copied().next().expect("one mode")
    } else if modes.is_empty() {
      target_item.map_or(ConcreteMode::Direct, |target| concrete[&target])
    } else {
      // Two conventions through one alias: one emitted value
      // cannot serve both (ADR-0007).
      let mut sorted: Vec<&str> = modes.iter().map(|m| m.suffix()).collect();
      sorted.sort_unstable();
      let range = alias_init_range(db, file, tree, *item_idx, *init_idx);
      diagnostics.push(
        Diagnostic::new(
          togi_db::EFFECT_MISMATCH_CODE,
          format!(
            "`{name}` is used at multiple calling conventions ({}); a `let` alias \
             has one row for all its uses, so call the function directly at each site",
            sorted.join(", ")
          ),
          range,
        )
        .with_hint("call the function directly at each use instead of through the alias"),
      );
      modes
        .iter()
        .copied()
        .reduce(togi_types::ConcreteMode::join)
        .unwrap_or(ConcreteMode::Direct)
    };
    let _ = init_alias;
    alias_inits.insert((*item_idx, *init_idx), mode);
  }

  VariantPlan {
    needed,
    concrete,
    targets,
    alias_inits,
    diagnostics,
  }
}

/// The source range of expression `init_idx` in item `item_idx`'s
/// body, for alias diagnostics.
fn alias_init_range(
  db: &dyn Db,
  file: SourceFile,
  tree: &togi_hir::ModuleItemTree,
  item_idx: u32,
  init_idx: u32,
) -> togi_syntax::TextRange {
  let Some(item) = tree.items.get(item_idx as usize) else {
    return togi_syntax::TextRange::empty(togi_syntax::TextSize::from(0));
  };
  let with = togi_hir::function_body_with_source_map(db, file, item.id());
  with
    .source_map
    .expr_ranges
    .get(init_idx as usize)
    .copied()
    .unwrap_or_else(|| togi_syntax::TextRange::empty(togi_syntax::TextSize::from(0)))
}

/// The import information for one binding, when its origin function
/// is effect-polymorphic.
fn import_info_for(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  source: &str,
  binding: &togi_hir::ImportBinding,
) -> Option<ImportInfo> {
  if let Some(target) = togi_types::signatures::target_module(db, package, file.path(db), source) {
    let imported = if binding.kind == togi_hir::ImportBindingKind::Default {
      "default"
    } else {
      &binding.imported
    };
    let (origin_file, origin_name) =
      togi_types::signatures::export_origin(db, package, target, imported, &mut BTreeSet::new())?;
    let origin_tree = togi_hir::module_item_tree(db, origin_file);
    for origin_item in &origin_tree.items {
      if let Item::Function(f) = origin_item
        && !f.is_method()
        && f.name == origin_name
      {
        let row = togi_types::fn_effect_row(db, package, origin_file, f.id);
        return Some(ImportInfo {
          source: source.to_owned(),
          exported: if binding.kind == togi_hir::ImportBindingKind::Default {
            origin_name
          } else {
            binding.imported.clone()
          },
          concrete: concrete_of_row(db, package, &row),
          is_poly: crate::emitter::signature_is_poly(db, package, origin_file, f.id),
        });
      }
    }
    return None;
  }
  // A bare (package) specifier: the `@togi` tag type carries the row.
  let ty = togi_types::bare_pkg_fn_type(db, package, source, &binding.imported)?;
  let row = ty.effect_row()?;
  Some(ImportInfo {
    source: source.to_owned(),
    exported: binding.imported.clone(),
    concrete: concrete_of_row(db, package, &row),
    is_poly: type_has_effect_var(&ty),
  })
}

/// Whether `ty` mentions any rigid effect parameter in any of
/// its function rows (for bare-package tag types, whose owner
/// keys are the package's, not this module's).
fn type_has_effect_var(ty: &togi_types::Type) -> bool {
  match ty.data() {
    togi_types::TypeData::Function {
      params,
      ret,
      effects,
    } =>
      !effects.vars.is_empty() || params.iter().any(type_has_effect_var) || type_has_effect_var(ret),
    togi_types::TypeData::Array(elem) | togi_types::TypeData::Set(elem) =>
      type_has_effect_var(elem),
    togi_types::TypeData::Promise(inner) => type_has_effect_var(inner),
    togi_types::TypeData::Map(key, value) => type_has_effect_var(key) || type_has_effect_var(value),
    togi_types::TypeData::Tuple(elems) | togi_types::TypeData::Union(elems) =>
      elems.iter().any(type_has_effect_var),
    togi_types::TypeData::Record { fields, .. } =>
      fields.iter().any(|(_, ty)| type_has_effect_var(ty)),
    togi_types::TypeData::Nominal { args, .. } => args.iter().any(type_has_effect_var),
    _ => false,
  }
}

/// One body's polymorphic-reference analysis.
struct BodyAnalysisInput<'a> {
  db: &'a dyn Db,
  package: Package,
  body: &'a togi_hir::Body,
  expr_resolved: &'a BTreeMap<u32, togi_hir::ResolvedExpr>,
  classified: &'a BTreeMap<togi_hir::PatternId, togi_hir::ResolvedPattern>,
  value_conventions: &'a BTreeMap<u32, togi_types::ValueConvention>,
  method_values: &'a BTreeMap<u32, togi_types::MethodValue>,
  local_poly: &'a BTreeMap<String, (u32, String, togi_types::ConcreteMode)>,
  import_infos: &'a BTreeMap<String, ImportInfo>,
  namespaces: &'a BTreeMap<String, SourceFile>,
  top_alias_names: &'a BTreeSet<String>,
}

struct BodyAnalysis {
  targets: BTreeMap<u32, PolyTarget>,
  alias_uses: Vec<u32>,
}

#[derive(Clone, Copy)]
enum BindKind {
  Plain,
  /// A local `fn` whose own row carries an effect parameter (its
  /// own or an enclosing function's): only these name variants.
  LocalFn(togi_types::ConcreteMode),
}

/// The scope-aware walk recording references to effect-polymorphic
/// named functions in one body: unshadowed top-level/imported
/// function names, namespace members, polymorphic methods, and
/// local `fn`s, plus uses of top-level aliases.
#[allow(
  clippy::too_many_lines,
  reason = "one walk arm per expression/statement form, like the other analysis walks"
)]
fn analyze_body_poly_refs(input: &BodyAnalysisInput<'_>) -> BodyAnalysis {
  struct Walk<'b> {
    db: &'b dyn Db,
    package: Package,
    body: &'b togi_hir::Body,
    classified: BTreeMap<togi_hir::PatternId, togi_hir::ResolvedPattern>,
    value_conventions: &'b BTreeMap<u32, togi_types::ValueConvention>,
    local_poly: &'b BTreeMap<String, (u32, String, togi_types::ConcreteMode)>,
    import_infos: &'b BTreeMap<String, ImportInfo>,
    namespaces: &'b BTreeMap<String, SourceFile>,
    top_alias_names: &'b BTreeSet<String>,
    targets: BTreeMap<u32, PolyTarget>,
    alias_uses: Vec<u32>,
    scopes: Vec<BTreeMap<String, BindKind>>,
  }

  impl Walk<'_> {
    fn lookup(&self, name: &str) -> Option<BindKind> {
      self
        .scopes
        .iter()
        .rev()
        .find_map(|scope| scope.get(name).copied())
    }

    fn locally_bound(&self, name: &str) -> bool {
      self.scopes.iter().any(|scope| scope.contains_key(name))
    }

    fn bind(&mut self, name: &str, kind: BindKind) {
      if let Some(scope) = self.scopes.last_mut() {
        scope.insert(name.to_owned(), kind);
      }
    }

    fn pattern_names(&self, pattern: togi_hir::PatternId) -> Vec<String> {
      let mut binds = Vec::new();
      crate::patterns::pattern_binds(self.body, pattern, &self.classified, &mut binds, 0);
      binds.into_iter().map(|(name, _)| name).collect()
    }

    fn bind_pattern(&mut self, pattern: togi_hir::PatternId) {
      for name in self.pattern_names(pattern) {
        self.bind(&name, BindKind::Plain);
      }
    }

    fn bind_params(&mut self, params: &[togi_hir::Param]) {
      for param in params {
        self.bind(&param.name, BindKind::Plain);
        if let Some(pattern) = param.pattern {
          self.bind_pattern(pattern);
        }
      }
    }

    /// Records the named-polymorphic target (or top-level alias
    /// use) of the name/path expression `id`.
    fn record_name(&mut self, id: togi_hir::ExprId, name: &str) {
      let index = id.0;
      match self.lookup(name) {
        Some(BindKind::LocalFn(concrete)) => {
          self.targets.insert(index, PolyTarget::LocalFn {
            name: name.to_owned(),
            concrete,
          });
        },
        Some(BindKind::Plain) => {},
        None =>
          if let Some((_, base, concrete)) = self.local_poly.get(name) {
            self.targets.insert(index, PolyTarget::Local {
              base: base.clone(),
              concrete: *concrete,
            });
          } else if let Some(info) = self.import_infos.get(name) {
            self.targets.insert(index, PolyTarget::Import {
              local: name.to_owned(),
              source: info.source.clone(),
              exported: info.exported.clone(),
              concrete: info.concrete,
            });
          } else if self.top_alias_names.contains(name) {
            self.alias_uses.push(index);
          },
      }
    }

    /// Whether `object.name` names a polymorphic export of the
    /// namespace module `object`'s name imports.
    fn namespace_member(&self, object: togi_hir::ExprId, name: &str) -> Option<PolyTarget> {
      let Some(togi_hir::Expr::Name(ns)) = self.body.exprs.get(object.index()) else {
        return None;
      };
      if self.locally_bound(ns) {
        return None;
      }
      let module = self.namespaces.get(ns)?;
      let mut visited = BTreeSet::new();
      let (origin_file, origin_name) =
        togi_types::signatures::export_origin(self.db, self.package, *module, name, &mut visited)?;
      let origin_tree = togi_hir::module_item_tree(self.db, origin_file);
      origin_tree
        .items
        .iter()
        .find_map(|origin_item| match origin_item {
          Item::Function(f) if !f.is_method() && f.name == origin_name => {
            let row = togi_types::fn_effect_row(self.db, self.package, origin_file, f.id);
            crate::emitter::signature_is_poly(self.db, self.package, origin_file, f.id).then_some(
              PolyTarget::NsMember {
                member: name.to_owned(),
                concrete: concrete_of_row(self.db, self.package, &row),
              },
            )
          },
          _ => None,
        })
    }

    fn prebind_local_fns(&mut self, statements: &[togi_hir::Statement]) {
      for statement in statements {
        if let togi_hir::Statement::LocalFn { name, definition } = statement {
          let own = self
            .value_conventions
            .get(&definition.0)
            .map_or_else(togi_types::FnConvention::default, |vc| vc.own);
          let kind = if own.enclosing {
            BindKind::LocalFn(own.concrete())
          } else {
            BindKind::Plain
          };
          self.bind(name, kind);
        }
      }
    }

    fn walk_block(
      &mut self,
      statements: &[togi_hir::Statement],
      tail: Option<togi_hir::ExprId>,
      depth: usize,
    ) {
      self.scopes.push(BTreeMap::new());
      self.prebind_local_fns(statements);
      for statement in statements {
        self.walk_statement(statement, depth);
      }
      if let Some(tail) = tail {
        self.walk_expr(tail, depth);
      }
      self.scopes.pop();
    }

    fn walk_statement(&mut self, statement: &togi_hir::Statement, depth: usize) {
      if depth > 512 {
        return;
      }
      match statement.clone() {
        togi_hir::Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          self.walk_expr(init, depth + 1);
          if let Some(else_block) = else_block {
            self.walk_expr(else_block, depth + 1);
          }
          self.bind_pattern(pattern);
        },
        togi_hir::Statement::Assign { target, value, .. } => {
          self.walk_expr(target, depth + 1);
          self.walk_expr(value, depth + 1);
        },
        togi_hir::Statement::Expr(id) | togi_hir::Statement::Return(Some(id)) => {
          self.walk_expr(id, depth + 1);
        },
        togi_hir::Statement::Return(None)
        | togi_hir::Statement::Break
        | togi_hir::Statement::Continue
        | togi_hir::Statement::Unsupported { .. } => {},
        togi_hir::Statement::LocalFn { definition, .. } => {
          self.walk_expr(definition, depth + 1);
        },
        togi_hir::Statement::For {
          pattern,
          iterable,
          body: loop_body,
        } => {
          match iterable {
            togi_hir::ForIterable::Expr(id) => self.walk_expr(id, depth + 1),
            togi_hir::ForIterable::Range { start, end, .. } => {
              self.walk_expr(start, depth + 1);
              self.walk_expr(end, depth + 1);
            },
          }
          self.scopes.push(BTreeMap::new());
          self.bind_pattern(pattern);
          self.walk_expr(loop_body, depth + 1);
          self.scopes.pop();
        },
        togi_hir::Statement::While {
          condition,
          body: loop_body,
        } => match condition {
          togi_hir::IfCondition::Expr(id) => {
            self.walk_expr(id, depth + 1);
            self.walk_expr(loop_body, depth + 1);
          },
          togi_hir::IfCondition::Let { pattern, value } => {
            self.walk_expr(value, depth + 1);
            self.scopes.push(BTreeMap::new());
            self.bind_pattern(pattern);
            self.walk_expr(loop_body, depth + 1);
            self.scopes.pop();
          },
        },
      }
    }

    fn walk_expr(&mut self, id: togi_hir::ExprId, depth: usize) {
      if depth > 512 {
        return;
      }
      let Some(expr) = self.body.exprs.get(id.index()).cloned() else {
        return;
      };
      match expr {
        togi_hir::Expr::Name(name) => self.record_name(id, &name),
        togi_hir::Expr::Path(segments) =>
          if segments.len() == 1 {
            self.record_name(id, &segments[0]);
          },
        togi_hir::Expr::Member { object, name } => {
          if let Some(target) = self.namespace_member(object, &name) {
            self.targets.insert(id.0, target);
          }
          self.walk_expr(object, depth + 1);
        },
        togi_hir::Expr::Binary { left, right, .. } | togi_hir::Expr::Pipe { left, right } => {
          self.walk_expr(left, depth + 1);
          self.walk_expr(right, depth + 1);
        },
        togi_hir::Expr::Unary { arg, .. }
        | togi_hir::Expr::Try(arg)
        | togi_hir::Expr::Propagate(arg)
        | togi_hir::Expr::Await(arg)
        | togi_hir::Expr::Spread(arg)
        | togi_hir::Expr::Unsafe(arg) => self.walk_expr(arg, depth + 1),
        togi_hir::Expr::Return(value) =>
          if let Some(value) = value {
            self.walk_expr(value, depth + 1);
          },
        togi_hir::Expr::Array(elements) | togi_hir::Expr::Tuple(elements) => {
          for element in elements {
            self.walk_expr(element, depth + 1);
          }
        },
        togi_hir::Expr::Record { fields } =>
          for field in fields {
            self.walk_expr(field.value(), depth + 1);
          },
        togi_hir::Expr::Template { exprs, tag, .. } =>
          for expr in tag.iter().copied().chain(exprs.iter().copied()) {
            self.walk_expr(expr, depth + 1);
          },
        togi_hir::Expr::If {
          condition,
          then_branch,
          else_branch,
        } => {
          let extra = match condition {
            togi_hir::IfCondition::Expr(condition) => {
              self.walk_expr(condition, depth + 1);
              None
            },
            togi_hir::IfCondition::Let { pattern, value } => {
              self.walk_expr(value, depth + 1);
              Some(pattern)
            },
          };
          let pushed = extra.is_some();
          if pushed {
            self.scopes.push(BTreeMap::new());
          }
          if let Some(pattern) = extra {
            self.bind_pattern(pattern);
          }
          self.walk_expr(then_branch, depth + 1);
          if let Some(else_branch) = else_branch {
            self.walk_expr(else_branch, depth + 1);
          }
          if pushed {
            self.scopes.pop();
          }
        },
        togi_hir::Expr::Range { start, end, .. } => {
          self.walk_expr(start, depth + 1);
          self.walk_expr(end, depth + 1);
        },
        togi_hir::Expr::New { callee, args } => {
          self.walk_expr(callee, depth + 1);
          for arg in args {
            self.walk_expr(arg, depth + 1);
          }
        },
        togi_hir::Expr::Index { object, index } => {
          self.walk_expr(object, depth + 1);
          self.walk_expr(index, depth + 1);
        },
        togi_hir::Expr::Match { subject, arms } => {
          self.walk_expr(subject, depth + 1);
          for arm in arms {
            self.scopes.push(BTreeMap::new());
            self.bind_pattern(arm.pattern);
            if let Some(guard) = arm.guard {
              self.walk_expr(guard, depth + 1);
            }
            self.walk_expr(arm.body, depth + 1);
            self.scopes.pop();
          }
        },
        togi_hir::Expr::Call { callee, args, .. } => {
          self.walk_expr(callee, depth + 1);
          for arg in args {
            let value = match arg {
              togi_hir::CallArg::Positional(value)
              | togi_hir::CallArg::Spread(value)
              | togi_hir::CallArg::Named { value, .. } => value,
            };
            self.walk_expr(value, depth + 1);
          }
        },
        togi_hir::Expr::Closure { params, body, .. } => {
          self.scopes.push(BTreeMap::new());
          self.bind_params(&params);
          self.walk_expr(body, depth + 1);
          self.scopes.pop();
        },
        togi_hir::Expr::Handle { expr, clauses } => {
          self.walk_expr(expr, depth + 1);
          for clause in clauses {
            let (params, clause_body) = match clause {
              togi_hir::HandlerClause::Operation { params, body, .. }
              | togi_hir::HandlerClause::Return { params, body } => (params, body),
            };
            self.scopes.push(BTreeMap::new());
            self.bind_params(&params);
            self.walk_expr(clause_body, depth + 1);
            self.scopes.pop();
          }
        },
        togi_hir::Expr::Jsx {
          tag,
          attributes,
          children,
        } => {
          if let togi_hir::JsxTag::Component(component) = tag {
            self.walk_expr(component, depth + 1);
          }
          for attribute in attributes {
            self.walk_expr(attribute.value(), depth + 1);
          }
          for child in children {
            self.walk_expr(child, depth + 1);
          }
        },
        togi_hir::Expr::Block { statements, tail } => {
          self.walk_block(&statements, tail, depth + 1);
        },
        togi_hir::Expr::StringLiteral(_)
        | togi_hir::Expr::NumberLiteral(_)
        | togi_hir::Expr::BooleanLiteral(_)
        | togi_hir::Expr::Break
        | togi_hir::Expr::Continue
        | togi_hir::Expr::ImportMeta
        | togi_hir::Expr::Unsupported { .. } => {},
      }
    }
  }

  let mut walk = Walk {
    db: input.db,
    package: input.package,
    body: input.body,
    classified: input.classified.clone(),
    value_conventions: input.value_conventions,
    local_poly: input.local_poly,
    import_infos: input.import_infos,
    namespaces: input.namespaces,
    top_alias_names: input.top_alias_names,
    targets: BTreeMap::new(),
    alias_uses: Vec::new(),
    scopes: vec![BTreeMap::new()],
  };
  walk.bind_params(&input.body.params.clone());
  walk.prebind_local_fns(&input.body.statements.clone());
  for statement in input.body.statements.clone() {
    walk.walk_statement(&statement, 0);
  }
  if let Some(tail) = input.body.tail {
    walk.walk_expr(tail, 0);
  }
  for clause in &input.body.requires {
    walk.walk_expr(clause.expr, 0);
  }
  walk.scopes.push(BTreeMap::new());
  walk.bind("result", BindKind::Plain);
  for clause in &input.body.ensures {
    walk.walk_expr(clause.expr, 0);
  }
  walk.scopes.pop();
  walk.scopes.push(BTreeMap::new());
  walk.bind("self", BindKind::Plain);
  for refinement in &input.body.refinements {
    walk.walk_expr(refinement.expr, 0);
  }
  walk.scopes.pop();
  // Polymorphic methods inference recorded at every method callee
  // or bound value (dot calls, qualified calls, pipe calls and
  // method values alike; a dot member carries no resolution
  // classification, so the resolution pass below cannot see it).
  for (index, value) in input.method_values {
    if walk.targets.contains_key(index) || !method_value_is_poly(input.db, input.package, value) {
      continue;
    }
    walk.targets.insert(*index, PolyTarget::Method {
      js_name: value.js_name.clone(),
      module: value.module.clone(),
      concrete: value.concrete,
    });
  }
  // Polymorphic methods, by their resolution classification.
  for (index, resolved) in input.expr_resolved {
    if let togi_hir::ResolvedExpr::Method(target) = resolved
      && !walk.targets.contains_key(index)
    {
      let Some(origin) = togi_db::package_file(input.db, input.package, target.module.clone())
      else {
        continue;
      };
      let row = togi_types::fn_effect_row(
        input.db,
        input.package,
        origin,
        togi_hir::ItemId(target.item),
      );
      if crate::emitter::signature_is_poly(
        input.db,
        input.package,
        origin,
        togi_hir::ItemId(target.item),
      ) {
        walk.targets.insert(*index, PolyTarget::Method {
          js_name: target.js_name.clone(),
          module: target.module.clone(),
          concrete: concrete_of_row(input.db, input.package, &row),
        });
      }
    }
  }
  BodyAnalysis {
    targets: walk.targets,
    alias_uses: walk.alias_uses,
  }
}

/// Crate name.
pub const NAME: &str = "togi_codegen";

/// Returns the crate name.
#[must_use]
pub const fn name() -> &'static str {
  NAME
}

#[cfg(test)]
mod tests {
  use super::name;
  use crate::emitter::is_valid_ident;

  #[test]
  fn name_is_stable() {
    assert_eq!(name(), "togi_codegen");
  }

  #[test]
  fn identifiers_are_checked() {
    assert!(is_valid_ident("canvas"));
    assert!(is_valid_ident("_t0"));
    assert!(is_valid_ident("x$1"));
    assert!(!is_valid_ident("Content-Type"));
    assert!(!is_valid_ident(""));
    assert!(!is_valid_ident("1x"));
  }
}
