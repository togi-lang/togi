use oxc_allocator::ArenaVec;
use oxc_ast::ast::{ArrowFunctionBody, Expression, IdentifierName, Statement};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, CallArg, Expr, ExprId, ResolvedExpr};
pub mod array_hom;
pub mod calls;
pub mod collections;
pub mod control;
pub mod intrinsic;
pub mod jsx;
pub mod match_emit;
pub mod match_expr;
pub mod match_guard;
pub mod match_paths;
pub mod option;
pub mod pattern_bind;
pub mod pattern_test;
pub mod range;
pub mod result;
pub mod special;
pub mod try_expr;
pub mod value;

use crate::{
  effects::handle::HandleParts,
  emitter::{Emitter, number_value, span_of, unary_operator},
  expr::{
    collections::ConstructParts,
    intrinsic::IntrinsicParts,
    special::{MethodCallParts, SpecialParts},
    value::{IfParts, ValueTarget},
  },
};

thread_local! {
  /// Depth of assignment-target lowering in progress on this
  /// thread. While suppression is active the `Ref.get()` pure-read
  /// peephole stays off, so a store through `r.get().field` /
  /// `r.get()[i]` keeps the cloning `get()` lowering exactly like
  /// a bare `get()` binding or return. Thread-local (as in
  /// `togi_types`) because `Emitter` carries no such flag.
  static REF_GET_PEEPHOLE_SUPPRESSED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub fn ref_get_peephole_suppressed() -> bool {
  REF_GET_PEEPHOLE_SUPPRESSED.with(|depth| depth.get() > 0)
}

/// RAII suppression of the `Ref.get()` pure-read peephole for one
/// assignment-target lowering (see [`ref_get_peephole_suppressed`]).
pub struct RefGetPeepholeSuppression;

impl RefGetPeepholeSuppression {
  pub fn new() -> Self {
    REF_GET_PEEPHOLE_SUPPRESSED.with(|depth| depth.set(depth.get() + 1));
    Self
  }
}

impl Drop for RefGetPeepholeSuppression {
  fn drop(&mut self) {
    REF_GET_PEEPHOLE_SUPPRESSED.with(|depth| depth.set(depth.get() - 1));
  }
}

impl<'a> Emitter<'a> {
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per call shape, mirroring the dispatch it feeds"
  )]
  pub fn lower_call_or_construct(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let span = span_of(map.expr_range(id));
    if let Some(value) = self.try_inline_synthetic_call(callee, args, body, map, sink) {
      return value;
    }
    if let Some(kind) = self.never_kind_of(callee) {
      let argument = args.iter().find_map(|arg| match arg {
        CallArg::Positional(value) => Some(*value),
        _ => None,
      });
      let argument = argument.map(|value| self.lower_expr(body, map, value, sink));
      sink.push(self.throw_statement(span, kind, argument));
      return self.undefined_expr(span);
    }
    if self.emit_inspect_call(span, callee, args, body, map, sink) {
      return self.undefined_expr(span);
    }
    if let Some(ResolvedExpr::BuiltinNew(name)) = self.expr_resolved.get(&callee.0).cloned() {
      let arguments = self.lower_call_args(body, map, args, sink, None);
      return Expression::new_new_expression(
        span,
        self.ident_expr(span, &name),
        None,
        arguments,
        &self.builder,
      );
    }
    if let Some(expr) = self.try_lower_decode_call(id, span, args, body, map, sink) {
      return expr;
    }
    if let Some(expr) = self.try_lower_int_from(callee, args, span, body, map, sink) {
      return expr;
    }
    if let Some(expr) = self.try_lower_int_parse(callee, args, span, body, map, sink) {
      return expr;
    }
    if let Some(expr) = self.try_lower_ref_new(callee, args, span, body, map, sink) {
      return expr;
    }
    if let Some(expr) = self.try_lower_js_conversion(callee, args, span, body, map, sink) {
      return expr;
    }
    if let Some(expr) = self.try_lower_to_js(id, callee, args, span, body, map, sink) {
      return expr;
    }
    if let Some(expr) = self.try_lower_ref_method(id, callee, args, span, body, map, sink) {
      return expr;
    }
    if let Some(expr) = self.try_lower_number_rounding(id, callee, args, span, body, map, sink) {
      return expr;
    }
    if let Some(expr) = self.try_lower_ieee_equals(id, callee, args, span, body, map, sink) {
      return expr;
    }
    if let Some(expr) = self.try_lower_int_div(id, callee, args, span, body, map, sink) {
      return expr;
    }
    if let Some(target) = self.ctor_of_expr(callee).cloned() {
      let saved_force = std::mem::replace(&mut self.force_bind_evidence, 0);
      let constructed = self.lower_construct(
        ConstructParts {
          target: &target,
          args,
          span,
          call_id: Some(id),
        },
        body,
        map,
        sink,
      );
      self.force_bind_evidence = saved_force;
      constructed
    } else if let Some(call) = self.method_calls.get(&id.0).cloned() {
      self.lower_method_call(
        MethodCallParts {
          call_id: id,
          callee_id: callee,
          call: &call,
          args,
          span,
        },
        body,
        map,
        sink,
      )
    } else if let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()).cloned()
      && self.intrinsic_calls.contains_key(&id.0)
    {
      self.lower_intrinsic(
        IntrinsicParts {
          id,
          object,
          name: &name,
          args,
          span,
        },
        body,
        map,
        sink,
      )
    } else if let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()).cloned()
      && self.special_member_payload(body, callee).is_some()
    {
      self
        .lower_special_option_member(
          SpecialParts {
            object,
            name: &name,
            args,
            span,
          },
          body,
          map,
          sink,
        )
        .expect("special member checked above")
    } else {
      if self.in_gen
        && let Some(ResolvedExpr::Operation(target)) = self.expr_resolved.get(&callee.0).cloned()
        && target.ctl
      {
        return self.ctl_request_expr(span, &target, args, body, map, sink);
      }
      if let Some(expr) = self.try_lower_sort_no_cmp(id, callee, args, body, map, sink) {
        return expr;
      }
      if let Some(expr) = self.try_lower_array_hom(id, callee, args, body, map, sink) {
        return expr;
      }
      let saved_callee = self.callee.replace(callee);
      let named_mode = self.call_mode(id, callee);
      let lowered_callee = named_mode
        .and_then(|mode| self.ns_named_callee_expr(span, callee, body, map, sink, mode))
        .or_else(|| named_mode.and_then(|mode| self.named_callee_expr(span, callee, mode)))
        .unwrap_or_else(|| self.lower_callee_seq(callee, body, map, sink));
      self.callee = saved_callee;
      let saved_entry = self.copies.call_entry.take();
      self.copies.call_entry = self.mutating_entry_context(body, callee, args);
      let saved_prune = std::mem::take(&mut self.copies.call_prune);
      if let Some(summary) = self.copies.retentions.get(&id.0) {
        self.copies.call_prune = (0 .. args.len())
          .filter(|index| !summary.is_kept(*index))
          .collect();
      }
      // `Task` operations are always served by the JavaScript
      // handlers in the evidence object (they cannot be handled
      // in togi), so their function arguments are a JavaScript
      // sink like any extern call's: force-bind evidence while
      // they lower (`adapt_evidence_value`). Every other call
      // clears the force depth for its own arguments, where togi
      // code takes over calling again.
      let is_task_op = matches!(
        self.expr_resolved.get(&callee.0),
        Some(ResolvedExpr::Operation(target))
          if target.module == "core" && target.effect == "Task"
      );
      let saved_force = self.force_bind_evidence;
      self.force_bind_evidence = if is_task_op { saved_force + 1 } else { 0 };
      let native_callback = self.native_array_callback(body, callee, args);
      let saved_native = std::mem::replace(&mut self.native_callback, native_callback);
      let mut arguments = self.lower_call_args(body, map, args, sink, None);
      self.native_callback = saved_native;
      self.force_bind_evidence = saved_force;
      self.copies.call_prune = saved_prune;
      self.copies.call_entry = saved_entry;
      if self.poly_targets.contains_key(&callee.0)
        && let Some(mode) = named_mode
      {
        self.adapt_call_args_to_mode(span, args, &mut arguments, false, mode, sink);
      }
      if !is_task_op && self.callee_is_js_sink(body, callee) {
        let arg_ids: Vec<ExprId> = args.iter().map(crate::copies::call_arg_value).collect();
        self.bind_js_sink_args(span, &arg_ids, &mut arguments, false);
      }
      self.append_bound_evidence(span, id, &mut arguments);
      self.append_evidence_argument(span, &mut arguments, self.callee_needs_evidence(callee));
      let call = Expression::new_call_expression(
        span,
        lowered_callee,
        None,
        arguments,
        false,
        &self.builder,
      );
      let call = self.separate_slots(body, callee, span, call);
      self.delegate_call(span, id, callee, call)
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind lowering into the sink"
  )]
  pub fn lower_expr(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    id: ExprId,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let span = span_of(map.expr_range(id));
    // S5: a `()`-typed flattening expression (block/`if`/`match`/
    // `handle`/`unsafe` whose tail value the checker discarded) is
    // evaluated as statements and yields `undefined`, never the
    // discarded tail value.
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
      return self.undefined_expr(span);
    }
    let value = self.lower_expr_inner(body, map, id, sink);
    let value = self.result_copy(body, span, id, value);
    let value = self.wrap_bound_value(span, id, value);
    let value = self.adapt_evidence_value(span, id, value, body);
    self.adapt_function_value(span, id, value, sink)
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind lowering into the sink"
  )]
  fn lower_expr_inner(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    id: ExprId,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let span = span_of(map.expr_range(id));
    match body.expr(id).clone() {
      Expr::Name(name) => self.lower_name_expr(span, id, &name, sink),
      Expr::Return(_) | Expr::Break | Expr::Continue => self.lower_never_expr(body, map, id, sink),
      Expr::Path(_) if self.is_ref_new_path_expr(id, body) => {
        // `Ref::new` as a value: `(v) => ({ value: v })`.
        let param = self.fresh_temp();
        let formal = self.formal_params(std::slice::from_ref(&param), &[], span);
        let body_expr = self.make_object(span, vec![(
          "value".to_owned(),
          self.ident_expr(span, &param),
        )]);
        Expression::new_arrow_function_expression(
          span,
          false,
          None,
          formal,
          None,
          ArrowFunctionBody::from(body_expr),
          &self.builder,
        )
      },
      Expr::Path(_) if self.js_conversion_path_expr(id, body).is_some() => {
        // A collection conversion as a value (ADR-0024): an arrow
        // applying the same copy/alias lowering to its argument.
        let kind = self
          .js_conversion_path_expr(id, body)
          .expect("checked by the match guard");
        let param = self.fresh_temp();
        let formal = self.formal_params(std::slice::from_ref(&param), &[], span);
        let value = self.ident_expr(span, &param);
        let body_expr = match kind {
          calls::JsConversion::ArrayFrom =>
            self.shallow_copy(span, crate::copies::CopyKind::Array, value),
          calls::JsConversion::MapFrom =>
            self.shallow_copy(span, crate::copies::CopyKind::Map, value),
          calls::JsConversion::ArrayFromJsUnchecked | calls::JsConversion::MapFromJsUnchecked =>
            value,
        };
        Expression::new_arrow_function_expression(
          span,
          false,
          None,
          formal,
          None,
          ArrowFunctionBody::from(body_expr),
          &self.builder,
        )
      },
      Expr::Path(_) if self.is_int_parse_path_expr(id, body) => {
        // `Int::parse` as a value: `(v) => …strict test… ? Number(v) : undefined`.
        let param = self.fresh_temp();
        let formal = self.formal_params(std::slice::from_ref(&param), &[], span);
        let body_expr = self.int_parse_expr(span, &param);
        Expression::new_arrow_function_expression(
          span,
          false,
          None,
          formal,
          None,
          ArrowFunctionBody::from(body_expr),
          &self.builder,
        )
      },
      Expr::Path(_) if self.is_int_from_path_expr(id, body) => {
        // `Int::from` as a value (R1-2): `(v) => Number.isSafeInteger(v) ? v : undefined`.
        let param = self.fresh_temp();
        let formal = self.formal_params(std::slice::from_ref(&param), &[], span);
        let body_expr = self.int_from_ternary(
          span,
          self.ident_expr(span, &param),
          self.ident_expr(span, &param),
        );
        Expression::new_arrow_function_expression(
          span,
          false,
          None,
          formal,
          None,
          ArrowFunctionBody::from(body_expr),
          &self.builder,
        )
      },
      Expr::Path(_) if self.poly_targets.contains_key(&id.0) =>
        match self.named_value_expr(span, id) {
          Some(value) => value,
          None => Expression::new_null_literal(span, &self.builder),
        },
      Expr::Path(_) => match self.expr_resolved.get(&id.0).cloned() {
        Some(ResolvedExpr::Constructor(target)) => self.ctor_value(span, &target, Some(id)),
        Some(ResolvedExpr::Number(name)) => self.ident_expr(span, &name),
        Some(ResolvedExpr::Method(target)) => {
          if let Some(value) = self.method_values.get(&id.0).cloned() {
            self.bound_method_value(span, id, &value, body, map, sink)
          } else {
            let concrete = match self.poly_targets.get(&id.0) {
              Some(crate::emitter::PolyTarget::Method { concrete, .. }) => *concrete,
              _ => togi_types::ConcreteMode::Direct,
            };
            let mode = self.slot_mode(id).unwrap_or(concrete);
            self.method_fn_expr(
              span,
              &crate::emitter::variant_name(&target.js_name, mode, concrete),
              &target.module,
            )
          }
        },
        Some(ResolvedExpr::Operation(target)) => self.operation_expr(span, id, &target),
        Some(ResolvedExpr::Derived(target)) =>
          self.method_fn_expr(span, &target.js_name(), &target.module),
        Some(ResolvedExpr::InspectBuiltin) => self.inspect_value_expr(span),
        Some(ResolvedExpr::BuiltinNew(name)) => {
          let new_expr = Expression::new_new_expression(
            span,
            self.ident_expr(span, &name),
            None,
            ArenaVec::new_in(&self.builder),
            &self.builder,
          );
          let formal = self.formal_params(&[], &[], span);
          Expression::new_arrow_function_expression(
            span,
            false,
            None,
            formal,
            None,
            ArrowFunctionBody::from(new_expr),
            &self.builder,
          )
        },
        Some(ResolvedExpr::Never(_)) | None => Expression::new_null_literal(span, &self.builder),
      },
      Expr::ImportMeta => Expression::new_import_meta(span, &self.builder),
      Expr::StringLiteral(value) =>
        Expression::new_string_literal(span, self.alloc(&value), None, &self.builder),
      Expr::BooleanLiteral(value) => Expression::new_boolean_literal(span, value, &self.builder),
      Expr::NumberLiteral(raw) => self.lower_number(span, &raw),
      Expr::Member { object, name } => {
        if let Some(target) = self.ctor_of_expr(id).cloned() {
          return self.ctor_value(span, &target, Some(id));
        }
        if let Some(ResolvedExpr::Operation(target)) = self.expr_resolved.get(&id.0).cloned() {
          return self.operation_expr(span, id, &target);
        }
        if let Some(value) = self.method_values.get(&id.0).cloned() {
          return self.bound_method_value(span, id, &value, body, map, sink);
        }
        // Pure-read peephole: `r.get().length` / `.size` / scalar
        // field reads lower directly on `r.value`, skipping the
        // `get()` clone (see `ref_get_pure_receiver`).
        if let Some(receiver) = self.ref_get_pure_receiver(object, id, body) {
          let receiver_expr = self.lower_expr(body, map, receiver, sink);
          let value = self.member_expr(span, receiver_expr, "value");
          let property = IdentifierName::new(span, self.ident(&name), &self.builder);
          return Expression::new_static_member_expression(
            span,
            value,
            property,
            false,
            &self.builder,
          );
        }
        if let Some(crate::emitter::PolyTarget::NsMember { concrete, .. }) =
          self.poly_targets.get(&id.0).cloned()
        {
          let object_expr = self.lower_expr(body, map, object, sink);
          let mode = self.slot_mode(id).unwrap_or(concrete);
          let member = crate::emitter::variant_name(&name, mode, concrete);
          let value = self.member_expr(span, object_expr, &member);
          return value;
        }
        let object_expr = self.lower_expr(body, map, object, sink);
        let property = IdentifierName::new(span, self.ident(&name), &self.builder);
        Expression::new_static_member_expression(span, object_expr, property, false, &self.builder)
      },
      Expr::Index { object, index } => {
        // Out-of-range indexing of an `Array`/`JsArray` throws
        // (Decision 2); the check is elided only for an eligible
        // `for i in 0..xs.length` frame (see `loops.rs`). The
        // object and index are captured into temporaries first,
        // so neither is evaluated twice.
        let checked =
          self.is_checked_array_object(object) && !self.index_bounds_elided(body, object, index);
        // Pure-read peephole for a scalar index read on `r.get()`.
        if let Some(receiver) = self.ref_get_pure_receiver(object, id, body) {
          let receiver_expr = self.lower_expr(body, map, receiver, sink);
          let value = self.member_expr(span, receiver_expr, "value");
          if !checked {
            let index_expr = self.lower_expr(body, map, index, sink);
            return Expression::new_computed_member_expression(
              span,
              value,
              index_expr,
              false,
              &self.builder,
            );
          }
          // Checked: capture the receiver's `value` into a temp
          // BEFORE lowering the index (matching `lower_exprs_seq`),
          // so statements the index emits cannot run before the
          // receiver is evaluated — `makeRef().get()[xs[getIdx()]]`
          // must evaluate `makeRef()` first.
          let obj_name = self.fresh_temp();
          sink.push(self.variable_statement(
            span,
            oxc_ast::ast::VariableDeclarationKind::Const,
            &obj_name,
            Some(value),
          ));
          let index_expr = self.lower_expr(body, map, index, sink);
          let idx_name = self.fresh_temp();
          sink.push(self.variable_statement(
            span,
            oxc_ast::ast::VariableDeclarationKind::Const,
            &idx_name,
            Some(index_expr),
          ));
          return self.bounds_checked_member(span, &obj_name, &idx_name, sink);
        }
        let mut lowered = self
          .lower_exprs_seq(&[object, index], body, map, sink)
          .into_iter();
        let (object_expr, index_expr) = (
          lowered.next().expect("two operands lowered"),
          lowered.next().expect("two operands lowered"),
        );
        if !checked {
          return Expression::new_computed_member_expression(
            span,
            object_expr,
            index_expr,
            false,
            &self.builder,
          );
        }
        self.capture_and_bounds_checked_member(span, object_expr, index_expr, sink)
      },
      Expr::Call { callee, args, .. } =>
        self.lower_call_or_construct(id, callee, &args, body, map, sink),
      Expr::Match { .. } => {
        let temp = self.fresh_temp();
        sink.push(self.declare_temp(span, &temp));
        self.assign_expr_to(id, &temp, body, map, sink);
        self.ident_expr(span, &temp)
      },
      Expr::Try(argument) => self.lower_try(argument, span, body, map, sink),
      Expr::Handle { expr, clauses } => {
        let temp = self.fresh_temp();
        sink.push(self.declare_temp(span, &temp));
        let target = ValueTarget::assign(&temp);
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
        self.ident_expr(span, &temp)
      },
      Expr::Propagate(argument) => self.lower_propagate(id, argument, span, body, map, sink),
      Expr::Await(argument) => self.lower_await(argument, span, body, map, sink),
      Expr::New { callee, args } => {
        let callee_id = callee;
        let callee = self.lower_expr(body, map, callee, sink);
        let saved_force = std::mem::replace(&mut self.force_bind_evidence, 0);
        let mut arguments = self.lower_args(body, map, &args, sink, None);
        self.force_bind_evidence = saved_force;
        if self.callee_is_js_sink(body, callee_id) {
          self.bind_js_sink_args(span, &args, &mut arguments, false);
        }
        Expression::new_new_expression(span, callee, None, arguments, &self.builder)
      },
      Expr::Pipe { left, right } => self.lower_pipe_expr(left, right, span, body, map, sink),
      Expr::Binary { .. } => self.lower_binary_expr(id, span, body, map, sink),
      Expr::Unary { op, arg } => {
        let arg = self.lower_expr(body, map, arg, sink);
        Expression::new_unary_expression(span, unary_operator(op), arg, &self.builder)
      },
      Expr::Spread(argument) => self.lower_expr(body, map, argument, sink),
      Expr::Array(elements) => self.lower_array_like(&elements, false, span, body, map, sink),
      Expr::Tuple(elements) => self.lower_array_like(&elements, true, span, body, map, sink),
      Expr::Record { fields } => self.lower_record_expr(&fields, span, body, map, sink),
      Expr::Jsx { .. } => self.lower_jsx_expr(body, map, id, sink),
      Expr::Template {
        quasis,
        raw_quasis,
        exprs,
        tag,
      } => self.lower_template_expr(id, &quasis, &raw_quasis, &exprs, tag, span, body, map, sink),
      Expr::Closure {
        params,
        body: inner,
        ..
      } => self.lower_closure(body, map, id, &params, inner),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => self.lower_if_expr(
        id,
        IfParts {
          condition,
          then_branch,
          else_branch,
          span,
        },
        body,
        map,
        sink,
      ),
      Expr::Unsafe(block) => {
        let temp = self.fresh_temp();
        sink.push(self.declare_temp(span, &temp));
        self.push_inline_scope();
        self.emit_block_contents(body, map, block, sink, ValueTarget::assign(&temp));
        self.pop_scope();
        self.ident_expr(span, &temp)
      },
      Expr::Block { .. } => {
        let temp = self.fresh_temp();
        sink.push(self.declare_temp(span, &temp));
        self.push_inline_scope();
        self.emit_block_contents(body, map, id, sink, ValueTarget::assign(&temp));
        self.pop_scope();
        self.ident_expr(span, &temp)
      },
      Expr::Range {
        start,
        end,
        inclusive,
      } => self.lower_range_value(span, start, end, inclusive, body, map, sink),
      Expr::Unsupported { .. } => Expression::new_null_literal(span, &self.builder),
    }
  }

  pub fn lower_number(&self, span: Span, raw: &str) -> Expression<'a> {
    if raw.ends_with('n') {
      let text = togi_hir::js_number_text(raw);
      return Expression::new_big_int_literal(
        span,
        self.alloc(text.trim_end_matches('n')),
        Some(self.alloc(text).into()),
        &self.builder,
      );
    }
    Expression::new_numeric_literal(
      span,
      number_value(raw),
      Some(self.alloc(raw).into()),
      &self.builder,
    )
  }
}
