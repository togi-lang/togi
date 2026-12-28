use oxc_allocator::ArenaVec;
use oxc_ast::ast::{Argument, Expression, LogicalOperator, Statement, VariableDeclarationKind};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, Expr, ExprId, IfCondition};

use crate::{
  emitter::{Emitter, PatternUseCtx, span_of},
  expr::value::{IfParts, ValueTarget},
};

impl<'a> Emitter<'a> {
  /// An `if` in statement position.
  pub fn lower_if_statement(
    &mut self,
    parts: IfParts,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let IfParts {
      condition,
      then_branch,
      else_branch,
      span,
    } = parts;
    match condition {
      IfCondition::Expr(condition) => {
        let test = self.lower_expr(body, map, condition, sink);
        let mut then_sink = Vec::new();
        self.push_scope();
        self.emit_block_contents(body, map, then_branch, &mut then_sink, ValueTarget::Discard);
        self.pop_scope();
        let alternate = else_branch.map(|else_id| {
          let mut else_sink = Vec::new();
          self.emit_branch_statement(else_id, body, map, &mut else_sink);
          self.else_statement(span, else_sink)
        });
        sink.push(Statement::new_if_statement(
          span,
          test,
          self.block_statement(span, then_sink),
          alternate,
          &self.builder,
        ));
      },
      IfCondition::Let { pattern, value } => {
        let subject = self.fresh_temp();
        let value_expr = self.lower_expr(body, map, value, sink);
        sink.push(self.variable_statement(
          span,
          VariableDeclarationKind::Const,
          &subject,
          Some(value_expr),
        ));
        let saved_decode_temps = std::mem::take(&mut self.decode_temps);
        {
          let mut path = Vec::new();
          self.declare_decode_temps(body, map, pattern, &subject, &mut path, sink);
        }
        let test = self.pattern_test(body, map, pattern, &subject, &mut Vec::new(), 0);
        let mut then_sink = Vec::new();
        self.push_scope();
        let mut path = Vec::new();
        let saved_use_ctx = self
          .pattern_use_ctx
          .replace(PatternUseCtx::Body(then_branch));
        let saved_subject = self.copies.pattern_subject.take();
        self.copies.pattern_subject = Some((self.pattern_subject_of(body, value), Some(value)));
        self.emit_pattern_bindings(body, map, pattern, &subject, &mut path, &mut then_sink);
        self.copies.pattern_subject = saved_subject;
        self.pattern_use_ctx = saved_use_ctx;
        self.emit_block_contents(body, map, then_branch, &mut then_sink, ValueTarget::Discard);
        self.pop_scope();
        match test {
          Some(test) => {
            let alternate = else_branch.map(|else_id| {
              let mut else_sink = Vec::new();
              self.emit_branch_statement(else_id, body, map, &mut else_sink);
              self.else_statement(span, else_sink)
            });
            sink.push(Statement::new_if_statement(
              span,
              test,
              self.block_statement(span, then_sink),
              alternate,
              &self.builder,
            ));
          },
          None => {
            sink.push(self.block_statement(span, then_sink));
          },
        }
        self.decode_temps = saved_decode_temps;
      },
    }
  }

  pub fn emit_branch_statement(
    &mut self,
    branch_id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    match body.expr(branch_id).clone() {
      Expr::Block { .. } => {
        self.push_scope();
        self.emit_block_contents(body, map, branch_id, sink, ValueTarget::Discard);
        self.pop_scope();
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let span = span_of(map.expr_range(branch_id));
        self.lower_if_statement(
          IfParts {
            condition,
            then_branch,
            else_branch,
            span,
          },
          body,
          map,
          sink,
        );
      },
      _ => {
        let span = span_of(map.expr_range(branch_id));
        let value = self.lower_expr(body, map, branch_id, sink);
        sink.push(self.expr_statement(span, value));
      },
    }
  }

  /// An `if` in value position (`Assign`) or tail position
  /// (`Return`), sending both branches to `target`.
  pub fn lower_if_to_target(
    &mut self,
    parts: IfParts,
    target: &ValueTarget,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let IfParts {
      condition,
      then_branch,
      else_branch,
      span,
    } = parts;
    let build_alternate = |emitter: &mut Self| {
      else_branch.map(|else_id| {
        let mut else_sink = Vec::new();
        emitter.emit_branch_to_target(else_id, target.clone(), span, body, map, &mut else_sink);
        emitter.else_statement(span, else_sink)
      })
    };
    match condition {
      IfCondition::Expr(condition) => {
        let test = self.lower_expr(body, map, condition, sink);
        let mut then_sink = Vec::new();
        self.push_scope();
        self.emit_block_contents(body, map, then_branch, &mut then_sink, target.clone());
        self.pop_scope();
        sink.push(Statement::new_if_statement(
          span,
          test,
          self.block_statement(span, then_sink),
          build_alternate(self),
          &self.builder,
        ));
      },
      IfCondition::Let { pattern, value } => {
        let subject = self.fresh_temp();
        let value_expr = self.lower_expr(body, map, value, sink);
        sink.push(self.variable_statement(
          span,
          VariableDeclarationKind::Const,
          &subject,
          Some(value_expr),
        ));
        let saved_decode_temps = std::mem::take(&mut self.decode_temps);
        {
          let mut path = Vec::new();
          self.declare_decode_temps(body, map, pattern, &subject, &mut path, sink);
        }
        let test = self.pattern_test(body, map, pattern, &subject, &mut Vec::new(), 0);
        let mut then_sink = Vec::new();
        self.push_scope();
        let mut path = Vec::new();
        let saved_use_ctx = self
          .pattern_use_ctx
          .replace(PatternUseCtx::Body(then_branch));
        let saved_subject = self.copies.pattern_subject.take();
        self.copies.pattern_subject = Some((self.pattern_subject_of(body, value), Some(value)));
        self.emit_pattern_bindings(body, map, pattern, &subject, &mut path, &mut then_sink);
        self.copies.pattern_subject = saved_subject;
        self.pattern_use_ctx = saved_use_ctx;
        self.emit_block_contents(body, map, then_branch, &mut then_sink, target.clone());
        self.pop_scope();
        match test {
          Some(test) => {
            sink.push(Statement::new_if_statement(
              span,
              test,
              self.block_statement(span, then_sink),
              build_alternate(self),
              &self.builder,
            ));
          },
          None => {
            sink.push(self.block_statement(span, then_sink));
          },
        }
        self.decode_temps = saved_decode_temps;
      },
    }
  }

  pub fn emit_branch_to_target(
    &mut self,
    branch_id: ExprId,
    target: ValueTarget,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    match body.expr(branch_id).clone() {
      Expr::Block { .. } => {
        self.push_scope();
        self.emit_block_contents(body, map, branch_id, sink, target);
        self.pop_scope();
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        self.lower_if_to_target(
          IfParts {
            condition,
            then_branch,
            else_branch,
            span,
          },
          &target,
          body,
          map,
          sink,
        );
      },
      _ => {
        self.emit_value_to(branch_id, target, body, map, sink);
      },
    }
  }

  pub fn throw_non_exhaustive(&self, span: Span) -> Statement<'a> {
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::from(Expression::new_string_literal(
      span,
      self.alloc("non-exhaustive match"),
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
    Statement::new_throw_statement(span, error, &self.builder)
  }

  pub fn and_all(&self, span: Span, parts: Vec<Expression<'a>>) -> Expression<'a> {
    parts
      .into_iter()
      .reduce(|acc, part| {
        Expression::new_logical_expression(span, acc, LogicalOperator::And, part, &self.builder)
      })
      .unwrap_or_else(|| Expression::new_boolean_literal(span, true, &self.builder))
  }
}
