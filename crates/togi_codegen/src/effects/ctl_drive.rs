use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  ArrowFunctionBody,
  BindingPattern,
  Declaration,
  Expression,
  FunctionType,
  LogicalOperator,
  ObjectPropertyKind,
  PropertyKey,
  Statement,
  UnaryOperator,
  VariableDeclarationKind,
};
use oxc_span::{SPAN, Span};
use togi_hir::{Body, BodySourceMap, ExprId, NeverKind};

use crate::emitter::Emitter;

impl<'a> Emitter<'a> {
  /// `$evidence[req.effect][req.op]`: the handler for a request.
  pub fn ctl_handler_lookup(&self, span: Span, evidence: &str, req: &str) -> Expression<'a> {
    let by_effect = Expression::new_computed_member_expression(
      span,
      self.ident_expr(span, evidence),
      self.member_expr(span, self.ident_expr(span, req), "effect"),
      false,
      &self.builder,
    );
    Expression::new_computed_member_expression(
      span,
      by_effect,
      self.member_expr(span, self.ident_expr(span, req), "op"),
      false,
      &self.builder,
    )
  }

  /// `handler(...req.args, resume)`.
  pub fn ctl_handler_call(
    &self,
    span: Span,
    handler: &str,
    req: &str,
    resume: &str,
  ) -> Expression<'a> {
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::new_spread_element(
      span,
      self.member_expr(span, self.ident_expr(span, req), "args"),
      &self.builder,
    ));
    arguments.push(Argument::from(self.ident_expr(span, resume)));
    Expression::new_call_expression(
      span,
      self.ident_expr(span, handler),
      None,
      arguments,
      false,
      &self.builder,
    )
  }

  /// `$handled.includes(req.effect)`: `$handled` is the helper's
  /// array parameter of handled effect names.
  pub fn ctl_handled_check(&self, span: Span, handled_var: &str, req: &str) -> Expression<'a> {
    self.call_expr(
      span,
      self.member_expr(span, self.ident_expr(span, handled_var), "includes"),
      vec![self.member_expr(span, self.ident_expr(span, req), "effect")],
    )
  }

  /// Applies the optional `return` clause to `value` in a plain
  /// (non-generator) helper, driving its generator by hand like an
  /// operation clause: `$onReturn ? <manual drive of
  /// $onReturn(value)> : value`, the outcome landing in `out_var`
  /// (the helper's `$onReturn` parameter is `null` when the handle
  /// has no `return` clause). A branded exit the clause returns
  /// becomes `out_var` unchanged, for the handle site to resolve.
  #[allow(
    clippy::too_many_arguments,
    reason = "the trampoline temporaries bundled like the other lowering helpers"
  )]
  pub fn ctl_apply_return_manual(
    &mut self,
    span: Span,
    ret_var: &str,
    value_var: &str,
    out_var: &str,
    evidence: &str,
    handled_var: &str,
    is_async: bool,
  ) -> Vec<Statement<'a>> {
    let call = self.call_expr(span, self.ident_expr(span, ret_var), vec![
      self.ident_expr(span, value_var),
    ]);
    let manual = self.ctl_manual_clause_drive(span, call, out_var, evidence, handled_var, is_async);
    vec![Statement::new_if_statement(
      span,
      self.ident_expr(span, ret_var),
      self.block_statement(span, manual),
      Some(self.else_statement(span, vec![self.assign_to(
        span,
        out_var,
        self.ident_expr(span, value_var),
      )])),
      &self.builder,
    )]
  }

  fn ctl_bool(&self, span: Span, value: bool) -> Expression<'a> {
    Expression::new_boolean_literal(span, value, &self.builder)
  }

  /// `Symbol.for(key)`: the global-registry brand for a `ctl`
  /// protocol object. The registry is required because a branded
  /// object crosses modules through `yield*` delegation, so a
  /// per-module `Symbol()` would not compare equal at the receiver.
  fn ctl_symbol_for(&self, span: Span, key: &str) -> Expression<'a> {
    let callee = self.member_expr(span, self.ident_expr(span, "Symbol"), "for");
    self.call_expr(span, callee, vec![Expression::new_string_literal(
      span,
      self.alloc(key),
      None,
      &self.builder,
    )])
  }

  /// `base[Symbol.for(key)]` as a computed member expression.
  pub fn ctl_branded_member(&self, span: Span, base: Expression<'a>, key: &str) -> Expression<'a> {
    Expression::new_computed_member_expression(
      span,
      base,
      self.ctl_symbol_for(span, key),
      false,
      &self.builder,
    )
  }

  /// `{ [Symbol.for(key)]: value }`: a `ctl` protocol object
  /// branded so user objects with colliding string keys can never
  /// be mistaken for it.
  pub fn ctl_branded_object(&self, span: Span, key: &str, value: Expression<'a>) -> Expression<'a> {
    let mut properties = ArenaVec::new_in(&self.builder);
    let property_key = PropertyKey::from(self.ctl_symbol_for(span, key));
    properties.push(ObjectPropertyKind::ObjectProperty(
      oxc_ast::ast::ObjectProperty::boxed(span, property_key, value, false, &self.builder),
    ));
    Expression::new_object_expression(span, properties, &self.builder)
  }

  /// `{ [Symbol.for('togi.ctl.forward')]: value }`: the thrown
  /// forward carrying an unhandled request (or a marker step) to
  /// the enclosing handle.
  pub fn ctl_forward_object(&self, span: Span, value: Expression<'a>) -> Expression<'a> {
    self.ctl_branded_object(span, "togi.ctl.forward", value)
  }

  /// `{ [Symbol.for('togi.ctl.asyncGen')]: value }`: the marker a
  /// sync generator yields instead of `yield*`-ing an
  /// `AsyncGenerator` result, for the async trampoline to drive.
  pub fn ctl_async_gen_object(&self, span: Span, value: Expression<'a>) -> Expression<'a> {
    self.ctl_branded_object(span, "togi.ctl.asyncGen", value)
  }

  /// `base[Symbol.for('togi.ctl.forward')]`: the forwarded payload
  /// of a branded forward throw.
  fn ctl_forward_value(&self, span: Span, base: Expression<'a>) -> Expression<'a> {
    self.ctl_branded_member(span, base, "togi.ctl.forward")
  }

  /// `$step.value && $step.value[Symbol.for('togi.ctl.asyncGen')]`:
  /// a sync generator delegated an `AsyncGenerator` result (a
  /// polymorphic callback instantiated with `Async + ctl`) yields
  /// this branded marker instead of `yield*`-ing it, for the async
  /// trampoline to drive on its behalf. Gated on the symbol only,
  /// so a user object with a colliding string key is never driven.
  fn ctl_async_gen_check(&self, span: Span, step_var: &str) -> Expression<'a> {
    let value = || self.member_expr(span, self.ident_expr(span, step_var), "value");
    Expression::new_logical_expression(
      span,
      value(),
      LogicalOperator::And,
      self.ctl_branded_member(span, value(), "togi.ctl.asyncGen"),
      &self.builder,
    )
  }

  /// `$step.value[Symbol.for('togi.ctl.asyncGen')]`: the inner
  /// async generator a marker step carries.
  fn ctl_async_gen_value(&self, span: Span, step_var: &str) -> Expression<'a> {
    let value = self.member_expr(span, self.ident_expr(span, step_var), "value");
    self.ctl_branded_member(span, value, "togi.ctl.asyncGen")
  }

  /// `function* (x) { return x }`: the identity generator
  /// `onReturn` for driving an inner async generator — the outer
  /// handle's `return` clause applies only to the outer
  /// generator's own result. A generator so every helper flavour
  /// drives `$onReturn` uniformly (manual drive in the plain
  /// helpers, `yield*` in the generator helpers).
  fn ctl_identity_arrow(&mut self, span: Span) -> Expression<'a> {
    let param = self.fresh_temp();
    let body = vec![Statement::new_return_statement(
      span,
      Some(self.ident_expr(span, &param)),
      &self.builder,
    )];
    Expression::new_function_expression(
      span,
      oxc_ast::ast::FunctionType::FunctionExpression,
      None,
      true,
      false,
      false,
      None,
      None,
      self.formal_params(std::slice::from_ref(&param), &[], span),
      None,
      Some(self.function_body_boxed(span, body)),
      &self.builder,
    )
  }

  /// Drives the inner async generator `inner` with the enclosing
  /// helper's `$handlers`/`$handled` (identity `onReturn`): the
  /// recursive helper call, `await`ed by the plain async helper
  /// and `yield*`-delegated by the generator helper, yielding the
  /// inner generator's final return value.
  fn ctl_drive_inner_async_gen(
    &mut self,
    span: Span,
    inner: Expression<'a>,
    evidence: &str,
    handled_var: &str,
    is_async: bool,
    outer_gen: bool,
  ) -> Expression<'a> {
    let helper = self.ctl_helper_name(is_async, outer_gen);
    let identity = self.ctl_identity_arrow(span);
    let call = self.call_expr(span, self.ident_expr(span, &helper), vec![
      inner,
      self.ident_expr(span, evidence),
      self.ident_expr(span, handled_var),
      identity,
    ]);
    if outer_gen {
      self.yield_expr(span, true, call)
    } else {
      self.ctl_maybe_await(span, call, is_async)
    }
  }

  /// The `if ($step.value[Symbol.for('togi.ctl.asyncGen')]) { … }` branch body for
  /// a marker step: drive the inner async generator with the same
  /// handlers and resume `$gen` (`gen_var`) with its result
  /// (`forward_on_marker`, for `$drive` in the generator helper:
  /// throw the marker as a forward for the enclosing handle's
  /// inline loop to drive instead).
  #[allow(
    clippy::too_many_arguments,
    reason = "the trampoline variables bundled like the other lowering helpers"
  )]
  fn ctl_marker_branch(
    &mut self,
    span: Span,
    gen_var: &str,
    step_var: &str,
    evidence: &str,
    handled_var: &str,
    is_async: bool,
    outer_gen: bool,
    forward_on_marker: bool,
  ) -> Vec<Statement<'a>> {
    if outer_gen && forward_on_marker {
      return vec![Statement::new_throw_statement(
        span,
        self.ctl_forward_object(
          span,
          self.member_expr(span, self.ident_expr(span, step_var), "value"),
        ),
        &self.builder,
      )];
    }
    let inner_var = self.fresh_temp();
    let inner = self.ctl_drive_inner_async_gen(
      span,
      self.ctl_async_gen_value(span, step_var),
      evidence,
      handled_var,
      is_async,
      outer_gen,
    );
    vec![
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &inner_var,
        Some(inner),
      ),
      self.assign_to(
        span,
        step_var,
        self.ctl_next_call(
          span,
          gen_var,
          Some(self.ident_expr(span, &inner_var)),
          is_async,
        ),
      ),
      Statement::new_continue_statement(SPAN, None, &self.builder),
    ]
  }

  fn ctl_not(&self, span: Span, value: Expression<'a>) -> Expression<'a> {
    Expression::new_unary_expression(span, UnaryOperator::LogicalNot, value, &self.builder)
  }

  /// The handled expression as a generator function value: its body
  /// runs with `evidence` in scope and yields `ctl` requests. An
  /// async trampoline's wrapper is an `async function*`, so a direct
  /// `.await` (or a `yield*` into an async generator) inside the
  /// handled expression is legal.
  pub fn ctl_wrapper_function(
    &mut self,
    span: Span,
    expr: ExprId,
    body: &Body,
    map: &BodySourceMap,
    evidence: &str,
    is_async: bool,
  ) -> Expression<'a> {
    let wrapper_temp = self.fresh_temp();
    let mut wrapper_body: Vec<Statement<'a>> = Vec::new();
    wrapper_body.push(self.declare_temp(span, &wrapper_temp));
    let saved_evidence = self.evidence.clone();
    let saved_async_resume = self.async_resume.take();
    let saved_gen_resume = self.gen_resume.take();
    let saved_tail_resume = std::mem::take(&mut self.tail_resume_calls);
    let saved_inline_ctl = std::mem::take(&mut self.inline_ctl);
    let saved_exit = self.push_synthetic_exit_region();
    let saved_gen = self.in_gen;
    let saved_async_gen = self.in_async_gen;
    self.evidence = Some(evidence.to_owned());
    self.in_gen = true;
    self.in_async_gen = is_async;
    self.push_scope();
    if let Some(scope) = self.scopes.last_mut() {
      scope.js_names.insert(evidence.to_owned());
    }
    self.assign_expr_to(expr, &wrapper_temp, body, map, &mut wrapper_body);
    self.pop_scope();
    self.async_resume = saved_async_resume;
    self.gen_resume = saved_gen_resume;
    self.tail_resume_calls = saved_tail_resume;
    self.inline_ctl = saved_inline_ctl;
    self.exit_region = saved_exit;
    self.in_gen = saved_gen;
    self.in_async_gen = saved_async_gen;
    self.evidence = saved_evidence;
    wrapper_body.push(Statement::new_return_statement(
      span,
      Some(self.ident_expr(span, &wrapper_temp)),
      &self.builder,
    ));
    Expression::new_function_expression(
      span,
      oxc_ast::ast::FunctionType::FunctionExpression,
      None,
      true,
      is_async,
      false,
      None,
      None,
      self.formal_params(&[], &[], span),
      None,
      Some(self.function_body_boxed(span, wrapper_body)),
      &self.builder,
    )
  }

  /// A `catch` clause converting a branded exit thrown through
  /// a handler into `assign_var`, optionally converting a
  /// branded forward into the unhandled-effect error (the plain
  /// helpers, which have no enclosing generator to forward to);
  /// anything else is rethrown.
  pub fn ctl_exit_catch(
    &mut self,
    span: Span,
    assign_var: &str,
    plain_unhandled: bool,
  ) -> oxc_allocator::ArenaBox<'a, oxc_ast::ast::CatchClause<'a>> {
    let error_var = self.fresh_temp();
    let bad_var = self.fresh_temp();
    let mut else_body: Vec<Statement<'a>> = Vec::new();
    if plain_unhandled {
      else_body.push(Statement::new_if_statement(
        span,
        Expression::new_logical_expression(
          span,
          self.ident_expr(span, &error_var),
          LogicalOperator::And,
          self.ctl_forward_value(span, self.ident_expr(span, &error_var)),
          &self.builder,
        ),
        self.block_statement(span, vec![
          self.variable_statement(
            span,
            VariableDeclarationKind::Const,
            &bad_var,
            Some(self.ctl_forward_value(span, self.ident_expr(span, &error_var))),
          ),
          self.ctl_unhandled_throw(span, &bad_var),
        ]),
        None,
        &self.builder,
      ));
    }
    else_body.push(Statement::new_throw_statement(
      span,
      self.ident_expr(span, &error_var),
      &self.builder,
    ));
    let catch_body: Vec<Statement<'a>> = vec![Statement::new_if_statement(
      span,
      self.ctl_exit_check(span, &error_var),
      self.block_statement(span, vec![self.assign_to(
        span,
        assign_var,
        self.ident_expr(span, &error_var),
      )]),
      Some(self.else_statement(span, else_body)),
      &self.builder,
    )];
    let catch_param = oxc_ast::ast::CatchParameter::new(
      span,
      BindingPattern::new_binding_identifier(span, self.ident(&error_var), &self.builder),
      None,
      &self.builder,
    );
    oxc_ast::ast::CatchClause::boxed(
      span,
      Some(catch_param),
      self.block_boxed(span, catch_body),
      &self.builder,
    )
  }

  /// Drives a handler clause generator by hand (the plain
  /// helpers, which cannot `yield*`): steps it to completion,
  /// driving any async-generator marker it yields with this
  /// handle's handlers, and throws the unhandled-effect error
  /// for any request it yields (a plain helper has no enclosing
  /// generator to delegate to). The clause call is
  /// `handler_call`; its final value lands in `out_var`.
  pub fn ctl_manual_clause_drive(
    &mut self,
    span: Span,
    handler_call: Expression<'a>,
    out_var: &str,
    evidence: &str,
    handled_var: &str,
    is_async: bool,
  ) -> Vec<Statement<'a>> {
    let clause_gen = self.fresh_temp();
    let clause_step = self.fresh_temp();
    let clause_req = self.fresh_temp();
    let mut body: Vec<Statement<'a>> = vec![
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &clause_gen,
        Some(handler_call),
      ),
      self.variable_statement(
        span,
        VariableDeclarationKind::Let,
        &clause_step,
        Some(self.ctl_next_call(span, &clause_gen, None, is_async)),
      ),
    ];
    let mut loop_body: Vec<Statement<'a>> = Vec::new();
    if is_async {
      let marker_branch = self.ctl_marker_branch(
        span,
        &clause_gen,
        &clause_step,
        evidence,
        handled_var,
        true,
        false,
        false,
      );
      loop_body.push(Statement::new_if_statement(
        span,
        self.ctl_async_gen_check(span, &clause_step),
        self.block_statement(span, marker_branch),
        None,
        &self.builder,
      ));
    }
    loop_body.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &clause_req,
      Some(self.member_expr(span, self.ident_expr(span, &clause_step), "value")),
    ));
    loop_body.push(self.ctl_unhandled_throw(span, &clause_req));
    body.push(Statement::new_while_statement(
      span,
      self.ctl_not(
        span,
        self.member_expr(span, self.ident_expr(span, &clause_step), "done"),
      ),
      self.block_statement(span, loop_body),
      &self.builder,
    ));
    body.push(self.assign_to(
      span,
      out_var,
      self.member_expr(span, self.ident_expr(span, &clause_step), "value"),
    ));
    body
  }

  /// One `$drive` iteration: dispatch the yielded request to its
  /// handler and return the handler's result (or throw the branded
  /// `{ [Symbol.for('togi.ctl.forward')]: req }` for an unhandled
  /// effect).
  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "the trampoline temporaries bundled like the other lowering helpers"
  )]
  fn ctl_drive_loop(
    &mut self,
    span: Span,
    gen_var: &str,
    drive_var: &str,
    evidence: &str,
    handled_var: &str,
    drive_step: &str,
    drive_req: &str,
    drive_handler: &str,
    drive_used: &str,
    drive_live: &str,
    drive_resume: &str,
    drive_resume_param: &str,
    drive_out: &str,
    is_async: bool,
    outer_gen: bool,
  ) -> Vec<Statement<'a>> {
    let mut drive_loop: Vec<Statement<'a>> = Vec::new();
    if is_async {
      // A marker step (an async generator handed up by a sync
      // generator this drive resumed): the plain async helper
      // drives it recursively with the same handlers and feeds
      // its result back into the driven generator; the generator
      // helper forwards the marker to the enclosing handle,
      // whose inline loop does the same on its behalf.
      let marker_branch = self.ctl_marker_branch(
        span,
        gen_var,
        drive_step,
        evidence,
        handled_var,
        is_async,
        outer_gen,
        true,
      );
      drive_loop.push(Statement::new_if_statement(
        span,
        self.ctl_async_gen_check(span, drive_step),
        self.block_statement(span, marker_branch),
        None,
        &self.builder,
      ));
    }
    drive_loop.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      drive_req,
      Some(self.member_expr(span, self.ident_expr(span, drive_step), "value")),
    ));
    drive_loop.push(Statement::new_if_statement(
      span,
      self.ctl_not(span, self.ctl_handled_check(span, handled_var, drive_req)),
      self.block_statement(span, vec![Statement::new_throw_statement(
        span,
        self.ctl_forward_object(span, self.ident_expr(span, drive_req)),
        &self.builder,
      )]),
      None,
      &self.builder,
    ));
    drive_loop.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      drive_handler,
      Some(self.ctl_handler_lookup(span, evidence, drive_req)),
    ));
    drive_loop.push(self.variable_statement(
      span,
      VariableDeclarationKind::Let,
      drive_used,
      Some(self.ctl_bool(span, false)),
    ));
    drive_loop.push(self.variable_statement(
      span,
      VariableDeclarationKind::Let,
      drive_live,
      Some(self.ctl_bool(span, true)),
    ));
    let resume_arrow = self.ctl_resume_arrow(
      span,
      drive_var,
      drive_used,
      drive_live,
      drive_resume_param,
      is_async,
    );
    drive_loop.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      drive_resume,
      Some(resume_arrow),
    ));
    // The handler (a generator clause) runs inside
    // `try`/`catch`/`finally`: a branded exit thrown through it
    // becomes the completion value, a forward becomes the
    // unhandled-effect error, and liveness ends on every exit.
    drive_loop.push(self.declare_temp(span, drive_out));
    let manual = self.ctl_manual_clause_drive(
      span,
      self.ctl_handler_call(span, drive_handler, drive_req, drive_resume),
      drive_out,
      evidence,
      handled_var,
      is_async,
    );
    drive_loop.push(Statement::new_try_statement(
      span,
      self.block_boxed(span, manual),
      Some(self.ctl_exit_catch(span, drive_out, true)),
      Some(self.block_boxed(span, vec![self.assign_to(
        span,
        drive_live,
        self.ctl_bool(span, false),
      )])),
      &self.builder,
    ));
    drive_loop.push(Statement::new_if_statement(
      span,
      self.ctl_exit_check(span, drive_out),
      self.block_statement(span, vec![Statement::new_return_statement(
        span,
        Some(self.ident_expr(span, drive_out)),
        &self.builder,
      )]),
      None,
      &self.builder,
    ));
    drive_loop.push(Statement::new_if_statement(
      span,
      self.ctl_resume_marker_check(span, drive_out),
      self.block_statement(span, vec![
        self.assign_to(
          span,
          drive_step,
          self.ctl_next_call(
            span,
            gen_var,
            Some(self.ctl_resume_marker_value(span, drive_out)),
            is_async,
          ),
        ),
        Statement::new_continue_statement(SPAN, None, &self.builder),
      ]),
      None,
      &self.builder,
    ));
    drive_loop.push(Statement::new_return_statement(
      span,
      Some(self.ident_expr(span, drive_out)),
      &self.builder,
    ));
    drive_loop
  }

  /// The trampoline's `$drive` arrow: feeds a resumed value into the
  /// generator and dispatches each yielded request to its handler,
  /// throwing the branded forward for an unhandled effect (the
  /// enclosing inline loop catches and re-yields it).
  #[allow(
    clippy::too_many_arguments,
    reason = "the trampoline variables bundled like the other lowering helpers"
  )]
  pub fn ctl_drive_arrow(
    &mut self,
    span: Span,
    gen_var: &str,
    drive_var: &str,
    ret_var: &str,
    evidence: &str,
    handled_var: &str,
    is_async: bool,
    outer_gen: bool,
  ) -> Expression<'a> {
    let drive_step = self.fresh_temp();
    let drive_req = self.fresh_temp();
    let drive_handler = self.fresh_temp();
    let drive_used = self.fresh_temp();
    let drive_live = self.fresh_temp();
    let drive_param = self.fresh_temp();
    let drive_resume = self.fresh_temp();
    let drive_resume_param = self.fresh_temp();
    let drive_out = self.fresh_temp();
    let drive_loop = self.ctl_drive_loop(
      span,
      gen_var,
      drive_var,
      evidence,
      handled_var,
      &drive_step,
      &drive_req,
      &drive_handler,
      &drive_used,
      &drive_live,
      &drive_resume,
      &drive_resume_param,
      &drive_out,
      is_async,
      outer_gen,
    );
    let step_name = drive_step.clone();
    let drive_done = self.fresh_temp();
    let done_name = drive_done.clone();
    let drive_ret_out = self.fresh_temp();
    let mut drive_body: Vec<Statement<'a>> = vec![
      self.variable_statement(
        span,
        VariableDeclarationKind::Let,
        &drive_step,
        Some(self.ctl_next_call(
          span,
          gen_var,
          Some(self.ident_expr(span, &drive_param)),
          is_async,
        )),
      ),
      Statement::new_while_statement(
        span,
        self.ctl_not(
          span,
          self.member_expr(span, self.ident_expr(span, &drive_step), "done"),
        ),
        self.block_statement(span, drive_loop),
        &self.builder,
      ),
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &drive_done,
        Some(self.member_expr(span, self.ident_expr(span, &step_name), "value")),
      ),
      Statement::new_if_statement(
        span,
        self.ctl_exit_check(span, &done_name),
        self.block_statement(span, vec![Statement::new_return_statement(
          span,
          Some(self.ident_expr(span, &done_name)),
          &self.builder,
        )]),
        None,
        &self.builder,
      ),
    ];
    drive_body.push(self.declare_temp(span, &drive_ret_out));
    drive_body.extend(self.ctl_apply_return_manual(
      span,
      ret_var,
      &done_name,
      &drive_ret_out,
      evidence,
      handled_var,
      is_async,
    ));
    drive_body.push(Statement::new_return_statement(
      span,
      Some(self.ident_expr(span, &drive_ret_out)),
      &self.builder,
    ));
    Expression::new_arrow_function_expression(
      span,
      is_async,
      None,
      self.formal_params(std::slice::from_ref(&drive_param), &[], span),
      None,
      ArrowFunctionBody::FunctionBody(self.function_body_boxed(span, drive_body)),
      &self.builder,
    )
  }

  /// The handled-request branch of the plain helpers' inline
  /// loop: look up the handler, drive its clause generator by
  /// hand with a one-shot `resume`, then act on the outcome — a
  /// branded exit becomes the result, a tail-resume marker feeds
  /// the handled generator and continues the loop, anything else
  /// is the result.
  #[allow(
    clippy::too_many_arguments,
    reason = "the trampoline variables bundled like the other lowering helpers"
  )]
  fn ctl_handled_branch(
    &mut self,
    span: Span,
    result_var: &str,
    drive_var: &str,
    gen_var: &str,
    step_var: &str,
    evidence: &str,
    handled_var: &str,
    step_req: &str,
    op_var: &str,
    used_var: &str,
    live_var: &str,
    resume_var: &str,
    resume_param: &str,
    is_async: bool,
  ) -> Vec<Statement<'a>> {
    let out_var = self.fresh_temp();
    let manual = self.ctl_manual_clause_drive(
      span,
      self.ctl_handler_call(span, op_var, step_req, resume_var),
      &out_var,
      evidence,
      handled_var,
      is_async,
    );
    let resume_arrow =
      self.ctl_resume_arrow(span, drive_var, used_var, live_var, resume_param, is_async);
    vec![
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        op_var,
        Some(self.ctl_handler_lookup(span, evidence, step_req)),
      ),
      self.variable_statement(
        span,
        VariableDeclarationKind::Let,
        used_var,
        Some(self.ctl_bool(span, false)),
      ),
      self.variable_statement(
        span,
        VariableDeclarationKind::Let,
        live_var,
        Some(self.ctl_bool(span, true)),
      ),
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        resume_var,
        Some(resume_arrow),
      ),
      self.declare_temp(span, &out_var),
      Statement::new_try_statement(
        span,
        self.block_boxed(span, manual),
        Some(self.ctl_exit_catch(span, &out_var, true)),
        Some(self.block_boxed(span, vec![self.assign_to(
          span,
          live_var,
          self.ctl_bool(span, false),
        )])),
        &self.builder,
      ),
      Statement::new_if_statement(
        span,
        self.ctl_exit_check(span, &out_var),
        self.block_statement(span, vec![
          self.assign_to(span, result_var, self.ident_expr(span, &out_var)),
          Statement::new_break_statement(SPAN, None, &self.builder),
        ]),
        None,
        &self.builder,
      ),
      Statement::new_if_statement(
        span,
        self.ctl_resume_marker_check(span, &out_var),
        self.block_statement(span, vec![
          self.assign_to(
            span,
            step_var,
            self.ctl_next_call(
              span,
              gen_var,
              Some(self.ctl_resume_marker_value(span, &out_var)),
              is_async,
            ),
          ),
          Statement::new_continue_statement(SPAN, None, &self.builder),
        ]),
        None,
        &self.builder,
      ),
      self.assign_to(span, result_var, self.ident_expr(span, &out_var)),
      Statement::new_break_statement(SPAN, None, &self.builder),
    ]
  }

  /// The `while (true)` inline loop driving the generator from the
  /// enclosing block: a finished step applies the return clause, an
  /// unhandled request is re-yielded to the enclosing generator (or
  /// throws), and a handled request runs its handler with a
  /// `resume` that re-enters `$drive`, retrying after a forwarded
  /// request is fed back.
  #[allow(
    clippy::too_many_arguments,
    reason = "the trampoline variables bundled like the other lowering helpers"
  )]
  #[allow(
    clippy::too_many_lines,
    reason = "the inline trampoline loop: done/marker/forward/handled branches in one pass"
  )]
  pub fn ctl_inline_loop(
    &mut self,
    span: Span,
    gen_var: &str,
    result_var: &str,
    drive_var: &str,
    step_var: &str,
    evidence: &str,
    handled_var: &str,
    ret_var: &str,
    outer_gen: bool,
    is_async: bool,
  ) -> Statement<'a> {
    let step_req = self.fresh_temp();
    let op_var = self.fresh_temp();
    let used_var = self.fresh_temp();
    let live_var = self.fresh_temp();
    let resume_var = self.fresh_temp();
    let resume_param = self.fresh_temp();
    let fwd_var = self.fresh_temp();
    let done_var = self.fresh_temp();
    let forward: Vec<Statement<'a>> = if outer_gen {
      vec![
        self.variable_statement(
          span,
          VariableDeclarationKind::Const,
          &fwd_var,
          Some(self.yield_expr(span, false, self.ident_expr(span, &step_req))),
        ),
        self.assign_to(
          span,
          step_var,
          self.ctl_next_call(
            span,
            gen_var,
            Some(self.ident_expr(span, &fwd_var)),
            is_async,
          ),
        ),
      ]
    } else {
      vec![self.ctl_unhandled_throw(span, &step_req)]
    };
    let handled_branch = self.ctl_handled_branch(
      span,
      result_var,
      drive_var,
      gen_var,
      step_var,
      evidence,
      handled_var,
      &step_req,
      &op_var,
      &used_var,
      &live_var,
      &resume_var,
      &resume_param,
      is_async,
    );
    // A marker step (an async generator handed up by the sync
    // generator being driven): drive it with the same
    // handlers/`$handled` (identity `onReturn`) and resume the
    // driven generator with its final return value.
    let marker_branch: Vec<Statement<'a>> = if is_async {
      self.ctl_marker_branch(
        span,
        gen_var,
        step_var,
        evidence,
        handled_var,
        is_async,
        outer_gen,
        false,
      )
    } else {
      Vec::new()
    };
    let mut done_stmts: Vec<Statement<'a>> = vec![
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &done_var,
        Some(self.member_expr(span, self.ident_expr(span, step_var), "value")),
      ),
      Statement::new_if_statement(
        span,
        self.ctl_exit_check(span, &done_var),
        self.block_statement(span, vec![
          self.assign_to(span, result_var, self.ident_expr(span, &done_var)),
          Statement::new_break_statement(SPAN, None, &self.builder),
        ]),
        None,
        &self.builder,
      ),
    ];
    done_stmts.extend(self.ctl_apply_return_manual(
      span,
      ret_var,
      &done_var,
      result_var,
      evidence,
      handled_var,
      is_async,
    ));
    done_stmts.push(Statement::new_break_statement(SPAN, None, &self.builder));
    let mut inline_loop: Vec<Statement<'a>> = vec![
      Statement::new_if_statement(
        span,
        self.member_expr(span, self.ident_expr(span, step_var), "done"),
        self.block_statement(span, done_stmts),
        None,
        &self.builder,
      ),
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &step_req,
        Some(self.member_expr(span, self.ident_expr(span, step_var), "value")),
      ),
      Statement::new_if_statement(
        span,
        self.ctl_not(span, self.ctl_handled_check(span, handled_var, &step_req)),
        self.block_statement(span, forward),
        Some(self.else_statement(span, handled_branch)),
        &self.builder,
      ),
    ];
    if is_async {
      inline_loop.insert(
        1,
        Statement::new_if_statement(
          span,
          self.ctl_async_gen_check(span, step_var),
          self.block_statement(span, marker_branch),
          None,
          &self.builder,
        ),
      );
    }
    Statement::new_while_statement(
      span,
      Expression::new_boolean_literal(span, true, &self.builder),
      self.block_statement(span, inline_loop),
      &self.builder,
    )
  }

  /// The generator trampoline's `$drive` function: like the
  /// plain `$drive` arrow, but a generator (or async generator)
  /// so handler clauses delegate with `yield*` and unhandled
  /// requests yield straight to the enclosing generator. Its
  /// `resume` is likewise a generator function, which clauses
  /// drive with `yield* resume(…)`; a branded exit coming back
  /// from the continuation is thrown through the clause and
  /// converted back to the completion value here.
  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "the trampoline temporaries bundled like the other lowering helpers"
  )]
  pub fn ctl_drive_gen_arrow(
    &mut self,
    span: Span,
    gen_var: &str,
    drive_var: &str,
    ret_var: &str,
    evidence: &str,
    handled_var: &str,
    is_async: bool,
  ) -> Expression<'a> {
    let step_var = self.fresh_temp();
    let request_var = self.fresh_temp();
    let op_var = self.fresh_temp();
    let used_var = self.fresh_temp();
    let live_var = self.fresh_temp();
    let param_var = self.fresh_temp();
    let resume_var = self.fresh_temp();
    let resume_param = self.fresh_temp();
    let resume_result = self.fresh_temp();
    let out_var = self.fresh_temp();
    let feed_var = self.fresh_temp();
    let done_var = self.fresh_temp();
    // The generator `resume` handed to clauses.
    let resume_body: Vec<Statement<'a>> = vec![
      Statement::new_if_statement(
        span,
        Expression::new_logical_expression(
          span,
          self.ident_expr(span, &used_var),
          LogicalOperator::Or,
          self.ctl_not(span, self.ident_expr(span, &live_var)),
          &self.builder,
        ),
        self.block_statement(span, vec![self.throw_statement(
          span,
          NeverKind::Panic,
          Some(Expression::new_string_literal(
            span,
            self.alloc("togi: resume called more than once"),
            None,
            &self.builder,
          )),
        )]),
        None,
        &self.builder,
      ),
      self.assign_to(
        span,
        &used_var,
        Expression::new_boolean_literal(span, true, &self.builder),
      ),
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &resume_result,
        Some(self.yield_expr(
          span,
          true,
          self.call_expr(span, self.ident_expr(span, drive_var), vec![
            self.ident_expr(span, &resume_param),
          ]),
        )),
      ),
      Statement::new_if_statement(
        span,
        self.ctl_exit_check(span, &resume_result),
        self.block_statement(span, vec![Statement::new_throw_statement(
          span,
          self.ident_expr(span, &resume_result),
          &self.builder,
        )]),
        None,
        &self.builder,
      ),
      Statement::new_return_statement(
        span,
        Some(self.ident_expr(span, &resume_result)),
        &self.builder,
      ),
    ];
    let resume_arrow = Expression::new_function_expression(
      span,
      FunctionType::FunctionExpression,
      None,
      true,
      is_async,
      false,
      None,
      None,
      self.formal_params(std::slice::from_ref(&resume_param), &[], span),
      None,
      Some(self.function_body_boxed(span, resume_body)),
      &self.builder,
    );
    let mut loop_body: Vec<Statement<'a>> = Vec::new();
    if is_async {
      let marker_branch = self.ctl_marker_branch(
        span,
        gen_var,
        &step_var,
        evidence,
        handled_var,
        true,
        true,
        false,
      );
      loop_body.push(Statement::new_if_statement(
        span,
        self.ctl_async_gen_check(span, &step_var),
        self.block_statement(span, marker_branch),
        None,
        &self.builder,
      ));
    } else {
      loop_body.push(Statement::new_if_statement(
        span,
        self.ctl_async_gen_check(span, &step_var),
        self.block_statement(span, vec![
          self.variable_statement(
            span,
            VariableDeclarationKind::Const,
            &feed_var,
            Some(self.yield_expr(
              span,
              false,
              self.member_expr(span, self.ident_expr(span, &step_var), "value"),
            )),
          ),
          self.assign_to(
            span,
            &step_var,
            self.ctl_next_call(span, gen_var, Some(self.ident_expr(span, &feed_var)), false),
          ),
          Statement::new_continue_statement(SPAN, None, &self.builder),
        ]),
        None,
        &self.builder,
      ));
    }
    loop_body.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &request_var,
      Some(self.member_expr(span, self.ident_expr(span, &step_var), "value")),
    ));
    loop_body.push(Statement::new_if_statement(
      span,
      self.ctl_not(
        span,
        self.ctl_handled_check(span, handled_var, &request_var),
      ),
      self.block_statement(span, vec![
        self.variable_statement(
          span,
          VariableDeclarationKind::Const,
          &feed_var,
          Some(self.yield_expr(span, false, self.ident_expr(span, &request_var))),
        ),
        self.assign_to(
          span,
          &step_var,
          self.ctl_next_call(
            span,
            gen_var,
            Some(self.ident_expr(span, &feed_var)),
            is_async,
          ),
        ),
        Statement::new_continue_statement(SPAN, None, &self.builder),
      ]),
      None,
      &self.builder,
    ));
    loop_body.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &op_var,
      Some(self.ctl_handler_lookup(span, evidence, &request_var)),
    ));
    loop_body.push(self.variable_statement(
      span,
      VariableDeclarationKind::Let,
      &used_var,
      Some(self.ctl_bool(span, false)),
    ));
    loop_body.push(self.variable_statement(
      span,
      VariableDeclarationKind::Let,
      &live_var,
      Some(self.ctl_bool(span, true)),
    ));
    loop_body.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &resume_var,
      Some(resume_arrow),
    ));
    loop_body.push(self.declare_temp(span, &out_var));
    loop_body.push(Statement::new_try_statement(
      span,
      self.block_boxed(span, vec![self.assign_to(
        span,
        &out_var,
        self.yield_expr(
          span,
          true,
          self.ctl_handler_call(span, &op_var, &request_var, &resume_var),
        ),
      )]),
      Some(self.ctl_exit_catch(span, &out_var, false)),
      Some(self.block_boxed(span, vec![self.assign_to(
        span,
        &live_var,
        self.ctl_bool(span, false),
      )])),
      &self.builder,
    ));
    loop_body.push(Statement::new_if_statement(
      span,
      self.ctl_exit_check(span, &out_var),
      self.block_statement(span, vec![Statement::new_return_statement(
        span,
        Some(self.ident_expr(span, &out_var)),
        &self.builder,
      )]),
      None,
      &self.builder,
    ));
    loop_body.push(Statement::new_if_statement(
      span,
      self.ctl_resume_marker_check(span, &out_var),
      self.block_statement(span, vec![
        self.assign_to(
          span,
          &step_var,
          self.ctl_next_call(
            span,
            gen_var,
            Some(self.ctl_resume_marker_value(span, &out_var)),
            is_async,
          ),
        ),
        Statement::new_continue_statement(SPAN, None, &self.builder),
      ]),
      None,
      &self.builder,
    ));
    loop_body.push(Statement::new_return_statement(
      span,
      Some(self.ident_expr(span, &out_var)),
      &self.builder,
    ));
    let done_name = done_var.clone();
    let body: Vec<Statement<'a>> = vec![
      self.variable_statement(
        span,
        VariableDeclarationKind::Let,
        &step_var,
        Some(self.ctl_next_call(
          span,
          gen_var,
          Some(self.ident_expr(span, &param_var)),
          is_async,
        )),
      ),
      Statement::new_while_statement(
        span,
        self.ctl_not(
          span,
          self.member_expr(span, self.ident_expr(span, &step_var), "done"),
        ),
        self.block_statement(span, loop_body),
        &self.builder,
      ),
      self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &done_var,
        Some(self.member_expr(span, self.ident_expr(span, &step_var), "value")),
      ),
      Statement::new_if_statement(
        span,
        self.ctl_exit_check(span, &done_name),
        self.block_statement(span, vec![Statement::new_return_statement(
          span,
          Some(self.ident_expr(span, &done_name)),
          &self.builder,
        )]),
        None,
        &self.builder,
      ),
      // The `return` clause is a generator (the identity generator
      // when absent): delegate to it so its outer requests yield
      // straight to the enclosing generator and a branded exit it
      // returns becomes this helper's result unchanged.
      Statement::new_return_statement(
        span,
        Some(Expression::new_conditional_expression(
          span,
          self.ident_expr(span, ret_var),
          self.yield_expr(
            span,
            true,
            self.call_expr(span, self.ident_expr(span, ret_var), vec![
              self.ident_expr(span, &done_name),
            ]),
          ),
          self.ident_expr(span, &done_name),
          &self.builder,
        )),
        &self.builder,
      ),
    ];
    Expression::new_function_expression(
      span,
      FunctionType::FunctionExpression,
      None,
      true,
      is_async,
      false,
      None,
      None,
      self.formal_params(std::slice::from_ref(&param_var), &[], span),
      None,
      Some(self.function_body_boxed(span, body)),
      &self.builder,
    )
  }

  /// One module-level `ctl` trampoline helper for this
  /// (async × generator) flavour: drives `$gen` with `$handlers`,
  /// dispatching only `$handled` effects and applying `$onReturn`
  /// (`null` for no `return` clause) to the result. The generator
  /// flavours `yield` unhandled requests to the enclosing generator
  /// (which delegates with `yield*`); the plain flavours throw.
  /// Emitted once per module, after the imports, only when used.
  pub fn ctl_helper_statement(
    &mut self,
    span: Span,
    is_async: bool,
    outer_gen: bool,
  ) -> Statement<'a> {
    const GEN: &str = "$gen";
    const HANDLERS: &str = "$handlers";
    const HANDLED: &str = "$handled";
    const ON_RETURN: &str = "$onReturn";
    let drive_var = self.fresh_temp();
    let body: Vec<Statement<'a>> = if outer_gen {
      // The generator helpers delegate the whole drive with
      // `yield*`: forwards and handler yields reach the enclosing
      // generator directly, with no throw-and-retry loop.
      let drive_arrow = self.ctl_drive_gen_arrow(
        span, GEN, &drive_var, ON_RETURN, HANDLERS, HANDLED, is_async,
      );
      vec![
        self.variable_statement(
          span,
          VariableDeclarationKind::Const,
          &drive_var,
          Some(drive_arrow),
        ),
        Statement::new_return_statement(
          span,
          Some(self.yield_expr(
            span,
            true,
            self.call_expr(span, self.ident_expr(span, &drive_var), Vec::new()),
          )),
          &self.builder,
        ),
      ]
    } else {
      let result_var = self.fresh_temp();
      let step_var = self.fresh_temp();
      let drive_arrow = self.ctl_drive_arrow(
        span, GEN, &drive_var, ON_RETURN, HANDLERS, HANDLED, is_async, outer_gen,
      );
      vec![
        self.variable_statement(
          span,
          VariableDeclarationKind::Const,
          &drive_var,
          Some(drive_arrow),
        ),
        self.declare_temp(span, &result_var),
        self.variable_statement(
          span,
          VariableDeclarationKind::Let,
          &step_var,
          Some(self.ctl_next_call(span, GEN, None, is_async)),
        ),
        self.ctl_inline_loop(
          span,
          GEN,
          &result_var,
          &drive_var,
          &step_var,
          HANDLERS,
          HANDLED,
          ON_RETURN,
          outer_gen,
          is_async,
        ),
        Statement::new_return_statement(
          span,
          Some(self.ident_expr(span, &result_var)),
          &self.builder,
        ),
      ]
    };
    let name = self.ctl_helper_name(is_async, outer_gen);
    let id = oxc_ast::ast::BindingIdentifier::new(span, self.ident(&name), &self.builder);
    let params = self.formal_params(
      &[
        GEN.to_owned(),
        HANDLERS.to_owned(),
        HANDLED.to_owned(),
        ON_RETURN.to_owned(),
      ],
      &[],
      span,
    );
    Statement::from(Declaration::new_function_declaration(
      span,
      FunctionType::FunctionDeclaration,
      Some(id),
      outer_gen,
      is_async,
      false,
      None,
      None,
      params,
      None,
      Some(self.function_body_boxed(span, body)),
      &self.builder,
    ))
  }

  /// The module-level `ctl` trampoline helpers this module used,
  /// emitted after the imports like the cached-`None` consts.
  pub fn ctl_helper_statements(&mut self, span: Span) -> Vec<Statement<'a>> {
    let mut helpers = Vec::new();
    if self.ctl_used_sync {
      helpers.push(self.ctl_helper_statement(span, false, false));
    }
    if self.ctl_used_async {
      helpers.push(self.ctl_helper_statement(span, true, false));
    }
    if self.ctl_used_gen {
      helpers.push(self.ctl_helper_statement(span, false, true));
    }
    if self.ctl_used_async_gen {
      helpers.push(self.ctl_helper_statement(span, true, true));
    }
    helpers
  }
}
