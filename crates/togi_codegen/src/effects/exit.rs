use std::collections::BTreeSet;

use oxc_ast::ast::{BinaryOperator, Expression, LogicalOperator, Statement};
use oxc_span::{SPAN, Span};
use togi_hir::{Body, BodySourceMap, CallArg, Expr, ExprId, PatternId, Statement as HirStatement};

use crate::emitter::{Emitter, ExitLoop, ExitRegion};

/// The branded-key name of an exit completion (ADR-0016): a
/// `return`/`?`/`break`/`continue` that leaves a `ctl` wrapper or
/// clause as `{ [Symbol.for('togi.ctl.exit')]: { kind, target,
/// value } }`, returned (never thrown) by every driver layer until
/// the handle site in the target function or loop acts on it.
pub const EXIT_KEY: &str = "togi.ctl.exit";
/// The branded key of the tail-resume marker a clause returns
/// instead of recursing into `resume`: `{ [Symbol.for(
/// 'togi.ctl.resume')]: { value } }`.
pub const RESUME_KEY: &str = "togi.ctl.resume";
/// The `exit_loops` serial of an inline-`ctl`-loop barrier: a
/// `break`/`continue` whose innermost recorded loop is the barrier
/// targets a loop outside the clause being inlined, so it records
/// the exit in the inline loop's temporaries and breaks its label
/// instead (see `effects::inline_ctl`).
pub const INLINE_BARRIER_SERIAL: u32 = u32::MAX;

impl<'a> Emitter<'a> {
  pub const fn fresh_exit_id(&mut self) -> u32 {
    let id = self.exit_next;
    self.exit_next += 1;
    id
  }

  /// Enters a real function boundary for exit purposes: a fresh
  /// function target and region serial, loops cleared. Returns
  /// the saved region and loops for [`Self::restore_exit_region`].
  pub fn push_real_exit_region(&mut self) -> (ExitRegion, Vec<ExitLoop>) {
    let saved = (self.exit_region, std::mem::take(&mut self.exit_loops));
    let fn_target = self.fresh_exit_id();
    let serial = self.fresh_exit_id();
    self.exit_region = ExitRegion {
      fn_target,
      synthetic: false,
      serial,
    };
    saved
  }

  /// Enters a synthetic boundary (a `ctl` wrapper or handler
  /// clause): the enclosing function's target is inherited, a
  /// fresh serial separates this region's loops from outer ones,
  /// and the loop stack is preserved.
  pub const fn push_synthetic_exit_region(&mut self) -> ExitRegion {
    let saved = self.exit_region;
    let serial = self.fresh_exit_id();
    self.exit_region = ExitRegion {
      fn_target: saved.fn_target,
      synthetic: true,
      serial,
    };
    saved
  }

  pub fn restore_exit_region(&mut self, saved: (ExitRegion, Vec<ExitLoop>)) {
    self.exit_region = saved.0;
    self.exit_loops = saved.1;
  }

  /// `{ kind: 'return', target, value }` as a plain object
  /// expression (the payload under [`EXIT_KEY`]).
  fn exit_payload(
    &self,
    span: Span,
    kind: &str,
    target: u32,
    value: Option<Expression<'a>>,
  ) -> Expression<'a> {
    let value = value.unwrap_or_else(|| self.undefined_expr(span));
    self.make_object(span, vec![
      (
        "kind".to_owned(),
        Expression::new_string_literal(span, self.alloc(kind), None, &self.builder),
      ),
      (
        "target".to_owned(),
        Expression::new_numeric_literal(span, target.into(), None, &self.builder),
      ),
      ("value".to_owned(), value),
    ])
  }

  /// A branded exit completion object literal.
  pub fn ctl_exit_object(
    &self,
    span: Span,
    kind: &str,
    target: u32,
    value: Option<Expression<'a>>,
  ) -> Expression<'a> {
    self.ctl_branded_object(span, EXIT_KEY, self.exit_payload(span, kind, target, value))
  }

  /// A branded tail-resume marker object literal carrying the
  /// value to feed into the handled generator.
  pub fn ctl_resume_marker_object(&self, span: Span, value: Expression<'a>) -> Expression<'a> {
    let payload = self.make_object(span, vec![("value".to_owned(), value)]);
    self.ctl_branded_object(span, RESUME_KEY, payload)
  }

  /// `base[Symbol.for('togi.ctl.exit')]`: the exit payload of a
  /// branded completion, or `undefined` for any other value.
  pub fn ctl_exit_payload(&self, span: Span, base: Expression<'a>) -> Expression<'a> {
    self.ctl_branded_member(span, base, EXIT_KEY)
  }

  /// `base && base[Symbol.for('togi.ctl.exit')]`.
  pub fn ctl_exit_check(&self, span: Span, base_var: &str) -> Expression<'a> {
    Expression::new_logical_expression(
      span,
      self.ident_expr(span, base_var),
      LogicalOperator::And,
      self.ctl_exit_payload(span, self.ident_expr(span, base_var)),
      &self.builder,
    )
  }

  /// `base && base[Symbol.for('togi.ctl.resume')]`.
  pub fn ctl_resume_marker_check(&self, span: Span, base_var: &str) -> Expression<'a> {
    Expression::new_logical_expression(
      span,
      self.ident_expr(span, base_var),
      LogicalOperator::And,
      self.ctl_branded_member(span, self.ident_expr(span, base_var), RESUME_KEY),
      &self.builder,
    )
  }

  /// `base[Symbol.for('togi.ctl.resume')].value`.
  pub fn ctl_resume_marker_value(&self, span: Span, base_var: &str) -> Expression<'a> {
    let payload = self.ctl_branded_member(span, self.ident_expr(span, base_var), RESUME_KEY);
    self.member_expr(span, payload, "value")
  }

  /// A user `return`/`?` exit (ADR-0016): in a real function
  /// region a plain return through [`Self::emit_return_into`]
  /// (contract checks included); in a synthetic wrapper/clause
  /// region a branded completion returned from that wrapper or
  /// clause, which every driver layer passes on (skipping any
  /// `return` clause) to the handle site in the target function.
  pub fn emit_exit_return_into(
    &mut self,
    span: Span,
    argument: Option<Expression<'a>>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    if self.exit_region.synthetic {
      let target = self.exit_region.fn_target;
      sink.push(Statement::new_return_statement(
        span,
        Some(self.ctl_exit_object(span, "return", target, argument)),
        &self.builder,
      ));
    } else {
      self.emit_return_into(span, argument, body, map, sink);
    }
  }

  /// A user `break`/`continue` exit: a plain statement when the
  /// innermost loop belongs to this region, else a branded
  /// completion returned from the wrapper or clause.
  pub fn emit_exit_loop(&self, span: Span, kind: &str, sink: &mut Vec<Statement<'a>>) {
    let statement = |emitter: &Self| {
      if kind == "break" {
        Statement::new_break_statement(span, None, &emitter.builder)
      } else {
        Statement::new_continue_statement(span, None, &emitter.builder)
      }
    };
    if let Some(barrier) = self
      .exit_loops
      .last()
      .filter(|loop_| loop_.serial == INLINE_BARRIER_SERIAL)
      && let Some(ctx) = self.inline_ctl.last().cloned()
    {
      let barrier_id = barrier.id;
      sink.push(self.assign_to(
        span,
        &ctx.exit_kind_var,
        Expression::new_string_literal(span, self.alloc(kind), None, &self.builder),
      ));
      sink.push(self.assign_to(
        span,
        &ctx.exit_target_var,
        Expression::new_numeric_literal(span, f64::from(barrier_id), None, &self.builder),
      ));
      sink.push(Statement::new_break_statement(
        span,
        Some(oxc_ast::ast::LabelIdentifier::new(
          span,
          self.ident(&ctx.label),
          &self.builder,
        )),
        &self.builder,
      ));
      return;
    }
    match self.exit_loops.last() {
      Some(loop_) if loop_.serial == self.exit_region.serial => {
        // A plain `break` inside a `switch` match arm would break
        // the switch, not this loop: the innermost trap (if the
        // break is at the trap's loop depth) turns it into flag +
        // labeled break, and the match re-emits the break after
        // the switch (see `emit_match_switch`).
        if kind == "break"
          && let Some(trap) = self.match_break_traps.last()
          && self.exit_loops.len() == trap.loop_depth
        {
          let (flag, label) = (trap.flag.clone(), trap.label.clone());
          sink.push(self.assign_to(
            span,
            &flag,
            Expression::new_boolean_literal(span, true, &self.builder),
          ));
          sink.push(Statement::new_break_statement(
            span,
            Some(oxc_ast::ast::LabelIdentifier::new(
              span,
              self.ident(&label),
              &self.builder,
            )),
            &self.builder,
          ));
        } else {
          sink.push(statement(self));
        }
      },
      Some(loop_) => {
        let target = loop_.id;
        sink.push(Statement::new_return_statement(
          span,
          Some(self.ctl_exit_object(span, kind, target, None)),
          &self.builder,
        ));
      },
      None => sink.push(statement(self)),
    }
  }

  /// The handle-site exit resolution for a driven `ctl` handle
  /// whose result sits in `result_var` (ADR-0016): a branded
  /// completion naming a loop of this region breaks/continues
  /// plainly here, one naming this function returns plainly
  /// here (contract checks included), and any other completion
  /// is passed on unchanged — returned from the enclosing
  /// wrapper or clause so the next driver layer sees it. A
  /// non-completion result falls through to the caller's target
  /// handling untouched.
  #[allow(
    clippy::too_many_lines,
    reason = "one branch per exit kind in one pass"
  )]
  pub fn emit_handle_exit_checks(
    &mut self,
    span: Span,
    result_var: &str,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let exit_var = self.fresh_temp();
    sink.push(self.declare_temp(span, &exit_var));
    sink.push(self.assign_to(span, &exit_var, self.ctl_exit_check(span, result_var)));
    let serial = self.exit_region.serial;
    // A completion naming a loop below the innermost inline-loop
    // barrier names a loop outside the clause being inlined: hand
    // it to that loop's temporaries and break its label, so the
    // resolution after the loop carries it further (see
    // `effects::inline_ctl`).
    if let Some(ctx) = self.inline_ctl.last().cloned()
      && let Some(barrier_at) = self
        .exit_loops
        .iter()
        .rposition(|loop_| loop_.serial == INLINE_BARRIER_SERIAL)
    {
      let below: Vec<u32> = self.exit_loops[.. barrier_at]
        .iter()
        .rev()
        .filter(|loop_| loop_.serial == serial)
        .map(|loop_| loop_.id)
        .collect();
      for target in below {
        let is_target = Expression::new_binary_expression(
          span,
          self.member_expr(span, self.ident_expr(span, &exit_var), "target"),
          BinaryOperator::StrictEquality,
          Expression::new_numeric_literal(span, target.into(), None, &self.builder),
          &self.builder,
        );
        let test = Expression::new_logical_expression(
          span,
          self.ident_expr(span, &exit_var),
          LogicalOperator::And,
          is_target,
          &self.builder,
        );
        sink.push(Statement::new_if_statement(
          span,
          test,
          self.block_statement(span, vec![
            self.assign_to(
              span,
              &ctx.exit_kind_var,
              self.member_expr(span, self.ident_expr(span, &exit_var), "kind"),
            ),
            self.assign_to(
              span,
              &ctx.exit_target_var,
              self.member_expr(span, self.ident_expr(span, &exit_var), "target"),
            ),
            self.assign_to(
              span,
              &ctx.exit_value_var,
              self.member_expr(span, self.ident_expr(span, &exit_var), "value"),
            ),
            Statement::new_break_statement(
              span,
              Some(oxc_ast::ast::LabelIdentifier::new(
                span,
                self.ident(&ctx.label),
                &self.builder,
              )),
              &self.builder,
            ),
          ]),
          None,
          &self.builder,
        ));
      }
    }
    let loops: Vec<u32> = self
      .exit_loops
      .iter()
      .rev()
      .filter(|loop_| loop_.serial == serial)
      .map(|loop_| loop_.id)
      .collect();
    for target in loops {
      for kind in ["break", "continue"] {
        let is_target = Expression::new_binary_expression(
          span,
          self.member_expr(span, self.ident_expr(span, &exit_var), "target"),
          BinaryOperator::StrictEquality,
          Expression::new_numeric_literal(span, target.into(), None, &self.builder),
          &self.builder,
        );
        let is_kind = Expression::new_binary_expression(
          span,
          self.member_expr(span, self.ident_expr(span, &exit_var), "kind"),
          BinaryOperator::StrictEquality,
          Expression::new_string_literal(span, self.alloc(kind), None, &self.builder),
          &self.builder,
        );
        let test = Expression::new_logical_expression(
          span,
          self.ident_expr(span, &exit_var),
          LogicalOperator::And,
          Expression::new_logical_expression(
            span,
            is_target,
            LogicalOperator::And,
            is_kind,
            &self.builder,
          ),
          &self.builder,
        );
        let action = if kind == "break" {
          Statement::new_break_statement(SPAN, None, &self.builder)
        } else {
          Statement::new_continue_statement(SPAN, None, &self.builder)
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
    if self.exit_region.synthetic {
      sink.push(Statement::new_if_statement(
        span,
        self.ident_expr(span, &exit_var),
        self.block_statement(span, vec![Statement::new_return_statement(
          span,
          Some(self.ident_expr(span, result_var)),
          &self.builder,
        )]),
        None,
        &self.builder,
      ));
    } else if self.exit_region.fn_target == 0 {
      // Module top level: a plain `return` would not parse, and
      // a `return` exit has no enclosing function to act on
      // (rejected elsewhere); loop exits above are the only
      // actions available here.
    } else {
      let is_return = Expression::new_binary_expression(
        span,
        self.member_expr(span, self.ident_expr(span, &exit_var), "kind"),
        BinaryOperator::StrictEquality,
        Expression::new_string_literal(span, self.alloc("return"), None, &self.builder),
        &self.builder,
      );
      let test = Expression::new_logical_expression(
        span,
        self.ident_expr(span, &exit_var),
        LogicalOperator::And,
        is_return,
        &self.builder,
      );
      let mut block = Vec::new();
      self.emit_return_into(
        span,
        Some(self.member_expr(span, self.ident_expr(span, &exit_var), "value")),
        body,
        map,
        &mut block,
      );
      sink.push(Statement::new_if_statement(
        span,
        test,
        self.block_statement(span, block),
        None,
        &self.builder,
      ));
      // Any other completion here names a loop or function
      // outside this region, which cannot occur for a handle in
      // a real function; pass it on as this function's result
      // rather than assigning it as the handle value.
      sink.push(Statement::new_if_statement(
        span,
        self.ident_expr(span, &exit_var),
        self.block_statement(span, vec![Statement::new_return_statement(
          span,
          Some(self.ident_expr(span, result_var)),
          &self.builder,
        )]),
        None,
        &self.builder,
      ));
    }
  }

  /// Whether `pattern` binds `resume` (conservatively, a bare
  /// `resume` identifier pattern counts): a shadowed `resume`
  /// disables tail-resume detection for the clause.
  fn pattern_binds_resume(body: &Body, pattern: PatternId) -> bool {
    let mut binds = Vec::new();
    let classified = std::collections::BTreeMap::new();
    crate::patterns::pattern_binds(body, pattern, &classified, &mut binds, 0);
    binds.iter().any(|(name, _)| name == "resume")
  }

  /// Collects the expression ids of `resume(…)` calls in tail position
  /// of a `ctl` clause body (the block tail, `if`/`match` branch
  /// tails, `unsafe`, and the value of any `return` at the
  /// clause's own level): the driver loop feeds those back
  /// itself instead of recursing (ADR-0016). Nested closures
  /// and nested handles are boundaries. No calls are collected
  /// when the clause binds its own `resume`.
  pub fn collect_tail_resume_calls(
    &self,
    body: &Body,
    clause_body: ExprId,
    returned: bool,
  ) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    if self.clause_binds_at_own_level(body, clause_body, 0) {
      return out;
    }
    Self::collect_tail_positions(body, clause_body, &mut out, 0);
    if returned {
      self.collect_return_values(body, clause_body, &mut out, 0);
    }
    out
  }

  pub(crate) fn clause_binds_at_own_level(&self, body: &Body, id: ExprId, depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return false;
    };
    match expr {
      Expr::Block { statements, tail } =>
        statements
          .iter()
          .any(|stmt| self.stmt_binds_resume(body, stmt, depth + 1))
          || tail.is_some_and(|tail| self.clause_binds_at_own_level(body, tail, depth + 1)),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          togi_hir::IfCondition::Expr(id) => self.clause_binds_at_own_level(body, *id, depth + 1),
          togi_hir::IfCondition::Let { pattern, value } =>
            Self::pattern_binds_resume(body, *pattern)
              || self.clause_binds_at_own_level(body, *value, depth + 1),
        };
        in_condition
          || self.clause_binds_at_own_level(body, *then_branch, depth + 1)
          || else_branch.is_some_and(|id| self.clause_binds_at_own_level(body, id, depth + 1))
      },
      Expr::Match { subject, arms } =>
        self.clause_binds_at_own_level(body, *subject, depth + 1)
          || arms.iter().any(|arm| {
            Self::pattern_binds_resume(body, arm.pattern)
              || arm
                .guard
                .is_some_and(|guard| self.clause_binds_at_own_level(body, guard, depth + 1))
              || self.clause_binds_at_own_level(body, arm.body, depth + 1)
          }),
      Expr::Unsafe(inner) => self.clause_binds_at_own_level(body, *inner, depth + 1),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        self.clause_binds_at_own_level(body, *left, depth + 1)
          || self.clause_binds_at_own_level(body, *right, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => self.clause_binds_at_own_level(body, *arg, depth + 1),
      Expr::Return(value) =>
        value.is_some_and(|value| self.clause_binds_at_own_level(body, value, depth + 1)),
      Expr::Array(elements) | Expr::Tuple(elements) => elements
        .iter()
        .any(|e| self.clause_binds_at_own_level(body, *e, depth + 1)),
      Expr::Record { fields } => fields
        .iter()
        .any(|f| self.clause_binds_at_own_level(body, f.value(), depth + 1)),
      Expr::Call { callee, args, .. } =>
        self.clause_binds_at_own_level(body, *callee, depth + 1)
          || args.iter().any(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              self.clause_binds_at_own_level(body, *value, depth + 1),
          }),
      Expr::New { callee, args } =>
        self.clause_binds_at_own_level(body, *callee, depth + 1)
          || args
            .iter()
            .any(|arg| self.clause_binds_at_own_level(body, *arg, depth + 1)),
      Expr::Index { object, index } =>
        self.clause_binds_at_own_level(body, *object, depth + 1)
          || self.clause_binds_at_own_level(body, *index, depth + 1),
      Expr::Member { object, .. } => self.clause_binds_at_own_level(body, *object, depth + 1),
      Expr::Template { exprs, .. } => exprs
        .iter()
        .any(|e| self.clause_binds_at_own_level(body, *e, depth + 1)),
      Expr::Range { start, end, .. } =>
        self.clause_binds_at_own_level(body, *start, depth + 1)
          || self.clause_binds_at_own_level(body, *end, depth + 1),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } =>
        matches!(tag, togi_hir::JsxTag::Component(component) if self.clause_binds_at_own_level(body, *component, depth + 1))
          || attributes
            .iter()
            .any(|a| self.clause_binds_at_own_level(body, a.value(), depth + 1))
          || children
            .iter()
            .any(|e| self.clause_binds_at_own_level(body, *e, depth + 1)),
      Expr::Closure { .. }
      | Expr::Handle { .. }
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => false,
    }
  }

  fn stmt_binds_resume(&self, body: &Body, stmt: &HirStatement, depth: usize) -> bool {
    match stmt {
      HirStatement::Let {
        pattern,
        init,
        else_block,
        ..
      } =>
        Self::pattern_binds_resume(body, *pattern)
          || self.clause_binds_at_own_level(body, *init, depth + 1)
          || else_block.is_some_and(|id| self.clause_binds_at_own_level(body, id, depth + 1)),
      HirStatement::Assign { target, value, .. } =>
        self.clause_binds_at_own_level(body, *target, depth + 1)
          || self.clause_binds_at_own_level(body, *value, depth + 1),
      HirStatement::Expr(expr) => self.clause_binds_at_own_level(body, *expr, depth + 1),
      HirStatement::Return(value) =>
        value.is_some_and(|value| self.clause_binds_at_own_level(body, value, depth + 1)),
      HirStatement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        let in_iterable = match iterable {
          togi_hir::ForIterable::Expr(id) => self.clause_binds_at_own_level(body, *id, depth + 1),
          togi_hir::ForIterable::Range { start, end, .. } =>
            self.clause_binds_at_own_level(body, *start, depth + 1)
              || self.clause_binds_at_own_level(body, *end, depth + 1),
        };
        Self::pattern_binds_resume(body, *pattern)
          || in_iterable
          || self.clause_binds_at_own_level(body, *loop_body, depth + 1)
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let in_condition = match condition {
          togi_hir::IfCondition::Expr(id) => self.clause_binds_at_own_level(body, *id, depth + 1),
          togi_hir::IfCondition::Let { pattern, value } =>
            Self::pattern_binds_resume(body, *pattern)
              || self.clause_binds_at_own_level(body, *value, depth + 1),
        };
        in_condition || self.clause_binds_at_own_level(body, *loop_body, depth + 1)
      },
      HirStatement::LocalFn { .. }
      | HirStatement::Break
      | HirStatement::Continue
      | HirStatement::Unsupported { .. } => false,
    }
  }

  pub(crate) fn is_resume_call(body: &Body, id: ExprId) -> bool {
    match body.exprs.get(id.index()) {
      Some(Expr::Call { callee, args, .. }) =>
        matches!(body.exprs.get(callee.index()), Some(Expr::Name(name)) if name == "resume")
          && args.iter().all(|arg| matches!(arg, CallArg::Positional(_)))
          && args.len() <= 1,
      _ => false,
    }
  }

  /// Resume calls reachable in tail position from `id`.
  fn collect_tail_positions(body: &Body, id: ExprId, out: &mut BTreeSet<u32>, depth: usize) {
    if depth > 512 {
      return;
    }
    if Self::is_resume_call(body, id) {
      out.insert(id.0);
      return;
    }
    match body.exprs.get(id.index()) {
      Some(Expr::Block {
        tail: Some(tail), ..
      }) => {
        Self::collect_tail_positions(body, *tail, out, depth + 1);
      },
      Some(Expr::If {
        then_branch,
        else_branch,
        ..
      }) => {
        Self::collect_tail_positions(body, *then_branch, out, depth + 1);
        if let Some(else_branch) = else_branch {
          Self::collect_tail_positions(body, *else_branch, out, depth + 1);
        }
      },
      Some(Expr::Match { arms, .. }) =>
        for arm in arms.clone() {
          Self::collect_tail_positions(body, arm.body, out, depth + 1);
        },
      Some(Expr::Unsafe(inner)) => {
        let inner = *inner;
        Self::collect_tail_positions(body, inner, out, depth + 1);
      },
      _ => {},
    }
  }

  /// Resume calls in the value of any own-level `return` (a
  /// `return resume(…)` in an inline clause needs no driver: see
  /// `emit_inline_return_resume`).
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, like the other analysis walks"
  )]
  fn collect_return_values(&self, body: &Body, id: ExprId, out: &mut BTreeSet<u32>, depth: usize) {
    if depth > 512 {
      return;
    }
    let Some(expr) = body.exprs.get(id.index()).cloned() else {
      return;
    };
    match expr {
      Expr::Return(value) =>
        if let Some(value) = value {
          Self::collect_tail_positions(body, value, out, depth + 1);
          self.collect_return_values(body, value, out, depth + 1);
        },
      Expr::Block { statements, tail } => {
        for stmt in &statements {
          self.collect_return_in_stmt(body, stmt, out, depth + 1);
        }
        if let Some(tail) = tail {
          self.collect_return_values(body, tail, out, depth + 1);
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        match condition {
          togi_hir::IfCondition::Expr(c) => {
            self.collect_return_values(body, c, out, depth + 1);
          },
          togi_hir::IfCondition::Let { value, .. } => {
            self.collect_return_values(body, value, out, depth + 1);
          },
        }
        self.collect_return_values(body, then_branch, out, depth + 1);
        if let Some(else_branch) = else_branch {
          self.collect_return_values(body, else_branch, out, depth + 1);
        }
      },
      Expr::Match { subject, arms } => {
        self.collect_return_values(body, subject, out, depth + 1);
        for arm in &arms {
          if let Some(guard) = arm.guard {
            self.collect_return_values(body, guard, out, depth + 1);
          }
          self.collect_return_values(body, arm.body, out, depth + 1);
        }
      },
      Expr::Unsafe(inner) => self.collect_return_values(body, inner, out, depth + 1),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.collect_return_values(body, left, out, depth + 1);
        self.collect_return_values(body, right, out, depth + 1);
      },
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => self.collect_return_values(body, arg, out, depth + 1),
      Expr::Array(elements) | Expr::Tuple(elements) =>
        for e in &elements {
          self.collect_return_values(body, *e, out, depth + 1);
        },
      Expr::Record { fields } =>
        for f in &fields {
          self.collect_return_values(body, f.value(), out, depth + 1);
        },
      Expr::Call { callee, args, .. } => {
        self.collect_return_values(body, callee, out, depth + 1);
        for arg in args {
          match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } => {
              self.collect_return_values(body, value, out, depth + 1);
            },
          }
        }
      },
      Expr::New { callee, args } => {
        self.collect_return_values(body, callee, out, depth + 1);
        for arg in args {
          self.collect_return_values(body, arg, out, depth + 1);
        }
      },
      Expr::Index { object, index } => {
        self.collect_return_values(body, object, out, depth + 1);
        self.collect_return_values(body, index, out, depth + 1);
      },
      Expr::Member { object, .. } => self.collect_return_values(body, object, out, depth + 1),
      Expr::Template { exprs, .. } =>
        for e in &exprs {
          self.collect_return_values(body, *e, out, depth + 1);
        },
      Expr::Range { start, end, .. } => {
        self.collect_return_values(body, start, out, depth + 1);
        self.collect_return_values(body, end, out, depth + 1);
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(component) = tag {
          self.collect_return_values(body, component, out, depth + 1);
        }
        for a in &attributes {
          self.collect_return_values(body, a.value(), out, depth + 1);
        }
        for c in &children {
          self.collect_return_values(body, *c, out, depth + 1);
        }
      },
      Expr::Closure { .. }
      | Expr::Handle { .. }
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => {},
    }
  }

  fn collect_return_in_stmt(
    &self,
    body: &Body,
    stmt: &HirStatement,
    out: &mut BTreeSet<u32>,
    depth: usize,
  ) {
    match stmt {
      HirStatement::Let {
        init, else_block, ..
      } => {
        self.collect_return_values(body, *init, out, depth + 1);
        if let Some(id) = else_block {
          self.collect_return_values(body, *id, out, depth + 1);
        }
      },
      HirStatement::Assign { target, value, .. } => {
        self.collect_return_values(body, *target, out, depth + 1);
        self.collect_return_values(body, *value, out, depth + 1);
      },
      HirStatement::Expr(expr) => self.collect_return_values(body, *expr, out, depth + 1),
      HirStatement::Return(value) =>
        if let Some(value) = value {
          Self::collect_tail_positions(body, *value, out, depth + 1);
          self.collect_return_values(body, *value, out, depth + 1);
        },
      HirStatement::For {
        iterable,
        body: loop_body,
        ..
      } => {
        match iterable {
          togi_hir::ForIterable::Expr(id) => {
            self.collect_return_values(body, *id, out, depth + 1);
          },
          togi_hir::ForIterable::Range { start, end, .. } => {
            self.collect_return_values(body, *start, out, depth + 1);
            self.collect_return_values(body, *end, out, depth + 1);
          },
        }
        self.collect_return_values(body, *loop_body, out, depth + 1);
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        match condition {
          togi_hir::IfCondition::Expr(id) => {
            self.collect_return_values(body, *id, out, depth + 1);
          },
          togi_hir::IfCondition::Let { value, .. } => {
            self.collect_return_values(body, *value, out, depth + 1);
          },
        }
        self.collect_return_values(body, *loop_body, out, depth + 1);
      },
      HirStatement::LocalFn { .. }
      | HirStatement::Break
      | HirStatement::Continue
      | HirStatement::Unsupported { .. } => {},
    }
  }
}
