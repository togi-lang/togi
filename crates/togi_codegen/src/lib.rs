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
//!   bodies run with the outer evidence). Closures defined where
//!   evidence is in scope capture that variable lexically instead of
//!   taking a parameter, so a closure handed to JavaScript keeps its
//!   handlers (ADR-0016); closures defined with no evidence in scope
//!   take the parameter. No runtime helpers (ADR-0014). The intended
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
mod derive;
mod effects;
mod emitter;
mod exports;
mod expr;
mod items;
mod loops;
mod nested_writes;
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
use emitter::{
  Emitter,
  ctl_name_prefix,
  none_name_prefix,
  poly_temp_name,
  row_has_ctl_or_var,
  row_has_var,
  row_needs_evidence,
};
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
  let mut diagnostics = Vec::new();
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
  let ctl_prefix = ctl_name_prefix(&all_user_names);
  let poly_temp = poly_temp_name(&all_user_names);
  let mut emitter = Emitter {
    builder,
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
    plain_object_nominals: BTreeSet::new(),
    copy_shapes: BTreeMap::new(),
    nested_writes: false,
    written_ref_kinds: BTreeMap::new(),
    pattern_use_ctx: None,
    none_prefix,
    none_levels: RefCell::new(BTreeSet::new()),
    ctl_prefix,
    ctl_used_sync: false,
    ctl_used_async: false,
    ctl_used_gen: false,
    ctl_used_async_gen: false,
    ctl_done_used: false,
    poly_callee_exprs: BTreeSet::new(),
    poly_alias_init_exprs: BTreeSet::new(),
    poly_temp,
    poly_temp_used: false,
  };
  // This module's own derived helpers (`Type$eq`, …) claim their
  // names before any body lowers, so a same-named helper imported
  // from another module is aliased apart from the local declaration.
  reserve_local_derived_names(&tree.tree, &mut emitter.helper_imports);

  // Effect-polymorphic top-level functions (`with e`): emitted as
  // generators, so references to them in any body are marked as
  // polymorphic callees (their instantiated call-site types hide
  // the variable). Plain names carry no `ResolvedExpr`, so the mark
  // is a scope-aware walk of the body ([`mark_poly_exprs`]): a name
  // counts only when it is not bound by any enclosing local scope
  // (parameter, `let`, pattern, local `fn`, closure) and it names a
  // polymorphic declaration of this module or of the module an
  // import traces to. A local binding initialized from a
  // polymorphic reference (an alias, `let myMap = mapEff`) is marked
  // polymorphic in turn; a binding with a concrete annotation
  // (which coerces the value at its definition) is not.
  let mut poly_names: BTreeSet<String> = BTreeSet::new();
  for item in &tree.tree.items {
    if let Item::Function(fn_item) = item
      && !fn_item.is_method()
    {
      let row = togi_types::fn_effect_row(db, package, file, fn_item.id);
      if row_has_var(&row) {
        poly_names.insert(fn_item.name.clone());
      }
    }
  }
  let mut namespace_modules: BTreeMap<String, SourceFile> = BTreeMap::new();
  for item in &tree.tree.items {
    let Item::Import(import_item) = item else {
      continue;
    };
    let Some(source) = import_item.source.as_deref() else {
      continue;
    };
    let Some(target) = togi_types::signatures::target_module(db, package, file.path(db), source)
    else {
      continue;
    };
    for binding in &import_item.bindings {
      if binding.kind == togi_hir::ImportBindingKind::Namespace {
        namespace_modules.insert(binding.local.clone(), target);
        continue;
      }
      let mut visited = BTreeSet::new();
      let Some((origin_file, origin_name)) =
        togi_types::signatures::export_origin(db, package, target, &binding.imported, &mut visited)
      else {
        continue;
      };
      let origin_tree = togi_hir::module_item_tree(db, origin_file);
      for origin_item in &origin_tree.items {
        if let Item::Function(origin_fn) = origin_item
          && !origin_fn.is_method()
          && origin_fn.name == origin_name
          && row_has_var(&togi_types::fn_effect_row(
            db,
            package,
            origin_file,
            origin_fn.id,
          ))
        {
          poly_names.insert(binding.local.clone());
        }
      }
    }
  }
  // Top-level unannotated aliases (`let myMap = mapEff` as a
  // top-level statement) live in their own bodies, invisible to
  // the per-body walk below: fold them into the module-level set
  // (in source order, so chains resolve and a later non-polymorphic
  // rebinding wins, mirroring the final module scope).
  for item in &tree.tree.items {
    let Item::TopLevel(top_level) = item else {
      continue;
    };
    let top_body = togi_hir::function_body(db, file, top_level.id);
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
        Some(togi_hir::Pattern::Bind { name, .. } | togi_hir::Pattern::Identifier { name, .. }) =>
          Some(name.clone()),
        _ => None,
      }) else {
        continue;
      };
      let denotes_poly = match top_body.exprs.get(init.index()) {
        Some(togi_hir::Expr::Name(value)) => poly_names.contains(value),
        Some(togi_hir::Expr::Path(segments)) =>
          segments.len() == 1 && poly_names.contains(&segments[0]),
        _ => false,
      };
      if denotes_poly {
        poly_names.insert(name);
      } else {
        poly_names.remove(&name);
      }
    }
  }
  let mark_poly_callees = |emitter: &mut Emitter<'_>, body: &togi_hir::Body| {
    let (callees, alias_inits) =
      mark_poly_exprs(db, package, emitter, body, &poly_names, &namespace_modules);
    emitter.poly_callee_exprs = callees;
    emitter.poly_alias_init_exprs = alias_inits;
  };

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
        mark_poly_callees(&mut emitter, &with.body);
        let fn_row = togi_types::fn_effect_row(db, package, file, fn_item.id);
        let needs_evidence = row_needs_evidence(&fn_row);
        let is_gen = row_has_ctl_or_var(db, package, &fn_row);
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
        let function_statements = emitter.lower_function(
          fn_item,
          &tree.tree,
          &with.body,
          &with.source_map,
          &tree.source_map,
          needs_evidence,
          is_gen,
          pure_export,
        );
        emitter.normalize_option_return = saved_normalize;
        emitter.scopes[0] = saved;
        statements.extend(function_statements);
      },
      Item::TopLevel(top_level) => {
        emitter.set_resolved(db, file, top_level.id);
        let with = togi_hir::function_body_with_source_map(db, file, top_level.id);
        mark_poly_callees(&mut emitter, &with.body);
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
                Item::TopLevel(next_top) => Some(togi_hir::function_body(db, file, next_top.id)),
                Item::Function(next_fn) => Some(togi_hir::function_body(db, file, next_fn.id)),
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
        mark_poly_callees(&mut emitter, &with.body);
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
  let top_span = oxc_span::Span::new(0, 0);
  for level in &none_levels {
    program.push(emitter.none_const_statement(top_span, *level));
  }
  if emitter.poly_temp_used {
    let temp = emitter.poly_temp.clone();
    program.push(emitter.declare_temp(top_span, &temp));
  }
  program.extend(emitter.ctl_helper_statements(top_span));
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

/// Whether the method `target` resolves to declares an open effect
/// row (`with e`) in its origin module: such a method always emits
/// as a generator, whatever the call-site instantiation.
fn method_is_poly(db: &dyn Db, package: Package, target: &togi_hir::MethodTarget) -> bool {
  let Some(origin) = togi_db::package_file(db, package, target.module.clone()) else {
    return false;
  };
  row_has_var(&togi_types::fn_effect_row(
    db,
    package,
    origin,
    togi_hir::ItemId(target.item),
  ))
}

/// The scope-aware walk marking effect-polymorphic references in one
/// body: unshadowed names of polymorphic top-level/imported
/// functions, namespace members (`ns.mapEff(…)`) of polymorphic
/// exports, polymorphic methods (via their `ResolvedExpr::Method`
/// classification and origin row), and local aliases of any of
/// those. A name bound in any enclosing local scope (parameter,
/// `let`, pattern binding, closure parameter, local `fn`) never
/// counts as the top-level function it spells.
#[allow(
  clippy::too_many_lines,
  reason = "one walk arm per expression/statement form, like the other analysis walks"
)]
fn mark_poly_exprs(
  db: &dyn Db,
  package: Package,
  emitter: &Emitter<'_>,
  body: &togi_hir::Body,
  module_poly: &BTreeSet<String>,
  namespaces: &BTreeMap<String, SourceFile>,
) -> (BTreeSet<u32>, BTreeSet<u32>) {
  struct Walk<'b> {
    db: &'b dyn Db,
    package: Package,
    emitter: &'b Emitter<'b>,
    body: &'b togi_hir::Body,
    module_poly: &'b BTreeSet<String>,
    namespaces: &'b BTreeMap<String, SourceFile>,
    classified: BTreeMap<togi_hir::PatternId, togi_hir::ResolvedPattern>,
    marked: BTreeSet<u32>,
    alias_inits: BTreeSet<u32>,
    scopes: Vec<BTreeMap<String, bool>>,
  }

  impl Walk<'_> {
    fn lookup(&self, name: &str) -> bool {
      self
        .scopes
        .iter()
        .rev()
        .find_map(|scope| scope.get(name).copied())
        .unwrap_or_else(|| self.module_poly.contains(name))
    }

    fn locally_bound(&self, name: &str) -> bool {
      self
        .scopes
        .iter()
        .rev()
        .any(|scope| scope.contains_key(name))
    }

    fn bind(&mut self, name: &str, poly: bool) {
      if let Some(scope) = self.scopes.last_mut() {
        scope.insert(name.to_owned(), poly);
      }
    }

    fn pattern_names(&self, pattern: togi_hir::PatternId) -> Vec<String> {
      let mut binds = Vec::new();
      crate::patterns::pattern_binds(self.body, pattern, &self.classified, &mut binds, 0);
      binds.into_iter().map(|(name, _)| name).collect()
    }

    fn bind_pattern(&mut self, pattern: togi_hir::PatternId, poly: bool) {
      for name in self.pattern_names(pattern) {
        self.bind(&name, poly);
      }
    }

    fn bind_params(&mut self, params: &[togi_hir::Param]) {
      for param in params {
        self.bind(&param.name, false);
        if let Some(pattern) = param.pattern {
          self.bind_pattern(pattern, false);
        }
      }
    }

    /// Whether the closure with ID `id` declares an open row (a
    /// local `fn … with e`).
    fn closure_is_poly(&self, id: togi_hir::ExprId) -> bool {
      self
        .emitter
        .expr_types
        .get(&id.0)
        .and_then(togi_types::Type::effect_row)
        .is_some_and(|row| row_has_var(&row))
    }

    /// Whether `object.name` names a polymorphic export of the
    /// namespace module `object`'s name imports.
    fn namespace_member_is_poly(&self, object: togi_hir::ExprId, name: &str) -> bool {
      let Some(togi_hir::Expr::Name(ns)) = self.body.exprs.get(object.index()) else {
        return false;
      };
      if self.locally_bound(ns) {
        return false;
      }
      let Some(module) = self.namespaces.get(ns) else {
        return false;
      };
      let mut visited = BTreeSet::new();
      let Some((origin_file, origin_name)) =
        togi_types::signatures::export_origin(self.db, self.package, *module, name, &mut visited)
      else {
        return false;
      };
      let origin_tree = togi_hir::module_item_tree(self.db, origin_file);
      origin_tree.items.iter().any(|item| {
        matches!(item, Item::Function(origin_fn)
        if !origin_fn.is_method()
          && origin_fn.name == origin_name
          && row_has_var(&togi_types::fn_effect_row(
            self.db,
            self.package,
            origin_file,
            origin_fn.id,
          )))
      })
    }

    /// Whether the expression `id` denotes an always-generator
    /// polymorphic function value (a named/imported function, a
    /// namespace member, a polymorphic method, or an alias of one):
    /// the initializer shape that makes `let alias = …` polymorphic.
    fn denotes_poly(&self, id: togi_hir::ExprId) -> bool {
      match self.body.exprs.get(id.index()) {
        Some(togi_hir::Expr::Name(name)) => self.lookup(name),
        Some(togi_hir::Expr::Path(segments)) => segments.len() == 1 && self.lookup(&segments[0]),
        Some(togi_hir::Expr::Member { object, name }) =>
          self.namespace_member_is_poly(*object, name),
        _ => matches!(
          self.emitter.expr_resolved.get(&id.0),
          Some(togi_hir::ResolvedExpr::Method(target)) if method_is_poly(self.db, self.package, target)
        ),
      }
    }

    fn mark(&mut self, id: togi_hir::ExprId) {
      self
        .marked
        .insert(u32::try_from(id.index()).unwrap_or(u32::MAX));
    }

    fn prebind_local_fns(&mut self, statements: &[togi_hir::Statement]) {
      for statement in statements {
        if let togi_hir::Statement::LocalFn { name, definition } = statement {
          let poly = self.closure_is_poly(*definition);
          self.bind(name, poly);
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
          ty,
          else_block,
        } => {
          self.walk_expr(init, depth + 1);
          if let Some(else_block) = else_block {
            self.walk_expr(else_block, depth + 1);
          }
          // An unannotated initializer that denotes a polymorphic
          // function makes its single bound name a polymorphic
          // alias; an annotated binding coerces the value to the
          // written (concrete) type instead.
          let poly = ty.is_none() && self.denotes_poly(init);
          if poly {
            self
              .alias_inits
              .insert(u32::try_from(init.index()).unwrap_or(u32::MAX));
          }
          let names = self.pattern_names(pattern);
          let single = names.len() == 1;
          for name in names {
            self.bind(&name, poly && single);
          }
        },
        togi_hir::Statement::Assign { target, value, .. } => {
          self.walk_expr(target, depth + 1);
          self.walk_expr(value, depth + 1);
          if let Some(togi_hir::Expr::Name(name)) = self.body.exprs.get(target.index()).cloned() {
            let poly = self.denotes_poly(value);
            if let Some(scope) = self
              .scopes
              .iter_mut()
              .rev()
              .find(|scope| scope.contains_key(&name))
              && let Some(slot) = scope.get_mut(&name)
            {
              *slot = poly;
            }
          }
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
          self.bind_pattern(pattern, false);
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
            self.bind_pattern(pattern, false);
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
        togi_hir::Expr::Name(name) =>
          if self.lookup(&name) {
            self.mark(id);
          },
        togi_hir::Expr::Path(segments) =>
          if segments.len() == 1 && self.lookup(&segments[0]) {
            self.mark(id);
          },
        togi_hir::Expr::Member { object, name } => {
          if self.namespace_member_is_poly(object, &name) {
            self.mark(id);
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
        togi_hir::Expr::Template { exprs, .. } =>
          for expr in exprs {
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
            self.bind_pattern(pattern, false);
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
            self.bind_pattern(arm.pattern, false);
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
        | togi_hir::Expr::Unsupported { .. } => {},
      }
    }
  }

  let mut walk = Walk {
    db,
    package,
    emitter,
    body,
    module_poly,
    namespaces,
    classified: emitter
      .pattern_resolved
      .iter()
      .map(|(index, resolved)| (togi_hir::PatternId(*index), resolved.clone()))
      .collect(),
    marked: BTreeSet::new(),
    alias_inits: BTreeSet::new(),
    scopes: vec![BTreeMap::new()],
  };
  walk.bind_params(&body.params.clone());
  walk.prebind_local_fns(&body.statements.clone());
  for statement in body.statements.clone() {
    walk.walk_statement(&statement, 0);
  }
  if let Some(tail) = body.tail {
    walk.walk_expr(tail, 0);
  }
  for clause in &body.requires {
    walk.walk_expr(clause.expr, 0);
  }
  walk.scopes.push(BTreeMap::new());
  walk.bind("result", false);
  for clause in &body.ensures {
    walk.walk_expr(clause.expr, 0);
  }
  walk.scopes.pop();
  walk.scopes.push(BTreeMap::new());
  walk.bind("self", false);
  for refinement in &body.refinements {
    walk.walk_expr(refinement.expr, 0);
  }
  walk.scopes.pop();
  for (index, resolved) in &emitter.expr_resolved {
    if let togi_hir::ResolvedExpr::Method(target) = resolved
      && method_is_poly(db, package, target)
    {
      walk.marked.insert(*index);
    }
  }
  (walk.marked, walk.alias_inits)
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
