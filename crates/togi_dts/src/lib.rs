//! TypeScript declaration (`.d.ts`) generation (ADR-0001): the plain
//! declarations a TypeScript user of the emitted JavaScript sees.
//!
//! [`emit_dts`] renders one module's exported declarations from its HIR
//! item tree and the lowered signatures in `togi_types`, mirroring the
//! runtime JavaScript `togi_codegen` emits: structs and enums are
//! erased (a one-field struct is a branded type, an enum a
//! discriminated union), methods of an exported type are exported
//! `Type$name` functions, a function whose effect row needs evidence
//! takes a trailing `handlers` parameter (the `$h` object, keyed by
//! effect name), and `Async` in a row makes the return type a
//! `Promise`. Types that togi cannot name exactly (`Extern`, an
//! unbound inference variable) become `unknown`, never `any`.
//! `Option<T>` is flat `T | undefined` and `Result<T, E>` the
//! `{ ok: true, value } | { ok: false, error }` union (ADR-0015).
//! `TSDoc` comments pass through unchanged (ADR-0010). No module with
//! diagnostics emits anything. Per ADR-0028 the file starts with
//! `/** @togi-interface 1 */` and each exported declaration's `TSDoc`
//! block ends with an `@togi` tag holding its exact togi signature.

/// `.d.ts` emission from HIR item trees and lowered signatures.
pub mod emit;
pub mod extern_check;
/// Parsing ADR-0028 `@togi` interface tags back from `.d.ts` text.
pub mod interface;
pub mod shadow;
mod ts_render;

pub use crate::{
  emit::emit_dts,
  extern_check::check_module_externs,
  interface::{TogiDtsInterface, TogiDtsItem, parse_togi_dts_interface},
};

/// Crate name.
pub const NAME: &str = "togi_dts";

/// Returns the crate name.
#[must_use]
pub const fn name() -> &'static str {
  NAME
}

/// Returns the name of the `togi_types` dependency.
#[must_use]
pub const fn togi_types_name() -> &'static str {
  togi_types::name()
}

#[cfg(test)]
mod tests;
