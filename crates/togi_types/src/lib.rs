//! Type checking over HIR (ADR-0003, ADR-0035): interned types,
//! signature lowering, and a first bidirectional body inference, all as
//! salsa queries over `togi_hir`.
//!
//! The query layout follows what changes independently:
//!
//! * `item_signature`, `struct_fields`, `enum_variants` and
//!   `type_alias_target` are position-free and read only item trees, so
//!   editing a body never re-runs them (their problems are recorded as
//!   position-free [`TypeIssue`]s).
//! * `infer_body` is likewise position-free (pruned types plus issues
//!   keyed by arena IDs); `signature_diagnostics`,
//!   `infer_body_diagnostics` and `module_type_diagnostics` map issues
//!   onto CST ranges.
//! * `module_diagnostics` here is the whole-compiler gate: HIR's
//!   diagnostics plus the type diagnostics above, in source order.
//!   (`togi_hir::module_diagnostics` cannot call into this crate — the
//!   dependency runs the other way — so composition lives here.)

pub mod infer;
pub mod pkg_interface;
pub mod retention;
pub mod signatures;
pub mod ty;

pub use pkg_interface::{
  BarePkgFields,
  BarePkgTypeDecl,
  SUPPORTED_INTERFACE_VERSION,
  bare_pkg_fn_is_pure,
  bare_pkg_fn_signature,
  bare_pkg_fn_type,
  bare_pkg_fn_type_with_origin,
  bare_pkg_method_names,
  bare_pkg_method_signature,
  bare_pkg_module_key,
  bare_pkg_resolved_dts,
  bare_pkg_signature_by_js_name,
  bare_pkg_type_decl,
  bare_source_entry_exports,
  relative_fn_is_pure,
  split_bare,
};

pub use crate::{
  infer::{
    BindingType,
    BodyTypes,
    DEFAULT_MAX_CHAINS,
    EffectExplanation,
    EffectOriginKind,
    EffectStep,
    IntrinsicCall,
    IntrinsicCallKind,
    MUTATING_COLLECTION_METHODS,
    MethodCall,
    MethodValue,
    PropagateKind,
    ValueConvention,
    call_graph_sccs,
    dump_types,
    explain_effect,
    fn_effect_row,
    fn_return_type,
    infer_body,
    infer_body_diagnostics,
    module_diagnostics,
    module_type_diagnostics,
    signature_diagnostics,
    with_write_root,
    write_root_error,
  },
  retention::{RetentionSummary, builtin_method, fn_retention, imported_fn_retention},
  signatures::{
    AliasTarget,
    DeclKind,
    DeclOrigin,
    EffectDecl,
    FieldSig,
    FnSignature,
    IssueAt,
    MethodDecl,
    OperationSig,
    ParamSig,
    StructFields,
    TypeIssue,
    VariantSig,
    effect_decl,
    effect_has_ctl,
    enum_variants,
    item_signature,
    merged_receiver_bounds,
    methods_of_decl,
    resolve_effect_origin,
    struct_fields,
    type_alias_target,
    visible_methods_of_decl,
  },
  ty::{
    ConcreteMode,
    DeclKey,
    EffectApp,
    EffectRow,
    EffectVar,
    FnConvention,
    RowTail,
    Type,
    TypeData,
  },
};

/// Crate name.
pub const NAME: &str = "togi_types";

/// Returns the crate name.
#[must_use]
pub const fn name() -> &'static str {
  NAME
}

/// Returns the name of the `togi_hir` dependency.
#[must_use]
pub const fn togi_hir_name() -> &'static str {
  togi_hir::name()
}

#[cfg(test)]
mod tests {
  use super::name;

  #[test]
  fn name_is_stable() {
    assert_eq!(name(), "togi_types");
  }
}
