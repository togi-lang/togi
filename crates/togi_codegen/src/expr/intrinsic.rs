use oxc_ast::ast::{BinaryOperator, Expression, Statement, VariableDeclarationKind};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, CallArg, Expr, ExprId, Pattern};

use crate::{emitter::Emitter, expr::value::ValueTarget};

/// The parts of an intrinsic method call, bundled for the helpers.
#[derive(Clone, Copy)]
pub struct IntrinsicParts<'a> {
  /// The call expression itself (its intrinsic record is keyed by it).
  pub id: ExprId,
  pub object: ExprId,
  pub name: &'a str,
  pub args: &'a [CallArg],
  pub span: Span,
}

impl<'a> Emitter<'a> {
  /// Emits an intrinsic `Option`/`Result` method call (inference
  /// recorded it in `intrinsic_calls`) into `sink`, returning a
  /// temporary holding the result. The receiver is evaluated once
  /// into its own temporary; closures passed to the method are
  /// called directly in the branch that needs them.
  pub fn lower_intrinsic(
    &mut self,
    parts: IntrinsicParts<'_>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let result = self.fresh_temp();
    sink.push(self.declare_temp(parts.span, &result));
    self.lower_intrinsic_to(parts, &result, body, map, sink);
    self.ident_expr(parts.span, &result)
  }

  /// `lower_intrinsic` writing straight to the caller's `target`.
  pub fn lower_intrinsic_to(
    &mut self,
    parts: IntrinsicParts<'_>,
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
    let is_result = self
      .intrinsic_calls
      .get(&id.0)
      .is_some_and(|call| call.is_result);
    // A literal `None` subject needs no presence test for the
    // methods that only inspect or pass the absence through (and
    // evaluating `None` itself has no side effects to preserve).
    if !is_result
      && self
        .ctor_of_expr(object)
        .is_some_and(|target| target.kind == togi_hir::ConstructorKind::None)
      && self.lower_known_none_to(
        IntrinsicParts {
          id,
          object,
          name,
          args,
          span,
        },
        target,
        body,
        map,
        sink,
      )
    {
      return;
    }
    // A literal `Err(…)` subject: its payload still evaluates
    // exactly once into the receiver temporary below, but the
    // `Ok` test is known on entry.
    let known_err = is_result
      && matches!(
        body.exprs.get(object.index()),
        Some(Expr::Call { callee, .. })
          if self.ctor_of_expr(*callee).is_some_and(|t| t.kind == togi_hir::ConstructorKind::Err)
      );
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
    let parts = IntrinsicParts {
      id,
      object,
      name,
      args,
      span,
    };
    if is_result {
      self.intrinsic_result_to(parts, &recv, target, body, map, sink, known_err);
    } else {
      self.intrinsic_option_to(parts, &recv, target, body, map, sink);
    }
  }

  /// A literal-`None` receiver's methods that never run a closure
  /// body, written straight to `target` with no test (the eager
  /// argument evaluation the branchy form did before its test is
  /// kept). `false` for the methods that do run on `None`
  /// (`unwrapOrElse`/`orElse`, handled by the normal form).
  pub fn lower_known_none_to(
    &mut self,
    parts: IntrinsicParts<'_>,
    target: &str,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> bool {
    use togi_types::IntrinsicCallKind;
    let IntrinsicParts {
      id,
      name,
      args,
      span,
      ..
    } = parts;
    let kind = self
      .intrinsic_calls
      .get(&id.0)
      .map(|call| call.kind)
      .or_else(|| IntrinsicCallKind::from_method(name));
    let assign = |emitter: &Self, value: Expression<'a>| emitter.assign_to(span, target, value);
    match kind {
      Some(IntrinsicCallKind::IsSome) => {
        sink.push(assign(
          self,
          Expression::new_boolean_literal(span, false, &self.builder),
        ));
      },
      Some(IntrinsicCallKind::IsNone) => {
        sink.push(assign(
          self,
          Expression::new_boolean_literal(span, true, &self.builder),
        ));
      },
      Some(IntrinsicCallKind::Map | IntrinsicCallKind::AndThen) => {
        if self.combinator_closure(args, 1, body).is_none() {
          let _ = self.arg_value_expr(args, 0, span, body, map, sink);
        }
        sink.push(assign(self, self.undefined_expr(span)));
      },
      Some(IntrinsicCallKind::UnwrapOr) => {
        let default = self.unwrap_default_expr(args, span, body, map, sink);
        sink.push(assign(self, default));
      },
      Some(IntrinsicCallKind::OkOr) => {
        let error = self.arg_value_expr(args, 0, span, body, map, sink);
        sink.push(assign(
          self,
          self.make_object(span, vec![
            (
              "ok".to_owned(),
              Expression::new_boolean_literal(span, false, &self.builder),
            ),
            ("error".to_owned(), error),
          ]),
        ));
      },
      Some(IntrinsicCallKind::Expect) => {
        let message = self.arg_value_expr(args, 0, span, body, map, sink);
        sink.push(self.error_throw(span, message));
      },
      Some(IntrinsicCallKind::Unwrap) => {
        let message = Expression::new_string_literal(
          span,
          self.alloc("called `Option::unwrap()` on a `None` value"),
          None,
          &self.builder,
        );
        sink.push(self.error_throw(span, message));
      },
      _ => return false,
    }
    true
  }

  /// The JavaScript name `value` may be re-read under instead of a
  /// fresh temporary: a generated temporary (nothing can write it),
  /// or the subject itself when it is a plain name no statement in
  /// this body ever assigns. Anything else must be captured once —
  /// intervening argument evaluation could change what a re-read
  /// would see.
  pub fn reusable_subject(body: &Body, object: ExprId, value: &Expression<'a>) -> Option<String> {
    let Expression::Identifier(reference) = value else {
      return None;
    };
    let js = reference.name.as_str().to_owned();
    if Self::is_temp_ident(value) {
      return Some(js);
    }
    Self::subject_never_written(body, object).then_some(js)
  }

  /// Whether `object` is a plain name bound in this body that no
  /// assignment statement anywhere in the body writes (through any
  /// member/index root). Conservative across shadowing: any write
  /// to the same spelling anywhere keeps the temporary.
  pub fn subject_never_written(body: &Body, object: ExprId) -> bool {
    let name: &String = match body.exprs.get(object.index()) {
      Some(Expr::Name(name)) => name,
      _ => return false,
    };
    if name == "_" {
      return false;
    }
    let bound = body.params.iter().any(|param| &param.name == name)
      || body.patterns.iter().any(|pattern| match pattern {
        Pattern::Bind { name: bound, .. } | Pattern::Identifier { name: bound, .. } => {
          bound == name
        },
        _ => false,
      })
      || body.exprs.iter().any(|expr| {
        matches!(expr, Expr::Closure { params, .. } if params.iter().any(|p| &p.name == name))
      });
    if !bound {
      return false;
    }
    let writes_name = |target: ExprId| -> bool {
      let mut root = target;
      loop {
        match body.exprs.get(root.index()) {
          Some(Expr::Member { object, .. } | Expr::Index { object, .. }) => root = *object,
          Some(Expr::Name(root_name)) => return root_name == name,
          _ => return false,
        }
      }
    };
    let scan = |statements: &[togi_hir::Statement]| -> bool {
      statements.iter().any(|statement| {
        matches!(statement, togi_hir::Statement::Assign { target, .. } if writes_name(*target))
      })
    };
    if scan(&body.statements) {
      return false;
    }
    body.exprs.iter().all(|expr| match expr {
      Expr::Block { statements, .. } => !scan(statements),
      _ => true,
    })
  }

  /// Evaluates call argument `index` once into `sink` and returns
  /// its expression: a plain identifier is reused as-is (a read
  /// with no side effects, so no rename temporary), anything else
  /// is captured into a temporary exactly like `arg_temp`.
  pub fn arg_value_expr(
    &mut self,
    args: &[CallArg],
    index: usize,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let Some(id) = Self::call_arg_expr(args, index) else {
      return self.undefined_expr(span);
    };
    let value_span = crate::emitter::span_of(map.expr_range(id));
    let value = self.lower_expr(body, map, id, sink);
    if matches!(value, Expression::Identifier(_)) {
      return value;
    }
    let temp = self.fresh_temp();
    sink.push(self.variable_statement(
      value_span,
      VariableDeclarationKind::Const,
      &temp,
      Some(value),
    ));
    self.ident_expr(value_span, &temp)
  }

  /// The `Option<T>` intrinsic methods, emitted inline against the
  /// receiver temporary `recv` (the encoded `Option`, `null`-ish
  /// when `None`). Payloads decode per ADR-0015.
  #[allow(
    clippy::too_many_lines,
    reason = "one match arm per intrinsic method, each a branch or two"
  )]
  pub fn intrinsic_option_to(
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
    let inner_ty = self
      .expr_types
      .get(&object.0)
      .and_then(togi_types::Type::option_inner)
      .unwrap_or_else(togi_types::Type::unknown);
    let is_none = |emitter: &Self| {
      Expression::new_binary_expression(
        span,
        emitter.ident_expr(span, recv),
        BinaryOperator::Equality,
        Expression::new_null_literal(span, &emitter.builder),
        &emitter.builder,
      )
    };
    let decode = |emitter: &Self| {
      emitter.decode_option_expr(span, &inner_ty, || emitter.ident_expr(span, recv))
    };
    let assign = |emitter: &Self, value: Expression<'a>| emitter.assign_to(span, target, value);
    let kind = self
      .intrinsic_calls
      .get(&id.0)
      .map(|call| call.kind)
      .or_else(|| togi_types::IntrinsicCallKind::from_method(name));
    match kind {
      Some(togi_types::IntrinsicCallKind::IsSome) => sink.push(assign(
        self,
        Expression::new_binary_expression(
          span,
          self.ident_expr(span, recv),
          BinaryOperator::Inequality,
          Expression::new_null_literal(span, &self.builder),
          &self.builder,
        ),
      )),
      Some(togi_types::IntrinsicCallKind::IsNone) => sink.push(assign(self, is_none(self))),
      Some(togi_types::IntrinsicCallKind::UnwrapOr) => {
        let default = self.unwrap_default_expr(args, span, body, map, sink);
        sink.push(assign(
          self,
          self.conditional_expr(span, is_none(self), default, decode(self)),
        ));
      },
      Some(togi_types::IntrinsicCallKind::UnwrapOrElse) =>
        if let Some((_, inner, _)) = self.combinator_closure(args, 0, body) {
          let mut then_sink = Vec::new();
          self.emit_value_to(
            inner,
            ValueTarget::assign(target),
            body,
            map,
            &mut then_sink,
          );
          self.push_if_else(
            span,
            is_none(self),
            then_sink,
            vec![assign(self, decode(self))],
            sink,
          );
        } else {
          let func = self.arg_value_expr(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            is_none(self),
            vec![assign(
              self,
              self.call_expr(
                span,
                func,
                self.combinator_call_args(span, args, Vec::new()),
              ),
            )],
            vec![assign(self, decode(self))],
            sink,
          );
        },
      Some(togi_types::IntrinsicCallKind::Map) => {
        let out_ty = self
          .expr_types
          .get(&id.0)
          .and_then(togi_types::Type::option_inner)
          .unwrap_or_else(togi_types::Type::unknown);
        if let Some((params, inner, param_tys)) = self.combinator_closure(args, 1, body) {
          self.push_scope();
          let mut else_sink = Vec::new();
          {
            let kind = self.combinator_entry_kind(
              body,
              &params[0],
              param_tys.as_deref().and_then(|tys| tys.first()),
              Some(&inner_ty),
              inner,
            );
            self.bind_param_value_copied(
              &params[0],
              decode(self),
              span,
              &mut else_sink,
              kind,
              Some(&inner_ty),
            );
          }
          if out_ty.may_be_empty() {
            // Emit to a private sink first: a lone assignment to the
            // value temporary feeds the encoding directly, with no
            // declare-then-assign pair in the branch.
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
              let value = self.encode_some_value(span, &out_ty, expr, &mut else_sink);
              else_sink.push(assign(self, value));
            } else {
              else_sink.push(self.declare_temp(span, &value_temp));
              else_sink.extend(inner_sink);
              let value = self.encode_some_value(
                span,
                &out_ty,
                self.ident_expr(span, &value_temp),
                &mut else_sink,
              );
              else_sink.push(assign(self, value));
            }
          } else {
            self.emit_value_to(
              inner,
              ValueTarget::assign(target),
              body,
              map,
              &mut else_sink,
            );
          }
          self.pop_scope();
          self.push_if_else(
            span,
            is_none(self),
            vec![assign(self, self.undefined_expr(span))],
            else_sink,
            sink,
          );
        } else {
          let func = self.arg_value_expr(args, 0, span, body, map, sink);
          let call = self.call_expr(
            span,
            func,
            self.combinator_call_args(span, args, vec![decode(self)]),
          );
          let mut else_sink = Vec::new();
          let value = self.encode_some_value(span, &out_ty, call, &mut else_sink);
          else_sink.push(assign(self, value));
          self.push_if_else(
            span,
            is_none(self),
            vec![assign(self, self.undefined_expr(span))],
            else_sink,
            sink,
          );
        }
      },
      Some(togi_types::IntrinsicCallKind::AndThen) =>
        if let Some((params, inner, param_tys)) = self.combinator_closure(args, 1, body) {
          self.push_scope();
          let mut else_sink = Vec::new();
          {
            let kind = self.combinator_entry_kind(
              body,
              &params[0],
              param_tys.as_deref().and_then(|tys| tys.first()),
              Some(&inner_ty),
              inner,
            );
            self.bind_param_value_copied(
              &params[0],
              decode(self),
              span,
              &mut else_sink,
              kind,
              Some(&inner_ty),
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
            is_none(self),
            vec![assign(self, self.undefined_expr(span))],
            else_sink,
            sink,
          );
        } else {
          let func = self.arg_value_expr(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            is_none(self),
            vec![assign(self, self.undefined_expr(span))],
            vec![assign(
              self,
              self.call_expr(
                span,
                func,
                self.combinator_call_args(span, args, vec![decode(self)]),
              ),
            )],
            sink,
          );
        },
      Some(togi_types::IntrinsicCallKind::OrElse) =>
        if let Some((_, inner, _)) = self.combinator_closure(args, 0, body) {
          let mut then_sink = Vec::new();
          self.emit_value_to(
            inner,
            ValueTarget::assign(target),
            body,
            map,
            &mut then_sink,
          );
          self.push_if_else(
            span,
            is_none(self),
            then_sink,
            vec![assign(self, self.ident_expr(span, recv))],
            sink,
          );
        } else {
          let func = self.arg_value_expr(args, 0, span, body, map, sink);
          self.push_if_else(
            span,
            is_none(self),
            vec![assign(
              self,
              self.call_expr(
                span,
                func,
                self.combinator_call_args(span, args, Vec::new()),
              ),
            )],
            vec![assign(self, self.ident_expr(span, recv))],
            sink,
          );
        },
      Some(togi_types::IntrinsicCallKind::Expect) => {
        let message = self.arg_value_expr(args, 0, span, body, map, sink);
        self.push_if_else(
          span,
          is_none(self),
          vec![self.error_throw(span, message)],
          vec![assign(self, decode(self))],
          sink,
        );
      },
      Some(togi_types::IntrinsicCallKind::Unwrap) => {
        let message = Expression::new_string_literal(
          span,
          self.alloc("called `Option::unwrap()` on a `None` value"),
          None,
          &self.builder,
        );
        self.push_if_else(
          span,
          is_none(self),
          vec![self.error_throw(span, message)],
          vec![assign(self, decode(self))],
          sink,
        );
      },
      Some(togi_types::IntrinsicCallKind::OkOr) => {
        let error = self.arg_value_expr(args, 0, span, body, map, sink);
        self.push_if_else(
          span,
          is_none(self),
          vec![assign(
            self,
            self.make_object(span, vec![
              (
                "ok".to_owned(),
                Expression::new_boolean_literal(span, false, &self.builder),
              ),
              ("error".to_owned(), error),
            ]),
          )],
          vec![assign(
            self,
            self.make_object(span, vec![
              (
                "ok".to_owned(),
                Expression::new_boolean_literal(span, true, &self.builder),
              ),
              ("value".to_owned(), decode(self)),
            ]),
          )],
          sink,
        );
      },
      _ => sink.push(assign(self, decode(self))),
    }
  }
}
