use oxc_allocator::ArenaVec;
use oxc_ast::ast::{Argument, ArrayExpressionElement, ArrowFunctionBody, Expression, Statement};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, CallArg, ExprId, ResolvedExpr};
pub mod ctl;
pub mod ctl_drive;
pub mod exit;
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

  /// The convention recorded for the call at `call_id`, resolved
  /// against the current variant; falling back to the callee
  /// expression's pruned row when the call recorded none.
  pub fn call_mode(&self, call_id: ExprId, callee: ExprId) -> Option<togi_types::ConcreteMode> {
    // A named polymorphic callee resolves by the join of its whole
    // instantiated signature (a `compose` whose variable lives in
    // its return type has an empty own row): see
    // `Emitter::convention_of_type`.
    if self.poly_targets.contains_key(&callee.0)
      && let Some(ty) = self.expr_types.get(&callee.0)
    {
      return Some(self.convention_of_type(ty).effective(self.variant));
    }
    if let Some(convention) = self.call_conventions.get(&call_id.0) {
      return Some(convention.effective(self.variant));
    }
    self
      .expr_types
      .get(&callee.0)
      .and_then(togi_types::Type::effect_row)
      .map(|row| self.convention_of_row(&row).effective(self.variant))
  }

  /// Applies a call's statically known convention (ADR-0007): a
  /// plain call for `Direct`, `await` for `Async` (unless the
  /// source already wrote `.await`), `yield*` delegation for
  /// `Gen`/`AsyncGen` in generator context. An `AsyncGen` call in
  /// a *sync* generator cannot be delegated, so it yields the
  /// branded marker the enclosing async trampoline drives.
  pub fn delegate_call(
    &self,
    span: Span,
    call_id: ExprId,
    callee: ExprId,
    call: Expression<'a>,
  ) -> Expression<'a> {
    if self.tail_resume_calls.contains(&call_id.0) {
      // A tail `resume(…)` in a `ctl` clause: return the branded
      // marker instead of recursing; the driver loop feeds the
      // value into the handled generator itself (ADR-0016).
      let value = match call {
        Expression::CallExpression(mut call_expr) => {
          let arguments =
            std::mem::replace(&mut call_expr.arguments, ArenaVec::new_in(&self.builder));
          arguments
            .into_iter()
            .next()
            .map_or_else(|| self.undefined_expr(span), Argument::into_expression)
        },
        _ => unreachable!("a tail resume call lowers as a call expression"),
      };
      return self.ctl_resume_marker_object(span, value);
    }
    if self.is_gen_resume_call(&call) {
      return self.yield_expr(span, true, call);
    }
    if self.is_async_resume_call(&call) {
      return Expression::new_await_expression(span, call, &self.builder);
    }
    if matches!(
      self.expr_resolved.get(&callee.0),
      Some(ResolvedExpr::Operation(_))
    ) {
      return call;
    }
    let Some(mode) = self.call_mode(call_id, callee) else {
      return if self.in_gen && self.callee_is_gen(callee) {
        self.yield_expr(span, true, call)
      } else {
        call
      };
    };
    match mode {
      togi_types::ConcreteMode::Direct => call,
      togi_types::ConcreteMode::Async =>
        if self.awaited_call == Some(call_id) {
          call
        } else {
          Expression::new_await_expression(span, call, &self.builder)
        },
      togi_types::ConcreteMode::Gen =>
        if self.in_gen {
          self.yield_expr(span, true, call)
        } else {
          call
        },
      togi_types::ConcreteMode::AsyncGen =>
        if self.in_async_gen {
          self.yield_expr(span, true, call)
        } else if self.in_gen {
          self.yield_expr(span, false, self.ctl_async_gen_object(span, call))
        } else {
          call
        },
    }
  }

  /// The variant expression for a named polymorphic function used
  /// as a value at `id` (see `Emitter::poly_targets`), at the
  /// mode of its slot (or the module-wide alias mode, or its
  /// minimal variant). `None` for indirect values and namespace
  /// members (the member arm builds those).
  pub fn named_value_expr(&mut self, span: Span, id: ExprId) -> Option<Expression<'a>> {
    use crate::emitter::{PolyTarget, variant_name};
    let target = self.poly_targets.get(&id.0)?.clone();
    let mode = self
      .alias_init_modes
      .get(&id.0)
      .copied()
      .or_else(|| self.slot_mode(id))
      .unwrap_or_else(|| target.concrete());
    let expr = match target {
      PolyTarget::Local { base, concrete } =>
        self.ident_expr(span, &variant_name(&base, mode, concrete)),
      PolyTarget::Import {
        local,
        source,
        exported,
        concrete,
      } =>
        if mode == concrete {
          let js = self.lookup(&local);
          self.ident_expr(span, &js)
        } else {
          let exported = variant_name(&exported, mode, concrete);
          let local = self.variant_import_local(&source, &exported);
          self.ident_expr(span, &local)
        },
      PolyTarget::NsMember { .. } => return None,
      PolyTarget::Method {
        js_name,
        module,
        concrete,
      } => {
        let variant = variant_name(&js_name, mode, concrete);
        self.method_fn_expr(span, &variant, &module)
      },
      PolyTarget::LocalFn { name, concrete } => {
        let base = self.lookup(&name);
        self.ident_expr(span, &variant_name(&base, mode, concrete))
      },
    };
    Some(expr)
  }

  /// The callee expression for a call to a named polymorphic
  /// function (not a namespace member or a method, whose call
  /// sites build their own), at `mode`. `None` to lower normally.
  pub fn named_callee_expr(
    &mut self,
    span: Span,
    callee: ExprId,
    mode: togi_types::ConcreteMode,
  ) -> Option<Expression<'a>> {
    use crate::emitter::{PolyTarget, variant_name};
    let target = self.poly_targets.get(&callee.0)?.clone();
    let expr = match target {
      PolyTarget::Local { base, concrete } =>
        self.ident_expr(span, &variant_name(&base, mode, concrete)),
      PolyTarget::Import {
        local,
        source,
        exported,
        concrete,
      } =>
        if mode == concrete {
          let js = self.lookup(&local);
          self.ident_expr(span, &js)
        } else {
          let exported = variant_name(&exported, mode, concrete);
          let local = self.variant_import_local(&source, &exported);
          self.ident_expr(span, &local)
        },
      PolyTarget::NsMember { .. } | PolyTarget::Method { .. } => return None,
      PolyTarget::LocalFn { name, concrete } => {
        let base = self.lookup(&name);
        self.ident_expr(span, &variant_name(&base, mode, concrete))
      },
    };
    Some(expr)
  }

  /// The callee expression for a namespace-member call
  /// (`ns.f$gen(…)`), when `callee` records a namespace target.
  pub fn ns_named_callee_expr(
    &mut self,
    span: Span,
    callee: ExprId,
    body: &togi_hir::Body,
    map: &togi_hir::BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
    mode: togi_types::ConcreteMode,
  ) -> Option<Expression<'a>> {
    use crate::emitter::{PolyTarget, variant_name};
    let PolyTarget::NsMember { member, concrete } = self.poly_targets.get(&callee.0)?.clone()
    else {
      return None;
    };
    let togi_hir::Expr::Member { object, .. } = body.exprs.get(callee.index())? else {
      return None;
    };
    let object = *object;
    let object_expr = self.lower_expr(body, map, object, sink);
    let variant = variant_name(&member, mode, concrete);
    Some(self.member_expr(span, object_expr, &variant))
  }

  /// Adapts a function value simpler than its slot to the slot's
  /// convention where it is passed (ADR-0007): a generator or
  /// async-generator forwarding function over the value, with the
  /// evidence forwarded. `Async` slots need no adapter (the
  /// caller awaits). Named polymorphic references already name
  /// their slot's variant; indirect values pass through unchanged
  /// when the conventions already agree.
  pub fn adapt_function_value(
    &mut self,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    use togi_types::ConcreteMode;
    if self.poly_targets.contains_key(&id.0) || self.method_values.contains_key(&id.0) {
      return value;
    }
    let Some(vc) = self.value_conventions.get(&id.0).copied() else {
      return value;
    };
    let Some(slot) = vc.slot else { return value };
    let slot_mode = slot.effective(self.variant);
    let own_mode = vc.own.effective(self.variant);
    if slot_mode == own_mode || matches!(slot_mode, ConcreteMode::Async) {
      return value;
    }
    self.wrap_adapter(span, id, value, sink, slot_mode, own_mode)
  }

  /// Wraps the already-lowered `value` of expression `id` in a
  /// forwarding generator/async-generator whose convention is
  /// `target` (the value's own convention is `own`): the capture
  /// into a temporary happens in `sink`, so a call returning the
  /// function runs exactly once, at this site.
  pub fn wrap_adapter(
    &mut self,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
    sink: &mut Vec<Statement<'a>>,
    target: togi_types::ConcreteMode,
    own: togi_types::ConcreteMode,
  ) -> Expression<'a> {
    use togi_types::ConcreteMode;
    let adapter_async_gen = match (target, own) {
      (ConcreteMode::Gen, ConcreteMode::Direct) => false,
      (ConcreteMode::AsyncGen, ConcreteMode::Direct | ConcreteMode::Async | ConcreteMode::Gen) =>
        true,
      _ => return value,
    };
    let vc = self.value_conventions.get(&id.0).copied();
    let captured = if matches!(value, Expression::Identifier(_)) {
      value
    } else {
      let temp = self.fresh_temp();
      sink.push(self.variable_statement(
        span,
        oxc_ast::ast::VariableDeclarationKind::Const,
        &temp,
        Some(value),
      ));
      self.ident_expr(span, &temp)
    };
    let param_count = match self.expr_types.get(&id.0).map(togi_types::Type::data) {
      Some(togi_types::TypeData::Function { params, .. }) => params.len(),
      _ => 0,
    };
    let needs_evidence = vc.is_some_and(|vc| vc.own_needs_evidence || vc.slot_needs_evidence);
    let captured_evidence = self.evidence.clone();
    let trailing =
      (needs_evidence && captured_evidence.is_none()).then(|| self.evidence_name_after(None));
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
      let evidence = match (&captured_evidence, &trailing) {
        (Some(evidence), _) | (None, Some(evidence)) => self.ident_expr(span, evidence),
        (None, None) => self.undefined_expr(span),
      };
      arguments.push(Argument::from(evidence));
    }
    let call =
      Expression::new_call_expression(span, captured, None, arguments, false, &self.builder);
    let result = if adapter_async_gen {
      if own == ConcreteMode::Gen {
        self.yield_expr(span, true, call)
      } else {
        Expression::new_await_expression(span, call, &self.builder)
      }
    } else {
      call
    };
    let body = vec![Statement::new_return_statement(
      span,
      Some(result),
      &self.builder,
    )];
    Expression::new_function_expression(
      span,
      oxc_ast::ast::FunctionType::FunctionExpression,
      None,
      true,
      adapter_async_gen,
      false,
      None,
      None,
      formal,
      None,
      Some(self.function_body_boxed(span, body)),
      &self.builder,
    )
  }

  /// Adapts each written argument already lowered into `arguments`
  /// to the calling convention `target` of a polymorphic callee
  /// (ADR-0007): inside the callee's variant every effect-variable
  /// parameter is invoked at the variant convention (the join),
  /// so arguments whose own row is simpler — or, at `AsyncGen`,
  /// merely `Async` or `Gen` — are wrapped where they are passed.
  /// `skip_first` accounts for a receiver/piped value already
  /// lowered as argument zero.
  pub fn adapt_call_args_to_mode(
    &mut self,
    span: Span,
    args: &[togi_hir::CallArg],
    arguments: &mut ArenaVec<'a, Argument<'a>>,
    skip_first: bool,
    target: togi_types::ConcreteMode,
    sink: &mut Vec<Statement<'a>>,
  ) {
    use togi_types::ConcreteMode;
    if matches!(target, ConcreteMode::Direct | ConcreteMode::Async) {
      return;
    }
    let offset = usize::from(skip_first);
    let mut rebuilt: Vec<Argument<'a>> = Vec::new();
    let taken: Vec<Argument<'a>> = arguments.drain(..).collect();
    for (index, argument) in taken.into_iter().enumerate() {
      let written = if index >= offset {
        args.get(index - offset)
      } else {
        None
      };
      let adaptation = match written {
        Some(
          togi_hir::CallArg::Positional(arg_id) | togi_hir::CallArg::Named { value: arg_id, .. },
        ) if argument.as_expression().is_some() => {
          let arg_id = *arg_id;
          self
            .value_conventions
            .get(&arg_id.0)
            .map(|vc| vc.own.effective(self.variant))
            .filter(|own_mode| *own_mode != target)
            .map(|own_mode| (arg_id, own_mode))
        },
        _ => None,
      };
      match adaptation {
        Some((arg_id, own_mode)) => rebuilt.push(Argument::from(self.wrap_adapter(
          span,
          arg_id,
          argument.into_expression(),
          sink,
          target,
          own_mode,
        ))),
        None => rebuilt.push(argument),
      }
    }
    arguments.extend(rebuilt);
  }

  /// Whether `call` calls the `resume` parameter of the async `ctl`
  /// clause currently being lowered: the callee is that parameter's
  /// JavaScript name, it still resolves to that binding (no inner
  /// scope rebinds `resume`), and no scope past the clause's own
  /// rebinds it either. Nested functions clear `async_resume`, so a
  /// captured `resume` called inside one is not awaited.
  /// Like [`Self::is_async_resume_call`], for the generator
  /// `resume` of a `ctl` clause driven by a generator helper:
  /// own-level calls lower as `yield* resume(…)`.
  fn is_gen_resume_call(&self, call: &Expression<'a>) -> bool {
    let Some((js, depth)) = &self.gen_resume else {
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
  /// never lands in the evidence slot. The arrow takes the slot's
  /// convention (ADR-0007): a generator slot forwards with `yield*`.
  /// Otherwise the value unchanged.
  pub fn evidence_bound_value(
    &mut self,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
  ) -> Expression<'a> {
    if self.callee == Some(id) {
      return value;
    }
    if self.evidence.is_none() || !self.expr_needs_evidence(id) {
      return value;
    }
    // The forwarding arrow takes the *value's own* convention
    // (it forwards to that variant); adapting it to a heavier
    // slot is `adapt_function_value`'s job, applied by the
    // `lower_expr` wrapper around this result.
    let mode = self
      .own_mode(id)
      .unwrap_or(togi_types::ConcreteMode::Direct);
    self.evidence_forwarding_arrow(span, id, value, mode)
  }

  /// `(a, …) => value(a, …, $evidence)` for the function type of
  /// `id`: the forwarding arrow [`Self::evidence_bound_value`]
  /// builds, shared with JSX component tags (whose runtime caller
  /// supplies no evidence of its own). The value unchanged when
  /// `id`'s type names no parameter count. At a `Gen`/`AsyncGen`
  /// convention the forwarding function is a generator delegating
  /// with `yield*`, matching the named variant it forwards to.
  pub fn evidence_forwarding_arrow(
    &mut self,
    span: Span,
    id: ExprId,
    value: Expression<'a>,
    mode: togi_types::ConcreteMode,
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
    match mode {
      togi_types::ConcreteMode::Direct | togi_types::ConcreteMode::Async =>
        Expression::new_arrow_function_expression(
          span,
          false,
          None,
          formal,
          None,
          ArrowFunctionBody::from(call),
          &self.builder,
        ),
      togi_types::ConcreteMode::Gen | togi_types::ConcreteMode::AsyncGen => {
        let delegated = self.yield_expr(span, true, call);
        let body = vec![Statement::new_return_statement(
          span,
          Some(delegated),
          &self.builder,
        )];
        Expression::new_function_expression(
          span,
          oxc_ast::ast::FunctionType::FunctionExpression,
          None,
          true,
          mode == togi_types::ConcreteMode::AsyncGen,
          false,
          None,
          None,
          formal,
          None,
          Some(self.function_body_boxed(span, body)),
          &self.builder,
        )
      },
    }
  }
}
