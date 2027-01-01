use std::collections::BTreeSet;

use oxc_ast::ast::{Expression, Statement, VariableDeclarationKind};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, Expr, ExprId, IfCondition, Statement as HirStatement};

use crate::{
  effects::handle::HandleParts,
  emitter::{Emitter, PatternUseCtx, span_of},
  expr::{intrinsic::IntrinsicParts, match_expr::MatchParts, try_expr::PropagateParts},
};

/// The parts of an `if` expression, bundled for the lowering helpers.
#[derive(Clone, Copy)]
pub struct IfParts {
  pub condition: IfCondition,
  pub then_branch: ExprId,
  pub else_branch: Option<ExprId>,
  pub span: Span,
}

/// Where a flattening expression's value goes: assigned to an
/// already-declared variable, returned from the enclosing function
/// (tail position), or discarded (statement position). Position-aware
/// emission lets a `match` in tail position `return` from each arm and
/// a statement `match` emit its arm bodies as plain statements, with
/// no result temporary in either case.
#[derive(Clone, PartialEq, Eq)]
pub enum ValueTarget {
  Assign(String),
  Return,
  /// A `()`-returning tail: like `Return`, but flattening forms
  /// (`if`/`match`/block/`unsafe`) keep flattening (so a tail
  /// self-call still loops) and only non-tail-call leaves discard
  /// their value and return `undefined`.
  ReturnUnit,
  Discard,
}

impl ValueTarget {
  pub fn assign(name: &str) -> Self {
    Self::Assign(name.to_owned())
  }
}

impl<'a> Emitter<'a> {
  /// Function-body contents: statements, then the tail as `return`.
  /// The current scope must already own the parameters' bindings.
  pub fn emit_body_contents(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    statements: &[HirStatement],
    tail: Option<ExprId>,
    skip_statements: &BTreeSet<usize>,
    sink: &mut Vec<Statement<'a>>,
  ) {
    self.pre_bind_local_fns(statements);
    for (index, stmt) in statements.iter().enumerate() {
      if skip_statements.contains(&index) {
        continue;
      }
      // A `let` pattern's uninformed leaves fall back to how the
      // following statements (and the tail) use them.
      let use_ctx = matches!(stmt, HirStatement::Let { .. }).then(|| PatternUseCtx::Following {
        statements: statements[index + 1 ..].to_vec(),
        tail,
        bodies: Vec::new(),
      });
      let saved_use_ctx = std::mem::replace(&mut self.pattern_use_ctx, use_ctx);
      if tail.is_none()
        && index + 1 == statements.len()
        && let HirStatement::Expr(expr) = stmt
        && self.emit_tail_self_call(*expr, body, map, sink)
      {
        self.pattern_use_ctx = saved_use_ctx;
        continue;
      }
      self.lower_statement_into(body, map, stmt, sink);
      self.pattern_use_ctx = saved_use_ctx;
    }
    if let Some(tail) = tail {
      self.emit_value_to(tail, ValueTarget::Return, body, map, sink);
    }
  }

  /// A block expression's contents in the current scope (the caller
  /// pushes/pops the scope owning this block). The tail goes to
  /// `target`: assigned to that already-declared name, returned, or
  /// emitted as an expression statement.
  pub fn emit_block_contents(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    block_id: ExprId,
    sink: &mut Vec<Statement<'a>>,
    target: ValueTarget,
  ) {
    let Expr::Block { statements, tail } = body.expr(block_id).clone() else {
      return;
    };
    self.pre_bind_local_fns(&statements);
    for (index, stmt) in statements.iter().enumerate() {
      // A `let` pattern's uninformed leaves fall back to how the
      // following statements (and the tail) use them.
      let use_ctx = matches!(stmt, HirStatement::Let { .. }).then(|| PatternUseCtx::Following {
        statements: statements[index + 1 ..].to_vec(),
        tail,
        bodies: Vec::new(),
      });
      let saved_use_ctx = std::mem::replace(&mut self.pattern_use_ctx, use_ctx);
      self.lower_statement_into(body, map, stmt, sink);
      self.pattern_use_ctx = saved_use_ctx;
    }
    if let Some(tail) = tail {
      self.emit_value_to(tail, target, body, map, sink);
    }
  }

  /// Emits `id` for `target`: a `Never` expression is its own
  /// statement; a flattening expression (`match`, a non-ternary `if`,
  /// a block, `unsafe`) writes the target directly; anything else is
  /// lowered to a value and assigned, returned, or stated as the
  /// target calls for.
  pub fn emit_value_to(
    &mut self,
    id: ExprId,
    target: ValueTarget,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let unit_target = matches!(target, ValueTarget::ReturnUnit);
    match target {
      ValueTarget::Assign(target) => self.assign_expr_to(id, &target, body, map, sink),
      ValueTarget::Discard => self.lower_expr_statement_into(id, body, map, sink),
      ValueTarget::Return | ValueTarget::ReturnUnit => {
        if self.emit_tail_self_call(id, body, map, sink) {
          return;
        }
        if self.is_never_statement_expr(body, id) {
          self.lower_expr_statement_into(id, body, map, sink);
          return;
        }
        let span = span_of(map.expr_range(id));
        // S5: a `()`-typed tail is evaluated and discarded; the
        // function returns `undefined`, never the discarded value.
        // Flattening forms still flatten under `ReturnUnit`, so
        // their branches/arms/tails recurse here and a tail
        // self-call keeps its TCO loop; only a non-flattening
        // leaf (or a `handle`, whose clauses are not tail
        // positions) takes the discard-and-return path.
        let unit_return = unit_target || self.expr_is_unit(id);
        let flatten = matches!(
          body.expr(id),
          Expr::Match { .. } | Expr::Block { .. } | Expr::Unsafe(_)
        ) || (matches!(body.expr(id), Expr::If { .. })
          && (self.ternary_parts(body, id).is_none() || self.tco.is_some()));
        if unit_return && !flatten {
          self.lower_expr_statement_into(id, body, map, sink);
          self.emit_return_into(span, None, body, map, sink);
          return;
        }
        let target = if unit_return {
          ValueTarget::ReturnUnit
        } else {
          ValueTarget::Return
        };
        match body.expr(id).clone() {
          Expr::Match { subject, arms } => {
            self.lower_match_into(
              MatchParts {
                id,
                subject,
                arms: &arms,
                target: target.clone(),
                span,
              },
              body,
              map,
              sink,
            );
          },
          Expr::If { .. } if self.ternary_parts(body, id).is_none() || self.tco.is_some() => {
            let Expr::If {
              condition,
              then_branch,
              else_branch,
            } = body.expr(id).clone()
            else {
              unreachable!("checked by the match guard");
            };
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
          Expr::Unsafe(block) => {
            self.push_inline_scope();
            self.emit_block_contents(body, map, block, sink, target.clone());
            self.pop_scope();
          },
          Expr::Block { .. } => {
            self.push_inline_scope();
            self.emit_block_contents(body, map, id, sink, target.clone());
            self.pop_scope();
          },
          Expr::Handle { expr, clauses } => {
            self.lower_handle_to(
              HandleParts {
                id,
                expr,
                clauses: &clauses,
                target: &target,
              },
              body,
              map,
              sink,
            );
          },
          _ => {
            let value = self.lower_expr(body, map, id, sink);
            self.emit_return_into(span, Some(value), body, map, sink);
          },
        }
      },
    }
  }

  /// Evaluates `id` and assigns the result to the already-declared
  /// JavaScript variable `target`, flattening conditionals into `sink`.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per flattening expression kind, mirroring emit_value_to"
  )]
  pub fn assign_expr_to(
    &mut self,
    id: ExprId,
    target: &str,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    if self.emit_throw_for_never(body, map, id, sink) {
      return;
    }
    if self.is_never_statement_expr(body, id) {
      self.lower_expr(body, map, id, sink);
      return;
    }
    if !self.inline_ctl.is_empty() && self.tail_resume_calls.contains(&id.0) {
      self.emit_inline_tail_resume(id, body, map, sink);
      return;
    }
    let span = span_of(map.expr_range(id));
    // S5: a `()`-typed flattening expression is evaluated and
    // discarded; the target receives `undefined`.
    if self.expr_is_unit(id)
      && matches!(
        body.expr(id),
        Expr::Block { .. }
          | Expr::If { .. }
          | Expr::Match { .. }
          | Expr::Handle { .. }
          | Expr::Unsafe(_)
          | Expr::Try(_)
          | Expr::Propagate(_)
      )
    {
      self.lower_expr_statement_into(id, body, map, sink);
      sink.push(self.assign_to(span, target, self.undefined_expr(span)));
      return;
    }
    match body.expr(id).clone() {
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } if self.ternary_parts(body, id).is_none() || !self.inline_ctl.is_empty() => {
        self.lower_if_to_target(
          IfParts {
            condition,
            then_branch,
            else_branch,
            span,
          },
          &ValueTarget::assign(target),
          body,
          map,
          sink,
        );
      },
      Expr::Match { subject, arms } => {
        self.lower_match_into(
          MatchParts {
            id,
            subject,
            arms: &arms,
            target: ValueTarget::assign(target),
            span,
          },
          body,
          map,
          sink,
        );
      },
      Expr::Unsafe(block) => {
        self.push_inline_scope();
        self.emit_block_contents(body, map, block, sink, ValueTarget::assign(target));
        self.pop_scope();
      },
      Expr::Block { .. } => {
        self.push_inline_scope();
        self.emit_block_contents(body, map, id, sink, ValueTarget::assign(target));
        self.pop_scope();
      },
      Expr::Handle { expr, clauses } => {
        let target = ValueTarget::assign(target);
        self.lower_handle_to(
          HandleParts {
            id,
            expr,
            clauses: &clauses,
            target: &target,
          },
          body,
          map,
          sink,
        );
      },
      Expr::Try(argument) => {
        self.lower_try_to(argument, span, target, body, map, sink);
      },
      Expr::Propagate(argument) => {
        self.lower_propagate_to(
          PropagateParts {
            id,
            argument,
            target,
            span,
          },
          body,
          map,
          sink,
        );
      },
      Expr::Call { callee, args, .. } if self.intrinsic_calls.contains_key(&id.0) => {
        if let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()).cloned() {
          self.lower_intrinsic_to(
            IntrinsicParts {
              id,
              object,
              name: &name,
              args: &args,
              span,
            },
            target,
            body,
            map,
            sink,
          );
        }
      },
      _ => {
        let value = self.lower_expr(body, map, id, sink);
        sink.push(self.assign_to(span, target, value));
      },
    }
  }

  /// Whether `expr` is a read of a generated temporary (`_t123`):
  /// generated code cannot be mutated by user code between the
  /// temporary's declaration and a later read, so it never needs
  /// re-materializing for evaluation order.
  pub fn is_temp_ident(expr: &Expression<'_>) -> bool {
    let Expression::Identifier(reference) = expr else {
      return false;
    };
    let name = reference.name.as_str();
    name
      .strip_prefix("_t")
      .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
  }

  /// Whether `expr` reads no mutable state (a literal): later
  /// statements cannot change what it evaluates to.
  pub const fn is_literal_expr(expr: &Expression<'_>) -> bool {
    matches!(
      expr,
      Expression::StringLiteral(_)
        | Expression::NumericLiteral(_)
        | Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_)
        | Expression::BigIntLiteral(_)
        | Expression::RegExpLiteral(_)
    )
  }

  /// Lowers a call callee into a private sink, flushing its
  /// statements into `sink` in order and capturing the callee value
  /// into a temporary (so later argument statements cannot change
  /// it) — except a
  /// member/index callee is never captured into a temporary: a
  /// plain `_t(cb)` call loses the receiver a method call needs
  /// for `this`, so the member expression stays inline (its own
  /// statements flush first, in order).
  pub fn lower_callee_seq(
    &mut self,
    id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let mut private: Vec<Statement<'a>> = Vec::new();
    let expr = self.lower_expr(body, map, id, &mut private);
    if private.is_empty() || Self::is_temp_ident(&expr) {
      sink.append(&mut private);
      return expr;
    }
    sink.append(&mut private);
    if matches!(
      expr,
      Expression::StaticMemberExpression(_) | Expression::ComputedMemberExpression(_)
    ) {
      return expr;
    }
    let span = span_of(map.expr_range(id));
    let temp = self.fresh_temp();
    sink.push(self.variable_statement(span, VariableDeclarationKind::Const, &temp, Some(expr)));
    self.ident_expr(span, &temp)
  }

  /// Captures `expr`'s current value into a fresh temporary in
  /// `sink` regardless of its shape (an assignment target's object,
  /// index, or old value, read before the right-hand side runs).
  pub fn capture_expr_temp(
    &mut self,
    span: Span,
    expr: Expression<'a>,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let temp = self.fresh_temp();
    sink.push(self.variable_statement(span, VariableDeclarationKind::Const, &temp, Some(expr)));
    self.ident_expr(span, &temp)
  }

  /// Lowers each operand of `ids` into a private sink, then flushes
  /// the private sinks into `sink` in operand order, capturing
  /// every operand that a later operand's statements could
  /// re-order or mutate into a temporary first. Statement-free
  /// operand lists return their expressions untouched, so pure
  /// shapes keep their existing emission.
  pub fn lower_exprs_seq(
    &mut self,
    ids: &[ExprId],
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Vec<Expression<'a>> {
    let mut lowered: Vec<(Vec<Statement<'a>>, Expression<'a>)> = Vec::new();
    for id in ids {
      let mut private: Vec<Statement<'a>> = Vec::new();
      let expr = self.lower_expr(body, map, *id, &mut private);
      lowered.push((private, expr));
    }
    self.flush_operands_seq(ids, body, map, lowered, sink)
  }

  /// Flushes already-lowered operands (see [`Self::lower_exprs_seq`])
  /// into `sink` in order, capturing an operand into a temporary
  /// when a later operand emitted statements and the operand is
  /// neither a literal nor a generated temporary.
  pub fn flush_operands_seq(
    &mut self,
    ids: &[ExprId],
    body: &Body,
    map: &BodySourceMap,
    lowered: Vec<(Vec<Statement<'a>>, Expression<'a>)>,
    sink: &mut Vec<Statement<'a>>,
  ) -> Vec<Expression<'a>> {
    let later_stmts: Vec<bool> = lowered
      .iter()
      .enumerate()
      .map(|(index, _)| {
        lowered[index + 1 ..]
          .iter()
          .any(|(stmts, _)| !stmts.is_empty())
      })
      .collect();
    let mut result = Vec::new();
    for (index, (mut stmts, expr)) in lowered.into_iter().enumerate() {
      sink.append(&mut stmts);
      let capture = later_stmts[index]
        && index + 1 < ids.len()
        && !Self::is_temp_ident(&expr)
        && !Self::is_literal_expr(&expr);
      if capture {
        let span = span_of(map.expr_range(ids[index]));
        result.push(self.capture_expr_temp(span, expr, sink));
      } else {
        result.push(expr);
      }
    }
    let _ = body;
    result
  }
}
