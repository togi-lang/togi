use oxc_allocator::ArenaVec;
use oxc_ast::ast::{
  ArrayExpressionElement,
  BinaryOperator,
  Expression,
  Statement,
  VariableDeclarationKind,
};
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
  NeverKind,
  Param,
  Statement as HirStatement,
};

use crate::{
  analysis::expr_contains_await,
  effects::handle::HandleParts,
  emitter::{Emitter, span_of},
  expr::value::ValueTarget,
};

impl<'a> Emitter<'a> {
  /// `['Ask', 'Raise']`: the effect names a `ctl` trampoline handles
  /// (built fresh per loop, ADR-0016).
  pub fn ctl_handled_array(&self, span: Span, names: &[String]) -> Expression<'a> {
    let mut elements = ArenaVec::new_in(&self.builder);
    for name in names {
      elements.push(ArrayExpressionElement::from(
        Expression::new_string_literal(span, self.alloc(name), None, &self.builder),
      ));
    }
    Expression::new_array_expression(span, elements, &self.builder)
  }

  /// `throw new Error('unhandled effect ' + req.effect + '::' + req.op)`.
  pub fn ctl_unhandled_throw(&self, span: Span, req: &str) -> Statement<'a> {
    let effect = self.member_expr(span, self.ident_expr(span, req), "effect");
    let message = Expression::new_binary_expression(
      span,
      Expression::new_binary_expression(
        span,
        Expression::new_string_literal(span, self.alloc("unhandled effect "), None, &self.builder),
        BinaryOperator::Addition,
        effect,
        &self.builder,
      ),
      BinaryOperator::Addition,
      Expression::new_binary_expression(
        span,
        Expression::new_string_literal(span, self.alloc("::"), None, &self.builder),
        BinaryOperator::Addition,
        self.member_expr(span, self.ident_expr(span, req), "op"),
        &self.builder,
      ),
      &self.builder,
    );
    self.throw_statement(span, NeverKind::Panic, Some(message))
  }

  /// `expr`, awaited when the trampoline is async.
  pub fn ctl_maybe_await(
    &self,
    span: Span,
    expr: Expression<'a>,
    is_async: bool,
  ) -> Expression<'a> {
    if is_async {
      Expression::new_await_expression(span, expr, &self.builder)
    } else {
      expr
    }
  }

  /// `$gen.next(arg?)` for a trampoline generator variable, awaited
  /// when the trampoline drives an async generator.
  pub fn ctl_next_call(
    &self,
    span: Span,
    gen_var: &str,
    arg: Option<Expression<'a>>,
    is_async: bool,
  ) -> Expression<'a> {
    let next = self.member_expr(span, self.ident_expr(span, gen_var), "next");
    let call = self.call_expr(span, next, arg.into_iter().collect());
    self.ctl_maybe_await(span, call, is_async)
  }

  /// Whether the function `callee` names has the native `Async`
  /// effect in its (pruned) type's row.
  fn callee_row_is_async(&self, callee: ExprId) -> bool {
    self
      .expr_types
      .get(&callee.0)
      .and_then(togi_types::Type::effect_row)
      .is_some_and(|row| {
        row
          .effects
          .iter()
          .any(|app| app.is_native() && app.name == "Async")
      })
  }

  /// Whether `id`'s own level (nested closures excluded) calls a
  /// generator function whose row also carries `Async` — an
  /// `async function*` the sync wrapper cannot `yield*` into, even
  /// where the call site carries no syntactic `.await` (the row-only
  /// route to an async trampoline) — or an `Option`/`Result`
  /// combinator whose callback is invoked at an async convention
  /// (`Async` plain or `AsyncGen`): the branch emits `await`/
  /// delegation with no syntactic `.await` at this call site, so the
  /// wrapper must be async too.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, like the other analysis walks"
  )]
  pub(crate) fn expr_calls_async_gen(&self, body: &Body, id: ExprId, depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return false;
    };
    match expr {
      Expr::Call { callee, args, .. } =>
        (self.callee_is_gen(*callee) && self.callee_row_is_async(*callee))
          || (self.intrinsic_calls.contains_key(&id.0) && {
            // An `Option`/`Result` combinator whose callback is an
            // async generator: the branch delegates into it, so the
            // handle drives an async generator.
            let cb = args.iter().find_map(|arg| match arg {
              CallArg::Positional(value) => Some(*value),
              _ => None,
            });
            cb.and_then(|cb| self.array_callback_mode(id, cb))
              .is_some_and(togi_types::ConcreteMode::is_async)
          })
          || self.expr_calls_async_gen(body, *callee, depth + 1)
          || args.iter().any(|arg| match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } =>
              self.expr_calls_async_gen(body, *value, depth + 1),
          }),
      Expr::Block { statements, tail } =>
        statements
          .iter()
          .any(|stmt| self.stmt_calls_async_gen(body, stmt, depth + 1))
          || tail.is_some_and(|tail| self.expr_calls_async_gen(body, tail, depth + 1)),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(condition) => self.expr_calls_async_gen(body, *condition, depth + 1),
          IfCondition::Let { value, .. } => self.expr_calls_async_gen(body, *value, depth + 1),
        };
        in_condition
          || self.expr_calls_async_gen(body, *then_branch, depth + 1)
          || else_branch.is_some_and(|else_id| self.expr_calls_async_gen(body, else_id, depth + 1))
      },
      Expr::Match { subject, arms } =>
        self.expr_calls_async_gen(body, *subject, depth + 1)
          || arms.iter().any(|arm| {
            arm
              .guard
              .is_some_and(|guard| self.expr_calls_async_gen(body, guard, depth + 1))
              || self.expr_calls_async_gen(body, arm.body, depth + 1)
          }),
      Expr::Unsafe(inner) => self.expr_calls_async_gen(body, *inner, depth + 1),
      Expr::Handle { expr, clauses } =>
        self.expr_calls_async_gen(body, *expr, depth + 1)
          || clauses.iter().any(|clause| {
            let clause_body = match clause {
              togi_hir::HandlerClause::Operation { body, .. }
              | togi_hir::HandlerClause::Return { body, .. } => *body,
            };
            self.expr_calls_async_gen(body, clause_body, depth + 1)
          }),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        self.expr_calls_async_gen(body, *left, depth + 1)
          || self.expr_calls_async_gen(body, *right, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Try(arg)
      | Expr::Propagate(arg)
      | Expr::Await(arg)
      | Expr::Spread(arg) => self.expr_calls_async_gen(body, *arg, depth + 1),
      Expr::Return(value) =>
        value.is_some_and(|value| self.expr_calls_async_gen(body, value, depth + 1)),
      Expr::Array(elements) | Expr::Tuple(elements) => elements
        .iter()
        .any(|e| self.expr_calls_async_gen(body, *e, depth + 1)),
      Expr::Record { fields } => fields
        .iter()
        .any(|f| self.expr_calls_async_gen(body, f.value(), depth + 1)),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } =>
        matches!(tag, JsxTag::Component(component) if self.expr_calls_async_gen(body, *component, depth + 1))
          || attributes
            .iter()
            .any(|a| self.expr_calls_async_gen(body, a.value(), depth + 1))
          || children
            .iter()
            .any(|e| self.expr_calls_async_gen(body, *e, depth + 1)),
      Expr::Template { exprs, tag, .. } => tag
        .iter()
        .chain(exprs.iter())
        .any(|e| self.expr_calls_async_gen(body, *e, depth + 1)),
      Expr::Range { start, end, .. } =>
        self.expr_calls_async_gen(body, *start, depth + 1)
          || self.expr_calls_async_gen(body, *end, depth + 1),
      Expr::New { callee, args } =>
        self.expr_calls_async_gen(body, *callee, depth + 1)
          || args
            .iter()
            .any(|a| self.expr_calls_async_gen(body, *a, depth + 1)),
      Expr::Index { object, index } =>
        self.expr_calls_async_gen(body, *object, depth + 1)
          || self.expr_calls_async_gen(body, *index, depth + 1),
      Expr::Member { object, .. } => self.expr_calls_async_gen(body, *object, depth + 1),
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

  fn stmt_calls_async_gen(&self, body: &Body, stmt: &HirStatement, depth: usize) -> bool {
    if depth > 512 {
      return false;
    }
    match stmt {
      HirStatement::Let {
        init, else_block, ..
      } =>
        self.expr_calls_async_gen(body, *init, depth + 1)
          || else_block.is_some_and(|else_id| self.expr_calls_async_gen(body, else_id, depth + 1)),
      HirStatement::Assign { target, value, .. } =>
        self.expr_calls_async_gen(body, *target, depth + 1)
          || self.expr_calls_async_gen(body, *value, depth + 1),
      HirStatement::Expr(expr) => self.expr_calls_async_gen(body, *expr, depth + 1),
      HirStatement::Return(value) =>
        value.is_some_and(|value| self.expr_calls_async_gen(body, value, depth + 1)),
      HirStatement::For {
        iterable,
        body: loop_body,
        ..
      } => {
        let in_iterable = match iterable {
          ForIterable::Expr(iterable) => self.expr_calls_async_gen(body, *iterable, depth + 1),
          ForIterable::Range { start, end, .. } =>
            self.expr_calls_async_gen(body, *start, depth + 1)
              || self.expr_calls_async_gen(body, *end, depth + 1),
        };
        in_iterable || self.expr_calls_async_gen(body, *loop_body, depth + 1)
      },
      HirStatement::While {
        condition,
        body: loop_body,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(condition) => self.expr_calls_async_gen(body, *condition, depth + 1),
          IfCondition::Let { value, .. } => self.expr_calls_async_gen(body, *value, depth + 1),
        };
        in_condition || self.expr_calls_async_gen(body, *loop_body, depth + 1)
      },
      HirStatement::LocalFn { .. }
      | HirStatement::Break
      | HirStatement::Continue
      | HirStatement::Unsupported { .. } => false,
    }
  }

  /// Whether this `ctl` handle needs the async trampoline: the
  /// handled expression awaits at its own level or calls an
  /// `async function*`, or any clause (operation or `return`) awaits
  /// at its own level (its arrow is then `async`). Pure-sync handles
  /// stay synchronous.
  pub fn ctl_handle_is_async(
    &self,
    body: &Body,
    expr: ExprId,
    clauses: &[togi_hir::HandlerClause],
  ) -> bool {
    expr_contains_await(body, expr, 0)
      || self.expr_calls_async_gen(body, expr, 0)
      || clauses.iter().any(|clause| {
        let clause_body = match clause {
          togi_hir::HandlerClause::Operation { body, .. }
          | togi_hir::HandlerClause::Return { body, .. } => *body,
        };
        expr_contains_await(body, clause_body, 0) || self.expr_calls_async_gen(body, clause_body, 0)
      })
  }

  /// The handled expression as a generator function value: its body
  /// runs with `evidence` in scope and yields `ctl` requests. An
  /// async wrapper is an `async function*`, so a direct `.await`
  /// (or a `yield*` into an async generator) inside the handled
  /// expression is legal. `use_ctl_exit` fixes the representation
  /// of exits the wrapper returns (see `exit_use_ctl`): `std`
  /// `CtlExit` instances for a `std`-driven handle, else the
  /// representation the enclosing inline loop decided.
  #[allow(
    clippy::too_many_arguments,
    reason = "the wrapper parts bundled like the other lowering helpers"
  )]
  pub fn ctl_wrapper_function(
    &mut self,
    span: Span,
    expr: ExprId,
    body: &Body,
    map: &BodySourceMap,
    evidence: &str,
    is_async: bool,
    use_ctl_exit: bool,
  ) -> Expression<'a> {
    let wrapper_temp = self.fresh_temp();
    let mut wrapper_body: Vec<Statement<'a>> = Vec::new();
    wrapper_body.push(self.declare_temp(span, &wrapper_temp));
    let saved_evidence = self.evidence.clone();
    let saved_async_resume = self.async_resume.take();
    let saved_gen_resume = self.gen_resume.take();
    let saved_tail_resume = std::mem::take(&mut self.tail_resume_calls);
    let saved_inline_ctl = std::mem::take(&mut self.inline_ctl);
    let saved_exit = self.push_synthetic_exit_region();
    let saved_gen = self.in_gen;
    let saved_async_gen = self.in_async_gen;
    self.evidence = Some(evidence.to_owned());
    self.in_gen = true;
    self.in_async_gen = is_async;
    self.exit_use_ctl.push(use_ctl_exit);
    self.push_scope();
    if let Some(scope) = self.scopes.last_mut() {
      scope.js_names.insert(evidence.to_owned());
    }
    self.assign_expr_to(expr, &wrapper_temp, body, map, &mut wrapper_body);
    self.pop_scope();
    self.exit_use_ctl.pop();
    self.async_resume = saved_async_resume;
    self.gen_resume = saved_gen_resume;
    self.tail_resume_calls = saved_tail_resume;
    self.inline_ctl = saved_inline_ctl;
    self.exit_region = saved_exit;
    self.in_gen = saved_gen;
    self.in_async_gen = saved_async_gen;
    self.evidence = saved_evidence;
    wrapper_body.push(Statement::new_return_statement(
      span,
      Some(self.ident_expr(span, &wrapper_temp)),
      &self.builder,
    ));
    Expression::new_function_expression(
      span,
      oxc_ast::ast::FunctionType::FunctionExpression,
      None,
      true,
      is_async,
      false,
      None,
      None,
      self.formal_params(&[], &[], span),
      None,
      Some(self.function_body_boxed(span, wrapper_body)),
      &self.builder,
    )
  }

  /// A general `handle` with `ctl` clauses lowered for `target`
  /// (ADR-0016): the handled expression runs inside a local
  /// generator function, and the `@togi-lang/std` driver for this
  /// (async × generator) flavour drives it. `resume(val)` re-enters
  /// the driver and returns the final result; a clause that returns
  /// without calling it aborts the `handle` with its own value. A
  /// request for an effect this handle does not handle is re-yielded
  /// to the enclosing generator when there is one (via the
  /// generator drivers, `yield*`), and throws otherwise. The `std`
  /// driver has no tail-resume marker, so clauses treat `resume` as
  /// an ordinary call.
  #[allow(
    clippy::too_many_arguments,
    reason = "the handle parts bundled like the other lowering helpers"
  )]
  #[allow(
    clippy::too_many_lines,
    reason = "the handle parts bundled like the other lowering helpers"
  )]
  pub fn lower_handle_ctl_to(
    &mut self,
    parts: HandleParts<'_>,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
    clause_effects: &[(String, String)],
    ctl_effects: &[(String, String)],
    return_clause: Option<&(Vec<Param>, ExprId)>,
  ) {
    let HandleParts {
      id,
      expr,
      clauses,
      target,
    } = parts;
    let span = span_of(map.expr_range(id));
    let outer_evidence = self.evidence.clone();
    let outer_gen = self.in_gen;
    let mut handled_names: Vec<String> = Vec::new();
    for (effect, _) in ctl_effects {
      if !handled_names.contains(effect) {
        handled_names.push(effect.clone());
      }
    }
    let is_async = self.ctl_handle_is_async(body, expr, clauses);
    let object = self.handlers_object(
      span,
      clauses,
      clause_effects,
      ctl_effects,
      is_async,
      body,
      map,
    );
    let return_arrow = return_clause.map(|(params, clause_body)| {
      // The trampoline drives the return arrow as a generator
      // (awaiting its steps whenever the handle is async), so the
      // arrow must be an async generator in lockstep — not only
      // when its own body happens to contain a syntactic `.await`
      // (`lower_arrow`'s detection).
      self.lower_clause_arrow(
        body,
        map,
        span,
        params,
        *clause_body,
        false,
        is_async,
        is_async,
        true,
        true,
      )
    });
    let new_evidence = self.evidence_name_after(outer_evidence.as_deref());
    // A general `ctl` handle is driven by `@togi-lang/std` (ADR-0016):
    // the wrapper and clauses are `std`-driven code, so their exits
    // are `CtlExit` instances.
    let wrapper_fn =
      self.ctl_wrapper_function(span, expr, body, map, &new_evidence, is_async, true);
    let driver_exported = match (is_async, outer_gen) {
      (false, false) => "handleCtl",
      (true, false) => "handleCtlAsync",
      (false, true) => "handleCtlGen",
      (true, true) => "handleCtlAsyncGen",
    };
    let helper_name = self.ctl_std_local(driver_exported);
    let result_var = self.fresh_temp();
    let call = self.call_expr(span, self.ident_expr(span, &helper_name), vec![
      self.call_expr(span, wrapper_fn, Vec::new()),
      self.ident_expr(span, &new_evidence),
      self.ctl_handled_array(span, &handled_names),
      return_arrow.unwrap_or_else(|| Expression::new_null_literal(span, &self.builder)),
    ]);
    let driven = if outer_gen {
      self.yield_expr(span, true, call)
    } else {
      self.ctl_maybe_await(span, call, is_async)
    };
    let mut block: Vec<Statement<'a>> = Vec::new();
    block.push(self.variable_statement(
      span,
      VariableDeclarationKind::Const,
      &new_evidence,
      Some(object),
    ));
    block.push(self.declare_temp(span, &result_var));
    block.push(self.assign_to(span, &result_var, driven));
    self.emit_handle_exit_checks(span, &result_var, body, map, &mut block);
    match target {
      ValueTarget::Assign(name) => {
        let name = name.clone();
        block.push(self.assign_to(span, &name, self.ident_expr(span, &result_var)));
      },
      ValueTarget::Return | ValueTarget::ReturnUnit => {
        self.emit_return_into(
          span,
          Some(self.ident_expr(span, &result_var)),
          body,
          map,
          &mut block,
        );
      },
      ValueTarget::Discard => {
        block.push(self.expr_statement(span, self.ident_expr(span, &result_var)));
      },
    }
    sink.push(self.block_statement(span, block));
  }
}
