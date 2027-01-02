//! Stable codes for semantic diagnostics.

/// The code of every "not supported yet" diagnostic.
pub const UNSUPPORTED_CODE: &str = "togi/unsupported";

/// The code of a value name that resolves to no binding or JS global.
pub const UNRESOLVED_NAME_CODE: &str = "togi/unresolved-name";

/// The code of a type name that resolves to no declared or built-in type.
pub const UNRESOLVED_TYPE_CODE: &str = "togi/unresolved-type";

/// The code of an item name defined twice in one namespace of a module.
pub const DUPLICATE_ITEM_CODE: &str = "togi/duplicate-item";

/// An expression nested deeper than the compiler's recursion limit
/// (type inference or name resolution): checking stopped there
/// instead of silently treating the subtree as unchecked.
pub const DEPTH_EXCEEDED_CODE: &str = "togi/depth-exceeded";

/// The code of an assignment to a binding not declared `mut`.
pub const ASSIGN_TO_IMMUTABLE_CODE: &str = "togi/assign-to-immutable";

/// The code of a closure assigning to a `let mut` binding declared
/// outside the closure (ADR-0006).
pub const MUTABLE_CAPTURE_CODE: &str = "togi/mutable-capture";

/// The code of a bare variant name matching variants of several enums.
pub const AMBIGUOUS_VARIANT_CODE: &str = "togi/ambiguous-variant";

/// The code of an enum variant field named like the discriminant tag.
pub const TAG_FIELD_CLASH_CODE: &str = "togi/tag-field-clash";

/// The code of an import or re-export of a name the target togi module
/// does not export (ADR-0031).
pub const MISSING_EXPORT_CODE: &str = "togi/missing-export";

/// The code of a name brought in by two `export *` re-exports (ADR-0018).
pub const EXPORT_STAR_CLASH_CODE: &str = "togi/export-star-clash";

/// The code of an import cycle among togi modules (ADR-0031).
pub const IMPORT_CYCLE_CODE: &str = "togi/import-cycle";

/// The code of a relative `.tg` specifier naming no file in the package.
pub const UNRESOLVED_MODULE_CODE: &str = "togi/unresolved-module";

/// The code of an or-pattern whose alternatives bind different names.
pub const OR_PATTERN_CODE: &str = "togi/or-pattern";

/// The code of a `PascalCase` pattern name that is no variant or constant
/// in scope (ADR-0008: such a name never binds).
pub const UNKNOWN_VARIANT_CODE: &str = "togi/unknown-variant";

/// The code of a pattern field that does not name a declared field of a
/// multi-field constructor, or names a field the constructor lacks.
pub const PATTERN_FIELD_CODE: &str = "togi/pattern-field";

/// The code of a positional argument to a constructor with more than one
/// field (ADR-0021: every argument must be named then).
pub const UNNAMED_CONSTRUCTION_CODE: &str = "togi/unnamed-construction";

/// The code of a positional constructor argument after a named one.
pub const POSITIONAL_AFTER_NAMED_CODE: &str = "togi/positional-after-named";

/// The code of an unnamed field of a multi-field struct or variant
/// declaration (ADR-0021: every field must have a name then).
pub const UNNAMED_FIELD_CODE: &str = "togi/unnamed-field";

/// The code of a line in a `'''…'''` string that does not start with the
/// indentation of its closing `'''` (ADR-0008).
pub const MULTILINE_INDENT_CODE: &str = "togi/multiline-indent";

/// The code of a call to a built-in `panic`/`unreachable` (ADR-0013) with
/// the wrong arguments.
pub const NEVER_CALL_CODE: &str = "togi/never-call";

/// The code of a spread in a constructor call where spread is not allowed
/// (a variant or single-field constructor, or not the sole first argument).
pub const CONSTRUCTOR_SPREAD_CODE: &str = "togi/constructor-spread";

/// The code of `new` applied to a togi struct or variant constructor.
pub const NEW_CONSTRUCTOR_CODE: &str = "togi/new-constructor";

/// The code of a relative module specifier with no file extension
/// (ADR-0031: the extension is required).
pub const MISSING_EXTENSION_CODE: &str = "togi/missing-extension";

/// A termination contract (`#[total]` / `#[decreases(...)]`,
/// ADR-0029) the body does not show.
pub const TERMINATION_CODE: &str = "togi/termination";

/// The code of a value whose type does not match the expected type
/// (ADR-0003).
pub const TYPE_MISMATCH_CODE: &str = "togi/type-mismatch";

/// A tuple indexed with `[N]` instead of `.N`, an out-of-range tuple
/// index, or a `.N` access on a non-tuple value.
pub const TUPLE_INDEX_CODE: &str = "togi/tuple-index";

/// An array pattern (`[a, b]`) destructuring a tuple value instead of
/// a tuple pattern (`(a, b)`).
pub const ARRAY_PATTERN_ON_TUPLE_CODE: &str = "togi/array-pattern-on-tuple";

/// A tagged-template tag (or other callee position) whose type is
/// not callable: not a function, not `Extern`, and not an unbound
/// variable that can still be pinned to a function type.
pub const NOT_CALLABLE_CODE: &str = "togi/not-callable";

/// The code of a named-function parameter without a `: Type` annotation
/// (ADR-0003: parameter types are required).
pub const MISSING_ANNOTATION_CODE: &str = "togi/missing-annotation";

/// The code of a top-level `let` undetermined at declaration.
///
/// Its inferred type still has an `Unknown` hole outside a function
/// type (an empty container, `None`, a `.try` error payload).
/// Top-level bindings resolve once at declaration (S6b,
/// Rust-style), so the hole must be annotated — never re-typed
/// per use.
pub const NEEDS_TYPE_ANNOTATION_CODE: &str = "togi/needs-type-annotation";

/// The code of a `Map`/`Set` key, or of an element that an `Array` search
/// method looks for, that JavaScript compares by reference (ADR-0025).
pub const REFERENCE_KEY_CODE: &str = "togi/reference-key";

/// The code of an exported function without a `-> Type` return annotation
/// (ADR-0003: an exported return type is part of the interface).
pub const MISSING_RETURN_TYPE_CODE: &str = "togi/missing-return-type";

/// The code of a `type` alias that (directly or indirectly) expands to
/// itself.
pub const CYCLIC_ALIAS_CODE: &str = "togi/cyclic-alias";

/// The code of a fresh record literal carrying a field the expected
/// record type does not declare (ADR-0003's excess-property rule).
pub const EXCESS_FIELD_CODE: &str = "togi/excess-field";

/// The code of a value used where an `Int` is required (an index, a
/// range bound) that is not an `Int` (ADR-0017).
pub const INT_EXPECTED_CODE: &str = "togi/int-expected";

/// The code of a private function in a recursive call-graph cycle
/// without a return-type annotation (ADR-0003).
pub const RECURSIVE_INFERENCE_CODE: &str = "togi/recursive-inference";

/// A `match` that does not cover every value of its subject type
/// (for `Extern`/`Unknown` subjects, one without a catch-all arm).
pub const NON_EXHAUSTIVE_MATCH_CODE: &str = "togi/non-exhaustive-match";

/// A `match` arm that can never be reached because earlier arms
/// already cover its pattern. Reported as a warning: emission
/// continues.
pub const UNREACHABLE_ARM_CODE: &str = "togi/unreachable-arm";

/// A function or closure parameter pattern that does not match every
/// value of the parameter type (ADR-0008 "Functional forms").
pub const REFUTABLE_PARAMETER_CODE: &str = "togi/refutable-parameter";

/// More than one `_` capture hole in a single call (ADR-0008
/// "Functional forms", ticket 03).
pub const MULTIPLE_CAPTURES_CODE: &str = "togi/multiple-captures";

/// A call `value.name(…)` on a nominal receiver that names no method
/// (and no field of function type) of the receiver's type.
pub const NO_METHOD_CODE: &str = "togi/no-method";

/// A field access or construction naming a field the record, struct
/// or variant does not have — or a construction omitting a required
/// field.
pub const NO_FIELD_CODE: &str = "togi/no-field";

/// An exported function whose inferred effects are not declared
/// (ADR-0007: exported functions must write their effect row).
pub const MISSING_EFFECTS_CODE: &str = "togi/missing-effects";

/// A function value whose effect row does not fit the expected row
/// (for example an effectful closure where a pure `fn(T) -> U` is
/// expected).
pub const EFFECT_MISMATCH_CODE: &str = "togi/effect-mismatch";

/// A call whose row definitely includes `Async` without a `.await`
/// (ADR-0007).
pub const MISSING_AWAIT_CODE: &str = "togi/missing-await";

/// A `.await` on a value that is neither a `Promise`/`Extern` nor a
/// call whose row definitely includes `Async`.
pub const NEEDLESS_AWAIT_CODE: &str = "togi/needless-await";

/// An unhandled non-native effect performed by module top-level code.
pub const UNHANDLED_EFFECT_CODE: &str = "togi/unhandled-effect";

/// A `handle` that does not cover every operation of an effect it
/// handles (ADR-0007).
pub const MISSING_HANDLER_CLAUSE_CODE: &str = "togi/missing-handler-clause";

/// A bare operation name provided by several effects in scope.
pub const AMBIGUOUS_OPERATION_CODE: &str = "togi/ambiguous-operation";

/// Two different effects with one name in a single row: handlers are
/// keyed by effect name, so such a row has no evidence object (ADR-0007).
pub const EFFECT_NAME_CLASH_CODE: &str = "togi/effect-name-clash";

/// An `as` cast outside `unsafe { … }` and outside a direct argument
/// of an extern (JS) call (ADR-0004).
pub const HABIT_AS_CAST_CODE: &str = "togi/habit-as-cast";

/// A return function type missing a signature effect variable
/// (ADR-0007), so its convention is unknowable at call sites.
pub const RETURN_EFFECT_VAR_CODE: &str = "togi/return-effect-var";

/// `new Map(...)` / `new Set(...)`: collections are built with
/// `Map::new(...)` / `Set::new(...)`; `new` is for JS extern classes.
pub const HABIT_NEW_COLLECTION_CODE: &str = "togi/habit-new-collection";

/// A method declaration whose receiver is not a `struct`/`enum`
/// declared in this module (ADR-0021, ADR-0005): methods attach only
/// to nominal types, in the module that declares the type.
pub const INVALID_METHOD_RECEIVER_CODE: &str = "togi/invalid-method-receiver";
