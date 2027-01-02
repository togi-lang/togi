//! Bidirectional body inference over HIR.
//!
//! `infer_body` is position-free: it returns pruned types plus [`TypeIssue`]s
//! keyed by arena IDs. The rangeful queries map issues onto CST ranges.
//! A body's inference reuses a callee's inferred return type through the
//! [`fn_return_type`] query, so editing a private body whose inferred return
//! type does not change re-runs no other body's inference.

use std::collections::{BTreeMap, BTreeSet};

/// The slot of a binding carrying unsafe-conversion taint: the
/// binding as a whole, one named field of a record/container
/// binding, or its indexed elements (the coarse slot for index
/// stores, array literals and mutating collection calls).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TaintSlot {
  Whole,
  Field(String),
  Index,
}

/// Dep provenance of an extern object value (HIGH-3): where a binding's
/// value comes from in a JS dependency's `.d.ts`, recorded at its
/// `let`/assignment/pattern transfer alongside its genuine-
/// extern evidence. The escape checks consult it for the
/// receiver binding, so extracting `dep.api` into a local keeps the
/// `.d.ts` verdicts of the member chain that produced it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ExternProvenance {
  /// The whole module namespace of the dependency at `source`.
  Namespace(String),
  /// The member `chain` inside the `.d.ts` object type named
  /// `object_name` (itself an exported root of `source`): `[]` is the
  /// object itself, `["sub"]` its `sub` member.
  Object {
    source: String,
    object_name: String,
    chain: Vec<String>,
  },
  /// The member `chain` inside an inline object type text `inner`
  /// (a dep function's declared return type) from `source`.
  Inline {
    source: String,
    inner: String,
    chain: Vec<String>,
  },
}

/// Every per-binding fact transferred at a `let`/assignment/
/// pattern boundary, unified so one snapshot type covers all
/// four fields at conditional boundaries (U1): unsafe-conversion
/// taint and same-module fn-alias are may-facts (union-merged),
/// genuine-extern evidence and dep provenance are must-facts
/// (`None` = no evidence, dropped when snapshots disagree).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct BindingFacts {
  /// `bindings` indices tainted by an `unsafe`-wrapped
  /// `fromJsUnchecked` conversion (ADR-0024), per slot.
  taint: BTreeMap<TaintSlot, expr::JsConversion>,
  /// Slots holding a reference to a same-module function
  /// declaration, per slot.
  fn_alias: BTreeMap<TaintSlot, ItemId>,
  /// Whether the initializer's genuineness as an extern (JS)
  /// callee was decided at the transfer: `true` when initialized
  /// from a member access/call on a genuine JS-dependency
  /// receiver (or such a name itself), `false` on any other
  /// receiver, `None` when no evidence decides (consumers fall
  /// back to root-name evidence).
  genuine: Option<bool>,
  /// Dep provenance ([`ExternProvenance`]) of the binding's
  /// value, when a member access/call on a genuine JS-dep root
  /// (or another provenance-tracked binding) produced it.
  provenance: Option<ExternProvenance>,
}

impl BindingFacts {
  fn is_empty(&self) -> bool {
    self.taint.is_empty()
      && self.fn_alias.is_empty()
      && self.genuine.is_none()
      && self.provenance.is_none()
  }
}

/// A snapshot of every binding's facts, for merges at
/// conditional boundaries.
type FactsMap = BTreeMap<usize, BindingFacts>;

use rustc_hash::FxHashSet;
use togi_db::{
  AMBIGUOUS_OPERATION_CODE,
  AMBIGUOUS_VARIANT_CODE,
  ARRAY_PATTERN_ON_TUPLE_CODE,
  DEPTH_EXCEEDED_CODE,
  Db,
  Diagnostic,
  EFFECT_MISMATCH_CODE,
  EFFECT_NAME_CLASH_CODE,
  EXCESS_FIELD_CODE,
  HABIT_AS_CAST_CODE,
  HABIT_NEW_COLLECTION_CODE,
  INT_EXPECTED_CODE,
  MISSING_ANNOTATION_CODE,
  MISSING_AWAIT_CODE,
  MISSING_EFFECTS_CODE,
  MISSING_EXPORT_CODE,
  MISSING_HANDLER_CLAUSE_CODE,
  MISSING_RETURN_TYPE_CODE,
  NEEDLESS_AWAIT_CODE,
  NEEDS_TYPE_ANNOTATION_CODE,
  NO_FIELD_CODE,
  NO_METHOD_CODE,
  NON_EXHAUSTIVE_MATCH_CODE,
  NOT_CALLABLE_CODE,
  Package,
  RECURSIVE_INFERENCE_CODE,
  REFERENCE_KEY_CODE,
  REFUTABLE_PARAMETER_CODE,
  RETURN_EFFECT_VAR_CODE,
  RelatedLocation,
  SourceFile,
  TERMINATION_CODE,
  TUPLE_INDEX_CODE,
  TYPE_MISMATCH_CODE,
  UNHANDLED_EFFECT_CODE,
  UNREACHABLE_ARM_CODE,
  UNRESOLVED_NAME_CODE,
};
use togi_hir::{
  BinaryOp,
  Body,
  BuiltinBound,
  CallArg,
  ConstructorKind,
  ConstructorTarget,
  Expr,
  ExprId,
  ForIterable,
  HandlerClause,
  IfCondition,
  ImportBindingKind,
  Item,
  ItemId,
  JsxAttribute,
  MethodTarget,
  ModuleItemTree,
  OperationTarget,
  Pattern,
  PatternId,
  RecordField,
  ResolvedExpr,
  ResolvedPattern,
  Statement,
  TypeId as HirTypeId,
  UnaryOp,
  VariantPatternField,
  VariantPatternInfo,
};
use togi_syntax::{Fix, FixSafety, TextEdit, TextRange, TextSize};

use crate::{
  signatures::{
    DeclOrigin,
    FieldSig,
    IssueAt,
    LowerCtx,
    MethodDecl,
    TypeIssue,
    body_generics,
    decl_key_of,
    effect_decl,
    enum_variants,
    item_signature,
    local_decl,
    resolve_decl_for_path,
    struct_fields,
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

const MAX_DEPTH: usize = 256;

mod analyze;
mod apply;
mod arith;
mod assign;
mod bind;
mod blocks;
mod bounds;
mod builtins;
mod callgraph;
mod calls;
mod closures;
mod contracts;
mod ctor;
mod deferred;
mod derived;
mod diag;
mod diagnostics;
mod domain;
mod dump;
mod exhaust;
mod expr;
mod fits;
mod handle;
mod helpers;
mod instantiate;
mod intrinsic_kind;
mod intrinsics;
mod lets;
mod literal_patterns;
mod lookup;
mod methods;
mod module_diag;
mod ns_fold;
mod ns_origin;
mod ns_scan;
mod operations;
mod ops;
mod pat;
mod patterns;
mod postfix;
mod queries;
mod record;
mod reference_keys;
mod rows;
mod runner;
mod selectors;
mod slot_flow;
mod spread;
mod stmts;
mod termination;
mod types;
mod unify;
mod useful;
mod walk;
mod walk_expr;
mod why;
mod writes;

pub use builtins::MUTATING_COLLECTION_METHODS;
pub use callgraph::call_graph_sccs;
pub use contracts::UNSUPPORTED_DERIVE_CODE;
use deferred::DeferredCheck;
pub use diag::{infer_body_diagnostics, signature_diagnostics};
pub use dump::dump_types;
use helpers::{
  CapturedOpArg,
  EffectFrame,
  FnClauseCheck,
  FnClauseTracker,
  PropagateCheck,
  Refinement,
  Scope,
};
pub use intrinsic_kind::IntrinsicCallKind;
pub use module_diag::{module_diagnostics, module_type_diagnostics};
use pat::UsefulState;
pub(crate) use queries::module_let_bindings;
pub use queries::{fn_effect_row, fn_return_type, infer_body};
pub use types::{
  BindingType,
  BodyTypes,
  IntrinsicCall,
  KeyedParam,
  MethodCall,
  MethodValue,
  PropagateKind,
  ValueConvention,
};
pub use why::{
  DEFAULT_MAX_CHAINS,
  EffectExplanation,
  EffectOriginKind,
  EffectStep,
  explain_effect,
};
use why::{EdgeEffect, EffectEdge, PendingEdge, explain_declared};
pub use writes::{with_write_root, write_root_error};

use self::{
  callgraph::{
    collect_function_rows,
    compute_scc_rows,
    effect_name_clash,
    note_reference,
    note_reference_found,
    pattern_names,
    union_rows,
  },
  contracts::{decl_derive_flags, derive_codec_diagnostics, validate_codec_ty},
  exhaust::{
    ctor_arg_mins,
    field_index_for_key,
    lit_key_from_type_text,
    lit_key_number,
    parse_int_literal,
    pat_contains_opaque,
    print_pat,
    specialize_array_pat,
  },
  helpers::{
    ArgContext,
    ArgRef,
    ResolvedClause,
    contains_unknown,
    declares_var,
    is_pure_extern_callee,
    method_suggestion,
    native_async_app,
    native_js_app,
    number_literal_type,
    pattern_field_runtime_key,
    qualified_variant_name,
    row_subset_decl,
    type_mentions_extern,
  },
  pat::{
    ArrayData,
    CtorId,
    CtorInfo,
    CtorPat,
    DomainInfo,
    LitKey,
    Pat,
    default_matrix,
    is_wildcard_pat,
    signature_covers,
    specialize_matrix,
  },
  postfix::discarded_value_exprs,
  reference_keys::declared_reference_keys,
  walk::{contract_impure_form, walk_statements},
  walk_expr::walk_expr,
};

#[cfg(test)]
mod tests;

/// Recorded call instantiations for the `togi/reference-key`
/// summary check: `(call, callee owner, (owner, index) → type)`.
type KeyInstantiations = Vec<(ExprId, String, BTreeMap<(String, u32), Type>)>;

struct Checker<'a> {
  db: &'a dyn Db,
  package: Package,
  file: SourceFile,
  item_id: ItemId,
  body: Body,
  tree: &'a ModuleItemTree,
  signature: crate::signatures::FnSignature,
  resolved_exprs: BTreeMap<ExprId, ResolvedExpr>,
  resolved_patterns: BTreeMap<PatternId, ResolvedPattern>,
  /// Bare-variant candidate sets from resolution (ADR-0023), for the
  /// names several enums in scope provide.
  expr_candidates: BTreeMap<ExprId, Vec<ConstructorTarget>>,
  pattern_candidates: BTreeMap<PatternId, Vec<ConstructorTarget>>,
  /// The bindings write paths start at (`ResolvedBody::write_roots`).
  write_roots: BTreeMap<ExprId, togi_hir::WriteRoot>,
  /// The candidate inference chose, per expression/pattern.
  expr_choices: BTreeMap<ExprId, ConstructorTarget>,
  pattern_choices: BTreeMap<PatternId, VariantPatternInfo>,
  /// Matches proven exhaustive over a concrete type.
  exhaustive_matches: BTreeSet<ExprId>,
  /// How each `?` was typed (see [`BodyTypes::propagates`]).
  propagates: BTreeMap<ExprId, PropagateKind>,
  /// `?` checks deferred until the enclosing function's return
  /// type is known (an inferred return is a variable while the
  /// body is checked, and only later settles to `Option`/`Result`).
  propagate_checks: Vec<PropagateCheck>,
  /// Checks waiting for a type that was still a variable where they
  /// were met, run once the body is inferred.
  deferred: Vec<DeferredCheck>,
  /// Inference variables that are an unannotated parameter's type,
  /// to where that parameter is written: a deferred check still
  /// waiting on one at the body's end is reported there as
  /// `togi/needs-type-annotation` instead of being dropped.
  param_var_locations: BTreeMap<u32, (IssueAt, String)>,
  /// Spread expressions whose invalid-spread error was already
  /// reported, so the deferred spread check does not repeat it.
  invalid_spreads_reported: FxHashSet<ExprId>,
  /// Inference variables checked against `Extern` (which fits
  /// everything without binding): the value really is `Extern` at
  /// that use, so a deferred check waiting on such a variable is
  /// not an annotation escape (`deferred.rs`).
  extern_vars: FxHashSet<u32>,
  /// Pattern nesting depth of the pattern currently being bound
  /// (see `bind.rs`): a literal pattern nested inside another
  /// pattern is lenient about container subjects, whose element
  /// types may hide `Extern` values (see `fits.rs`).
  pattern_nesting: usize,
  /// Intrinsic method calls settled by inference.
  intrinsic_calls: BTreeMap<ExprId, IntrinsicCall>,
  /// Payload types of `Some(…)` constructions, by expression.
  some_payloads: BTreeMap<ExprId, Type>,
  /// Concrete types pinned by `decode::<T>(…)` calls, by expression.
  decode_calls: BTreeMap<ExprId, Type>,
  /// Method calls settled by inference, by call expression.
  method_calls: BTreeMap<ExprId, MethodCall>,
  /// Method values settled by inference, by expression.
  method_values: BTreeMap<ExprId, MethodValue>,
  /// Usefulness states on the current recursion path (see
  /// [`Checker::useful`]).
  useful_active: FxHashSet<UsefulState>,
  subs: BTreeMap<u32, Type>,
  next_var: u32,
  /// Row-variable substitutions (effect rows bound to row variables).
  row_subs: BTreeMap<u32, EffectRow>,
  next_row_var: u32,
  /// Effect-parameter → fresh row variable cache for the
  /// instantiation in progress (cleared at each entry point so one
  /// parameter maps to one variable within an instantiation).
  instantiate_row_vars: BTreeMap<(String, u32), u32>,
  /// The generic-parameter instantiation of the most recent
  /// signature/method instantiation (`instantiate.rs`/`methods.rs`):
  /// call sites snapshot it right after instantiating their callee
  /// and check the captured types against the callee's declared
  /// bounds once arguments have pinned them (`bounds.rs`).
  instantiated_generics: BTreeMap<(String, u32), Type>,
  /// Every call's callee owner and instantiated generics, recorded
  /// by `check_call_bounds` for the `togi/reference-key` summary
  /// check at the body end (`reference_keys.rs`).
  key_instantiations: KeyInstantiations,
  /// This body's keyed generic parameters, computed by
  /// `check_reference_keys` and pruned into `BodyTypes`.
  keyed_params: Vec<KeyedParam>,
  /// Per-function performed-effect frames (item body, then closures).
  effect_frames: Vec<EffectFrame>,
  /// Whether to record effect origin edges (see [`explain_effect`]).
  explain: bool,
  /// Origin edges set by `run` in explain mode: those of the item body
  /// under `None`, those of each closure under its expression.
  edges: BTreeMap<Option<ExprId>, Vec<EffectEdge>>,
  /// Calls whose row definitely includes `Async` and were not yet
  /// `.await`ed (drained as missing-await issues at the body end).
  pending_async: BTreeSet<ExprId>,
  /// `fn` handler clauses whose bodies are being inferred (ADR-0016):
  /// effects performed directly in the clause are recorded here so
  /// an undeclared `Async` or an outer `ctl` effect can be reported
  /// on the clause. Empty outside clause inference.
  fn_clause_trackers: Vec<FnClauseTracker>,
  /// Finished `fn` clauses, keyed by clause body, waiting for the
  /// check at the body end.
  fn_clause_checks: BTreeMap<ExprId, FnClauseCheck>,
  /// Calls of `std` `Task` operations (call, operation, row), waiting
  /// for [`Checker::check_task_closure_rows`] at the body end.
  task_calls: Vec<(ExprId, String, EffectRow)>,
  /// The (instantiated) row of each call expression, for the
  /// `.await` rule.
  call_rows: BTreeMap<ExprId, EffectRow>,
  /// The expected type each expression was checked against, when
  /// inference passed one: the slot a function value flows into
  /// (see [`BodyTypes::value_conventions`]).
  expected_types: BTreeMap<ExprId, Type>,
  /// Expressions codegen cannot emit yet (see
  /// [`BodyTypes::effect_uses`]).
  effect_uses: Vec<(ExprId, String)>,
  /// Resolved operation-clause effects per `handle` (see
  /// [`BodyTypes::handle_effects`]).
  handle_effects: BTreeMap<ExprId, Vec<(String, String)>>,
  /// Resolved `ctl` operation clauses per `handle` (see
  /// [`BodyTypes::ctl_handle_effects`]).
  ctl_handle_effects: BTreeMap<ExprId, Vec<(String, String)>>,
  /// Extra effects from the last failed function-row assignability,
  /// consumed by [`Checker::mismatch`] to name `togi/effect-mismatch`.
  effect_mismatch_extra: Option<Vec<String>>,
  /// While computing a recursive SCC's shared rows directly, the
  /// current per-item rows intra-group calls are checked against.
  scc_overrides: Option<BTreeMap<ItemId, EffectRow>>,
  scopes: Vec<Scope>,
  /// `bindings.len()` at entry of each tracked (owned) scope push,
  /// parallel to `owned_scope_depths` (R2-4 scope tracking).
  scope_binding_marks: Vec<usize>,
  /// `scopes.len()` after each tracked scope push still live.
  owned_scope_depths: Vec<usize>,
  /// Binding-index ranges recorded inside tracked scopes that have
  /// exited; ignored by `binding_mutable` so inner shadowing lets
  /// never leak mutability outward.
  dead_binding_ranges: Vec<(usize, usize)>,
  issues: Vec<TypeIssue>,
  expr_types: BTreeMap<ExprId, Type>,
  pattern_types: BTreeMap<PatternId, Type>,
  /// Patterns written as parameters (destructured by a synthetic
  /// `let` at the top of the body): exhaustiveness-checked for
  /// refutability (`togi/refutable-parameter`).
  param_patterns: BTreeSet<PatternId>,
  /// Expressions whose value is discarded (statement position,
  /// loop bodies, `let _ = …`), propagated through block tails,
  /// `if` branches, `match` arms and `unsafe`: an `if` without
  /// `else` is only legal among these (`postfix.rs`).
  discarded_values: BTreeSet<ExprId>,
  /// `if`s without `else` that are the tail of an inferred-return
  /// closure/function body: they type as `()` (the then-branch value
  /// discarded) instead of erroring, unless a concrete non-`()`
  /// expected type says otherwise (`postfix.rs`).
  unit_tail_ifs: BTreeSet<ExprId>,
  /// Tail `if`-with-`else`/`match` expressions of an omitted-return
  /// function (or unannotated closure): while the expected return
  /// type is still an unconstrained variable, agreeing branches
  /// pin it and disagreeing branches discard the tail to `()`
  /// instead of erroring (`postfix.rs`).
  flexible_tail_exprs: BTreeSet<ExprId>,
  /// Nesting depth of inference inside an argument of an `Extern`
  /// call/`new`/JSX attribute: an unannotated closure parameter met
  /// here (with no known expected function type) types as `Extern`,
  /// since the shadow TS checker validates it against the real
  /// `@types/*` signature (`closures.rs`).
  extern_arg_depth: usize,
  bindings: Vec<(String, Type, PatternId)>,
  /// Binding indices whose `let` carried a type annotation
  /// (recorded in `lets.rs`): their type is the written contract,
  /// so reassignment never widens them (ADR-0017's join widening
  /// applies to inferred `let mut` bindings only).
  annotated_bindings: BTreeSet<usize>,
  /// Stack of enclosing-function return expectations (annotations or a
  /// fresh variable for an inferred return).
  return_stack: Vec<Type>,
  /// Nesting depth of `unsafe { ... }` blocks currently being
  /// inferred: the `fromJsUnchecked` conversions (ADR-0024) are
  /// only allowed at depth > 0.
  unsafe_depth: usize,
  /// Per-binding transferred facts ([`BindingFacts`]): taint
  /// (calling a tainted binding at unsafe depth 0 is rejected
  /// like a direct outside-`unsafe` use, so aliasing the
  /// conversion as a value cannot launder the gate), genuine-
  /// extern evidence (so an extracted member value
  /// (`let h = g.take`) cannot launder a cast allowance), dep
  /// provenance (a binding from a genuine JS-dep root keeps its
  /// `.d.ts` escape verdicts), and same-module fn-aliases (a
  /// call through such an alias resolves to the declaration's
  /// cross-body return taint). One map so snapshot/merge at
  /// conditional boundaries covers every field.
  binding_facts: FactsMap,
  /// Arguments of `as` casts in this body (ADR-0004): a cast lowers
  /// to its argument, so this set is where inference finds them.
  cast_arguments: FxHashSet<ExprId>,
  /// Cast arguments inference has seen in an allowed context: inside
  /// `unsafe { … }`, or as a direct argument of an extern (JS) call.
  /// Remaining cast sites are reported at the end of the body.
  allowed_casts: FxHashSet<ExprId>,
  /// Resolved asserted type per cast argument (outermost cast
  /// wins: `check_casts` visits casts in lowering order, inner
  /// first, and overwrites). Pruned into
  /// [`BodyTypes::cast_types`](super::BodyTypes::cast_types).
  cast_types: BTreeMap<ExprId, Type>,
  depth: usize,
  /// Whether the depth guard already reported `togi/depth-exceeded`
  /// for this body (one report per body, not one per deep node).
  depth_exceeded_reported: bool,
  /// Types for top-level `let`s referenced from this body (annotation
  /// when written, else one cached variable per name).
  module_lets: BTreeMap<String, Type>,
  /// Memoized same-module fn return-taint results keyed by item,
  /// storing the remaining hop budget computed with (taint is
  /// monotone in budget, as for `module_taint_cache`), plus the
  /// items currently being computed: a re-entrant call carries no
  /// taint (its body's occurrences are already being scanned by
  /// the enclosing frame with a larger budget) and poisons caching
  /// of every result computed above it in this checker.
  fn_taint_cache: std::cell::RefCell<BTreeMap<ItemId, (usize, Option<expr::JsConversion>)>>,
  fn_taint_in_progress: std::cell::RefCell<BTreeSet<ItemId>>,
  fn_taint_cuts: std::cell::Cell<usize>,
  /// Lazily fetched call-graph components of this module, keyed by item
  /// index: `(component id, cyclic)`.
  sccs: Option<BTreeMap<u32, (u32, bool)>>,
}
