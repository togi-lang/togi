use std::collections::BTreeSet;

use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  BinaryOperator,
  Expression,
  LabelIdentifier,
  LogicalOperator,
  ObjectPropertyKind,
  SpreadElement,
  Statement,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_hir::{
  self,
  Body,
  BodySourceMap,
  CallArg,
  Expr,
  ExprId,
  HandlerClause,
  IfCondition,
  JsxTag,
  Param,
  Statement as HirStatement,
};

use crate::{
  analysis::expr_contains_await,
  effects::{exit::INLINE_BARRIER_SERIAL, handle::HandleParts},
  emitter::{Emitter, ExitLoop, InlineCtlCtx, span_of},
  expr::value::ValueTarget,
};

/// How one `ctl` clause uses `resume` (ADR-0016): every path ends
/// in a tail `resume`, no path resumes, or some other use keeps
/// the whole `handle` on the injected driver.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClauseResume {
  Tail,
  None,
  Other,
}

impl<'a> Emitter<'a> {
  /// Emits `step = gen.next(value); continue <label>;` for the
  /// tail `resume(…)` call `id` of the innermost inline clause.
  /// Returns false (emitting nothing) outside an inline clause or
  /// for a call that is not a marked tail resume.
  pub fn emit_inline_tail_resume(
    &mut self,
    id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let Some(ctx) = self.inline_ctl.last().cloned() else {
      return;
    };
    let span = span_of(map.expr_range(id));
    let value = self.inline_resume_value(id, span, body, map, sink);
    let next = self.ctl_next_call(span, &ctx.gen_var, Some(value), ctx.is_async);
    sink.push(self.assign_to(span, &ctx.step_var, next));
    sink.push(self.inline_label_statement(span, "continue", &ctx.label));
  }

  /// A direct `return resume(…)` in an inline clause: the handled
  /// code goes on, and its result then leaves the enclosing
  /// function. True when handled (the caller emits nothing else).
  pub fn emit_inline_return_resume(
    &mut self,
    value: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> bool {
    if self.inline_ctl.is_empty()
      || !self.tail_resume_calls.contains(&value.0)
      || !Self::is_resume_call(body, value)
    {
      return false;
    }
    let span = span_of(map.expr_range(value));
    if let Some(leave_var) = self.inline_ctl.last().map(|ctx| ctx.leave_var.clone()) {
      let set = Expression::new_boolean_literal(span, true, &self.builder);
      sink.push(self.assign_to(span, &leave_var, set));
      self.used_leave_vars.insert(leave_var);
    }
    self.emit_inline_tail_resume(value, body, map, sink);
    true
  }

  fn inline_resume_value(
    &mut self,
    id: ExprId,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    if let Some(Expr::Call { args, .. }) = body.exprs.get(id.index()).cloned()
      && let Some(CallArg::Positional(arg)) = args.first()
    {
      let arg = *arg;
      let value = self.lower_expr(body, map, arg, sink);
      return self.transfer_copy(body, span, arg, value);
    }
    self.undefined_expr(span)
  }

  fn inline_label_statement(&self, span: Span, kind: &str, label: &str) -> Statement<'a> {
    let label = Some(LabelIdentifier::new(span, self.ident(label), &self.builder));
    if kind == "break" {
      Statement::new_break_statement(span, label, &self.builder)
    } else {
      Statement::new_continue_statement(span, label, &self.builder)
    }
  }

  fn classify_clause_resume(&self, body: &Body, clause_body: ExprId) -> ClauseResume {
    // Shared with `togi check` (see `effects::driver_need`): the
    // same walk also reports the offending `resume` expression.
    match crate::effects::driver_need::classify_clause_resume(
      body,
      clause_body,
      &self.handle_effects,
      &self.ctl_handle_effects,
    )
    .0
    {
      crate::effects::driver_need::ClauseResume::Tail => ClauseResume::Tail,
      crate::effects::driver_need::ClauseResume::None => ClauseResume::None,
      crate::effects::driver_need::ClauseResume::Other => ClauseResume::Other,
    }
  }

  /// Whether `id`'s own level (nested closures and handle clauses
  /// excluded) calls a generator function or performs a `ctl`
  /// operation (`async_gen_only`: only async-generator calls).
  fn own_level_gen_call(&self, body: &Body, id: ExprId, async_gen_only: bool) -> bool {
    self.own_level_gen_expr(body, id, async_gen_only, 0)
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, like the other analysis walks"
  )]
  fn own_level_gen_expr(
    &self,
    body: &Body,
    id: ExprId,
    async_gen_only: bool,
    depth: usize,
  ) -> bool {
    if depth > 512 {
      return false;
    }
    let Some(expr) = body.exprs.get(id.index()).cloned() else {
      return false;
    };
    let any = |mode: &togi_types::ConcreteMode| {
      let mode = *mode;
      if async_gen_only {
        mode == togi_types::ConcreteMode::AsyncGen
      } else {
        matches!(
          mode,
          togi_types::ConcreteMode::Gen | togi_types::ConcreteMode::AsyncGen
        )
      }
    };
    match expr {
      Expr::Call { callee, args, .. } => {
        let is_ctl_op = matches!(
          self.expr_resolved.get(&callee.0),
          Some(togi_hir::ResolvedExpr::Operation(target)) if target.ctl
        );
        let hom_hit = self
          .hom_mode(body, id, callee, &args)
          .is_some_and(|mode| any(&mode));
        let mode_hit = hom_hit
          || self.call_mode(id, callee).is_some_and(|mode| any(&mode))
          || (!async_gen_only && self.callee_is_gen(callee));
        (mode_hit
          && !matches!(
            self.expr_resolved.get(&callee.0),
            Some(togi_hir::ResolvedExpr::Operation(_))
          ))
          || (!async_gen_only && is_ctl_op)
          || self.own_level_gen_expr(body, callee, async_gen_only, depth + 1)
          || args.iter().any(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              self.own_level_gen_expr(body, *value, async_gen_only, depth + 1),
          })
      },
      Expr::Block { statements, tail } =>
        statements
          .iter()
          .any(|stmt| self.own_level_gen_stmt(body, stmt, async_gen_only, depth + 1))
          || tail.is_some_and(|tail| self.own_level_gen_expr(body, tail, async_gen_only, depth + 1)),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(c) => self.own_level_gen_expr(body, c, async_gen_only, depth + 1),
          IfCondition::Let { value, .. } =>
            self.own_level_gen_expr(body, value, async_gen_only, depth + 1),
        };
        in_condition
          || self.own_level_gen_expr(body, then_branch, async_gen_only, depth + 1)
          || else_branch
            .is_some_and(|e| self.own_level_gen_expr(body, e, async_gen_only, depth + 1))
      },
      Expr::Match { subject, arms } =>
        self.own_level_gen_expr(body, subject, async_gen_only, depth + 1)
          || arms.iter().any(|arm| {
            arm
              .guard
              .is_some_and(|g| self.own_level_gen_expr(body, g, async_gen_only, depth + 1))
              || self.own_level_gen_expr(body, arm.body, async_gen_only, depth + 1)
          }),
      Expr::Unsafe(inner) => self.own_level_gen_expr(body, inner, async_gen_only, depth + 1),
      Expr::Handle { expr: handled, .. } =>
        self.own_level_gen_expr(body, handled, async_gen_only, depth + 1),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        self.own_level_gen_expr(body, left, async_gen_only, depth + 1)
          || self.own_level_gen_expr(body, right, async_gen_only, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => self.own_level_gen_expr(body, arg, async_gen_only, depth + 1),
      Expr::Return(value) =>
        value.is_some_and(|value| self.own_level_gen_expr(body, value, async_gen_only, depth + 1)),
      Expr::Array(elements) | Expr::Tuple(elements) => elements
        .iter()
        .any(|e| self.own_level_gen_expr(body, *e, async_gen_only, depth + 1)),
      Expr::Record { fields } => fields
        .iter()
        .any(|f| self.own_level_gen_expr(body, f.value(), async_gen_only, depth + 1)),
      Expr::New { callee, args } =>
        self.own_level_gen_expr(body, callee, async_gen_only, depth + 1)
          || args
            .iter()
            .any(|a| self.own_level_gen_expr(body, *a, async_gen_only, depth + 1)),
      Expr::Index { object, index } =>
        self.own_level_gen_expr(body, object, async_gen_only, depth + 1)
          || self.own_level_gen_expr(body, index, async_gen_only, depth + 1),
      Expr::Member { object, .. } =>
        self.own_level_gen_expr(body, object, async_gen_only, depth + 1),
      Expr::Template { exprs, tag, .. } => tag
        .iter()
        .chain(exprs.iter())
        .any(|e| self.own_level_gen_expr(body, *e, async_gen_only, depth + 1)),
      Expr::Range { start, end, .. } =>
        self.own_level_gen_expr(body, start, async_gen_only, depth + 1)
          || self.own_level_gen_expr(body, end, async_gen_only, depth + 1),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } =>
        matches!(tag, JsxTag::Component(c) if self.own_level_gen_expr(body, c, async_gen_only, depth + 1))
          || attributes
            .iter()
            .any(|a| self.own_level_gen_expr(body, a.value(), async_gen_only, depth + 1))
          || children
            .iter()
            .any(|e| self.own_level_gen_expr(body, *e, async_gen_only, depth + 1)),
      Expr::Closure { .. }
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::ImportMeta
      | Expr::Unsupported { .. } => false,
    }
  }

  /// The convention of an effectful `Array` higher-order call at
  /// `id`, when the callee is one of the nine hom methods, or of an
  /// effect-polymorphic `Option`/`Result` combinator call (recorded
  /// intrinsic): its callback is invoked at its own convention in
  /// the branch, exactly like an `Array` callback in the loop.
  fn hom_mode(
    &self,
    body: &Body,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
  ) -> Option<togi_types::ConcreteMode> {
    let Expr::Member { name, .. } = body.exprs.get(callee.index())? else {
      return None;
    };
    let is_intrinsic_combinator = self.intrinsic_calls.contains_key(&id.0)
      && matches!(
        name.as_str(),
        "map" | "mapErr" | "andThen" | "orElse" | "unwrapOrElse"
      );
    if !is_intrinsic_combinator
      && !matches!(
        name.as_str(),
        "map"
          | "filter"
          | "forEach"
          | "find"
          | "findIndex"
          | "some"
          | "every"
          | "flatMap"
          | "reduce"
      )
    {
      return None;
    }
    let cb = args.iter().find_map(|arg| match arg {
      CallArg::Positional(value) => Some(*value),
      _ => None,
    })?;
    self.array_callback_mode(id, cb)
  }

  fn own_level_gen_stmt(
    &self,
    body: &Body,
    stmt: &HirStatement,
    async_gen_only: bool,
    depth: usize,
  ) -> bool {
    match stmt {
      HirStatement::Let {
        init, else_block, ..
      } =>
        self.own_level_gen_expr(body, *init, async_gen_only, depth + 1)
          || else_block.is_some_and(|e| self.own_level_gen_expr(body, e, async_gen_only, depth + 1)),
      HirStatement::Assign { target, value, .. } =>
        self.own_level_gen_expr(body, *target, async_gen_only, depth + 1)
          || self.own_level_gen_expr(body, *value, async_gen_only, depth + 1),
      HirStatement::Expr(expr) => self.own_level_gen_expr(body, *expr, async_gen_only, depth + 1),
      HirStatement::Return(value) =>
        value.is_some_and(|value| self.own_level_gen_expr(body, value, async_gen_only, depth + 1)),
      HirStatement::For {
        iterable,
        body: loop_body,
        ..
      } => {
        let in_iterable = match iterable {
          togi_hir::ForIterable::Expr(e) =>
            self.own_level_gen_expr(body, *e, async_gen_only, depth + 1),
          togi_hir::ForIterable::Range { start, end, .. } =>
            self.own_level_gen_expr(body, *start, async_gen_only, depth + 1)
              || self.own_level_gen_expr(body, *end, async_gen_only, depth + 1),
        };
        in_iterable || self.own_level_gen_expr(body, *loop_body, async_gen_only, depth + 1)
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(c) => self.own_level_gen_expr(body, *c, async_gen_only, depth + 1),
          IfCondition::Let { value, .. } =>
            self.own_level_gen_expr(body, *value, async_gen_only, depth + 1),
        };
        in_condition || self.own_level_gen_expr(body, *loop_body, async_gen_only, depth + 1)
      },
      HirStatement::LocalFn { .. }
      | HirStatement::Break
      | HirStatement::Continue
      | HirStatement::Unsupported { .. } => false,
    }
  }

  /// The single handled call when `expr` is (through empty blocks
  /// and `unsafe`) one generator-producing call.
  fn single_handled_call(
    &self,
    body: &Body,
    mut id: ExprId,
  ) -> Option<(ExprId, ExprId, togi_types::ConcreteMode)> {
    loop {
      match body.exprs.get(id.index()).cloned()? {
        Expr::Block { statements, tail } if statements.is_empty() => {
          id = tail?;
        },
        Expr::Unsafe(inner) => {
          id = inner;
        },
        Expr::Call { callee, args, .. } => {
          if !matches!(
            body.exprs.get(callee.index()),
            Some(Expr::Name(_) | Expr::Path(_))
          ) {
            return None;
          }
          if matches!(
            self.expr_resolved.get(&callee.0),
            Some(togi_hir::ResolvedExpr::Operation(_))
          ) {
            return None;
          }
          let mode = self.call_mode(id, callee);
          let is_gen = self.callee_is_gen(callee)
            || matches!(
              mode,
              Some(togi_types::ConcreteMode::Gen | togi_types::ConcreteMode::AsyncGen)
            );
          if !is_gen {
            return None;
          }
          let mode = mode.unwrap_or(togi_types::ConcreteMode::Gen);
          // The call's arguments evaluate in the enclosing frame
          // in this form, so an argument that itself performs a
          // `ctl` operation (or awaits) would bypass this handle:
          // only pure arguments keep the single-call form.
          let args_pure =
            args.iter().all(|arg| match arg {
              CallArg::Positional(value)
              | CallArg::Spread(value)
              | CallArg::Named { value, .. } =>
                !self.own_level_gen_call(body, *value, false)
                  && !expr_contains_await(body, *value, 0),
            });
          if !args_pure {
            return None;
          }
          return Some((id, callee, mode));
        },
        _ => return None,
      }
    }
  }

  /// Whether this `ctl` handle lowers as an inline loop: every
  /// `ctl` clause ends each path in a tail `resume` or never
  /// resumes, and the enclosing context can host the loop (ADR-0016).
  pub fn handle_is_inline(
    &self,
    body: &Body,
    expr: ExprId,
    clauses: &[HandlerClause],
    clause_effects: &[(String, String)],
    ctl_effects: &[(String, String)],
  ) -> bool {
    let mut effects = clause_effects.iter();
    for clause in clauses {
      let HandlerClause::Operation {
        name,
        body: clause_body,
        ..
      } = clause
      else {
        continue;
      };
      let Some((effect, _)) = effects.next() else {
        continue;
      };
      let is_ctl = ctl_effects.iter().any(|(e, o)| e == effect && o == name);
      if is_ctl && self.classify_clause_resume(body, *clause_body) == ClauseResume::Other {
        return false;
      }
    }
    // The return clause must not mention `resume` at its own level.
    for clause in clauses {
      if let HandlerClause::Return {
        body: clause_body, ..
      } = clause
      {
        let mentioned = crate::effects::driver_need::first_resume_in_clause(
          body,
          *clause_body,
          &self.handle_effects,
          &self.ctl_handle_effects,
        )
        .is_some();
        if mentioned {
          return false;
        }
      }
    }
    let outer_gen = self.in_gen;
    let outer_async_gen = self.in_async_gen;
    let single = self.single_handled_call(body, expr);
    let is_async = self.ctl_handle_is_async(body, expr, clauses);
    if is_async && outer_gen && !outer_async_gen {
      return false;
    }
    if single.is_none() && !is_async && self.own_level_gen_call(body, expr, true) {
      return false;
    }
    // Awaiting in the loop (an async handled generator, an async
    // wrapper, or an awaiting clause) needs an async context.
    let awaits = is_async
      || clauses.iter().any(|clause| {
        let clause_body = match clause {
          HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
        };
        expr_contains_await(body, clause_body, 0)
      });
    if awaits
      && !outer_async_gen
      && self.variant != togi_types::ConcreteMode::Async
      && self.exit_region.fn_target != 0
    {
      return false;
    }
    for clause in clauses {
      let clause_body = match clause {
        HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
      };
      if !outer_gen && !outer_async_gen && self.own_level_gen_call(body, clause_body, false) {
        return false;
      }
      if outer_gen && !outer_async_gen && self.own_level_gen_call(body, clause_body, true) {
        return false;
      }
    }
    true
  }

  /// Builds the evidence object for an inline handle: the outer
  /// spread plus the `fn` clauses only (the `ctl` clauses dispatch
  /// inline in the loop).
  #[allow(
    clippy::too_many_lines,
    reason = "one grouping pass, like handlers_object"
  )]
  pub fn inline_handlers_object(
    &mut self,
    span: Span,
    clauses: &[HandlerClause],
    clause_effects: &[(String, String)],
    ctl_effects: &[(String, String)],
    body: &Body,
    map: &BodySourceMap,
  ) -> Expression<'a> {
    let mut properties = ArenaVec::new_in(&self.builder);
    if let Some(evidence) = &self.evidence {
      let spread = self.ident_expr(span, evidence);
      properties.push(ObjectPropertyKind::SpreadProperty(SpreadElement::boxed(
        span,
        spread,
        &self.builder,
      )));
    }
    let mut groups: Vec<(String, Vec<(String, Expression<'a>)>)> = Vec::new();
    let mut effects = clause_effects.iter();
    for clause in clauses {
      let HandlerClause::Operation {
        name,
        params,
        body: clause_body,
      } = clause
      else {
        continue;
      };
      let Some((effect, _)) = effects.next() else {
        continue;
      };
      if ctl_effects
        .iter()
        .any(|(ctl_effect, ctl_op)| ctl_effect == effect && ctl_op == name)
      {
        continue;
      }
      let arrow = self.lower_clause_arrow(
        body,
        map,
        span,
        params,
        *clause_body,
        false,
        false,
        false,
        false,
        false,
      );
      let group_index = groups
        .iter()
        .position(|(seen, _)| seen == effect)
        .unwrap_or_else(|| {
          groups.push((effect.clone(), Vec::new()));
          groups.len() - 1
        });
      groups[group_index].1.push((name.clone(), arrow));
    }
    for (effect, operations) in groups {
      let mut op_properties = ArenaVec::new_in(&self.builder);
      for (operation, arrow) in operations {
        op_properties.push(self.field_property(span, &operation, arrow));
      }
      let object = Expression::new_object_expression(span, op_properties, &self.builder);
      properties.push(self.field_property(span, &effect, object));
    }
    Expression::new_object_expression(span, properties, &self.builder)
  }

  /// Lowers one clause body (operation or `return`) inline: binds
  /// its parameters from `sources` (one expression per parameter),
  /// applies the entry copies, then lowers the body with its tail
  /// going to `out_var`. The caller has pushed the inline loop
  /// context; the enclosing evidence must be in scope.
  #[allow(
    clippy::too_many_arguments,
    reason = "the clause parts bundled like the other lowering helpers"
  )]
  pub fn lower_inline_clause(
    &mut self,
    span: Span,
    params: &[Param],
    clause_body: ExprId,
    sources: Vec<Expression<'a>>,
    out_var: &str,
    with_resume: bool,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    self.push_scope();
    let block_statements: &[HirStatement] = match body.expr(clause_body) {
      Expr::Block { statements, .. } => statements,
      _ => &[],
    };
    let (_formal, _skip, _destructured) =
      self.bind_and_formal_params(params, &[], span, body, block_statements, None, &[], true);
    let mut sources = sources.into_iter();
    for param in params {
      let js = self.lookup(&param.name);
      let kind = if param.mutable {
        VariableDeclarationKind::Let
      } else {
        VariableDeclarationKind::Const
      };
      let source = sources.next().unwrap_or_else(|| self.undefined_expr(span));
      sink.push(self.variable_statement(span, kind, &js, Some(source)));
    }
    let entry_copies = self.param_entry_copies(
      span,
      body,
      params,
      None,
      Some(clause_body),
      &BTreeSet::new(),
    );
    sink.extend(entry_copies);
    let saved_tail = if with_resume {
      let tail = self.collect_tail_resume_calls(body, clause_body, true);
      std::mem::replace(&mut self.tail_resume_calls, tail)
    } else {
      std::mem::take(&mut self.tail_resume_calls)
    };
    let saved_async_resume = self.async_resume.take();
    let saved_gen_resume = self.gen_resume.take();
    if matches!(body.expr(clause_body), Expr::Block { .. }) {
      self.push_inline_scope();
      self.emit_block_contents(body, map, clause_body, sink, ValueTarget::assign(out_var));
      self.pop_scope();
    } else if self.is_never_statement_expr(body, clause_body) {
      self.lower_expr_statement_into(clause_body, body, map, sink);
    } else {
      self.emit_value_to(clause_body, ValueTarget::assign(out_var), body, map, sink);
    }
    self.tail_resume_calls = saved_tail;
    self.async_resume = saved_async_resume;
    self.gen_resume = saved_gen_resume;
    self.pop_scope();
  }

  /// The exit resolution after an inline loop whose exit
  /// temporaries are `kind_var`/`target_var`/`value_var`: a
  /// `return` exits (plainly, or branded in a synthetic region), a
  /// loop target above the enclosing barrier breaks/continues
  /// plainly, anything else propagates to the enclosing inline
  /// loop (or branded, in a synthetic region).
  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one branch per exit kind in one pass, like emit_handle_exit_checks"
  )]
  pub fn emit_inline_exit_resolution(
    &mut self,
    span: Span,
    kind_var: &str,
    target_var: &str,
    value_var: &str,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let kind_is = |emitter: &Self, kind: &str| {
      Expression::new_binary_expression(
        span,
        emitter.ident_expr(span, kind_var),
        BinaryOperator::StrictEquality,
        Expression::new_string_literal(span, emitter.alloc(kind), None, &emitter.builder),
        &emitter.builder,
      )
    };
    let defined = |emitter: &Self| {
      Expression::new_binary_expression(
        span,
        emitter.ident_expr(span, kind_var),
        BinaryOperator::Inequality,
        emitter.undefined_expr(span),
        &emitter.builder,
      )
    };
    // `return` (absent at module top level, where it cannot parse).
    if self.exit_region.synthetic || self.exit_region.fn_target != 0 {
      let mut block = Vec::new();
      if self.exit_region.synthetic {
        block.push(Statement::new_return_statement(
          span,
          Some(self.inline_exit_object(
            span,
            self.ident_expr(span, kind_var),
            self.ident_expr(span, target_var),
            self.ident_expr(span, value_var),
          )),
          &self.builder,
        ));
      } else {
        self.emit_return_into(
          span,
          Some(self.ident_expr(span, value_var)),
          body,
          map,
          &mut block,
        );
      }
      sink.push(Statement::new_if_statement(
        span,
        kind_is(self, "return"),
        self.block_statement(span, block),
        None,
        &self.builder,
      ));
    }
    // Loop targets above the innermost barrier.
    let serial = self.exit_region.serial;
    let mut loops: Vec<u32> = Vec::new();
    for loop_ in self.exit_loops.iter().rev() {
      if loop_.serial == INLINE_BARRIER_SERIAL {
        break;
      }
      if loop_.serial == serial {
        loops.push(loop_.id);
      }
    }
    for target in loops {
      for kind in ["break", "continue"] {
        let target_is = Expression::new_binary_expression(
          span,
          self.ident_expr(span, target_var),
          BinaryOperator::StrictEquality,
          Expression::new_numeric_literal(span, target.into(), None, &self.builder),
          &self.builder,
        );
        let test = Expression::new_logical_expression(
          span,
          kind_is(self, kind),
          LogicalOperator::And,
          target_is,
          &self.builder,
        );
        let action = if kind == "break" {
          Statement::new_break_statement(span, None, &self.builder)
        } else {
          Statement::new_continue_statement(span, None, &self.builder)
        };
        sink.push(Statement::new_if_statement(
          span,
          test,
          self.block_statement(span, vec![action]),
          None,
          &self.builder,
        ));
      }
    }
    // Propagation.
    if let Some(outer) = self.inline_ctl.last().cloned() {
      sink.push(Statement::new_if_statement(
        span,
        defined(self),
        self.block_statement(span, vec![
          self.assign_to(span, &outer.exit_kind_var, self.ident_expr(span, kind_var)),
          self.assign_to(
            span,
            &outer.exit_target_var,
            self.ident_expr(span, target_var),
          ),
          self.assign_to(
            span,
            &outer.exit_value_var,
            self.ident_expr(span, value_var),
          ),
          self.inline_label_statement(span, "break", &outer.label),
        ]),
        None,
        &self.builder,
      ));
    } else if self.exit_region.synthetic {
      sink.push(Statement::new_if_statement(
        span,
        defined(self),
        self.block_statement(span, vec![Statement::new_return_statement(
          span,
          Some(self.inline_exit_object(
            span,
            self.ident_expr(span, kind_var),
            self.ident_expr(span, target_var),
            self.ident_expr(span, value_var),
          )),
          &self.builder,
        )]),
        None,
        &self.builder,
      ));
    }
  }

  fn inline_exit_object(
    &self,
    span: Span,
    kind: Expression<'a>,
    target: Expression<'a>,
    value: Expression<'a>,
  ) -> Expression<'a> {
    // The representation is the enclosing boundary's: this exit is
    // returned from that wrapper or clause to its driver.
    self.ctl_exit_object_rep(span, kind, target, value, self.exit_rep_is_std())
  }

  /// Whether a nested `handle` at simulated context (`in_gen`,
  /// `in_async_gen`) lowers non-inline, mirroring
  /// [`Self::handle_is_inline`] with the variant a wrapper or
  /// inline clause actually runs at (`Gen`/`AsyncGen`).
  fn nested_handle_is_noninline(
    &self,
    body: &Body,
    handle_id: ExprId,
    handled: ExprId,
    clauses: &[HandlerClause],
    in_gen: bool,
    in_async_gen: bool,
  ) -> bool {
    let clause_effects = self
      .handle_effects
      .get(&handle_id.0)
      .cloned()
      .unwrap_or_default();
    let ctl_effects = self
      .ctl_handle_effects
      .get(&handle_id.0)
      .cloned()
      .unwrap_or_default();
    if ctl_effects.is_empty() {
      return false;
    }
    let mut effects = clause_effects.iter();
    for clause in clauses {
      let HandlerClause::Operation {
        name,
        body: clause_body,
        ..
      } = clause
      else {
        continue;
      };
      let Some((effect, _)) = effects.next() else {
        continue;
      };
      if ctl_effects.iter().any(|(e, o)| e == effect && o == name)
        && self.classify_clause_resume(body, *clause_body) == ClauseResume::Other
      {
        return true;
      }
    }
    for clause in clauses {
      if let HandlerClause::Return {
        body: clause_body, ..
      } = clause
      {
        let mentioned = crate::effects::driver_need::first_resume_in_clause(
          body,
          *clause_body,
          &self.handle_effects,
          &self.ctl_handle_effects,
        )
        .is_some();
        if mentioned {
          return true;
        }
      }
    }
    let is_async = self.ctl_handle_is_async(body, handled, clauses);
    if is_async && in_gen && !in_async_gen {
      return true;
    }
    if self.single_handled_call(body, handled).is_none()
      && !is_async
      && self.own_level_gen_call(body, handled, true)
    {
      return true;
    }
    let awaits = is_async
      || clauses.iter().any(|clause| {
        let clause_body = match clause {
          HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
        };
        expr_contains_await(body, clause_body, 0)
      });
    if awaits && !in_async_gen && self.exit_region.fn_target != 0 {
      return true;
    }
    for clause in clauses {
      let clause_body = match clause {
        HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
      };
      if !in_gen && !in_async_gen && self.own_level_gen_call(body, clause_body, false) {
        return true;
      }
      if in_gen && !in_async_gen && self.own_level_gen_call(body, clause_body, true) {
        return true;
      }
    }
    false
  }

  /// Whether the handled expression or any clause of an inline
  /// handle contains a nested non-inline `handle`: an exit from
  /// that nested handle can then reach this loop's wrapper, so the
  /// loop's exits must be `CtlExit` instances (ADR-0016). Closures
  /// are boundaries whose exits never reach the loop, so they are
  /// not descended into.
  fn subtree_has_noninline_handle(
    &self,
    body: &Body,
    expr: ExprId,
    clauses: &[HandlerClause],
    outer_is_async: bool,
  ) -> bool {
    let ctx = (true, outer_is_async);
    if self.walk_noninline_expr(body, expr, ctx, 0) {
      return true;
    }
    clauses.iter().any(|clause| {
      let clause_body = match clause {
        HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
      };
      self.walk_noninline_expr(body, clause_body, ctx, 0)
    })
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, like the other analysis walks"
  )]
  fn walk_noninline_expr(&self, body: &Body, id: ExprId, ctx: (bool, bool), depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    let Some(expr) = body.exprs.get(id.index()).cloned() else {
      return false;
    };
    match expr {
      Expr::Handle {
        expr: handled,
        clauses,
      } => {
        if self.nested_handle_is_noninline(body, id, handled, &clauses, ctx.0, ctx.1) {
          return true;
        }
        let nested_ctx = (true, self.ctl_handle_is_async(body, handled, &clauses));
        if self.walk_noninline_expr(body, handled, nested_ctx, depth + 1) {
          return true;
        }
        clauses.iter().any(|clause| {
          let clause_body = match clause {
            HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
          };
          self.walk_noninline_expr(body, clause_body, nested_ctx, depth + 1)
        })
      },
      Expr::Block { statements, tail } =>
        statements
          .iter()
          .any(|stmt| self.walk_noninline_stmt(body, stmt, ctx, depth + 1))
          || tail.is_some_and(|tail| self.walk_noninline_expr(body, tail, ctx, depth + 1)),
      Expr::Call { callee, args, .. } =>
        self.walk_noninline_expr(body, callee, ctx, depth + 1)
          || args.iter().any(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              self.walk_noninline_expr(body, *value, ctx, depth + 1),
          }),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(c) => self.walk_noninline_expr(body, c, ctx, depth + 1),
          IfCondition::Let { value, .. } => self.walk_noninline_expr(body, value, ctx, depth + 1),
        };
        in_condition
          || self.walk_noninline_expr(body, then_branch, ctx, depth + 1)
          || else_branch.is_some_and(|e| self.walk_noninline_expr(body, e, ctx, depth + 1))
      },
      Expr::Match { subject, arms } =>
        self.walk_noninline_expr(body, subject, ctx, depth + 1)
          || arms.iter().any(|arm| {
            arm
              .guard
              .is_some_and(|guard| self.walk_noninline_expr(body, guard, ctx, depth + 1))
              || self.walk_noninline_expr(body, arm.body, ctx, depth + 1)
          }),
      Expr::Unsafe(inner) => self.walk_noninline_expr(body, inner, ctx, depth + 1),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        self.walk_noninline_expr(body, left, ctx, depth + 1)
          || self.walk_noninline_expr(body, right, ctx, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => self.walk_noninline_expr(body, arg, ctx, depth + 1),
      Expr::Return(value) =>
        value.is_some_and(|value| self.walk_noninline_expr(body, value, ctx, depth + 1)),
      Expr::Array(elements) | Expr::Tuple(elements) => elements
        .iter()
        .any(|e| self.walk_noninline_expr(body, *e, ctx, depth + 1)),
      Expr::Record { fields } => fields
        .iter()
        .any(|f| self.walk_noninline_expr(body, f.value(), ctx, depth + 1)),
      Expr::New { callee, args } =>
        self.walk_noninline_expr(body, callee, ctx, depth + 1)
          || args
            .iter()
            .any(|arg| self.walk_noninline_expr(body, *arg, ctx, depth + 1)),
      Expr::Index { object, index } =>
        self.walk_noninline_expr(body, object, ctx, depth + 1)
          || self.walk_noninline_expr(body, index, ctx, depth + 1),
      Expr::Member { object, .. } => self.walk_noninline_expr(body, object, ctx, depth + 1),
      Expr::Template { exprs, tag, .. } => tag
        .iter()
        .chain(exprs.iter())
        .any(|e| self.walk_noninline_expr(body, *e, ctx, depth + 1)),
      Expr::Range { start, end, .. } =>
        self.walk_noninline_expr(body, start, ctx, depth + 1)
          || self.walk_noninline_expr(body, end, ctx, depth + 1),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } =>
        matches!(tag, JsxTag::Component(c) if self.walk_noninline_expr(body, c, ctx, depth + 1))
          || attributes
            .iter()
            .any(|a| self.walk_noninline_expr(body, a.value(), ctx, depth + 1))
          || children
            .iter()
            .any(|e| self.walk_noninline_expr(body, *e, ctx, depth + 1)),
      Expr::Closure { .. }
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::ImportMeta
      | Expr::Unsupported { .. } => false,
    }
  }

  fn walk_noninline_stmt(
    &self,
    body: &Body,
    stmt: &HirStatement,
    ctx: (bool, bool),
    depth: usize,
  ) -> bool {
    match stmt {
      HirStatement::Let {
        init, else_block, ..
      } =>
        self.walk_noninline_expr(body, *init, ctx, depth + 1)
          || else_block.is_some_and(|e| self.walk_noninline_expr(body, e, ctx, depth + 1)),
      HirStatement::Assign { target, value, .. } =>
        self.walk_noninline_expr(body, *target, ctx, depth + 1)
          || self.walk_noninline_expr(body, *value, ctx, depth + 1),
      HirStatement::Expr(expr) => self.walk_noninline_expr(body, *expr, ctx, depth + 1),
      HirStatement::Return(value) =>
        value.is_some_and(|value| self.walk_noninline_expr(body, value, ctx, depth + 1)),
      HirStatement::For {
        iterable,
        body: loop_body,
        ..
      } => {
        let in_iterable = match iterable {
          togi_hir::ForIterable::Expr(e) => self.walk_noninline_expr(body, *e, ctx, depth + 1),
          togi_hir::ForIterable::Range { start, end, .. } =>
            self.walk_noninline_expr(body, *start, ctx, depth + 1)
              || self.walk_noninline_expr(body, *end, ctx, depth + 1),
        };
        in_iterable || self.walk_noninline_expr(body, *loop_body, ctx, depth + 1)
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(c) => self.walk_noninline_expr(body, *c, ctx, depth + 1),
          IfCondition::Let { value, .. } => self.walk_noninline_expr(body, *value, ctx, depth + 1),
        };
        in_condition || self.walk_noninline_expr(body, *loop_body, ctx, depth + 1)
      },
      HirStatement::LocalFn { .. }
      | HirStatement::Break
      | HirStatement::Continue
      | HirStatement::Unsupported { .. } => false,
    }
  }

  /// A simple `handle` lowered as an inline loop in the enclosing
  /// function (ADR-0016): see `lower_handle_ctl_to` for the driver
  /// form this replaces when every clause qualifies.
  #[allow(
    clippy::too_many_arguments,
    reason = "the handle parts bundled like the other lowering helpers"
  )]
  #[allow(
    clippy::too_many_lines,
    reason = "the inline loop: gen creation, dispatch, exits in one pass"
  )]
  pub fn lower_handle_inline_to(
    &mut self,
    parts: HandleParts<'_>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
    clause_effects: &[(String, String)],
    ctl_effects: &[(String, String)],
    return_clause: Option<&(Vec<Param>, ExprId)>,
  ) {
    let HandleParts {
      id,
      expr,
      clauses,
      target,
    } = parts;
    let span = span_of(map.expr_range(id));
    let outer_evidence = self.evidence.clone();
    let outer_gen = self.in_gen;
    let outer_async_gen = self.in_async_gen;
    let outer_variant = self.variant;
    let single = self.single_handled_call(body, expr);
    let handle_async = self.ctl_handle_is_async(body, expr, clauses);
    let (gen_is_async, loop_async) = match single {
      Some((_, _, mode)) => {
        let gen_async = mode == togi_types::ConcreteMode::AsyncGen;
        (gen_async, gen_async)
      },
      None => (handle_async, handle_async),
    };
    let _ = gen_is_async;
    // The wrapper's exit representation: `CtlExit` when this loop
    // is itself inside `std`-driven code or an exit can cross
    // between this loop and a nested `std` handle, else local.
    let wrapper_std = self.exit_rep_is_std()
      || self.subtree_has_noninline_handle(body, expr, clauses, handle_async);
    let object = self.inline_handlers_object(span, clauses, clause_effects, ctl_effects, body, map);
    let new_evidence = self.evidence_name_after(outer_evidence.as_deref());
    let gen_var = self.fresh_temp();
    let step_var = self.fresh_temp();
    let result_var = self.fresh_temp();
    let label = self.fresh_temp();
    let exit_kind_var = self.fresh_temp();
    let exit_target_var = self.fresh_temp();
    let exit_value_var = self.fresh_temp();
    let leave_var = self.fresh_temp();
    let op_var = self.fresh_temp();
    let done_var = self.fresh_temp();
    let mut block: Vec<Statement<'a>> = Vec::new();
    block.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &new_evidence,
      Some(object),
    ));
    // The generator and its first step.
    let barrier_target = self.exit_loops.last().map_or(u32::MAX, |loop_| loop_.id);
    {
      let saved_evidence = self.evidence.clone();
      self.evidence = Some(new_evidence.clone());
      self.push_scope();
      if let Some(scope) = self.scopes.last_mut() {
        scope.js_names.insert(new_evidence.clone());
      }
      let gen_expr = if let Some((call_id, _, _)) = single {
        let saved_suppress = self.suppress_delegate_call.replace(call_id);
        let lowered = self.lower_expr(body, map, call_id, &mut block);
        self.suppress_delegate_call = saved_suppress;
        lowered
      } else {
        let wrapper = self.ctl_wrapper_function(
          span,
          expr,
          body,
          map,
          &new_evidence,
          handle_async,
          wrapper_std,
        );
        self.call_expr(span, wrapper, Vec::new())
      };
      block.push(self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &gen_var,
        Some(gen_expr),
      ));
      self.pop_scope();
      self.evidence = saved_evidence;
    }
    let leave_at = block.len();
    block.push(self.declare_temp(span, &result_var));
    block.push(self.declare_temp(span, &exit_kind_var));
    block.push(self.declare_temp(span, &exit_target_var));
    block.push(self.declare_temp(span, &exit_value_var));
    block.push(self.variable_statement(
      span,
      VariableDeclarationKind::Let,
      &step_var,
      Some(self.ctl_next_call(span, &gen_var, None, loop_async)),
    ));
    // The loop body.
    let mut loop_body: Vec<Statement<'a>> = Vec::new();
    let mut done_stmts: Vec<Statement<'a>> = Vec::new();
    done_stmts.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &done_var,
      Some(self.member_expr(span, self.ident_expr(span, &step_var), "value")),
    ));
    let exit_payload_var = self.fresh_temp();
    done_stmts.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &exit_payload_var,
      Some(self.ctl_exit_payload_rep(span, &done_var, wrapper_std)),
    ));
    done_stmts.push(Statement::new_if_statement(
      span,
      self.ident_expr(span, &exit_payload_var),
      self.block_statement(span, vec![
        self.assign_to(
          span,
          &exit_kind_var,
          self.member_expr(span, self.ident_expr(span, &exit_payload_var), "kind"),
        ),
        self.assign_to(
          span,
          &exit_target_var,
          self.member_expr(span, self.ident_expr(span, &exit_payload_var), "target"),
        ),
        self.assign_to(
          span,
          &exit_value_var,
          self.member_expr(span, self.ident_expr(span, &exit_payload_var), "value"),
        ),
        self.inline_label_statement(span, "break", &label),
      ]),
      None,
      &self.builder,
    ));
    if let Some((params, clause_body)) = return_clause {
      let out_var = self.fresh_temp();
      done_stmts.push(self.declare_temp(span, &out_var));
      // A single handled call's result copy cannot wrap the
      // generator object created above (`transfer_copy` skips
      // raw generator calls); apply it to the driven result.
      let source = self.ident_expr(span, &done_var);
      let source = match single {
        Some((call_id, _, _)) =>
          self.result_copy(body, span_of(map.expr_range(call_id)), call_id, source),
        None => source,
      };
      let sources = vec![source];
      self.lower_inline_clause_in_loop(
        span,
        params,
        *clause_body,
        sources,
        &out_var,
        false,
        loop_async,
        handle_async,
        &gen_var,
        &step_var,
        &label,
        &exit_kind_var,
        &exit_target_var,
        &exit_value_var,
        &leave_var,
        barrier_target,
        body,
        map,
        &mut done_stmts,
      );
      done_stmts.push(self.assign_to(span, &result_var, self.ident_expr(span, &out_var)));
    } else {
      // See the return-clause arm: a single handled call's
      // result copy belongs on the driven result, not on the
      // generator object.
      let done_value = self.ident_expr(span, &done_var);
      let done_value = match single {
        Some((call_id, _, _)) =>
          self.result_copy(body, span_of(map.expr_range(call_id)), call_id, done_value),
        None => done_value,
      };
      done_stmts.push(self.assign_to(span, &result_var, done_value));
    }
    done_stmts.push(self.inline_label_statement(span, "break", &label));
    loop_body.push(Statement::new_if_statement(
      span,
      self.member_expr(span, self.ident_expr(span, &step_var), "done"),
      self.block_statement(span, done_stmts),
      None,
      &self.builder,
    ));
    loop_body.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &op_var,
      Some(self.member_expr(span, self.ident_expr(span, &step_var), "value")),
    ));
    // Dispatch chain over the ctl clauses, in clause order.
    let forward: Vec<Statement<'a>> = if outer_gen || outer_async_gen {
      let fed_var = self.fresh_temp();
      vec![
        self.variable_statement(
          span,
          VariableDeclarationKind::Const,
          &fed_var,
          Some(self.yield_expr(span, false, self.ident_expr(span, &op_var))),
        ),
        self.assign_to(
          span,
          &step_var,
          self.ctl_next_call(
            span,
            &gen_var,
            Some(self.ident_expr(span, &fed_var)),
            loop_async,
          ),
        ),
      ]
    } else {
      vec![self.ctl_unhandled_throw(span, &op_var)]
    };
    let mut chain_sink: Vec<Statement<'a>> = forward;
    // Build else-if chain from last clause to first.
    let mut ctl_clauses: Vec<(String, String, Vec<Param>, ExprId)> = Vec::new();
    let mut effects = clause_effects.iter();
    for clause in clauses {
      let HandlerClause::Operation {
        name,
        params,
        body: cb,
      } = clause
      else {
        continue;
      };
      let Some((effect, _)) = effects.next() else {
        continue;
      };
      if ctl_effects.iter().any(|(e, o)| e == effect && o == name) {
        ctl_clauses.push((effect.clone(), name.clone(), params.clone(), *cb));
      }
    }
    for (effect, op_name, params, clause_body) in ctl_clauses.iter().rev() {
      let test = Expression::new_logical_expression(
        span,
        Expression::new_binary_expression(
          span,
          self.member_expr(span, self.ident_expr(span, &op_var), "effect"),
          BinaryOperator::StrictEquality,
          Expression::new_string_literal(span, self.alloc(effect), None, &self.builder),
          &self.builder,
        ),
        LogicalOperator::And,
        Expression::new_binary_expression(
          span,
          self.member_expr(span, self.ident_expr(span, &op_var), "op"),
          BinaryOperator::StrictEquality,
          Expression::new_string_literal(span, self.alloc(op_name), None, &self.builder),
          &self.builder,
        ),
        &self.builder,
      );
      let out_var = self.fresh_temp();
      let mut branch: Vec<Statement<'a>> = Vec::new();
      branch.push(self.declare_temp(span, &out_var));
      let sources: Vec<Expression<'a>> = params
        .iter()
        .enumerate()
        .map(|(index, _)| {
          let args_expr = self.member_expr(span, self.ident_expr(span, &op_var), "args");
          Expression::new_computed_member_expression(
            span,
            args_expr,
            Expression::new_numeric_literal(
              span,
              f64::from(u32::try_from(index).unwrap_or(u32::MAX)),
              None,
              &self.builder,
            ),
            false,
            &self.builder,
          )
        })
        .collect();
      self.lower_inline_clause_in_loop(
        span,
        params,
        *clause_body,
        sources,
        &out_var,
        true,
        loop_async,
        handle_async,
        &gen_var,
        &step_var,
        &label,
        &exit_kind_var,
        &exit_target_var,
        &exit_value_var,
        &leave_var,
        barrier_target,
        body,
        map,
        &mut branch,
      );
      branch.push(self.assign_to(span, &result_var, self.ident_expr(span, &out_var)));
      branch.push(self.inline_label_statement(span, "break", &label));
      let if_stmt = Statement::new_if_statement(
        span,
        test,
        self.block_statement(span, branch),
        Some(self.else_statement(span, chain_sink)),
        &self.builder,
      );
      chain_sink = vec![if_stmt];
    }
    loop_body.extend(chain_sink);
    let loop_stmt = Statement::new_while_statement(
      span,
      Expression::new_boolean_literal(span, true, &self.builder),
      self.block_statement(span, loop_body),
      &self.builder,
    );
    block.push(Statement::new_labeled_statement(
      span,
      LabelIdentifier::new(span, self.ident(&label), &self.builder),
      loop_stmt,
      &self.builder,
    ));
    if self.used_leave_vars.remove(&leave_var) {
      block.insert(leave_at, self.declare_temp(span, &leave_var));
      let exits = Expression::new_binary_expression(
        span,
        self.ident_expr(span, &exit_kind_var),
        BinaryOperator::StrictEquality,
        self.undefined_expr(span),
        &self.builder,
      );
      let kind = Expression::new_string_literal(span, self.alloc("return"), None, &self.builder);
      let fn_target = Expression::new_numeric_literal(
        span,
        f64::from(self.exit_region.fn_target),
        None,
        &self.builder,
      );
      block.push(Statement::new_if_statement(
        span,
        Expression::new_logical_expression(
          span,
          self.ident_expr(span, &leave_var),
          LogicalOperator::And,
          exits,
          &self.builder,
        ),
        self.block_statement(span, vec![
          self.assign_to(span, &exit_kind_var, kind),
          self.assign_to(span, &exit_target_var, fn_target),
          self.assign_to(span, &exit_value_var, self.ident_expr(span, &result_var)),
        ]),
        None,
        &self.builder,
      ));
    }
    let mut resolution = Vec::new();
    self.emit_inline_exit_resolution(
      span,
      &exit_kind_var,
      &exit_target_var,
      &exit_value_var,
      body,
      map,
      &mut resolution,
    );
    block.push(Statement::new_if_statement(
      span,
      Expression::new_binary_expression(
        span,
        self.ident_expr(span, &exit_kind_var),
        BinaryOperator::Inequality,
        self.undefined_expr(span),
        &self.builder,
      ),
      self.block_statement(span, resolution),
      None,
      &self.builder,
    ));
    let _ = (outer_evidence, outer_variant);
    match target {
      ValueTarget::Assign(name) => {
        let name = name.clone();
        block.push(self.assign_to(span, &name, self.ident_expr(span, &result_var)));
      },
      ValueTarget::Return | ValueTarget::ReturnUnit => {
        self.emit_return_into(
          span,
          Some(self.ident_expr(span, &result_var)),
          body,
          map,
          &mut block,
        );
      },
      ValueTarget::Discard => {
        block.push(self.expr_statement(span, self.ident_expr(span, &result_var)));
      },
    }
    sink.push(self.block_statement(span, block));
  }

  /// Lowers a clause body inside the inline loop: pushes the
  /// loop context and the exit barrier, replays the driver
  /// clause's generator-mode flags, then lowers the body.
  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "the loop context parts bundled like the other lowering helpers"
  )]
  fn lower_inline_clause_in_loop(
    &mut self,
    span: Span,
    params: &[Param],
    clause_body: ExprId,
    sources: Vec<Expression<'a>>,
    out_var: &str,
    with_resume: bool,
    loop_async: bool,
    handle_async: bool,
    gen_var: &str,
    step_var: &str,
    label: &str,
    exit_kind_var: &str,
    exit_target_var: &str,
    exit_value_var: &str,
    leave_var: &str,
    barrier_target: u32,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let saved_gen = self.in_gen;
    let saved_async_gen = self.in_async_gen;
    let saved_variant = self.variant;
    let mode = if handle_async {
      togi_types::ConcreteMode::AsyncGen
    } else {
      togi_types::ConcreteMode::Gen
    };
    self.variant = mode;
    self.in_gen = mode.is_ctl();
    self.in_async_gen = mode == togi_types::ConcreteMode::AsyncGen;
    let _ = loop_async;
    self.inline_ctl.push(InlineCtlCtx {
      gen_var: gen_var.to_owned(),
      step_var: step_var.to_owned(),
      is_async: loop_async,
      label: label.to_owned(),
      exit_kind_var: exit_kind_var.to_owned(),
      exit_target_var: exit_target_var.to_owned(),
      exit_value_var: exit_value_var.to_owned(),
      leave_var: leave_var.to_owned(),
    });
    self.exit_loops.push(ExitLoop {
      id: barrier_target,
      serial: INLINE_BARRIER_SERIAL,
    });
    self.lower_inline_clause(
      span,
      params,
      clause_body,
      sources,
      out_var,
      with_resume,
      body,
      map,
      sink,
    );
    self.exit_loops.pop();
    self.inline_ctl.pop();
    self.in_gen = saved_gen;
    self.in_async_gen = saved_async_gen;
    self.variant = saved_variant;
  }
}
