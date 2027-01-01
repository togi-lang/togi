//! Signature lowering (ADR-0003): HIR type annotations become [`Type`]s.
//!
//! The queries here are *position-free*: they read only the plain
//! (source-map-free) item trees, so editing a function body — which never
//! reaches the item tree — cannot re-run them, and a comment-only edit
//! backdates them. Problems found while lowering (a missing parameter
//! annotation, a missing exported return type, a cyclic alias) are
//! recorded as [`TypeIssue`]s with position-free locations; the rangeful
//! diagnostic queries in [`crate::infer`] map them onto CST ranges.
//!
//! Lowering resolves a type name the way resolution does (ADR-0023):
//! generic parameters of the owning item, then local `struct`/`enum`/
//! `type` declarations, then an imported declaration traced through
//! re-exports to its origin, then the built-in type names. A dotted
//! name whose first segment is a namespace import names a declaration
//! of that module; any other dotted name (`THREE.Mesh`) is `Extern`.
//! Aliases expand (with generic substitution and cycle detection);
//! parameters' record types are open, every other record is closed.

use std::collections::{BTreeMap, BTreeSet};

use togi_db::{
  CYCLIC_ALIAS_CODE,
  Db,
  INVALID_METHOD_RECEIVER_CODE,
  MISSING_ANNOTATION_CODE,
  MISSING_RETURN_TYPE_CODE,
  Package,
  SourceFile,
  TYPE_MISMATCH_CODE,
};
use togi_hir::{
  self,
  ExprId,
  ImportBindingKind,
  Item,
  ItemId,
  ModuleItemTree,
  PatternId,
  StructItem,
  Type as HirType,
  TypeAliasItem,
  TypeField,
  TypeId,
};

use crate::ty::{DeclKey, EffectApp, EffectRow, EffectVar, RowTail, Type, TypeData};

mod decls;
mod effects;
mod item;
mod lower;
mod methods;
mod queries;
mod return_effects;
mod types;

pub use decls::{
  DeclKind,
  DeclOrigin,
  decl_key_of,
  export_origin,
  local_decl,
  namespace_module,
  resolve_type_path,
  target_module,
};
pub use effects::{EffectDecl, OperationSig, effect_decl, effect_has_ctl, resolve_effect_origin};
pub use item::{item_signature, merged_receiver_bounds};
pub use lower::LowerCtx;
pub use methods::{
  MethodDecl,
  body_generics,
  methods_of_decl,
  resolve_decl_for_path,
  visible_methods_of_decl,
};
pub use queries::{
  derived_default_type,
  derived_hash_type,
  enum_variants,
  struct_fields,
  type_alias_target,
};
pub use types::{
  AliasTarget,
  EnumVariants,
  FieldSig,
  FnSignature,
  IssueAt,
  ParamSig,
  StructFields,
  TypeIssue,
  VariantSig,
};

pub(crate) use self::queries::substitute_type_params;
use self::{
  effects::{dedup_issues, lower_decl_fields},
  types::{generic_map, owner_key},
};
