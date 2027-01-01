use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Expression,
  LabelIdentifier,
  Statement,
  UnaryOperator,
  VariableDeclarationKind,
};
use togi_hir::{
  self,
  Body,
  BodySourceMap,
  ConstructorKind,
  Expr,
  ExprId,
  HandlerClause,
  MatchArm,
  Pattern,
  ResolvedPattern,
};

use crate::{
  emitter::{Emitter, MatchBreakTrap, PatternUseCtx, span_of},
  expr::{match_expr::MatchCtx, value::ValueTarget},
  patterns::PathSeg,
};

impl<'a> Emitter<'a> {
  /// Emits the match as a `switch` when at least three arms test the
  /// same discriminant (an enum tag, or literals of the subject),
  /// no arm has a guard or an or-pattern, and every other arm is a
  /// single catch-all in last position. Returns whether it emitted.
  #[allow(clippy::too_many_lines, reason = "eligibility scan plus case emission")]
  pub fn emit_match_switch(
    &mut self,
    arms: &[MatchArm],
    ctx: &MatchCtx,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> bool {
    let span = ctx.span;
    let mut disc: Option<Option<String>> = None;
    let mut cases: Vec<Option<Expression<'a>>> = Vec::with_capacity(arms.len());
    let mut discriminant_arms = 0_usize;
    let mut catch_all_at: Option<usize> = None;
    for (index, arm) in arms.iter().enumerate() {
      if arm.guard.is_some() || self.pattern_contains_or(body, arm.pattern, 0) {
        return false;
      }
      let arm_span = span_of(map.pattern_range(arm.pattern));
      let ctor = match body.pattern(arm.pattern).clone() {
        Pattern::Identifier { .. } | Pattern::PathVariant { .. } => {
          match self.resolved_pattern(arm.pattern).cloned() {
            Some(ResolvedPattern::Constructor(info)) => Some(info),
            _ => None,
          }
        },
        _ => None,
      };
      let case_test: Option<Expression<'a>> = match body.pattern(arm.pattern).clone() {
        Pattern::Literal(literal) => {
          discriminant_arms += 1;
          match &disc {
            None => disc = Some(None),
            Some(Some(_)) => return false,
            Some(None) => {},
          }
          Some(self.literal_expr(arm_span, &literal))
        },
        _ if ctor.is_some() => {
          let info = ctor.expect("checked above");
          match info.target.kind {
            ConstructorKind::Variant if self.subject_is_nominal(arm.pattern) => {
              if !info
                .fields
                .iter()
                .all(|field| self.pattern_bind_only(body, field.pattern, 0))
              {
                return false;
              }
              discriminant_arms += 1;
              let arm_disc = if info.target.fields.is_empty() {
                None
              } else {
                Some(info.target.tag.clone())
              };
              match &disc {
                None => disc = Some(arm_disc),
                Some(existing) if *existing == arm_disc => {},
                Some(_) => return false,
              }
              Some(Expression::new_string_literal(
                arm_span,
                self.alloc(&info.target.name),
                None,
                &self.builder,
              ))
            },
            _ => return false,
          }
        },
        _ => {
          if index + 1 != arms.len()
            || catch_all_at.is_some()
            || self
              .pattern_test(body, map, arm.pattern, ctx.subject_temp, &mut Vec::new(), 0)
              .is_some()
          {
            return false;
          }
          catch_all_at = Some(index);
          None
        },
      };
      cases.push(case_test);
    }
    if discriminant_arms < 3 {
      return false;
    }
    let disc_key = disc.flatten();
    let discriminant = disc_key.as_ref().map_or_else(
      || self.ident_expr(span, ctx.subject_temp),
      |key| self.path_expr(span, ctx.subject_temp, &[PathSeg::Key(key.clone())]),
    );
    // A user `break` in an arm targeting the loop enclosing this
    // `switch` would break the switch instead of the loop: trap
    // it (flag + labeled break) and re-emit it after the switch.
    let trap = arms
      .iter()
      .any(|arm| self.arm_has_own_break(body, arm.body, 0, 0))
      .then(|| {
        let flag = self.fresh_temp();
        let label = self.fresh_temp();
        sink.push(self.variable_statement(
          span,
          VariableDeclarationKind::Let,
          &flag,
          Some(Expression::new_boolean_literal(span, false, &self.builder)),
        ));
        self.match_break_traps.push(MatchBreakTrap {
          flag: flag.clone(),
          label: label.clone(),
          loop_depth: self.exit_loops.len(),
        });
        (flag, label)
      });
    let mut switch_cases = ArenaVec::new_in(&self.builder);
    for (arm, case_test) in arms.iter().zip(cases) {
      let arm_span = span_of(map.pattern_range(arm.pattern));
      let mut case_sink = Vec::new();
      self.push_scope();
      let mut path = Vec::new();
      let saved_arm_body = self.pattern_use_ctx.replace(PatternUseCtx::Body(arm.body));
      let saved_subject = self.copies.pattern_subject.take();
      if let Some((kind, sid)) = &ctx.subject_root {
        self.copies.pattern_subject = Some((kind.clone(), Some(*sid)));
      }
      self.emit_pattern_bindings(
        body,
        map,
        arm.pattern,
        ctx.subject_temp,
        &mut path,
        &mut case_sink,
      );
      self.copies.pattern_subject = saved_subject;
      self.pattern_use_ctx = saved_arm_body;
      self.emit_arm_body(arm.body, ctx.target.clone(), body, map, &mut case_sink);
      self.pop_scope();
      let returns = matches!(ctx.target, ValueTarget::Return | ValueTarget::ReturnUnit)
        && matches!(case_sink.last(), Some(Statement::ReturnStatement(_)));
      let mut consequent = ArenaVec::new_in(&self.builder);
      consequent.push(self.block_statement(arm_span, case_sink));
      if !returns {
        consequent.push(Statement::new_break_statement(
          arm_span,
          None,
          &self.builder,
        ));
      }
      switch_cases.push(oxc_ast::ast::SwitchCase::new(
        arm_span,
        case_test,
        consequent,
        &self.builder,
      ));
    }
    if catch_all_at.is_none() && !ctx.exhaustive {
      let mut consequent = ArenaVec::new_in(&self.builder);
      consequent.push(self.throw_non_exhaustive(span));
      switch_cases.push(oxc_ast::ast::SwitchCase::new(
        span,
        None,
        consequent,
        &self.builder,
      ));
    }
    let switch_statement =
      Statement::new_switch_statement(span, discriminant, switch_cases, &self.builder);
    match trap {
      Some((flag, label)) => {
        self.match_break_traps.pop();
        sink.push(Statement::new_labeled_statement(
          span,
          LabelIdentifier::new(span, self.ident(&label), &self.builder),
          switch_statement,
          &self.builder,
        ));
        let mut after = Vec::new();
        self.emit_exit_loop(span, "break", &mut after);
        sink.push(Statement::new_if_statement(
          span,
          self.ident_expr(span, &flag),
          self.block_statement(span, after),
          None,
          &self.builder,
        ));
      },
      None => sink.push(switch_statement),
    }
    true
  }

  /// Whether `id` contains a `break` at its own level (not inside
  /// a nested loop or closure) targeting a loop outside it.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, like the other analysis walks"
  )]
  fn arm_has_own_break(&self, body: &Body, id: ExprId, loop_depth: usize, depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    let Some(expr) = body.exprs.get(id.index()).cloned() else {
      return false;
    };
    match expr {
      Expr::Break => loop_depth == 0,
      Expr::Block { statements, tail } =>
        statements
          .iter()
          .any(|stmt| self.arm_stmt_has_own_break(body, stmt, loop_depth, depth + 1))
          || tail.is_some_and(|tail| self.arm_has_own_break(body, tail, loop_depth, depth + 1)),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          togi_hir::IfCondition::Expr(c) => self.arm_has_own_break(body, c, loop_depth, depth + 1),
          togi_hir::IfCondition::Let { value, .. } =>
            self.arm_has_own_break(body, value, loop_depth, depth + 1),
        };
        in_condition
          || self.arm_has_own_break(body, then_branch, loop_depth, depth + 1)
          || else_branch.is_some_and(|id| self.arm_has_own_break(body, id, loop_depth, depth + 1))
      },
      Expr::Match { subject, arms } =>
        self.arm_has_own_break(body, subject, loop_depth, depth + 1)
          || arms.iter().any(|arm| {
            arm
              .guard
              .is_some_and(|guard| self.arm_has_own_break(body, guard, loop_depth, depth + 1))
              || self.arm_has_own_break(body, arm.body, loop_depth, depth + 1)
          }),
      Expr::Handle { expr, clauses } =>
        self.arm_has_own_break(body, expr, loop_depth, depth + 1)
          || clauses.iter().any(|clause| {
            let inner = match clause {
              HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
            };
            self.arm_has_own_break(body, inner, loop_depth, depth + 1)
          }),
      Expr::Unsafe(inner) => self.arm_has_own_break(body, inner, loop_depth, depth + 1),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        self.arm_has_own_break(body, left, loop_depth, depth + 1)
          || self.arm_has_own_break(body, right, loop_depth, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => self.arm_has_own_break(body, arg, loop_depth, depth + 1),
      Expr::Return(value) =>
        value.is_some_and(|value| self.arm_has_own_break(body, value, loop_depth, depth + 1)),
      Expr::Array(elements) | Expr::Tuple(elements) => elements
        .iter()
        .any(|e| self.arm_has_own_break(body, *e, loop_depth, depth + 1)),
      Expr::Record { fields } => fields
        .iter()
        .any(|f| self.arm_has_own_break(body, f.value(), loop_depth, depth + 1)),
      Expr::Call { callee, args, .. } =>
        self.arm_has_own_break(body, callee, loop_depth, depth + 1)
          || args.iter().any(|arg| match arg {
            togi_hir::CallArg::Positional(value)
            | togi_hir::CallArg::Spread(value)
            | togi_hir::CallArg::Named { value, .. } =>
              self.arm_has_own_break(body, *value, loop_depth, depth + 1),
          }),
      Expr::New { callee, args } =>
        self.arm_has_own_break(body, callee, loop_depth, depth + 1)
          || args
            .iter()
            .any(|arg| self.arm_has_own_break(body, *arg, loop_depth, depth + 1)),
      Expr::Index { object, index } =>
        self.arm_has_own_break(body, object, loop_depth, depth + 1)
          || self.arm_has_own_break(body, index, loop_depth, depth + 1),
      Expr::Member { object, .. } => self.arm_has_own_break(body, object, loop_depth, depth + 1),
      Expr::Template { exprs, .. } => exprs
        .iter()
        .any(|e| self.arm_has_own_break(body, *e, loop_depth, depth + 1)),
      Expr::Range { start, end, .. } =>
        self.arm_has_own_break(body, start, loop_depth, depth + 1)
          || self.arm_has_own_break(body, end, loop_depth, depth + 1),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } =>
        matches!(tag, togi_hir::JsxTag::Component(component) if self.arm_has_own_break(body, component, loop_depth, depth + 1))
          || attributes
            .iter()
            .any(|a| self.arm_has_own_break(body, a.value(), loop_depth, depth + 1))
          || children
            .iter()
            .any(|e| self.arm_has_own_break(body, *e, loop_depth, depth + 1)),
      Expr::Closure { .. }
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Continue
      | Expr::ImportMeta
      | Expr::Unsupported { .. } => false,
    }
  }

  fn arm_stmt_has_own_break(
    &self,
    body: &Body,
    stmt: &togi_hir::Statement,
    loop_depth: usize,
    depth: usize,
  ) -> bool {
    match stmt {
      togi_hir::Statement::Let {
        init, else_block, ..
      } =>
        self.arm_has_own_break(body, *init, loop_depth, depth + 1)
          || else_block.is_some_and(|id| self.arm_has_own_break(body, id, loop_depth, depth + 1)),
      togi_hir::Statement::Assign { target, value, .. } =>
        self.arm_has_own_break(body, *target, loop_depth, depth + 1)
          || self.arm_has_own_break(body, *value, loop_depth, depth + 1),
      togi_hir::Statement::Expr(expr) => self.arm_has_own_break(body, *expr, loop_depth, depth + 1),
      togi_hir::Statement::Return(value) =>
        value.is_some_and(|value| self.arm_has_own_break(body, value, loop_depth, depth + 1)),
      togi_hir::Statement::Break => loop_depth == 0,
      togi_hir::Statement::For {
        iterable,
        body: loop_body,
        ..
      } => {
        let in_iterable = match iterable {
          togi_hir::ForIterable::Expr(id) =>
            self.arm_has_own_break(body, *id, loop_depth, depth + 1),
          togi_hir::ForIterable::Range { start, end, .. } =>
            self.arm_has_own_break(body, *start, loop_depth, depth + 1)
              || self.arm_has_own_break(body, *end, loop_depth, depth + 1),
        };
        in_iterable || self.arm_has_own_break(body, *loop_body, loop_depth + 1, depth + 1)
      },
      togi_hir::Statement::While {
        condition,
        body: loop_body,
      } => {
        let in_condition = match condition {
          togi_hir::IfCondition::Expr(id) =>
            self.arm_has_own_break(body, *id, loop_depth, depth + 1),
          togi_hir::IfCondition::Let { value, .. } =>
            self.arm_has_own_break(body, *value, loop_depth, depth + 1),
        };
        in_condition || self.arm_has_own_break(body, *loop_body, loop_depth + 1, depth + 1)
      },
      togi_hir::Statement::Continue
      | togi_hir::Statement::LocalFn { .. }
      | togi_hir::Statement::Unsupported { .. } => false,
    }
  }

  /// Arms form a plain `if`/`else if`/`else` chain; a foldable guard
  /// (see `guard_bind_paths`) joins its arm's condition, with the
  /// pattern bindings declared inside the arm body after the test.
  pub fn emit_match_chain(
    &mut self,
    arms: &[MatchArm],
    ctx: &MatchCtx,
    body: &Body,
    map: &BodySourceMap,
  ) -> Vec<Statement<'a>> {
    let subject_temp = ctx.subject_temp;
    let target = ctx.target.clone();
    let span = ctx.span;
    let Some(arm) = arms.first() else {
      return if ctx.exhaustive {
        Vec::new()
      } else {
        vec![self.throw_non_exhaustive(span)]
      };
    };
    let test = self.pattern_test(body, map, arm.pattern, subject_temp, &mut Vec::new(), 0);
    let mut hoisted: Vec<Statement<'a>> = Vec::new();
    let guard_expr = self.lower_guard_folded(body, map, arm, subject_temp, &mut hoisted);
    let mut then_sink = Vec::new();
    self.push_scope();
    let mut path = Vec::new();
    let saved_arm_body = self.pattern_use_ctx.replace(PatternUseCtx::Body(arm.body));
    let saved_subject = self.copies.pattern_subject.take();
    if let Some((kind, sid)) = &ctx.subject_root {
      self.copies.pattern_subject = Some((kind.clone(), Some(*sid)));
    }
    self.emit_pattern_bindings(
      body,
      map,
      arm.pattern,
      subject_temp,
      &mut path,
      &mut then_sink,
    );
    self.copies.pattern_subject = saved_subject;
    self.pattern_use_ctx = saved_arm_body;
    self.emit_arm_body(arm.body, target, body, map, &mut then_sink);
    self.pop_scope();
    let last_of_exhaustive = ctx.exhaustive && arms.len() == 1;
    let condition = if last_of_exhaustive {
      guard_expr
    } else {
      match (test, guard_expr) {
        (Some(test), Some(guard)) => Some(self.and_all(span, vec![test, guard])),
        (Some(test), None) => Some(test),
        (None, guard) => guard,
      }
    };
    if let Some(condition) = condition {
      let else_sink = self.emit_match_chain(&arms[1 ..], ctx, body, map);
      let alternate = (!else_sink.is_empty()).then(|| self.else_statement(span, else_sink));
      let mut statements = hoisted;
      statements.push(Statement::new_if_statement(
        span,
        condition,
        self.block_statement(span, then_sink),
        alternate,
        &self.builder,
      ));
      statements
    } else {
      let mut statements = hoisted;
      statements.extend(then_sink);
      statements
    }
  }

  /// Arms with guards need the pattern bindings in scope for the guard,
  /// so they emit under a `_matched` flag instead of an else chain:
  /// bindings first, then `if (guard) { body; _matched = true }`.
  pub fn emit_match_flagged(
    &mut self,
    arms: &[MatchArm],
    ctx: &MatchCtx,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let subject_temp = ctx.subject_temp;
    let target = ctx.target.clone();
    let span = ctx.span;
    let matched = self.fresh_temp();
    sink.push(self.variable_statement(
      span,
      VariableDeclarationKind::Let,
      &matched,
      Some(Expression::new_boolean_literal(span, false, &self.builder)),
    ));
    for arm in arms {
      let arm_span = span_of(map.pattern_range(arm.pattern));
      let test = self.pattern_test(body, map, arm.pattern, subject_temp, &mut Vec::new(), 0);
      let mut arm_sink = Vec::new();
      self.push_scope();
      let mut path = Vec::new();
      let saved_arm_body = self.pattern_use_ctx.replace(PatternUseCtx::Body(arm.body));
      let saved_subject = self.copies.pattern_subject.take();
      if let Some((kind, sid)) = &ctx.subject_root {
        self.copies.pattern_subject = Some((kind.clone(), Some(*sid)));
      }
      self.emit_pattern_bindings(
        body,
        map,
        arm.pattern,
        subject_temp,
        &mut path,
        &mut arm_sink,
      );
      self.copies.pattern_subject = saved_subject;
      self.pattern_use_ctx = saved_arm_body;
      if let Some(guard) = arm.guard {
        let guard_expr = self.lower_expr(body, map, guard, &mut arm_sink);
        let mut body_sink = Vec::new();
        self.emit_arm_body(arm.body, target.clone(), body, map, &mut body_sink);
        body_sink.push(self.assign_to(
          arm_span,
          &matched,
          Expression::new_boolean_literal(arm_span, true, &self.builder),
        ));
        arm_sink.push(Statement::new_if_statement(
          arm_span,
          guard_expr,
          self.block_statement(arm_span, body_sink),
          None,
          &self.builder,
        ));
      } else {
        self.emit_arm_body(arm.body, target.clone(), body, map, &mut arm_sink);
        arm_sink.push(self.assign_to(
          arm_span,
          &matched,
          Expression::new_boolean_literal(arm_span, true, &self.builder),
        ));
      }
      self.pop_scope();
      let not_matched = Expression::new_unary_expression(
        arm_span,
        UnaryOperator::LogicalNot,
        self.ident_expr(arm_span, &matched),
        &self.builder,
      );
      let condition = match test {
        Some(test) => self.and_all(arm_span, vec![not_matched, test]),
        None => not_matched,
      };
      sink.push(Statement::new_if_statement(
        arm_span,
        condition,
        self.block_statement(arm_span, arm_sink),
        None,
        &self.builder,
      ));
    }
    if !ctx.exhaustive {
      let not_matched = Expression::new_unary_expression(
        span,
        UnaryOperator::LogicalNot,
        self.ident_expr(span, &matched),
        &self.builder,
      );
      sink.push(Statement::new_if_statement(
        span,
        not_matched,
        self.block_statement(span, vec![self.throw_non_exhaustive(span)]),
        None,
        &self.builder,
      ));
    }
  }

  pub fn emit_arm_body(
    &mut self,
    body_id: ExprId,
    target: ValueTarget,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    match body.expr(body_id).clone() {
      Expr::Block { .. } => {
        self.push_inline_scope();
        self.emit_block_contents(body, map, body_id, sink, target);
        self.pop_scope();
      },
      _ => self.emit_value_to(body_id, target, body, map, sink),
    }
  }
}
