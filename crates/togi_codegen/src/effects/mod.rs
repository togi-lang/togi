use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  ArrayExpressionElement,
  ArrowFunctionBody,
  AssignmentOperator,
  BinaryOperator,
  Expression,
  LogicalOperator,
  Statement,
  UnaryOperator,
};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, CallArg, ExprId, ResolvedExpr};
pub mod ctl;
pub mod ctl_drive;
pub mod handle;

use crate::emitter::{Emitter, row_needs_evidence};

impl<'a> Emitter<'a> {
  /// The next evidence variable name after `base` (`$h` for none,
  /// `$h1` after `$h`, and so on), skipping every name the user wrote
  /// and every name already declared in an enclosing scope.
  pub fn evidence_name_after(&self, base: Option<&str>) -> String {
    let mut suffix = base.map_or(0_u32, |current| {
      current
        .strip_prefix("$h")
        .and_then(|digits| digits.parse::<u32>().ok())
        .map_or(1, |n| n + 1)
    });
    loop {
      let candidate = if suffix == 0 {
        "$h".to_owned()
      } else {
        format!("$h{suffix}")
      };
      let taken = self.all_user_names.contains(&candidate)
        || self
          .scopes
          .iter()
          .any(|scope| scope.js_names.contains(&candidate));
      if !taken && Some(candidate.as_str()) != base {
        return candidate;
      }
      suffix += 1;
    }
  }

  /// Whether `id`'s (pruned) type is a function whose row contains
  /// a handled effect or an effect variable.
  pub fn expr_needs_evidence(&self, id: ExprId) -> bool {
    self
      .expr_types
      .get(&id.0)
      .and_then(togi_types::Type::effect_row)
      .is_some_and(|row| row_needs_evidence(&row))
  }

  /// Whether the function `id` names needs the evidence argument at
  /// a call: its (pruned) type's row contains a handled effect or an
  /// effect variable. Operation callees are excluded — performing
  /// one is the `$h.Effect.op(…)` member call itself, which takes no
  /// trailing argument.
  pub fn callee_needs_evidence(&self, id: ExprId) -> bool {
    !matches!(
      self.expr_resolved.get(&id.0),
      Some(ResolvedExpr::Operation(_))
    ) && self.expr_needs_evidence(id)
  }

  /// Whether `row` contains an effect this body knows declares a
  /// `ctl` operation (ADR-0016).
  pub fn row_has_ctl(&self, row: &togi_types::EffectRow) -> bool {
    row
      .effects
      .iter()
      .any(|app| self.ctl_effect_decls.contains(&app.decl))
  }

  /// Whether the function `id` names is a generator function: its
  /// type's row contains a `ctl` effect, so calling it in generator
  /// context is a `yield*` delegation (ADR-0016). Operation callees
  /// are excluded — performing one yields a tagged request directly.
  pub fn callee_is_gen(&self, id: ExprId) -> bool {
    !matches!(
      self.expr_resolved.get(&id.0),
      Some(ResolvedExpr::Operation(_))
    ) && self
      .expr_types
      .get(&id.0)
      .and_then(togi_types::Type::effect_row)
      .is_some_and(|row| self.row_has_ctl(&row))
  }

  /// Whether `id`'s type is a function whose row contains a `ctl`
  /// effect (a closure performing `ctl` emits as a generator function
  /// expression, ADR-0016).
  pub fn expr_performs_ctl(&self, id: ExprId) -> bool {
    self
      .expr_types
      .get(&id.0)
      .and_then(togi_types::Type::effect_row)
      .is_some_and(|row| self.row_has_ctl(&row))
  }

  /// The current evidence variable as an expression, or `undefined`
  /// where none is in scope (a checked program performs no effect
  /// there, so a callee that ignores the argument stays correct).
  pub fn evidence_argument(&self, span: Span) -> Expression<'a> {
    self.evidence.as_ref().map_or_else(
      || self.undefined_expr(span),
      |name| self.ident_expr(span, name),
    )
  }

  /// Appends the evidence argument to a lowered argument list when
  /// the callee needs it.
  pub fn append_evidence_argument(
    &self,
    span: Span,
    arguments: &mut ArenaVec<'a, Argument<'a>>,
    needs: bool,
  ) {
    if needs {
      let argument = self.evidence_argument(span);
      arguments.push(Argument::from(argument));
    }
  }

  /// `$evidence.Effect.operation` as a member expression.
  pub fn operation_member_expr(
    &self,
    span: Span,
    target: &togi_hir::OperationTarget,
    evidence: &str,
  ) -> Expression<'a> {
    let effect = self.member_expr(span, self.ident_expr(span, evidence), &target.effect);
    self.member_expr(span, effect, &target.operation)
  }

  /// `yield <argument>` (or `yield*` when `delegate`): a generator
  /// suspension (ADR-0016).
  pub fn yield_expr(&self, span: Span, delegate: bool, argument: Expression<'a>) -> Expression<'a> {
    Expression::new_yield_expression(span, delegate, Some(argument), &self.builder)
  }

  /// The effect row of the function `id` names, if any.
  pub fn callee_row(&self, id: ExprId) -> Option<togi_types::EffectRow> {
    self
      .expr_types
      .get(&id.0)
      .and_then(togi_types::Type::effect_row)
  }

  /// Whether `row` contains the native `Async` effect.
  pub fn row_is_async(row: &togi_types::EffectRow) -> bool {
    row
      .effects
      .iter()
      .any(|app| app.is_native() && app.name == "Async")
  }

  /// Whether the function `id` names might be a generator at
  /// runtime: its type's row has an open effect variable (a
  /// parameter like `f: fn(A) -> B with e`), so it can be
  /// instantiated with a `ctl` effect (generator) or a pure/`fn`
  /// effect (plain value). Operation callees excluded.
  pub fn callee_is_poly(&self, id: ExprId) -> bool {
    !matches!(
      self.expr_resolved.get(&id.0),
      Some(ResolvedExpr::Operation(_))
    ) && self
      .callee_row(id)
      .is_some_and(|row| crate::emitter::row_has_var(&row))
  }

  /// Whether `id` denotes an effect-polymorphic function value
  /// (see `Emitter::poly_callee_exprs`): a top-level/imported
  /// function or method declared `with e`, or a local alias of one.
  /// Such a value is always a generator function (or a forwarding
  /// arrow returning one), never a plain function.
  pub fn callee_is_poly_named(&self, id: ExprId) -> bool {
    self.poly_callee_exprs.contains(&id.0)
  }

  /// `_t != null && typeof _t.next === 'function'` (sync), or the
  /// `Symbol.asyncIterator` form for an async row: the runtime check
  /// discriminating a generator result from a plain (possibly
  /// array) value — arrays have `Symbol.iterator` but no `next`.
  fn poly_result_check(&self, span: Span, is_async: bool) -> Expression<'a> {
    let not_null = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &self.poly_temp),
      BinaryOperator::Inequality,
      Expression::new_null_literal(span, &self.builder),
      &self.builder,
    );
    let probe = if is_async {
      Expression::new_computed_member_expression(
        span,
        self.ident_expr(span, &self.poly_temp),
        self.member_expr(span, self.ident_expr(span, "Symbol"), "asyncIterator"),
        false,
        &self.builder,
      )
    } else {
      self.member_expr(span, self.ident_expr(span, &self.poly_temp), "next")
    };
    let is_fn = Expression::new_binary_expression(
      span,
      Expression::new_unary_expression(span, UnaryOperator::Typeof, probe, &self.builder),
      BinaryOperator::StrictEquality,
      Expression::new_string_literal(span, self.alloc("function"), None, &self.builder),
      &self.builder,
    );
    Expression::new_logical_expression(span, not_null, LogicalOperator::And, is_fn, &self.builder)
  }

  /// `(_t = call, check ? yield* _t : _t)` in generator context, or
  /// `(_t = call, check ? _togi_ctl_done(_t.next()) : _t)` (awaited
  /// when async) outside it: a polymorphic callee returns either a plain
  /// value or a generator, decided at runtime. Inside a generator
  /// the check is three-way: an `AsyncGenerator` result (the row
  /// instantiated with `Async + ctl` by a callback the caller
  /// cannot see) cannot be `yield*`-delegated from a sync generator
  /// (`TypeError: yield* … is not iterable`), so it is handed to
  /// the enclosing async `ctl` trampoline as
  /// `yield { [Symbol.for('togi.ctl.asyncGen')]: _t }` for it to
  /// drive with the same handlers; a sync generator delegates with
  /// `yield*`.
  fn poly_call_expr(&mut self, span: Span, call: Expression<'a>, is_async: bool) -> Expression<'a> {
    self.poly_temp_used = true;
    let assign = Expression::new_assignment_expression(
      span,
      AssignmentOperator::Assign,
      self.assignment_target(span, self.ident_expr(span, &self.poly_temp.clone())),
      call,
      &self.builder,
    );
    let value = if self.in_gen {
      let inner = Expression::new_conditional_expression(
        span,
        self.poly_result_check(span, false),
        self.yield_expr(span, true, self.ident_expr(span, &self.poly_temp.clone())),
        self.ident_expr(span, &self.poly_temp.clone()),
        &self.builder,
      );
      Expression::new_conditional_expression(
        span,
        self.poly_result_check(span, true),
        self.yield_expr(
          span,
          false,
          self.ctl_async_gen_object(span, self.ident_expr(span, &self.poly_temp.clone())),
        ),
        inner,
        &self.builder,
      )
    } else {
      // Outside generator context a polymorphic result is driven
      // exactly one step, so that step must be its return: the
      // done-assert helper raises instead of leaking a yielded
      // value (a first-yield JS generator, say) as the result.
      let next_call = self.call_expr(
        span,
        self.member_expr(span, self.ident_expr(span, &self.poly_temp.clone()), "next"),
        Vec::new(),
      );
      let step = if is_async {
        Expression::new_await_expression(span, next_call, &self.builder)
      } else {
        next_call
      };
      self.ctl_done_call(span, step)
    };
    let conditional = if self.in_gen {
      value
    } else {
      Expression::new_conditional_expression(
        span,
        self.poly_result_check(span, is_async),
        value,
        self.ident_expr(span, &self.poly_temp.clone()),
        &self.builder,
      )
    };
    let mut expressions = ArenaVec::new_in(&self.builder);
    expressions.push(assign);
    expressions.push(conditional);
    Expression::new_sequence_expression(span, expressions, &self.builder)
  }

  /// `_togi_ctl_done(<callee>(…).next())` (awaited when async
  /// `is_async`): drives a known generator (an effect-polymorphic
  /// named function) called outside generator context straight to
  /// its return, asserting the step is done so a yielded value
  /// raises instead of leaking as the result.
  fn drive_gen_call(&mut self, span: Span, call: Expression<'a>, is_async: bool) -> Expression<'a> {
    let next_call = self.call_expr(span, self.member_expr(span, call, "next"), Vec::new());
    let step = if is_async {
      Expression::new_await_expression(span, next_call, &self.builder)
    } else {
      next_call
    };
    self.ctl_done_call(span, step)
  }

  /// A call to a generator callee in generator context delegates to
  /// it (`yield* callee(…)`, ADR-0016); anywhere else the plain call
  /// stands. Effect-polymorphic callees (an open row variable, or a
  /// named polymorphic function emitted as a generator) delegate or
  /// drive by the calling context, with a runtime check when the
  /// callee's generator-ness depends on its instantiation.
  pub fn delegate_if_gen(
    &mut self,
    span: Span,
    callee: ExprId,
    call: Expression<'a>,
  ) -> Expression<'a> {
    if self.is_async_resume_call(&call) {
      Expression::new_await_expression(span, call, &self.builder)
    } else if self.in_gen && self.callee_is_gen(callee) {
      self.yield_expr(span, true, call)
    } else if self.in_gen && self.callee_is_poly_named(callee) {
      // A polymorphic named callee is always a generator, but a
      // sync caller cannot `yield*` an async one: route through
      // the runtime-checked delegation (marker yield for an
      // `AsyncGenerator`, `yield*` for a sync generator).
      let is_async = self
        .callee_row(callee)
        .is_some_and(|row| Self::row_is_async(&row));
      self.poly_call_expr(span, call, is_async)
    } else if self.callee_is_poly(callee) {
      let is_async = self
        .callee_row(callee)
        .is_some_and(|row| Self::row_is_async(&row));
      self.poly_call_expr(span, call, is_async)
    } else if !self.in_gen && self.callee_is_poly_named(callee) {
      let is_async = self
        .callee_row(callee)
        .is_some_and(|row| Self::row_is_async(&row));
      self.drive_gen_call(span, call, is_async)
    } else {
      call
    }
  }

  /// Whether `call` calls the `resume` parameter of the async `ctl`
  /// clause currently being lowered: the callee is that parameter's
  /// JavaScript name, it still resolves to that binding (no inner
  /// scope rebinds `resume`), and no scope past the clause's own
  /// rebinds it either. Nested functions clear `async_resume`, so a
  /// captured `resume` called inside one is not awaited.
  fn is_async_resume_call(&self, call: &Expression<'a>) -> bool {
    let Some((js, depth)) = &self.async_resume else {
      return false;
    };
    if self.scopes.len() < *depth || self.lookup("resume") != *js {
      return false;
    }
    if self
      .scopes
      .iter()
      .skip(*depth)
      .any(|scope| scope.map.contains_key("resume"))
    {
      return false;
    }
    matches!(call, Expression::CallExpression(call_expr)
      if matches!(&call_expr.callee, Expression::Identifier(reference) if reference.name.as_str() == js.as_str()))
  }

  /// A `ctl` operation call in generator context: `yield { effect:
  /// 'Ask', op: 'ask', args: […] }`, the tagged request the enclosing
  /// `handle` trampoline drives (ADR-0016). Arguments lower exactly
  /// as a call's, into the request array.
  pub fn ctl_request_expr(
    &mut self,
    span: Span,
    target: &togi_hir::OperationTarget,
    args: &[CallArg],
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let mut elements = ArenaVec::new_in(&self.builder);
    for arg in args {
      match arg {
        CallArg::Positional(value) | CallArg::Named { value, .. } => {
          let lowered = self.lower_expr(body, map, *value, sink);
          elements.push(ArrayExpressionElement::from(lowered));
        },
        CallArg::Spread(value) => {
          let lowered = self.lower_expr(body, map, *value, sink);
          elements.push(ArrayExpressionElement::new_spread_element(
            span,
            lowered,
            &self.builder,
          ));
        },
      }
    }
    let request_args = Expression::new_array_expression(span, elements, &self.builder);
    let mut properties = ArenaVec::new_in(&self.builder);
    properties.push(self.field_property(
      span,
      "effect",
      Expression::new_string_literal(span, self.alloc(&target.effect), None, &self.builder),
    ));
    properties.push(self.field_property(
      span,
      "op",
      Expression::new_string_literal(span, self.alloc(&target.operation), None, &self.builder),
    ));
    properties.push(self.field_property(span, "args", request_args));
    let request = Expression::new_object_expression(span, properties, &self.builder);
    self.yield_expr(span, false, request)
  }

  /// An effect operation as a value: the handler function itself
  /// (`$h.Log.log`) where evidence is in scope; with none in scope,
  /// a forwarding arrow over the operation's parameters plus a
  /// trailing `$h` parameter, so a later effectful call can supply
  /// the evidence.
  pub fn operation_expr(
    &mut self,
    span: Span,
    id: ExprId,
    target: &togi_hir::OperationTarget,
  ) -> Expression<'a> {
    if let Some(evidence) = self.evidence.clone() {
      return self.operation_member_expr(span, target, &evidence);
    }
    let Some(&arity) = self.operation_arities.get(&id.0) else {
      return self.operation_member_expr(span, target, "$h");
    };
    let mut names: Vec<String> = (0 .. arity).map(|_| self.fresh_temp()).collect();
    let evidence = self.evidence_name_after(None);
    names.push(evidence.clone());
    let formal = self.formal_params(&names, &[], span);
    let arguments: Vec<Expression<'a>> = names[.. arity]
      .iter()
      .map(|name| self.ident_expr(span, name))
      .collect();
    let callee = self.operation_member_expr(span, target, &evidence);
    let call = self.call_expr(span, callee, arguments);
    Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::from(call),
      &self.builder,
    )
  }

  /// A function used as a value (not called here) whose row needs
  /// evidence, where evidence is in scope: a forwarding arrow over its
  /// declared parameters that appends the evidence,
  /// `(a, b) => f(a, b, $h)`, so a function handed to JavaScript keeps
  /// its handlers (ADR-0016) and `[].map(f)`'s extra index argument
  /// never lands in the evidence slot. Otherwise the value unchanged.
  pub fn evidence_bound_value(
    &mut self,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
  ) -> Expression<'a> {
    if self.callee == Some(id) {
      return value;
    }
    // A polymorphic function coerced to a concrete non-`ctl` type
    // (an annotated binding, a JavaScript-facing slot) whose row
    // shows neither `ctl` nor an open variable at this occurrence:
    // the value must behave as the plain function its type says,
    // so wrap it in a driver arrow that runs the generator to its
    // return instead of leaking the `Generator` object. An
    // unannotated alias initializer is excluded — its pruned row
    // can look concrete while later uses instantiate it with
    // `ctl`, where the alias must stay a generator.
    if self.callee_is_poly_named(id)
      && !self.poly_alias_init_exprs.contains(&id.0)
      && let Some(row) = self.callee_row(id)
      && !crate::emitter::row_has_var(&row)
      && !self.row_has_ctl(&row)
    {
      return self.poly_drive_value_arrow(span, id, value, &row);
    }
    if self.evidence.is_none() || !self.expr_needs_evidence(id) {
      return value;
    }
    self.evidence_forwarding_arrow(span, id, value)
  }

  /// `(a, …) => _togi_ctl_done(value(a, …, $evidence).next())` for a
  /// polymorphic generator function used at a concrete
  /// non-`ctl` type (see [`Self::evidence_bound_value`]): the
  /// evidence is captured where one is in scope, or taken as a
  /// trailing parameter where the row needs one and none is in
  /// scope (a later effectful call supplies it), mirroring
  /// evidence-bound closures. An `Async` row awaits the first
  /// step and the arrow is `async`, like the call-site drive.
  fn poly_drive_value_arrow(
    &mut self,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
    row: &togi_types::EffectRow,
  ) -> Expression<'a> {
    let Some(param_count) = self.expr_types.get(&id.0).and_then(|ty| match ty.data() {
      togi_types::TypeData::Function { params, .. } => Some(params.len()),
      _ => None,
    }) else {
      return value;
    };
    let needs_evidence = row_needs_evidence(row);
    let captured = self.evidence.clone();
    let trailing = (needs_evidence && captured.is_none()).then(|| self.evidence_name_after(None));
    let mut names: Vec<String> = (0 .. param_count).map(|_| self.fresh_temp()).collect();
    if let Some(evidence) = &trailing {
      names.push(evidence.clone());
    }
    let formal = self.formal_params(&names, &[], span);
    let mut arguments = ArenaVec::new_in(&self.builder);
    for name in &names[.. param_count] {
      arguments.push(Argument::from(self.ident_expr(span, name)));
    }
    if needs_evidence {
      let evidence = match (&captured, &trailing) {
        (Some(evidence), _) | (None, Some(evidence)) => self.ident_expr(span, evidence),
        (None, None) => self.undefined_expr(span),
      };
      arguments.push(Argument::from(evidence));
    }
    let call = Expression::new_call_expression(span, value, None, arguments, false, &self.builder);
    let is_async = Self::row_is_async(row);
    let driven = self.drive_gen_call(span, call, is_async);
    Expression::new_arrow_function_expression(
      span,
      is_async,
      None,
      formal,
      None,
      ArrowFunctionBody::from(driven),
      &self.builder,
    )
  }

  /// `(a, …) => value(a, …, $evidence)` for the function type of
  /// `id`: the forwarding arrow [`Self::evidence_bound_value`]
  /// builds, shared with JSX component tags (whose runtime caller
  /// supplies no evidence of its own). The value unchanged when
  /// `id`'s type names no parameter count.
  pub fn evidence_forwarding_arrow(
    &mut self,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
  ) -> Expression<'a> {
    let Some(param_count) = self.expr_types.get(&id.0).and_then(|ty| match ty.data() {
      togi_types::TypeData::Function { params, .. } => Some(params.len()),
      _ => None,
    }) else {
      return value;
    };
    let names: Vec<String> = (0 .. param_count).map(|_| self.fresh_temp()).collect();
    let formal = self.formal_params(&names, &[], span);
    let mut arguments = ArenaVec::new_in(&self.builder);
    for name in &names {
      arguments.push(Argument::from(self.ident_expr(span, name)));
    }
    let evidence = self.evidence_argument(span);
    arguments.push(Argument::from(evidence));
    let call = Expression::new_call_expression(span, value, None, arguments, false, &self.builder);
    Expression::new_arrow_function_expression(
      span,
      false,
      None,
      formal,
      None,
      ArrowFunctionBody::from(call),
      &self.builder,
    )
  }
}
