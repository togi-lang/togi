use std::fmt::Write as _;

use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  BinaryOperator,
  Expression,
  LogicalOperator,
  Statement,
  UnaryOperator,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap};

use crate::emitter::{Emitter, span_of};

/// The return-value refinement guards of `body` (ADR-0029).
pub fn return_refinements(body: &Body) -> Vec<togi_hir::RefinementGuard> {
  body
    .refinements
    .iter()
    .filter(|guard| guard.target == togi_hir::RefinementTarget::Return)
    .cloned()
    .collect()
}

impl<'a> Emitter<'a> {
  /// `if (idx < 0 || idx >= obj.length) { throw new Error('index
  /// out of bounds: ' + idx + ' (length ' + obj.length + ')'); }`
  /// for one `obj[idx]` read or write on an `Array`/`JsArray`:
  /// out-of-range indexing throws (Decision 2 of
  /// `.scratch/bounds/spec.md`), in the same `Error` shape as
  /// contracts and `panic`. `obj`/`idx` are the temporaries the
  /// object and index were captured into, so neither side is
  /// evaluated twice.
  pub fn bounds_check_statement(
    &self,
    span: Span,
    obj_name: &str,
    idx_name: &str,
  ) -> Statement<'a> {
    let length = self.member_expr(span, self.ident_expr(span, obj_name), "length");
    let too_small = Expression::new_binary_expression(
      span,
      self.ident_expr(span, idx_name),
      BinaryOperator::LessThan,
      self.lower_number(span, "0"),
      &self.builder,
    );
    let too_big = Expression::new_binary_expression(
      span,
      self.ident_expr(span, idx_name),
      BinaryOperator::GreaterEqualThan,
      length,
      &self.builder,
    );
    let test = Expression::new_logical_expression(
      span,
      too_small,
      LogicalOperator::Or,
      too_big,
      &self.builder,
    );
    let message = Expression::new_binary_expression(
      span,
      Expression::new_binary_expression(
        span,
        Expression::new_string_literal(
          span,
          self.alloc("index out of bounds: "),
          None,
          &self.builder,
        ),
        BinaryOperator::Addition,
        self.ident_expr(span, idx_name),
        &self.builder,
      ),
      BinaryOperator::Addition,
      Expression::new_binary_expression(
        span,
        Expression::new_string_literal(span, self.alloc(" (length "), None, &self.builder),
        BinaryOperator::Addition,
        self.member_expr(span, self.ident_expr(span, obj_name), "length"),
        &self.builder,
      ),
      &self.builder,
    );
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::from(message));
    let error = Expression::new_new_expression(
      span,
      self.ident_expr(span, "Error"),
      None,
      arguments,
      &self.builder,
    );
    let throw = Statement::new_throw_statement(span, error, &self.builder);
    Statement::new_if_statement(
      span,
      test,
      self.block_statement(span, vec![throw]),
      None,
      &self.builder,
    )
  }

  /// Pushes the bounds check for `obj_name[idx_name]` (both already
  /// captured into temporaries in `sink`) and returns the checked
  /// computed member over those temporaries.
  pub fn bounds_checked_member(
    &self,
    span: Span,
    obj_name: &str,
    idx_name: &str,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    sink.push(self.bounds_check_statement(span, obj_name, idx_name));
    Expression::new_computed_member_expression(
      span,
      self.ident_expr(span, obj_name),
      self.ident_expr(span, idx_name),
      false,
      &self.builder,
    )
  }

  /// Captures an already-lowered object and index into temporaries
  /// in `sink`, bounds-checks them, and returns the checked
  /// computed member over the temporaries (see
  /// [`Self::bounds_checked_member`]). Callers that must evaluate
  /// the object before lowering the index capture the object
  /// themselves first and finish with `bounds_checked_member`.
  pub fn capture_and_bounds_checked_member(
    &mut self,
    span: Span,
    object_expr: Expression<'a>,
    index_expr: Expression<'a>,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let obj_name = self.fresh_temp();
    sink.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &obj_name,
      Some(object_expr),
    ));
    let idx_name = self.fresh_temp();
    sink.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &idx_name,
      Some(index_expr),
    ));
    self.bounds_checked_member(span, &obj_name, &idx_name, sink)
  }

  /// `if (!(test)) { throw new Error("contract violation: …"); }`
  /// for one contract clause (ADR-0029).
  pub fn contract_check(
    &self,
    span: Span,
    test: Expression<'a>,
    kind: &str,
    clause_name: Option<&str>,
  ) -> Statement<'a> {
    let mut message = format!("contract violation: {kind} in {}", self.contract_fn_name);
    if let Some(name) = clause_name {
      let _ = write!(message, " ({name})");
    }
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::from(Expression::new_string_literal(
      span,
      self.alloc(&message),
      None,
      &self.builder,
    )));
    let error = Expression::new_new_expression(
      span,
      self.ident_expr(span, "Error"),
      None,
      arguments,
      &self.builder,
    );
    let throw = Statement::new_throw_statement(span, error, &self.builder);
    let negated =
      Expression::new_unary_expression(span, UnaryOperator::LogicalNot, test, &self.builder);
    Statement::new_if_statement(
      span,
      negated,
      self.block_statement(span, vec![throw]),
      None,
      &self.builder,
    )
  }

  /// Emits a return of `argument` into `sink` (ADR-0029): with no
  /// `#[ensures(...)]` clauses this is exactly
  /// [`Self::make_return_statement`]; otherwise the (ADR-0015
  /// normalised) value is bound to a fresh temporary, each ensures
  /// clause is checked in source order with `result` bound to that
  /// temporary, and the temporary is returned.
  pub fn emit_return_into(
    &mut self,
    span: Span,
    argument: Option<Expression<'a>>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    if self.ensures.is_empty() && self.refinement_returns.is_empty() {
      sink.push(self.make_return_statement(span, argument));
      return;
    }
    let value = argument.map_or_else(
      || self.undefined_expr(span),
      |value| self.normalized_return_expr(span, value),
    );
    let temp = self.fresh_temp();
    sink.push(self.variable_statement(span, VariableDeclarationKind::Const, &temp, Some(value)));
    let ensures = self.ensures.clone();
    let refinement_returns = self.refinement_returns.clone();
    self.push_inline_scope();
    if let Some(scope) = self.scopes.last_mut() {
      scope.map.insert("result".to_owned(), temp.clone());
      scope.map.insert("self".to_owned(), temp.clone());
      scope.js_names.insert(temp.clone());
    }
    for clause in &ensures {
      let clause_span = span_of(map.expr_range(clause.expr));
      let test = self.lower_expr(body, map, clause.expr, sink);
      sink.push(self.contract_check(clause_span, test, "ensures", clause.name.as_deref()));
    }
    for guard in &refinement_returns {
      let guard_span = span_of(map.expr_range(guard.expr));
      let test = self.lower_expr(body, map, guard.expr, sink);
      sink.push(self.refinement_check(
        guard_span,
        test,
        &format!("return value in {}", self.contract_fn_name),
      ));
    }
    self.pop_scope();
    sink.push(Statement::new_return_statement(
      span,
      Some(self.ident_expr(span, &temp)),
      &self.builder,
    ));
  }

  /// Emits the `#[requires(...)]` checks (ADR-0029) at a function's
  /// entry, in source order, into `sink`.
  pub fn emit_requires(&mut self, body: &Body, map: &BodySourceMap, sink: &mut Vec<Statement<'a>>) {
    for clause in body.requires.clone() {
      let span = span_of(map.expr_range(clause.expr));
      let test = self.lower_expr(body, map, clause.expr, sink);
      sink.push(self.contract_check(span, test, "requires", clause.name.as_deref()));
    }
  }

  /// Emits the parameter refinement checks (ADR-0029) at a function's
  /// entry, in source order, into `sink`: `self` is bound to the
  /// guarded parameter's JavaScript name.
  pub fn emit_refinement_params(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    for guard in body.refinements.clone() {
      let togi_hir::RefinementTarget::Param(index) = guard.target else {
        continue;
      };
      let Some(param) = body.params.get(index) else {
        continue;
      };
      let span = span_of(map.expr_range(guard.expr));
      let js_name = self.lookup(&param.name);
      self.push_inline_scope();
      if let Some(scope) = self.scopes.last_mut() {
        scope.map.insert("self".to_owned(), js_name.clone());
        scope.js_names.insert(js_name);
      }
      let test = self.lower_expr(body, map, guard.expr, sink);
      self.pop_scope();
      sink.push(self.refinement_check(
        span,
        test,
        &format!("parameter `{}` in {}", param.name, self.contract_fn_name),
      ));
    }
  }

  /// `if (!(test)) { throw new Error("refinement violation: …"); }`
  /// for one refinement predicate (ADR-0029).
  pub fn refinement_check(&self, span: Span, test: Expression<'a>, what: &str) -> Statement<'a> {
    let message = format!("refinement violation: {what}");
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::from(Expression::new_string_literal(
      span,
      self.alloc(&message),
      None,
      &self.builder,
    )));
    let error = Expression::new_new_expression(
      span,
      self.ident_expr(span, "Error"),
      None,
      arguments,
      &self.builder,
    );
    let throw = Statement::new_throw_statement(span, error, &self.builder);
    let negated =
      Expression::new_unary_expression(span, UnaryOperator::LogicalNot, test, &self.builder);
    Statement::new_if_statement(
      span,
      negated,
      self.block_statement(span, vec![throw]),
      None,
      &self.builder,
    )
  }
}
