//! The shared TypeScript type renderer behind both spellings of a
//! lowered togi type: the emitted `.d.ts` text (`emit::Ctx::ty`) and
//! the shadow program text (`ModuleChecker::ts_type`, ADR-0019).
//!
//! The identical core — scalars, `Array`/`Map`/`Set`/`Promise`/
//! tuples/records/literals, function parenthesization, union
//! dedup/join, `JsArray`→`Array`, `JsMap`→`Map`, the `Result`
//! discriminated-union text, and `Option`→parts+`undefined` — lives
//! here once, as [`render_ts_type`]. Every intentional divergence
//! between the two spellings is a [`TsTypeSink`] policy method
//! (numbered as in the A1 triage); neither entry point keeps a
//! private copy of the core.

use togi_types::{DeclKey, EffectRow, Type, TypeData};

/// The policy seam between the two spellings. Each method is one
/// documented divergence; the shared core makes no other choice on
/// a sink's behalf.
pub trait TsTypeSink {
  /// (1) Depth cap: shadow rendering stops at depth > 64 with
  /// `unknown` (a guard against cyclic shapes); `.d.ts` emission
  /// has no cap (`None`).
  fn depth_cap(&self) -> Option<usize>;

  /// (2) Type-parameter names: emission always uses the written
  /// name; the shadow spelling uses it only when it is among the
  /// generics in scope, else `unknown`.
  fn param_text(&self, name: &str) -> String;

  /// (3) Union/`Option` parenthesization when nested: the shadow
  /// spelling wraps a multi-part union (and `Option`) in
  /// parentheses when nested; emission never wraps.
  fn wrap_union(&self, nested: bool, parts_len: usize) -> bool;

  /// (4a) `Option` parts, nested-`Option` payload: emission adds
  /// the ADR-0015 none-marker `symbol` (and `undefined`) when the
  /// payload is itself an `Option`, because `Some(None)` is the
  /// marker symbol at runtime; the shadow spelling recurses only.
  fn option_symbol_on_nested(&self) -> bool;

  /// (4b) `Option` parts, unit payload: emission adds `symbol` for
  /// `Option<()>` for the same ADR-0015 reason; the shadow
  /// spelling does not.
  fn option_symbol_on_unit(&self) -> bool;

  /// (5) `Ref<T>` shape, given the rendered inner type: the runtime
  /// cell `{ value: T }` in both spellings.
  fn ref_text(&self, inner: &str) -> String;

  /// (6) `Jsx` spelling: emission is `unknown`, or
  /// `{alias}.Element` when a `jsxImportSource` is configured
  /// (with the import side effect); the shadow spelling is the
  /// hardcoded `ReactNode`-style union over the global `JSX`
  /// namespace.
  fn jsx_text(&self) -> String;

  /// (7a) Function effects: emission appends a trailing `handlers`
  /// parameter when the row needs evidence; the shadow spelling
  /// drops handlers entirely.
  fn handlers_suffix(&self, effects: &EffectRow) -> Option<String>;

  /// (7b) Function return nestedness: when the return is wrapped
  /// in `Promise<…>` for the `Async` effect, both spellings render
  /// it nested; otherwise emission renders it un-nested while the
  /// shadow spelling keeps it nested (inlining the `Async` wrap
  /// around an already-nested rendering).
  fn fn_ret_nested(&self, promised: bool) -> bool;

  /// (8) Nominal fallback name policy: emission always names the
  /// declaration (`ts_name`, never `unknown`); the shadow spelling
  /// names it only when local or registered as a foreign alias,
  /// and `None` here renders the whole application as `unknown`.
  fn nominal_name(&self, decl: &DeclKey) -> Option<String>;

  /// (9) Record key rendering: both spellings share
  /// [`ts_record_key`] (bare identifier or quoted string).
  fn record_key(&self, name: &str) -> String;

  /// (10) `Int` spelling: `number` everywhere except the branded
  /// second shadow pass (see `extern_check`), which writes the
  /// branded alias so the checker itself tracks integrality.
  fn int_text(&self) -> String {
    "number".to_owned()
  }
}

/// Renders `ty` under `sink` at depth 0.
pub fn render_ts_type(sink: &dyn TsTypeSink, ty: &Type, nested: bool) -> String {
  render_ts_type_depth(sink, ty, nested, 0)
}

/// Renders `ty` under `sink`, honoring the sink's depth cap (the
/// shadow spelling's entry point for already-threaded depths).
pub fn render_ts_type_depth(
  sink: &dyn TsTypeSink,
  ty: &Type,
  nested: bool,
  depth: usize,
) -> String {
  if let Some(cap) = sink.depth_cap()
    && depth > cap
  {
    return "unknown".to_owned();
  }
  match ty.data() {
    TypeData::Never => "never".to_owned(),
    TypeData::Unknown | TypeData::Extern | TypeData::Var(_) => "unknown".to_owned(),
    TypeData::Unit => "void".to_owned(),
    TypeData::Bool => "boolean".to_owned(),
    TypeData::Number => "number".to_owned(),
    TypeData::Int => sink.int_text(),
    TypeData::BigInt => "bigint".to_owned(),
    TypeData::Str => "string".to_owned(),
    TypeData::Array(elem) => format!("Array<{}>", render_inner(sink, elem, depth)),
    TypeData::Map(key, value) => format!(
      "Map<{}, {}>",
      render_inner(sink, key, depth),
      render_inner(sink, value, depth)
    ),
    TypeData::Set(elem) => format!("Set<{}>", render_inner(sink, elem, depth)),
    TypeData::Promise(inner) => format!("Promise<{}>", render_inner(sink, inner, depth)),
    TypeData::Tuple(elems) => {
      let elems: Vec<String> = elems
        .iter()
        .map(|elem| render_inner(sink, elem, depth))
        .collect();
      format!("[{}]", elems.join(", "))
    },
    TypeData::Function {
      params,
      ret,
      effects,
    } => {
      let mut texts: Vec<String> = params
        .iter()
        .enumerate()
        .map(|(index, param)| format!("arg{index}: {}", render_inner(sink, param, depth)))
        .collect();
      if let Some(handlers) = sink.handlers_suffix(effects) {
        texts.push(format!("handlers: {handlers}"));
      }
      let is_async = effects
        .effects
        .iter()
        .any(|app| app.decl.module == "core" && app.decl.name == "Async");
      let promised = is_async && !matches!(ret.data(), TypeData::Promise(_));
      let ret_text = if promised {
        format!(
          "Promise<{}>",
          render_ts_type_depth(sink, ret, sink.fn_ret_nested(true), depth + 1)
        )
      } else {
        render_ts_type_depth(sink, ret, sink.fn_ret_nested(false), depth + 1)
      };
      let rendered = format!("({}) => {}", texts.join(", "), ret_text);
      if nested {
        format!("({rendered})")
      } else {
        rendered
      }
    },
    TypeData::Record { fields, .. } =>
      if fields.is_empty() {
        "{}".to_owned()
      } else {
        let members: Vec<String> = fields
          .iter()
          .map(|(name, field_ty)| {
            format!(
              "{}: {}",
              sink.record_key(name),
              render_ts_type_depth(sink, field_ty, false, depth + 1)
            )
          })
          .collect();
        format!("{{ {} }}", members.join("; "))
      },
    TypeData::Nominal { decl, args, .. } => render_nominal(sink, decl, args, nested, depth),
    TypeData::Param { name, .. } => sink.param_text(name),
    TypeData::Literal(text) => text.trim().to_owned(),
    TypeData::Union(members) => {
      let mut parts: Vec<String> = Vec::new();
      for member in members {
        let part = render_inner(sink, member, depth);
        if !parts.contains(&part) {
          parts.push(part);
        }
      }
      let joined = parts.join(" | ");
      if sink.wrap_union(nested, parts.len()) {
        format!("({joined})")
      } else {
        joined
      }
    },
  }
}

/// A nested rendering: `nested = true` at `depth + 1`.
fn render_inner(sink: &dyn TsTypeSink, ty: &Type, depth: usize) -> String {
  render_ts_type_depth(sink, ty, true, depth + 1)
}

fn render_nominal(
  sink: &dyn TsTypeSink,
  decl: &DeclKey,
  args: &[Type],
  nested: bool,
  depth: usize,
) -> String {
  if decl.module == "core" && decl.name == "Jsx" {
    return sink.jsx_text();
  }
  if decl.module == "core" && decl.name == "Option" {
    let inner = args.first().cloned().unwrap_or_else(Type::unknown);
    let mut parts = ts_option_parts(sink, &inner, depth + 1);
    if !parts.iter().any(|part| part == "undefined") {
      parts.push("undefined".to_owned());
    }
    let joined = parts.join(" | ");
    return if sink.wrap_union(nested, parts.len()) {
      format!("({joined})")
    } else {
      joined
    };
  }
  if decl.module == "core" && decl.name == "JsArray" {
    // ADR-0024: a live JS array is a plain TS `Array<T>` at the
    // declaration boundary (the `@togi` tag keeps the exact
    // `JsArray<T>` for togi readers); emitting the nominal name
    // would be an undefined TS name downstream.
    let inner = args.first().cloned().unwrap_or_else(Type::unknown);
    return format!("Array<{}>", render_inner(sink, &inner, depth));
  }
  if decl.module == "core" && decl.name == "JsMap" {
    // As `JsArray`: the runtime object is a JS `Map`, declared
    // `Map<K, V>` (the `@togi` tag keeps `JsMap<K, V>`).
    let key = args.first().cloned().unwrap_or_else(Type::unknown);
    let value = args.get(1).cloned().unwrap_or_else(Type::unknown);
    return format!(
      "Map<{}, {}>",
      render_inner(sink, &key, depth),
      render_inner(sink, &value, depth)
    );
  }
  if decl.module == "core" && decl.name == "Ref" {
    let inner = args.first().cloned().unwrap_or_else(Type::unknown);
    let inner_text = render_inner(sink, &inner, depth);
    return sink.ref_text(&inner_text);
  }
  if decl.module == "core" && decl.name == "Result" {
    let ok = args.first().cloned().unwrap_or_else(Type::unknown);
    let err = args.get(1).cloned().unwrap_or_else(Type::unknown);
    return format!(
      "{{ readonly ok: true; readonly value: {} }} | {{ readonly ok: false; readonly error: {} }}",
      render_inner(sink, &ok, depth),
      render_inner(sink, &err, depth)
    );
  }
  let Some(name) = sink.nominal_name(decl) else {
    return "unknown".to_owned();
  };
  if args.is_empty() {
    name
  } else {
    let args: Vec<String> = args
      .iter()
      .map(|arg| render_inner(sink, arg, depth))
      .collect();
    format!("{name}<{}>", args.join(", "))
  }
}

/// The union parts of an `Option<T>` payload, under the sink's
/// divergence-4 policy (see [`TsTypeSink::option_symbol_on_nested`]
/// and [`TsTypeSink::option_symbol_on_unit`]). The leaf renders
/// nested at the accumulated `depth`, exactly as both original
/// loops did.
pub fn ts_option_parts(sink: &dyn TsTypeSink, ty: &Type, depth: usize) -> Vec<String> {
  if let TypeData::Nominal { decl, args, .. } = ty.data()
    && decl.module == "core"
    && decl.name == "Option"
  {
    let inner = args.first().cloned().unwrap_or_else(Type::unknown);
    let mut parts = ts_option_parts(sink, &inner, depth + 1);
    if sink.option_symbol_on_nested() {
      push_unique(&mut parts, "symbol");
      push_unique(&mut parts, "undefined");
    }
    return parts;
  }
  if sink.option_symbol_on_unit() && matches!(ty.data(), TypeData::Unit) {
    // `Option<()>` (and any other empty-carrying payload): `()` is
    // `void` here, but `Some(())` is the marker symbol, not
    // `undefined`, so include `symbol` alongside.
    let mut parts = vec![render_ts_type_depth(sink, ty, true, depth)];
    push_unique(&mut parts, "symbol");
    return parts;
  }
  vec![render_ts_type_depth(sink, ty, true, depth)]
}

fn push_unique(parts: &mut Vec<String>, part: &str) {
  if !parts.iter().any(|existing| existing == part) {
    parts.push(part.to_owned());
  }
}

/// A record/interface field key: bare when an identifier, quoted
/// otherwise. The one spelling both renderers (and the shadow
/// `key_text` helper) share.
pub fn ts_record_key(name: &str) -> String {
  if is_ts_ident(name) {
    name.to_owned()
  } else {
    quote_ts_string(name)
  }
}

fn is_ts_ident(name: &str) -> bool {
  let mut chars = name.chars();
  chars.next().is_some_and(|first| {
    (first.is_alphabetic() || first == '_' || first == '$')
      && chars.all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$')
  })
}

/// A double-quoted, escaped string literal.
fn quote_ts_string(text: &str) -> String {
  let mut out = String::from("\"");
  for ch in text.chars() {
    match ch {
      '"' => out.push_str("\\\""),
      '\\' => out.push_str("\\\\"),
      '\n' => out.push_str("\\n"),
      '\r' => out.push_str("\\r"),
      '\t' => out.push_str("\\t"),
      ch if ch.is_control() => {
        use std::fmt::Write as _;
        let _ = write!(out, "\\u{:04x}", u32::from(ch));
      },
      ch => out.push(ch),
    }
  }
  out.push('"');
  out
}
