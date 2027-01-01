//! Name resolution (ADR-0023): lexical scopes per block, `let` shadowing,
//! module items visible in any order, and separate value and type
//! namespaces. Unresolved value names fall back to a fixed, sorted list of
//! JavaScript globals ([`JS_GLOBALS`]); unresolved type names fall back to
//! the built-in type names ([`BUILTIN_TYPES`]) and the JavaScript-global
//! class names ([`JS_GLOBAL_TYPES`], extern types a user declaration
//! shadows). Anything else is a
//! diagnostic with a "did you mean" suggestion when a close name is in
//! scope. Resolution operates on HIR plus its source maps and never panics
//! on broken trees: every arena access is checked.

use std::collections::{BTreeMap, BTreeSet};

use togi_db::{
  AMBIGUOUS_OPERATION_CODE,
  ASSIGN_TO_IMMUTABLE_CODE,
  CONSTRUCTOR_SPREAD_CODE,
  DEPTH_EXCEEDED_CODE,
  DUPLICATE_ITEM_CODE,
  Db,
  Diagnostic,
  EXPORT_STAR_CLASH_CODE,
  IMPORT_CYCLE_CODE,
  MISSING_EXPORT_CODE,
  MISSING_EXTENSION_CODE,
  MUTABLE_CAPTURE_CODE,
  NEVER_CALL_CODE,
  NEW_CONSTRUCTOR_CODE,
  OR_PATTERN_CODE,
  PATTERN_FIELD_CODE,
  POSITIONAL_AFTER_NAMED_CODE,
  Package,
  SourceFile,
  TAG_FIELD_CLASH_CODE,
  UNKNOWN_VARIANT_CODE,
  UNNAMED_CONSTRUCTION_CODE,
  UNNAMED_FIELD_CODE,
  UNRESOLVED_MODULE_CODE,
  UNRESOLVED_NAME_CODE,
  UNRESOLVED_TYPE_CODE,
};
use togi_syntax::{Fix, FixSafety, TextEdit, TextRange, TextSize};

use crate::{
  ArrayPatternElement,
  Body,
  BodySourceMap,
  CallArg,
  ConstructorKind,
  ConstructorTarget,
  EnumItem,
  Expr,
  ExprId,
  ForIterable,
  IfCondition,
  ImportBindingKind,
  Item,
  ItemId,
  ModuleItemTree,
  ModuleResolution,
  NeverKind,
  NumberConstant,
  Param,
  PathVariantField,
  Pattern,
  PatternId,
  RecordField,
  ResolvedBody,
  ResolvedExpr,
  ResolvedPattern,
  Statement,
  StructItem,
  Type,
  TypeId,
  VariantPatternField,
  VariantPatternInfo,
  WriteCapture,
  WriteRoot,
  WriteRootKind,
  lowering::{
    function_body_with_source_map,
    module_exports,
    module_item_tree,
    module_item_tree_with_source_map,
  },
};

mod bodies;
mod calls;
mod ctor;
mod diagnostics;
mod effects;
mod exprs;
mod imports;
mod module;
mod origins;
mod patterns;
mod scopes;
mod statements;
mod type_checks;
mod write_roots;

#[cfg(test)]
mod tests;

pub use self::{
  bodies::resolve_body,
  effects::STD_EFFECTS,
  module::resolve_module,
  write_roots::write_root_ranges,
};
use self::{
  bodies::{Resolver, module_value_candidates},
  ctor::{CtorEnv, EnumDecl, ctor_env, field_runtime_key, struct_target},
  diagnostics::PositionalCheck,
  effects::{BindingKind, EffectEnv, effect_env, effect_origin_decl},
  imports::{
    LinkTarget,
    cycle_diagnostic,
    explicit_export_names,
    export_all_diagnostics,
    link_target,
    missing_export,
    missing_extension_diagnostic,
    tag_clash_diagnostics,
    unnamed_field_diagnostics,
    unresolved_module,
  },
  origins::{
    ExportedDecl,
    ctor_display,
    export_origin,
    exported_decl,
    find_derived_target,
    find_method_target,
    import_binding,
    pattern_bind_name,
    target_is_named,
    target_module,
  },
  scopes::{
    Binding,
    declared_type_names,
    index_of_expr,
    index_of_pattern,
    local_type_generic_params,
    pattern_binds,
  },
  type_checks::{
    SuggestionIndex,
    TypeWalk,
    did_you_mean,
    duplicate_diagnostics,
    duplicate_param_diagnostics,
    is_pascal_case,
    matched_field,
    suggestion_threshold,
    unknown_message,
    walk_effect_terms,
    walk_type,
  },
};

/// The brace/parenthesis habit code, shared with the parser's
/// declaration diagnostics (`togi_syntax::diagnostics`): named fields
/// use `{ … }`, a single unnamed field `( … )` (ADR-0021).
pub const BRACE_FIELDS_CODE: &str = "togi/habit-brace-fields";

/// The built-in type names (the spec's list), sorted. They live only in
/// the type namespace: `Number` the type does not clash with the `Number`
/// JavaScript global of the same name in the value namespace.
pub const BUILTIN_TYPES: &[&str] = &[
  "Array", "BigInt", "Bool", "Int", "JsArray", "JsMap", "Jsx", "Map", "Never", "Number", "Option",
  "Promise", "Ref", "Result", "Set", "String", "Unknown",
];

/// The JavaScript-global class names that also live in the type
/// namespace (#7), sorted.
///
/// Every [`JS_GLOBALS`] entry that is a class (a constructor with
/// instances usable as a type) and is not already a [`BUILTIN_TYPES`]
/// name. Namespace objects (`Atomics`, `JSON`, `Math`, `Reflect`),
/// plain values (`Infinity`, `NaN`) and lowercase globals
/// (`customElements`, `fetch`, …) are values only and stay out. A user
/// declaration of the same name shadows the extern type.
pub const JS_GLOBAL_TYPES: &[&str] = &[
  "AbortController",
  "AbortSignal",
  "AggregateError",
  "ArrayBuffer",
  "BigInt64Array",
  "BigUint64Array",
  "Blob",
  "Boolean",
  "BroadcastChannel",
  "Buffer",
  "CustomEvent",
  "DataView",
  "Date",
  "Element",
  "Error",
  "EvalError",
  "Event",
  "EventTarget",
  "File",
  "FinalizationRegistry",
  "Float32Array",
  "Float64Array",
  "FormData",
  "HTMLElement",
  "Headers",
  "Int16Array",
  "Int32Array",
  "Int8Array",
  "IntersectionObserver",
  "Iterator",
  "MessageChannel",
  "MutationObserver",
  "Node",
  "Object",
  "PerformanceObserver",
  "Proxy",
  "RangeError",
  "ReadableStream",
  "ReferenceError",
  "RegExp",
  "Request",
  "ResizeObserver",
  "Response",
  "SharedArrayBuffer",
  "SharedWorker",
  "Symbol",
  "SyntaxError",
  "TextDecoder",
  "TextEncoder",
  "TransformStream",
  "TypeError",
  "URIError",
  "URL",
  "URLSearchParams",
  "Uint16Array",
  "Uint32Array",
  "Uint8Array",
  "Uint8ClampedArray",
  "WeakMap",
  "WeakRef",
  "WeakSet",
  "WebSocket",
  "Worker",
  "WritableStream",
  "XMLHttpRequest",
];

/// Whether `name` is a JavaScript-global class usable as a type (#7).
#[must_use]
pub fn is_js_global_type(name: &str) -> bool {
  JS_GLOBAL_TYPES.binary_search(&name).is_ok()
}

/// The JavaScript globals a bare value name may fall back to (ADR-0019).
///
/// ECMAScript built-ins plus the common Web/Node globals, sorted (byte
/// order). A fixed list, so resolution is deterministic and testable.
pub const JS_GLOBALS: &[&str] = &[
  "AbortController",
  "AbortSignal",
  "AggregateError",
  "Array",
  "ArrayBuffer",
  "Atomics",
  "BigInt",
  "BigInt64Array",
  "BigUint64Array",
  "Blob",
  "Boolean",
  "BroadcastChannel",
  "Buffer",
  "Bun",
  "CSS",
  "CustomEvent",
  "DataView",
  "Date",
  "Deno",
  "Element",
  "Error",
  "EvalError",
  "Event",
  "EventTarget",
  "File",
  "FinalizationRegistry",
  "Float32Array",
  "Float64Array",
  "FormData",
  "HTMLElement",
  "Headers",
  "Infinity",
  "Int16Array",
  "Int32Array",
  "Int8Array",
  "IntersectionObserver",
  "Intl",
  "Iterator",
  "JSON",
  "Map",
  "Math",
  "MessageChannel",
  "MutationObserver",
  "NaN",
  "Node",
  "Number",
  "Object",
  "PerformanceObserver",
  "Promise",
  "Proxy",
  "RangeError",
  "ReadableStream",
  "ReferenceError",
  "Reflect",
  "RegExp",
  "Request",
  "ResizeObserver",
  "Response",
  "Set",
  "SharedArrayBuffer",
  "SharedWorker",
  "String",
  "Symbol",
  "SyntaxError",
  "Temporal",
  "TextDecoder",
  "TextEncoder",
  "TransformStream",
  "TypeError",
  "URIError",
  "URL",
  "URLSearchParams",
  "Uint16Array",
  "Uint32Array",
  "Uint8Array",
  "Uint8ClampedArray",
  "WeakMap",
  "WeakRef",
  "WeakSet",
  "WebSocket",
  "Worker",
  "WritableStream",
  "XMLHttpRequest",
  "__dirname",
  "__filename",
  "alert",
  "atob",
  "btoa",
  "cancelAnimationFrame",
  "clearInterval",
  "clearTimeout",
  "console",
  "crypto",
  "customElements",
  "decodeURI",
  "decodeURIComponent",
  "document",
  "encodeURI",
  "encodeURIComponent",
  "eval",
  "exports",
  "fetch",
  "globalThis",
  "history",
  "isFinite",
  "isNaN",
  "localStorage",
  "location",
  "module",
  "navigator",
  "parseFloat",
  "parseInt",
  "performance",
  "process",
  "queueMicrotask",
  "requestAnimationFrame",
  "require",
  "self",
  "sessionStorage",
  "setInterval",
  "setTimeout",
  "structuredClone",
  "undefined",
  "window",
];

pub fn is_js_global(name: &str) -> bool {
  JS_GLOBALS.binary_search(&name).is_ok()
}

/// Depth guards: lowering is recursive over the CST too, but resolution
/// must not overflow the stack on deeply nested broken input.
pub const MAX_DEPTH: usize = 512;
