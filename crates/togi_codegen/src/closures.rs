use std::collections::BTreeSet;

use oxc_ast::ast::{ArrowFunctionBody, Declaration, Expression, FunctionType, Statement};
use oxc_span::Span;
use togi_hir::{self, Body, BodySourceMap, Expr, ExprId, Param, Statement as HirStatement};
use togi_syntax::TextRange;

use crate::{
  analysis::expr_contains_await,
  emitter::{Emitter, span_of},
  expr::value::ValueTarget,
  tco::TcoCtx,
};

impl<'a> Emitter<'a> {
  /// Whether `id`'s type row has an open effect variable: such a
  /// closure/local `fn` can be instantiated with a `ctl` effect, so
  /// it emits as a generator (call sites check at runtime).
  pub fn expr_row_has_var(&self, id: ExprId) -> bool {
    self
      .expr_types
      .get(&id.0)
      .and_then(togi_types::Type::effect_row)
      .is_some_and(|row| crate::emitter::row_has_var(&row))
  }

  /// The lowered parameter types of the closure expression `id`
  /// (its `Function` type's parameters, in declaration order), for
  /// the resolved-identity entry copy; `None` when inference
  /// recorded no function type for it.
  pub fn closure_param_types(&self, id: ExprId) -> Option<Vec<togi_types::Type>> {
    match self.expr_types.get(&id.0).map(togi_types::Type::data) {
      Some(togi_types::TypeData::Function { params, .. }) => Some(params.clone()),
      _ => None,
    }
  }

  /// Emits a local `fn` (ticket 04) as a nested JS `function`
  /// declaration — hoisting comes from JavaScript. The name was
  /// pre-bound by `pre_bind_local_fns`, so recursive and sibling
  /// references inside the body resolve through the outer scope.
  #[allow(
    clippy::too_many_lines,
    reason = "the local function parts bundled like the other lowering helpers"
  )]
  pub fn emit_local_fn(
    &mut self,
    name: &str,
    id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
  ) {
    // A local `fn` emits once per variant it is referenced at in
    // this body (ADR-0007), resolved against the enclosing variant.
    let own = self
      .value_conventions
      .get(&id.0)
      .map_or_else(togi_types::FnConvention::default, |vc| vc.own);
    let mut modes: BTreeSet<togi_types::ConcreteMode> = BTreeSet::new();
    for (call_id, convention) in &self.call_conventions.clone() {
      if let Some(togi_hir::Expr::Call { callee, .. }) =
        body.exprs.get(togi_hir::ExprId(*call_id).index())
      {
        let named = match body.exprs.get(callee.index()) {
          Some(togi_hir::Expr::Name(n)) => n == name,
          Some(togi_hir::Expr::Path(n)) => n.len() == 1 && n[0] == name,
          _ => false,
        };
        if named {
          modes.insert(convention.effective(self.variant));
        }
      }
    }
    for (expr_id, vc) in &self.value_conventions.clone() {
      let named = match body.exprs.get(togi_hir::ExprId(*expr_id).index()) {
        Some(togi_hir::Expr::Name(n)) => n == name,
        Some(togi_hir::Expr::Path(n)) => n.len() == 1 && n[0] == name,
        _ => false,
      };
      if named && let Some(slot) = vc.slot {
        modes.insert(slot.effective(self.variant));
      }
    }
    if !own.enclosing {
      // A concrete local `fn` emits once at its own convention;
      // heavier slots adapt it where it is passed.
      modes.clear();
    }
    if modes.is_empty() {
      modes.insert(own.effective(self.variant));
    }
    for mode in modes {
      self.emit_local_fn_mode(name, id, body, map, sink, mode, own.concrete());
    }
  }

  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "the local function mode parts bundled like the other lowering helpers"
  )]
  fn emit_local_fn_mode(
    &mut self,
    name: &str,
    id: ExprId,
    body: &Body,
    map: &BodySourceMap,
    sink: &mut Vec<Statement<'a>>,
    mode: togi_types::ConcreteMode,
    concrete: togi_types::ConcreteMode,
  ) {
    let span = span_of(map.expr_range(id));
    let Expr::Closure {
      params,
      body: closure_body,
      ..
    } = body.expr(id).clone()
    else {
      return;
    };
    let js_name = crate::emitter::variant_name(&self.lookup(name), mode, concrete);
    let param_tys = self.closure_param_types(id);
    let ranges = map
      .closure_param_ranges
      .get(id.index())
      .map_or(&[][..], Vec::as_slice);
    let needs_evidence = self.expr_needs_evidence(id);
    let evidence_param = needs_evidence.then(|| self.evidence_name_after(None));
    let ret_id = match body.expr(closure_body) {
      Expr::Block { tail, .. } => *tail,
      _ => Some(closure_body),
    };
    let jsx_eligible = self.jsx_component_eligible(body, &params, ret_id, evidence_param.is_some());
    self.push_scope();
    let block_statements: &[HirStatement] = match body.expr(closure_body) {
      Expr::Block { statements, .. } => statements,
      _ => &[],
    };
    let (formal, skip, destructured_params) = self.bind_and_formal_params(
      &params,
      ranges,
      span,
      body,
      block_statements,
      evidence_param.as_deref(),
      &[],
      jsx_eligible,
    );
    let jsx_props_js = if jsx_eligible {
      self.lookup(&params[0].name)
    } else {
      String::new()
    };
    let jsx_evidence = evidence_param.clone().unwrap_or_default();
    let saved_evidence = self.evidence.clone();
    let saved_force = std::mem::replace(&mut self.force_bind_evidence, 0);
    if let Some(evidence) = &evidence_param {
      self.evidence = Some(evidence.clone());
    }
    let is_gen = mode.is_ctl();
    let tco_ctx =
      if expr_contains_await(body, closure_body, 0) || mode != togi_types::ConcreteMode::Direct {
        None
      } else {
        let param_js: Vec<String> = params
          .iter()
          .map(|param| self.lookup(&param.name))
          .collect();
        let candidate = TcoCtx {
          source_name: Some(name.to_owned()),
          js_name: js_name.clone(),
          param_js,
        };
        let (plan_statements, plan_tail): (&[HirStatement], Option<ExprId>) =
          match body.expr(closure_body) {
            Expr::Block { statements, tail } => (statements, *tail),
            _ => (&[], Some(closure_body)),
          };
        self.plan_tail_call(&candidate, body, &params, plan_statements, plan_tail)
      };
    let saved_tco = self.tco.clone();
    self.tco.clone_from(&tco_ctx);
    let saved_ensures = std::mem::take(&mut self.ensures);
    let saved_async_resume = self.async_resume.take();
    let saved_gen_resume = self.gen_resume.take();
    let saved_tail_resume = std::mem::take(&mut self.tail_resume_calls);
    // A local `fn` is a new function boundary like an arrow: an
    // enclosing loop's bounds-check elision frames never apply
    // inside it (the `fn` may run after the loop, or after the
    // array changed) — the same clearing `lower_arrow` does.
    let saved_bounds_frames = std::mem::take(&mut self.bounds_frames);
    let saved_inline_ctl = std::mem::take(&mut self.inline_ctl);
    let saved_exit = self.push_real_exit_region();
    let saved_gen = self.in_gen;
    let saved_variant = self.variant;
    let saved_async_gen = self.in_async_gen;
    self.in_gen = is_gen;
    self.in_async_gen = mode == togi_types::ConcreteMode::AsyncGen;
    self.variant = mode;
    let mut inner = Vec::new();
    if jsx_eligible {
      inner.push(self.jsx_evidence_unpack_statement(span, &jsx_evidence, &jsx_props_js));
    }
    // Value semantics (ADR-0006): a local `fn`'s parameters copy on
    // entry like a top-level function's (see `param_entry_copies`).
    let entry_copies = self.param_entry_copies(
      span,
      body,
      &params,
      param_tys.as_deref(),
      Some(closure_body),
      &destructured_params,
    );
    inner.extend(entry_copies);
    if let Expr::Block { statements, tail } = body.expr(closure_body).clone() {
      self.emit_body_contents(body, map, &statements, tail, &skip, &mut inner);
    } else if self.is_never_statement_expr(body, closure_body) {
      self.lower_expr_statement_into(closure_body, body, map, &mut inner);
    } else {
      self.emit_value_to(closure_body, ValueTarget::Return, body, map, &mut inner);
    }
    self.in_gen = saved_gen;
    self.variant = saved_variant;
    self.in_async_gen = saved_async_gen;
    self.evidence = saved_evidence;
    self.force_bind_evidence = saved_force;
    self.tco = saved_tco;
    self.ensures = saved_ensures;
    self.async_resume = saved_async_resume;
    self.gen_resume = saved_gen_resume;
    self.tail_resume_calls = saved_tail_resume;
    self.bounds_frames = saved_bounds_frames;
    self.inline_ctl = saved_inline_ctl;
    self.restore_exit_region(saved_exit);
    self.pop_scope();
    let inner = if tco_ctx.is_some() {
      vec![self.wrap_tco_loop(span, inner)]
    } else {
      inner
    };
    let function_body = self.function_body_boxed(span, inner);
    let binding = oxc_ast::ast::BindingIdentifier::new(span, self.ident(&js_name), &self.builder);
    let declaration = Declaration::new_function_declaration(
      span,
      FunctionType::FunctionDeclaration,
      Some(binding),
      is_gen,
      mode.is_async() || expr_contains_await(body, closure_body, 0),
      false,
      None,
      None,
      formal,
      None,
      Some(function_body),
      &self.builder,
    );
    sink.push(Statement::from(declaration));
  }

  /// A closure over `params`/`closure_body`: the shared arrow
  /// lowering for arrows and handler clauses. `evidence_param`, when
  /// given, is the trailing `$h` parameter and the evidence in
  /// scope inside the body; otherwise the enclosing evidence (if
  /// any) is captured lexically.
  #[allow(
    clippy::too_many_arguments,
    clippy::fn_params_excessive_bools,
    reason = "the arrow parts bundled like the other lowering helpers"
  )]
  #[allow(
    clippy::too_many_lines,
    reason = "the arrow parts bundled like the other lowering helpers"
  )]
  pub fn lower_arrow(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    span: Span,
    params: &[Param],
    closure_body: ExprId,
    ranges: &[TextRange],
    evidence_param: Option<&str>,
    mode: togi_types::ConcreteMode,
    force_async: bool,
    await_resume: bool,
    param_tys: Option<&[togi_types::Type]>,
    exit_synthetic: bool,
    yield_resume: bool,
    tail_resume_calls: BTreeSet<u32>,
  ) -> Expression<'a> {
    let ret_id = match body.expr(closure_body) {
      Expr::Block { tail, .. } => *tail,
      _ => Some(closure_body),
    };
    let jsx_eligible = self.jsx_component_eligible(body, params, ret_id, evidence_param.is_some());
    self.push_scope();
    let block_statements: &[HirStatement] = match body.expr(closure_body) {
      Expr::Block { statements, .. } => statements,
      _ => &[],
    };
    let (formal, skip, destructured_params) = self.bind_and_formal_params(
      params,
      ranges,
      span,
      body,
      block_statements,
      evidence_param,
      &[],
      jsx_eligible,
    );
    let jsx_props_js = if jsx_eligible {
      self.lookup(&params[0].name)
    } else {
      String::new()
    };
    let jsx_evidence = evidence_param.unwrap_or_default().to_owned();
    // A nested arrow is a new function boundary: an outer async
    // clause's `resume` is not awaited inside it. An async `ctl`
    // clause (`await_resume`) re-arms it for its own `resume` below.
    let saved_async_resume = self.async_resume.take();
    if await_resume {
      let resume_js = self.lookup("resume");
      let depth = self.scopes.len();
      self.async_resume = Some((resume_js, depth));
    }
    let saved_gen_resume = self.gen_resume.take();
    if yield_resume {
      let resume_js = self.lookup("resume");
      let depth = self.scopes.len();
      self.gen_resume = Some((resume_js, depth));
    }
    let saved_tail_resume = std::mem::replace(&mut self.tail_resume_calls, tail_resume_calls);
    // A nested arrow is a new function boundary: bounds-check
    // elision frames of an enclosing loop never apply inside it
    // (the closure may run after the loop, or after the array
    // changed) — the same clearing `exit_loops` gets below.
    let saved_bounds_frames = std::mem::take(&mut self.bounds_frames);
    let saved_inline_ctl = std::mem::take(&mut self.inline_ctl);
    let saved_exit = if exit_synthetic {
      let region = self.push_synthetic_exit_region();
      (region, Vec::new())
    } else {
      self.push_real_exit_region()
    };
    let saved_evidence = self.evidence.clone();
    let saved_force = std::mem::replace(&mut self.force_bind_evidence, 0);
    if let Some(evidence) = evidence_param {
      self.evidence = Some(evidence.to_owned());
    }
    let saved_tco = self.tco.take();
    let saved_normalize = std::mem::replace(&mut self.normalize_option_return, false);
    let saved_ensures = std::mem::take(&mut self.ensures);
    let saved_gen = self.in_gen;
    let saved_variant = self.variant;
    let saved_async_gen = self.in_async_gen;
    self.in_gen = mode.is_ctl();
    self.in_async_gen = mode == togi_types::ConcreteMode::AsyncGen;
    self.variant = mode;
    let mut inner = Vec::new();
    if jsx_eligible {
      inner.push(self.jsx_evidence_unpack_statement(span, &jsx_evidence, &jsx_props_js));
    }
    // Value semantics (ADR-0006): an arrow's parameters copy on
    // entry like a top-level function's (see `param_entry_copies`).
    // Handler clauses pass no resolved types: the written-type rule
    // applies when annotated, else the body-use fallback decides.
    let entry_copies = self.param_entry_copies(
      span,
      body,
      params,
      param_tys,
      Some(closure_body),
      &destructured_params,
    );
    inner.extend(entry_copies);
    let arrow_body = if let Expr::Block { statements, tail } = body.expr(closure_body).clone() {
      self.emit_body_contents(body, map, &statements, tail, &skip, &mut inner);
      ArrowFunctionBody::FunctionBody(
        self.function_body_boxed(span_of(map.expr_range(closure_body)), inner),
      )
    } else if self.is_never_statement_expr(body, closure_body) {
      self.lower_expr_statement_into(closure_body, body, map, &mut inner);
      ArrowFunctionBody::FunctionBody(
        self.function_body_boxed(span_of(map.expr_range(closure_body)), inner),
      )
    } else if matches!(
      body.expr(closure_body),
      Expr::Match { .. } | Expr::Unsafe(_)
    ) || (matches!(body.expr(closure_body), Expr::If { .. })
      && self.ternary_parts(body, closure_body).is_none())
    {
      self.emit_value_to(closure_body, ValueTarget::Return, body, map, &mut inner);
      ArrowFunctionBody::FunctionBody(
        self.function_body_boxed(span_of(map.expr_range(closure_body)), inner),
      )
    } else if self.expr_is_unit(closure_body) && !self.is_never_statement_expr(body, closure_body) {
      // S5: a `()`-returning clause/closure evaluates its body for
      // effects and returns `undefined`, never a discarded tail.
      self.lower_expr_statement_into(closure_body, body, map, &mut inner);
      inner.push(Statement::new_return_statement(
        span_of(map.expr_range(closure_body)),
        None,
        &self.builder,
      ));
      ArrowFunctionBody::FunctionBody(
        self.function_body_boxed(span_of(map.expr_range(closure_body)), inner),
      )
    } else {
      let value = self.lower_expr(body, map, closure_body, &mut inner);
      if inner.is_empty() && !mode.is_ctl() {
        ArrowFunctionBody::from(value)
      } else {
        let return_span = span_of(map.expr_range(closure_body));
        inner.push(Statement::new_return_statement(
          return_span,
          Some(value),
          &self.builder,
        ));
        ArrowFunctionBody::FunctionBody(self.function_body_boxed(return_span, inner))
      }
    };
    self.evidence = saved_evidence;
    self.force_bind_evidence = saved_force;
    self.in_gen = saved_gen;
    self.variant = saved_variant;
    self.in_async_gen = saved_async_gen;
    self.tco = saved_tco;
    self.normalize_option_return = saved_normalize;
    self.ensures = saved_ensures;
    self.async_resume = saved_async_resume;
    self.gen_resume = saved_gen_resume;
    self.tail_resume_calls = saved_tail_resume;
    self.bounds_frames = saved_bounds_frames;
    self.inline_ctl = saved_inline_ctl;
    if exit_synthetic {
      self.exit_region = saved_exit.0;
      // Loops pushed inside the clause are balanced by their own
      // lowering; the enclosing stack is untouched.
    } else {
      self.restore_exit_region(saved_exit);
    }
    self.pop_scope();
    if mode.is_ctl() {
      let function_body = match arrow_body {
        ArrowFunctionBody::FunctionBody(function_body) => function_body,
        _ => self.function_body_boxed(span, Vec::new()),
      };
      Expression::new_function_expression(
        span,
        FunctionType::FunctionExpression,
        None,
        true,
        mode.is_async() || expr_contains_await(body, closure_body, 0),
        false,
        None,
        None,
        formal,
        None,
        Some(function_body),
        &self.builder,
      )
    } else {
      Expression::new_arrow_function_expression(
        span,
        force_async || mode.is_async() || expr_contains_await(body, closure_body, 0),
        None,
        formal,
        None,
        arrow_body,
        &self.builder,
      )
    }
  }

  /// An arrow closure (ADR-0008): where its row needs evidence it
  /// takes the trailing `$h` parameter (ADR-0007), so an operation
  /// reaches the handler nearest its call, never the one in scope
  /// at its creation. Handing the closure to JavaScript wraps it
  /// then, at that sink (ADR-0016).
  pub fn lower_closure(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    id: ExprId,
    params: &[Param],
    closure_body: ExprId,
  ) -> Expression<'a> {
    let span = span_of(map.expr_range(id));
    let ranges = map
      .closure_param_ranges
      .get(id.index())
      .map_or(&[][..], Vec::as_slice);
    let evidence_param = self
      .expr_needs_evidence(id)
      .then(|| self.evidence_name_after(None));
    let mode = self.value_conventions.get(&id.0).map_or_else(
      || {
        if self.expr_performs_ctl(id) || self.expr_row_has_var(id) {
          togi_types::ConcreteMode::Gen
        } else {
          togi_types::ConcreteMode::Direct
        }
      },
      |vc| vc.own.effective(self.variant),
    );
    let param_tys = self.closure_param_types(id);
    self.lower_arrow(
      body,
      map,
      span,
      params,
      closure_body,
      ranges,
      evidence_param.as_deref(),
      mode,
      false,
      false,
      param_tys.as_deref(),
      false,
      false,
      BTreeSet::new(),
    )
  }

  /// A handler clause (`op(params) => body`, or the `return` clause)
  /// as a plain arrow: it always runs with the evidence in scope at
  /// the `handle` (the outer evidence), captured lexically.
  #[allow(
    clippy::too_many_arguments,
    clippy::fn_params_excessive_bools,
    reason = "the clause parts bundled like the other lowering helpers"
  )]
  pub fn lower_clause_arrow(
    &mut self,
    body: &Body,
    map: &BodySourceMap,
    span: Span,
    params: &[Param],
    clause_body: ExprId,
    with_resume: bool,
    ctl_async: bool,
    force_async: bool,
    is_return_clause: bool,
    ctl_return_clause: bool,
  ) -> Expression<'a> {
    let owned_params;
    let params = if with_resume && !params.iter().any(|param| param.name == "resume") {
      owned_params = {
        let mut owned = params.to_vec();
        owned.push(Param {
          name: "resume".to_owned(),
          mutable: false,
          ty: None,
          pattern: None,
          pattern_text: None,
        });
        owned
      };
      &owned_params
    } else {
      params
    };
    // An async `ctl` handle's `resume` returns a promise, so its
    // operation clauses are async arrows awaiting `resume(…)`;
    // a sync handle's clauses stay sync.
    let await_resume = with_resume && ctl_async;
    // A `ctl` operation clause is code of the enclosing function
    // (ADR-0016): it emits as a generator so an outer `ctl`
    // operation it performs delegates to the enclosing generator
    // (driven by the trampoline), and its exits become branded
    // completions. `resume` calls yield* the driver's generator
    // resume when the driver is a generator helper; tail resumes
    // return the marker the driver loop feeds back itself.
    // A `ctl` handle's `return` clause is code of the enclosing
    // function too (ADR-0016): it runs in the enclosing convention
    // as a generator, so an outer `ctl` effect it performs
    // delegates to the enclosing generator and its exits become
    // branded completions, exactly as in a `ctl` operation clause.
    let mode = if with_resume || ctl_return_clause {
      if ctl_async {
        togi_types::ConcreteMode::AsyncGen
      } else {
        togi_types::ConcreteMode::Gen
      }
    } else {
      togi_types::ConcreteMode::Direct
    };
    let yield_resume = with_resume && self.in_gen;
    // The `@togi-lang/std` driver has no tail-resume marker: a
    // clause compiled for it treats `resume` as an ordinary call
    // (awaited in an async clause, `yield*`-ed in a generator
    // clause), so no tail calls are marked here. Inline clauses
    // collect their own tail calls in `lower_inline_clause`.
    let tail_resume_calls = BTreeSet::new();
    // A `ctl` clause of a `std`-driven handle is `std`-driven code:
    // exits it returns are `CtlExit` instances.
    let push_rep = with_resume || ctl_return_clause;
    if push_rep {
      self.exit_use_ctl.push(true);
    }
    let arrow = self.lower_arrow(
      body,
      map,
      span,
      params,
      clause_body,
      &[],
      None,
      mode,
      await_resume || force_async,
      await_resume && !yield_resume,
      None,
      !is_return_clause || ctl_return_clause,
      yield_resume,
      tail_resume_calls,
    );
    if push_rep {
      self.exit_use_ctl.pop();
    }
    arrow
  }
}
