use super::{
  AnyTogiAttributeArgument,
  AnyTogiExpression,
  AnyTogiStatement,
  AstNode,
  BodyBuilder,
  Diagnostic,
  Expr,
  ExprId,
  ForIterable,
  IfCondition,
  LoopInvariant,
  Param,
  Pattern,
  PatternId,
  Statement,
  TextRange,
  TogiBlockExpression,
  TogiLetStatement,
  TogiParameter,
  binary_op,
  lower_effect_terms,
  lower_fn_body,
  lower_params,
  name_text,
  statement_label,
  syntax_parameters,
};

impl BodyBuilder {
  pub(super) fn push_expr(&mut self, expr: Expr, range: TextRange) -> ExprId {
    let id = ExprId(u32::try_from(self.exprs.len()).unwrap_or(u32::MAX));
    self.exprs.push(expr);
    self.expr_ranges.push(range);
    self.closure_param_ranges.push(Vec::new());
    id
  }

  pub(super) fn push_pattern(&mut self, pattern: Pattern, range: TextRange) -> PatternId {
    let id = PatternId(u32::try_from(self.patterns.len()).unwrap_or(u32::MAX));
    self.patterns.push(pattern);
    self.pattern_ranges.push(range);
    id
  }

  /// An unsupported expression, with a diagnostic unless `quiet` (the syntax
  /// error for this node was already reported by the parser).
  pub(super) fn unsupported_expr(
    &mut self,
    message: String,
    range: TextRange,
    quiet: bool,
  ) -> ExprId {
    if !quiet {
      self
        .diagnostics
        .push(Diagnostic::unsupported(message.clone(), range));
    }
    self.push_expr(Expr::Unsupported { message }, range)
  }

  /// Lowers a required sub-expression (quietly unsupported when missing;
  /// the parser already reported the hole).
  pub(super) fn lower_required_expr(
    &mut self,
    expr: Option<AnyTogiExpression>,
    range: TextRange,
  ) -> ExprId {
    match expr {
      Some(expr) => self.lower_expr(&expr),
      None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
    }
  }
}

impl BodyBuilder {
  pub(super) fn lower_block(
    &mut self,
    block: &TogiBlockExpression,
  ) -> (Vec<Statement>, Option<ExprId>) {
    self.lower_block_inner(block)
  }

  pub(super) fn lower_block_inner(
    &mut self,
    block: &TogiBlockExpression,
  ) -> (Vec<Statement>, Option<ExprId>) {
    let list = block.statements();
    let mut statements: Vec<AnyTogiStatement> = Vec::new();
    for statement in &list {
      statements.push(statement);
    }
    // A block's last expression statement is its value, not a statement.
    let tail_expr = match statements.last() {
      Some(AnyTogiStatement::TogiExpressionStatement(stmt)) => stmt.expression().ok(),
      _ => None,
    };
    let body_count = if tail_expr.is_some() {
      statements.len() - 1
    } else {
      statements.len()
    };
    let mut lowered = Vec::new();
    for statement in &statements[.. body_count] {
      lowered.push(self.lower_statement(statement));
    }
    let tail = tail_expr.map(|expr| self.lower_expr(&expr));
    (lowered, tail)
  }

  pub(super) fn lower_statement(&mut self, stmt: &AnyTogiStatement) -> Statement {
    match stmt {
      AnyTogiStatement::TogiFnDeclaration(stmt) => self.lower_local_fn(stmt),
      AnyTogiStatement::TogiLetStatement(stmt) => self.lower_let(stmt),
      AnyTogiStatement::TogiAssignmentStatement(stmt) => {
        let target = stmt.target().ok();
        let value = stmt.value().ok();
        let operator = stmt
          .operator()
          .ok()
          .and_then(|token| token.text_trimmed().strip_suffix('=').and_then(binary_op));
        match (target, value) {
          (Some(target), Some(value)) => {
            let target = self.lower_expr(&target);
            let value = self.lower_expr(&value);
            Statement::Assign {
              target,
              operator,
              value,
            }
          },
          _ => Statement::Unsupported {
            message: "bogus statements".to_owned(),
          },
        }
      },
      AnyTogiStatement::TogiExpressionStatement(stmt) => stmt.expression().ok().map_or_else(
        || Statement::Unsupported {
          message: "bogus statements".to_owned(),
        },
        |expr| Statement::Expr(self.lower_expr(&expr)),
      ),
      AnyTogiStatement::TogiReturnStatement(stmt) => {
        self.check_in_function(stmt.range());
        Statement::Return(stmt.value().map(|expr| self.lower_expr(&expr)))
      },
      AnyTogiStatement::TogiBreakStatement(stmt) => {
        self.check_in_loop(stmt.range(), "break");
        Statement::Break
      },
      AnyTogiStatement::TogiContinueStatement(stmt) => {
        self.check_in_loop(stmt.range(), "continue");
        Statement::Continue
      },
      AnyTogiStatement::TogiForStatement(stmt) => {
        let pattern = match stmt.pattern().ok() {
          Some(pattern) => self.lower_pattern(&pattern),
          None => self.push_pattern(
            Pattern::Unsupported {
              message: "bogus patterns".to_owned(),
            },
            stmt.range(),
          ),
        };
        let iterable = match stmt.iterable().ok() {
          Some(iterable) => self.lower_for_iterable(&iterable),
          None => ForIterable::Expr(self.unsupported_expr(
            "bogus expressions".to_owned(),
            stmt.range(),
            true,
          )),
        };
        let body = self.lower_loop_body(stmt.body().ok(), stmt.range());
        Statement::For {
          pattern,
          iterable,
          body,
        }
      },
      AnyTogiStatement::TogiWhileStatement(stmt) => {
        let condition = match stmt.condition().ok() {
          Some(condition) => self.lower_condition(&condition),
          None => IfCondition::Expr(self.unsupported_expr(
            "bogus expressions".to_owned(),
            stmt.range(),
            true,
          )),
        };
        let body = self.lower_loop_body(stmt.body().ok(), stmt.range());
        self.lower_loop_invariants(stmt, condition, body);
        Statement::While { condition, body }
      },
      other @ AnyTogiStatement::TogiBogusStatement(_) => {
        let label = statement_label(other);
        let range = other.range();
        let message = format!("not supported yet: {label}");
        if !matches!(other, AnyTogiStatement::TogiBogusStatement(_)) {
          self
            .diagnostics
            .push(Diagnostic::unsupported(message.clone(), range));
        }
        Statement::Unsupported { message }
      },
    }
  }
}

impl BodyBuilder {
  /// Lowers a `while` statement's `#[invariant(...)]` attributes
  /// (ADR-0029) into the body's arena, in source order, each naming the
  /// loop by its condition and body IDs. An attribute that is not a
  /// single-argument `invariant`, or an `invariant` without exactly one
  /// argument, is a `togi/invalid-invariant` diagnostic, never a panic;
  /// `#[allow(...)]` stays a linter suppression. The clauses themselves
  /// are not statements: codegen emits runtime checks for them at the
  /// loop head and verification consumes them from
  /// [`crate::Body::loop_invariants`].
  pub(super) fn lower_loop_invariants(
    &mut self,
    stmt: &togi_syntax::TogiWhileStatement,
    condition: IfCondition,
    body: ExprId,
  ) {
    let Some(attributes) = stmt.attributes() else {
      return;
    };
    let list = attributes.items();
    for attribute in &list {
      let name = attribute
        .name()
        .map_or_else(|_| String::new(), |name| name_text(&name));
      if name == "allow" {
        continue;
      }
      if name != "invariant" {
        self.diagnostics.push(Diagnostic::new(
          "togi/invalid-invariant",
          format!(
            "`#[{name}]` cannot annotate a `while` loop: only `#[invariant(…)]` may (ADR-0029)"
          ),
          attribute.range(),
        ));
        continue;
      }
      let invalid = |diagnostics: &mut Vec<Diagnostic>, range: TextRange| {
        diagnostics.push(Diagnostic::new(
          "togi/invalid-invariant",
          "`#[invariant(…)]` on a `while` loop takes exactly one invariant argument",
          range,
        ));
      };
      let Some(arguments) = attribute.arguments() else {
        invalid(&mut self.diagnostics, attribute.range());
        continue;
      };
      let items_list = arguments.items();
      let items: Vec<_> = (&items_list).into_iter().flatten().collect();
      if items.len() != 1 {
        invalid(&mut self.diagnostics, arguments.range());
        continue;
      }
      let expr_node = match &items[0] {
        AnyTogiAttributeArgument::TogiAttributeAssignment(assignment) => assignment.value().ok(),
        AnyTogiAttributeArgument::AnyTogiExpression(expr) => Some(expr.clone()),
      };
      let Some(expr_node) = expr_node else {
        invalid(&mut self.diagnostics, arguments.range());
        continue;
      };
      let range = expr_node.range();
      let text = expr_node
        .syntax()
        .text_trimmed()
        .to_string()
        .trim()
        .to_owned();
      let expr = self.lower_expr(&expr_node);
      self.loop_invariants.push(LoopInvariant {
        expr,
        text,
        condition,
        body,
      });
      self.loop_invariant_ranges.push(range);
    }
  }

  /// A loop body, lowered with `loop_depth` raised so `break`/`continue`
  /// inside it check out.
  pub(super) fn lower_loop_body(
    &mut self,
    block: Option<TogiBlockExpression>,
    range: TextRange,
  ) -> ExprId {
    self.loop_depth += 1;
    let body = match block {
      Some(block) => self.lower_block_expr(&block),
      None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
    };
    self.loop_depth -= 1;
    body
  }

  /// `return` (like `?`) is only valid inside a function or closure.
  pub(super) fn check_in_function(&mut self, range: TextRange) {
    if self.fn_depth == 0 {
      self.diagnostics.push(Diagnostic::unsupported(
        "not supported yet: `return` outside a function",
        range,
      ));
    }
  }

  /// `break`/`continue` are only valid inside a loop of the same closure.
  pub(super) fn check_in_loop(&mut self, range: TextRange, keyword: &str) {
    if self.loop_depth == 0 {
      self.diagnostics.push(Diagnostic::unsupported(
        format!("not supported yet: `{keyword}` outside a loop"),
        range,
      ));
    }
  }

  /// The synthetic `let <pattern> = $param<index>` statements that
  /// destructure pattern parameters at the top of a body (ticket 02;
  /// the fresh-parameter-plus-destructure choice from the spec, so
  /// codegen never emits a JS destructuring parameter). Records each
  /// pattern on its [`Param`] for the refutability check in `togi_types`.
  pub(super) fn param_pattern_lets(
    &mut self,
    parameters: &[TogiParameter],
    params: &mut [Param],
  ) -> Vec<Statement> {
    let mut lets = Vec::new();
    for (parameter, param) in parameters.iter().zip(params.iter_mut()) {
      if param.pattern_text.is_none() {
        continue;
      }
      let Some(pattern) = parameter.pattern().ok() else {
        continue;
      };
      let range = pattern.range();
      let pattern_id = self.lower_pattern(&pattern);
      param.pattern = Some(pattern_id);
      let init = self.push_expr(Expr::Name(param.name.clone()), range);
      lets.push(Statement::Let {
        pattern: pattern_id,
        init,
        ty: None,
        else_block: None,
      });
    }
    lets
  }

  /// A local `fn` declaration (ticket 04): lowered like a closure
  /// over its parameters (pattern parameters destructured at the top
  /// of the body, as for named functions), with its written return
  /// type kept for the checker. The statement is hoisted by
  /// resolution/types/codegen pre-binding its name in the block scope.
  pub(super) fn lower_local_fn(&mut self, decl: &togi_syntax::TogiFnDeclaration) -> Statement {
    let range = decl.range();
    let name = decl
      .name()
      .ok()
      .map_or_else(String::new, |name| name_text(&name));
    let (mut params, param_ranges) = decl.parameters().ok().map_or_else(
      || (Vec::new(), Vec::new()),
      |parameters| lower_params(&parameters, &mut self.types),
    );
    let return_type = decl
      .return_type()
      .and_then(|ret| ret.ty().ok())
      .map(|ty| self.types.lower_type(&ty));
    let effects = decl
      .effects()
      .and_then(|row| row.effects().ok())
      .map(|term| lower_effect_terms(&term, &mut self.types));
    let syntax_params = syntax_parameters(decl.parameters().ok());
    let param_lets = self.param_pattern_lets(&syntax_params, &mut params);
    self.fn_depth += 1;
    let outer_loop_depth = self.loop_depth;
    self.loop_depth = 0;
    let (mut statements, tail, is_block) = lower_fn_body(self, decl);
    self.loop_depth = outer_loop_depth;
    self.fn_depth -= 1;
    statements.splice(0 .. 0, param_lets);
    let body = if is_block || !statements.is_empty() {
      let body_range = decl.body().ok().map_or(range, |body| body.range());
      self.push_expr(Expr::Block { statements, tail }, body_range)
    } else {
      tail.unwrap_or_else(|| self.unsupported_expr("bogus expressions".to_owned(), range, true))
    };
    let definition = self.push_expr(
      Expr::Closure {
        params,
        return_type,
        effects,
        body,
      },
      range,
    );
    self.closure_param_ranges[definition.index()] = param_ranges;
    Statement::LocalFn { name, definition }
  }

  pub(super) fn lower_let(&mut self, stmt: &TogiLetStatement) -> Statement {
    let range = stmt.range();
    let pattern = match stmt.pattern().ok() {
      Some(pattern) => self.lower_pattern(&pattern),
      None => self.push_pattern(
        Pattern::Unsupported {
          message: "bogus patterns".to_owned(),
        },
        range,
      ),
    };
    let ty = stmt
      .type_annotation()
      .and_then(|annotation| annotation.ty().ok())
      .map(|ty| self.types.lower_type(&ty));
    let init = match stmt.initializer().ok() {
      Some(expr) => self.lower_expr(&expr),
      None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
    };
    let else_block = stmt
      .else_clause()
      .and_then(|clause| clause.body().ok())
      .map(|block| {
        let block_range = block.range();
        let (statements, tail) = self.lower_block(&block);
        self.push_expr(Expr::Block { statements, tail }, block_range)
      });
    Statement::Let {
      pattern,
      init,
      ty,
      else_block,
    }
  }
}
