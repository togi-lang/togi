use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  AssignmentOperator,
  AssignmentTarget,
  BinaryOperator,
  BindingPattern,
  Expression,
  ForStatementInit,
  ForStatementLeft,
  IdentifierReference,
  SimpleAssignmentTarget,
  Statement,
  UnaryOperator,
  UpdateOperator,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, ExprId, ForIterable, IfCondition, Pattern, PatternId};

use crate::{
  emitter::{Emitter, ExitLoop, PatternUseCtx, span_of},
  expr::value::ValueTarget,
};

impl<'a> Emitter<'a> {
  /// `let` when [`Self::loop_entry_copy`] assigns the variable
  /// (it was `loop_variable` copy kind in `nested_writes`).
  pub const fn loop_variable_kind(mutable: bool, copies: bool) -> VariableDeclarationKind {
    if mutable || copies {
      VariableDeclarationKind::Let
    } else {
      VariableDeclarationKind::Const
    }
  }

  pub fn lower_for_plain_into(
    &mut self,
    pattern: PatternId,
    iterable_expr: ExprId,
    loop_body: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let pattern_span = span_of(map.pattern_range(pattern));
    let (name, mutable) = match body.pattern(pattern) {
      Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable } =>
        (name.clone(), *mutable),
      _ => (String::new(), false),
    };
    let right = self.lower_expr(body, map, iterable_expr, sink);
    let mut body_sink = Vec::new();
    self.push_scope();
    let js = self.bind_here(&name);
    let leaving = self
      .leaving_shape(body, iterable_expr, 0)
      .below(&[crate::copies::Step::Elem]);
    let ty = self.pattern_types.get(&pattern.0).cloned();
    let copy = self.loop_entry_copy(
      pattern_span,
      &name,
      mutable,
      &js,
      ty.as_ref(),
      Some(leaving),
    );
    let kind = Self::loop_variable_kind(mutable, copy.is_some());
    body_sink.extend(copy);
    self.emit_block_contents(body, map, loop_body, &mut body_sink, ValueTarget::Discard);
    self.pop_scope();
    let left = ForStatementLeft::VariableDeclaration(self.variable_declaration_boxed(
      pattern_span,
      kind,
      &js,
      None,
    ));
    sink.push(Statement::new_for_of_statement(
      pattern_span,
      false,
      left,
      right,
      self.block_statement(pattern_span, body_sink),
      &self.builder,
    ));
  }

  #[allow(
    clippy::too_many_lines,
    reason = "both loop shapes (plain bind and pattern) in one lowering"
  )]
  pub fn lower_for_into(
    &mut self,
    pattern: PatternId,
    iterable: &ForIterable,
    loop_body: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let pattern_span = span_of(map.pattern_range(pattern));
    let plain_bind = match body.pattern(pattern) {
      Pattern::Bind { name, mutable } | Pattern::Identifier { name, mutable }
        if name != "_" && !self.pattern_is_ctor(pattern) =>
        Some((name.clone(), *mutable)),
      _ => None,
    };
    if let Some((name, _mutable)) = plain_bind
      && !Self::body_assigns_to(body, loop_body, &name, 0)
      && let ForIterable::Expr(iterable_expr) = iterable
    {
      let loop_id = self.fresh_exit_id();
      self.exit_loops.push(ExitLoop {
        id: loop_id,
        serial: self.exit_region.serial,
      });
      self.lower_for_plain_into(pattern, *iterable_expr, loop_body, body, map, sink);
      self.exit_loops.pop();
      return;
    }
    let loop_var = self.fresh_temp();
    let right = match iterable {
      ForIterable::Expr(iterable) => Some(self.lower_expr(body, map, *iterable, sink)),
      ForIterable::Range { .. } => None,
    };
    let range_parts = match iterable {
      ForIterable::Range {
        start,
        end,
        inclusive,
      } => {
        // Bounds lower into private sinks and flush in order, so
        // the end bound's statements never run before the start
        // bound is evaluated (captured first when they exist).
        let mut start_sink: Vec<Statement<'a>> = Vec::new();
        let start_expr = self.lower_expr(body, map, *start, &mut start_sink);
        let end_temp = self.fresh_temp();
        let end_span = span_of(map.expr_range(*end));
        let mut end_sink: Vec<Statement<'a>> = Vec::new();
        let end_expr = self.lower_expr(body, map, *end, &mut end_sink);
        sink.append(&mut start_sink);
        // The end bound always lands in a temp declaration before
        // the `for`, so any non-trivial end expression (a call, a
        // read) would evaluate before the for-init start; capture
        // the start first unless the end cannot observe order.
        let capture_start = !Self::is_temp_ident(&start_expr)
          && !Self::is_literal_expr(&start_expr)
          && (!end_sink.is_empty()
            || !(Self::is_temp_ident(&end_expr) || Self::is_literal_expr(&end_expr)));
        let start_expr = if capture_start {
          let start_span = span_of(map.expr_range(*start));
          self.capture_expr_temp(start_span, start_expr, sink)
        } else {
          start_expr
        };
        sink.append(&mut end_sink);
        sink.push(self.variable_statement(
          end_span,
          VariableDeclarationKind::Const,
          &end_temp,
          Some(end_expr),
        ));
        Some((start_expr, end_temp, *inclusive))
      },
      ForIterable::Expr(_) => None,
    };
    let mut body_sink = Vec::new();
    self.push_scope();
    let saved_decode_temps = std::mem::take(&mut self.decode_temps);
    {
      let mut path = Vec::new();
      self.declare_decode_temps(body, map, pattern, &loop_var, &mut path, &mut body_sink);
    }
    let mut path = Vec::new();
    let saved_use_ctx = self.pattern_use_ctx.replace(PatternUseCtx::Body(loop_body));
    let saved_subject = self.copies.pattern_subject.take();
    if let ForIterable::Expr(iterable_expr) = iterable {
      self.copies.pattern_subject = Some((
        self.pattern_subject_of_elem(body, *iterable_expr),
        Some(*iterable_expr),
      ));
    }
    self.emit_pattern_bindings(body, map, pattern, &loop_var, &mut path, &mut body_sink);
    self.copies.pattern_subject = saved_subject;
    self.pattern_use_ctx = saved_use_ctx;
    let loop_id = self.fresh_exit_id();
    self.exit_loops.push(ExitLoop {
      id: loop_id,
      serial: self.exit_region.serial,
    });
    self.emit_block_contents(body, map, loop_body, &mut body_sink, ValueTarget::Discard);
    self.exit_loops.pop();
    self.decode_temps = saved_decode_temps;
    self.pop_scope();
    let js_body = self.block_statement(pattern_span, body_sink);
    match iterable {
      ForIterable::Expr(_) => {
        let right = right.expect("iterable lowered above");
        let left = ForStatementLeft::VariableDeclaration(self.variable_declaration_boxed(
          pattern_span,
          VariableDeclarationKind::Const,
          &loop_var,
          None,
        ));
        sink.push(Statement::new_for_of_statement(
          pattern_span,
          false,
          left,
          right,
          js_body,
          &self.builder,
        ));
      },
      ForIterable::Range { .. } => {
        let parts = range_parts.expect("bounds lowered above");
        self.lower_for_range(pattern_span, &loop_var, parts, js_body, sink);
      },
    }
  }

  pub fn lower_for_range(
    &self,
    span: Span,
    loop_var: &str,
    parts: (Expression<'a>, String, bool),
    js_body: Statement<'a>,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let (start_expr, end_temp, inclusive) = parts;
    let init = ForStatementInit::VariableDeclaration(self.variable_declaration_boxed(
      span,
      VariableDeclarationKind::Let,
      loop_var,
      Some(start_expr),
    ));
    let test = Expression::new_binary_expression(
      span,
      self.ident_expr(span, loop_var),
      if inclusive {
        BinaryOperator::LessEqualThan
      } else {
        BinaryOperator::LessThan
      },
      self.ident_expr(span, &end_temp),
      &self.builder,
    );
    let update_target = SimpleAssignmentTarget::AssignmentTargetIdentifier(
      IdentifierReference::boxed(span, self.ident(loop_var), &self.builder),
    );
    let update = Expression::new_update_expression(
      span,
      UpdateOperator::Increment,
      false,
      update_target,
      &self.builder,
    );
    sink.push(Statement::new_for_statement(
      span,
      Some(init),
      Some(test),
      Some(update),
      js_body,
      &self.builder,
    ));
  }

  pub fn variable_declaration_boxed(
    &self,
    span: Span,
    kind: VariableDeclarationKind,
    js_name: &str,
    init: Option<Expression<'a>>,
  ) -> oxc_allocator::ArenaBox<'a, oxc_ast::ast::VariableDeclaration<'a>> {
    let binding = BindingPattern::new_binding_identifier(span, self.ident(js_name), &self.builder);
    let mut declarations = ArenaVec::new_in(&self.builder);
    declarations.push(oxc_ast::ast::VariableDeclarator::new(
      span,
      binding,
      None,
      init,
      false,
      &self.builder,
    ));
    oxc_ast::ast::VariableDeclaration::boxed(span, kind, declarations, false, &self.builder)
  }

  /// Emits the `#[invariant(...)]` runtime checks of the loop
  /// identified by (`condition`, `loop_body`) into `sink`, in source
  /// order (ADR-0029), mirroring the `ensures`/`requires` guard shape:
  /// `contract violation: invariant in <fn> (<text>)`.
  ///
  /// Callers place the emitted statements at the loop head, before
  /// the condition is evaluated, so they run on entry and at every
  /// iteration — including a loop whose condition is already false:
  /// reaching the head asserts the invariant even if the body never
  /// runs. (Verification initiation is guard-conditioned instead;
  /// the runtime check is deliberately stricter.)
  pub fn emit_loop_invariant_checks(
    &mut self,
    condition: IfCondition,
    loop_body: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    for index in 0 .. body.loop_invariants.len() {
      let invariant = body.loop_invariants[index].clone();
      if invariant.condition != condition || invariant.body != loop_body {
        continue;
      }
      let span = span_of(map.expr_range(invariant.expr));
      let test = self.lower_expr(body, map, invariant.expr, sink);
      sink.push(self.contract_check(span, test, "invariant", Some(&invariant.text)));
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "both while shapes (expression and let) with their head checks in one lowering"
  )]
  pub fn lower_while_into(
    &mut self,
    condition: IfCondition,
    loop_body: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let span = match condition {
      IfCondition::Expr(id) => span_of(map.expr_range(id)),
      IfCondition::Let { pattern, .. } => span_of(map.pattern_range(pattern)),
    };
    // Invariant checks lower in the scope at the loop statement,
    // before the condition and before the body scope opens.
    let mut head_sink: Vec<Statement<'a>> = Vec::new();
    self.emit_loop_invariant_checks(condition, loop_body, body, map, &mut head_sink);
    let mut body_sink = Vec::new();
    match condition {
      IfCondition::Expr(condition) => {
        // The condition lowers into a private sink: statements it
        // emits (a `match` scrutinee arm, a short-circuit branch)
        // belong inside the loop, re-evaluated every iteration —
        // never hoisted above the loop where they would run once.
        // A statement-free condition keeps the plain `while (test)`.
        let mut cond_sink: Vec<Statement<'a>> = Vec::new();
        let test = self.lower_expr(body, map, condition, &mut cond_sink);
        self.push_scope();
        let loop_id = self.fresh_exit_id();
        self.exit_loops.push(ExitLoop {
          id: loop_id,
          serial: self.exit_region.serial,
        });
        self.emit_block_contents(body, map, loop_body, &mut body_sink, ValueTarget::Discard);
        self.exit_loops.pop();
        self.pop_scope();
        if cond_sink.is_empty() && head_sink.is_empty() {
          sink.push(Statement::new_while_statement(
            span,
            test,
            self.block_statement(span, body_sink),
            &self.builder,
          ));
        } else if !head_sink.is_empty() {
          // Invariant checks precede the condition at the loop head:
          // `for (;;) { <checks> <cond stmts> if (!(test)) break; body }`.
          let mut loop_sink = head_sink;
          loop_sink.append(&mut cond_sink);
          loop_sink.push(Statement::new_if_statement(
            span,
            Expression::new_unary_expression(span, UnaryOperator::LogicalNot, test, &self.builder),
            self.block_statement(span, vec![Statement::new_break_statement(
              span,
              None,
              &self.builder,
            )]),
            None,
            &self.builder,
          ));
          loop_sink.append(&mut body_sink);
          sink.push(Statement::new_for_statement(
            span,
            None,
            None,
            None,
            self.block_statement(span, loop_sink),
            &self.builder,
          ));
        } else {
          cond_sink.push(Statement::new_if_statement(
            span,
            Expression::new_unary_expression(span, UnaryOperator::LogicalNot, test, &self.builder),
            self.block_statement(span, vec![Statement::new_break_statement(
              span,
              None,
              &self.builder,
            )]),
            None,
            &self.builder,
          ));
          cond_sink.append(&mut body_sink);
          sink.push(Statement::new_for_statement(
            span,
            None,
            None,
            None,
            self.block_statement(span, cond_sink),
            &self.builder,
          ));
        }
      },
      IfCondition::Let { pattern, value } => {
        // `while let Some(x) = next()`: the value is evaluated and
        // assigned to the subject temporary at the top of every
        // iteration, then the pattern test alone decides exit. The
        // assignment must not double as the test (`(_t = v) && …`
        // exits on a falsy payload such as `0`, `''`, or `false`),
        // and the value's own statements run inside the loop.
        let subject = self.fresh_temp();
        let mut value_sink: Vec<Statement<'a>> = Vec::new();
        let value_expr = self.lower_expr(body, map, value, &mut value_sink);
        let test = self.pattern_test(body, map, pattern, &subject, &mut Vec::new(), 0);
        self.push_scope();
        let saved_decode_temps = std::mem::take(&mut self.decode_temps);
        {
          let mut path = Vec::new();
          self.declare_decode_temps(body, map, pattern, &subject, &mut path, &mut body_sink);
        }
        let mut path = Vec::new();
        let saved_use_ctx = self.pattern_use_ctx.replace(PatternUseCtx::Body(loop_body));
        let saved_subject = self.copies.pattern_subject.take();
        self.copies.pattern_subject = Some((self.pattern_subject_of(body, value), Some(value)));
        self.emit_pattern_bindings(body, map, pattern, &subject, &mut path, &mut body_sink);
        self.copies.pattern_subject = saved_subject;
        self.pattern_use_ctx = saved_use_ctx;
        let loop_id = self.fresh_exit_id();
        self.exit_loops.push(ExitLoop {
          id: loop_id,
          serial: self.exit_region.serial,
        });
        self.emit_block_contents(body, map, loop_body, &mut body_sink, ValueTarget::Discard);
        self.exit_loops.pop();
        self.decode_temps = saved_decode_temps;
        self.pop_scope();
        let assign = Expression::new_assignment_expression(
          span,
          AssignmentOperator::Assign,
          AssignmentTarget::from(SimpleAssignmentTarget::AssignmentTargetIdentifier(
            IdentifierReference::boxed(span, self.ident(&subject), &self.builder),
          )),
          value_expr,
          &self.builder,
        );
        // Invariant checks lead the iteration, before the value is
        // evaluated (pattern bindings are not in their scope).
        let mut merged_sink = head_sink;
        merged_sink.append(&mut value_sink);
        value_sink = merged_sink;
        value_sink.push(self.expr_statement(span, assign));
        if let Some(test) = test {
          value_sink.push(Statement::new_if_statement(
            span,
            Expression::new_unary_expression(span, UnaryOperator::LogicalNot, test, &self.builder),
            self.block_statement(span, vec![Statement::new_break_statement(
              span,
              None,
              &self.builder,
            )]),
            None,
            &self.builder,
          ));
        }
        value_sink.append(&mut body_sink);
        sink.push(self.declare_temp(span, &subject));
        sink.push(Statement::new_for_statement(
          span,
          None,
          None,
          None,
          self.block_statement(span, value_sink),
          &self.builder,
        ));
      },
    }
  }
}
