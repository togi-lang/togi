use super::{
  ConstructorTarget,
  EffectRow,
  ExprId,
  FnConvention,
  IntrinsicCallKind,
  PatternId,
  Type,
  TypeIssue,
  VariantPatternInfo,
};

/// The pruned type of one binding (a `let`/pattern/parameter name).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BindingType {
  /// The bound name.
  pub name: String,
  /// Its inferred (pruned) type.
  pub ty: Type,
  /// The pattern that bound it.
  pub pattern: PatternId,
}

/// The result of inferring one body: pruned types for every expression
/// and pattern (arena order), every binding, the return type, and the
/// issues found. Position-free (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct BodyTypes {
  /// `(expression, pruned type)` in arena order.
  pub expr_types: Vec<(ExprId, Type)>,
  /// `(pattern, subject type)` in arena order.
  pub pattern_types: Vec<(PatternId, Type)>,
  /// Every name bound by a pattern, in binding order.
  pub bindings: Vec<BindingType>,
  /// The function's return type: the annotation when written, else the
  /// inferred tail/`return` type. `None` for non-function items.
  pub return_type: Option<Type>,
  /// The pruned type of every declared parameter, in declaration order
  /// (the annotation when written, else the type the body determines);
  /// empty for non-function items. Feeds the `togi/missing-annotation`
  /// fix.
  pub param_types: Vec<Type>,
  /// Inference problems, in discovery order.
  pub issues: Vec<TypeIssue>,
  /// The final constructor inference chose for a bare variant name
  /// several enums provide (ADR-0023), by expression. Codegen emits
  /// this choice instead of resolution's first candidate.
  pub expr_ctors: Vec<(ExprId, ConstructorTarget)>,
  /// The final constructor pattern inference chose for such a name,
  /// with field runtime keys assigned against the chosen target.
  pub pattern_ctors: Vec<(PatternId, VariantPatternInfo)>,
  /// `match` expressions proven exhaustive over a concrete type:
  /// codegen drops their runtime `non-exhaustive match` throw.
  /// Matches over `Extern`/`Unknown` (which require a catch-all arm)
  /// are never listed, so their throw stays.
  pub exhaustive_matches: Vec<ExprId>,
  /// How each `?` (propagate) expression was typed, by expression:
  /// codegen emits only the check the operand's type calls for
  /// (`Option` or `Result`); `Dynamic` (an `Extern`/`Unknown`
  /// operand) keeps a runtime shape test.
  pub propagates: Vec<(ExprId, PropagateKind)>,
  /// The intrinsic `Option`/`Result` method each call expression
  /// was typed as, by expression. Codegen emits these inline
  /// (ADR-0014); a call with no entry is an ordinary call.
  pub intrinsic_calls: Vec<(ExprId, IntrinsicCall)>,
  /// For a `Some(…)` construction (call or constructor value), the
  /// payload type `T` of the resulting `Option<T>`: when `T` may be
  /// empty, codegen wraps an empty payload in the next
  /// `togi.none:n` marker (ADR-0015).
  pub some_payloads: Vec<(ExprId, Type)>,
  /// The asserted type of each `as` cast, by the cast's argument
  /// expression (the cast lowers to its argument, so the argument
  /// is the only key available; several casts on one argument
  /// record only the outermost). The extern shadow checker
  /// (`togi_dts`) forwards the cast through this type.
  pub cast_types: Vec<(ExprId, Type)>,
  /// Calls to the built-in `decode::<T>(raw)` (ADR-0009's inline form),
  /// by expression, with the concrete `T` pinned by the turbofish:
  /// codegen lowers each through its codec generator for `T`.
  pub decode_calls: Vec<(ExprId, Type)>,
  /// Calls inference resolved to a method or associated function on
  /// a nominal type, by call expression: codegen emits
  /// `Type$name(receiver, …)` (ADR-0005).
  pub method_calls: Vec<(ExprId, MethodCall)>,
  /// Method expressions used as values (a qualified path
  /// `Shape::area`, or a bound member `shape.area`), by expression.
  pub method_values: Vec<(ExprId, MethodValue)>,
  /// The row of effects this body performs, pruned (concrete effects
  /// plus declared effect parameters; unbound row variables dropped).
  /// `None` only for the provisional cycle value. Feeds the exported
  /// declaration rule and [`fn_effect_row`].
  pub effect_row: Option<EffectRow>,
  /// Expressions codegen still cannot emit: `(expression, unsupported
  /// message)` for each `ctl` operation used as a value (ADR-0016).
  /// Performed or handled `ctl` operations emit as generators
  /// (ADR-0007/0016) and `fn` operations by evidence passing, so they
  /// are not listed. `togi_codegen` turns these into
  /// `togi/unsupported` diagnostics.
  pub effect_uses: Vec<(ExprId, String)>,
  /// For each `handle` expression, its operation clauses' resolved
  /// `(effect name, operation name)` pairs in written order (`return`
  /// clauses excluded): codegen groups clauses by effect name into
  /// the handlers object, and the HIR clause alone does not name its
  /// effect. Only clean, fully resolved handles are recorded.
  pub handle_effects: Vec<(ExprId, Vec<(String, String)>)>,
  /// For each `handle` expression handling at least one `ctl`
  /// operation, its `ctl` clauses' `(effect name, operation name)`
  /// pairs in written order: codegen drives such handles with a
  /// generator trampoline instead of evidence passing (ADR-0016).
  pub ctl_handle_effects: Vec<(ExprId, Vec<(String, String)>)>,
  /// The calling convention of each call's instantiated row after
  /// solving, by call expression (ADR-0007): codegen names the
  /// callee variant and applies its convention statically.
  pub call_conventions: Vec<(ExprId, FnConvention)>,
  /// For each function-valued expression, its own convention and
  /// the convention of the slot it flows into (when inference
  /// checked it against an expected function type), by expression.
  pub value_conventions: Vec<(ExprId, ValueConvention)>,
  /// Generic parameters this item uses as a `Map`/`Set` key in its
  /// body, directly or transitively through a call (ADR-0025):
  /// `togi/reference-key` checks the instantiated argument at each
  /// call site, where the key type is concrete.
  pub keyed_params: Vec<KeyedParam>,
}

/// One generic parameter used as a collection key inside a body,
/// with the key type template it appears in (still in terms of the
/// declaring item's parameters, so callers substitute first).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyedParam {
  /// The parameter's owner key (`module path#item name`).
  pub owner: String,
  /// The parameter's index within its declaration.
  pub index: u32,
  /// The written parameter name.
  pub name: String,
  /// The collection the parameter keys (`Map` or `Set`), or the
  /// `Array` search method (`includes`, `indexOf`, `lastIndexOf`)
  /// whose element the parameter is searched for.
  pub collection: &'static str,
  /// The full key type template (e.g. the parameter itself, or
  /// `Option<T>` when the parameter is nested in the key).
  pub key: Type,
}

/// One function-valued expression's own and slot conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ValueConvention {
  /// The convention of the expression's own (pruned) function type.
  pub own: FnConvention,
  /// The convention of the expected type at this expression, when
  /// inference checked it against one.
  pub slot: Option<FnConvention>,
  /// Whether the expression's own row needs the evidence argument.
  pub own_needs_evidence: bool,
  /// Whether the slot's row needs the evidence argument.
  pub slot_needs_evidence: bool,
  /// The slot function type's parameter count, when the expected
  /// type is a function type: a wrapped JavaScript function
  /// (`Math.max` flowing into an effectful slot) declares no
  /// usable parameter list of its own, so the slot's count is the
  /// arity its callers pass.
  pub slot_param_count: Option<usize>,
}

/// A call resolved to a user method (ADR-0005), for codegen.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodCall {
  /// The JavaScript function name (`Type$name`).
  pub js_name: String,
  /// The declaring module's package-relative path.
  pub module: String,
  /// Whether the method takes `self` (the receiver is explicit in
  /// the emitted call either way).
  pub has_self: bool,
  /// The receiver expression for a dot call (`shape.area()`); `None`
  /// for a qualified call (`Shape::area(shape)`), whose first
  /// argument is the receiver.
  pub receiver: Option<ExprId>,
  /// The convention of the method's declared row (its minimal
  /// variant): the unsuffixed name is this variant (ADR-0007).
  pub concrete: super::ConcreteMode,
}

/// A method used as a value, for codegen.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodValue {
  /// The JavaScript function name (`Type$name`).
  pub js_name: String,
  /// The declaring module's package-relative path.
  pub module: String,
  /// The bound receiver expression for a member value
  /// (`shape.area`); `None` for a qualified path (`Shape::area`),
  /// which emits as the plain function.
  pub receiver: Option<ExprId>,
  /// The method's explicit parameter count (excluding `self`): a
  /// bound member value forwards exactly this many arguments.
  pub arity: usize,
  /// The convention of the method's declared row (its minimal
  /// variant): the unsuffixed name is this variant (ADR-0007).
  pub concrete: super::ConcreteMode,
}

/// Whether a `?` operand is an `Option`, a `Result`, or too opaque
/// (`Extern`/`Unknown`) to tell statically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PropagateKind {
  /// `Option<T>` — `None` returns `undefined` from the enclosing
  /// function.
  Option,
  /// `Result<T, E>` — `Err` returns the whole `Err` object.
  Result,
  /// An `Extern`/`Unknown` operand: codegen tests the runtime
  /// shape (null vs a boolean `ok` field).
  Dynamic,
}

/// An intrinsic `Option`/`Result` method call (ADR-0024's names in
/// camelCase), with the receiver kind inference settled on by the
/// receiver's type.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IntrinsicCall {
  /// The method name as written (`.unwrapOr`, `.mapErr`, …).
  pub method: String,
  /// The classified method (see [`IntrinsicCallKind`]): consumers
  /// match on this instead of re-matching `method`.
  pub kind: IntrinsicCallKind,
  /// `true` for a `Result` receiver, `false` for an `Option`.
  pub is_result: bool,
}

impl BodyTypes {
  /// The inferred type of `id`, if recorded.
  #[must_use]
  pub fn expr_type(&self, id: ExprId) -> Option<&Type> {
    self
      .expr_types
      .iter()
      .find(|(expr, _)| *expr == id)
      .map(|(_, ty)| ty)
  }

  /// The asserted type of an `as` cast whose argument is `id`, if
  /// recorded (the outermost cast when several wrap one argument).
  #[must_use]
  pub fn cast_type(&self, id: ExprId) -> Option<&Type> {
    self
      .cast_types
      .iter()
      .rev()
      .find(|(expr, _)| *expr == id)
      .map(|(_, ty)| ty)
  }

  /// The subject type `id` was checked against, if recorded.
  #[must_use]
  pub fn pattern_type(&self, id: PatternId) -> Option<&Type> {
    self
      .pattern_types
      .iter()
      .find(|(pattern, _)| *pattern == id)
      .map(|(_, ty)| ty)
  }
}
