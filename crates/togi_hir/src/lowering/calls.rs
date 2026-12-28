use super::{
  AnyTogiArgument,
  AnyTogiExpression,
  AnyTogiPathSegment,
  AnyTogiRecordMember,
  AstNode,
  BodyBuilder,
  CallArg,
  Diagnostic,
  Expr,
  ExprId,
  MULTIPLE_CAPTURES_CODE,
  Param,
  RecordField,
  TextRange,
  TogiCallArguments,
  TypeId,
  brace_delimited,
  name_text,
  record_key_text,
};

impl BodyBuilder {
  pub(super) fn lower_arguments(
    &mut self,
    arguments: &TogiCallArguments,
    range: TextRange,
  ) -> Vec<ExprId> {
    // Only `new` uses these plain arguments: capture never applies
    // there, not even from an enclosing lift site.
    self.with_capture_boundary(|this| this.lower_arguments_inner(arguments, range))
  }

  pub(super) fn lower_arguments_inner(
    &mut self,
    arguments: &TogiCallArguments,
    range: TextRange,
  ) -> Vec<ExprId> {
    let mut args = Vec::new();
    let list = call_argument_items(arguments);
    for argument in &list {
      match argument {
        Ok(AnyTogiArgument::AnyTogiExpression(arg)) => {
          args.push(self.lower_expr(arg));
        },
        Ok(AnyTogiArgument::TogiNamedArgument(named)) => {
          let named_range = named.range();
          args.push(self.unsupported_expr(
            "not supported yet: named arguments".to_owned(),
            named_range,
            false,
          ));
        },
        Err(_) => {
          args.push(self.unsupported_expr("bogus expressions".to_owned(), range, true));
        },
      }
    }
    args
  }

  /// Neutral call arguments: positional and named (`radius: 1`) alike.
  /// Resolution decides whether named arguments are allowed here. A
  /// whole-argument `_` (ticket 03 capture) lowers to the capture
  /// parameter name and is reported in the holes list (argument index
  /// plus range) for `lower_call` to wrap or replace.
  pub(super) fn lower_call_arguments(
    &mut self,
    arguments: &TogiCallArguments,
    range: TextRange,
  ) -> (Vec<CallArg>, Vec<(usize, TextRange)>) {
    let mut args = Vec::new();
    let mut holes = Vec::new();
    let list = call_argument_items(arguments);
    for argument in &list {
      match argument {
        Ok(AnyTogiArgument::AnyTogiExpression(AnyTogiExpression::TogiSpreadExpression(spread))) => {
          // A spread is no lift site (ADR-0008): a `_` under it keeps its
          // ordinary unresolved-name error.
          let value = self
            .with_capture_boundary(|this| this.lower_required_expr(spread.argument().ok(), range));
          args.push(CallArg::Spread(value));
        },
        Ok(AnyTogiArgument::AnyTogiExpression(arg)) => {
          if let Some(hole_range) = capture_hole_range(arg) {
            holes.push((args.len(), hole_range));
            let value = self.push_expr(Expr::Name("$capture".to_owned()), hole_range);
            args.push(CallArg::Positional(value));
          } else {
            // Restricted Scala-style capture (ADR-0008): a `_` inside the
            // argument lifts the argument, never this call; the
            // whole-argument hole above is the one that lifts the call.
            args.push(CallArg::Positional(self.lower_captured(arg)));
          }
        },
        Ok(AnyTogiArgument::TogiNamedArgument(named)) => {
          let key = named
            .name()
            .ok()
            .map_or_else(String::new, |name| name_text(&name));
          let value_node = named.value().ok();
          let value = match value_node
            .clone()
            .and_then(|node| capture_hole_range(&node))
          {
            Some(hole_range) => {
              holes.push((args.len(), hole_range));
              self.push_expr(Expr::Name("$capture".to_owned()), hole_range)
            },
            None => match value_node {
              Some(node) => self.lower_captured(&node),
              None => self.lower_required_expr(None, range),
            },
          };
          args.push(CallArg::Named { key, value });
        },
        Err(_) => args.push(CallArg::Positional(self.unsupported_expr(
          "bogus expressions".to_owned(),
          range,
          true,
        ))),
      }
    }
    (args, holes)
  }

  pub(super) fn lower_record(
    &mut self,
    record: &togi_syntax::TogiRecordExpression,
    range: TextRange,
  ) -> ExprId {
    // A `_` nested in a record field is not captured by an outer lift
    // site (ADR-0008); it keeps its ordinary unresolved-name error.
    self.with_capture_boundary(|this| this.lower_record_inner(record, range))
  }

  pub(super) fn lower_record_inner(
    &mut self,
    record: &togi_syntax::TogiRecordExpression,
    range: TextRange,
  ) -> ExprId {
    let list = record.members();
    let mut fields = Vec::new();
    for member in &list {
      match member {
        Ok(AnyTogiRecordMember::TogiRecordField(field)) => {
          let key = field
            .key()
            .ok()
            .map_or_else(String::new, |key| record_key_text(&key));
          let value = self.lower_required_expr(field.value().ok(), range);
          fields.push(RecordField::Field { key, value });
        },
        Ok(AnyTogiRecordMember::TogiShorthandRecordField(field)) => {
          let name = field
            .name()
            .ok()
            .map_or_else(String::new, |name| name_text(&name));
          let value = self.push_expr(Expr::Name(name.clone()), field.range());
          fields.push(RecordField::Field { key: name, value });
        },
        Ok(AnyTogiRecordMember::TogiSpreadExpression(spread)) => {
          let value = self.lower_required_expr(spread.argument().ok(), range);
          fields.push(RecordField::Spread(value));
        },
        Err(_) => fields.push(RecordField::Field {
          key: String::new(),
          value: self.unsupported_expr("bogus expressions".to_owned(), range, true),
        }),
      }
    }
    self.push_expr(Expr::Record { fields }, range)
  }
}

impl BodyBuilder {
  /// Lowers a call, applying capture (ticket 03): with a `_` hole and
  /// no pipe replacement the call becomes a one-parameter closure
  /// over `$capture` (the other arguments then evaluate on each
  /// call, as in Gleam's desugaring); with a pipe replacement the
  /// piped value takes the hole's place and the call stays a call.
  pub(super) fn lower_call(
    &mut self,
    call: &togi_syntax::TogiCallExpression,
    range: TextRange,
    hole_replacement: Option<ExprId>,
  ) -> ExprId {
    let Some(callee) = call.callee().ok() else {
      return self.unsupported_expr("bogus expressions".to_owned(), range, true);
    };
    // Neutral: the callee is an ordinary expression and named arguments
    // are preserved; resolution classifies constructor calls. Turbofish
    // type arguments on a member/path callee are lowered into the call
    // (emission erases them); anywhere else they stay unsupported.
    let callee_range = callee.range();
    let (callee, type_args) = match &callee {
      AnyTogiExpression::TogiMemberExpression(member) => {
        let type_args = self.lower_turbofish(member.type_arguments());
        (self.lower_member(member, callee_range, true), type_args)
      },
      AnyTogiExpression::TogiPathExpression(path) => {
        let type_args = self.lower_turbofish(path.type_arguments());
        (self.lower_path(path, callee_range, true), type_args)
      },
      _ => (self.lower_expr(&callee), Vec::new()),
    };
    let (mut args, holes) = call.arguments().ok().map_or_else(
      || (Vec::new(), Vec::new()),
      |arguments| self.lower_call_arguments(&arguments, range),
    );
    if holes.len() > 1 {
      self.diagnostics.push(Diagnostic::new(
        MULTIPLE_CAPTURES_CODE,
        "multiple `_` captures in one call: a call can capture at most one argument",
        holes[1].1,
      ));
    }
    if let Some(replacement) = hole_replacement
      && !holes.is_empty()
    {
      for (index, _) in &holes {
        match &mut args[*index] {
          CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } => {
            *value = replacement;
          },
        }
      }
    }
    let brace_fields = call
      .arguments()
      .is_ok_and(|arguments| brace_delimited(arguments.syntax().first_token().map(|t| t.kind())));
    let call_id = self.push_expr(
      Expr::Call {
        callee,
        args,
        type_args,
        brace_fields,
      },
      range,
    );
    if hole_replacement.is_some() || holes.is_empty() {
      return call_id;
    }
    let id = self.push_expr(
      Expr::Closure {
        params: vec![Param {
          name: "$capture".to_owned(),
          mutable: false,
          ty: None,
          pattern: None,
          pattern_text: None,
        }],
        return_type: None,
        effects: None,
        body: call_id,
      },
      range,
    );
    self.closure_param_ranges[id.index()] = vec![holes[0].1];
    id
  }
}

impl BodyBuilder {
  /// Lowers turbofish type arguments (`::<A, B>`) into the body's type
  /// arena, in written order.
  pub(super) fn lower_turbofish(
    &mut self,
    turbofish: Option<togi_syntax::TogiTurbofish>,
  ) -> Vec<TypeId> {
    let Some(arguments) = turbofish.and_then(|turbofish| turbofish.arguments().ok()) else {
      return Vec::new();
    };
    let list = arguments.items();
    let mut lowered = Vec::new();
    for argument in (&list).into_iter().flatten() {
      lowered.push(self.types.lower_type(&argument));
    }
    lowered
  }
}

/// A call-arguments node's items without the infallible list accessor:
/// on a tree truncated at the sink's depth cap the argument-list slot
/// is empty and `items()` panics ("expected a list in slot …"). The
/// depth diagnostic stands and the node lowers to no arguments.
fn call_argument_items(
  arguments: &TogiCallArguments,
) -> Vec<togi_syntax::SyntaxResult<AnyTogiArgument>> {
  arguments
    .syntax()
    .children()
    .find(|child| child.kind() == togi_syntax::TogiSyntaxKind::TOGI_ARGUMENT_LIST)
    .and_then(togi_syntax::TogiArgumentList::cast)
    .map_or_else(Vec::new, |list| (&list).into_iter().collect())
}

/// The names of a path's segments, or `None` for a bogus segment. A
/// `self` segment is the name `self` (a method's first parameter):
/// `self`, `self.x` and `self::name` lower like any other name path.
pub(super) fn path_segment_names(list: &togi_syntax::TogiPathSegmentList) -> Option<Vec<String>> {
  let mut segments = Vec::new();
  for segment in list {
    match segment {
      Ok(AnyTogiPathSegment::TogiName(name)) => segments.push(name_text(&name)),
      Ok(AnyTogiPathSegment::TogiSelf(_)) => segments.push("self".to_owned()),
      Err(_) => return None,
    }
  }
  Some(segments)
}

/// Whether an argument expression is a capture hole: a whole `_`
/// (ticket 03), optionally parenthesized. A `_` nested inside a
/// larger argument, or under a spread, is not a hole.
pub(super) fn capture_hole_range(expression: &AnyTogiExpression) -> Option<TextRange> {
  match expression {
    AnyTogiExpression::TogiPathExpression(path) if path.type_arguments().is_none() => {
      let segments = path.segments();
      let mut found = None;
      let mut count = 0_usize;
      for segment in &segments {
        count += 1;
        if let Ok(AnyTogiPathSegment::TogiName(name)) = segment
          && name_text(&name) == "_"
        {
          found = Some(expression.range());
        }
      }
      (count == 1).then_some(found).flatten()
    },
    AnyTogiExpression::TogiParenthesizedExpression(paren) => paren
      .expression()
      .ok()
      .and_then(|inner| capture_hole_range(&inner)),
    _ => None,
  }
}

/// How many capture holes a call's arguments carry (syntactic count,
/// for the pipe lowering decision).
pub(super) fn call_hole_count(call: &togi_syntax::TogiCallExpression) -> usize {
  let Some(arguments) = call.arguments().ok() else {
    return 0;
  };
  let list = call_argument_items(&arguments);
  let mut holes = 0_usize;
  for argument in &list {
    match argument {
      Ok(AnyTogiArgument::AnyTogiExpression(arg)) =>
        if capture_hole_range(arg).is_some() {
          holes += 1;
        },
      Ok(AnyTogiArgument::TogiNamedArgument(named)) => {
        if named
          .value()
          .is_ok_and(|value| capture_hole_range(&value).is_some())
        {
          holes += 1;
        }
      },
      Err(_) => {},
    }
  }
  holes
}
