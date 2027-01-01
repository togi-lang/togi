use oxc_ast::ast::{AssignmentOperator, AssignmentTarget, BinaryOperator, Expression, Statement};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, NeverKind};

use crate::{
  emitter::Emitter,
  expr::{intrinsic::IntrinsicParts, value::ValueTarget},
};

impl<'a> Emitter<'a> {
  /// `recv.ok === want` for a `Result` receiver temporary.
  pub fn result_ok_test(&self, span: Span, recv: &str, want: bool) -> Expression<'a> {
    Expression::new_binary_expression(
      span,
      self.member_expr(span, self.ident_expr(span, recv), "ok"),
      BinaryOperator::StrictEquality,
      Expression::new_boolean_literal(span, want, &self.builder),
      &self.builder,
    )
  }

  /// `recv.<field>` for a `Result` receiver temporary.
  pub fn result_field(&self, span: Span, recv: &str, field: &str) -> Expression<'a> {
    self.member_expr(span, self.ident_expr(span, recv), field)
  }

  /// The target name when `sink` is exactly one `name = value`
  /// statement (peeked without consuming the arena trees).
  pub fn single_assign_target(sink: &[Statement<'a>]) -> Option<String> {
    let [statement] = sink else {
      return None;
    };
    let Statement::ExpressionStatement(statement) = statement else {
      return None;
    };
    let Expression::AssignmentExpression(assignment) = &statement.expression else {
      return None;
    };
    if assignment.operator != AssignmentOperator::Assign {
      return None;
    }
    let AssignmentTarget::AssignmentTargetIdentifier(target_id) = &assignment.left else {
      return None;
    };
    Some(target_id.name.as_str().to_owned())
  }

  /// The `(target, value)` of a lone `target = value` statement, if
  /// `sink` is exactly that one statement.
  pub fn single_assign_value(sink: Vec<Statement<'a>>) -> Option<(String, Expression<'a>)> {
    let [statement] = sink.as_slice() else {
      return None;
    };
    let Statement::ExpressionStatement(statement) = statement else {
      return None;
    };
    let Expression::AssignmentExpression(assignment) = &statement.expression else {
      return None;
    };
    if assignment.operator != AssignmentOperator::Assign {
      return None;
    }
    let AssignmentTarget::AssignmentTargetIdentifier(target) = &assignment.left else {
      return None;
    };
    let name = target.name.as_str().to_owned();
    // Move the value out: the sink holds exactly this statement.
    let mut iter = sink.into_iter();
    let Some(Statement::ExpressionStatement(statement)) = iter.next() else {
      return None;
    };
    let Expression::AssignmentExpression(assignment) = statement.unbox().expression else {
      return None;
    };
    Some((name, assignment.unbox().right))
  }

  /// Pushes `if (test) { then } else { else }` (no `else` when the
  /// else statements are empty) into `sink`. When both branches are
  /// a single assignment to the same target, the branch is one
  /// conditional expression instead: the test still evaluates first
  /// and only the chosen side's expression runs.
  pub fn push_if_else(
    &self,
    span: Span,
    test: Expression<'a>,
    then_sink: Vec<Statement<'a>>,
    else_sink: Vec<Statement<'a>>,
    sink: &mut Vec<Statement<'a>>,
  ) {
    // Peel a lone assignment off each branch without cloning the
    // arena trees: peek at the target name first, then move.
    if let (Some(name), Some(else_name)) = (
      Self::single_assign_target(&then_sink),
      Self::single_assign_target(&else_sink),
    ) && name == else_name
    {
      if let (Some((_, then_value)), Some((_, else_value))) = (
        Self::single_assign_value(then_sink),
        Self::single_assign_value(else_sink),
      ) {
        sink.push(self.assign_to(
          span,
          &name,
          self.conditional_expr(span, test, then_value, else_value),
        ));
        return;
      }
      unreachable!("peeked lone assignments must peel")
    }
    let alternate = (!else_sink.is_empty()).then(|| self.else_statement(span, else_sink));
    sink.push(Statement::new_if_statement(
      span,
      test,
      self.block_statement(span, then_sink),
      alternate,
      &self.builder,
    ));
  }

  /// `throw new Error(<message>)` for `unwrap`/`expect` (ADR-0013's
  /// panic shape, inline — no helper, ADR-0014).
  pub fn error_throw(&self, span: Span, message: Expression<'a>) -> Statement<'a> {
    self.throw_statement(span, NeverKind::Panic, Some(message))
  }

  /// The `Result<T, E>` intrinsic methods, emitted inline against
  /// the receiver temporary `recv` (always the `{ ok, … }` object).
  #[allow(
    clippy::too_many_lines,
    reason = "one match arm per intrinsic method, each a branch or two"
  )]
  #[allow(
    clippy::too_many_arguments,
    reason = "the receiver name and its known-Err flag travel with the other intrinsic parts"
  )]
  pub fn intrinsic_result_to(
    &mut self,
    parts: IntrinsicParts<'_>,
    recv: &str,
    target: &str,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
    known_err: bool,
  ) {
    let IntrinsicParts {
      id,
      object,
      name,
      args,
      span,
    } = parts;
    let (ok_ty, err_ty) = self
      .expr_types
      .get(&object.0)
      .and_then(togi_types::Type::result_args)
      .unwrap_or_else(|| (togi_types::Type::unknown(), togi_types::Type::unknown()));
    let assign = |emitter: &Self, value: Expression<'a>| emitter.assign_to(span, target, value);
    let ok_object = |emitter: &Self, value: Expression<'a>| {
      emitter.make_object(span, vec![
        (
          "ok".to_owned(),
          Expression::new_boolean_literal(span, true, &emitter.builder),
        ),
        ("value".to_owned(), value),
      ])
    };
    let err_object = |emitter: &Self, value: Expression<'a>| {
      emitter.make_object(span, vec![
        (
          "ok".to_owned(),
          Expression::new_boolean_literal(span, false, &emitter.builder),
        ),
        ("error".to_owned(), value),
      ])
    };
    let kind = self
      .intrinsic_calls
      .get(&id.0)
      .map(|call| call.kind)
      .or_else(|| togi_types::IntrinsicCallKind::from_method(name));
    // A literal `Err(…)` receiver (already evaluated once into
    // `recv`): the `Ok` test is known false, so the methods that
    // never run a closure body skip it (eager argument evaluation
    // is kept). The closure-running methods fall through.
    if known_err {
      use togi_types::IntrinsicCallKind;
      match kind {
        Some(IntrinsicCallKind::IsOk) => {
          sink.push(assign(
            self,
            Expression::new_boolean_literal(span, false, &self.builder),
          ));
          return;
        },
        Some(IntrinsicCallKind::IsErr) => {
          sink.push(assign(
            self,
            Expression::new_boolean_literal(span, true, &self.builder),
          ));
          return;
        },
        Some(IntrinsicCallKind::Map | IntrinsicCallKind::AndThen) => {
          if self.combinator_closure(args, 1, body).is_none() {
            let _ = self.arg_value_expr(args, 0, span, body, map, sink);
          }
          sink.push(assign(self, self.ident_expr(span, recv)));
          return;
        },
        Some(IntrinsicCallKind::UnwrapOr) => {
          let default = self.unwrap_default_expr(args, span, body, map, sink);
          sink.push(assign(self, default));
          return;
        },
        Some(IntrinsicCallKind::Ok) => {
          sink.push(assign(self, self.undefined_expr(span)));
          return;
        },
        Some(IntrinsicCallKind::Err) => {
          let payload_ty = self
            .expr_types
            .get(&id.0)
            .and_then(togi_types::Type::option_inner)
            .unwrap_or_else(togi_types::Type::unknown);
          let encoded =
            self.encode_some_expr(span, &payload_ty, || self.result_field(span, recv, "error"));
          sink.push(assign(self, encoded));
          return;
        },
        Some(IntrinsicCallKind::Expect) => {
          let message = self.arg_value_expr(args, 0, span, body, map, sink);
          sink.push(self.error_throw(span, message));
          return;
        },
        Some(IntrinsicCallKind::Unwrap) => {
          let message = Expression::new_string_literal(
            span,
            self.alloc("called `Result::unwrap()` on an `Err` value"),
            None,
            &self.builder,
          );
          sink.push(self.error_throw(span, message));
          return;
        },
        _ => {},
      }
    }
    match kind {
      Some(togi_types::IntrinsicCallKind::IsOk) =>
        sink.push(assign(self, self.result_ok_test(span, recv, true))),
      Some(togi_types::IntrinsicCallKind::IsErr) =>
        sink.push(assign(self, self.result_ok_test(span, recv, false))),
      Some(togi_types::IntrinsicCallKind::UnwrapOr) => {
        let default = self.unwrap_default_expr(args, span, body, map, sink);
        sink.push(assign(
          self,
          self.conditional_expr(
            span,
            self.result_ok_test(span, recv, true),
            self.result_field(span, recv, "value"),
            default,
          ),
        ));
      },
      Some(togi_types::IntrinsicCallKind::UnwrapOrElse) =>
        if let Some((params, inner, param_tys)) = self.combinator_closure(args, 1, body) {
          self.push_scope();
          let mut else_sink = Vec::new();
          {
            let kind = self.combinator_entry_kind(
              body,
              &params[0],
              param_tys.as_deref().and_then(|tys| tys.first()),
              Some(&err_ty),
              inner,
            );
            self.bind_param_value_copied(
              &params[0],
              self.result_field(span, recv, "error"),
              span,
              &mut else_sink,
              kind,
              Some(&err_ty),
            );
          }
          self.emit_value_to(
            inner,
            ValueTarget::assign(target),
            body,
            map,
            &mut else_sink,
          );
          self.pop_scope();
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(self, self.result_field(span, recv, "value"))],
            else_sink,
            sink,
          );
        } else {
          let func = self.arg_value_expr(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(self, self.result_field(span, recv, "value"))],
            vec![assign(
              self,
              self.call_expr(
                span,
                func,
                self.combinator_call_args(span, args, vec![self.result_field(span, recv, "error")]),
              ),
            )],
            sink,
          );
        },
      Some(togi_types::IntrinsicCallKind::Map) =>
        if let Some((params, inner, param_tys)) = self.combinator_closure(args, 1, body) {
          self.push_scope();
          let mut then_sink = Vec::new();
          {
            let kind = self.combinator_entry_kind(
              body,
              &params[0],
              param_tys.as_deref().and_then(|tys| tys.first()),
              Some(&ok_ty),
              inner,
            );
            self.bind_param_value_copied(
              &params[0],
              self.result_field(span, recv, "value"),
              span,
              &mut then_sink,
              kind,
              Some(&ok_ty),
            );
          }
          // A lone assignment to the value temporary feeds the
          // `Ok` object directly (no declare-then-assign pair).
          let value_temp = self.fresh_temp();
          let mut inner_sink = Vec::new();
          self.emit_value_to(
            inner,
            ValueTarget::assign(&value_temp),
            body,
            map,
            &mut inner_sink,
          );
          if Self::single_assign_target(&inner_sink).is_some_and(|name| name == value_temp) {
            let (_, expr) =
              Self::single_assign_value(inner_sink).expect("peeked lone assignment must peel");
            then_sink.push(assign(self, ok_object(self, expr)));
          } else {
            then_sink.push(self.declare_temp(span, &value_temp));
            then_sink.extend(inner_sink);
            then_sink.push(assign(
              self,
              ok_object(self, self.ident_expr(span, &value_temp)),
            ));
          }
          self.pop_scope();
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            then_sink,
            vec![assign(self, self.ident_expr(span, recv))],
            sink,
          );
        } else {
          let func = self.arg_value_expr(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(
              self,
              ok_object(
                self,
                self.call_expr(
                  span,
                  func,
                  self
                    .combinator_call_args(span, args, vec![self.result_field(span, recv, "value")]),
                ),
              ),
            )],
            vec![assign(self, self.ident_expr(span, recv))],
            sink,
          );
        },
      Some(togi_types::IntrinsicCallKind::MapErr) =>
        if let Some((params, inner, param_tys)) = self.combinator_closure(args, 1, body) {
          self.push_scope();
          let mut else_sink = Vec::new();
          {
            let kind = self.combinator_entry_kind(
              body,
              &params[0],
              param_tys.as_deref().and_then(|tys| tys.first()),
              Some(&err_ty),
              inner,
            );
            self.bind_param_value_copied(
              &params[0],
              self.result_field(span, recv, "error"),
              span,
              &mut else_sink,
              kind,
              Some(&err_ty),
            );
          }
          let value_temp = self.fresh_temp();
          let mut inner_sink = Vec::new();
          self.emit_value_to(
            inner,
            ValueTarget::assign(&value_temp),
            body,
            map,
            &mut inner_sink,
          );
          if Self::single_assign_target(&inner_sink).is_some_and(|name| name == value_temp) {
            let (_, expr) =
              Self::single_assign_value(inner_sink).expect("peeked lone assignment must peel");
            else_sink.push(assign(self, err_object(self, expr)));
          } else {
            else_sink.push(self.declare_temp(span, &value_temp));
            else_sink.extend(inner_sink);
            else_sink.push(assign(
              self,
              err_object(self, self.ident_expr(span, &value_temp)),
            ));
          }
          self.pop_scope();
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(self, self.ident_expr(span, recv))],
            else_sink,
            sink,
          );
        } else {
          let func = self.arg_value_expr(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(self, self.ident_expr(span, recv))],
            vec![assign(
              self,
              err_object(
                self,
                self.call_expr(
                  span,
                  func,
                  self
                    .combinator_call_args(span, args, vec![self.result_field(span, recv, "error")]),
                ),
              ),
            )],
            sink,
          );
        },
      Some(togi_types::IntrinsicCallKind::AndThen) =>
        if let Some((params, inner, param_tys)) = self.combinator_closure(args, 1, body) {
          self.push_scope();
          let mut then_sink = Vec::new();
          {
            let kind = self.combinator_entry_kind(
              body,
              &params[0],
              param_tys.as_deref().and_then(|tys| tys.first()),
              Some(&ok_ty),
              inner,
            );
            self.bind_param_value_copied(
              &params[0],
              self.result_field(span, recv, "value"),
              span,
              &mut then_sink,
              kind,
              Some(&ok_ty),
            );
          }
          self.emit_value_to(
            inner,
            ValueTarget::assign(target),
            body,
            map,
            &mut then_sink,
          );
          self.pop_scope();
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            then_sink,
            vec![assign(self, self.ident_expr(span, recv))],
            sink,
          );
        } else {
          let func = self.arg_value_expr(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(
              self,
              self.call_expr(
                span,
                func,
                self.combinator_call_args(span, args, vec![self.result_field(span, recv, "value")]),
              ),
            )],
            vec![assign(self, self.ident_expr(span, recv))],
            sink,
          );
        },
      Some(togi_types::IntrinsicCallKind::OrElse) =>
        if let Some((params, inner, param_tys)) = self.combinator_closure(args, 1, body) {
          self.push_scope();
          let mut else_sink = Vec::new();
          {
            let kind = self.combinator_entry_kind(
              body,
              &params[0],
              param_tys.as_deref().and_then(|tys| tys.first()),
              Some(&err_ty),
              inner,
            );
            self.bind_param_value_copied(
              &params[0],
              self.result_field(span, recv, "error"),
              span,
              &mut else_sink,
              kind,
              Some(&err_ty),
            );
          }
          self.emit_value_to(
            inner,
            ValueTarget::assign(target),
            body,
            map,
            &mut else_sink,
          );
          self.pop_scope();
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(self, self.ident_expr(span, recv))],
            else_sink,
            sink,
          );
        } else {
          let func = self.arg_value_expr(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(self, self.ident_expr(span, recv))],
            vec![assign(
              self,
              self.call_expr(
                span,
                func,
                self.combinator_call_args(span, args, vec![self.result_field(span, recv, "error")]),
              ),
            )],
            sink,
          );
        },
      Some(togi_types::IntrinsicCallKind::Expect) => {
        let message = self.arg_value_expr(args, 0, span, body, map, sink);
        self.push_if_else(
          span,
          self.result_ok_test(span, recv, true),
          vec![assign(self, self.result_field(span, recv, "value"))],
          vec![self.error_throw(span, message)],
          sink,
        );
      },
      Some(togi_types::IntrinsicCallKind::Unwrap) => {
        let message = Expression::new_string_literal(
          span,
          self.alloc("called `Result::unwrap()` on an `Err` value"),
          None,
          &self.builder,
        );
        self.push_if_else(
          span,
          self.result_ok_test(span, recv, true),
          vec![assign(self, self.result_field(span, recv, "value"))],
          vec![self.error_throw(span, message)],
          sink,
        );
      },
      Some(togi_types::IntrinsicCallKind::Ok | togi_types::IntrinsicCallKind::Err) => {
        let (field, want_ok) = if kind == Some(togi_types::IntrinsicCallKind::Ok) {
          ("value", true)
        } else {
          ("error", false)
        };
        let payload_ty = self
          .expr_types
          .get(&id.0)
          .and_then(togi_types::Type::option_inner)
          .unwrap_or_else(togi_types::Type::unknown);
        let encoded =
          self.encode_some_expr(span, &payload_ty, || self.result_field(span, recv, field));
        self.push_if_else(
          span,
          self.result_ok_test(span, recv, want_ok),
          vec![assign(self, encoded)],
          vec![assign(self, self.undefined_expr(span))],
          sink,
        );
      },
      _ => sink.push(assign(self, self.result_field(span, recv, "value"))),
    }
  }
}
