use std::collections::BTreeSet;

use oxc_ast::ast::{Expression, LabelIdentifier, Statement};
use oxc_span::Span;
use togi_hir::{
  self,
  Body,
  BodySourceMap,
  CallArg,
  Expr,
  ExprId,
  ForIterable,
  IfCondition,
  JsxTag,
  Param,
  Pattern,
  Statement as HirStatement,
};

use crate::{
  capture::params_captured,
  emitter::{Emitter, span_of},
};

/// A self-tail-call plan: how to recognize a call of the enclosing
/// function and where its arguments land on the next loop iteration.
#[derive(Debug, Clone)]
pub struct TcoCtx {
  /// The function's source name for a plain or local `fn` (its calls
  /// are bare names); `None` for a method, whose calls are recognized
  /// through the resolved method-call table instead.
  pub source_name: Option<String>,
  /// The function's JavaScript name.
  pub js_name: String,
  /// The parameters' JavaScript names, in order: the assignment
  /// targets of a tail self-call (captured before lowering, so a
  /// shadowing `let` at the call site cannot redirect them).
  pub param_js: Vec<String>,
}

impl<'a> Emitter<'a> {
  /// Plans the `_tco` loop for one function (see the module docs):
  /// every parameter must be a plain identifier or wildcard, no
  /// parameter may be captured by a nested closure, the function's
  /// own name must not be rebound in the body, and at least one
  /// tail-position self-call with exactly matching positional arity
  /// must exist. The current scope must already own the parameters'
  /// bindings (for the call-site name checks).
  pub fn plan_tail_call(
    &self,
    ctx: &TcoCtx,
    body: &Body,
    params: &[Param],
    statements: &[HirStatement],
    tail: Option<ExprId>,
  ) -> Option<TcoCtx> {
    let simple_params = params.iter().all(|param| {
      param
        .pattern
        .is_none_or(|pattern| match body.pattern(pattern) {
          Pattern::Wildcard => true,
          Pattern::Bind { name, .. } | Pattern::Identifier { name, .. } => name == &param.name,
          _ => false,
        })
    });
    if !simple_params {
      return None;
    }
    let param_names: BTreeSet<String> = params.iter().map(|param| param.name.clone()).collect();
    if params_captured(body, statements, tail, &param_names) {
      return None;
    }
    if let Some(source) = &ctx.source_name {
      let shadowed = param_names.contains(source)
        || statements
          .iter()
          .any(|stmt| self.stmt_binds_name(body, stmt, source, 0))
        || tail.is_some_and(|tail| self.expr_binds_name(body, tail, source, 0));
      if shadowed {
        return None;
      }
    }
    let found = statements
      .iter()
      .any(|stmt| self.stmt_contains_tco_call(body, stmt, ctx, 0))
      || tail.is_some_and(|tail| self.expr_contains_tco_call(body, tail, ctx, true, false, 0))
      || (tail.is_none()
        && matches!(statements.last(), Some(HirStatement::Expr(last))
          if self.expr_contains_tco_call(body, *last, ctx, true, false, 0)));
    found.then(|| ctx.clone())
  }

  /// The argument values (in parameter order) of `id` when it is a
  /// self-call of the planned function with exactly matching,
  /// purely positional arity: a bare-name call for a plain/local
  /// `fn` (resolving to the function's own binding at this site),
  /// or a resolved method call to the same `Type$name` function for
  /// a method (the receiver, when written as a dot call, first).
  pub fn tco_call_values(&self, body: &Body, id: ExprId, ctx: &TcoCtx) -> Option<Vec<ExprId>> {
    let (callee, args) = match body.exprs.get(id.index()) {
      Some(Expr::Call { callee, args, .. }) => (*callee, args.clone()),
      _ => return None,
    };
    let mut written = Vec::with_capacity(args.len());
    for arg in &args {
      match arg {
        CallArg::Positional(value) => written.push(*value),
        CallArg::Spread(_) | CallArg::Named { .. } => return None,
      }
    }
    if self.intrinsic_calls.contains_key(&id.0) {
      return None;
    }
    if let Some(call) = self.method_calls.get(&id.0) {
      if call.js_name != ctx.js_name {
        return None;
      }
      if call.module != self.from_path {
        return None;
      }
      let mut values: Vec<ExprId> = call.receiver.into_iter().collect();
      values.extend(written);
      return (values.len() == ctx.param_js.len()).then_some(values);
    }
    let source = ctx.source_name.as_ref()?;
    let Some(Expr::Name(name)) = body.exprs.get(callee.index()) else {
      return None;
    };
    if name != source
      || self.lookup(name) != ctx.js_name
      || self.never_kind_of(callee).is_some()
      || self.ctor_of_expr(callee).is_some()
    {
      return None;
    }
    (written.len() == ctx.param_js.len()).then_some(written)
  }

  /// Whether `id` contains an eligible tail self-call: in tail
  /// position (`tail`) it is the call itself; a `return` makes its
  /// value tail wherever it stands. `blocked` (inside a `handle`
  /// expression or a `.try`) and nested closures end the search —
  /// a call there is never the function's own tail.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, each recursing into sub-expressions"
  )]
  pub fn expr_contains_tco_call(
    &self,
    body: &Body,
    id: ExprId,
    ctx: &TcoCtx,
    tail: bool,
    blocked: bool,
    depth: usize,
  ) -> bool {
    if depth > 512 {
      return false;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return false;
    };
    match expr {
      Expr::Call { callee, args, .. } => {
        let (callee, args) = (*callee, args.clone());
        (tail && !blocked && self.tco_call_values(body, id, ctx).is_some())
          || self.expr_contains_tco_call(body, callee, ctx, false, blocked, depth + 1)
          || args.iter().any(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              self.expr_contains_tco_call(body, *value, ctx, false, blocked, depth + 1),
          })
      },
      Expr::Return(value) => match value {
        Some(value) if !blocked =>
          self.expr_contains_tco_call(body, *value, ctx, true, false, depth + 1),
        Some(value) => self.expr_contains_tco_call(body, *value, ctx, false, true, depth + 1),
        None => false,
      },
      Expr::Block {
        statements,
        tail: block_tail,
      } =>
        statements
          .iter()
          .any(|stmt| self.stmt_contains_tco_call(body, stmt, ctx, depth + 1))
          || block_tail.is_some_and(|block_tail| {
            self.expr_contains_tco_call(body, block_tail, ctx, tail, blocked, depth + 1)
          }),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(condition) =>
            self.expr_contains_tco_call(body, *condition, ctx, false, blocked, depth + 1),
          IfCondition::Let { value, .. } =>
            self.expr_contains_tco_call(body, *value, ctx, false, blocked, depth + 1),
        };
        in_condition
          || self.expr_contains_tco_call(body, *then_branch, ctx, tail, blocked, depth + 1)
          || else_branch.is_some_and(|else_id| {
            self.expr_contains_tco_call(body, else_id, ctx, tail, blocked, depth + 1)
          })
      },
      Expr::Match { subject, arms } =>
        self.expr_contains_tco_call(body, *subject, ctx, false, blocked, depth + 1)
          || arms.iter().any(|arm| {
            arm.guard.is_some_and(|guard| {
              self.expr_contains_tco_call(body, guard, ctx, false, blocked, depth + 1)
            }) || self.expr_contains_tco_call(body, arm.body, ctx, tail, blocked, depth + 1)
          }),
      Expr::Unsafe(inner) =>
        self.expr_contains_tco_call(body, *inner, ctx, tail, blocked, depth + 1),
      Expr::Handle { expr, .. } =>
        self.expr_contains_tco_call(body, *expr, ctx, false, true, depth + 1),
      Expr::Try(arg) => self.expr_contains_tco_call(body, *arg, ctx, false, true, depth + 1),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        self.expr_contains_tco_call(body, *left, ctx, false, blocked, depth + 1)
          || self.expr_contains_tco_call(body, *right, ctx, false, blocked, depth + 1),
      Expr::Unary { arg, .. } | Expr::Propagate(arg) | Expr::Await(arg) | Expr::Spread(arg) =>
        self.expr_contains_tco_call(body, *arg, ctx, false, blocked, depth + 1),
      Expr::Array(elements) | Expr::Tuple(elements) => elements
        .iter()
        .any(|e| self.expr_contains_tco_call(body, *e, ctx, false, blocked, depth + 1)),
      Expr::Record { fields } => fields
        .iter()
        .any(|f| self.expr_contains_tco_call(body, f.value(), ctx, false, blocked, depth + 1)),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } =>
        matches!(tag, JsxTag::Component(component) if self.expr_contains_tco_call(body, *component, ctx, false, blocked, depth + 1))
          || attributes
            .iter()
            .any(|a| self.expr_contains_tco_call(body, a.value(), ctx, false, blocked, depth + 1))
          || children
            .iter()
            .any(|e| self.expr_contains_tco_call(body, *e, ctx, false, blocked, depth + 1)),
      Expr::Template { exprs, tag, .. } => tag
        .iter()
        .chain(exprs.iter())
        .any(|e| self.expr_contains_tco_call(body, *e, ctx, false, blocked, depth + 1)),
      Expr::Range { start, end, .. } =>
        self.expr_contains_tco_call(body, *start, ctx, false, blocked, depth + 1)
          || self.expr_contains_tco_call(body, *end, ctx, false, blocked, depth + 1),
      Expr::New { callee, args } =>
        self.expr_contains_tco_call(body, *callee, ctx, false, blocked, depth + 1)
          || args
            .iter()
            .any(|a| self.expr_contains_tco_call(body, *a, ctx, false, blocked, depth + 1)),
      Expr::Index { object, index } =>
        self.expr_contains_tco_call(body, *object, ctx, false, blocked, depth + 1)
          || self.expr_contains_tco_call(body, *index, ctx, false, blocked, depth + 1),
      Expr::Member { object, .. } =>
        self.expr_contains_tco_call(body, *object, ctx, false, blocked, depth + 1),
      Expr::Closure { .. }
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::ImportMeta
      | Expr::Unsupported { .. } => false,
    }
  }

  pub fn stmt_contains_tco_call(
    &self,
    body: &Body,
    stmt: &HirStatement,
    ctx: &TcoCtx,
    depth: usize,
  ) -> bool {
    if depth > 512 {
      return false;
    }
    match stmt {
      HirStatement::Return(value) => value
        .is_some_and(|value| self.expr_contains_tco_call(body, value, ctx, true, false, depth + 1)),
      HirStatement::Let {
        init, else_block, ..
      } =>
        self.expr_contains_tco_call(body, *init, ctx, false, false, depth + 1)
          || else_block.is_some_and(|else_id| {
            self.expr_contains_tco_call(body, else_id, ctx, false, false, depth + 1)
          }),
      HirStatement::Assign { target, value, .. } =>
        self.expr_contains_tco_call(body, *target, ctx, false, false, depth + 1)
          || self.expr_contains_tco_call(body, *value, ctx, false, false, depth + 1),
      HirStatement::Expr(expr) =>
        self.expr_contains_tco_call(body, *expr, ctx, false, false, depth + 1),
      HirStatement::For {
        iterable,
        body: loop_body,
        ..
      } => {
        let in_iterable = match iterable {
          ForIterable::Expr(iterable) =>
            self.expr_contains_tco_call(body, *iterable, ctx, false, false, depth + 1),
          ForIterable::Range { start, end, .. } =>
            self.expr_contains_tco_call(body, *start, ctx, false, false, depth + 1)
              || self.expr_contains_tco_call(body, *end, ctx, false, false, depth + 1),
        };
        in_iterable || self.expr_contains_tco_call(body, *loop_body, ctx, false, false, depth + 1)
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(condition) =>
            self.expr_contains_tco_call(body, *condition, ctx, false, false, depth + 1),
          IfCondition::Let { value, .. } =>
            self.expr_contains_tco_call(body, *value, ctx, false, false, depth + 1),
        };
        in_condition || self.expr_contains_tco_call(body, *loop_body, ctx, false, false, depth + 1)
      },
      HirStatement::LocalFn { .. }
      | HirStatement::Break
      | HirStatement::Continue
      | HirStatement::Unsupported { .. } => false,
    }
  }

  /// Emits a tail self-call (`id`, or the value of a `return id`) as
  /// simultaneous parameter assignment plus `continue _tco`: every
  /// argument is evaluated into a fresh temporary first, so a swap
  /// like `f(b, a + b)` reads the old parameters throughout. Returns
  /// whether `id` was such a call under an active plan.
  pub fn emit_tail_self_call(
    &mut self,
    id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) -> bool {
    let Some(ctx) = self.tco.clone() else {
      return false;
    };
    let call_id = match body.exprs.get(id.index()) {
      Some(Expr::Return(Some(inner))) => *inner,
      _ => id,
    };
    let Some(values) = self.tco_call_values(body, call_id, &ctx) else {
      return false;
    };
    let span = span_of(map.expr_range(call_id));
    let mut temps = Vec::with_capacity(values.len());
    for value in values {
      let temp = self.fresh_temp();
      sink.push(self.declare_temp(span, &temp));
      self.assign_expr_to(value, &temp, body, map, sink);
      temps.push(temp);
    }
    for (param, temp) in ctx.param_js.iter().zip(&temps) {
      sink.push(self.assign_to(span, param, self.ident_expr(span, temp)));
    }
    sink.push(Statement::new_continue_statement(
      span,
      Some(LabelIdentifier::new(
        span,
        self.ident("_tco"),
        &self.builder,
      )),
      &self.builder,
    ));
    true
  }

  /// Wraps a planned function's statements in its `_tco: while
  /// (true)` loop. The trailing bare `return` is the implicit
  /// fallthrough (a body that can reach its end without returning)
  /// and is unreachable on every path that returns or tail-calls.
  /// The label keeps user `break`/`continue` aimed at their own
  /// inner loops.
  pub fn wrap_tco_loop(&self, span: Span, mut statements: Vec<Statement<'a>>) -> Statement<'a> {
    statements.push(Statement::new_return_statement(span, None, &self.builder));
    let loop_stmt = Statement::new_while_statement(
      span,
      Expression::new_boolean_literal(span, true, &self.builder),
      self.block_statement(span, statements),
      &self.builder,
    );
    Statement::new_labeled_statement(
      span,
      LabelIdentifier::new(span, self.ident("_tco"), &self.builder),
      loop_stmt,
      &self.builder,
    )
  }
}
