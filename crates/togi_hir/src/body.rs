use togi_db::Diagnostic;
use togi_syntax::TextRange;

use crate::{
  BuiltinBound,
  EffectTermHir,
  Expr,
  ExprId,
  IfCondition,
  Param,
  Pattern,
  PatternId,
  Statement,
  Type,
  TypeId,
  id_index,
};

/// A lowered function or top-level statement body.
///
/// Statements plus an optional tail expression (the block's last
/// expression, or the `= expr` body), over shared expression, pattern and
/// type arenas. Position-free: every CST range for this body lives in
/// [`BodySourceMap`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Body {
  /// Parameters (empty for top-level statements). Their annotations index
  /// this body's type arena (re-lowered from the signature; see lowering).
  pub params: Vec<Param>,
  /// Generic parameter names of the owning `fn`, which bind type names in
  /// annotations inside the body.
  pub generic_params: Vec<String>,
  /// The built-in bounds declared on each generic parameter, parallel
  /// to [`Body::generic_params`].
  pub generic_bounds: Vec<Vec<BuiltinBound>>,
  /// The `->` return type, if any, in this body's type arena.
  pub return_type: Option<TypeId>,
  /// Whether this is a block (`{ … }`) body rather than an
  /// expression (`= expr`) body; `true` for module top-level bodies.
  pub is_block: bool,
  /// The owning `fn`'s declared effect row (`with …`), if written; its
  /// type arguments index this body's type arena.
  pub effects: Option<Vec<EffectTermHir>>,
  /// `#[requires(...)]` clauses, in source order (ADR-0029). Their
  /// expressions live in this body's arena and resolve in the parameter
  /// scope.
  pub requires: Vec<ContractClause>,
  /// `#[ensures(...)]` clauses, in source order (ADR-0029). Their
  /// expressions live in this body's arena and resolve in the parameter
  /// scope plus a `result` binding for the return value.
  pub ensures: Vec<ContractClause>,
  /// Refinement guards (ADR-0029) from the signature's parameter and
  /// return annotations (`Int where 0 <= self`, directly or through a
  /// `type` alias of this module), in source order. Their expressions
  /// live in this body's arena and resolve with `self` bound to the
  /// guarded value.
  pub refinements: Vec<RefinementGuard>,
  /// `#[invariant(...)]` clauses on `while` statements (ADR-0029), in
  /// source order. They are kept on the body, not on
  /// [`Statement::While`], so every other `Statement` consumer is
  /// unaffected; each entry names the loop it annotates by that loop's
  /// condition and body expression IDs.
  pub loop_invariants: Vec<LoopInvariant>,
  /// `value as Type` casts (ADR-0004), in source order. A cast lowers
  /// to its argument expression itself (codegen emits the value
  /// unchanged), so the cast is recorded here instead of as an
  /// expression: type inference decides whether each cast sits in an
  /// allowed context (`unsafe { … }`, or a direct argument of an
  /// extern (JS) call) and reports `togi/habit-as-cast` otherwise.
  pub casts: Vec<CastSite>,
  /// Statements before the tail, in order.
  pub statements: Vec<Statement>,
  /// The body's result expression, if any.
  pub tail: Option<ExprId>,
  /// Expression arena; [`ExprId`] indexes it.
  pub exprs: Vec<Expr>,
  /// Pattern arena; [`PatternId`] indexes it.
  pub patterns: Vec<Pattern>,
  /// Type arena; [`TypeId`] indexes it.
  pub types: Vec<Type>,
}

impl Body {
  /// An empty body (used for unsupported items).
  #[must_use]
  pub const fn empty(params: Vec<Param>) -> Self {
    Self {
      params,
      generic_params: Vec::new(),
      generic_bounds: Vec::new(),
      return_type: None,
      is_block: false,
      effects: None,
      requires: Vec::new(),
      ensures: Vec::new(),
      refinements: Vec::new(),
      loop_invariants: Vec::new(),
      casts: Vec::new(),
      statements: Vec::new(),
      tail: None,
      exprs: Vec::new(),
      patterns: Vec::new(),
      types: Vec::new(),
    }
  }

  /// The expression with this ID.
  ///
  /// # Panics
  ///
  /// If `id` was not minted by this body; IDs are only created by lowering.
  #[must_use]
  pub fn expr(&self, id: ExprId) -> &Expr {
    &self.exprs[id_index(id.0)]
  }

  /// The pattern with this ID.
  ///
  /// # Panics
  ///
  /// If `id` was not minted by this body; IDs are only created by lowering.
  #[must_use]
  pub fn pattern(&self, id: PatternId) -> &Pattern {
    &self.patterns[id_index(id.0)]
  }

  /// The type with this ID.
  ///
  /// # Panics
  ///
  /// If `id` was not minted by this body's lowering.
  #[must_use]
  pub fn ty(&self, id: TypeId) -> &Type {
    &self.types[id_index(id.0)]
  }
}

/// A body plus its source map: the full result of lowering one body.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BodyWithSourceMap {
  /// The position-free body.
  pub body: Body,
  /// Every CST position the body was lowered from.
  pub source_map: BodySourceMap,
}

/// All CST positions for one body, parallel to its arenas.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct BodySourceMap {
  /// `togi/unsupported` diagnostics found while lowering this body.
  pub diagnostics: Vec<Diagnostic>,
  /// CST ranges of the expression arena, parallel to [`Body::exprs`].
  pub expr_ranges: Vec<TextRange>,
  /// CST ranges of the pattern arena, parallel to [`Body::patterns`].
  pub pattern_ranges: Vec<TextRange>,
  /// CST ranges of the type arena, parallel to [`Body::types`]. A reference
  /// type's range is its first name token.
  pub type_ranges: Vec<TextRange>,
  /// Parameter name ranges, parallel to [`Body::params`].
  pub param_ranges: Vec<TextRange>,
  /// Generic parameter name ranges, parallel to [`Body::generic_params`].
  pub generic_param_ranges: Vec<TextRange>,
  /// Closure parameter name ranges, parallel to [`Body::exprs`] (empty for
  /// every non-closure expression, parallel to that closure's parameters).
  pub closure_param_ranges: Vec<Vec<TextRange>>,
  /// `#[requires(...)]` clause ranges, parallel to [`Body::requires`].
  pub requires_ranges: Vec<TextRange>,
  /// `#[ensures(...)]` clause ranges, parallel to [`Body::ensures`].
  pub ensures_ranges: Vec<TextRange>,
  /// Refinement predicate ranges, parallel to [`Body::refinements`].
  pub refinement_ranges: Vec<TextRange>,
  /// `#[invariant(...)]` clause ranges, parallel to
  /// [`Body::loop_invariants`].
  pub loop_invariant_ranges: Vec<TextRange>,
}

/// What a refinement guard checks (ADR-0029).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefinementTarget {
  /// The parameter at this index in [`Body::params`].
  Param(usize),
  /// The function's return value.
  Return,
}

/// One refinement predicate (`T where expr`, ADR-0029) guarding a
/// parameter or the return type of the owning function.
///
/// The predicate expression lives in the owning [`Body`]'s arena; it
/// resolves and checks with `self` bound to the guarded value (the
/// parameter's base type, resp. the return type).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RefinementGuard {
  /// The guarded parameter or return value.
  pub target: RefinementTarget,
  /// The predicate expression, pure and `Bool`-typed.
  pub expr: ExprId,
}

/// One `value as Type` cast (ADR-0004).
///
/// The cast expression lowers to `argument` itself, so this record is
/// the only trace of the cast; `ty` is the asserted type in the
/// body's type arena (`None` when the cast's type did not parse).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CastSite {
  /// The expression the cast applies to (the cast lowers to it).
  pub argument: ExprId,
  /// The asserted type, if written and parseable.
  pub ty: Option<TypeId>,
}

/// One `#[invariant(...)]` clause on a `while` statement (ADR-0029).
///
/// The predicate expression lives in the owning [`Body`]'s arena and
/// resolves in the scope at the loop statement. `condition` and `body`
/// copy the annotated loop's own IDs, identifying it for consumers
/// (resolution, verification) without changing [`Statement::While`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LoopInvariant {
  /// The invariant predicate expression.
  pub expr: ExprId,
  /// The clause as written (`i <= n`), for receipts and diagnostics.
  pub text: String,
  /// The annotated loop's condition.
  pub condition: IfCondition,
  /// The annotated loop's body, a [`Expr::Block`] expression.
  pub body: ExprId,
}

/// One `#[requires(...)]` / `#[ensures(...)]` clause (ADR-0029).
///
/// An optional `name:` label and the clause expression, lowered into
/// the owning function's [`Body`] arena so it participates in name
/// resolution and source mapping like any other expression. The clause
/// range lives in [`BodySourceMap`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContractClause {
  /// The clause label (`#[requires(valid: …)]` -> `Some("valid")`);
  /// `None` for an unnamed clause.
  pub name: Option<String>,
  /// The clause expression.
  pub expr: ExprId,
}

impl BodySourceMap {
  /// The CST range of the expression with this ID.
  ///
  /// # Panics
  ///
  /// If `id` was not minted by this body's lowering.
  #[must_use]
  pub fn expr_range(&self, id: ExprId) -> TextRange {
    self.expr_ranges[id_index(id.0)]
  }

  /// The CST range of the pattern with this ID.
  ///
  /// # Panics
  ///
  /// If `id` was not minted by this body's lowering.
  #[must_use]
  pub fn pattern_range(&self, id: PatternId) -> TextRange {
    self.pattern_ranges[id_index(id.0)]
  }

  /// The CST range of the type with this ID.
  ///
  /// # Panics
  ///
  /// If `id` was not minted by this body's lowering.
  #[must_use]
  pub fn type_range(&self, id: TypeId) -> TextRange {
    self.type_ranges[id_index(id.0)]
  }

  /// The CST range of the `index`-th parameter of the body.
  ///
  /// # Panics
  ///
  /// If `index` is out of range for this body's parameters.
  #[must_use]
  pub fn param_range(&self, index: usize) -> TextRange {
    self.param_ranges[index]
  }
}
