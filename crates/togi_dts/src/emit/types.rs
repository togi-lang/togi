use togi_hir::Item;
use togi_types::{DeclKey, EffectApp, EffectRow, Type, TypeData};

use super::{
  Ctx,
  effects::substitute_effect_args,
  util::{key, param_name},
};
use crate::ts_render::{TsTypeSink, render_ts_type, ts_record_key};

/// The `.d.ts` emission policy for the shared renderer
/// (`crate::ts_render`); see `TsTypeSink` for the numbered
/// divergences this choice fixes.
struct EmitSink<'c>(&'c Ctx<'c>);

impl TsTypeSink for EmitSink<'_> {
  fn depth_cap(&self) -> Option<usize> {
    None
  }

  fn param_text(&self, name: &str) -> String {
    name.to_owned()
  }

  fn wrap_union(&self, _nested: bool, _parts_len: usize) -> bool {
    false
  }

  fn option_symbol_on_nested(&self) -> bool {
    // ADR-0015: `Some(None)` is the `Symbol.for('togi.none:1')`
    // marker at runtime, so the union must include `symbol` —
    // flattening to `T | undefined` would let a strict consumer
    // narrow that symbol to `T`.
    true
  }

  fn option_symbol_on_unit(&self) -> bool {
    true
  }

  fn ref_text(&self, inner: &str) -> String {
    // The shared mutable cell is a plain `{ value: T }` object.
    format!("{{ value: {inner} }}")
  }

  fn jsx_text(&self) -> String {
    // `Jsx` is the configured JSX runtime's element type
    // (ADR-0018). With a `jsxImportSource` configured, name that
    // runtime's `JSX.Element` (imported in `import_lines`) so
    // `.tsx` consumers can use the component as JSX. Without one,
    // render self-contained `unknown` (never `any`, like `Extern`)
    // so the declaration file stays valid under `tsc --strict`
    // with no JSX runtime types installed.
    if self.0.jsx_import_source.is_some() {
      self.0.jsx_used.set(true);
      format!("{}.Element", self.0.jsx_alias)
    } else {
      "unknown".to_owned()
    }
  }

  fn handlers_suffix(&self, effects: &EffectRow) -> Option<String> {
    self.0.handlers_type(effects)
  }

  fn fn_ret_nested(&self, promised: bool) -> bool {
    promised
  }

  fn nominal_name(&self, decl: &DeclKey) -> Option<String> {
    Some(self.0.ts_name(decl))
  }

  fn record_key(&self, name: &str) -> String {
    ts_record_key(name)
  }
}

impl Ctx<'_> {
  /// Renders a lowered type as TypeScript. `nested` parenthesizes
  /// function types (generic arguments, union members).
  pub(super) fn ty(&self, ty: &Type, nested: bool) -> String {
    render_ts_type(&EmitSink(self), ty, nested)
  }

  /// The trailing `handlers` parameter type for a row needing
  /// evidence (a handled effect or an effect variable), or `None`
  /// for a pure/native row. Keyed by effect name, as emitted `$h`.
  pub(super) fn handlers_type(&self, row: &EffectRow) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for app in row.sorted_effects() {
      if app.is_native() {
        continue;
      }
      parts.push(format!(
        "{}: {}",
        key(&app.decl.name),
        self.effect_app_type(&app)
      ));
    }
    if !row.vars.is_empty() {
      parts.push("[effect: string]: unknown".to_owned());
    }
    if parts.is_empty() {
      None
    } else {
      Some(format!("{{ {} }}", parts.join("; ")))
    }
  }

  /// One effect application as a type (`Log`, `State<string>`).
  /// A local effect that is not exported has no name a consumer can
  /// refer to, so its handler object shape is inlined instead
  /// (`handlers: { Log: { log(message: string): void } }`).
  pub(super) fn effect_app_type(&self, app: &EffectApp) -> String {
    if let Some(shape) = self.inline_effect_shape(app) {
      return shape;
    }
    let name = self.ts_name(&app.decl);
    if app.args.is_empty() {
      name
    } else {
      let args: Vec<String> = app.args.iter().map(|arg| self.ty(arg, true)).collect();
      format!("{name}<{}>", args.join(", "))
    }
  }

  /// The inlined handler shape of a local, unexported effect
  /// application, or `None` when the effect's interface name is
  /// usable (exported here, or imported from another module).
  pub(super) fn inline_effect_shape(&self, app: &EffectApp) -> Option<String> {
    // A `std` prelude effect (ADR-0016/0030) is declared by no
    // module, so no interface name exists for it anywhere: inline
    // its fixed handler shape, mirroring the operation signatures
    // in `togi_types` (`std_operation_type`).
    if app.decl.module == "core" {
      return match app.decl.name.as_str() {
        "Clock" => Some("{ now(): number; }".to_owned()),
        "Console" => Some(
          "{ error(message: string): void; log(message: string): void; warn(message: string): void; }"
            .to_owned(),
        ),
        "Net" => Some("{ fetch(url: string): Promise<string>; }".to_owned()),
        "Random" => Some("{ randomInt(min: number, max: number): number; }".to_owned()),
        "Task" => Some(
          "{ all<T>(tasks: Array<() => Promise<T> | T>): Promise<Array<T>>; allMap<A, B>(items: Array<A>, f: (item: A) => Promise<B> | B): Promise<Array<B>>; race<T>(tasks: Array<() => Promise<T> | T>): Promise<T>; sleep(ms: number): Promise<void>; spawn<T>(task: () => Promise<T> | T): void; }"
            .to_owned(),
        ),
        _ => None,
      };
    }
    if app.decl.module != self.module {
      return None;
    }
    let item = self.tree.items.iter().find_map(|item| {
      if let Item::Effect(item) = item
        && item.name == app.decl.name
      {
        Some(item)
      } else {
        None
      }
    })?;
    if self.type_exported(item.exported, &item.name) {
      return None;
    }
    let decl = togi_types::effect_decl(self.db, self.package, self.file, item.id);
    let mut members: Vec<String> = Vec::new();
    for (op_index, operation) in decl.operations.iter().enumerate() {
      let hir_op = item.operations.get(op_index);
      let mut params: Vec<String> = Vec::new();
      for (index, ty) in operation.params.iter().enumerate() {
        let name = hir_op.and_then(|op| op.params.get(index)).map_or_else(
          || format!("arg{index}"),
          |param| param_name(&param.name, index),
        );
        let substituted = substitute_effect_args(ty, &item.generic_params, &app.args, 0);
        params.push(format!("{name}: {}", self.ty(&substituted, false)));
      }
      let ret = substitute_effect_args(&operation.ret, &item.generic_params, &app.args, 0);
      members.push(format!(
        "{}({}): {};",
        operation.name,
        params.join(", "),
        self.promise_ret(&ret, &operation.effects)
      ));
    }
    if members.is_empty() {
      Some("{}".to_owned())
    } else {
      Some(format!("{{ {} }}", members.join(" ")))
    }
  }

  /// The return type under `Async`: `Promise<R>`, unless the written
  /// return type already is a promise.
  pub(super) fn promise_ret(&self, ret: &Type, row: &EffectRow) -> String {
    let is_async = row
      .effects
      .iter()
      .any(|app| app.decl.module == "core" && app.decl.name == "Async");
    if is_async && !matches!(ret.data(), TypeData::Promise(_)) {
      format!("Promise<{}>", self.ty(ret, true))
    } else {
      self.ty(ret, false)
    }
  }
}
