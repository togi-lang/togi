use super::{
  AnyTogiArmBody,
  AnyTogiElseBody,
  AnyTogiExpression,
  AnyTogiHandleSubject,
  AnyTogiHandlerClause,
  AstNode,
  BodyBuilder,
  Expr,
  ExprId,
  HandlerClause,
  IfCondition,
  JsxTag,
  MatchArm,
  Pattern,
  TextRange,
  decode_string_literal,
  expr_label,
  lower_params,
  name_text,
  syntax_parameters,
};

impl BodyBuilder {
  pub(super) fn lower_match(
    &mut self,
    match_expr: &togi_syntax::TogiMatchExpression,
    range: TextRange,
  ) -> ExprId {
    // A `match` is a capture boundary (ADR-0008): a `_` in its subject,
    // guards or arms never lifts an expression outside it. A subjectless
    // match reaches here only outside a pipe (the parser already
    // diagnosed it), so its subject stays quietly unsupported.
    self.with_capture_boundary(|this| {
      let subject = match match_expr.subject() {
        Some(subject) => this.lower_expr(&subject),
        None => this.unsupported_expr("bogus expressions".to_owned(), range, true),
      };
      this.lower_match_arms(match_expr, subject, range)
    })
  }

  /// Lowers a `match` whose subject is already lowered (its own, or the
  /// left side of `expr |> match { … }`).
  pub(super) fn lower_match_arms(
    &mut self,
    match_expr: &togi_syntax::TogiMatchExpression,
    subject: ExprId,
    range: TextRange,
  ) -> ExprId {
    let mut arms = Vec::new();
    let list = match_expr.arms();
    for arm in &list {
      let Some(arm) = arm.as_togi_match_arm() else {
        continue;
      };
      let arm_range = arm.range();
      let pattern = match arm.pattern().ok() {
        Some(pattern) => self.lower_pattern(&pattern),
        None => self.push_pattern(
          Pattern::Unsupported {
            message: "bogus patterns".to_owned(),
          },
          arm_range,
        ),
      };
      let guard = arm
        .guard()
        .and_then(|guard| guard.condition().ok())
        .map(|condition| self.lower_expr(&condition));
      let body = match arm.body().ok() {
        Some(AnyTogiArmBody::TogiBlockExpression(block)) => self.lower_block_expr(&block),
        Some(AnyTogiArmBody::AnyTogiExpression(expr)) => self.lower_expr(&expr),
        None => self.unsupported_expr("bogus expressions".to_owned(), arm_range, true),
      };
      arms.push(MatchArm {
        pattern,
        guard,
        body,
      });
    }
    self.push_expr(Expr::Match { subject, arms }, range)
  }

  pub(super) fn lower_handle(
    &mut self,
    handle: &togi_syntax::TogiHandleExpression,
    range: TextRange,
  ) -> ExprId {
    self.with_capture_boundary(|this| this.lower_handle_inner(handle, range))
  }

  pub(super) fn lower_handle_inner(
    &mut self,
    handle: &togi_syntax::TogiHandleExpression,
    range: TextRange,
  ) -> ExprId {
    let expr = match handle.expression().ok() {
      Some(AnyTogiHandleSubject::TogiBlockExpression(block)) => self.lower_block_expr(&block),
      Some(AnyTogiHandleSubject::AnyTogiExpression(subject)) =>
        self.lower_required_expr(Some(subject), range),
      None => self.lower_required_expr(None, range),
    };
    let mut clauses = Vec::new();
    // Manual child scan (see `lower_effect_header`): the generated
    // list accessor panics on a mutated CST whose list slot holds a
    // non-list node.
    let clause_nodes: Vec<_> = handle
      .syntax()
      .children()
      .find(|child| child.kind() == togi_syntax::TogiSyntaxKind::TOGI_HANDLER_CLAUSE_LIST)
      .map_or_else(Vec::new, |list| list.children().collect());
    for clause_node in &clause_nodes {
      let Some(clause) = AnyTogiHandlerClause::cast(clause_node.clone()) else {
        continue;
      };
      let (params, body_node, op_name) = match &clause {
        AnyTogiHandlerClause::TogiOperationClause(clause) => (
          clause.parameters().ok(),
          clause.body().ok(),
          Some(
            clause
              .name()
              .ok()
              .map_or_else(String::new, |name| name_text(&name)),
          ),
        ),
        AnyTogiHandlerClause::TogiReturnClause(clause) =>
          (clause.parameters().ok(), clause.body().ok(), None),
      };
      let syntax_params = syntax_parameters(params.clone());
      let (mut params, _) = params.map_or_else(
        || (Vec::new(), Vec::new()),
        |parameters| lower_params(&parameters, &mut self.types),
      );
      // Destructure pattern parameters at the top of the clause
      // body with synthetic `let <pattern> = $param<index>`
      // statements, as for fn bodies (`statements.rs`), closures
      // (`ops.rs`) and ops: the fresh `$param<index>` name is bound
      // by the clause scope, and the synthetic let binds the
      // pattern's names inside the body.
      let param_lets = self.param_pattern_lets(&syntax_params, &mut params);
      let body_range = body_node.as_ref().map_or(range, AstNode::range);
      let body = match body_node {
        Some(AnyTogiArmBody::TogiBlockExpression(block)) => self.lower_block_expr(&block),
        Some(AnyTogiArmBody::AnyTogiExpression(body_expr)) => self.lower_expr(&body_expr),
        None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
      };
      let body = if param_lets.is_empty() {
        body
      } else {
        match self.exprs.get(body.index()).cloned() {
          Some(Expr::Block { statements, tail }) => {
            let mut all = param_lets;
            all.extend(statements);
            self.exprs[body.index()] = Expr::Block {
              statements: all,
              tail,
            };
            body
          },
          _ => self.push_expr(
            Expr::Block {
              statements: param_lets,
              tail: Some(body),
            },
            body_range,
          ),
        }
      };
      clauses.push(match op_name {
        Some(name) => HandlerClause::Operation { name, params, body },
        None => HandlerClause::Return { params, body },
      });
    }
    self.push_expr(Expr::Handle { expr, clauses }, range)
  }

  pub(super) fn lower_if(
    &mut self,
    if_expr: &togi_syntax::TogiIfExpression,
    range: TextRange,
  ) -> ExprId {
    let condition = match if_expr.condition().ok() {
      Some(condition) => self.lower_condition(&condition),
      None => IfCondition::Expr(self.unsupported_expr("bogus expressions".to_owned(), range, true)),
    };
    let then_branch = match if_expr.then_branch().ok() {
      Some(block) => self.lower_block_expr(&block),
      None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
    };
    let else_branch = if_expr
      .else_branch()
      .and_then(|clause| clause.body().ok())
      .map(|body| match body {
        AnyTogiElseBody::TogiBlockExpression(block) => self.lower_block_expr(&block),
        AnyTogiElseBody::TogiIfExpression(nested) =>
          self.lower_expr(&AnyTogiExpression::TogiIfExpression(nested)),
      });
    self.push_expr(
      Expr::If {
        condition,
        then_branch,
        else_branch,
      },
      range,
    )
  }
}

impl BodyBuilder {
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, each lowering into the arena"
  )]
  pub(super) fn lower_expr(&mut self, expr: &AnyTogiExpression) -> ExprId {
    let range = expr.range();
    match expr {
      AnyTogiExpression::TogiNumberLiteralExpression(literal) => match literal.value_token().ok() {
        Some(token) => self.push_expr(Expr::NumberLiteral(token.text_trimmed().to_owned()), range),
        None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
      },
      AnyTogiExpression::TogiStringLiteralExpression(literal) => match literal.value_token().ok() {
        Some(token) => {
          let value = decode_string_literal(token.text_trimmed());
          self.push_expr(Expr::StringLiteral(value), range)
        },
        None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
      },
      AnyTogiExpression::TogiImportMetaExpression(_) => self.push_expr(Expr::ImportMeta, range),
      AnyTogiExpression::TogiPathExpression(path) => self.lower_path(path, range, false),
      AnyTogiExpression::TogiClosureExpression(closure) => self.lower_closure(closure, range),
      AnyTogiExpression::TogiMemberExpression(member) => self.lower_member(member, range, false),
      AnyTogiExpression::TogiBooleanLiteralExpression(literal) => match literal.value().ok() {
        Some(token) => self.push_expr(Expr::BooleanLiteral(token.text_trimmed() == "true"), range),
        None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
      },
      AnyTogiExpression::TogiParenthesizedExpression(paren) => match paren.expression().ok() {
        Some(inner) => self.lower_expr(&inner),
        None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
      },
      AnyTogiExpression::TogiReturnExpression(_)
      | AnyTogiExpression::TogiBreakExpression(_)
      | AnyTogiExpression::TogiContinueExpression(_) => self.lower_never_expr(expr, range),
      AnyTogiExpression::TogiBinaryExpression(binary) => self.lower_binary(binary, range),
      AnyTogiExpression::TogiUnaryExpression(unary) => self.lower_unary(unary, range),
      AnyTogiExpression::TogiArrayExpression(array) => self.lower_array(array, range),
      AnyTogiExpression::TogiTupleExpression(tuple) => self.lower_tuple(tuple, range),
      AnyTogiExpression::TogiRecordExpression(record) => self.lower_record(record, range),
      AnyTogiExpression::TogiTemplateExpression(template) => self.lower_template(template, range),
      AnyTogiExpression::TogiTaggedTemplateExpression(tagged) =>
        self.lower_tagged_template(tagged, range),
      AnyTogiExpression::TogiIfExpression(if_expr) => self.lower_if(if_expr, range),
      AnyTogiExpression::TogiPipeExpression(pipe) => self.lower_pipe(pipe, range),
      AnyTogiExpression::TogiComposeExpression(compose) => self.lower_compose(compose, range),
      AnyTogiExpression::TogiRangeExpression(_)
      | AnyTogiExpression::TogiSpreadExpression(_)
      | AnyTogiExpression::TogiCastExpression(_) => self.lower_special_expr(expr, range),
      AnyTogiExpression::TogiNewExpression(new_expr) => self.with_capture_boundary(|this| {
        let callee = this.lower_required_expr(new_expr.callee().ok(), range);
        let args = new_expr
          .arguments()
          .ok()
          .map_or_else(Vec::new, |arguments| {
            this.lower_arguments(&arguments, range)
          });
        this.push_expr(Expr::New { callee, args }, range)
      }),
      AnyTogiExpression::TogiIndexExpression(index) => {
        let object = self.lower_required_expr(index.object().ok(), range);
        let idx = self.lower_required_expr(index.index().ok(), range);
        self.push_expr(Expr::Index { object, index: idx }, range)
      },
      AnyTogiExpression::TogiUnsafeExpression(unsafe_expr) => match unsafe_expr.body().ok() {
        Some(block) => {
          let block_id = self.lower_block_expr(&block);
          self.push_expr(Expr::Unsafe(block_id), range)
        },
        None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
      },
      AnyTogiExpression::TogiJsxElementExpression(element) =>
        self.lower_jsx_element(element.opening_tag().ok(), &element.children(), range),
      AnyTogiExpression::TogiJsxFragmentExpression(fragment) =>
        self.with_capture_boundary(|this| {
          let children = this.lower_jsx_children(&fragment.children());
          this.push_expr(
            Expr::Jsx {
              tag: JsxTag::Fragment,
              attributes: Vec::new(),
              children,
            },
            range,
          )
        }),
      AnyTogiExpression::TogiJsxSelfClosingElementExpression(element) =>
        self.lower_jsx_self_closing(element, range),
      AnyTogiExpression::TogiCallExpression(call) => self.lower_call(call, range, None),
      AnyTogiExpression::TogiHandleExpression(handle) => self.lower_handle(handle, range),
      AnyTogiExpression::TogiMatchExpression(match_expr) => self.lower_match(match_expr, range),
      AnyTogiExpression::TogiTryExpression(try_expr) => {
        let argument = self.lower_required_expr(try_expr.argument().ok(), range);
        self.push_expr(Expr::Try(argument), range)
      },
      AnyTogiExpression::TogiPropagateExpression(propagate) => {
        if self.fn_depth == 0 {
          return self.unsupported_expr(
            "not supported yet: `?` outside a function".to_owned(),
            range,
            false,
          );
        }
        let argument = self.lower_required_expr(propagate.argument().ok(), range);
        self.push_expr(Expr::Propagate(argument), range)
      },
      AnyTogiExpression::TogiAwaitExpression(await_expr) => {
        let argument = self.lower_required_expr(await_expr.argument().ok(), range);
        self.push_expr(Expr::Await(argument), range)
      },
      other => {
        let label = expr_label(other);
        let quiet = matches!(other, AnyTogiExpression::TogiBogusExpression(_));
        self.unsupported_expr(format!("not supported yet: {label}"), range, quiet)
      },
    }
  }
}

impl BodyBuilder {
  /// Ranges as values (`(0..5).map(…)`; `for` iterables lower ranges
  /// elsewhere), spreads and `as` casts in `unsafe` (the value
  /// itself, ADR-0004/0008).
  pub(super) fn lower_special_expr(
    &mut self,
    expr: &AnyTogiExpression,
    range: TextRange,
  ) -> ExprId {
    match expr {
      AnyTogiExpression::TogiRangeExpression(range_expr) => {
        let start = self.lower_required_expr(range_expr.start().ok(), range);
        let end = self.lower_required_expr(range_expr.end().ok(), range);
        let inclusive = range_expr
          .operator()
          .is_ok_and(|token| token.text_trimmed() == "..=");
        self.push_expr(
          Expr::Range {
            start,
            end,
            inclusive,
          },
          range,
        )
      },
      AnyTogiExpression::TogiSpreadExpression(spread) => {
        let argument = self
          .with_capture_boundary(|this| this.lower_required_expr(spread.argument().ok(), range));
        self.push_expr(Expr::Spread(argument), range)
      },
      AnyTogiExpression::TogiCastExpression(cast) => match cast.argument().ok() {
        Some(argument) => {
          // A cast emits its argument unchanged (ADR-0004); the cast
          // itself is recorded on the body so inference can gate it
          // (`unsafe { … }` or a direct extern-call argument).
          let argument = self.lower_expr(&argument);
          let ty = cast.ty().ok().map(|ty| self.types.lower_type(&ty));
          self.casts.push(crate::CastSite { argument, ty });
          argument
        },
        None => self.unsupported_expr("bogus expressions".to_owned(), range, true),
      },
      _ => self.unsupported_expr("bogus expressions".to_owned(), range, true),
    }
  }
}

impl BodyBuilder {
  /// `return`/`break`/`continue` as `Never` expressions, with the same
  /// context checks as the statement forms.
  pub(super) fn lower_never_expr(&mut self, expr: &AnyTogiExpression, range: TextRange) -> ExprId {
    match expr {
      AnyTogiExpression::TogiReturnExpression(ret) => {
        self.check_in_function(range);
        let value = ret.value().map(|inner| self.lower_expr(&inner));
        self.push_expr(Expr::Return(value), range)
      },
      AnyTogiExpression::TogiBreakExpression(_) => {
        self.check_in_loop(range, "break");
        self.push_expr(Expr::Break, range)
      },
      AnyTogiExpression::TogiContinueExpression(_) => {
        self.check_in_loop(range, "continue");
        self.push_expr(Expr::Continue, range)
      },
      _ => self.unsupported_expr("bogus expressions".to_owned(), range, true),
    }
  }
}
