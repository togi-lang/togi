//! Inline-loop lowering for the nine effect-polymorphic `Array`
//! higher-order methods (ADR-0007): `map`, `filter`, `forEach`, `find`,
//! `findIndex`, `some`, `every`, `flatMap` and `reduce`.
//!
//! With a plain (Direct) callback the JavaScript method is emitted
//! unchanged. With an `Async` or `ctl` callback — concretely, or
//! through an effect variable resolved against this variant — the
//! call lowers to an inline loop in the enclosing convention (no
//! helper, ADR-0014): the receiver and callback are evaluated once
//! into temporaries, the length is read once before the loop (as the
//! native methods do), and elements are read at their turn, so a
//! callback that mutates the array behaves as JavaScript's own
//! methods would. The callback receives `(element, index, array)`
//! (for `reduce`, `(accumulator, element, index, array)`) up to the
//! parameters it declares, plus the evidence argument when its row
//! needs one. Short-circuiting methods break out of the loop.

use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  Argument,
  BinaryOperator,
  Expression,
  ForStatementInit,
  IdentifierReference,
  SimpleAssignmentTarget,
  Statement,
  UpdateOperator,
  VariableDeclarationKind,
};
use togi_hir::{Body, BodySourceMap, CallArg, Expr, ExprId};
use togi_types::{ConcreteMode, TypeData};

use crate::emitter::{Emitter, span_of};

/// The nine methods this lowering covers (ADR-0007).
const ARRAY_HOM_METHODS: &[&str] = &[
  "map",
  "filter",
  "forEach",
  "find",
  "findIndex",
  "some",
  "every",
  "flatMap",
  "reduce",
];

impl<'a> Emitter<'a> {
  /// The callback of a call that stays a native `Array` method.
  pub fn native_array_callback(
    &self,
    body: &Body,
    callee: ExprId,
    args: &[CallArg],
  ) -> Option<ExprId> {
    let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()) else {
      return None;
    };
    let is_array = self
      .expr_types
      .get(&object.0)
      .is_some_and(|ty| matches!(ty.data(), TypeData::Array(_)));
    let calls_back = ARRAY_HOM_METHODS.contains(&name.as_str())
      || matches!(name.as_str(), "reduceRight" | "sort" | "toSorted");
    match args.first() {
      Some(CallArg::Positional(callback)) if is_array && calls_back => Some(*callback),
      _ => None,
    }
  }

  /// Lowers an effectful `Array` higher-order call to an inline loop
  /// (see the module docs), or returns `None` to keep the native
  /// JavaScript method: a plain callback, a non-`Array` receiver, or
  /// an argument shape (named/spread) this loop does not cover.
  #[allow(
    clippy::too_many_lines,
    reason = "one loop shape per method, built in a single pass"
  )]
  pub fn try_lower_array_hom(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Option<Expression<'a>> {
    let Some(Expr::Member { object, name }) = body.exprs.get(callee.index()).cloned() else {
      return None;
    };
    if !ARRAY_HOM_METHODS.contains(&name.as_str()) {
      return None;
    }
    let is_reduce = name == "reduce";
    let arity_ok = if is_reduce {
      args.len() == 1 || args.len() == 2
    } else {
      args.len() == 1
    };
    if !arity_ok {
      return None;
    }
    // A literal array/tuple spread expands into positional arguments
    // (as the type checker expands it), so `xs.map(...[cb])` loops
    // exactly like `xs.map(cb)`; any other spread shape falls back to
    // the native call, keeping today's diagnostics authoritative.
    let mut positional: Vec<ExprId> = Vec::new();
    for arg in args {
      match arg {
        CallArg::Positional(value) => positional.push(*value),
        CallArg::Spread(value) => {
          let elems = match body.exprs.get(value.index()) {
            Some(Expr::Array(elems) | Expr::Tuple(elems)) => elems.clone(),
            _ => return None,
          };
          if elems
            .iter()
            .any(|elem| matches!(body.exprs.get(elem.index()), Some(Expr::Spread(_))))
          {
            return None;
          }
          positional.extend(elems);
        },
        CallArg::Named { .. } => return None,
      }
    }
    let cb = positional[0];
    let mode = self.array_callback_mode(id, cb)?;
    // A callback whose row needs evidence lowers to a loop even at
    // the plain convention: the native method cannot pass `$h`
    // (and would land its index argument in the evidence slot).
    // The loop passes the evidence in scope at this call (ADR-0007).
    let cb_needs_evidence = self
      .value_conventions
      .get(&cb.0)
      .is_some_and(|vc| vc.own_needs_evidence)
      || self.expr_needs_evidence(cb);
    if mode == ConcreteMode::Direct && !cb_needs_evidence {
      return None;
    }
    let receiver_ty = self.expr_types.get(&object.0)?;
    let is_array = matches!(receiver_ty.data(), TypeData::Array(_)) || receiver_ty.is_js_array();
    if !is_array {
      return None;
    }
    let span = span_of(map.expr_range(id));

    // Receiver first, then the callback (JavaScript argument order),
    // each evaluated exactly once into a temporary.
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
    // `reduce`'s seed also evaluates before the loop runs, as the
    // native call's argument does.
    let seed_temp = if is_reduce && positional.len() == 2 {
      let temp = self.fresh_temp();
      let value = self.lower_expr(body, map, positional[1], sink);
      sink.push(self.variable_statement(span, VariableDeclarationKind::Const, &temp, Some(value)));
      Some(temp)
    } else {
      None
    };
    // The length is read once, before any callback runs (the native
    // methods' behaviour): elements pushed later are not visited.
    let len_temp = self.fresh_temp();
    sink.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &len_temp,
      Some(self.length_of(span, self.ident_expr(span, &recv))),
    ));

    let needs_evidence = cb_needs_evidence;
    let leading = self.array_callback_leading(body, cb);
    let apply = |emitter: &Self, leading_args: Vec<Expression<'a>>| {
      let mut call_args: Vec<Expression<'a>> = leading_args.into_iter().take(leading).collect();
      if needs_evidence {
        call_args.push(emitter.evidence_argument(span));
      }
      let call = emitter.call_expr(span, emitter.ident_expr(span, &cb_temp), call_args);
      match mode {
        ConcreteMode::Async => Expression::new_await_expression(span, call, &emitter.builder),
        ConcreteMode::Gen => emitter.yield_expr(span, true, call),
        ConcreteMode::AsyncGen =>
          if emitter.in_async_gen {
            emitter.yield_expr(span, true, call)
          } else {
            emitter.yield_expr(span, false, emitter.ctl_async_gen_object(span, call))
          },
        ConcreteMode::Direct => call,
      }
    };

    // Loop scaffolding shared by every method: `for (let i = start;
    // i < len; i++) { const elem = recv[i]; ... }`.
    let start = if is_reduce && seed_temp.is_none() {
      "1"
    } else {
      "0"
    };
    let index = self.fresh_temp();
    let elem = self.fresh_temp();
    let init = ForStatementInit::VariableDeclaration(self.variable_declaration_boxed(
      span,
      VariableDeclarationKind::Let,
      &index,
      Some(self.lower_number(span, start)),
    ));
    let test = Expression::new_binary_expression(
      span,
      self.ident_expr(span, &index),
      BinaryOperator::LessThan,
      self.ident_expr(span, &len_temp),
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
    let element = Expression::new_computed_member_expression(
      span,
      self.ident_expr(span, &recv),
      self.ident_expr(span, &index),
      false,
      &self.builder,
    );
    let mut loop_body: Vec<Statement<'a>> =
      vec![self.variable_statement(span, VariableDeclarationKind::Const, &elem, Some(element))];
    let plain_args = |emitter: &Self| {
      vec![
        emitter.ident_expr(span, &elem),
        emitter.ident_expr(span, &index),
        emitter.ident_expr(span, &recv),
      ]
    };

    let result_expr: Expression<'a> = match name.as_str() {
      "map" | "filter" | "flatMap" => {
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
        let push = |emitter: &Self, value: Expression<'a>| {
          emitter.call_expr(
            span,
            emitter.member_expr(span, emitter.ident_expr(span, &result), "push"),
            vec![value],
          )
        };
        match name.as_str() {
          "map" => {
            let pushed = push(self, apply(self, plain_args(self)));
            loop_body.push(self.expr_statement(span, pushed));
          },
          "filter" => {
            let kept = push(self, self.ident_expr(span, &elem));
            loop_body.push(Statement::new_if_statement(
              span,
              apply(self, plain_args(self)),
              self.block_statement(span, vec![self.expr_statement(span, kept)]),
              None,
              &self.builder,
            ));
          },
          _ => {
            // `flatMap`: spread the callback's array into the result,
            // one level (the native method's flattening).
            let mapped_temp = self.fresh_temp();
            loop_body.push(self.variable_statement(
              span,
              VariableDeclarationKind::Const,
              &mapped_temp,
              Some(apply(self, plain_args(self))),
            ));
            let mut arguments = ArenaVec::new_in(&self.builder);
            arguments.push(Argument::new_spread_element(
              span,
              self.ident_expr(span, &mapped_temp),
              &self.builder,
            ));
            let pushed = Expression::new_call_expression(
              span,
              self.member_expr(span, self.ident_expr(span, &result), "push"),
              None,
              arguments,
              false,
              &self.builder,
            );
            // The native method flattens one level: a non-array
            // mapped value stays a single element (the callback's
            // declared return is an array, so this is the cast/lie
            // case, kept faithful rather than throwing).
            let array_test = self.call_expr(
              span,
              self.member_expr(span, self.ident_expr(span, "Array"), "isArray"),
              vec![self.ident_expr(span, &mapped_temp)],
            );
            loop_body.push(Statement::new_if_statement(
              span,
              array_test,
              self.block_statement(span, vec![self.expr_statement(span, pushed)]),
              Some(self.else_statement(span, vec![
                self.expr_statement(span, push(self, self.ident_expr(span, &mapped_temp))),
              ])),
              &self.builder,
            ));
          },
        }
        self.ident_expr(span, &result)
      },
      "forEach" => {
        loop_body.push(self.expr_statement(span, apply(self, plain_args(self))));
        self.undefined_expr(span)
      },
      "find" | "findIndex" => {
        let result = self.fresh_temp();
        if name == "find" {
          sink.push(self.declare_temp(span, &result));
        } else {
          let minus_one = Expression::new_binary_expression(
            span,
            self.lower_number(span, "0"),
            BinaryOperator::Subtraction,
            self.lower_number(span, "1"),
            &self.builder,
          );
          sink.push(self.variable_statement(
            span,
            VariableDeclarationKind::Let,
            &result,
            Some(minus_one),
          ));
        }
        let found = if name == "find" {
          self.ident_expr(span, &elem)
        } else {
          self.ident_expr(span, &index)
        };
        loop_body.push(Statement::new_if_statement(
          span,
          apply(self, plain_args(self)),
          self.block_statement(span, vec![
            self.assign_to(span, &result, found),
            Statement::new_break_statement(span, None, &self.builder),
          ]),
          None,
          &self.builder,
        ));
        self.ident_expr(span, &result)
      },
      "some" | "every" => {
        let result = self.fresh_temp();
        sink.push(self.variable_statement(
          span,
          VariableDeclarationKind::Let,
          &result,
          Some(Expression::new_boolean_literal(
            span,
            name == "every",
            &self.builder,
          )),
        ));
        let stop_when = name == "some";
        let test = apply(self, plain_args(self));
        let test = if stop_when {
          test
        } else {
          Expression::new_unary_expression(
            span,
            oxc_ast::ast::UnaryOperator::LogicalNot,
            test,
            &self.builder,
          )
        };
        loop_body.push(Statement::new_if_statement(
          span,
          test,
          self.block_statement(span, vec![
            self.assign_to(
              span,
              &result,
              Expression::new_boolean_literal(span, stop_when, &self.builder),
            ),
            Statement::new_break_statement(span, None, &self.builder),
          ]),
          None,
          &self.builder,
        ));
        self.ident_expr(span, &result)
      },
      _ => {
        // `reduce`: with a seed the accumulator starts there; without
        // one it starts at element 0 and an empty array throws what
        // the native method throws.
        let acc = self.fresh_temp();
        if let Some(seed) = &seed_temp {
          sink.push(self.variable_statement(
            span,
            VariableDeclarationKind::Let,
            &acc,
            Some(self.ident_expr(span, seed)),
          ));
        } else {
          {
            sink.push(self.declare_temp(span, &acc));
            let empty = Expression::new_binary_expression(
              span,
              self.ident_expr(span, &len_temp),
              BinaryOperator::StrictEquality,
              self.lower_number(span, "0"),
              &self.builder,
            );
            let mut arguments = ArenaVec::new_in(&self.builder);
            arguments.push(Argument::from(Expression::new_string_literal(
              span,
              self.alloc("Reduce of empty array with no initial value"),
              None,
              &self.builder,
            )));
            let error = Expression::new_new_expression(
              span,
              self.ident_expr(span, "TypeError"),
              None,
              arguments,
              &self.builder,
            );
            sink.push(Statement::new_if_statement(
              span,
              empty,
              self.block_statement(span, vec![Statement::new_throw_statement(
                span,
                error,
                &self.builder,
              )]),
              None,
              &self.builder,
            ));
            let first = Expression::new_computed_member_expression(
              span,
              self.ident_expr(span, &recv),
              self.lower_number(span, "0"),
              false,
              &self.builder,
            );
            sink.push(self.assign_to(span, &acc, first));
          }
        }
        let reduce_args = vec![
          self.ident_expr(span, &acc),
          self.ident_expr(span, &elem),
          self.ident_expr(span, &index),
          self.ident_expr(span, &recv),
        ];
        loop_body.push(self.assign_to(span, &acc, apply(self, reduce_args)));
        self.ident_expr(span, &acc)
      },
    };

    sink.push(Statement::new_for_statement(
      span,
      Some(init),
      Some(test),
      Some(update),
      self.block_statement(span, loop_body),
      &self.builder,
    ));
    Some(result_expr)
  }

  /// The convention the callback at `cb` is invoked at in this
  /// variant: its recorded value convention, else the call's, else
  /// its type row's (ADR-0007). `None` when nothing records one.
  pub(crate) fn array_callback_mode(&self, call_id: ExprId, cb: ExprId) -> Option<ConcreteMode> {
    if let Some(vc) = self.value_conventions.get(&cb.0) {
      return Some(vc.own.effective(self.variant));
    }
    if let Some(convention) = self.call_conventions.get(&call_id.0) {
      return Some(convention.effective(self.variant));
    }
    self
      .expr_types
      .get(&cb.0)
      .and_then(togi_types::Type::effect_row)
      .map(|row| self.convention_of_row(&row).effective(self.variant))
  }

  /// How many leading callback arguments the lowered callback value
  /// actually declares: a closure's written parameters, otherwise its
  /// type's parameter count. JavaScript ignores extra arguments, but
  /// a trailing evidence parameter must land in its own slot, so the
  /// call is truncated to this many before evidence is appended.
  pub fn array_callback_leading(&self, body: &Body, cb: ExprId) -> usize {
    if let Some(Expr::Closure { params, .. }) = body.exprs.get(cb.index()) {
      return params.len();
    }
    match self.expr_types.get(&cb.0).map(togi_types::Type::data) {
      Some(TypeData::Function { params, .. }) => params.len(),
      _ => usize::MAX,
    }
  }
}
