use std::{
  cell::RefCell,
  collections::{BTreeMap, BTreeSet},
  fmt::Write as _,
};

use oxc_allocator::{Allocator, ArenaVec, GetAllocator as _};
use oxc_ast::{
  ast::{ArrowFunctionBody, Expression, Statement, VariableDeclarationKind},
  builder::AstBuilder,
};
use oxc_codegen::{Codegen, CodegenOptions, IndentChar};
use oxc_span::{SourceType, Span};
use togi_db::{Db, Package};
use togi_hir::{
  self,
  ArrayPatternElement,
  Body,
  BodySourceMap,
  CallArg,
  ConstructorKind,
  ConstructorTarget,
  ExprId,
  Pattern,
  PatternId,
  ResolvedPattern,
};

use crate::{
  derive::{HelperImports, decl_derives_kind, derived_js_name, js_key, js_prop, js_sq},
  emitter::{Emitter, none_name_prefix, span_of, std_name_prefix},
  expr::jsx::jsx_helper_name,
  patterns::{PathSeg, array_layout},
  scope::Scope,
};

/// The JS expression decoding `expr` to `ty` as a `Result` object
/// (`{ ok: true, value }` / `{ ok: false, error }`, ADR-0009):
/// runtime type/tag/field checks for primitives, `Option`, arrays,
/// tuples, records and results inline; `Type$decode(...)` calls for
/// derived nominals. Every arm checks: a type the checker rejects for
/// a codec (`togi/unsupported-derive`) decodes to a failure, never to
/// the unchecked value (ADR-0004).
#[allow(clippy::too_many_lines, reason = "one arm per decoded type shape")]
#[allow(
  clippy::too_many_arguments,
  reason = "the codec context (imports, cached-none tracking) bundled like the other generators"
)]
pub fn decode_expr(
  db: &dyn Db,
  package: Package,
  ty: &togi_types::Type,
  expr: &str,
  label: &str,
  current: &str,
  imports: &mut HelperImports,
  none_prefix: &str,
  none_levels: &mut BTreeSet<usize>,
) -> String {
  let err = |what: &str| {
    format!(
      "{{ ok: false, error: {} }}",
      js_sq(&format!("expected {label} to be {what}"))
    )
  };
  let check =
    |cond: String, what: &str| format!("({cond} ? {{ ok: true, value: {expr} }} : {})", err(what));
  match ty.data() {
    // ADR-0017: only a safe-integer `number` is accepted (a
    // `BigInt` or `String` is rejected), so the failure names
    // `Int` alone rather than forms decode does not accept.
    togi_types::TypeData::Int => check(
      format!("typeof {expr} === 'number' && Number.isSafeInteger({expr})"),
      "Int",
    ),
    togi_types::TypeData::Number => check(format!("typeof {expr} === 'number'"), "Number"),
    togi_types::TypeData::Str => check(format!("typeof {expr} === 'string'"), "String"),
    togi_types::TypeData::Bool => check(format!("typeof {expr} === 'boolean'"), "Bool"),
    togi_types::TypeData::BigInt => check(format!("typeof {expr} === 'bigint'"), "BigInt"),
    togi_types::TypeData::Unit => check(format!("{expr} === undefined || {expr} === null"), "()"),
    togi_types::TypeData::Map(key, value) => {
      let key_label = format!("{label} key");
      let key_inner = decode_expr(
        db,
        package,
        key,
        "_k",
        &key_label,
        current,
        imports,
        none_prefix,
        none_levels,
      );
      let inner = decode_expr(
        db,
        package,
        value,
        "_v",
        label,
        current,
        imports,
        none_prefix,
        none_levels,
      );
      format!(
        "(typeof {expr} !== 'object' || {expr} === null || Array.isArray({expr}) || {expr} instanceof Set ? {err_map} : ((_es) => ((_ks, _ds) => _ks.every((_d) => _d.ok) && _ds.every((_d) => _d.ok) ? {{ ok: true, value: new Map(_es.map((_, _i) => [_ks[_i].value, _ds[_i].value])) }} : (_ks.find((_d) => !_d.ok) || _ds.find((_d) => !_d.ok)))(_es.map(([_k, _v]) => {key_inner}), _es.map(([_k, _v]) => {inner})) )({expr} instanceof Map ? [...{expr}.entries()] : Object.entries({expr})))",
        err_map = err("Map")
      )
    },
    togi_types::TypeData::Set(elem) => {
      let inner = decode_expr(
        db,
        package,
        elem,
        "_v",
        label,
        current,
        imports,
        none_prefix,
        none_levels,
      );
      format!(
        "(!Array.isArray({expr}) ? {} : ((_ds) => _ds.every((_d) => _d.ok) ? {{ ok: true, value: new Set(_ds.map((_d) => _d.value)) }} : _ds.find((_d) => !_d.ok))({expr}.map((_v) => {inner})))",
        err("Set")
      )
    },
    togi_types::TypeData::Array(elem) => {
      let inner = decode_expr(
        db,
        package,
        elem,
        "_v",
        label,
        current,
        imports,
        none_prefix,
        none_levels,
      );
      format!(
        "(!Array.isArray({expr}) ? {} : ((_ds) => _ds.every((_d) => _d.ok) ? {{ ok: true, value: _ds.map((_d) => _d.value) }} : _ds.find((_d) => !_d.ok))({expr}.map((_v) => {inner})))",
        err("Array")
      )
    },
    togi_types::TypeData::Tuple(elems) => {
      let parts: Vec<String> = elems
        .iter()
        .enumerate()
        .map(|(index, elem)| {
          decode_expr(
            db,
            package,
            elem,
            &format!("{expr}[{index}]"),
            label,
            current,
            imports,
            none_prefix,
            none_levels,
          )
        })
        .collect();
      format!(
        "(!Array.isArray({expr}) || {expr}.length !== {} ? {} : ((_ds) => _ds.every((_d) => _d.ok) ? {{ ok: true, value: _ds.map((_d) => _d.value) }} : _ds.find((_d) => !_d.ok))([{}]))",
        elems.len(),
        err("tuple"),
        parts.join(", ")
      )
    },
    togi_types::TypeData::Record { fields, .. } => {
      if fields.is_empty() {
        return check(
          format!("typeof {expr} === 'object' && {expr} !== null"),
          "object",
        );
      }
      let parts: Vec<String> = fields
        .iter()
        .map(|(name, field_ty)| {
          decode_expr(
            db,
            package,
            field_ty,
            &js_prop(expr, name),
            &format!("{label}.{name}"),
            current,
            imports,
            none_prefix,
            none_levels,
          )
        })
        .collect();
      let values: Vec<String> = fields
        .iter()
        .enumerate()
        .map(|(index, (name, _))| format!("{}: _ds[{index}].value", js_key(name)))
        .collect();
      format!(
        "(typeof {expr} !== 'object' || {expr} === null ? {} : ((_ds) => _ds.every((_d) => _d.ok) ? {{ ok: true, value: {{ {} }} }} : _ds.find((_d) => !_d.ok))([{}]))",
        err("object"),
        values.join(", "),
        parts.join(", ")
      )
    },
    togi_types::TypeData::Nominal { decl, args, .. }
      if decl.module == "core" && decl.name == "Option" =>
    {
      let inner_ty = args
        .first()
        .cloned()
        .unwrap_or_else(togi_types::Type::unknown);
      if inner_ty.may_be_empty() {
        let inner = decode_expr(
          db,
          package,
          &inner_ty,
          &format!("{expr}.some"),
          label,
          current,
          imports,
          none_prefix,
          none_levels,
        );
        none_levels.insert(1);
        format!(
          "({expr} === undefined || {expr} === null ? {{ ok: true, value: undefined }} : (typeof {expr} !== 'object' || {expr} === null || !('some' in {expr}) ? {} : ((_d) => _d.ok ? {{ ok: true, value: (_d.value === undefined ? {none_prefix}1 : (typeof _d.value === 'symbol' && Symbol.keyFor(_d.value) !== undefined && Symbol.keyFor(_d.value).startsWith('togi.none:') ? Symbol.for('togi.none:' + (parseInt(Symbol.keyFor(_d.value).slice(10), 10) + 1)) : _d.value)) }} : _d)({inner})))",
          err("Option")
        )
      } else {
        let inner = decode_expr(
          db,
          package,
          &inner_ty,
          expr,
          label,
          current,
          imports,
          none_prefix,
          none_levels,
        );
        format!(
          "({expr} === undefined || {expr} === null ? {{ ok: true, value: undefined }} : {inner})"
        )
      }
    },
    togi_types::TypeData::Nominal { decl, args, .. }
      if decl.module == "core" && decl.name == "Result" =>
    {
      let ok_ty = args
        .first()
        .cloned()
        .unwrap_or_else(togi_types::Type::unknown);
      let err_ty = args
        .get(1)
        .cloned()
        .unwrap_or_else(togi_types::Type::unknown);
      let ok_code = decode_expr(
        db,
        package,
        &ok_ty,
        &format!("{expr}.value"),
        label,
        current,
        imports,
        none_prefix,
        none_levels,
      );
      let err_code = decode_expr(
        db,
        package,
        &err_ty,
        &format!("{expr}.error"),
        label,
        current,
        imports,
        none_prefix,
        none_levels,
      );
      format!(
        "(typeof {expr} !== 'object' || {expr} === null || typeof {expr}.ok !== 'boolean' ? {} : {expr}.ok ? ((_d) => _d.ok ? {{ ok: true, value: {{ ok: true, value: _d.value }} }} : _d)({ok_code}) : ((_d) => _d.ok ? {{ ok: true, value: {{ ok: false, error: _d.value }} }} : _d)({err_code}))",
        err("Result")
      )
    },
    togi_types::TypeData::Nominal { decl, .. } if decl.module != "core" => {
      if decl_derives_kind(db, package, decl, "decode") {
        let js_name = derived_js_name(decl, "decode", current, imports);
        format!("{js_name}({expr})")
      } else {
        err(&ty.to_string())
      }
    },
    togi_types::TypeData::Literal(text) =>
      check(format!("{expr} === {}", text.trim()), &ty.to_string()),
    togi_types::TypeData::Union(members) => {
      let literals: Option<Vec<String>> = members
        .iter()
        .map(|member| match member.data() {
          togi_types::TypeData::Literal(text) => Some(format!("{expr} === {}", text.trim())),
          _ => None,
        })
        .collect();
      if let Some(tests) = literals {
        return check(tests.join(" || "), &ty.to_string());
      }
      let attempts: Vec<String> = members
        .iter()
        .map(|member| {
          decode_expr(
            db,
            package,
            member,
            expr,
            label,
            current,
            imports,
            none_prefix,
            none_levels,
          )
        })
        .collect();
      format!(
        "(((_us) => _us.find((_d) => _d.ok))([{}]) || {})",
        attempts.join(", "),
        err(&ty.to_string())
      )
    },
    // `Never` has no values; the rest are rejected at check time.
    togi_types::TypeData::Never
    | togi_types::TypeData::Unknown
    | togi_types::TypeData::Extern
    | togi_types::TypeData::Promise(_)
    | togi_types::TypeData::Function { .. }
    | togi_types::TypeData::Param { .. }
    | togi_types::TypeData::Var(_)
    | togi_types::TypeData::Nominal { .. } => err(&ty.to_string()),
  }
}

/// Context for lowering `#[invariant(...)]` clauses (ADR-0029) in the
/// string-emitted derived functions: the module scope and user names
/// the main emitter would resolve names against, so a lightweight
/// [`Emitter`] resolves the clause exactly as a construction site
/// would.
#[derive(Clone)]
pub struct InvariantCtx {
  package: Package,
  from_path: String,
  all_user_names: BTreeSet<String>,
  module_scope: Scope,
}

impl InvariantCtx {
  pub const fn new(
    package: Package,
    from_path: String,
    all_user_names: BTreeSet<String>,
    module_scope: Scope,
  ) -> Self {
    Self {
      package,
      from_path,
      all_user_names,
      module_scope,
    }
  }
}

/// A collision-free temporary name for the value an invariant clause
/// binds `self` to: `_togi_inv`, or `_togi_inv_0`, `_togi_inv_1`, …
/// when any clause text mentions the candidate. A fixed `_t` would
/// shadow a user's own `_t` binding inside the derived function.
#[must_use]
pub fn invariant_temp_name(invariants: &[String]) -> String {
  let mut attempt = 0_usize;
  loop {
    let candidate = if attempt == 0 {
      "_togi_inv".to_owned()
    } else {
      format!("_togi_inv_{}", attempt - 1)
    };
    if !invariants
      .iter()
      .any(|inv_text| inv_text.contains(&candidate))
    {
      return candidate;
    }
    attempt += 1;
  }
}

/// Lowers one `#[invariant(...)]` clause (ADR-0029) to a JavaScript
/// test string with `self` bound to `temp`, through the real
/// `togi_hir` + `togi_codegen` pipeline (mirroring
/// `guard_struct_invariants`): `==`/`!=` become strict `===`/`!==`,
/// string interpolation becomes a template literal, only
/// `Expr::Name("self")` is rebound (never a `.self` member property),
/// and comments are parsed by `togi_syntax` rather than desyncing
/// quotes. Statements the lowering cannot express inline are wrapped
/// in an IIFE. `None` when the clause does not lower.
#[allow(
  clippy::too_many_lines,
  reason = "the lightweight emitter construction plus lowering and printing in one place"
)]
pub fn lower_invariant_test(
  inv_text: &str,
  temp: &str,
  ctx: &InvariantCtx,
  self_is_newtype: bool,
) -> Option<String> {
  let with = togi_hir::lower_expr_snippet(inv_text)?;
  let tail = with.body.tail?;
  let allocator = Allocator::default();
  let builder = AstBuilder::new(&allocator);
  // The exact snippet `lower_expr_snippet` built, so the lowered
  // spans stay within the printed program's source text.
  let snippet = format!("fn __inv(self: Unknown) -> Bool = {inv_text}\n");
  let source_text: &str = builder.allocator().alloc_str(&snippet);
  // Identifiers the clause mentions must not be reused as lowering
  // temporaries, even when they never reach `all_user_names`.
  let mut all_user_names = ctx.all_user_names.clone();
  let mut token = String::new();
  for c in inv_text.chars() {
    if c.is_alphanumeric() || c == '_' || c == '$' {
      token.push(c);
    } else if !token.is_empty() {
      all_user_names.insert(std::mem::take(&mut token));
    }
  }
  if !token.is_empty() {
    all_user_names.insert(token);
  }
  all_user_names.insert(temp.to_owned());
  let mut emitter = Emitter {
    builder,
    emitted_exports: rustc_hash::FxHashSet::default(),
    temp_counter: 0,
    scopes: vec![ctx.module_scope.clone()],
    jsx_helper: jsx_helper_name("_jsx", &all_user_names),
    jsxs_helper: jsx_helper_name("_jsxs", &all_user_names),
    fragment_helper: jsx_helper_name("_Fragment", &all_user_names),
    all_user_names,
    final_module_scope: ctx.module_scope.clone(),
    package: ctx.package,
    from_path: ctx.from_path.clone(),
    used_names: BTreeSet::new(),
    expr_resolved: BTreeMap::new(),
    pattern_resolved: BTreeMap::new(),
    exhaustive_matches: BTreeSet::new(),
    propagates: BTreeMap::new(),
    intrinsic_calls: BTreeMap::new(),
    some_payloads: BTreeMap::new(),
    decode_calls: BTreeMap::new(),
    decode_helpers: Vec::new(),
    expr_types: BTreeMap::new(),
    pattern_types: BTreeMap::new(),
    method_calls: BTreeMap::new(),
    method_values: BTreeMap::new(),
    helper_imports: HelperImports::default(),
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
    jsx_import_source: String::new(),
    jsx_preserve: false,
    jsx_preserved_used: false,
    contract_fn_name: String::new(),
    test_mode: false,
    eq_shapes: BTreeMap::new(),
    ord_shapes: BTreeMap::new(),
    inspect_nominals: BTreeSet::new(),
    hash_nominals: BTreeSet::new(),
    bound_calls: BTreeMap::new(),
    bound_values: BTreeMap::new(),
    bound_param_names: BTreeMap::new(),
    body_param_types: Vec::new(),
    plain_object_nominals: BTreeSet::new(),
    newtype_nominals: BTreeSet::new(),
    // The snippet's `self` has no expression type; when the struct
    // whose clause lowers is a one-field newtype, `self.0` is the
    // payload itself, not `_t[0]`.
    invariant_newtype_self: self_is_newtype,
    copy_shapes: BTreeMap::new(),
    copies: crate::copies::CopiesState::default(),
    pattern_use_ctx: None,
    none_prefix: none_name_prefix(&ctx.all_user_names),
    none_levels: RefCell::new(BTreeSet::new()),
    std_prefix: std_name_prefix(&ctx.all_user_names),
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
    plan_targets: BTreeMap::new(),
    plan_alias_inits: BTreeMap::new(),
    plan_local_modes: BTreeMap::new(),
    awaited_call: None,
    variant_imports: Vec::new(),
    variant_import_locals: BTreeMap::new(),
    variant_import_taken: BTreeSet::new(),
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
  let span = Span::new(0, 0);
  emitter.push_inline_scope();
  if let Some(scope) = emitter.scopes.last_mut() {
    scope.map.insert("self".to_owned(), temp.to_owned());
    scope.js_names.insert(temp.to_owned());
  }
  let mut sink: Vec<Statement<'_>> = Vec::new();
  let expr = emitter.lower_expr(&with.body, &with.source_map, tail, &mut sink);
  let expr = if sink.is_empty() {
    expr
  } else {
    sink.push(Statement::new_return_statement(
      span,
      Some(expr),
      &emitter.builder,
    ));
    let arrow = Expression::new_arrow_function_expression(
      span,
      false,
      None,
      emitter.formal_params(&[], &[], span),
      None,
      ArrowFunctionBody::FunctionBody(emitter.function_body_boxed(span, sink)),
      &emitter.builder,
    );
    Expression::new_call_expression(
      span,
      arrow,
      None,
      ArenaVec::new_in(&emitter.builder),
      false,
      &emitter.builder,
    )
  };
  let statement = Statement::new_expression_statement(span, expr, &emitter.builder);
  let mut body = ArenaVec::new_in(&emitter.builder);
  body.push(statement);
  let program = oxc_ast::ast::Program::new(
    Span::new(0, u32::try_from(snippet.len()).unwrap_or(u32::MAX)),
    SourceType::mjs(),
    source_text,
    ArenaVec::new_in(&emitter.builder),
    None,
    ArenaVec::new_in(&emitter.builder),
    body,
    &emitter.builder,
  );
  let options = CodegenOptions {
    single_quote: true,
    indent_char: IndentChar::Space,
    indent_width: 2,
    ..CodegenOptions::default()
  };
  let printed = Codegen::new().with_options(options).build(&program).code;
  let printed = printed.trim();
  Some(
    printed
      .strip_suffix(';')
      .unwrap_or(printed)
      .trim()
      .to_owned(),
  )
}

/// The `#[invariant(...)]` guard lines for a derived `Type$decode`
/// (ADR-0029): each clause failing yields `{ ok: false, error }`
/// naming the violated invariant, with `self` bound to `target`.
#[allow(
  clippy::too_many_arguments,
  reason = "the lowering context (package, scope) bundled like the other generators"
)]
pub fn decode_invariant_guards(
  name: &str,
  invariants: &[String],
  target: &str,
  ctx: &InvariantCtx,
  indent: &str,
  self_is_newtype: bool,
) -> String {
  let mut out = String::new();
  for inv_text in invariants {
    let Some(test) = lower_invariant_test(inv_text, target, ctx, self_is_newtype) else {
      continue;
    };
    let error = js_sq(&format!("invariant violated on {name}: {inv_text}"));
    let _ = writeln!(
      out,
      "{indent}if (!({test})) {{\n{indent}  return {{ ok: false, error: {error} }};\n{indent}}}"
    );
  }
  out
}

impl<'a> Emitter<'a> {
  /// The classification recorded for pattern `id`, if any.
  pub fn resolved_pattern(&self, id: PatternId) -> Option<&ResolvedPattern> {
    self.pattern_resolved.get(&id.0)
  }

  /// The decode segment a `Some` pattern's payload needs
  /// (ADR-0015): when the payload type may be empty, bindings and
  /// nested tests read the decoded payload, not the raw subject.
  /// An opaque subject (`Unknown`/`Extern`, whose payload type is
  /// unknown) decodes against `Unknown`, marker depths unbounded.
  pub fn some_decode_seg(&self, pattern: PatternId, target: &ConstructorTarget) -> Option<PathSeg> {
    if target.kind != ConstructorKind::Some {
      return None;
    }
    let inner = self
      .pattern_types
      .get(&pattern.0)
      .and_then(togi_types::Type::option_inner)
      .unwrap_or_else(togi_types::Type::unknown);
    inner.may_be_empty().then_some(PathSeg::DecodeOption(inner))
  }

  /// The cache key of the decode at `path` under `base_js`:
  /// subject and segment spellings joined, payload types printed
  /// in togi syntax.
  pub fn decode_key(base_js: &str, path: &[PathSeg]) -> String {
    let mut key = String::from(base_js);
    for seg in path {
      key.push('|');
      match seg {
        PathSeg::Key(name) => {
          key.push('k');
          key.push_str(name);
        },
        PathSeg::Index(index) => {
          key.push('i');
          key.push_str(&index.to_string());
        },
        PathSeg::IndexFromEnd(offset) => {
          key.push('e');
          key.push_str(&offset.to_string());
        },
        PathSeg::Slice { start, trailing } => {
          key.push('s');
          key.push_str(&start.to_string());
          key.push(':');
          key.push_str(&trailing.to_string());
        },
        PathSeg::DecodeOption(payload_ty) => {
          key.push('d');
          key.push_str(&payload_ty.to_string());
        },
      }
    }
    key
  }

  /// Declares the decode at the end of `path` (whose last segment
  /// is a [`PathSeg::DecodeOption`]) into `sink` once, unless an
  /// earlier walk for the same subject already did: tests and
  /// bindings then read the temporary instead of rebuilding the
  /// decode chain at every use.
  pub fn declare_decode_at(
    &mut self,
    span: Span,
    base_js: &str,
    path: &[PathSeg],
    sink: &mut Vec<Statement<'a>>,
  ) {
    let key = Self::decode_key(base_js, path);
    if self.decode_temps.contains_key(&key) {
      return;
    }
    let Some(PathSeg::DecodeOption(payload_ty)) = path.last() else {
      return;
    };
    let payload_ty = payload_ty.clone();
    let prefix: Vec<PathSeg> = path[.. path.len() - 1].to_vec();
    let value =
      self.decode_option_expr(span, &payload_ty, || self.path_expr(span, base_js, &prefix));
    let temp = self.fresh_temp();
    sink.push(self.variable_statement(span, VariableDeclarationKind::Const, &temp, Some(value)));
    self.decode_temps.insert(key, temp);
  }

  /// Walks `pattern` through `path`, declaring a temporary for
  /// every nested-`None` decode level it crosses (see
  /// [`Self::declare_decode_at`]), mirroring the paths
  /// [`Self::emit_pattern_bindings`] and the pattern tests read.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per pattern form, mirroring emit_pattern_bindings"
  )]
  pub fn declare_decode_temps(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    pattern: PatternId,
    base_js: &str,
    path: &mut Vec<PathSeg>,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let span = span_of(map.pattern_range(pattern));
    match body.pattern(pattern).clone() {
      Pattern::Tuple(elements) =>
        for (index, element) in elements.into_iter().enumerate() {
          path.push(PathSeg::Index(index));
          self.declare_decode_temps(body, map, element, base_js, path, sink);
          path.pop();
        },
      Pattern::Array(elements) => {
        let (pre, post, rest_at) = array_layout(&elements);
        for (index, element) in elements.into_iter().enumerate() {
          match element {
            ArrayPatternElement::Pattern(sub) => {
              if rest_at.is_some() && index > pre {
                path.push(PathSeg::IndexFromEnd(post + pre + 1 - index));
              } else {
                path.push(PathSeg::Index(index));
              }
              self.declare_decode_temps(body, map, sub, base_js, path, sink);
              path.pop();
            },
            ArrayPatternElement::Rest(Some(sub)) => {
              path.push(PathSeg::Slice {
                start: pre,
                trailing: post,
              });
              self.declare_decode_temps(body, map, sub, base_js, path, sink);
              path.pop();
            },
            ArrayPatternElement::Rest(None) => {},
          }
        }
      },
      Pattern::Or(alternatives) =>
        for alternative in alternatives {
          let mut alt_path = path.clone();
          self.declare_decode_temps(body, map, alternative, base_js, &mut alt_path, sink);
        },
      Pattern::Record { fields, .. } =>
        for field in fields {
          path.push(PathSeg::Key(field.key));
          self.declare_decode_temps(body, map, field.pattern, base_js, path, sink);
          path.pop();
        },
      Pattern::Identifier { .. } | Pattern::PathVariant { .. } => {
        if let Some(ResolvedPattern::Constructor(info)) = self.resolved_pattern(pattern).cloned() {
          let seg = self.some_decode_seg(pattern, &info.target);
          if let Some(seg) = seg.clone() {
            path.push(seg);
            self.declare_decode_at(span, base_js, path, sink);
          }
          for field in info.fields {
            if let Some(key) = &field.key {
              path.push(PathSeg::Key(key.clone()));
              self.declare_decode_temps(body, map, field.pattern, base_js, path, sink);
              path.pop();
            } else {
              self.declare_decode_temps(body, map, field.pattern, base_js, path, sink);
            }
          }
          if seg.is_some() {
            path.pop();
          }
        } else if let Pattern::PathVariant { fields, .. } = body.pattern(pattern).clone()
          && matches!(
            self.resolved_pattern(pattern),
            Some(ResolvedPattern::TypeTest)
          )
          && let Some(first) = fields.first()
        {
          self.declare_decode_temps(body, map, first.pattern, base_js, path, sink);
        }
      },
      Pattern::Bind { .. }
      | Pattern::Wildcard
      | Pattern::Rest
      | Pattern::Literal(_)
      | Pattern::Range { .. }
      | Pattern::Unsupported { .. } => {},
    }
  }

  /// Whether pattern `id` was classified as a constructor pattern.
  pub fn pattern_is_ctor(&self, id: PatternId) -> bool {
    matches!(
      self.resolved_pattern(id),
      Some(ResolvedPattern::Constructor(_))
    )
  }

  /// Emits a classified constructor as a value: a nullary variant is
  /// its string (or `undefined` for `None`), anything else an inline
  /// arrow (ADR-0020/0021).
  pub fn ctor_value(
    &mut self,
    span: Span,
    target: &ConstructorTarget,
    id: Option<ExprId>,
  ) -> Expression<'a> {
    if target.fields.is_empty()
      && matches!(
        target.kind,
        ConstructorKind::Variant | ConstructorKind::None
      )
    {
      match target.kind {
        ConstructorKind::Variant =>
          Expression::new_string_literal(span, self.alloc(&target.name), None, &self.builder),
        _ => self.undefined_expr(span),
      }
    } else {
      let payload_ty = id.and_then(|id| self.some_payloads.get(&id.0).cloned());
      self.lower_constructor_value(span, target, payload_ty.as_ref())
    }
  }

  /// The synthetic helper name for decoding `ty` inline (the
  /// built-in `decode::<T>(…)`), allocating the next free
  /// `_togi_decode` name on first use: one helper per distinct `T`.
  pub fn decode_helper_name(&mut self, ty: &togi_types::Type) -> String {
    if let Some((name, _)) = self.decode_helpers.iter().find(|(_, seen)| seen == ty) {
      return name.clone();
    }
    let mut suffix = 0_u32;
    let name = loop {
      let candidate = if suffix == 0 {
        "_togi_decode".to_owned()
      } else {
        format!("_togi_decode${suffix}")
      };
      if !self.all_user_names.contains(&candidate)
        && !self
          .decode_helpers
          .iter()
          .any(|(seen, _)| seen == &candidate)
      {
        break candidate;
      }
      suffix += 1;
    };
    self.decode_helpers.push((name.clone(), ty.clone()));
    name
  }

  /// Lowers a built-in `decode::<T>(raw)` call (ADR-0009) to a call
  /// of the synthetic helper for `T`; `None` for any other call.
  pub fn try_lower_decode_call(
    &mut self,
    id: ExprId,
    span: Span,
    args: &[CallArg],
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let ty = self.decode_calls.get(&id.0).cloned()?;
    let helper = self.decode_helper_name(&ty);
    let arguments = self.lower_call_args(body, map, args, sink, None);
    Some(Expression::new_call_expression(
      span,
      self.ident_expr(span, &helper),
      None,
      arguments,
      false,
      &self.builder,
    ))
  }
}
