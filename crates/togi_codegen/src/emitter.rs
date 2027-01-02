use std::{
  cell::RefCell,
  collections::{BTreeMap, BTreeSet},
};

use oxc_allocator::{ArenaVec, GetAllocator};
use oxc_ast::{
  ast::{
    Argument,
    AssignmentOperator,
    BinaryOperator,
    Expression,
    IdentifierName,
    LogicalOperator,
    ObjectPropertyKind,
    PropertyKey,
    Statement,
    UnaryOperator,
  },
  builder::AstBuilder,
};
use oxc_span::Span;
use togi_db::Package;
use togi_hir::{self, BinaryOp, ExprId, ResolvedExpr, ResolvedPattern, UnaryOp};
use togi_syntax::TextRange;

use crate::{
  derive::{HelperImports, eq::EqShape},
  patterns::PathSeg,
  scope::Scope,
  tco::TcoCtx,
};

/// Whether an effect row needs evidence passing (ADR-0007): it
/// contains a handled (non-native) effect or an effect variable.
/// Natives (`Async`/`Js`) have no evidence.
pub fn row_needs_evidence(row: &togi_types::EffectRow) -> bool {
  row.effects.iter().any(|app| !app.is_native()) || !row.vars.is_empty()
}

/// Whether `row` has an open effect variable (`with e`).
pub const fn row_has_var(row: &togi_types::EffectRow) -> bool {
  !row.vars.is_empty()
}

/// The variant name of `base` at `mode`: the unsuffixed name is the
/// minimal (concrete-row) variant, the others take the mode suffix
/// (ADR-0007).
#[must_use]
pub fn variant_name(
  base: &str,
  mode: togi_types::ConcreteMode,
  concrete: togi_types::ConcreteMode,
) -> String {
  if mode == concrete {
    base.to_owned()
  } else {
    format!("{base}{}", mode.suffix())
  }
}

/// A reference to an effect-polymorphic named function (ADR-0007):
/// codegen names the variant of the slot/call instead of the plain
/// declaration. Recorded per body by the variant analysis in
/// `lib.rs`, keyed by expression arena index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolyTarget {
  /// A same-module function: its plain JavaScript name.
  Local {
    /// The plain (unsuffixed) JavaScript name.
    base: String,
    /// The declared row's concrete convention.
    concrete: togi_types::ConcreteMode,
  },
  /// An imported function: variant imports are registered lazily
  /// under the origin module's exported variant name.
  Import {
    /// The local binding name as written.
    local: String,
    /// The specifier as written in this module.
    source: String,
    /// The exported stem in the origin module.
    exported: String,
    /// The declared row's concrete convention.
    concrete: togi_types::ConcreteMode,
  },
  /// A namespace member (`ns.member`): the member name varies.
  NsMember {
    /// The exported member name.
    member: String,
    /// The declared row's concrete convention.
    concrete: togi_types::ConcreteMode,
  },
  /// A method (dot call, qualified call or method value).
  Method {
    /// The plain JavaScript name (`Type$name`).
    js_name: String,
    /// The declaring module's package-relative path.
    module: String,
    /// The declared row's concrete convention.
    concrete: togi_types::ConcreteMode,
  },
  /// A local `fn` declaration: its suffixed declarations share the
  /// looked-up JavaScript base name.
  LocalFn {
    /// The local function's written name.
    name: String,
    /// The declared row's concrete convention.
    concrete: togi_types::ConcreteMode,
  },
}

impl PolyTarget {
  /// The declared row's concrete convention.
  #[must_use]
  pub const fn concrete(&self) -> togi_types::ConcreteMode {
    match self {
      Self::Local { concrete, .. }
      | Self::Import { concrete, .. }
      | Self::NsMember { concrete, .. }
      | Self::Method { concrete, .. }
      | Self::LocalFn { concrete, .. } => *concrete,
    }
  }
}

/// Where a pattern binding's uses live, for the uninformed-leaf
/// copy fallback in `emit_pattern_bindings`: a single body expression
/// (a match arm, or an `if let`/`while let`/`for` body), or the
/// statements following a `let` in its enclosing block plus that
/// block's tail.
#[derive(Debug, Clone)]
pub enum PatternUseCtx {
  Body(ExprId),
  Following {
    statements: Vec<togi_hir::Statement>,
    tail: Option<ExprId>,
    /// Bodies following the enclosing one (top-level statements are
    /// each their own body), scanned in order after `statements`.
    bodies: Vec<togi_hir::Body>,
  },
}

#[allow(
  clippy::struct_excessive_bools,
  reason = "independent emission-mode flags (JSX helpers, test mode)"
)]
pub struct Emitter<'a> {
  pub builder: AstBuilder<'a>,
  /// Exported names already emitted by a named re-export in this
  /// module, so companion re-exports never duplicate an identifier
  /// across specifiers or `export { … } from '…'` statements.
  pub emitted_exports: rustc_hash::FxHashSet<String>,
  pub temp_counter: usize,
  pub scopes: Vec<Scope>,
  pub all_user_names: BTreeSet<String>,
  pub final_module_scope: Scope,
  /// The package being emitted, for resolving relative `.tg` specifiers.
  pub package: Package,
  /// This module's package-relative path (the base for specifiers).
  pub from_path: String,
  /// Names referenced as values anywhere in this module (plus the local
  /// names of local `export { … }` specifiers): an imported binding
  /// outside this set — or one whose target export is type-only — is
  /// erased from the emitted import.
  pub used_names: BTreeSet<String>,
  /// Resolution classifications for the body currently being emitted,
  /// keyed by arena index (`ExprId.0` / `PatternId.0`).
  pub expr_resolved: BTreeMap<u32, ResolvedExpr>,
  /// Pattern classifications for the current body, by arena index.
  pub pattern_resolved: BTreeMap<u32, ResolvedPattern>,
  /// Matches of the current body inference proved exhaustive, by
  /// arena index.
  pub exhaustive_matches: BTreeSet<u32>,
  /// How each `?` of the current body was typed (typed `Option`,
  /// typed `Result`, or `Dynamic` for an opaque operand).
  pub propagates: BTreeMap<u32, togi_types::PropagateKind>,
  /// Intrinsic `Option`/`Result` calls of the current body, by
  /// call-expression arena index.
  pub intrinsic_calls: BTreeMap<u32, togi_types::IntrinsicCall>,
  /// Payload types of `Some(…)` constructions of the current body.
  pub some_payloads: BTreeMap<u32, togi_types::Type>,
  /// Concrete types pinned by built-in `decode::<T>(…)` calls of the
  /// current body, by call-expression arena index.
  pub decode_calls: BTreeMap<u32, togi_types::Type>,
  /// Synthetic `decode` helper functions this module needs, in
  /// first-use order: `(js name, pinned type)`. Each helper's body is
  /// the codec generator's output for its type, appended like the
  /// derived functions (ADR-0009).
  pub decode_helpers: Vec<(String, togi_types::Type)>,
  /// Pruned expression types of the current body (the receiver
  /// types intrinsic and built-in member calls dispatch on).
  pub expr_types: BTreeMap<u32, togi_types::Type>,
  /// Pruned types of the current top-level item's declared
  /// parameters, in declaration order (empty for non-function
  /// items): the resolved identity a parameter's entry copy
  /// dispatches on, so a written alias or qualified name and a
  /// same-named local declaration resolve to their true nominal.
  pub body_param_types: Vec<togi_types::Type>,
  /// Pruned pattern subject types of the current body (the
  /// `Option<T>` a `Some` pattern decodes against).
  pub pattern_types: BTreeMap<u32, togi_types::Type>,
  /// Method calls inference resolved, by call-expression arena index.
  pub method_calls: BTreeMap<u32, togi_types::MethodCall>,
  /// Method values inference resolved, by expression arena index.
  pub method_values: BTreeMap<u32, togi_types::MethodValue>,
  /// Cross-module method/derived-helper imports this module
  /// references, with the local binding each is referenced by
  /// (same-named helpers from different modules are aliased apart,
  /// see [`HelperImports`]): emitted as imports at the top.
  pub helper_imports: HelperImports,
  /// Nested-`None` decode temporaries declared for the pattern
  /// subject currently being matched, keyed by subject and path
  /// (see [`Self::declare_decode_temps`]): each decode level is
  /// computed once into a temporary instead of being rebuilt
  /// inline at every test and binding. Saved and restored around
  /// each subject site, so a nested match gets its own entries.
  pub decode_temps: BTreeMap<String, String>,
  /// Guard substitution for the match arm currently being tested:
  /// pattern binding name → (subject base, access path). While a
  /// guard lowers, a reference to a substituted name emits its access
  /// path instead of an identifier, so the guard folds into the arm
  /// condition (`_t.type === 'Rect' && _t.width > 10`) and the
  /// bindings are only declared inside the arm body. Saved and
  /// restored around each guard (a guard may contain a nested match
  /// with guards of its own).
  pub guard_paths: BTreeMap<String, (String, Vec<PathSeg>)>,
  /// Scope depth at which the current guard started lowering: a
  /// binding shadowing a substituted name inside the guard (a nested
  /// `let`, match arm, closure parameter, …) suppresses substitution
  /// for that name.
  pub guard_depth: usize,
  /// The evidence variable (`$h`, `$h1`, …) in scope for the code
  /// being lowered, if any: a function's trailing `$h` parameter, a
  /// `handle` block's handlers constant, or the variable those
  /// shadow. `None` at module top level and inside a function whose
  /// row needs no evidence. Saved and restored around every function
  /// boundary and `handle` (clause bodies keep the outer evidence).
  pub evidence: Option<String>,
  /// The `resume` parameter of the async `ctl` operation clause
  /// currently being lowered, if any: its JavaScript name and the
  /// scope count at that clause's parameter scope. Calls to it lower
  /// as `await resume(…)` (the trampoline's `resume` is `async`);
  /// cleared across every nested function boundary and suppressed
  /// when an inner scope rebinds `resume`.
  pub async_resume: Option<(String, usize)>,
  /// Whether the code being lowered runs inside a generator function
  /// (`function*`): a function whose residual row contains a `ctl`
  /// effect, the handled expression of a `ctl` `handle`, or a closure
  /// performing `ctl`. Only then may lowering emit `yield` /
  /// `yield*`. Saved and restored around every function boundary and
  /// plain arrow (ADR-0016).
  pub in_gen: bool,
  /// Effect declarations (by key) that declare a `ctl` operation and
  /// appear in the current body's types: a call whose callee row
  /// contains one is a `yield*` in generator context, and a function
  /// whose row contains one emits as a generator (ADR-0016).
  pub ctl_effect_decls: BTreeSet<togi_types::DeclKey>,
  /// The callee being lowered at a call site: a function name there
  /// receives the evidence as a trailing argument, so it is not
  /// wrapped like a function value (see `evidence_bound_value`).
  pub callee: Option<ExprId>,
  /// Resolved operation-clause effects per `handle` of the current
  /// body (see `BodyTypes::handle_effects`), by arena index.
  pub handle_effects: BTreeMap<u32, Vec<(String, String)>>,
  /// The `ctl` operation clauses per `handle` of the current body
  /// (see `BodyTypes::ctl_handle_effects`), by arena index: a handle
  /// listed here lowers with a generator trampoline (ADR-0016).
  pub ctl_handle_effects: BTreeMap<u32, Vec<(String, String)>>,
  /// Declared parameter counts of the effect operations the current
  /// body names, by expression arena index: an operation used as a
  /// value with no evidence in scope becomes a forwarding arrow
  /// over exactly these parameters plus `$h`.
  pub operation_arities: BTreeMap<u32, usize>,
  /// Local names for the automatic JSX runtime helpers (`_jsx`,
  /// `_jsxs`, `_Fragment` from `react/jsx-runtime`, ADR-0018), picked
  /// to avoid every user-written name; the used flags record which
  /// helpers this module actually emitted so the import names only
  /// those.
  pub jsx_helper: String,
  pub jsxs_helper: String,
  pub fragment_helper: String,
  pub jsx_used: bool,
  pub jsxs_used: bool,
  pub fragment_used: bool,
  /// Whether returns of the function currently being lowered are
  /// normalised with `?? undefined` (ADR-0015): an exported
  /// function whose return type is a top-level `Option<T>`, so a
  /// `null` arriving from JavaScript never escapes past the
  /// `.d.ts`'s `T | undefined` promise. Cleared inside closures.
  pub normalize_option_return: bool,
  /// The `#[ensures(...)]` clauses of the function currently being
  /// lowered (ADR-0029), checked at every return; empty outside a
  /// contracted function and inside nested closures/local `fn`s.
  pub ensures: Vec<togi_hir::ContractClause>,
  /// The return-refinement guards (ADR-0029) of the function currently
  /// being lowered, checked at every return like `ensures`; empty
  /// outside a function with a refined return type.
  pub refinement_returns: Vec<togi_hir::RefinementGuard>,
  /// The JSX runtime import source (`compilerOptions.jsxImportSource`
  /// of the nearest `tsconfig.json`, ADR-0018), e.g. `preact`.
  pub jsx_import_source: String,
  /// Whether `"jsx": "preserve"` emits native JSX instead of
  /// automatic-runtime calls.
  pub jsx_preserve: bool,
  /// Whether preserved JSX was actually emitted in this module.
  pub jsx_preserved_used: bool,
  /// The name used in contract-violation messages for the function
  /// currently being lowered (ADR-0029).
  pub contract_fn_name: String,
  /// The self-tail-call plan of the function currently being lowered
  /// (see the module docs), if it qualifies for the `_tco` loop:
  /// tail-position self-calls then assign arguments to these
  /// parameters and `continue` instead of returning a fresh call.
  /// Cleared across every nested closure, local `fn` and `handle`
  /// boundary.
  pub tco: Option<TcoCtx>,
  /// Test-mode emission (`togi test`, ADR-0032): `#[test]` functions
  /// emit as exported `$test_<name>`.
  pub test_mode: bool,
  /// `#[derive(Eq)]` shapes of the nominal types appearing in the
  /// current body (ADR-0009), keyed by `(module, name)`: structural
  /// equality reads its fields from here.
  pub eq_shapes: BTreeMap<(String, String), EqShape>,
  /// `#[derive(Ord)]` shapes of the nominal types in the current
  /// body, keyed like [`Self::eq_shapes`]: structural comparison
  /// reads its fields/variants from here.
  pub ord_shapes: BTreeMap<(String, String), EqShape>,
  /// Nominals among the current body's types deriving `Inspect`,
  /// keyed `(module, name)`: interpolation wraps them in
  /// `Type$inspect`.
  pub inspect_nominals: BTreeSet<(String, String)>,
  /// Nominals among the current body's types deriving `Hash`,
  /// keyed `(module, name)`: hash evidence forwards to `Type$hash`.
  pub hash_nominals: BTreeSet<(String, String)>,
  /// Built-in bound evidence to pass at each call site of the
  /// current body, by call-expression arena index: one
  /// `(bound, instantiated type)` per trailing evidence argument,
  /// in emission order (before any `$h` handlers argument).
  pub bound_calls: BTreeMap<u32, Vec<(togi_hir::BuiltinBound, togi_types::Type)>>,
  /// Bound evidence for method values of the current body, by
  /// expression arena index, shaped like [`Self::bound_calls`].
  pub bound_values: BTreeMap<u32, Vec<(togi_hir::BuiltinBound, togi_types::Type)>>,
  /// The bound-evidence parameter names in scope for the function
  /// currently being lowered, keyed `(generic parameter name,
  /// bound)`: `$eq_T` for `T: Eq`, and so on. Set by
  /// `lower_function` (captured lexically by nested closures) and
  /// restored afterwards.
  pub bound_param_names: BTreeMap<(String, &'static str), String>,
  /// Struct declarations (by `(module, name)`) whose runtime value is
  /// a plain object — every struct except a one-field newtype — among
  /// the nominal types in the current body: binding or assigning one
  /// shallow-copies it like a record (ADR-0006).
  pub plain_object_nominals: BTreeSet<(String, String)>,
  /// One-field unnamed newtype struct declarations among the nominal
  /// types in the current body: `id.0` on one is the value itself
  /// (ADR-0021), so it emits no member access.
  pub newtype_nominals: BTreeSet<(String, String)>,
  /// While an `#[invariant(...)]` clause of a one-field newtype struct
  /// lowers, `self` has no expression type in the snippet body, so
  /// `self.0` is known transparent from this flag instead (ADR-0029).
  pub invariant_newtype_self: bool,
  /// Struct declarations' field shapes for type-directed deep
  /// value-semantics copies (issue #1), keyed by `(module, name)`:
  /// a plain struct's named fields, or a one-field newtype's single
  /// unnamed payload field (empty key, mirroring [`EqShape::Struct`]).
  pub copy_shapes: BTreeMap<(String, String), crate::stmt::CopyShape>,
  /// The copy plan of the current body and module (see `copies`):
  /// written shapes, retentions and the pattern-subject context.
  pub copies: crate::copies::CopiesState,
  /// The body context whose pattern bindings are being emitted, if
  /// any: a pattern leaf whose inferred type carries no information
  /// falls back to how this context uses the binding (field assignment
  /// reads as a record, as for uninformed parameters) when deciding
  /// the copy on bind. Set only around an `emit_pattern_bindings`
  /// call (a match arm, an `if let`/`while let`/`for` body, or the
  /// statements following a `let` in its enclosing block) and restored
  /// afterwards.
  pub pattern_use_ctx: Option<PatternUseCtx>,
  /// Prefix for cached nested-`None` marker constants
  /// (`_togi_none_<level>`, ADR-0015), chosen to avoid every
  /// user-written name.
  pub none_prefix: String,
  /// Static `togi.none:<level>` depths this module referenced
  /// through [`Self::none_symbol_expr`]; the caller emits one
  /// `const` per level after the imports. Interior mutability
  /// because the `&self` expression helpers register levels.
  pub none_levels: RefCell<BTreeSet<usize>>,
  /// Prefix for the `@togi-lang/std` driver imports
  /// (`_togi_handleCtl`, …), chosen to avoid every user-written name.
  pub std_prefix: String,
  /// Exported `@togi-lang/std` names this module actually used
  /// (`handleCtl`, `CtlExit`, …), so the import names only those.
  /// Interior mutability because the `&self` exit helpers register.
  pub std_imports: RefCell<BTreeSet<&'static str>>,
  /// Whether a local exit brand (`const _togi_exitSymbol = Symbol()`)
  /// was emitted anywhere: local exits brand their completion
  /// object with it (see `effects::exit`).
  pub exit_symbol_used: RefCell<bool>,
  /// Exit representation stack (ADR-0016): one entry per synthetic
  /// boundary being lowered (a `ctl` wrapper or handler clause),
  /// `true` when exits there must be `@togi-lang/std` `CtlExit`
  /// instances (the boundary is driven by `std` or can pass an
  /// exit on to it), `false` for a purely local completion object.
  pub exit_use_ctl: Vec<bool>,
  /// The variant of the function currently being lowered
  /// (ADR-0007): an enclosing row variable resolves against it.
  /// `Direct` at module top level and inside handler clauses.
  pub variant: togi_types::ConcreteMode,
  /// Whether the code being lowered runs inside an async generator
  /// function (a variant or closure of mode `AsyncGen`, or an async
  /// `ctl` wrapper): `yield*` there delegates an async generator.
  pub in_async_gen: bool,
  /// Calling conventions of the current body's calls, by call
  /// expression arena index (see `BodyTypes::call_conventions`).
  pub call_conventions: BTreeMap<u32, togi_types::FnConvention>,
  /// Own/slot conventions of the current body's function-valued
  /// expressions, by arena index (`BodyTypes::value_conventions`).
  pub value_conventions: BTreeMap<u32, togi_types::ValueConvention>,
  /// References to effect-polymorphic named functions in the
  /// current body, by expression arena index (see [`PolyTarget`]).
  pub poly_targets: BTreeMap<u32, PolyTarget>,
  /// Variant modes a local `fn` name is referenced at in the
  /// current body, by written name: its declaration emits once per
  /// resolved mode.
  pub local_fn_modes: BTreeMap<String, BTreeSet<togi_types::ConcreteMode>>,
  /// Top-level alias initializers in the current body whose variant
  /// is decided module-wide, by initializer expression arena index.
  pub alias_init_modes: BTreeMap<u32, togi_types::ConcreteMode>,
  /// The module-wide variant plan (see `lib.rs`): per-item targets,
  /// alias-initializer modes and local-`fn` reference modes.
  pub plan_targets: BTreeMap<u32, BTreeMap<u32, PolyTarget>>,
  pub plan_alias_inits: BTreeMap<(u32, u32), togi_types::ConcreteMode>,
  pub plan_local_modes: BTreeMap<u32, BTreeMap<String, BTreeSet<togi_types::ConcreteMode>>>,
  /// The call expression currently being lowered under a source
  /// `.await`, if any: an `Async` call there already gets its
  /// `await` from the source spelling (ADR-0007).
  pub awaited_call: Option<ExprId>,
  /// Variant imports registered so far, in registration order:
  /// `(specifier as written, exported variant name, local name)`.
  pub variant_imports: Vec<(String, String, String)>,
  /// `(specifier, exported)` keys already registered, with their
  /// local names.
  pub variant_import_locals: BTreeMap<(String, String), String>,
  /// Local names a variant import may not take (every user name in
  /// the module plus registered locals).
  pub variant_import_taken: BTreeSet<String>,
  /// The `ctl` exit region being lowered (ADR-0016): a real
  /// function boundary (plain `return`/`break` are legal) or a
  /// synthetic one (a `ctl` wrapper generator or handler clause,
  /// where they become a branded completion). `fn_target` names
  /// the enclosing real function; `serial` separates loops of
  /// this region from loops of enclosing regions.
  pub exit_region: ExitRegion,
  /// Loops enclosing the code being lowered, innermost last:
  /// `(loop id, region serial)` pairs. Cleared at real function
  /// boundaries, preserved across synthetic ones.
  pub exit_loops: Vec<ExitLoop>,
  /// Counter for exit-region serials and loop ids (literals in
  /// the emitted branded completions).
  pub exit_next: u32,
  /// Active `switch` break traps (see `emit_match_switch`): a
  /// user `break` targeting the loop enclosing a `switch` match
  /// sets the trap flag and breaks to the switch's label instead
  /// of breaking the switch itself.
  pub match_break_traps: Vec<MatchBreakTrap>,
  /// Expression ids of `resume(…)` calls in tail position of the `ctl`
  /// clause currently being lowered: they lower to the branded
  /// tail-resume marker the driver loop feeds back itself.
  pub tail_resume_calls: BTreeSet<u32>,
  /// The `resume` parameter of the generator `ctl` clause
  /// currently being lowered, if any (its JS name and scope
  /// depth): own-level calls lower as `yield* resume(…)` when
  /// the clause is driven by a generator helper, like
  /// `async_resume` for plain async helpers.
  pub gen_resume: Option<(String, usize)>,
  /// Inline `ctl` loops currently being lowered (ADR-0016): each
  /// entry is one simple handle's loop in the function being
  /// lowered, innermost last. Cleared across function boundaries.
  pub inline_ctl: Vec<InlineCtlCtx>,
  /// A call whose `Gen`/`AsyncGen` delegation is suppressed (the
  /// single handled call of an inline loop, which must produce the
  /// generator object itself): it lowers as a plain call.
  pub suppress_delegate_call: Option<ExprId>,
  /// Force-bind depth while lowering `Task` operation arguments:
  /// their handlers are JavaScript (std), which calls function
  /// arguments — and the elements of array arguments — with no
  /// evidence, so every evidence-needing value in the argument
  /// subtree is bound to the evidence in scope here (ADR-0016).
  /// Cleared at every nested call's arguments and function
  /// boundary, where togi code takes over calling again.
  pub force_bind_evidence: u32,
  /// The callback argument of the native array method being emitted:
  /// only JavaScript calls it, so a JavaScript function stays bare
  /// there (`xs.map(Math.floor)`).
  pub native_callback: Option<togi_hir::ExprId>,
  /// The [`InlineCtlCtx::leave_var`]s some clause sets.
  pub used_leave_vars: BTreeSet<String>,
  /// `for i in 0..xs.length` frames enclosing the code being
  /// lowered, outermost first: `(loop variable, array)` when the
  /// loop is eligible for bounds-check elision (see `loops.rs`),
  /// `(loop variable, None)` when the variable shadows an outer
  /// eligible index without itself being eligible. Cleared at
  /// every function boundary (a closure may run after the loop).
  pub bounds_frames: Vec<(String, Option<String>)>,
}

/// One `ctl` exit region (see [`Emitter::exit_region`]).
#[derive(Clone, Copy)]
pub struct ExitRegion {
  pub fn_target: u32,
  pub synthetic: bool,
  pub serial: u32,
}

/// One inline `ctl` loop being lowered (see
/// [`Emitter::inline_ctl`]): its variables and label, plus the
/// exit-kind/target/value temporaries a clause `break`/`continue`
/// aimed outside the loop records before breaking the label.
#[derive(Clone)]
pub struct InlineCtlCtx {
  pub gen_var: String,
  pub step_var: String,
  pub is_async: bool,
  pub label: String,
  pub exit_kind_var: String,
  pub exit_target_var: String,
  pub exit_value_var: String,
  /// Set by `return resume(…)`: when the handled code is done, its
  /// result leaves the enclosing function.
  pub leave_var: String,
}

/// One loop enclosing the lowered code (see
/// [`Emitter::exit_loops`]).
#[derive(Clone, Copy)]
pub struct ExitLoop {
  pub id: u32,
  pub serial: u32,
}

/// One active `switch` break trap (see
/// [`Emitter::match_break_traps`]): `flag` is the temp a trapped
/// `break` sets, `label` the switch's label it breaks to, and
/// `loop_depth` the `exit_loops` length at the `switch` — a
/// `break` is trapped only at exactly that depth (deeper breaks
/// target loops inside the arm).
#[derive(Clone)]
pub struct MatchBreakTrap {
  pub flag: String,
  pub label: String,
  pub loop_depth: usize,
}

impl ExitRegion {
  pub const TOP: Self = Self {
    fn_target: 0,
    synthetic: false,
    serial: 0,
  };
}

pub const fn binary_operator(op: BinaryOp) -> BinaryOperator {
  match op {
    BinaryOp::Subtract => BinaryOperator::Subtraction,
    BinaryOp::Multiply => BinaryOperator::Multiplication,
    BinaryOp::Power => BinaryOperator::Exponential,
    BinaryOp::Divide => BinaryOperator::Division,
    BinaryOp::Remainder => BinaryOperator::Remainder,
    BinaryOp::LessThan => BinaryOperator::LessThan,
    BinaryOp::GreaterThan => BinaryOperator::GreaterThan,
    BinaryOp::LessOrEqual => BinaryOperator::LessEqualThan,
    BinaryOp::GreaterOrEqual => BinaryOperator::GreaterEqualThan,
    BinaryOp::Equal => BinaryOperator::StrictEquality,
    BinaryOp::NotEqual => BinaryOperator::StrictInequality,
    BinaryOp::Add | BinaryOp::And | BinaryOp::Or => BinaryOperator::Addition,
  }
}

/// `=` or the compound form of an arithmetic operator (`+=`, …). JavaScript's
/// compound assignment evaluates the target once, as togi's does.
pub const fn assignment_operator(operator: Option<BinaryOp>) -> AssignmentOperator {
  match operator {
    Some(BinaryOp::Add) => AssignmentOperator::Addition,
    Some(BinaryOp::Subtract) => AssignmentOperator::Subtraction,
    Some(BinaryOp::Multiply) => AssignmentOperator::Multiplication,
    Some(BinaryOp::Divide) => AssignmentOperator::Division,
    Some(BinaryOp::Remainder) => AssignmentOperator::Remainder,
    _ => AssignmentOperator::Assign,
  }
}

pub const fn unary_operator(op: UnaryOp) -> UnaryOperator {
  match op {
    UnaryOp::Negate => UnaryOperator::UnaryNegation,
    UnaryOp::Plus => UnaryOperator::UnaryPlus,
    UnaryOp::Not => UnaryOperator::LogicalNot,
  }
}

/// The value of a JavaScript number literal (decimal, exponent, `0x`, `0o`,
/// `0b`, `_` separators). Prefixed literals accumulate in `f64`, rounding as
/// JavaScript does for values beyond 2^53.
pub fn number_value(raw: &str) -> f64 {
  let cleaned: String = raw.chars().filter(|c| *c != '_').collect();
  for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
    let digits = cleaned
      .strip_prefix(prefix)
      .or_else(|| cleaned.strip_prefix(&prefix.to_uppercase()));
    if let Some(digits) = digits {
      return digits
        .chars()
        .filter_map(|c| c.to_digit(radix))
        .fold(0.0, |acc, digit| {
          acc.mul_add(f64::from(radix), f64::from(digit))
        });
    }
  }
  cleaned.parse::<f64>().unwrap_or(f64::NAN)
}

pub fn is_valid_ident(name: &str) -> bool {
  let mut chars = name.chars();
  match chars.next() {
    Some(first) if first.is_alphabetic() || first == '_' || first == '$' => {},
    _ => return false,
  }
  chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
}

pub fn span_of(range: TextRange) -> Span {
  Span::new(u32::from(range.start()), u32::from(range.end()))
}

/// Whether `ty` mentions an effect parameter owned by `owner`
/// anywhere in its function rows (ADR-0007): such a signature
/// needs variants even when the function's own row is undeclared
/// (a returned closure over the variable, as in `compose`).
pub fn type_mentions_effect_param(ty: &togi_types::Type, owner: &str) -> bool {
  match ty.data() {
    togi_types::TypeData::Function {
      params,
      ret,
      effects,
    } =>
      effects
        .vars
        .iter()
        .any(|var| matches!(var, togi_types::EffectVar::Param { owner: o, .. } if o == owner))
        || params
          .iter()
          .any(|param| type_mentions_effect_param(param, owner))
        || type_mentions_effect_param(ret, owner),
    togi_types::TypeData::Array(elem) | togi_types::TypeData::Set(elem) =>
      type_mentions_effect_param(elem, owner),
    togi_types::TypeData::Promise(inner) => type_mentions_effect_param(inner, owner),
    togi_types::TypeData::Map(key, value) =>
      type_mentions_effect_param(key, owner) || type_mentions_effect_param(value, owner),
    togi_types::TypeData::Tuple(elems) | togi_types::TypeData::Union(elems) => elems
      .iter()
      .any(|elem| type_mentions_effect_param(elem, owner)),
    togi_types::TypeData::Record { fields, .. } => fields
      .iter()
      .any(|(_, ty)| type_mentions_effect_param(ty, owner)),
    togi_types::TypeData::Nominal { args, .. } => args
      .iter()
      .any(|arg| type_mentions_effect_param(arg, owner)),
    _ => false,
  }
}

/// Whether the function `item` in `file` is effect-polymorphic:
/// its own row, parameter types or return type mention one of its
/// effect parameters (ADR-0007).
pub fn signature_is_poly(
  db: &dyn togi_db::Db,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  item: togi_hir::ItemId,
) -> bool {
  let sig = togi_types::item_signature(db, package, file, item);
  if sig.name.is_empty() {
    return false;
  }
  let owner = sig.owner.clone();
  if sig.effects.as_ref().is_some_and(|row| {
    row
      .vars
      .iter()
      .any(|var| matches!(var, togi_types::EffectVar::Param { owner: o, .. } if *o == owner))
  }) {
    return true;
  }
  if sig
    .params
    .iter()
    .filter_map(|param| param.ty.as_ref())
    .any(|ty| type_mentions_effect_param(ty, &owner))
  {
    return true;
  }
  if sig
    .return_type
    .as_ref()
    .is_some_and(|ty| type_mentions_effect_param(ty, &owner))
  {
    return true;
  }
  togi_types::fn_effect_row(db, package, file, item)
    .vars
    .iter()
    .any(|var| matches!(var, togi_types::EffectVar::Param { .. }))
}

impl<'a> Emitter<'a> {
  pub fn alloc(&self, text: &str) -> &'a str {
    self.builder.allocator().alloc_str(text)
  }

  pub fn ident(&self, name: &str) -> oxc_str::Ident<'a> {
    oxc_str::Ident::from_str_in(name, &self.builder)
  }

  pub fn ident_expr(&self, span: Span, js_name: &str) -> Expression<'a> {
    Expression::new_identifier(span, self.ident(js_name), &self.builder)
  }

  /// The convention of a pruned row (ADR-0007): concrete
  /// `Async`/`ctl` bits plus an enclosing parameter when a rigid
  /// effect variable remains.
  pub fn convention_of_row(&self, row: &togi_types::EffectRow) -> togi_types::FnConvention {
    togi_types::FnConvention {
      is_async: row
        .effects
        .iter()
        .any(|app| app.is_native() && app.name == "Async"),
      is_ctl: self.row_has_ctl(row),
      enclosing: row
        .vars
        .iter()
        .any(|var| matches!(var, togi_types::EffectVar::Param { .. })),
    }
  }

  /// Registers (once) and returns the local name for importing
  /// `exported` from `source`, allocating the plain name or the
  /// next free `<name>_<n>` when a user name collides.
  pub fn variant_import_local(&mut self, source: &str, exported: &str) -> String {
    let key = (source.to_owned(), exported.to_owned());
    if let Some(local) = self.variant_import_locals.get(&key) {
      return local.clone();
    }
    let mut local = exported.to_owned();
    if self.variant_import_taken.contains(&local) {
      let mut suffix = 2_usize;
      loop {
        let candidate = format!("{exported}_{suffix}");
        if !self.variant_import_taken.contains(&candidate) {
          local = candidate;
          break;
        }
        suffix += 1;
      }
    }
    self.variant_import_taken.insert(local.clone());
    self.variant_import_locals.insert(key, local.clone());
    self
      .variant_imports
      .push((source.to_owned(), exported.to_owned(), local.clone()));
    local
  }

  /// The join of the conventions of every function row in `ty`
  /// (its own row plus nested parameter/return function rows):
  /// the variant a named polymorphic callee of this type resolves
  /// to at a call site (ADR-0007).
  pub fn convention_of_type(&self, ty: &togi_types::Type) -> togi_types::FnConvention {
    match ty.data() {
      togi_types::TypeData::Function {
        params,
        ret,
        effects,
      } => {
        let mut joined = self.convention_of_row(effects);
        for param in params {
          let c = self.convention_of_type(param);
          joined.is_async |= c.is_async;
          joined.is_ctl |= c.is_ctl;
          joined.enclosing |= c.enclosing;
        }
        let c = self.convention_of_type(ret);
        joined.is_async |= c.is_async;
        joined.is_ctl |= c.is_ctl;
        joined.enclosing |= c.enclosing;
        joined
      },
      togi_types::TypeData::Array(elem) | togi_types::TypeData::Set(elem) =>
        self.convention_of_type(elem),
      togi_types::TypeData::Promise(inner) => self.convention_of_type(inner),
      togi_types::TypeData::Map(key, value) => {
        let mut joined = self.convention_of_type(key);
        let c = self.convention_of_type(value);
        joined.is_async |= c.is_async;
        joined.is_ctl |= c.is_ctl;
        joined.enclosing |= c.enclosing;
        joined
      },
      togi_types::TypeData::Tuple(elems) | togi_types::TypeData::Union(elems) => {
        let mut joined = togi_types::FnConvention::default();
        for elem in elems {
          let c = self.convention_of_type(elem);
          joined.is_async |= c.is_async;
          joined.is_ctl |= c.is_ctl;
          joined.enclosing |= c.enclosing;
        }
        joined
      },
      togi_types::TypeData::Record { fields, .. } => {
        let mut joined = togi_types::FnConvention::default();
        for (_, field_ty) in fields {
          let c = self.convention_of_type(field_ty);
          joined.is_async |= c.is_async;
          joined.is_ctl |= c.is_ctl;
          joined.enclosing |= c.enclosing;
        }
        joined
      },
      togi_types::TypeData::Nominal { args, .. } => {
        let mut joined = togi_types::FnConvention::default();
        for arg in args {
          let c = self.convention_of_type(arg);
          joined.is_async |= c.is_async;
          joined.is_ctl |= c.is_ctl;
          joined.enclosing |= c.enclosing;
        }
        joined
      },
      _ => togi_types::FnConvention::default(),
    }
  }

  /// The effective convention of the function-valued expression
  /// `id`'s slot in the current variant, when recorded.
  #[must_use]
  pub fn slot_mode(&self, id: ExprId) -> Option<togi_types::ConcreteMode> {
    self
      .value_conventions
      .get(&id.0)
      .and_then(|vc| vc.slot)
      .map(|slot| slot.effective(self.variant))
  }

  /// The effective convention of the function-valued expression
  /// `id` itself in the current variant, when recorded.
  #[must_use]
  pub fn own_mode(&self, id: ExprId) -> Option<togi_types::ConcreteMode> {
    self
      .value_conventions
      .get(&id.0)
      .map(|vc| vc.own.effective(self.variant))
  }

  /// A fresh temporary (`_t0`, `_t1`, …) that no user name collides with.
  pub fn fresh_temp(&mut self) -> String {
    loop {
      let candidate = format!("_t{}", self.temp_counter);
      self.temp_counter += 1;
      if !self.all_user_names.contains(&candidate) {
        return candidate;
      }
    }
  }

  /// Pushes the scope owning a new JavaScript block (the caller wraps
  /// the emitted statements in braces, or a function body starts).
  pub fn push_scope(&mut self) {
    self.scopes.push(Scope {
      js_block: true,
      ..Scope::default()
    });
  }

  /// Pushes a logical togi block scope whose declarations are flattened
  /// into the enclosing JavaScript block (no new braces): bindings are
  /// scoped for name lookup, but their JavaScript names stay reserved
  /// in the enclosing block (see `bind_here`).
  pub fn push_inline_scope(&mut self) {
    self.scopes.push(Scope::default());
  }

  pub fn pop_scope(&mut self) {
    self.scopes.pop();
  }

  /// Binds `name` in the innermost scope; returns its JavaScript name.
  pub fn bind_here(&mut self, name: &str) -> String {
    self.bind_here_inner(name, false)
  }

  /// Binds a plain `let` (whose initializer was already lowered
  /// against the enclosing scopes). When an enclosing scope binds
  /// `name` to the same JavaScript name, this binding must rename
  /// even across a JavaScript block boundary: a nested block's
  /// `const name = …name…` would otherwise shadow the outer binding
  /// for the whole block and read it in its temporal dead zone
  /// (`fn bump(x) { let y = if c { let x = x + 1; … } … }`).
  /// Parameters and pattern extractions need no such rename: they
  /// have no initializer referencing the outer binding.
  pub fn bind_let_here(&mut self, name: &str) -> String {
    // The outer binding this initializer reads is named by its
    // JavaScript name — the reserved-word rename included.
    let base = togi_hir::js_binding_base(name);
    let shadowed = self
      .scopes
      .iter()
      .rev()
      .skip(1)
      .any(|scope| scope.map.get(name).is_some_and(|js| *js == base));
    self.bind_here_inner(name, shadowed)
  }

  /// The name must be free in the whole enclosing JavaScript block —
  /// flattened inline blocks declare into it too, so every scope out
  /// to (and including) the owning `js_block` scope counts, and the
  /// chosen name is recorded there so it stays reserved after inline
  /// scopes pop. Without this a `let` shadowing a match-pattern
  /// binding inside its arm block (or a parameter inside a flattened
  /// block expression) redeclared the same JavaScript name.
  pub fn bind_here_inner(&mut self, name: &str, shadowed_outer: bool) -> String {
    if self.scopes.is_empty() {
      return togi_hir::js_binding_base(name);
    }
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for scope in self.scopes.iter().rev() {
      taken.extend(scope.js_names.iter().cloned());
      if scope.js_block {
        break;
      }
    }
    let js = togi_hir::js_binding_candidate(name, &taken, &self.all_user_names, shadowed_outer);
    let block_index = self
      .scopes
      .iter()
      .rposition(|scope| scope.js_block)
      .unwrap_or(0);
    if let Some(scope) = self.scopes.last_mut() {
      scope.js_names.insert(js.clone());
      scope.map.insert(name.to_owned(), js.clone());
    }
    if let Some(scope) = self.scopes.get_mut(block_index) {
      scope.js_names.insert(js.clone());
    }
    js
  }

  pub fn lookup(&self, name: &str) -> String {
    self
      .scopes
      .iter()
      .rev()
      .find_map(|scope| scope.map.get(name).cloned())
      .unwrap_or_else(|| name.to_owned())
  }

  /// The key of an object-literal property for `key`: a computed
  /// `['__proto__']` for that name (a bare or string key would set the
  /// prototype instead of creating the field), a static identifier
  /// when valid, a string literal otherwise.
  pub fn object_property_key(&self, span: Span, key: &str) -> PropertyKey<'a> {
    if key == "__proto__" {
      PropertyKey::from(Expression::new_string_literal(
        span,
        self.alloc(key),
        None,
        &self.builder,
      ))
    } else if is_valid_ident(key) {
      PropertyKey::new_static_identifier(span, self.ident(key), &self.builder)
    } else {
      PropertyKey::new_static_string_literal(span, self.alloc(key), None, &self.builder)
    }
  }

  /// An object literal from key/value pairs (variant tags, struct
  /// fields, `Ok`/`Err` results), each key a static identifier when it
  /// is a valid one and a string literal otherwise.
  pub fn make_object(
    &self,
    span: Span,
    properties: Vec<(String, Expression<'a>)>,
  ) -> Expression<'a> {
    let mut lowered = ArenaVec::new_in(&self.builder);
    for (key, value) in properties {
      let property_key = self.object_property_key(span, &key);
      let property =
        oxc_ast::ast::ObjectProperty::boxed(span, property_key, value, false, &self.builder);
      lowered.push(ObjectPropertyKind::ObjectProperty(property));
    }
    Expression::new_object_expression(span, lowered, &self.builder)
  }

  pub fn undefined_expr(&self, span: Span) -> Expression<'a> {
    self.ident_expr(span, "undefined")
  }

  /// A `return` statement for the function currently being lowered,
  /// applying the ADR-0015 `?? undefined` normalisation when that
  /// function is exported and returns a top-level `Option<T>`.
  pub fn make_return_statement(
    &self,
    span: Span,
    argument: Option<Expression<'a>>,
  ) -> Statement<'a> {
    let argument = argument.map(|value| self.normalized_return_expr(span, value));
    Statement::new_return_statement(span, argument, &self.builder)
  }

  /// `value ?? undefined` when the ADR-0015 normalisation applies to
  /// the function currently being lowered, else `value` unchanged.
  pub fn normalized_return_expr(&self, span: Span, value: Expression<'a>) -> Expression<'a> {
    if self.normalize_option_return {
      Expression::new_logical_expression(
        span,
        value,
        LogicalOperator::Coalesce,
        self.undefined_expr(span),
        &self.builder,
      )
    } else {
      value
    }
  }

  /// `base.name` as a static member expression; a decimal tuple index
  /// (`base.0` in togi) becomes the computed `base[0]` (tuples are arrays).
  pub fn member_expr(&self, span: Span, base: Expression<'a>, name: &str) -> Expression<'a> {
    if togi_hir::is_tuple_index_name(name) {
      let clean: String = name.chars().filter(|character| *character != '_').collect();
      #[allow(
        clippy::cast_precision_loss,
        reason = "tuple indexes are small; the f64 fallback below handles overflow"
      )]
      let value = togi_hir::parse_tuple_index(name)
        .map_or_else(|| clean.parse::<f64>().unwrap_or(0.0), |index| index as f64);
      let index = Expression::new_numeric_literal(
        span,
        value,
        Some(self.alloc(&clean).into()),
        &self.builder,
      );
      return Expression::new_computed_member_expression(span, base, index, false, &self.builder);
    }
    let property = IdentifierName::new(span, self.ident(name), &self.builder);
    Expression::new_static_member_expression(span, base, property, false, &self.builder)
  }

  /// Whether `object.name` is `.0` on a one-field newtype struct:
  /// the newtype is its payload at runtime (ADR-0021), so the access
  /// emits the object itself, never `object[0]`.
  pub fn is_newtype_zero(&self, object: ExprId, name: &str) -> bool {
    if togi_hir::parse_tuple_index(name) != Some(0) {
      return false;
    }
    self
      .expr_types
      .get(&object.0)
      .map_or(self.invariant_newtype_self, |ty| match ty.data() {
        togi_types::TypeData::Nominal { decl, .. } => self
          .newtype_nominals
          .contains(&(decl.module.clone(), decl.name.clone())),
        // An invariant snippet's `self` carries no type; the flag set
        // by its lowering site is the only evidence (see the field).
        togi_types::TypeData::Unknown => self.invariant_newtype_self,
        _ => false,
      })
  }

  /// A call expression from already-lowered parts.
  pub fn call_expr(
    &self,
    span: Span,
    callee: Expression<'a>,
    args: Vec<Expression<'a>>,
  ) -> Expression<'a> {
    let mut arguments = ArenaVec::new_in(&self.builder);
    for arg in args {
      arguments.push(Argument::from(arg));
    }
    Expression::new_call_expression(span, callee, None, arguments, false, &self.builder)
  }

  /// `_togi_none_<level>`: the cached marker identifier, registering
  /// `level` so its `const` declaration is emitted once per module
  /// after the imports (ADR-0015).
  pub fn none_symbol_expr(&self, span: Span, level: usize) -> Expression<'a> {
    self.none_levels.borrow_mut().insert(level);
    self.ident_expr(span, &format!("{}{level}", self.none_prefix))
  }

  /// The static `togi.none:<level>` depths referenced so far.
  pub fn used_none_levels(&self) -> BTreeSet<usize> {
    self.none_levels.borrow().clone()
  }

  /// The local alias for the `@togi-lang/std` export `exported`
  /// (`handleCtl` → `_togi_handleCtl`), registering the import so
  /// the caller emits it once, naming only the exports used.
  pub fn ctl_std_local(&self, exported: &'static str) -> String {
    self.std_imports.borrow_mut().insert(exported);
    format!("{}{exported}", self.std_prefix)
  }

  /// The local alias for `CtlExit` from `@togi-lang/std`.
  pub fn ctl_exit_local(&self, span: Span) -> Expression<'a> {
    let local = self.ctl_std_local("CtlExit");
    self.ident_expr(span, &local)
  }

  /// Whether exits created in the current synthetic boundary are
  /// `@togi-lang/std` `CtlExit` instances (see `exit_use_ctl`).
  pub fn exit_rep_is_std(&self) -> bool {
    self.exit_use_ctl.last().copied().unwrap_or(false)
  }

  /// The name of the module-local exit brand symbol
  /// (`_togi_exitSymbol`), emitted once after the imports when a
  /// local exit is created or checked.
  pub fn exit_symbol_name(&self) -> String {
    format!("{}exitSymbol", self.std_prefix)
  }

  /// Marks the module-local exit brand symbol as used.
  pub fn mark_exit_symbol_used(&self) {
    *self.exit_symbol_used.borrow_mut() = true;
  }

  /// Whether the module-local exit brand symbol was used.
  pub fn exit_symbol_is_used(&self) -> bool {
    *self.exit_symbol_used.borrow()
  }

  /// `const _togi_exitSymbol = Symbol();` as a real statement,
  /// emitted after the imports when a local exit needs it.
  pub fn exit_symbol_statement(&self, span: Span) -> Statement<'a> {
    let callee = self.ident_expr(span, "Symbol");
    let init = self.call_expr(span, callee, Vec::new());
    let name = self.exit_symbol_name();
    self.variable_statement(
      span,
      oxc_ast::ast::VariableDeclarationKind::Const,
      &name,
      Some(init),
    )
  }

  /// `const _togi_none_<level> = Symbol.for('togi.none:<level>');`
  /// as a real statement, emitted after the imports.
  pub fn none_const_statement(&self, span: Span, level: usize) -> Statement<'a> {
    let key = format!("togi.none:{level}");
    let callee = self.member_expr(span, self.ident_expr(span, "Symbol"), "for");
    let init = self.call_expr(span, callee, vec![Expression::new_string_literal(
      span,
      self.alloc(&key),
      None,
      &self.builder,
    )]);
    let name = format!("{}{level}", self.none_prefix);
    self.variable_statement(
      span,
      oxc_ast::ast::VariableDeclarationKind::Const,
      &name,
      Some(init),
    )
  }

  /// `base.name`, or `base['name']` when `name` is not a valid
  /// identifier (a quoted record key such as `'content-type'`).
  pub fn field_expr(&self, span: Span, base: Expression<'a>, name: &str) -> Expression<'a> {
    if is_valid_ident(name) {
      self.member_expr(span, base, name)
    } else {
      Expression::new_computed_member_expression(
        span,
        base,
        Expression::new_string_literal(span, self.alloc(name), None, &self.builder),
        false,
        &self.builder,
      )
    }
  }
}

/// The `@togi-lang/std` import prefix (`_togi_`, or with `$`s
/// inserted when the user wrote a colliding name), avoiding every
/// name the user wrote in the module: import locals are
/// `_togi_handleCtl`, `_togi_CtlExit`, and so on.
pub fn std_name_prefix(all_user_names: &BTreeSet<String>) -> String {
  let mut attempt = 0_u32;
  loop {
    let candidate = format!("_togi{}_", "$".repeat(attempt as usize));
    if !all_user_names
      .iter()
      .any(|name| name.starts_with(&candidate))
    {
      return candidate;
    }
    attempt += 1;
  }
}

/// The cached-marker prefix (`_togi_none_`, or with `$`s inserted
/// when the user wrote a colliding name), avoiding every name the
/// user wrote in the module.
pub fn none_name_prefix(all_user_names: &BTreeSet<String>) -> String {
  let mut attempt = 0_u32;
  loop {
    let candidate = format!("_togi_none{}_", "$".repeat(attempt as usize));
    if !all_user_names
      .iter()
      .any(|name| name.starts_with(&candidate))
    {
      return candidate;
    }
    attempt += 1;
  }
}
