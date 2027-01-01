use oxc_allocator::ArenaVec;
use oxc_ast::ast::{BinaryOperator, BindingPattern, Expression, IdentifierName, Statement};
use oxc_span::Span;
use togi_hir::{
  self,
  BinaryOp,
  Body,
  BodySourceMap,
  CallArg,
  Expr,
  ExprId,
  IfCondition,
  JsxTag,
  ResolvedExpr,
  UnaryOp,
};

use crate::emitter::Emitter;

/// The parts of a `?` lowering, bundled for the helpers.
#[derive(Clone, Copy)]
pub struct PropagateParts<'a> {
  /// The propagate expression itself (its typed kind is keyed by it).
  pub id: ExprId,
  pub argument: ExprId,
  pub target: &'a str,
  pub span: Span,
}

impl<'a> Emitter<'a> {
  /// `expr?` (ADR-0013 companion): `?` early-returns on
  /// `None`/`Err`. Inference typed the operand (see
  /// `BodyTypes::propagates`), so only the one check its type
  /// calls for is emitted: an `Option` tests `== null` and
  /// returns `undefined` (decoding a nested-`None` payload, see
  /// ADR-0015); a `Result` tests `.ok === false` and returns the
  /// `Err` object itself. An opaque (`Extern`/`Unknown`) operand
  /// keeps the runtime shape test as a fallback.
  pub fn lower_propagate(
    &mut self,
    id: ExprId,
    argument: ExprId,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let result = self.fresh_temp();
    sink.push(self.declare_temp(span, &result));
    self.lower_propagate_to(
      PropagateParts {
        id,
        argument,
        target: &result,
        span,
      },
      body,
      map,
      sink,
    );
    self.ident_expr(span, &result)
  }

  /// `lower_propagate` writing its unwrapped value straight to the
  /// already-declared `target`, instead of a fresh result temporary
  /// the caller then copies (`target = _t`). A plain-name operand is
  /// tested in place — reading it repeatedly is side-effect free and
  /// nothing between the tests assigns to it — so it needs no
  /// operand temporary either; any other operand is evaluated once
  /// into one (a `.try` operand writes that temporary directly).
  pub fn lower_propagate_to(
    &mut self,
    parts: PropagateParts<'_>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let PropagateParts {
      id,
      argument,
      target,
      span,
    } = parts;
    let mut temp = if self.is_simple_name(body, argument)
      && let Some(Expr::Name(name)) = body.exprs.get(argument.index())
    {
      self.lookup(name)
    } else {
      String::new()
    };
    if temp.is_empty() {
      temp = self.fresh_temp();
      sink.push(self.declare_temp(span, &temp));
      self.assign_expr_to(argument, &temp, body, map, sink);
    }
    let kind = self
      .propagates
      .get(&id.0)
      .copied()
      .unwrap_or(togi_types::PropagateKind::Dynamic);
    match kind {
      togi_types::PropagateKind::Option => {
        let mut block = Vec::new();
        self.emit_exit_return_into(span, None, body, map, &mut block);
        let return_none_block = self.block_statement(span, block);
        let is_null = Expression::new_binary_expression(
          span,
          self.ident_expr(span, &temp),
          BinaryOperator::Equality,
          Expression::new_null_literal(span, &self.builder),
          &self.builder,
        );
        sink.push(Statement::new_if_statement(
          span,
          is_null,
          return_none_block,
          None,
          &self.builder,
        ));
        let payload_ty = self
          .expr_types
          .get(&argument.0)
          .and_then(togi_types::Type::option_inner)
          .unwrap_or_else(togi_types::Type::unknown);
        let value = self.decode_option_expr(span, &payload_ty, || self.ident_expr(span, &temp));
        sink.push(self.assign_to(span, target, value));
      },
      togi_types::PropagateKind::Result => {
        let is_err = Expression::new_binary_expression(
          span,
          self.member_expr(span, self.ident_expr(span, &temp), "ok"),
          BinaryOperator::StrictEquality,
          Expression::new_boolean_literal(span, false, &self.builder),
          &self.builder,
        );
        let mut block = Vec::new();
        self.emit_exit_return_into(
          span,
          Some(self.ident_expr(span, &temp)),
          body,
          map,
          &mut block,
        );
        sink.push(Statement::new_if_statement(
          span,
          is_err,
          self.block_statement(span, block),
          None,
          &self.builder,
        ));
        let value = self.member_expr(span, self.ident_expr(span, &temp), "value");
        sink.push(self.assign_to(span, target, value));
      },
      togi_types::PropagateKind::Dynamic => {
        self.lower_propagate_dynamic(span, &temp, target, body, map, sink);
      },
    }
  }

  /// The runtime-shape fallback for an opaque (`Extern`/`Unknown`)
  /// `?` operand: `null` returns `undefined`; an object with a
  /// boolean `ok` unwraps as a `Result`, returning the `Err`
  /// object itself on failure; anything else passes through.
  pub fn lower_propagate_dynamic(
    &mut self,
    span: Span,
    temp: &str,
    target: &str,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let mut none_block = Vec::new();
    self.emit_exit_return_into(span, None, body, map, &mut none_block);
    let is_null = Expression::new_binary_expression(
      span,
      self.ident_expr(span, temp),
      BinaryOperator::Equality,
      Expression::new_null_literal(span, &self.builder),
      &self.builder,
    );
    sink.push(Statement::new_if_statement(
      span,
      is_null,
      self.block_statement(span, none_block),
      None,
      &self.builder,
    ));
    let is_err = self.result_test(span, temp, Some(false));
    let mut err_block = Vec::new();
    self.emit_exit_return_into(
      span,
      Some(self.ident_expr(span, temp)),
      body,
      map,
      &mut err_block,
    );
    sink.push(Statement::new_if_statement(
      span,
      is_err,
      self.block_statement(span, err_block),
      None,
      &self.builder,
    ));
    let is_result = self.result_test(span, temp, None);
    let value = self.member_expr(span, self.ident_expr(span, temp), "value");
    sink.push(self.assign_to(
      span,
      target,
      self.conditional_expr(span, is_result, value, self.ident_expr(span, temp)),
    ));
  }

  /// `typeof temp === 'object' && temp !== null && typeof temp.ok ===
  /// 'boolean'` (`&& temp.ok === want` when `want` is given).
  pub fn result_test(&self, span: Span, temp: &str, want: Option<bool>) -> Expression<'a> {
    let ok_member = || {
      let property = IdentifierName::new(span, self.ident("ok"), &self.builder);
      Expression::new_static_member_expression(
        span,
        self.ident_expr(span, temp),
        property,
        false,
        &self.builder,
      )
    };
    let mut parts = vec![
      self.typeof_is(span, self.ident_expr(span, temp), "object"),
      self.not_null(span, self.ident_expr(span, temp)),
      self.typeof_is(span, ok_member(), "boolean"),
    ];
    if let Some(want) = want {
      parts.push(Expression::new_binary_expression(
        span,
        ok_member(),
        BinaryOperator::StrictEquality,
        Expression::new_boolean_literal(span, want, &self.builder),
        &self.builder,
      ));
    }
    self.and_all(span, parts)
  }

  /// `expr.await` (ADR-0007): an oxc `AwaitExpression` in the current
  /// sink. Hoisted statements from the operand (flattened `if`/`match`
  /// subjects) land in the same sink first, so `.await.try` keeps the
  /// whole await inside the `try` block and catches the rejection.
  pub fn lower_await(
    &mut self,
    argument: ExprId,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let saved_awaited = self.awaited_call.replace(argument);
    let argument = self.lower_expr(body, map, argument, sink);
    self.awaited_call = saved_awaited;
    Expression::new_await_expression(span, argument, &self.builder)
  }

  /// `expr.try` (ADR-0013): an inline `try`/`catch` producing a
  /// `Result`: `{ ok: true, value }` on success, `{ ok: false, error }`
  /// with whatever was thrown (Error or not) on failure.
  pub fn lower_try(
    &mut self,
    argument: ExprId,
    span: Span,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> Expression<'a> {
    let result = self.fresh_temp();
    sink.push(self.declare_temp(span, &result));
    self.lower_try_to(argument, span, &result, body, map, sink);
    self.ident_expr(span, &result)
  }

  /// `lower_try` writing its `Result` straight to the
  /// already-declared `target`, instead of a fresh temporary the
  /// caller then copies (`target = _t`).
  pub fn lower_try_to(
    &mut self,
    argument: ExprId,
    span: Span,
    target: &str,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    let mut try_sink = Vec::new();
    let value = self.lower_expr(body, map, argument, &mut try_sink);
    try_sink.push(self.assign_to(
      span,
      target,
      self.make_object(span, vec![
        (
          "ok".to_owned(),
          Expression::new_boolean_literal(span, true, &self.builder),
        ),
        ("value".to_owned(), value),
      ]),
    ));
    let error_name = self.fresh_temp();
    let mut catch_sink = Vec::new();
    if self.exit_region.synthetic {
      // A branded completion thrown through the clause (a
      // non-tail `resume` whose continuation exits the enclosing
      // function) must pass on untouched: a user `.try` never
      // sees it (ADR-0016).
      catch_sink.push(Statement::new_if_statement(
        span,
        self.ctl_exit_check(span, &error_name),
        self.block_statement(span, vec![Statement::new_throw_statement(
          span,
          self.ident_expr(span, &error_name),
          &self.builder,
        )]),
        None,
        &self.builder,
      ));
    }
    catch_sink.push(self.assign_to(
      span,
      target,
      self.make_object(span, vec![
        (
          "ok".to_owned(),
          Expression::new_boolean_literal(span, false, &self.builder),
        ),
        ("error".to_owned(), self.ident_expr(span, &error_name)),
      ]),
    ));
    let block_boxed = |emitter: &Self, statements: Vec<Statement<'a>>| {
      let mut arena = ArenaVec::new_in(&emitter.builder);
      for statement in statements {
        arena.push(statement);
      }
      oxc_ast::ast::BlockStatement::boxed(span, arena, &emitter.builder)
    };
    let param = oxc_ast::ast::CatchParameter::new(
      span,
      BindingPattern::new_binding_identifier(span, self.ident(&error_name), &self.builder),
      None,
      &self.builder,
    );
    let handler = oxc_ast::ast::CatchClause::boxed(
      span,
      Some(param),
      block_boxed(self, catch_sink),
      &self.builder,
    );
    sink.push(Statement::new_try_statement(
      span,
      block_boxed(self, try_sink),
      Some(handler),
      None,
      &self.builder,
    ));
  }

  /// A block that is a single tail expression (a ternary branch).
  pub fn branch_tail(body: &Body, branch_id: ExprId) -> Option<ExprId> {
    match body.exprs.get(branch_id.index()) {
      Some(Expr::Block { statements, tail }) if statements.is_empty() => *tail,
      _ => None,
    }
  }

  /// The parts of a ternary-eligible `if`: plain-expression condition,
  /// single-tail-expression branches, `else if` chains allowed.
  pub fn ternary_parts(&self, body: &Body, id: ExprId) -> Option<(ExprId, ExprId, Option<ExprId>)> {
    let Expr::If {
      condition: IfCondition::Expr(condition),
      then_branch,
      else_branch,
    } = body.exprs.get(id.index())?
    else {
      return None;
    };
    let (condition, then_branch, else_branch) = (*condition, *then_branch, *else_branch);
    if !self.is_pure(body, condition, 0) {
      return None;
    }
    let then_tail = Self::branch_tail(body, then_branch)?;
    if !self.is_pure(body, then_tail, 0) {
      return None;
    }
    if let Some(else_id) = else_branch {
      match body.exprs.get(else_id.index()) {
        Some(Expr::Block { .. }) => {
          let tail = Self::branch_tail(body, else_id)?;
          if !self.is_pure(body, tail, 0) {
            return None;
          }
        },
        Some(Expr::If { .. }) => {
          self.ternary_parts(body, else_id)?;
        },
        _ => return None,
      }
    }
    Some((condition, then_tail, else_branch))
  }

  /// Whether `id` can be lowered as a pure JavaScript expression (no
  /// statements hoisted into the sink, no repeated evaluation).
  pub fn is_pure(&self, body: &Body, id: ExprId, depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    match body.exprs.get(id.index()) {
      Some(Expr::Name(_)) => self.never_kind_of(id).is_none(),
      Some(
        Expr::StringLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::BooleanLiteral(_)
        | Expr::ImportMeta
        | Expr::Closure { .. }
        | Expr::Path(_),
      ) => true,
      Some(Expr::Member { object, .. }) => self.is_pure(body, *object, depth + 1),
      Some(Expr::Index { object, index }) =>
        self.is_pure(body, *object, depth + 1) && self.is_pure(body, *index, depth + 1),
      Some(Expr::Call { callee, args, .. }) => {
        if self.intrinsic_calls.contains_key(&id.0)
          || self.special_member_payload(body, *callee).is_some()
          || self
            .some_payloads
            .get(&id.0)
            .is_some_and(togi_types::Type::may_be_empty)
        {
          return false;
        }
        self.never_kind_of(*callee).is_none()
          && !matches!(
            self.expr_resolved.get(&callee.0),
            Some(ResolvedExpr::InspectBuiltin)
          )
          && self.is_pure(body, *callee, depth + 1)
          && args.iter().all(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              self.is_pure(body, *value, depth + 1),
          })
      },
      Some(Expr::New { callee, args }) =>
        self.is_pure(body, *callee, depth + 1)
          && args.iter().all(|arg| self.is_pure(body, *arg, depth + 1)),
      Some(Expr::Binary { op, left, right }) => {
        if matches!(op, BinaryOp::Equal | BinaryOp::NotEqual)
          && !Self::is_non_nan_literal(body, *left)
          && !Self::is_non_nan_literal(body, *right)
        {
          return self.is_pure(body, *left, depth + 1)
            && self.is_pure(body, *right, depth + 1)
            && self.is_simple_name(body, *left)
            && self.is_simple_name(body, *right);
        }
        self.is_pure(body, *left, depth + 1) && self.is_pure(body, *right, depth + 1)
      },
      Some(Expr::Unary { arg, .. } | Expr::Await(arg) | Expr::Spread(arg)) =>
        self.is_pure(body, *arg, depth + 1),
      Some(Expr::Array(elements) | Expr::Tuple(elements)) =>
        elements.iter().all(|e| self.is_pure(body, *e, depth + 1)),
      Some(Expr::Record { fields }) => fields
        .iter()
        .all(|f| self.is_pure(body, f.value(), depth + 1)),
      Some(Expr::Jsx {
        tag,
        attributes,
        children,
      }) =>
        matches!(tag, JsxTag::Component(component) if self.is_pure(body, *component, depth + 1))
          && attributes
            .iter()
            .all(|a| self.is_pure(body, a.value(), depth + 1))
          && children.iter().all(|e| self.is_pure(body, *e, depth + 1)),
      Some(Expr::Template { exprs, tag, .. }) =>
        tag.is_none() && exprs.iter().all(|e| self.is_pure(body, *e, depth + 1)),
      Some(Expr::Pipe { left, right }) =>
        self.is_pure(body, *left, depth + 1) && self.is_pure(body, *right, depth + 1),
      Some(Expr::If { .. }) => self.ternary_parts(body, id).is_some(),
      Some(
        Expr::Block { .. }
        | Expr::Range { .. }
        | Expr::Unsafe(_)
        | Expr::Match { .. }
        | Expr::Try(_)
        | Expr::Propagate(_)
        | Expr::Return(_)
        | Expr::Break
        | Expr::Continue
        | Expr::Unsupported { .. }
        | Expr::Handle { .. },
      )
      | None => false,
    }
  }

  /// A plain name reference codegen can re-emit verbatim. A classified
  /// constructor name is not one: it lowers to a value, so equality
  /// temp-binds it like any other operand.
  pub fn is_simple_name(&self, body: &Body, id: ExprId) -> bool {
    matches!(body.exprs.get(id.index()), Some(Expr::Name(_))) && self.ctor_of_expr(id).is_none()
  }

  pub fn is_non_nan_literal(body: &Body, id: ExprId) -> bool {
    match body.exprs.get(id.index()) {
      Some(Expr::StringLiteral(_) | Expr::BooleanLiteral(_) | Expr::NumberLiteral(_)) => true,
      Some(Expr::Unary {
        op: UnaryOp::Negate | UnaryOp::Plus,
        arg,
      }) => matches!(body.exprs.get(arg.index()), Some(Expr::NumberLiteral(_))),
      _ => false,
    }
  }
}
