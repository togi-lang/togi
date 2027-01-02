use super::{
  AnyTogiArmBody,
  AnyTogiClosureParameters,
  AnyTogiExpression,
  AstNode,
  BinaryOp,
  BodyBuilder,
  Expr,
  ExprId,
  TextRange,
  TogiClosureExpression,
  UnaryOp,
  call_hole_count,
  lower_parameter,
  lower_params,
  name_text,
  path_segment_names,
  syntax_parameters,
};

impl BodyBuilder {
  /// Lowers a pipe. `x |> f(a, _)`: the piped value takes the hole
  /// (ticket 03), emitted as the plain call `f(a, x)` with no closure.
  /// `x |> match { … }`: the left side becomes the match subject
  /// (ADR-0008). `x |> _.field`: a `_` in the right side lifts that pipe
  /// segment to `$capture => …`, applied to the left side as any pipe.
  pub(super) fn lower_pipe(
    &mut self,
    pipe: &togi_syntax::TogiPipeExpression,
    range: TextRange,
  ) -> ExprId {
    let left = self.lower_required_expr(pipe.left().ok(), range);
    match pipe.right().ok() {
      Some(AnyTogiExpression::TogiMatchExpression(match_expr))
        if match_expr.subject().is_none() =>
        self.lower_match_arms(&match_expr, left, range),
      Some(AnyTogiExpression::TogiCallExpression(call)) if call_hole_count(&call) > 0 =>
        self.lower_call(&call, range, Some(left)),
      Some(right) => {
        let (value, holes) = self.with_capture_frame(|this| this.lower_expr(&right));
        let right_id = if holes.is_empty() {
          value
        } else {
          let hole_range = holes[0];
          self.check_capture_holes(&holes);
          self.wrap_capture(value, right.range(), hole_range)
        };
        self.push_expr(
          Expr::Pipe {
            left,
            right: right_id,
          },
          range,
        )
      },
      None => {
        let right = self.unsupported_expr("bogus expressions".to_owned(), range, true);
        self.push_expr(Expr::Pipe { left, right }, range)
      },
    }
  }
}

impl BodyBuilder {
  pub(super) fn lower_member(
    &mut self,
    member: &togi_syntax::TogiMemberExpression,
    range: TextRange,
    allow_turbofish: bool,
  ) -> ExprId {
    if !allow_turbofish && member.type_arguments().is_some() {
      return self.unsupported_expr(
        "not supported yet: turbofish type arguments".to_owned(),
        range,
        false,
      );
    }
    let Some(object) = member.object().ok() else {
      return self.unsupported_expr("bogus expressions".to_owned(), range, true);
    };
    let object = self.lower_expr(&object);
    let name = member
      .member()
      .ok()
      .map_or_else(String::new, |name| name_text(&name));
    self.push_expr(Expr::Member { object, name }, range)
  }

  pub(super) fn lower_binary(
    &mut self,
    binary: &togi_syntax::TogiBinaryExpression,
    range: TextRange,
  ) -> ExprId {
    let op_text = binary
      .operator()
      .ok()
      .map_or_else(String::new, |token| token.text_trimmed().to_owned());
    let Some(op) = binary_op(&op_text) else {
      return self.unsupported_expr(
        format!("not supported yet: binary operator `{op_text}`"),
        range,
        false,
      );
    };
    let left = self.lower_required_expr(binary.left().ok(), range);
    let right = self.lower_required_expr(binary.right().ok(), range);
    self.push_expr(Expr::Binary { op, left, right }, range)
  }

  pub(super) fn lower_unary(
    &mut self,
    unary: &togi_syntax::TogiUnaryExpression,
    range: TextRange,
  ) -> ExprId {
    let op_text = unary
      .operator()
      .ok()
      .map_or_else(String::new, |token| token.text_trimmed().to_owned());
    let op = match op_text.as_str() {
      "-" => UnaryOp::Negate,
      "+" => UnaryOp::Plus,
      "!" => UnaryOp::Not,
      _ => {
        return self.unsupported_expr(
          format!("not supported yet: unary operator `{op_text}`"),
          range,
          false,
        );
      },
    };
    let arg = self.lower_required_expr(unary.argument().ok(), range);
    self.push_expr(Expr::Unary { op, arg }, range)
  }

  pub(super) fn lower_array(
    &mut self,
    array: &togi_syntax::TogiArrayExpression,
    range: TextRange,
  ) -> ExprId {
    self.with_capture_boundary(|this| this.lower_array_inner(array, range))
  }

  pub(super) fn lower_array_inner(
    &mut self,
    array: &togi_syntax::TogiArrayExpression,
    range: TextRange,
  ) -> ExprId {
    let list = array.elements();
    let mut elements = Vec::new();
    for element in &list {
      match element {
        Ok(element) => elements.push(self.lower_expr(&element)),
        Err(_) => elements.push(self.unsupported_expr("bogus expressions".to_owned(), range, true)),
      }
    }
    self.push_expr(Expr::Array(elements), range)
  }

  pub(super) fn lower_tuple(
    &mut self,
    tuple: &togi_syntax::TogiTupleExpression,
    range: TextRange,
  ) -> ExprId {
    self.with_capture_boundary(|this| this.lower_tuple_inner(tuple, range))
  }

  pub(super) fn lower_tuple_inner(
    &mut self,
    tuple: &togi_syntax::TogiTupleExpression,
    range: TextRange,
  ) -> ExprId {
    let list = tuple.elements();
    let mut elements = Vec::new();
    for element in &list {
      match element {
        Ok(element) => elements.push(self.lower_expr(&element)),
        Err(_) => elements.push(self.unsupported_expr("bogus expressions".to_owned(), range, true)),
      }
    }
    self.push_expr(Expr::Tuple(elements), range)
  }
}

impl BodyBuilder {
  pub(super) fn lower_closure(
    &mut self,
    closure: &TogiClosureExpression,
    range: TextRange,
  ) -> ExprId {
    // An arrow closure declares no return type or effect row
    // (ADR-0008): its type is inferred, so `return_type` stays `None`.
    let (mut params, param_ranges) = match closure.parameters() {
      Ok(AnyTogiClosureParameters::TogiParameters(parameters)) =>
        lower_params(&parameters, &mut self.types),
      Ok(AnyTogiClosureParameters::TogiParameter(parameter)) => {
        let (param, param_range) = lower_parameter(&parameter, &mut self.types, 0);
        (vec![param], vec![param_range])
      },
      Err(_) => (Vec::new(), Vec::new()),
    };
    let syntax_params = match closure.parameters() {
      Ok(AnyTogiClosureParameters::TogiParameters(parameters)) =>
        syntax_parameters(Some(parameters)),
      Ok(AnyTogiClosureParameters::TogiParameter(parameter)) => vec![parameter],
      Err(_) => Vec::new(),
    };
    let param_lets = self.param_pattern_lets(&syntax_params, &mut params);
    self.fn_depth += 1;
    let outer_loop_depth = self.loop_depth;
    self.loop_depth = 0;
    // A closure body is a capture boundary (ADR-0008).
    let body = self.with_capture_boundary(|this| match closure.body().ok() {
      Some(AnyTogiArmBody::TogiBlockExpression(block)) => this.lower_block_expr(&block),
      Some(AnyTogiArmBody::AnyTogiExpression(expr)) => this.lower_expr(&expr),
      None => this.unsupported_expr("bogus expressions".to_owned(), range, true),
    });
    // Destructure pattern parameters at the top of the body: prepend to
    // a block body, or wrap an expression body in a one-statement block.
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
          range,
        ),
      }
    };
    self.loop_depth = outer_loop_depth;
    self.fn_depth -= 1;
    let id = self.push_expr(
      Expr::Closure {
        params,
        return_type: None,
        effects: None,
        body,
      },
      range,
    );
    self.closure_param_ranges[id.index()] = param_ranges;
    id
  }
}

impl BodyBuilder {
  pub(super) fn lower_path(
    &mut self,
    path: &togi_syntax::TogiPathExpression,
    range: TextRange,
    allow_turbofish: bool,
  ) -> ExprId {
    if !allow_turbofish && path.type_arguments().is_some() {
      return self.unsupported_expr(
        "not supported yet: turbofish type arguments".to_owned(),
        range,
        false,
      );
    }
    let Some(segments) = path_segment_names(&path.segments()) else {
      return self.unsupported_expr("bogus expressions".to_owned(), range, true);
    };
    // A lone `_` with a capture frame open (a call argument or a pipe
    // segment) is the placeholder: it becomes
    // `$capture` and the innermost lift site wraps it in a closure.
    // With no frame open it stays the ordinary name `_`, unresolved as
    // before. A whole-argument `_` never reaches here (the call lowering
    // intercepts it), and a turbofished `_` is no placeholder.
    if segments.as_slice() == ["_"]
      && path.type_arguments().is_none()
      && let Some(frame) = self.capture_frames.last_mut()
    {
      frame.push(range);
      return self.push_expr(Expr::Name("$capture".to_owned()), range);
    }
    // Neutral: a single name stays a name and a `::` path stays a path;
    // resolution classifies constructors and numeric constants.
    match segments.as_slice() {
      [name] => self.push_expr(Expr::Name(name.clone()), range),
      [] => self.unsupported_expr("bogus expressions".to_owned(), range, true),
      _ => self.push_expr(Expr::Path(segments), range),
    }
  }
}

pub(super) fn binary_op(text: &str) -> Option<BinaryOp> {
  Some(match text {
    "+" => BinaryOp::Add,
    "-" => BinaryOp::Subtract,
    "*" => BinaryOp::Multiply,
    "**" => BinaryOp::Power,
    "/" => BinaryOp::Divide,
    "%" => BinaryOp::Remainder,
    "<" => BinaryOp::LessThan,
    ">" => BinaryOp::GreaterThan,
    "<=" => BinaryOp::LessOrEqual,
    ">=" => BinaryOp::GreaterOrEqual,
    "==" | "===" => BinaryOp::Equal,
    "!=" | "!==" => BinaryOp::NotEqual,
    "&&" => BinaryOp::And,
    "||" => BinaryOp::Or,
    _ => return None,
  })
}
