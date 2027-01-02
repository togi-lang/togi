use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  AssignmentTarget,
  BinaryOperator,
  Expression,
  IdentifierName,
  IdentifierReference,
  LogicalOperator,
  MemberExpression,
  SimpleAssignmentTarget,
  UnaryOperator,
};
use oxc_span::Span;
use togi_hir::{
  self,
  ArrayPatternElement,
  Body,
  BodySourceMap,
  LiteralPattern,
  Pattern,
  PatternId,
};

use crate::{
  emitter::{Emitter, span_of},
  patterns::{PathSeg, array_layout},
};

impl<'a> Emitter<'a> {
  /// The test for an array pattern: `Array.isArray`, a length check (`===`
  /// the element count without a rest, `>=` the fixed count with one), then
  /// each element's test at its index (from the end after a rest, or in the
  /// rest's slice).
  pub fn array_pattern_test(
    &mut self,
    pattern: PatternId,
    body: &Body,
    map: &BodySourceMap,
    base_js: &str,
    path: &mut Vec<PathSeg>,
    depth: usize,
  ) -> Option<Expression<'a>> {
    let span = span_of(map.pattern_range(pattern));
    let Pattern::Array(elements) = body.pattern(pattern).clone() else {
      return None;
    };
    let path_ref: &[PathSeg] = path;
    let mut acc = self.type_test_expr(span, || self.path_expr(span, base_js, path_ref), "Array");
    let (pre, post, rest_at) = array_layout(&elements);
    let length = self.length_of(span, self.path_expr(span, base_js, path));
    let (operator, bound) = if rest_at.is_some() {
      (BinaryOperator::GreaterEqualThan, pre + post)
    } else {
      (BinaryOperator::StrictEquality, elements.len())
    };
    acc = Expression::new_logical_expression(
      span,
      acc,
      LogicalOperator::And,
      Expression::new_binary_expression(
        span,
        length,
        operator,
        self.lower_number(span, &bound.to_string()),
        &self.builder,
      ),
      &self.builder,
    );
    for (index, element) in elements.into_iter().enumerate() {
      match element {
        ArrayPatternElement::Pattern(sub) => {
          if rest_at.is_some() && index > pre {
            path.push(PathSeg::IndexFromEnd(post + pre + 1 - index));
          } else {
            path.push(PathSeg::Index(index));
          }
          if let Some(test) = self.pattern_test(body, map, sub, base_js, path, depth + 1) {
            acc = Expression::new_logical_expression(
              span,
              acc,
              LogicalOperator::And,
              test,
              &self.builder,
            );
          }
          path.pop();
        },
        ArrayPatternElement::Rest(Some(sub)) => {
          path.push(PathSeg::Slice {
            start: pre,
            trailing: post,
          });
          if let Some(test) = self.pattern_test(body, map, sub, base_js, path, depth + 1) {
            acc = Expression::new_logical_expression(
              span,
              acc,
              LogicalOperator::And,
              test,
              &self.builder,
            );
          }
          path.pop();
        },
        ArrayPatternElement::Rest(None) => {},
      }
    }
    Some(acc)
  }

  /// The test for an or-pattern: the alternatives' tests joined with `||`;
  /// an always-matching alternative makes the whole pattern always match.
  pub fn or_pattern_test(
    &mut self,
    pattern: PatternId,
    body: &Body,
    map: &BodySourceMap,
    base_js: &str,
    path: &[PathSeg],
    depth: usize,
  ) -> Option<Expression<'a>> {
    let span = span_of(map.pattern_range(pattern));
    let Pattern::Or(alternatives) = body.pattern(pattern).clone() else {
      return None;
    };
    let mut acc: Option<Expression<'a>> = None;
    for alternative in alternatives {
      let test = self.pattern_test(
        body,
        map,
        alternative,
        base_js,
        &mut path.to_vec(),
        depth + 1,
      )?;
      acc = Some(match acc {
        None => test,
        Some(previous) => Expression::new_logical_expression(
          span,
          previous,
          LogicalOperator::Or,
          test,
          &self.builder,
        ),
      });
    }
    acc
  }

  pub fn typeof_is(&self, span: Span, expr: Expression<'a>, expected: &str) -> Expression<'a> {
    let typeof_expr =
      Expression::new_unary_expression(span, UnaryOperator::Typeof, expr, &self.builder);
    Expression::new_binary_expression(
      span,
      typeof_expr,
      BinaryOperator::StrictEquality,
      Expression::new_string_literal(span, self.alloc(expected), None, &self.builder),
      &self.builder,
    )
  }

  /// The runtime test for a type-test pattern (ADR-0019): `typeof` for
  /// the primitive type names, `Array.isArray` for `Array`, and
  /// `instanceof` for everything else (classes such as `Buffer`).
  pub fn type_test_expr(
    &self,
    span: Span,
    mut subject: impl FnMut() -> Expression<'a>,
    type_name: &str,
  ) -> Expression<'a> {
    match type_name {
      "String" => self.typeof_is(span, subject(), "string"),
      "Number" => self.typeof_is(span, subject(), "number"),
      // `Int(n)`: a safe integer at runtime (matching `Int::from`:
      // `Number.isSafeInteger` rejects non-numbers, `1.5`, `NaN`,
      // `Infinity`, and integers outside ±(2^53 - 1)).
      "Int" => Expression::new_call_expression(
        span,
        self.member_expr(span, self.ident_expr(span, "Number"), "isSafeInteger"),
        None,
        {
          let mut arguments = ArenaVec::new_in(&self.builder);
          arguments.push(Argument::from(subject()));
          arguments
        },
        false,
        &self.builder,
      ),
      "Bool" | "Boolean" => self.typeof_is(span, subject(), "boolean"),
      "BigInt" => self.typeof_is(span, subject(), "bigint"),
      "Symbol" => self.typeof_is(span, subject(), "symbol"),
      "Function" => self.typeof_is(span, subject(), "function"),
      "Object" => {
        let object = self.typeof_is(span, subject(), "object");
        let not_null = self.not_null(span, subject());
        Expression::new_logical_expression(
          span,
          object,
          LogicalOperator::And,
          not_null,
          &self.builder,
        )
      },
      "Array" => {
        let array = self.ident_expr(span, "Array");
        let property = IdentifierName::new(span, self.ident("isArray"), &self.builder);
        let callee =
          Expression::new_static_member_expression(span, array, property, false, &self.builder);
        let mut arguments = ArenaVec::new_in(&self.builder);
        arguments.push(Argument::from(subject()));
        Expression::new_call_expression(span, callee, None, arguments, false, &self.builder)
      },
      _ => {
        let js = self.lookup(type_name);
        Expression::new_binary_expression(
          span,
          subject(),
          BinaryOperator::Instanceof,
          self.ident_expr(span, &js),
          &self.builder,
        )
      },
    }
  }

  pub fn not_null(&self, span: Span, expr: Expression<'a>) -> Expression<'a> {
    Expression::new_binary_expression(
      span,
      expr,
      BinaryOperator::Inequality,
      Expression::new_null_literal(span, &self.builder),
      &self.builder,
    )
  }

  pub fn literal_expr(&self, span: Span, literal: &LiteralPattern) -> Expression<'a> {
    match literal {
      LiteralPattern::String(value) =>
        Expression::new_string_literal(span, self.alloc(value), None, &self.builder),
      LiteralPattern::Bool(value) => Expression::new_boolean_literal(span, *value, &self.builder),
      LiteralPattern::Number(raw) => raw.strip_prefix('-').map_or_else(
        || self.lower_number(span, raw),
        |rest| {
          Expression::new_unary_expression(
            span,
            UnaryOperator::UnaryNegation,
            self.lower_number(span, rest),
            &self.builder,
          )
        },
      ),
    }
  }

  #[allow(clippy::unused_self, reason = "callers hold the emitter")]
  pub fn assignment_target(&self, _span: Span, lowered: Expression<'a>) -> AssignmentTarget<'a> {
    match lowered {
      Expression::Identifier(reference) => AssignmentTarget::from(
        SimpleAssignmentTarget::AssignmentTargetIdentifier(reference),
      ),
      Expression::StaticMemberExpression(member) => AssignmentTarget::from(
        SimpleAssignmentTarget::from(MemberExpression::StaticMemberExpression(member)),
      ),
      Expression::ComputedMemberExpression(member) => AssignmentTarget::from(
        SimpleAssignmentTarget::from(MemberExpression::ComputedMemberExpression(member)),
      ),
      _ => panic!("togi: internal error: assignment target lowered to a non-place expression"),
    }
  }

  /// Lowers an assignment target structurally — a name, a member
  /// or an index — never as a value: lowering as a value wraps a
  /// function-typed target in a convention/evidence adapter, which
  /// is not a place and used to drop the write onto `_`.
  pub fn lower_assignment_target(
    &mut self,
    span: Span,
    id: togi_hir::ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<oxc_ast::ast::Statement<'a>>,
  ) -> AssignmentTarget<'a> {
    match body.expr(id).clone() {
      togi_hir::Expr::Name(name) => {
        let js = self.lookup(&name);
        AssignmentTarget::from(SimpleAssignmentTarget::AssignmentTargetIdentifier(
          IdentifierReference::boxed(span, self.ident(&js), &self.builder),
        ))
      },
      togi_hir::Expr::Member { object, name } => {
        // `.0` on a newtype writes the binding itself (ADR-0021);
        // only a place can take the write.
        if self.is_newtype_zero(object, &name)
          && matches!(
            body.expr(object),
            togi_hir::Expr::Name(_) | togi_hir::Expr::Member { .. } | togi_hir::Expr::Index { .. }
          )
        {
          let object_expr = self.lower_expr(body, map, object, sink);
          return self.assignment_target(span, object_expr);
        }
        let object_expr = self.lower_expr(body, map, object, sink);
        self.assignment_target(span, self.member_expr(span, object_expr, &name))
      },
      togi_hir::Expr::Index { object, index } => {
        // Writing `xs[i] = v` bounds-checks like reading (Decision
        // 2): JS would otherwise silently extend the array (or
        // drop a negative-index write). Object and index are
        // captured first so the check and the store read the
        // same values the target lowered from. The object is
        // captured into a temp BEFORE the index lowers (matching
        // `lower_exprs_seq`): statements the index emits (a
        // checked read's temporaries, a call) run ahead of the
        // store in `sink`, so evaluating the object there would
        // run it after the index — `getArr()[xs[getIdx()]] = 9`
        // must evaluate the object first.
        if self.is_checked_array_object(object) && !self.index_bounds_elided(body, object, index) {
          let object_expr = self.lower_expr(body, map, object, sink);
          let obj_name = self.fresh_temp();
          sink.push(self.variable_statement(
            span,
            oxc_ast::ast::VariableDeclarationKind::Const,
            &obj_name,
            Some(object_expr),
          ));
          let index_expr = self.lower_expr(body, map, index, sink);
          let idx_name = self.fresh_temp();
          sink.push(self.variable_statement(
            span,
            oxc_ast::ast::VariableDeclarationKind::Const,
            &idx_name,
            Some(index_expr),
          ));
          let checked = self.bounds_checked_member(span, &obj_name, &idx_name, sink);
          return self.assignment_target(span, checked);
        }
        let object_expr = self.lower_expr(body, map, object, sink);
        let index_expr = self.lower_expr(body, map, index, sink);
        self.assignment_target(
          span,
          Expression::new_computed_member_expression(
            span,
            object_expr,
            index_expr,
            false,
            &self.builder,
          ),
        )
      },
      _ => panic!("togi: internal error: assignment target cannot be lowered to a place"),
    }
  }
}
