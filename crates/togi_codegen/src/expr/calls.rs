use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  ArrowFunctionBody,
  AssignmentOperator,
  BinaryOperator,
  Expression,
  LogicalOperator,
  Statement,
  VariableDeclarationKind,
};
use oxc_span::Span;
use togi_hir::{
  self,
  BinaryOp,
  Body,
  BodySourceMap,
  CallArg,
  Expr,
  ExprId,
  Param,
  ResolvedExpr,
  UnaryOp,
};

use crate::{
  capture::expr_escapes_enclosing_fn,
  emitter::{Emitter, binary_operator, span_of},
  expr::{collections::ConstructParts, special::MethodCallParts},
};

/// A built-in collection conversion path (ADR-0024): the `from`
/// forms copy, the `fromJsUnchecked` forms alias.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsConversion {
  ArrayFrom,
  MapFrom,
  ArrayFromJsUnchecked,
  MapFromJsUnchecked,
}

impl<'a> Emitter<'a> {
  pub fn lower_args(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    args: &[ExprId],
    sink: &mut Vec<Statement<'a>>,
    first: Option<Expression<'a>>,
  ) -> ArenaVec<'a, Argument<'a>> {
    let call_args: Vec<CallArg> = args.iter().map(|arg| CallArg::Positional(*arg)).collect();
    self.lower_call_args(body, map, &call_args, sink, first)
  }

  /// Argument lists of a plain (non-constructor) call. Named arguments
  /// on such a call carry a diagnostic, so emission never reaches
  /// them; their values lower positionally as a fallback.
  pub fn lower_call_args(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    args: &[CallArg],
    sink: &mut Vec<Statement<'a>>,
    first: Option<Expression<'a>>,
  ) -> ArenaVec<'a, Argument<'a>> {
    let mut arguments = ArenaVec::new_in(&self.builder);
    // Arguments lower into private sinks and flush in order (see
    // `lower_exprs_seq`), so a later argument's statements never run
    // before an earlier argument is evaluated. The piped `first`
    // value is operand zero: captured before any argument whose
    // lowering emitted statements.
    let first_id = args.first().map(|arg| match arg {
      CallArg::Spread(id) | CallArg::Positional(id) | CallArg::Named { value: id, .. } => *id,
    });
    let mut lowered: Vec<(Vec<Statement<'a>>, Expression<'a>, Option<Span>, bool)> = Vec::new();
    if let Some(first) = first {
      lowered.push((
        Vec::new(),
        first,
        first_id.map(|id| span_of(map.expr_range(id))),
        false,
      ));
    }
    for arg in args {
      match arg {
        CallArg::Spread(value_id) => {
          let arg_span = span_of(map.expr_range(*value_id));
          let (value, stmts) = {
            let mut private: Vec<Statement<'a>> = Vec::new();
            let value = self.lower_expr(body, map, *value_id, &mut private);
            // The callee may keep the value, and later nested writes
            // must not show in it.
            let value = self.clone_for_nested_write(body, arg_span, *value_id, value);
            (value, private)
          };
          lowered.push((stmts, value, Some(arg_span), true));
        },
        CallArg::Positional(value_id)
        | CallArg::Named {
          value: value_id, ..
        } => {
          let arg_span = span_of(map.expr_range(*value_id));
          let (value, stmts) = {
            let mut private: Vec<Statement<'a>> = Vec::new();
            let value = self.lower_expr(body, map, *value_id, &mut private);
            // The callee may keep the value, and later nested writes
            // must not show in it.
            let value = self.clone_for_nested_write(body, arg_span, *value_id, value);
            (value, private)
          };
          lowered.push((stmts, value, Some(arg_span), false));
        },
      }
    }
    let later_stmts: Vec<bool> = lowered
      .iter()
      .enumerate()
      .map(|(index, _)| {
        lowered[index + 1 ..]
          .iter()
          .any(|(stmts, _, _, _)| !stmts.is_empty())
      })
      .collect();
    for (index, (mut stmts, value, span, spread)) in lowered.into_iter().enumerate() {
      sink.append(&mut stmts);
      let value =
        if later_stmts[index] && !Self::is_temp_ident(&value) && !Self::is_literal_expr(&value) {
          let span = span.unwrap_or_default();
          self.capture_expr_temp(span, value, sink)
        } else {
          value
        };
      if spread {
        arguments.push(Argument::new_spread_element(
          span.unwrap_or_default(),
          value,
          &self.builder,
        ));
      } else {
        arguments.push(Argument::from(value));
      }
    }
    arguments
  }

  pub fn lower_ternary(
    &mut self,
    id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let (condition, then_tail, else_branch) = self.ternary_parts(body, id)?;
    let span = span_of(map.expr_range(id));
    // Each part lowers into a private sink. A part whose lowering
    // emitted statements (a `match`, a `Ref.set`, an invariant
    // check, an `arg_temp`) cannot ride the shared `sink`: those
    // statements would run unconditionally before the conditional
    // even when their branch is untaken. Pure parts keep the
    // inline conditional; any statement-emitting part switches the
    // whole ternary to a result temporary assigned inside real
    // `if`/`else` blocks, so untaken branches never execute.
    let mut cond_sink: Vec<Statement<'a>> = Vec::new();
    let test = self.lower_expr(body, map, condition, &mut cond_sink);
    let mut then_sink: Vec<Statement<'a>> = Vec::new();
    let consequent = self.lower_expr(body, map, then_tail, &mut then_sink);
    let mut else_sink: Vec<Statement<'a>> = Vec::new();
    let alternate = match else_branch {
      None => self.ident_expr(span, "undefined"),
      Some(else_id) => match body.exprs.get(else_id.index()) {
        Some(Expr::Block { .. }) => {
          let tail = Self::branch_tail(body, else_id)?;
          self.lower_expr(body, map, tail, &mut else_sink)
        },
        Some(Expr::If { .. }) => self.lower_ternary(else_id, body, map, &mut else_sink)?,
        _ => return None,
      },
    };
    if cond_sink.is_empty() && then_sink.is_empty() && else_sink.is_empty() {
      return Some(Expression::new_conditional_expression(
        span,
        test,
        consequent,
        alternate,
        &self.builder,
      ));
    }
    sink.append(&mut cond_sink);
    let temp = self.fresh_temp();
    sink.push(self.declare_temp(span, &temp));
    then_sink.push(self.assign_to(span, &temp, consequent));
    else_sink.push(self.assign_to(span, &temp, alternate));
    let alternate_stmt = self.else_statement(span, else_sink);
    sink.push(Statement::new_if_statement(
      span,
      test,
      self.block_statement(span, then_sink),
      Some(alternate_stmt),
      &self.builder,
    ));
    Some(self.ident_expr(span, &temp))
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per pipe shape, like the shadow pipe emitter"
  )]
  pub fn lower_pipe_expr(
    &mut self,
    left: ExprId,
    right: ExprId,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    if let Expr::Call { callee, args, .. } = body.expr(right).clone() {
      {
        let mut all_args = vec![CallArg::Positional(left)];
        all_args.extend(args.iter().cloned());
        if let Some(expr) = self.try_lower_int_from(callee, &all_args, span, body, map, sink) {
          return expr;
        }
        if let Some(expr) =
          self.try_lower_ieee_equals(right, callee, &all_args, span, body, map, sink)
        {
          return expr;
        }
        if let Some(expr) = self.try_lower_int_div(right, callee, &all_args, span, body, map, sink)
        {
          return expr;
        }
      }
      if let Some(target) = self.ctor_of_expr(callee).cloned() {
        let mut all_args = vec![CallArg::Positional(left)];
        all_args.extend(args);
        return self.lower_construct(
          ConstructParts {
            target: &target,
            args: &all_args,
            span,
            call_id: Some(right),
          },
          body,
          map,
          sink,
        );
      }
      if let Some(call) = self.method_calls.get(&right.0).cloned() {
        let mut all_args = vec![CallArg::Positional(left)];
        all_args.extend(args);
        return self.lower_method_call(
          MethodCallParts {
            call_id: right,
            callee_id: callee,
            call: &call,
            args: &all_args,
            span,
          },
          body,
          map,
          sink,
        );
      }
      let saved_callee = self.callee.replace(callee);
      let named_mode = self.call_mode(right, callee);
      let lowered_callee = named_mode
        .and_then(|mode| self.ns_named_callee_expr(span, callee, body, map, sink, mode))
        .or_else(|| named_mode.and_then(|mode| self.named_callee_expr(span, callee, mode)))
        .unwrap_or_else(|| self.lower_callee_seq(callee, body, map, sink));
      self.callee = saved_callee;
      let first = self.lower_expr(body, map, left, sink);
      let first = self.clone_for_nested_write(body, span_of(map.expr_range(left)), left, first);
      let mut arguments = self.lower_call_args(body, map, &args, sink, Some(first));
      if self.poly_targets.contains_key(&callee.0)
        && let Some(mode) = named_mode
      {
        self.adapt_call_args_to_mode(span, &args, &mut arguments, true, mode, sink);
      }
      self.append_evidence_argument(span, &mut arguments, self.callee_needs_evidence(callee));
      let call = Expression::new_call_expression(
        span,
        lowered_callee,
        None,
        arguments,
        false,
        &self.builder,
      );
      self.delegate_call(span, right, callee, call)
    } else if let Some((param, inner)) = self.synthetic_capture_body(body, right) {
      let first = self.lower_expr(body, map, left, sink);
      let first = self.clone_for_nested_write(body, span_of(map.expr_range(left)), left, first);
      self.push_scope();
      self.bind_param_value(&param, first, span, sink);
      let value = self.lower_expr(body, map, inner, sink);
      self.pop_scope();
      value
    } else if self.is_int_from_path_expr(right, body) {
      let temp = self.fresh_temp();
      let value_span = span_of(map.expr_range(left));
      let value = self.lower_expr(body, map, left, sink);
      sink.push(self.variable_statement(
        value_span,
        VariableDeclarationKind::Const,
        &temp,
        Some(value),
      ));
      self.int_from_ternary(
        span,
        self.ident_expr(span, &temp),
        self.ident_expr(span, &temp),
      )
    } else if let Some(expr) = self.try_lower_ieee_pipe(left, right, span, body, map, sink) {
      expr
    } else if let Some(expr) = self.try_lower_int_div_pipe(left, right, span, body, map, sink) {
      expr
    } else {
      let saved_callee = self.callee.replace(right);
      let lowered_callee = self.lower_callee_seq(right, body, map, sink);
      self.callee = saved_callee;
      let first = self.lower_expr(body, map, left, sink);
      let first = self.clone_for_nested_write(body, span_of(map.expr_range(left)), left, first);
      let mut arguments = self.lower_args(body, map, &[], sink, Some(first));
      self.append_evidence_argument(span, &mut arguments, self.callee_needs_evidence(right));
      let call = Expression::new_call_expression(
        span,
        lowered_callee,
        None,
        arguments,
        false,
        &self.builder,
      );
      self.delegate_call(span, right, right, call)
    }
  }

  pub fn lower_binary_expr(
    &mut self,
    id: ExprId,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let Expr::Binary { op, left, right } = body.expr(id).clone() else {
      return Expression::new_null_literal(span, &self.builder);
    };
    match op {
      BinaryOp::Equal | BinaryOp::NotEqual => self.lower_equality(id, body, map, sink),
      BinaryOp::And | BinaryOp::Or => {
        // The right operand lowers into a private sink: statements
        // it emits must run only when the left operand does not
        // short-circuit. Pure right operands keep the inline
        // logical expression; statement-emitting ones become a
        // result temporary assigned inside a real branch, with the
        // left value captured first (it is the result on the
        // short-circuit path and must be evaluated exactly once).
        let mut left_sink: Vec<Statement<'a>> = Vec::new();
        let left_expr = self.lower_expr(body, map, left, &mut left_sink);
        let mut right_sink: Vec<Statement<'a>> = Vec::new();
        let right_expr = self.lower_expr(body, map, right, &mut right_sink);
        let logical = if op == BinaryOp::And {
          LogicalOperator::And
        } else {
          LogicalOperator::Or
        };
        if right_sink.is_empty() {
          sink.append(&mut left_sink);
          return Expression::new_logical_expression(
            span,
            left_expr,
            logical,
            right_expr,
            &self.builder,
          );
        }
        sink.append(&mut left_sink);
        let left_span = span_of(map.expr_range(left));
        let left_temp = self.capture_expr_temp(left_span, left_expr, sink);
        let temp = self.fresh_temp();
        sink.push(self.declare_temp(span, &temp));
        // `capture_expr_temp` returned the temporary reference;
        // recover its name for the branch tests/assignments.
        let left_name = match &left_temp {
          Expression::Identifier(reference) => reference.name.as_str().to_owned(),
          _ => unreachable!("capture_expr_temp returns an identifier"),
        };
        let left_id = self.ident_expr(left_span, &left_name);
        let build_if = |emitter: &Self,
                        test: Expression<'a>,
                        first: Vec<Statement<'a>>,
                        second: Vec<Statement<'a>>| {
          Statement::new_if_statement(
            span,
            test,
            emitter.block_statement(span, first),
            Some(emitter.else_statement(span, second)),
            &emitter.builder,
          )
        };
        if op == BinaryOp::And {
          right_sink.push(self.assign_to(span, &temp, right_expr));
          let else_sink = vec![self.assign_to(span, &temp, self.ident_expr(left_span, &left_name))];
          sink.push(build_if(self, left_id, right_sink, else_sink));
        } else {
          let then_sink = vec![self.assign_to(span, &temp, self.ident_expr(left_span, &left_name))];
          right_sink.push(self.assign_to(span, &temp, right_expr));
          sink.push(build_if(self, left_id, then_sink, right_sink));
        }
        self.ident_expr(span, &temp)
      },
      _ => {
        let mut lowered = self
          .lower_exprs_seq(&[left, right], body, map, sink)
          .into_iter();
        let (left, right) = (
          lowered.next().expect("two operands lowered"),
          lowered.next().expect("two operands lowered"),
        );
        Expression::new_binary_expression(span, left, binary_operator(op), right, &self.builder)
      },
    }
  }

  /// Evaluates call argument `index` once into a temporary
  /// declared in `sink` (before any branch the method emits, so
  /// eager arguments stay eager and closures are created once),
  /// and returns the temporary's name.
  pub fn arg_temp(
    &mut self,
    args: &[CallArg],
    index: usize,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> String {
    let temp = self.fresh_temp();
    let (value_span, value) = match args.get(index) {
      Some(CallArg::Positional(id) | CallArg::Named { value: id, .. }) => {
        let arg_span = span_of(map.expr_range(*id));
        (arg_span, self.lower_expr(body, map, *id, sink))
      },
      _ => (span, self.undefined_expr(span)),
    };
    sink.push(self.variable_statement(
      value_span,
      VariableDeclarationKind::Const,
      &temp,
      Some(value),
    ));
    temp
  }

  /// The `index`-th call argument's expression, positional or named.
  pub fn call_arg_expr(args: &[CallArg], index: usize) -> Option<ExprId> {
    match args.get(index) {
      Some(CallArg::Positional(id) | CallArg::Named { value: id, .. }) => Some(*id),
      _ => None,
    }
  }

  /// Binds `param` in the innermost scope (pushed by the caller) to
  /// the already-evaluated `value`: directly when it is a plain
  /// identifier and the parameter is immutable (reads stay reads),
  /// otherwise through a fresh temporary declared in `sink` first
  /// (evaluated exactly once, and mutable parameters keep a binding
  /// of their own to assign).
  pub fn bind_param_value(
    &mut self,
    param: &Param,
    value: Expression<'a>,
    span: Span,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let js = match &value {
      Expression::Identifier(reference) if !param.mutable => reference.name.as_str().to_owned(),
      _ => {
        let temp = self.fresh_temp();
        let kind = if param.mutable {
          VariableDeclarationKind::Let
        } else {
          VariableDeclarationKind::Const
        };
        sink.push(self.variable_statement(span, kind, &temp, Some(value)));
        temp
      },
    };
    if let Some(scope) = self.scopes.last_mut() {
      scope.js_names.insert(js.clone());
      scope.map.insert(param.name.clone(), js);
    }
  }

  /// The entry-copy shape for an inlined combinator parameter,
  /// gated like a fn/closure parameter: records/structs copy
  /// unconditionally, collections only when `mut`. The shape comes
  /// from the closure's resolved parameter type (or the payload
  /// type `payload_ty` when that is uninformative), falling back to
  /// how the closure body uses an unannotated parameter.
  pub fn combinator_entry_kind(
    &self,
    body: &Body,
    param: &Param,
    resolved_ty: Option<&togi_types::Type>,
    payload_ty: Option<&togi_types::Type>,
    closure_body: ExprId,
  ) -> Option<crate::stmt::CollectionClone> {
    use crate::stmt::CollectionClone;

    let mut kind = self.param_entry_kind(body, param, resolved_ty, Some(closure_body));
    if kind.is_none()
      && let Some(payload_ty) = payload_ty
    {
      kind = self.clone_kind_of_type(payload_ty);
    }
    match kind {
      Some(CollectionClone::Record) => kind,
      Some(_) if param.mutable => kind,
      _ => None,
    }
  }

  /// [`Self::bind_param_value`] with the entry copy an inlined
  /// combinator closure owes its parameter (see
  /// [`Self::combinator_entry_kind`]): the value is evaluated once
  /// into a source temporary, then bound as a null-guarded shallow
  /// copy, so mutating the parameter never clobbers the value the
  /// combinator read it from (the receiver's payload).
  pub fn bind_param_value_copied(
    &mut self,
    param: &Param,
    value: Expression<'a>,
    span: Span,
    sink: &mut Vec<Statement<'a>>,
    kind: Option<crate::stmt::CollectionClone>,
    ty: Option<&togi_types::Type>,
  ) {
    let Some(kind) = kind else {
      self.bind_param_value(param, value, span, sink);
      return;
    };
    let source = self.fresh_temp();
    sink.push(self.variable_statement(span, VariableDeclarationKind::Const, &source, Some(value)));
    let cloned = self.clone_value_typed(span, ty, kind, self.ident_expr(span, &source));
    let not_null = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &source),
      BinaryOperator::Inequality,
      Expression::new_null_literal(span, &self.builder),
      &self.builder,
    );
    let copied = Expression::new_conditional_expression(
      span,
      not_null,
      cloned,
      self.ident_expr(span, &source),
      &self.builder,
    );
    let temp = self.fresh_temp();
    let decl_kind = if param.mutable {
      VariableDeclarationKind::Let
    } else {
      VariableDeclarationKind::Const
    };
    sink.push(self.variable_statement(span, decl_kind, &temp, Some(copied)));
    if let Some(scope) = self.scopes.last_mut() {
      scope.js_names.insert(temp.clone());
      scope.map.insert(param.name.clone(), temp);
    }
  }

  /// `xs.map(cb)` / `xs.filter(cb)` with an effect-variable
  /// callback inside a polymorphic function (the `gf_a` repro form):
  /// in a non-plain variant the native method would collect
  /// generators/promises, so the loop is inlined and the callback
  /// is applied with the variant's convention. The plain variant
  /// and concrete-declared callbacks keep the native method
  /// (effectful `Array` methods are ticket 04's work).
  #[allow(clippy::too_many_lines, reason = "the inline loop built in one pass")]
  pub fn try_lower_array_hom_loop(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    use oxc_ast::ast::{
      BinaryOperator,
      ForStatementInit,
      IdentifierReference,
      SimpleAssignmentTarget,
      UpdateOperator,
    };
    let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()).cloned() else {
      return None;
    };
    if !matches!(name.as_str(), "map" | "filter") || args.len() != 1 {
      return None;
    }
    let cb = Self::call_arg_expr(args, 0)?;
    let vc = self.value_conventions.get(&cb.0).copied()?;
    if !vc.own.enclosing {
      return None;
    }
    let mode = vc.own.effective(self.variant);
    if mode == togi_types::ConcreteMode::Direct {
      return None;
    }
    let receiver_ty = self.expr_types.get(&object.0)?;
    let is_array =
      matches!(receiver_ty.data(), togi_types::TypeData::Array(_)) || receiver_ty.is_js_array();
    if !is_array {
      return None;
    }
    let span = span_of(map.expr_range(id));
    let recv = self.fresh_temp();
    let recv_value = self.lower_expr(body, map, object, sink);
    sink.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &recv,
      Some(recv_value),
    ));
    let cb_temp = self.fresh_temp();
    let cb_value = self.lower_expr(body, map, cb, sink);
    sink.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &cb_temp,
      Some(cb_value),
    ));
    let result = self.fresh_temp();
    sink.push(self.variable_statement(
      span,
      VariableDeclarationKind::Let,
      &result,
      Some(Expression::new_array_expression(
        span,
        ArenaVec::new_in(&self.builder),
        &self.builder,
      )),
    ));
    let index = self.fresh_temp();
    let init = ForStatementInit::VariableDeclaration(self.variable_declaration_boxed(
      span,
      VariableDeclarationKind::Let,
      &index,
      Some(self.lower_number(span, "0")),
    ));
    let test = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &index),
      BinaryOperator::LessThan,
      self.length_of(span, self.ident_expr(span, &recv)),
      &self.builder,
    );
    let update_target = SimpleAssignmentTarget::AssignmentTargetIdentifier(
      IdentifierReference::boxed(span, self.ident(&index), &self.builder),
    );
    let update = Expression::new_update_expression(
      span,
      UpdateOperator::Increment,
      false,
      update_target,
      &self.builder,
    );
    let elem = self.fresh_temp();
    let element = Expression::new_computed_member_expression(
      span,
      self.ident_expr(span, &recv),
      self.ident_expr(span, &index),
      false,
      &self.builder,
    );
    let mut loop_body: Vec<Statement<'a>> =
      vec![self.variable_statement(span, VariableDeclarationKind::Const, &elem, Some(element))];
    let mut cb_args: Vec<Expression<'a>> = vec![
      self.ident_expr(span, &elem),
      self.ident_expr(span, &index),
      self.ident_expr(span, &recv),
    ];
    if vc.own_needs_evidence {
      cb_args.push(self.evidence_argument(span));
    }
    let call = self.call_expr(span, self.ident_expr(span, &cb_temp), cb_args);
    let applied = match mode {
      togi_types::ConcreteMode::Async =>
        Expression::new_await_expression(span, call, &self.builder),
      togi_types::ConcreteMode::Gen => self.yield_expr(span, true, call),
      togi_types::ConcreteMode::AsyncGen =>
        if self.in_async_gen {
          self.yield_expr(span, true, call)
        } else {
          self.yield_expr(span, false, self.ctl_async_gen_object(span, call))
        },
      togi_types::ConcreteMode::Direct => call,
    };
    let push_elem = self.call_expr(
      span,
      self.member_expr(span, self.ident_expr(span, &result), "push"),
      vec![self.ident_expr(span, &elem)],
    );
    if name == "map" {
      let pushed = self.call_expr(
        span,
        self.member_expr(span, self.ident_expr(span, &result), "push"),
        vec![applied],
      );
      let _ = push_elem;
      loop_body.push(Statement::new_expression_statement(
        span,
        pushed,
        &self.builder,
      ));
    } else {
      loop_body.push(Statement::new_if_statement(
        span,
        applied,
        self.block_statement(span, vec![Statement::new_expression_statement(
          span,
          push_elem,
          &self.builder,
        )]),
        None,
        &self.builder,
      ));
    }
    sink.push(Statement::new_for_statement(
      span,
      Some(init),
      Some(test),
      Some(update),
      self.block_statement(span, loop_body),
      &self.builder,
    ));
    Some(self.ident_expr(span, &result))
  }

  /// The literal closure passed as argument 0 of an intrinsic
  /// combinator, when its body can be emitted inline in the branch
  /// that would have called it: simple identifier parameters only
  /// (no destructuring patterns), no construct tied to the closure
  /// as a function (`return`, `?`, `.await`, a loop-escaping
  /// `break`/`continue`), and evidence either unused or already in
  /// scope under the same variable the arrow would capture.
  pub fn combinator_closure(
    &self,
    args: &[CallArg],
    expected_params: usize,
    body: &Body,
  ) -> Option<(Vec<Param>, ExprId, Option<Vec<togi_types::Type>>)> {
    let id = Self::call_arg_expr(args, 0)?;
    let Expr::Closure {
      params,
      body: inner,
      ..
    } = body.exprs.get(id.index())?
    else {
      return None;
    };
    if params.len() != expected_params || params.iter().any(|param| param.pattern.is_some()) {
      return None;
    }
    if (self.expr_needs_evidence(id) && self.evidence.is_none())
      || expr_escapes_enclosing_fn(body, *inner, 0, 0)
    {
      return None;
    }
    Some((params.clone(), *inner, self.closure_param_types(id)))
  }

  /// The body of `id` when it is a synthetic `$capture` closure (the
  /// `_` placeholder lift and `>>` compositions, ADR-0008) a call to
  /// it can inline: one immutable `$capture` parameter, and the same
  /// escaping-construct and evidence conditions as
  /// [`Self::combinator_closure`].
  pub fn synthetic_capture_body(&self, body: &Body, id: ExprId) -> Option<(Param, ExprId)> {
    let Expr::Closure {
      params,
      body: inner,
      ..
    } = body.exprs.get(id.index())?
    else {
      return None;
    };
    let [param] = params.as_slice() else {
      return None;
    };
    if param.name != "$capture" || param.pattern.is_some() || param.mutable {
      return None;
    }
    if (self.expr_needs_evidence(id) && self.evidence.is_none())
      || expr_escapes_enclosing_fn(body, *inner, 0, 0)
    {
      return None;
    }
    Some((param.clone(), *inner))
  }

  /// The default-value argument of `unwrapOr`. A literal (or a plain
  /// name, whose read is side-effect free) is lowered straight into
  /// the conditional that consumes it — no temporary for `0`; any
  /// other argument keeps the eager temporary of [`Self::arg_temp`],
  /// evaluated once before the branch.
  pub fn unwrap_default_expr(
    &mut self,
    args: &[CallArg],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let Some(id) = Self::call_arg_expr(args, 0) else {
      return self.undefined_expr(span);
    };
    let expr = body.exprs.get(id.index());
    let negated_number = matches!(expr, Some(Expr::Unary { op: UnaryOp::Negate, arg })
      if matches!(body.exprs.get(arg.index()), Some(Expr::NumberLiteral(_))));
    let direct = negated_number
      || matches!(
        expr,
        Some(
          Expr::StringLiteral(_) | Expr::NumberLiteral(_) | Expr::BooleanLiteral(_) | Expr::Name(_)
        )
      );
    if direct {
      self.lower_expr(body, map, id, sink)
    } else {
      let temp = self.arg_temp(args, 0, span, body, map, sink);
      self.ident_expr(span, &temp)
    }
  }

  /// Lowers the built-in `Int::from(x)` (ADR-0017) to
  /// `Number.isSafeInteger(x) ? x : undefined`. A plain name or
  /// literal is lowered twice (it is pure to read); anything else
  /// goes through a temporary declared in `sink`, so `x` is
  /// evaluated exactly once. `None` for any other callee (a
  /// user-defined `Int::from` method records a classification).
  pub fn try_lower_int_from(
    &mut self,
    callee: ExprId,
    args: &[CallArg],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    if self.expr_resolved.contains_key(&callee.0) {
      return None;
    }
    let Expr::Path(segments) = body.exprs.get(callee.index())? else {
      return None;
    };
    if !(segments.len() == 2 && segments[0] == "Int" && segments[1] == "from") {
      return None;
    }
    // A spread argument (`Int::from(...xs)`) lowers cleanly over
    // the spread expression itself rather than falling through to
    // a call of `null` (R1-2).
    let spread_owned: Vec<CallArg>;
    let args = match args.first() {
      Some(CallArg::Spread(inner)) => {
        spread_owned = vec![CallArg::Positional(*inner)];
        &spread_owned
      },
      _ => args,
    };
    let arg_id = Self::call_arg_expr(args, 0)?;
    let direct = matches!(
      body.exprs.get(arg_id.index()),
      Some(
        Expr::Name(_) | Expr::StringLiteral(_) | Expr::NumberLiteral(_) | Expr::BooleanLiteral(_)
      )
    ) || matches!(body.exprs.get(arg_id.index()), Some(Expr::Unary { op: UnaryOp::Negate, arg })
        if matches!(body.exprs.get(arg.index()), Some(Expr::NumberLiteral(_))));
    let (first, second) = if direct {
      (
        self.lower_expr(body, map, arg_id, sink),
        self.lower_expr(body, map, arg_id, sink),
      )
    } else {
      let temp = self.arg_temp(args, 0, span, body, map, sink);
      (self.ident_expr(span, &temp), self.ident_expr(span, &temp))
    };
    Some(self.int_from_ternary(span, first, second))
  }

  /// `Number.isSafeInteger(first) ? second : undefined` (ADR-0017).
  pub fn int_from_ternary(
    &self,
    span: Span,
    first: Expression<'a>,
    second: Expression<'a>,
  ) -> Expression<'a> {
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::from(first));
    let test = Expression::new_call_expression(
      span,
      self.member_expr(span, self.ident_expr(span, "Number"), "isSafeInteger"),
      None,
      arguments,
      false,
      &self.builder,
    );
    Expression::new_conditional_expression(
      span,
      test,
      second,
      self.undefined_expr(span),
      &self.builder,
    )
  }

  /// Whether expression `id` is the built-in `Ref::new` path with
  /// no resolution classification of its own.
  pub fn is_ref_new_path_expr(&self, id: ExprId, body: &Body) -> bool {
    if self.expr_resolved.contains_key(&id.0) {
      return false;
    }
    matches!(
      body.exprs.get(id.index()),
      Some(Expr::Path(segments)) if segments.len() == 2 && segments[0] == "Ref" && segments[1] == "new"
    )
  }

  /// Lowers the built-in `Ref::new(v)` to `{ value: v }`. `None`
  /// for any other callee (a user-defined `Ref::new` method records
  /// a classification and wins).
  pub fn try_lower_ref_new(
    &mut self,
    callee: ExprId,
    args: &[CallArg],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    if !self.is_ref_new_path_expr(callee, body) {
      return None;
    }
    let arg_id = Self::call_arg_expr(args, 0)?;
    let arg_span = span_of(map.expr_range(arg_id));
    let value = self.lower_expr(body, map, arg_id, sink);
    // Value semantics: the cell owns a shallow copy of a collection
    // argument, so later mutation of the source cannot alias it.
    let value = self.maybe_clone_collection(body, arg_span, arg_id, value);
    Some(self.make_object(span, vec![("value".to_owned(), value)]))
  }

  /// The shallow-copy shape of a `Ref<T>` cell's contents: when
  /// `T` is a native collection or a plain-object record, values
  /// crossing the cell boundary (read by `get`, written by `set` /
  /// `update`) copy so the cell never aliases the caller's value.
  pub fn ref_inner_clone_kind(&self, object: ExprId) -> Option<crate::stmt::CollectionClone> {
    self
      .expr_types
      .get(&object.0)
      .and_then(togi_types::Type::ref_inner)
      .and_then(|inner| self.clone_kind_of_type(&inner))
  }

  /// The shallow-copy shape of a type `ty`: a native collection or
  /// a plain-object record, `None` otherwise.
  pub fn clone_kind_of_type(&self, ty: &togi_types::Type) -> Option<crate::stmt::CollectionClone> {
    use crate::stmt::CollectionClone;
    match ty.data() {
      togi_types::TypeData::Array(_) => Some(CollectionClone::Array),
      togi_types::TypeData::Map(..) => Some(CollectionClone::Map),
      togi_types::TypeData::Set(_) => Some(CollectionClone::Set),
      _ if self.type_is_plain_object_record(ty) => Some(CollectionClone::Record),
      // A tuple, or a newtype or `Option` around a collection.
      _ if self.nested_writes && self.is_copyable_type(ty, 0) => Some(CollectionClone::Array),
      _ => None,
    }
  }

  /// The shallow-copy shape for a `Ref::get` result: the cell's
  /// inner shape (see [`Self::ref_inner_clone_kind`]), falling back
  /// to the call's inferred type.
  pub fn ref_get_clone_kind(
    &self,
    id: ExprId,
    object: ExprId,
  ) -> Option<crate::stmt::CollectionClone> {
    self.ref_inner_clone_kind(object).or_else(|| {
      self
        .expr_types
        .get(&id.0)
        .and_then(|ty| self.clone_kind_of_type(ty))
    })
  }

  /// Whether a `Member`/`Index` read result at `result` is a pure
  /// scalar read that cannot alias the `Ref` cell's mutable
  /// contents: a scalar type (`Int`/`Float`/`Bool`/`String`/…), its
  /// literal, or a nominal (e.g. a one-field newtype over a scalar)
  /// that is neither copyable nor clone-shaped. Collection, record,
  /// tuple, function, extern and wider results are excluded, so a
  /// read whose value could escape and be mutated keeps the clone.
  fn ref_get_pure_read_result(&self, result: ExprId) -> bool {
    use togi_types::TypeData;
    let Some(ty) = self.expr_types.get(&result.0) else {
      return false;
    };
    match ty.data() {
      TypeData::Bool
      | TypeData::Number
      | TypeData::Int
      | TypeData::BigInt
      | TypeData::Str
      | TypeData::Unit
      | TypeData::Literal(_) => true,
      TypeData::Nominal { .. } =>
        !self.is_copyable_type(ty, 0) && self.clone_kind_of_type(ty).is_none(),
      _ => false,
    }
  }

  /// The receiver of a built-in `Ref::get()` call at `object` when
  /// a `Member`/`Index` read at `result` on that call is a pure
  /// scalar read: same predicates as [`Self::try_lower_ref_method`]
  /// (no recorded method call, `get` member, core `Ref` receiver,
  /// no arguments) plus a provably pure result type. Anything else
  /// (bare `get()` binding/returning/storing, a collection or
  /// record read, an unknown or mutating method receiver) returns
  /// `None` and keeps the cloning `get()` lowering.
  pub fn ref_get_pure_receiver(
    &self,
    object: ExprId,
    result: ExprId,
    body: &Body,
  ) -> Option<ExprId> {
    if super::ref_get_peephole_suppressed() {
      return None;
    }
    if self.method_calls.contains_key(&object.0) {
      return None;
    }
    if !self.ref_get_pure_read_result(result) {
      return None;
    }
    let Expr::Call { callee, args, .. } = body.exprs.get(object.index())? else {
      return None;
    };
    if !args.is_empty() {
      return None;
    }
    let Expr::Member {
      object: receiver,
      name,
    } = body.exprs.get(callee.index())?
    else {
      return None;
    };
    if name != "get" {
      return None;
    }
    let is_ref = self
      .expr_types
      .get(&receiver.0)
      .is_some_and(togi_types::Type::is_ref);
    is_ref.then_some(*receiver)
  }

  /// Lowers the built-in `Ref<T>` methods: `r.get()` to `r.value`,
  /// `r.set(v)` to a `r.value = v` statement, and `r.update(f)` to
  /// `r.value = f(r.value)`; `set`/`update` yield `undefined`.
  /// `None` for any other call (a user method of the same name on
  /// another receiver records a method call and wins, and the
  /// receiver's inferred type must be the core `Ref`).
  #[allow(
    clippy::too_many_arguments,
    reason = "the call context bundled like the other call lowerings"
  )]
  pub fn try_lower_ref_method(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    if self.method_calls.contains_key(&id.0) {
      return None;
    }
    let Expr::Member { object, name } = body.exprs.get(callee.index())?.clone() else {
      return None;
    };
    if !matches!(name.as_str(), "get" | "set" | "update") {
      return None;
    }
    let is_ref = self
      .expr_types
      .get(&object.0)
      .is_some_and(togi_types::Type::is_ref);
    if !is_ref {
      return None;
    }
    match name.as_str() {
      "get" => {
        let receiver = self.lower_expr(body, map, object, sink);
        let value = self.member_expr(span, receiver, "value");
        // A collection read out of the cell is shallow-copied, so
        // mutating the result never mutates the cell's contents.
        let clone_kind = self.ref_get_clone_kind(id, object);
        let ty = self
          .expr_types
          .get(&object.0)
          .and_then(togi_types::Type::ref_inner)
          .or_else(|| self.expr_types.get(&id.0).cloned());
        Some(match clone_kind {
          Some(kind) => self.clone_value_typed(span, ty.as_ref(), kind, value),
          None => value,
        })
      },
      "set" => {
        let arg_id = Self::call_arg_expr(args, 0)?;
        let arg_span = span_of(map.expr_range(arg_id));
        let receiver = self.lower_expr(body, map, object, sink);
        let value = self.lower_expr(body, map, arg_id, sink);
        let value = self.maybe_clone_collection(body, arg_span, arg_id, value);
        let assign = Expression::new_assignment_expression(
          span,
          AssignmentOperator::Assign,
          self.assignment_target(span, self.member_expr(span, receiver, "value")),
          value,
          &self.builder,
        );
        sink.push(Statement::new_expression_statement(
          span,
          assign,
          &self.builder,
        ));
        Some(self.undefined_expr(span))
      },
      _ => {
        let arg_id = Self::call_arg_expr(args, 0)?;
        // A non-trivial receiver (`make().update(f)`) is evaluated
        // once into a temporary; lowering it twice would call it
        // twice. A plain name read is pure and stays inline.
        let receiver_temp = if matches!(body.exprs.get(object.index()), Some(Expr::Name(_))) {
          None
        } else {
          let temp = self.fresh_temp();
          let receiver_value = self.lower_expr(body, map, object, sink);
          sink.push(self.variable_statement(
            span,
            VariableDeclarationKind::Const,
            &temp,
            Some(receiver_value),
          ));
          Some(temp)
        };
        let receiver = match &receiver_temp {
          Some(temp) => self.ident_expr(span, temp),
          None => self.lower_expr(body, map, object, sink),
        };
        let receiver_read = match &receiver_temp {
          Some(temp) => self.ident_expr(span, temp),
          None => self.lower_expr(body, map, object, sink),
        };
        let read_back = self.member_expr(span, receiver_read, "value");
        let func = self.lower_expr(body, map, arg_id, sink);
        let new_value = self.call_expr(span, func, vec![read_back]);
        // Like `set`, the assigned result is cloned when the cell's
        // contents are a collection/record, so the cell never
        // aliases a value the closure returned (or read back).
        let inner_ty = self
          .expr_types
          .get(&object.0)
          .and_then(togi_types::Type::ref_inner);
        let new_value = match self.ref_inner_clone_kind(object) {
          Some(kind) => self.clone_value_typed(span, inner_ty.as_ref(), kind, new_value),
          None => new_value,
        };
        let assign = Expression::new_assignment_expression(
          span,
          AssignmentOperator::Assign,
          self.assignment_target(span, self.member_expr(span, receiver, "value")),
          new_value,
          &self.builder,
        );
        sink.push(Statement::new_expression_statement(
          span,
          assign,
          &self.builder,
        ));
        Some(self.undefined_expr(span))
      },
    }
  }

  /// The built-in collection conversion expression `id` names
  /// (`Array::from` / `Map::from` copies, `…::fromJsUnchecked`
  /// aliases; ADR-0024), `None` for any other path or a path with
  /// a resolution classification of its own.
  pub fn js_conversion_path_expr(&self, id: ExprId, body: &Body) -> Option<JsConversion> {
    if self.expr_resolved.contains_key(&id.0) {
      return None;
    }
    match body.exprs.get(id.index()) {
      Some(Expr::Path(segments)) if segments.len() == 2 => {
        match (segments[0].as_str(), segments[1].as_str()) {
          ("Array", "from") => Some(JsConversion::ArrayFrom),
          ("Map", "from") => Some(JsConversion::MapFrom),
          ("Array", "fromJsUnchecked") => Some(JsConversion::ArrayFromJsUnchecked),
          ("Map", "fromJsUnchecked") => Some(JsConversion::MapFromJsUnchecked),
          _ => None,
        }
      },
      _ => None,
    }
  }

  /// Lowers a built-in collection conversion call (ADR-0024):
  /// `Array::from(v)` / `Map::from(v)` to the shallow copy
  /// (`[...v]` / `new Map(v)`), and `…::fromJsUnchecked(v)` to `v`
  /// itself (no copy; the checker has already required `unsafe`).
  /// `None` for any other callee (a user-defined method of the same
  /// path records a classification and wins).
  pub fn try_lower_js_conversion(
    &mut self,
    callee: ExprId,
    args: &[CallArg],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let kind = self.js_conversion_path_expr(callee, body)?;
    let arg_id = match args.first() {
      Some(CallArg::Positional(id) | CallArg::Named { value: id, .. } | CallArg::Spread(id)) => *id,
      None => return None,
    };
    let arg_ty = self.expr_types.get(&arg_id.0).cloned();
    let value = self.lower_expr(body, map, arg_id, sink);
    let target_ty = match kind {
      JsConversion::ArrayFrom => arg_ty
        .as_ref()
        .and_then(togi_types::Type::js_array_elem)
        .map(togi_types::Type::array),
      JsConversion::MapFrom => arg_ty
        .as_ref()
        .and_then(togi_types::Type::js_map_args)
        .map(|(key, value)| togi_types::Type::map(key, value)),
      JsConversion::ArrayFromJsUnchecked | JsConversion::MapFromJsUnchecked => None,
    };
    Some(match kind {
      JsConversion::ArrayFrom => self.clone_value_typed(
        span,
        target_ty.as_ref(),
        crate::stmt::CollectionClone::Array,
        value,
      ),
      JsConversion::MapFrom => self.clone_value_typed(
        span,
        target_ty.as_ref(),
        crate::stmt::CollectionClone::Map,
        value,
      ),
      JsConversion::ArrayFromJsUnchecked | JsConversion::MapFromJsUnchecked => value,
    })
  }

  /// Lowers `xs.toJs()` / `m.toJs()` (ADR-0024) to the shallow copy
  /// that hands the value to JavaScript as a live reference
  /// (`[...xs]` / `new Map(m)`). `None` for any other call (a user
  /// method named `toJs` records a method call and wins; the
  /// receiver's inferred type must be the value kind `Array`/`Map`,
  /// never `JsArray`/`JsMap`).
  #[allow(
    clippy::too_many_arguments,
    reason = "the call context bundled like the other call lowerings"
  )]
  pub fn try_lower_to_js(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    if self.method_calls.contains_key(&id.0) {
      return None;
    }
    let Expr::Member { object, name } = body.exprs.get(callee.index())?.clone() else {
      return None;
    };
    if name != "toJs" || !args.is_empty() {
      return None;
    }
    let receiver_ty = self.expr_types.get(&object.0)?.clone();
    // The receiver's pruned type names the copy shape directly;
    // when it stayed an inference variable (an unannotated
    // top-level `let` checked in its own body), the call's result
    // type (`JsArray`/`JsMap`) names it instead.
    let kind = match receiver_ty.data() {
      togi_types::TypeData::Array(_) => crate::stmt::CollectionClone::Array,
      togi_types::TypeData::Map(..) => crate::stmt::CollectionClone::Map,
      togi_types::TypeData::Var(_) | togi_types::TypeData::Unknown => {
        let result_ty = self.expr_types.get(&id.0)?;
        if result_ty.is_js_array() {
          crate::stmt::CollectionClone::Array
        } else if result_ty.is_js_map() {
          crate::stmt::CollectionClone::Map
        } else {
          return None;
        }
      },
      _ => return None,
    };
    let receiver = self.lower_expr(body, map, object, sink);
    Some(self.clone_value_typed(span, Some(&receiver_ty), kind, receiver))
  }

  /// Whether expression `id` is the built-in `Int::from` path with
  /// no resolution classification of its own.
  pub fn is_int_from_path_expr(&self, id: ExprId, body: &Body) -> bool {
    if self.expr_resolved.contains_key(&id.0) {
      return false;
    }
    matches!(
      body.exprs.get(id.index()),
      Some(Expr::Path(segments)) if segments.len() == 2 && segments[0] == "Int" && segments[1] == "from"
    )
  }

  /// Lowers a `Number`/`Int` rounding method call (ADR-0017) to its
  /// `Math.*` form; `None` for any other call (a user method of the
  /// same name records a method call and wins).
  #[allow(
    clippy::too_many_arguments,
    reason = "the call context bundled like the other call lowerings"
  )]
  pub fn try_lower_number_rounding(
    &mut self,
    id: ExprId,
    callee: ExprId,
    _args: &[CallArg],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    if self.method_calls.contains_key(&id.0) {
      return None;
    }
    let Expr::Member { object, name } = body.exprs.get(callee.index())?.clone() else {
      return None;
    };
    if !matches!(name.as_str(), "floor" | "trunc" | "round" | "ceil") {
      return None;
    }
    let numeric = matches!(body.exprs.get(object.index()), Some(Expr::NumberLiteral(_)))
      || self.expr_types.get(&object.0).is_some_and(|ty| {
        matches!(
          ty.data(),
          togi_types::TypeData::Number | togi_types::TypeData::Int
        )
      });
    if !numeric {
      return None;
    }
    let receiver = self.lower_expr(body, map, object, sink);
    let mut arguments = ArenaVec::new_in(&self.builder);
    arguments.push(Argument::from(receiver));
    Some(Expression::new_call_expression(
      span,
      self.member_expr(span, self.ident_expr(span, "Math"), &name),
      None,
      arguments,
      false,
      &self.builder,
    ))
  }

  /// Lowers `Number`/`Int` `ieeeEquals` (ADR-0025) to strict IEEE
  /// equality `receiver === other`; `None` for any other call.
  #[allow(
    clippy::too_many_arguments,
    reason = "the call context bundled like the other call lowerings"
  )]
  pub fn try_lower_ieee_equals(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    if self.method_calls.contains_key(&id.0) || args.len() != 1 {
      return None;
    }
    let Expr::Member { object, name } = body.exprs.get(callee.index())?.clone() else {
      return None;
    };
    if name != "ieeeEquals" {
      return None;
    }
    let numeric = matches!(body.exprs.get(object.index()), Some(Expr::NumberLiteral(_)))
      || self.expr_types.get(&object.0).is_some_and(|ty| {
        matches!(
          ty.data(),
          togi_types::TypeData::Number | togi_types::TypeData::Int
        )
      });
    if !numeric {
      return None;
    }
    let arg_id = Self::call_arg_expr(args, 0)?;
    let receiver = self.lower_expr(body, map, object, sink);
    let other = self.lower_expr(body, map, arg_id, sink);
    Some(Expression::new_binary_expression(
      span,
      receiver,
      BinaryOperator::StrictEquality,
      other,
      &self.builder,
    ))
  }

  /// Lowers an `Int` `div` call (ADR-0017) so `a.div(0)` throws
  /// instead of yielding an `Infinity` masquerading as an `Int`.
  /// Plain operands (whose lowering emits no statements) become
  /// arguments of a self-contained immediately-invoked arrow that
  /// binds both temporaries at the call site (evaluated exactly
  /// once, in order), guards with `if (other === 0) { throw … }`,
  /// and returns `Math.trunc(receiver / other)`. The guard and
  /// operand bindings live *inside* the expression — never in the
  /// shared statement `sink`, which callers hoist above enclosing
  /// `&&`/`||`/ternary branches — so a short-circuited or untaken
  /// branch never evaluates the division (or its operands).
  ///
  /// Operands whose lowering *does* emit statements (a `match`, a
  /// `?` propagation, an `.await`) cannot move inside that arrow: a
  /// `?`/`return` there would exit the arrow instead of the
  /// enclosing function, leaking the `Err`/`None` payload into the
  /// division. Those keep their statements and operand temporaries
  /// in the enclosing `sink` (before this expression, preserving
  /// `?` propagation) and the zero guard becomes an inline
  /// conditional at the use site, throwing via an immediately
  /// invoked arrow in the taken branch only. Trade-off: such
  /// statement-emitting operands evaluate with the sink — eagerly
  /// above an enclosing `&&`/`||`, like every other `match`/`?`
  /// operand — because their control flow must target the enclosing
  /// function; branch-local sinks (if/match arms) keep them local.
  /// `None` for any other call.
  #[allow(
    clippy::too_many_arguments,
    reason = "the call context bundled like the other call lowerings"
  )]
  #[allow(
    clippy::too_many_lines,
    reason = "the guarded-division IIFE is built in one place so both operand shapes share it"
  )]
  pub fn try_lower_int_div(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    if self.method_calls.contains_key(&id.0) || args.len() != 1 {
      return None;
    }
    let Expr::Member { object, name } = body.exprs.get(callee.index())?.clone() else {
      return None;
    };
    if name != "div" {
      return None;
    }
    let int_receiver = matches!(body.exprs.get(object.index()), Some(Expr::NumberLiteral(_)))
      || self
        .expr_types
        .get(&object.0)
        .is_some_and(|ty| matches!(ty.data(), togi_types::TypeData::Int));
    if !int_receiver {
      return None;
    }
    let arg_id = Self::call_arg_expr(args, 0)?;
    // Lower each operand into a private sink. Plain operands (the
    // common case) need no sink statements and become IIFE
    // *arguments*, evaluated once, receiver first, at the call site;
    // operands whose lowering does emit statements keep them in the
    // enclosing `sink` (see the sink-temp form below) so a `?` still
    // early-returns from the enclosing function. Either way the zero
    // guard runs at the expression: `Math.trunc(a / 0)` is
    // `Infinity`/`NaN`, which must never reach an `Int` result.
    let mut receiver_stmts: Vec<Statement<'a>> = Vec::new();
    let receiver = self.lower_expr(body, map, object, &mut receiver_stmts);
    let mut other_stmts: Vec<Statement<'a>> = Vec::new();
    let other = self.lower_expr(body, map, arg_id, &mut other_stmts);
    let receiver_temp = self.fresh_temp();
    let other_temp = self.fresh_temp();
    let zero_test = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &other_temp),
      BinaryOperator::StrictEquality,
      Expression::new_numeric_literal(span, 0.0, Some(self.alloc("0").into()), &self.builder),
      &self.builder,
    );
    let division = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &receiver_temp),
      BinaryOperator::Division,
      self.ident_expr(span, &other_temp),
      &self.builder,
    );
    let trunc = |emitter: &Self| {
      emitter.call_expr(
        span,
        emitter.member_expr(span, emitter.ident_expr(span, "Math"), "trunc"),
        vec![division],
      )
    };
    if !receiver_stmts.is_empty() || !other_stmts.is_empty() {
      // Sink-temp form: operand statements and bindings stay in the
      // enclosing sink, evaluated before this expression, so `?`
      // early returns (and `await`/`yield`/`return`) target the
      // enclosing function — moving them into an IIFE arrow would
      // capture them. The zero guard is an inline conditional at
      // the use site; only the taken branch invokes the throwing
      // arrow, so an untaken branch never throws.
      sink.append(&mut receiver_stmts);
      sink.push(self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &receiver_temp,
        Some(receiver),
      ));
      sink.append(&mut other_stmts);
      sink.push(self.variable_statement(
        span,
        VariableDeclarationKind::Const,
        &other_temp,
        Some(other),
      ));
      let throw_arrow = Expression::new_arrow_function_expression(
        span,
        false,
        None,
        self.formal_params(&[], &[], span),
        None,
        ArrowFunctionBody::FunctionBody(self.function_body_boxed(span, vec![self.error_throw(
          span,
          Expression::new_string_literal(
            span,
            self.alloc("Int.div: division by zero"),
            None,
            &self.builder,
          ),
        )])),
        &self.builder,
      );
      return Some(self.conditional_expr(
        span,
        zero_test,
        self.call_expr(span, throw_arrow, vec![]),
        trunc(self),
      ));
    }
    let mut inner: Vec<Statement<'a>> = Vec::new();
    let mut call_arguments = ArenaVec::new_in(&self.builder);
    call_arguments.push(Argument::from(receiver));
    call_arguments.push(Argument::from(other));
    inner.push(Statement::new_if_statement(
      span,
      zero_test,
      self.block_statement(span, vec![self.error_throw(
        span,
        Expression::new_string_literal(
          span,
          self.alloc("Int.div: division by zero"),
          None,
          &self.builder,
        ),
      )]),
      None,
      &self.builder,
    ));
    inner.push(Statement::new_return_statement(
      span,
      Some(trunc(self)),
      &self.builder,
    ));
    let params: &[String] = &[receiver_temp, other_temp];
    let arrow = Expression::new_arrow_function_expression(
      span,
      false,
      None,
      self.formal_params(params, &[], span),
      None,
      ArrowFunctionBody::FunctionBody(self.function_body_boxed(span, inner)),
      &self.builder,
    );
    Some(Expression::new_call_expression(
      span,
      arrow,
      None,
      call_arguments,
      false,
      &self.builder,
    ))
  }

  /// `value |> receiver.div`: the piped value is the argument.
  pub fn try_lower_int_div_pipe(
    &mut self,
    left: ExprId,
    right: ExprId,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let Expr::Member { name, .. } = body.exprs.get(right.index())?.clone() else {
      return None;
    };
    if name != "div" {
      return None;
    }
    let args = [CallArg::Positional(left)];
    self.try_lower_int_div(right, right, &args, span, body, map, sink)
  }

  /// `value |> receiver.ieeeEquals`: the piped value is the argument.
  pub fn try_lower_ieee_pipe(
    &mut self,
    left: ExprId,
    right: ExprId,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let Expr::Member { name, .. } = body.exprs.get(right.index())?.clone() else {
      return None;
    };
    if name != "ieeeEquals" {
      return None;
    }
    let args = [CallArg::Positional(left)];
    self.try_lower_ieee_equals(right, right, &args, span, body, map, sink)
  }

  /// The access-path expression for `name` while a guard folds into
  /// its arm condition (see `guard_paths`), unless a binding pushed
  /// since the guard started shadows the name.
  pub fn guard_path_expr(&self, span: Span, name: &str) -> Option<Expression<'a>> {
    let (base, path) = self.guard_paths.get(name)?;
    if self
      .scopes
      .iter()
      .skip(self.guard_depth)
      .any(|scope| scope.map.contains_key(name))
    {
      return None;
    }
    Some(self.path_expr(span, base, path))
  }

  /// A bare name: an effect operation (`log` — the handler function
  /// in the evidence object), a constructor value, a
  /// `panic`/`unreachable` throw, an ordinary (possibly renamed)
  /// reference, or — inside a folding guard — the pattern binding's
  /// access path.
  pub fn lower_name_expr(
    &mut self,
    span: Span,
    id: ExprId,
    name: &str,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    if let Some(ResolvedExpr::Operation(target)) = self.expr_resolved.get(&id.0).cloned() {
      return self.operation_expr(span, id, &target);
    }
    if let Some(kind) = self.never_kind_of(id) {
      sink.push(self.throw_statement(span, kind, None));
      return self.undefined_expr(span);
    }
    if matches!(
      self.expr_resolved.get(&id.0),
      Some(ResolvedExpr::InspectBuiltin)
    ) {
      return self.inspect_value_expr(span);
    }
    if self.ctor_of_expr(id).is_none()
      && let Some(path_expr) = self.guard_path_expr(span, name)
    {
      return path_expr;
    }
    if let Some(target) = self.ctor_of_expr(id).cloned() {
      return self.ctor_value(span, &target, Some(id));
    }
    if let Some(value) = self.named_value_expr(span, id) {
      return self.evidence_bound_value(span, id, value);
    }
    let js = self.lookup(name);
    let value = self.ident_expr(span, &js);
    self.evidence_bound_value(span, id, value)
  }

  /// A `Never` expression in value position: emit its statement into the
  /// sink (flattening, like `if`/`match`) and yield a placeholder
  /// `undefined` that can never be observed, because the statement leaves
  /// the function or loop — or throws — first.
  pub fn lower_never_expr(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    id: ExprId,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let span = span_of(map.expr_range(id));
    match body.expr(id).clone() {
      Expr::Return(value) => {
        let argument = value.map(|value| self.lower_expr(body, map, value, sink));
        self.emit_return_into(span, argument, body, map, sink);
        self.undefined_expr(span)
      },
      Expr::Break => {
        sink.push(Statement::new_break_statement(span, None, &self.builder));
        self.undefined_expr(span)
      },
      Expr::Continue => {
        sink.push(Statement::new_continue_statement(span, None, &self.builder));
        self.undefined_expr(span)
      },
      _ => self.undefined_expr(span),
    }
  }
}
