//! CST → HIR lowering, as salsa queries.
//!
//! `module_item_tree_with_source_map` reads signatures only (no bodies),
//! `function_body_with_source_map` lowers one item's body, the plain
//! `module_item_tree` / `function_body` queries project the position-free
//! halves (so a text-only edit backdates their consumers), and
//! `module_diagnostics` concatenates syntax, lowering and resolution
//! diagnostics in source order. Unsupported constructs do not stop
//! lowering: they become `Unsupported` HIR nodes plus a `togi/unsupported`
//! diagnostic in the relevant source map, and emission refuses to run while
//! any diagnostic exists.

use std::collections::BTreeSet;

use togi_db::{
  AMBIGUOUS_VARIANT_CODE,
  Db,
  Diagnostic,
  MULTILINE_INDENT_CODE,
  MULTIPLE_CAPTURES_CODE,
  Package,
  SourceFile,
  UNKNOWN_VARIANT_CODE,
  UNRESOLVED_NAME_CODE,
  UNRESOLVED_TYPE_CODE,
};
use togi_syntax::{
  AnyTogiArgument,
  AnyTogiArmBody,
  AnyTogiArrayPatternElement,
  AnyTogiAttributeArgument,
  AnyTogiClosureParameters,
  AnyTogiEffectOperation,
  AnyTogiEffectTerm,
  AnyTogiElseBody,
  AnyTogiExpression,
  AnyTogiFunctionBody,
  AnyTogiHandlerClause,
  AnyTogiIfCondition,
  AnyTogiImportSpecifiers,
  AnyTogiItem,
  AnyTogiJsxAttribute,
  AnyTogiJsxAttributeValue,
  AnyTogiJsxChild,
  AnyTogiJsxTagName,
  AnyTogiPathSegment,
  AnyTogiPattern,
  AnyTogiRecordKey,
  AnyTogiRecordMember,
  AnyTogiRecordPatternField,
  AnyTogiStatement,
  AnyTogiType,
  AnyTogiVariantPatternField,
  AstNode,
  TextRange,
  TextSize,
  TogiAttributes,
  TogiBlockExpression,
  TogiCallArguments,
  TogiClosureExpression,
  TogiComposeExpression,
  TogiFieldList,
  TogiLetStatement,
  TogiModule,
  TogiName,
  TogiParameter,
  TogiParameters,
  TogiTypeParameters,
};

use crate::{
  ArrayPatternElement,
  BinaryOp,
  Body,
  BodySourceMap,
  BodyWithSourceMap,
  BuiltinBound,
  CallArg,
  EffectAliasItem,
  EffectItem,
  EffectOperation,
  EffectTermHir,
  EnumItem,
  EnumVariant,
  ExportAllItem,
  ExportDefaultItem,
  ExportNamedItem,
  ExportSpecifierItem,
  Expr,
  ExprId,
  FnItem,
  ForIterable,
  HandlerClause,
  IfCondition,
  ImportBinding,
  ImportBindingKind,
  ImportItem,
  Item,
  ItemId,
  ItemSourceMap,
  JsxAttribute,
  JsxTag,
  LiteralPattern,
  LoopInvariant,
  MatchArm,
  MethodReceiver,
  ModuleExports,
  ModuleItemTree,
  ModuleItemTreeSourceMap,
  ModuleItemTreeWithSourceMap,
  Param,
  PathVariantField,
  Pattern,
  PatternId,
  RecordField,
  RecordPatternField,
  RefinementGuard,
  RefinementTarget,
  Statement,
  StructItem,
  TopLevelItem,
  Type,
  TypeAliasItem,
  TypeField,
  TypeId,
  UnaryOp,
  UnsupportedItem,
};

mod attributes;
mod calls;
mod control;
mod dedent;
mod diagnostics;
mod entities;
mod exports;
mod exprs;
mod items;
mod jsx;
mod names;
mod ops;
mod patterns;
mod reexports;
mod statements;
mod strings;
mod types;

#[cfg(test)]
mod tests;

use self::{
  attributes::{AttributePosition, parse_attributes, report_unsupported_attributes},
  calls::{call_hole_count, path_segment_names},
  dedent::dedent_quasis,
  exports::{ExportKind, lower_export_all, lower_export_default, lower_export_named, lower_import},
  exprs::{BodyBuilder, lower_fn_body},
  items::{collect_items, collect_items_from_root, cst_item_at, type_alias_indices},
  names::{
    clean_jsx_text,
    decode_jsx_entities,
    decode_jsx_string,
    expr_label,
    jsx_name_text,
    jsx_tag_name_text,
    name_range,
    name_text,
    statement_label,
  },
  ops::binary_op,
  reexports::{local_export_kind, order_root_exports, reexport_target_exports},
  strings::{decode_string_literal, decode_string_literal_inner, record_key_text},
  types::{
    Signature,
    TypeBuilder,
    brace_delimited,
    lower_effect_terms,
    lower_fields,
    lower_generic_params,
    lower_opt_fields,
    lower_parameter,
    lower_params,
    lower_signature_parts,
    syntax_parameters,
  },
};
pub use self::{
  diagnostics::module_diagnostics,
  exports::module_exports,
  exprs::{function_body, function_body_with_source_map, lower_expr_snippet},
  items::{module_item_tree, module_item_tree_with_source_map},
  reexports::module_links,
};
