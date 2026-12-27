use super::{
  ASSIGN_TO_IMMUTABLE_CODE,
  Diagnostic,
  Expr,
  ExprId,
  Fix,
  FixSafety,
  ForIterable,
  IfCondition,
  MUTABLE_CAPTURE_CODE,
  Resolver,
  Statement,
  TextEdit,
  TextRange,
  TypeId,
  TypeWalk,
  WriteRootKind,
  duplicate_param_diagnostics,
  index_of_expr,
  is_js_global,
  walk_effect_terms,
  walk_type,
};

impl Resolver<'_> {
  pub(super) fn resolve_type(&mut self, ty: TypeId) {
    walk_type(
      &self.body.types,
      &self.map.type_ranges,
      ty,
      &self.type_scope,
      &mut self.diagnostics,
      0,
    );
  }
}

impl Resolver<'_> {
  /// Pre-binds a block's local `fn` names (ticket 04): they are
  /// hoisted within the block, callable before their line and
  /// mutually recursive with siblings.
  pub(super) fn hoist_local_fns(&mut self, statements: &[Statement]) {
    for statement in statements {
      if let Statement::LocalFn { name, .. } = statement {
        self.bind_with_range(name, false, None, WriteRootKind::Item);
      }
    }
  }
}

impl Resolver<'_> {
  pub(super) fn statement(&mut self, statement: &Statement) {
    match statement {
      Statement::LocalFn { definition, .. } => {
        let definition = *definition;
        self.expr(definition);
      },
      Statement::Let {
        pattern,
        init,
        ty,
        else_block,
      } => {
        if let Some(ty) = ty {
          self.resolve_type(*ty);
        }
        let pattern = *pattern;
        let init = *init;
        let else_block = *else_block;
        self.expr(init);
        // The `else` block runs when the pattern does not match, so it
        // cannot see the pattern's bindings.
        if let Some(else_block) = else_block {
          self.expr(else_block);
        }
        // `let` binds only after its initializer: `let x = parse(x)`
        // refers to an outer `x`. A `let … else` pattern is a test;
        // a plain `let` pattern only binds.
        // A pattern parameter is lowered to a `let` over `$param…`.
        let root = match self.body.exprs.get(index_of_expr(init)) {
          Some(Expr::Name(name)) if name.starts_with("$param") => WriteRootKind::Param,
          _ => WriteRootKind::Let,
        };
        self.bind_pattern_as(pattern, else_block.is_some(), root);
      },
      Statement::Return(value) =>
        if let Some(value) = value {
          let value = *value;
          self.expr(value);
        },
      Statement::For {
        pattern,
        iterable,
        body,
      } => {
        let pattern = *pattern;
        let body = *body;
        match iterable {
          ForIterable::Expr(iterable) => {
            let iterable = *iterable;
            self.expr(iterable);
          },
          ForIterable::Range { start, end, .. } => {
            let start = *start;
            let end = *end;
            self.expr(start);
            self.expr(end);
          },
        }
        self.push_scope();
        self.bind_pattern_as(pattern, false, WriteRootKind::For);
        self.expr(body);
        self.pop_scope();
      },
      Statement::While { condition, body } => {
        let condition = *condition;
        let body = *body;
        // Loop invariants (ADR-0029) resolve in the scope at the loop
        // statement, before any `while let` pattern binding.
        for invariant in self
          .body
          .loop_invariants
          .iter()
          .filter(|invariant| invariant.body == body)
        {
          let expr = invariant.expr;
          self.expr(expr);
        }
        match condition {
          IfCondition::Expr(condition) => {
            self.expr(condition);
            self.expr(body);
          },
          IfCondition::Let { pattern, value } => {
            self.expr(value);
            self.push_scope();
            self.bind_pattern_as(pattern, true, WriteRootKind::Pattern);
            self.expr(body);
            self.pop_scope();
          },
        }
      },
      Statement::Assign { target, value, .. } => {
        let target = *target;
        let value = *value;
        self.expr(value);
        self.assign_target(target);
      },
      Statement::Expr(expr) => {
        let expr = *expr;
        self.expr(expr);
      },
      Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
    }
  }
}

impl Resolver<'_> {
  pub(super) fn assign_target(&mut self, target: ExprId) {
    match self.body.exprs.get(index_of_expr(target)) {
      Some(Expr::Name(name)) => {
        let name = name.clone();
        let range = self.expr_range(target);
        match self.lookup(&name) {
          Some(binding) =>
            if !binding.mutable {
              let diagnostic = Diagnostic::new(
                ASSIGN_TO_IMMUTABLE_CODE,
                format!("cannot assign to `{name}` because it is not declared `mut`"),
                range,
              );
              // The declared-here label and the fix (insert `mut` at the
              // binding's name) need the binding's range; a module-level
              // `fn` or import binding has none and keeps the bare
              // diagnostic.
              let diagnostic = match binding.range {
                Some(declared) => diagnostic
                  .with_related("binding declared here", declared)
                  .with_fix(Fix {
                    safety: FixSafety::Exact,
                    message: format!("declare `{name}` mutable"),
                    edits: vec![TextEdit {
                      range: TextRange::empty(declared.start()),
                      replacement: "mut ".to_owned(),
                    }],
                  }),
                None => diagnostic,
              };
              self.diagnostics.push(diagnostic);
            } else if binding.closure_depth < self.closure_depth {
              let message = if self.capture_boundaries.last() == Some(&crate::WriteCapture::Handler)
              {
                format!(
                  "cannot assign to `{name}` inside a handler clause because it is a `let mut` binding declared outside the handler clause; return the new value, or share the state through a `Ref::new(…)` cell and change it with `set`/`update`"
                )
              } else {
                format!(
                  "cannot assign to `{name}` inside a closure because it is a `let mut` binding declared outside the closure; return the new value, or share the state through a `Ref::new(…)` cell and change it with `set`/`update` (for example, have the closure return the new value and assign it outside: `let inc = () => count + 1`)"
                )
              };
              let diagnostic = Diagnostic::new(MUTABLE_CAPTURE_CODE, message, range);
              let diagnostic = match binding.range {
                Some(declared) => diagnostic.with_related("binding declared here", declared),
                None => diagnostic,
              };
              self.diagnostics.push(diagnostic);
            } else if binding.top_level && self.in_function {
              let diagnostic = Diagnostic::new(
                MUTABLE_CAPTURE_CODE,
                format!(
                  "cannot assign to `{name}` inside a function because it is a top-level `let mut` binding; return the new value, or share the state through a `Ref::new(…)` cell and change it with `set`/`update`"
                ),
                range,
              );
              let diagnostic = match binding.range {
                Some(declared) => diagnostic.with_related("binding declared here", declared),
                None => diagnostic,
              };
              self.diagnostics.push(diagnostic);
            },
          None if is_js_global(&name) => {
            self.diagnostics.push(Diagnostic::new(
              ASSIGN_TO_IMMUTABLE_CODE,
              format!("cannot assign to `{name}` because it is a JavaScript global"),
              range,
            ));
          },
          None => self.unresolved_name(&name, range),
        }
      },
      // Member/index targets write along a path (ADR-0006): resolution
      // records the binding it starts at, and `togi_types` checks it.
      Some(_) => {
        self.expr(target);
        self.record_write_root(target);
      },
      None => {},
    }
  }
}

impl Resolver<'_> {
  pub(super) fn block_expr(&mut self, statements: &[Statement], tail: Option<ExprId>) {
    self.push_scope();
    self.hoist_local_fns(statements);
    for statement in statements {
      self.statement(statement);
    }
    if let Some(tail) = tail {
      self.expr(tail);
    }
    self.pop_scope();
  }
}

impl Resolver<'_> {
  pub(super) fn handle_expr(&mut self, expr: ExprId, clauses: &[crate::HandlerClause]) {
    let outer_fetch_handled = self.fetch_handled;
    self.fetch_handled |= clauses.iter().any(
      |clause| matches!(clause, crate::HandlerClause::Operation { name, .. } if name == "fetch"),
    );
    self.expr(expr);
    self.fetch_handled = outer_fetch_handled;
    for clause in clauses {
      let (params, body) = match clause {
        crate::HandlerClause::Operation { params, body, .. }
        | crate::HandlerClause::Return { params, body } => (params, *body),
      };
      self.closure_depth += 1;
      self.capture_boundaries.push(crate::WriteCapture::Handler);
      self.push_scope();
      for param in params {
        if let Some(ty) = param.ty {
          self.resolve_type(ty);
        }
        self.bind_param(param, None);
      }
      self.expr(body);
      self.pop_scope();
      self.capture_boundaries.pop();
      self.closure_depth -= 1;
    }
  }
}

impl Resolver<'_> {
  pub(super) fn closure_expr(
    &mut self,
    id: ExprId,
    params: &[crate::Param],
    return_type: Option<TypeId>,
    effects: Option<&[crate::EffectTermHir]>,
    body: ExprId,
  ) {
    for param in params {
      if let Some(ty) = param.ty {
        self.resolve_type(ty);
      }
    }
    if let Some(ty) = return_type {
      self.resolve_type(ty);
    }
    if let Some(effects) = effects {
      let range = self.expr_range(id);
      walk_effect_terms(
        TypeWalk {
          types: &self.body.types,
          ranges: &self.map.type_ranges,
          scope: &self.type_scope,
          diagnostics: &mut self.diagnostics,
          depth: 0,
        },
        effects,
        range,
      );
    }
    {
      let empty: Vec<TextRange> = Vec::new();
      let ranges = self
        .map
        .closure_param_ranges
        .get(index_of_expr(id))
        .unwrap_or(&empty);
      duplicate_param_diagnostics(params, ranges, self.expr_range(id), &mut self.diagnostics);
    }
    self.closure_depth += 1;
    self.capture_boundaries.push(crate::WriteCapture::Closure);
    self.push_scope();
    let param_ranges = self.map.closure_param_ranges.get(index_of_expr(id));
    for (index, param) in params.iter().enumerate() {
      let range = param_ranges.and_then(|ranges| ranges.get(index)).copied();
      self.bind_param(param, range);
    }
    let outer_fetch_handled = self.fetch_handled;
    self.fetch_handled &= effects.is_none();
    self.expr(body);
    self.fetch_handled = outer_fetch_handled;
    self.pop_scope();
    self.capture_boundaries.pop();
    self.closure_depth -= 1;
  }
}

impl Resolver<'_> {
  pub(super) fn expr_each(&mut self, exprs: &[ExprId]) {
    for expr in exprs {
      let expr = *expr;
      self.expr(expr);
    }
  }
}

impl Resolver<'_> {
  pub(super) fn if_expr(
    &mut self,
    condition: IfCondition,
    then_branch: ExprId,
    else_branch: Option<ExprId>,
  ) {
    match condition {
      IfCondition::Expr(condition) => {
        self.expr(condition);
        self.expr(then_branch);
      },
      IfCondition::Let { pattern, value } => {
        self.expr(value);
        self.push_scope();
        self.bind_pattern_as(pattern, true, WriteRootKind::Pattern);
        self.expr(then_branch);
        self.pop_scope();
      },
    }
    if let Some(else_branch) = else_branch {
      self.expr(else_branch);
    }
  }
}
