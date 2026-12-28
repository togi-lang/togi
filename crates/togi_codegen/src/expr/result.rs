use oxc_ast::ast::{BinaryOperator, Expression, Statement};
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

  /// Pushes `if (test) { then } else { else }` (no `else` when the
  /// else statements are empty) into `sink`.
  pub fn push_if_else(
    &self,
    span: Span,
    test: Expression<'a>,
    then_sink: Vec<Statement<'a>>,
    else_sink: Vec<Statement<'a>>,
    sink: &mut Vec<Statement<'a>>,
  ) {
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
  pub fn intrinsic_result_to(
    &mut self,
    parts: IntrinsicParts<'_>,
    recv: &str,
    target: &str,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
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
          let func = self.arg_temp(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(self, self.result_field(span, recv, "value"))],
            vec![assign(
              self,
              self.call_expr(
                span,
                self.ident_expr(span, &func),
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
          let value_temp = self.fresh_temp();
          then_sink.push(self.declare_temp(span, &value_temp));
          self.emit_value_to(
            inner,
            ValueTarget::assign(&value_temp),
            body,
            map,
            &mut then_sink,
          );
          then_sink.push(assign(
            self,
            ok_object(self, self.ident_expr(span, &value_temp)),
          ));
          self.pop_scope();
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            then_sink,
            vec![assign(self, self.ident_expr(span, recv))],
            sink,
          );
        } else {
          let func = self.arg_temp(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(
              self,
              ok_object(
                self,
                self.call_expr(
                  span,
                  self.ident_expr(span, &func),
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
          else_sink.push(self.declare_temp(span, &value_temp));
          self.emit_value_to(
            inner,
            ValueTarget::assign(&value_temp),
            body,
            map,
            &mut else_sink,
          );
          else_sink.push(assign(
            self,
            err_object(self, self.ident_expr(span, &value_temp)),
          ));
          self.pop_scope();
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(self, self.ident_expr(span, recv))],
            else_sink,
            sink,
          );
        } else {
          let func = self.arg_temp(args, 0, span, body, map, sink);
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
                  self.ident_expr(span, &func),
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
          let func = self.arg_temp(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(
              self,
              self.call_expr(
                span,
                self.ident_expr(span, &func),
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
          let func = self.arg_temp(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            self.result_ok_test(span, recv, true),
            vec![assign(self, self.ident_expr(span, recv))],
            vec![assign(
              self,
              self.call_expr(
                span,
                self.ident_expr(span, &func),
                self.combinator_call_args(span, args, vec![self.result_field(span, recv, "error")]),
              ),
            )],
            sink,
          );
        },
      Some(togi_types::IntrinsicCallKind::Expect) => {
        let message = self.arg_temp(args, 0, span, body, map, sink);
        self.push_if_else(
          span,
          self.result_ok_test(span, recv, true),
          vec![assign(self, self.result_field(span, recv, "value"))],
          vec![self.error_throw(span, self.ident_expr(span, &message))],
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
