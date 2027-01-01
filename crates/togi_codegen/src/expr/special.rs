use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  ArrowFunctionBody,
  BinaryOperator,
  Expression,
  ForStatementInit,
  IdentifierReference,
  SimpleAssignmentTarget,
  Statement,
  UpdateOperator,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, CallArg, Expr, ExprId};

use crate::emitter::{Emitter, span_of};

/// The parts of a presence-checked built-in member call, bundled.
#[derive(Clone, Copy)]
pub struct SpecialParts<'a> {
  pub object: ExprId,
  pub name: &'a str,
  pub args: &'a [CallArg],
  pub span: Span,
}

/// The parts of a method call lowering, bundled for the helpers.
#[derive(Clone, Copy)]
pub struct MethodCallParts<'a> {
  /// The call expression (its recorded convention decides the variant).
  pub call_id: ExprId,
  /// The callee expression (its type decides the evidence argument).
  pub callee_id: ExprId,
  /// The resolved method call.
  pub call: &'a togi_types::MethodCall,
  /// The written arguments.
  pub args: &'a [CallArg],
  pub span: Span,
}

impl<'a> Emitter<'a> {
  /// The payload type for which a built-in member call must wrap
  /// its payload in `Some` encoding (ADR-0015): `Map.get` with a
  /// possibly-empty value type, `Array.at`/`pop`/`find`/`findLast`
  /// with a possibly-empty element type. `None` (an ordinary
  /// JavaScript call suffices) otherwise.
  pub fn special_member_payload(&self, body: &Body, callee: ExprId) -> Option<togi_types::Type> {
    let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()) else {
      return None;
    };
    let receiver_ty = self.expr_types.get(&object.0)?;
    // ADR-0024: `JsArray`/`JsMap` receivers take the same
    // presence-checked emission as `Array`/`Map`.
    let payload = match name.as_str() {
      "get" => match receiver_ty.data() {
        togi_types::TypeData::Map(_, value) => Some((**value).clone()),
        _ => receiver_ty.js_map_args().map(|(_, value)| value),
      },
      "at" | "pop" | "find" | "findLast" => match receiver_ty.data() {
        togi_types::TypeData::Array(elem) => Some((**elem).clone()),
        _ => receiver_ty.js_array_elem(),
      },
      _ => None,
    }?;
    payload.may_be_empty().then_some(payload)
  }

  /// Emits a `Map.get`/`Array.at`/`Array.pop` call whose payload
  /// type may be empty (see [`Self::special_member_payload`]):
  /// presence is tested (`Map.has`, a bounds check, a length
  /// check before the pop) so a present empty payload stays
  /// distinct from a missing one, and a present payload is
  /// `Some`-encoded (ADR-0015).
  #[allow(
    clippy::too_many_lines,
    reason = "one presence-checked arm per member (get/at/pop)"
  )]
  pub fn lower_special_option_member(
    &mut self,
    parts: SpecialParts<'_>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let SpecialParts {
      object,
      name,
      args,
      span,
    } = parts;
    let receiver_ty = self.expr_types.get(&object.0)?.clone();
    let payload_ty = match name {
      "get" => match receiver_ty.data() {
        togi_types::TypeData::Map(_, value) => (**value).clone(),
        _ => receiver_ty.js_map_args().map(|(_, value)| value)?,
      },
      "at" | "pop" | "find" | "findLast" => match receiver_ty.data() {
        togi_types::TypeData::Array(elem) => (**elem).clone(),
        _ => receiver_ty.js_array_elem()?,
      },
      _ => return None,
    };
    let recv_value = self.lower_expr(body, map, object, sink);
    let recv = Self::reusable_subject(body, object, &recv_value).unwrap_or_else(|| {
      let recv = self.fresh_temp();
      sink.push(self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &recv,
        Some(recv_value),
      ));
      recv
    });
    let result = self.fresh_temp();
    sink.push(self.declare_temp(span, &result));
    let assign = |emitter: &Self, value: Expression<'a>| emitter.assign_to(span, &result, value);
    match name {
      "get" => {
        let key = self.arg_temp(args, 0, span, body, map, sink);
        let has = self.call_expr(
          span,
          self.member_expr(span, self.ident_expr(span, &recv), "has"),
          vec![self.ident_expr(span, &key)],
        );
        let payload = self.call_expr(
          span,
          self.member_expr(span, self.ident_expr(span, &recv), "get"),
          vec![self.ident_expr(span, &key)],
        );
        let mut then_sink = Vec::new();
        let encoded = self.encode_some_value(span, &payload_ty, payload, &mut then_sink);
        then_sink.push(assign(self, encoded));
        self.push_if_else(
          span,
          has,
          then_sink,
          vec![assign(self, self.undefined_expr(span))],
          sink,
        );
      },
      "at" => {
        let index = self.arg_temp(args, 0, span, body, map, sink);
        let normalized = self.fresh_temp();
        let length = |emitter: &Self| emitter.length_of(span, emitter.ident_expr(span, &recv));
        let index_expr = Expression::new_binary_expression(
          span,
          length(self),
          BinaryOperator::Addition,
          self.ident_expr(span, &index),
          &self.builder,
        );
        let adjusted = self.conditional_expr(
          span,
          Expression::new_binary_expression(
            span,
            self.ident_expr(span, &index),
            BinaryOperator::LessThan,
            self.lower_number(span, "0"),
            &self.builder,
          ),
          index_expr,
          self.ident_expr(span, &index),
        );
        sink.push(self.variable_statement(
          span,
          VariableDeclarationKind::Const,
          &normalized,
          Some(adjusted),
        ));
        let at_least_zero = Expression::new_binary_expression(
          span,
          self.ident_expr(span, &normalized),
          BinaryOperator::GreaterEqualThan,
          self.lower_number(span, "0"),
          &self.builder,
        );
        let in_bounds = Expression::new_binary_expression(
          span,
          self.ident_expr(span, &normalized),
          BinaryOperator::LessThan,
          length(self),
          &self.builder,
        );
        let payload = Expression::new_computed_member_expression(
          span,
          self.ident_expr(span, &recv),
          self.ident_expr(span, &normalized),
          false,
          &self.builder,
        );
        let mut then_sink = Vec::new();
        let encoded = self.encode_some_value(span, &payload_ty, payload, &mut then_sink);
        then_sink.push(assign(self, encoded));
        self.push_if_else(
          span,
          self.and_all(span, vec![at_least_zero, in_bounds]),
          then_sink,
          vec![assign(self, self.undefined_expr(span))],
          sink,
        );
      },
      "pop" => {
        let non_empty = Expression::new_binary_expression(
          span,
          self.length_of(span, self.ident_expr(span, &recv)),
          BinaryOperator::GreaterThan,
          self.lower_number(span, "0"),
          &self.builder,
        );
        let payload = self.call_expr(
          span,
          self.member_expr(span, self.ident_expr(span, &recv), "pop"),
          Vec::new(),
        );
        let mut then_sink = Vec::new();
        let encoded = self.encode_some_value(span, &payload_ty, payload, &mut then_sink);
        then_sink.push(assign(self, encoded));
        self.push_if_else(
          span,
          non_empty,
          then_sink,
          vec![assign(self, self.undefined_expr(span))],
          sink,
        );
      },
      "find" | "findLast" => {
        let from_end = name == "findLast";
        let func = self.arg_value_expr(args, 0, span, body, map, sink);
        let index = self.fresh_temp();
        let elem = self.fresh_temp();
        let start = if from_end {
          Expression::new_binary_expression(
            span,
            self.length_of(span, self.ident_expr(span, &recv)),
            BinaryOperator::Subtraction,
            self.lower_number(span, "1"),
            &self.builder,
          )
        } else {
          self.lower_number(span, "0")
        };
        let init = ForStatementInit::VariableDeclaration(self.variable_declaration_boxed(
          span,
          VariableDeclarationKind::Let,
          &index,
          Some(start),
        ));
        let test = if from_end {
          Expression::new_binary_expression(
            span,
            self.ident_expr(span, &index),
            BinaryOperator::GreaterEqualThan,
            self.lower_number(span, "0"),
            &self.builder,
          )
        } else {
          Expression::new_binary_expression(
            span,
            self.ident_expr(span, &index),
            BinaryOperator::LessThan,
            self.length_of(span, self.ident_expr(span, &recv)),
            &self.builder,
          )
        };
        let update_target = SimpleAssignmentTarget::AssignmentTargetIdentifier(
          IdentifierReference::boxed(span, self.ident(&index), &self.builder),
        );
        let update = Expression::new_update_expression(
          span,
          if from_end {
            UpdateOperator::Decrement
          } else {
            UpdateOperator::Increment
          },
          false,
          update_target,
          &self.builder,
        );
        let mut loop_sink = Vec::new();
        let element = Expression::new_computed_member_expression(
          span,
          self.ident_expr(span, &recv),
          self.ident_expr(span, &index),
          false,
          &self.builder,
        );
        loop_sink.push(self.variable_statement(
          span,
          VariableDeclarationKind::Const,
          &elem,
          Some(element),
        ));
        // The callback receives `(element, index, array)` up to the
        // parameters it declares, plus the evidence argument when
        // its row needs one (as the array-hole loops do).
        let mut matched_args = vec![
          self.ident_expr(span, &elem),
          self.ident_expr(span, &index),
          self.ident_expr(span, &recv),
        ];
        let cb_id = Self::call_arg_expr(args, 0);
        let leading = cb_id.map_or(usize::MAX, |cb| self.array_callback_leading(body, cb));
        matched_args.truncate(leading);
        if cb_id.is_some_and(|cb| self.expr_needs_evidence(cb)) {
          matched_args.push(self.evidence_argument(span));
        }
        let matched = self.call_expr(span, func, matched_args);
        let encoded = self.encode_some_expr(span, &payload_ty, || self.ident_expr(span, &elem));
        let mut then_sink = vec![assign(self, encoded)];
        then_sink.push(Statement::new_break_statement(span, None, &self.builder));
        loop_sink.push(Statement::new_if_statement(
          span,
          matched,
          self.block_statement(span, then_sink),
          None,
          &self.builder,
        ));
        sink.push(Statement::new_for_statement(
          span,
          Some(init),
          Some(test),
          Some(update),
          self.block_statement(span, loop_sink),
          &self.builder,
        ));
      },
      _ => return None,
    }
    Some(self.ident_expr(span, &result))
  }

  /// A method call: `Type$name(receiver, …)` for a dot call (the
  /// receiver is emitted first), and the same shape for a qualified
  /// call (whose first written argument is the receiver already).
  pub fn lower_method_call(
    &mut self,
    parts: MethodCallParts<'_>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let MethodCallParts {
      call_id,
      callee_id,
      call,
      args,
      span,
    } = parts;
    let mode = self.call_mode(call_id, callee_id).unwrap_or(call.concrete);
    let variant_js = crate::emitter::variant_name(&call.js_name, mode, call.concrete);
    let callee = self.method_fn_expr(span, &variant_js, &call.module);
    let receiver = call
      .receiver
      .map(|object| self.lower_expr(body, map, object, sink));
    let skip_first = receiver.is_some();
    let saved_force = std::mem::replace(&mut self.force_bind_evidence, 0);
    let mut arguments = self.lower_call_args(body, map, args, sink, receiver);
    self.force_bind_evidence = saved_force;
    if self.poly_targets.contains_key(&callee_id.0) {
      self.adapt_call_args_to_mode(span, args, &mut arguments, skip_first, mode, sink);
    }
    self.append_bound_evidence(span, call_id, &mut arguments);
    self.append_evidence_argument(span, &mut arguments, self.callee_needs_evidence(callee_id));
    let call = Expression::new_call_expression(span, callee, None, arguments, false, &self.builder);
    self.delegate_call(span, call_id, callee_id, call)
  }

  /// A method used as a value: a bound member (`shape.area`) is an
  /// arrow forwarding its arguments after the receiver,
  /// `(...theirs) => Type$name(shape, …)`; a qualified path
  /// (`Shape::area`) is the plain module-level function. When the
  /// method's row needs evidence (ADR-0007), the forwarding arrow
  /// takes and forwards a trailing `$h` parameter, so the handler
  /// nearest the call supplies it; handing the value to JavaScript
  /// binds it there instead (ADR-0016).
  pub fn bound_method_value(
    &mut self,
    span: Span,
    id: ExprId,
    value: &togi_types::MethodValue,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let needs_evidence = self.expr_needs_evidence(id);
    let mode = self
      .alias_init_modes
      .get(&id.0)
      .copied()
      .or_else(|| self.slot_mode(id))
      .unwrap_or(value.concrete);
    let variant_js = crate::emitter::variant_name(&value.js_name, mode, value.concrete);
    // A bounded generic method's value forwards the evidence for
    // its instantiated types (computed where the receiver/type is
    // known, at this value site) between its explicit parameters
    // and any `$h` — captured by the forwarding arrow.
    let bound_specs = self.bound_values.get(&id.0).cloned();
    if value.receiver.is_none() && bound_specs.is_none() {
      return self.method_fn_expr(span, &variant_js, &value.module);
    }
    let receiver = value
      .receiver
      .map(|object| self.lower_expr(body, map, object, sink));
    let param_count = if value.receiver.is_none() {
      self
        .expr_types
        .get(&id.0)
        .map_or(value.arity, |ty| match ty.data() {
          togi_types::TypeData::Function { params, .. } => params.len(),
          _ => value.arity,
        })
    } else {
      value.arity
    };
    let mut names: Vec<String> = (0 .. param_count).map(|_| self.fresh_temp()).collect();
    if needs_evidence {
      names.push(self.evidence_name_after(None));
    }
    let formal = self.formal_params(&names, &[], span);
    let callee = self.method_fn_expr(span, &variant_js, &value.module);
    let mut arguments = ArenaVec::new_in(&self.builder);
    if let Some(receiver) = receiver {
      arguments.push(Argument::from(receiver));
    }
    for name in &names[.. param_count] {
      arguments.push(Argument::from(self.ident_expr(span, name)));
    }
    if let Some(specs) = &bound_specs {
      for (bound, ty) in specs {
        let evidence = self.bound_evidence_expr(span, *bound, ty);
        arguments.push(Argument::from(evidence));
      }
    }
    if needs_evidence {
      arguments.push(Argument::from(self.ident_expr(span, &names[param_count])));
    }
    let call = Expression::new_call_expression(span, callee, None, arguments, false, &self.builder);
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

  /// A call whose callee resolution classified as a constructor is a
  /// construction; anything else is a plain JavaScript call.
  /// Inlines an immediate call of a synthetic `$capture` closure
  /// (see [`Self::synthetic_capture_body`]) with one positional
  /// argument: the argument is evaluated once (into `sink`, or
  /// bound directly when it lowers to a plain identifier), then
  /// the closure body is lowered in its place. `None` — the
  /// ordinary call — for every other callee shape.
  pub fn try_inline_synthetic_call(
    &mut self,
    callee: ExprId,
    args: &[CallArg],
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let (param, inner) = self.synthetic_capture_body(body, callee)?;
    let [CallArg::Positional(arg)] = args else {
      return None;
    };
    let arg_span = span_of(map.expr_range(*arg));
    let value = self.lower_expr(body, map, *arg, sink);
    self.push_scope();
    self.bind_param_value(&param, value, arg_span, sink);
    let lowered = self.lower_expr(body, map, inner, sink);
    self.pop_scope();
    Some(lowered)
  }
}
