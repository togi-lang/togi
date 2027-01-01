use super::{
  BTreeMap,
  BTreeSet,
  CallArg,
  ConstructorKind,
  ConstructorTarget,
  DEPTH_EXCEEDED_CODE,
  DUPLICATE_ITEM_CODE,
  Diagnostic,
  Expr,
  ExprId,
  Fix,
  FixSafety,
  MAX_DEPTH,
  NEW_CONSTRUCTOR_CODE,
  PositionalCheck,
  RecordField,
  Resolver,
  TextEdit,
  TextRange,
  UNNAMED_CONSTRUCTION_CODE,
  WriteRootKind,
  ctor_display,
  index_of_expr,
  target_is_named,
};

impl Resolver<'_> {
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind dispatching to its walker"
  )]
  pub(super) fn expr(&mut self, id: ExprId) {
    if self.depth > MAX_DEPTH {
      // Fail closed: names below this point would otherwise go
      // unclassified with no diagnostic at all. Report once per
      // body and stop descending (the stack guard this is).
      if !self.depth_exceeded_reported {
        self.depth_exceeded_reported = true;
        let range = self.expr_range(id);
        self.diagnostics.push(Diagnostic::new(
          DEPTH_EXCEEDED_CODE,
          format!(
            "expression is nested too deeply for name resolution (depth exceeds {MAX_DEPTH}); \
             split it into smaller expressions"
          ),
          range,
        ));
      }
      return;
    }
    let Some(expr) = self.body.exprs.get(index_of_expr(id)) else {
      return;
    };
    self.depth += 1;
    match expr {
      Expr::Name(name) => {
        let name = name.clone();
        self.classify_name(id, &name, false);
      },
      Expr::Path(segments) => {
        let segments = segments.clone();
        self.classify_path(id, &segments);
      },
      Expr::Member { object, name } => {
        let object = *object;
        let name = name.clone();
        self.classify_member(id, object, &name);
        self.expr(object);
      },
      Expr::Call {
        callee,
        args,
        brace_fields,
        ..
      } => {
        let args = args.clone();
        let brace_fields = *brace_fields;
        self.call_expr(id, *callee, &args, brace_fields);
      },
      Expr::New { callee, args } => {
        let args = args.clone();
        self.new_expr(id, *callee, &args);
      },
      Expr::Closure {
        params,
        return_type,
        effects,
        body,
      } => {
        let (params, return_type, body, effects) =
          (params.clone(), *return_type, *body, effects.clone());
        self.closure_expr(id, &params, return_type, effects.as_deref(), body);
      },
      Expr::Handle { expr, clauses } => {
        let (expr, clauses) = (*expr, clauses.clone());
        self.handle_expr(expr, &clauses);
      },
      Expr::Block { statements, tail } => {
        let statements = statements.clone();
        let tail = *tail;
        self.block_expr(&statements, tail);
      },
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.pair_expr(*left, *right);
      },
      Expr::Array(elements) | Expr::Tuple(elements) => {
        let elements = elements.clone();
        self.expr_each(&elements);
      },
      Expr::Record { fields } => {
        let fields = fields.clone();
        let mut seen: BTreeMap<String, TextRange> = BTreeMap::new();
        for field in &fields {
          if let RecordField::Field { key, value } = field {
            self.duplicate_key(&mut seen, key, self.expr_range(*value));
          }
        }
        let values: Vec<ExprId> = fields.iter().map(RecordField::value).collect();
        self.expr_each(&values);
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        let tag_expr = match tag {
          crate::JsxTag::Component(expr) => Some(*expr),
          crate::JsxTag::Intrinsic(_) | crate::JsxTag::Fragment => None,
        };
        let attributes = attributes.clone();
        let children = children.clone();
        if let Some(tag_expr) = tag_expr {
          self.expr(tag_expr);
        }
        for attribute in &attributes {
          self.expr(attribute.value());
        }
        self.expr_each(&children);
      },
      Expr::Template { exprs, tag, .. } => {
        if let Some(tag) = tag {
          self.expr(*tag);
        }
        let exprs = exprs.clone();
        self.expr_each(&exprs);
      },
      Expr::Range { start, end, .. } => {
        self.pair_expr(*start, *end);
      },
      Expr::Index { object, index } => {
        self.pair_expr(*object, *index);
      },
      Expr::Unsafe(body) => {
        let body = *body;
        self.expr(body);
      },
      Expr::Try(argument)
      | Expr::Unary { arg: argument, .. }
      | Expr::Propagate(argument)
      | Expr::Await(argument)
      | Expr::Return(Some(argument))
      | Expr::Spread(argument) => {
        let argument = *argument;
        self.expr(argument);
      },
      Expr::Match { subject, arms } => {
        let (subject, arms) = (*subject, arms.clone());
        self.match_expr(subject, &arms);
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let (condition, then_branch, else_branch) = (*condition, *then_branch, *else_branch);
        self.if_expr(condition, then_branch, else_branch);
      },
      Expr::ImportMeta
      | Expr::BooleanLiteral(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::Return(None)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => {},
    }
    self.depth -= 1;
  }
}

impl Resolver<'_> {
  pub(super) fn pair_expr(&mut self, left: ExprId, right: ExprId) {
    self.expr(left);
    self.expr(right);
  }
}

impl Resolver<'_> {
  pub(super) fn new_expr(&mut self, id: ExprId, callee: ExprId, args: &[ExprId]) {
    self.expr(callee);
    // `new` is for extern JavaScript classes (ADR-0018), never for a togi
    // struct or variant constructor, which is a plain call. A bare name
    // that is a JS global was not classified as a constructor above, so
    // `new Error(…)` stays the global's `new` (ADR-0023).
    if let Some(target) = self.ctor_target_of(callee) {
      let display = ctor_display(&target);
      let range = self.expr_range(id);
      let callee_range = self.expr_range(callee);
      self.diagnostics.push(
        Diagnostic::new(
          NEW_CONSTRUCTOR_CODE,
          format!(
            "`new` cannot construct a togi value: `{display}` is a togi constructor; call it without `new`: `{display}`"
          ),
          range,
        )
        .with_fix(Fix {
          safety: FixSafety::Exact,
          message: "drop `new`".to_owned(),
          edits: vec![TextEdit {
            range: TextRange::new(range.start(), callee_range.start()),
            replacement: String::new(),
          }],
        }),
      );
    }
    self.expr_each(args);
  }
}

impl Resolver<'_> {
  /// Reports `key` written twice in one record or named-argument list,
  /// at the second occurrence with a related first occurrence.
  pub(super) fn duplicate_key(
    &mut self,
    seen: &mut BTreeMap<String, TextRange>,
    key: &str,
    range: TextRange,
  ) {
    match seen.get(key) {
      Some(first) => {
        let first = *first;
        self.diagnostics.push(
          Diagnostic::new(
            DUPLICATE_ITEM_CODE,
            format!("duplicate item name `{key}`"),
            range,
          )
          .with_related("first defined here", first),
        );
      },
      None => {
        seen.insert(key.to_owned(), range);
      },
    }
  }

  pub(super) fn match_expr(&mut self, subject: ExprId, arms: &[crate::MatchArm]) {
    self.expr(subject);
    for arm in arms {
      self.push_scope();
      self.bind_pattern_as(arm.pattern, true, WriteRootKind::Pattern);
      if let Some(guard) = arm.guard {
        self.expr(guard);
      }
      self.expr(arm.body);
      self.pop_scope();
    }
  }
}

impl Resolver<'_> {
  #[allow(
    clippy::too_many_lines,
    reason = "one pass over a call's arguments: named, spread, positional and capture checks"
  )]
  pub(super) fn call_expr(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    brace_fields: bool,
  ) {
    // A braced callee classifies with the brace context (braces never
    // mean a JavaScript global, ticket 01 item 1); every other callee
    // goes through the ordinary expression walk.
    match self.body.exprs.get(index_of_expr(callee)).cloned() {
      Some(Expr::Name(name)) if brace_fields => {
        self.depth += 1;
        self.classify_name(callee, &name, true);
        self.depth -= 1;
      },
      _ => self.expr(callee),
    }
    if let Some(Expr::Member { object, .. }) = self.body.exprs.get(index_of_expr(callee)) {
      self.record_write_root(*object);
    }
    // Named arguments belong to constructor calls (ADR-0021); anywhere
    // else they stay `togi/unsupported`, as lowering reported before.
    let is_ctor = self.ctor_exprs.contains(&callee);
    let target = self.ctor_target_of(callee);
    self.check_call_braces(id, callee, target.as_ref(), args, brace_fields);
    let never_kind = self.never_kind_of(callee);
    let callee_resolved = self.callee_resolved(callee);
    if let Some(kind) = never_kind {
      self.check_never_call(callee, args, kind);
    }
    // A constructor with more than one named field takes only named
    // arguments (ADR-0021); a declaration that already errored for
    // unnamed fields is not reported again at its call sites.
    let multi_named = target
      .as_ref()
      .is_some_and(|target| target.fields.len() > 1 && target.fields.iter().all(Option::is_some));
    let mut claimed_fields: BTreeSet<String> = args
      .iter()
      .filter_map(|arg| match arg {
        CallArg::Named { key, .. } => Some(key.clone()),
        _ => None,
      })
      .collect();
    let spread_count = args
      .iter()
      .filter(|arg| matches!(arg, CallArg::Spread(_)))
      .count();
    let mut seen_named = false;
    let mut named_keys: BTreeMap<String, TextRange> = BTreeMap::new();
    let mut positional_index = 0_usize;
    // Unnamed positional arguments of a multi-field constructor call,
    // reported once after the loop (see `check_positional_argument`).
    let mut unnamed_args: Vec<(TextRange, Option<String>)> = Vec::new();
    for (arg_index, arg) in args.iter().enumerate() {
      match arg {
        CallArg::Named { key, value } => {
          let (key, value) = (key.clone(), *value);
          self.duplicate_key(&mut named_keys, &key, self.expr_range(value));
          self.expr(value);

          seen_named = true;
          if !is_ctor && never_kind.is_none() && callee_resolved {
            let range = self.expr_range(value);
            self.diagnostics.push(Diagnostic::unsupported(
              "not supported yet: named arguments".to_owned(),
              range,
            ));
          }
        },
        CallArg::Spread(value) => {
          let value = *value;
          self.expr(value);
          // A struct update (`Point(...p, x: 5)`, ADR-0021): at most one
          // spread, first, and only in a multi-field struct constructor.
          // The base need not be provably the same struct (there are no
          // types yet); it still emits `{ ...p, x: 5 }`.
          let valid_spread = target.as_ref().is_some_and(|target| {
            target.kind == ConstructorKind::Struct
              && target.fields.len() > 1
              && arg_index == 0
              && spread_count == 1
          });
          if let Some(target) = &target
            && !valid_spread
          {
            self.check_constructor_spread(target, value);
          }
          if !valid_spread {
            positional_index += 1;
          }
        },
        CallArg::Positional(value) => {
          let value = *value;
          self.expr(value);

          if let Some(target) = &target {
            // The field this positional argument fills, when naming it
            // is possible and it is not already named in the call.
            let field_name = target
              .fields
              .get(positional_index)
              .cloned()
              .flatten()
              .filter(|name| !claimed_fields.contains(name));
            // Constructor punning (ADR-0021): a bare identifier argument
            // whose name equals a field name is that field, as in patterns
            // and records (`Config(host, port, debug)`). Any other
            // positional argument to a multi-field constructor stays an
            // error below.
            let pun_field = self.punned_field_name(target, value);
            if let Some(field) = &pun_field {
              claimed_fields.insert(field.clone());
              seen_named = true;
            }
            // A bare variant with several candidates is checked
            // against whichever candidate inference chooses (ADR-0023):
            // positional-argument diagnostics against the first
            // candidate may belong to another.
            if self.expr_is_ambiguous(callee) {
              positional_index += 1;
              continue;
            }
            // In braces a single named field is never filled by
            // position (ADR-0008): `Wrap { x }` puns only when `x` is
            // the field's name (above); anything else names no field.
            if brace_fields
              && pun_field.is_none()
              && target_is_named(target)
              && target.fields.len() == 1
              && let Some(field_name) = target.fields.first().cloned().flatten()
            {
              let display = ctor_display(target);
              self.diagnostics.push(Diagnostic::new(
                UNNAMED_CONSTRUCTION_CODE,
                format!(
                  "`{display}` has one named field `{field_name}`, so write it by name: `{display} {{ {field_name}: … }}`"
                ),
                self.expr_range(value),
              ));
              positional_index += 1;
              continue;
            }
            self.check_positional_argument(target, value, PositionalCheck {
              field_name: field_name.as_ref(),
              seen_named,
              multi_named,
              pun_field: pun_field.as_ref(),
              unnamed: &mut unnamed_args,
            });
          }
          positional_index += 1;
        },
      }
    }
    self.report_unnamed_args(target.as_ref(), &unnamed_args);
  }
}

impl Resolver<'_> {
  /// Reports a call's unnamed positional arguments as one diagnostic
  /// (`togi/unnamed-construction`) with one fix naming every argument
  /// that has a determinable field.
  pub(super) fn report_unnamed_args(
    &mut self,
    target: Option<&ConstructorTarget>,
    unnamed_args: &[(TextRange, Option<String>)],
  ) {
    let (Some(target), Some((first, _)), Some((last, _))) =
      (target, unnamed_args.first(), unnamed_args.last())
    else {
      return;
    };
    let display = ctor_display(target);
    let range = TextRange::new(first.start(), last.end());
    let listing = unnamed_args
      .iter()
      .filter_map(|(_, field_name)| field_name.as_ref())
      .map(|field_name| format!("`{field_name}: …`"))
      .collect::<Vec<_>>()
      .join(", ");
    let write = if listing.is_empty() {
      String::new()
    } else {
      format!("; write {listing}")
    };
    let diagnostic = Diagnostic::new(
      UNNAMED_CONSTRUCTION_CODE,
      format!("`{display}` has more than one field, so every argument must be named{write}"),
      range,
    );
    let edits: Vec<TextEdit> = unnamed_args
      .iter()
      .filter_map(|(arg_range, field_name)| {
        field_name.as_ref().map(|field_name| TextEdit {
          range: TextRange::empty(arg_range.start()),
          replacement: format!("{field_name}: "),
        })
      })
      .collect();
    let diagnostic = if edits.is_empty() {
      diagnostic
    } else {
      diagnostic.with_fix(Fix {
        safety: FixSafety::Exact,
        message: format!("name the arguments: {listing}"),
        edits,
      })
    };
    self.diagnostics.push(diagnostic);
  }
}
