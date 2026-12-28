use togi_types::{DeclKey, EffectRow, Type};

use super::ModuleChecker;
use crate::ts_render::{TsTypeSink, render_ts_type_depth, ts_record_key};

/// The shadow-program policy for the shared renderer
/// (`crate::ts_render`); see `TsTypeSink` for the numbered
/// divergences this choice fixes.
struct ShadowSink<'c> {
  checker: &'c ModuleChecker<'c>,
  generics: &'c [String],
}

impl TsTypeSink for ShadowSink<'_> {
  fn depth_cap(&self) -> Option<usize> {
    Some(64)
  }

  fn param_text(&self, name: &str) -> String {
    if self.generics.iter().any(|g| g == name) {
      name.to_owned()
    } else {
      "unknown".to_owned()
    }
  }

  fn wrap_union(&self, nested: bool, parts_len: usize) -> bool {
    nested && parts_len > 1
  }

  fn option_symbol_on_nested(&self) -> bool {
    false
  }

  fn option_symbol_on_unit(&self) -> bool {
    false
  }

  fn ref_text(&self, inner: &str) -> String {
    // The runtime cell. togi's `get`/`set`/`update` are compiled
    // away (`emit_ref_method`), so JavaScript never sees them.
    format!("{{ value: {inner} }}")
  }

  fn jsx_text(&self) -> String {
    // The shadow spelling of `Jsx` is the `ReactNode` union,
    // spelled structurally over the global `JSX` namespace the
    // shadow program's JSX types declare (a bare `ReactNode`
    // name would not resolve outside the `react` module). The
    // element arm also requires the `type`/`props` fields a
    // real `JSX.Element` (a React element) declares, so a plain
    // object cannot satisfy it through a weak/empty element
    // interface. `unknown` would accept any extern value at a
    // `Jsx` boundary; with no JSX types installed the namespace
    // error is filtered during mapping and the boundary stays
    // silent, as before.
    "string | number | boolean | null | undefined | (JSX.Element & { readonly type: unknown; readonly props: {} })"
      .to_owned()
  }

  fn handlers_suffix(&self, _effects: &EffectRow) -> Option<String> {
    None
  }

  fn fn_ret_nested(&self, _promised: bool) -> bool {
    true
  }

  fn nominal_name(&self, decl: &DeclKey) -> Option<String> {
    if decl.module == self.checker.file_path {
      // An effect declaration also lands here when named in a
      // type; only struct/enum/alias names were registered.
      Some(self.checker.shadow_type_name(&decl.name))
    } else {
      // A known local/foreign name may still be an effect (not a
      // type we emitted); the shadow type declarations and
      // sibling `.d.ts` files cover the rest.
      self.checker.foreign_type_names.get(decl).cloned()
    }
  }

  fn record_key(&self, name: &str) -> String {
    ts_record_key(name)
  }

  fn int_text(&self) -> String {
    if self.checker.branded && !self.checker.suppress_brand.get() {
      "__TogiInt".to_owned()
    } else {
      "number".to_owned()
    }
  }
}

impl ModuleChecker<'_> {
  /// Renders a lowered togi type as shadow TypeScript. `generics`
  /// are the type parameter names in scope (empty outside a type
  /// declaration, where parameters become `unknown`).
  pub(super) fn ts_type(&self, ty: &Type, generics: &[String], nested: bool) -> String {
    self.ts_type_depth(ty, generics, nested, 0)
  }

  /// Renders `ty` with `Int` as plain `number` even in the
  /// branded pass, for asserted placeholder types of
  /// extern-tainted values (see `suppress_brand`).
  pub(super) fn ts_type_plain(&self, ty: &Type, generics: &[String], nested: bool) -> String {
    let was = self.suppress_brand.get();
    self.suppress_brand.set(true);
    let text = self.ts_type(ty, generics, nested);
    self.suppress_brand.set(was);
    text
  }

  pub(super) fn ts_type_depth(
    &self,
    ty: &Type,
    generics: &[String],
    nested: bool,
    depth: usize,
  ) -> String {
    let sink = ShadowSink {
      checker: self,
      generics,
    };
    render_ts_type_depth(&sink, ty, nested, depth)
  }
}
