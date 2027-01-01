use super::{
  AMBIGUOUS_OPERATION_CODE,
  ArgRef,
  BTreeMap,
  BTreeSet,
  CallArg,
  CapturedOpArg,
  Checker,
  DeclKey,
  EFFECT_MISMATCH_CODE,
  EFFECT_NAME_CLASH_CODE,
  EffectApp,
  EffectRow,
  EffectVar,
  Expr,
  ExprId,
  ExternProvenance,
  FnClauseCheck,
  FnClauseTracker,
  HandlerClause,
  IssueAt,
  ItemId,
  MISSING_HANDLER_CLAUSE_CODE,
  PatternId,
  ResolvedClause,
  TYPE_MISMATCH_CODE,
  TaintSlot,
  Type,
  TypeIssue,
  expr::JsConversion,
};

impl Checker<'_> {
  /// Types `handle expr { clauses }` (ADR-0007): the handled
  /// expression is checked with the handled effects available (they
  /// do not join the enclosing row), every operation of each handled
  /// effect must have a clause, clause bodies are ordinary code of
  /// the enclosing function (their effects join its row), and a
  /// `return` clause transforms the result. Codegen emits it by
  /// evidence passing (ADR-0007) from the recorded clause effects.
  #[allow(
    clippy::too_many_lines,
    reason = "clause resolution, coverage check, and clause-body typing in one pass"
  )]
  pub(super) fn infer_handle(
    &mut self,
    id: ExprId,
    expr: ExprId,
    clauses: &[HandlerClause],
    expected: Option<&Type>,
  ) -> (Type, bool) {
    let mut resolved: Vec<ResolvedClause> = Vec::new();
    let mut clause_effects: Vec<(String, String)> = Vec::new();
    let mut ctl_clause_effects: Vec<(String, String)> = Vec::new();
    let mut handled: Vec<DeclKey> = Vec::new();
    let mut missing_ops: Vec<String> = Vec::new();
    let mut return_clause: Option<&HandlerClause> = None;
    for clause in clauses {
      match clause {
        HandlerClause::Operation { name, params, body } => {
          if name == "Async" || name == "Js" {
            self.issues.push(TypeIssue::new(
              TYPE_MISMATCH_CODE,
              format!("`{name}` is a native effect and cannot be handled"),
              IssueAt::Expr(id),
            ));
            continue;
          }
          let candidates = self.effects_for_operation(name);
          if candidates.is_empty() && self.is_std_task_operation(name) {
            self.issues.push(TypeIssue::new(
              TYPE_MISMATCH_CODE,
              format!(
                "`{name}` is an operation of the std effect `Task`, which `handle` cannot replace: its operations are generic; help: pass another `Task` handler from the JavaScript that calls the program"
              ),
              IssueAt::Expr(id),
            ));
            continue;
          }
          if candidates.is_empty() {
            // Deferred until the handled expression is inferred
            // below, so the diagnostic can hint at the effects it
            // actually performs (a missing import is the usual
            // cause of an unknown operation here).
            missing_ops.push(name.clone());
            continue;
          }
          if candidates.len() > 1 {
            let listing = candidates
              .iter()
              .map(|(decl, _, _)| format!("{}::{name}", decl.name))
              .collect::<Vec<_>>()
              .join(", ");
            self.issues.push(TypeIssue::new(
              AMBIGUOUS_OPERATION_CODE,
              format!(
                "ambiguous operation `{name}` in handler clause: it belongs to several effects in scope ({listing})"
              ),
              IssueAt::Expr(id),
            ));
          }
          let (decl, _, _) = candidates[0].clone();
          clause_effects.push((decl.name.clone(), name.clone()));
          let Some(operation) = decl
            .operations
            .iter()
            .find(|operation| operation.name == *name)
            .cloned()
          else {
            continue;
          };
          if operation.ctl {
            ctl_clause_effects.push((decl.name.clone(), name.clone()));
          }
          if !handled.contains(&decl.decl) {
            handled.push(decl.decl.clone());
          }
          resolved.push(ResolvedClause {
            decl,
            operation,
            params: params.clone(),
            body: *body,
          });
        },
        HandlerClause::Return { .. } =>
          if return_clause.is_none() {
            return_clause = Some(clause);
          },
      }
    }
    if !clause_effects.is_empty() {
      self.handle_effects.insert(id, clause_effects);
    }
    if !ctl_clause_effects.is_empty() {
      self.ctl_handle_effects.insert(id, ctl_clause_effects);
    }
    // Two different effects sharing one name cannot both be handled
    // here: the handlers object is keyed by effect name (ADR-0007).
    for (index, first) in handled.iter().enumerate() {
      if let Some(second) = handled[index + 1 ..]
        .iter()
        .find(|second| second.name == first.name && *second != first)
      {
        self.issues.push(TypeIssue::new(
          EFFECT_NAME_CLASH_CODE,
          format!(
            "two different effects are both named `{}` (`{}`, `{}`) in one row; handlers are keyed by effect name",
            first.name, first.module, second.module
          ),
          IssueAt::Expr(id),
        ));
        break;
      }
    }
    // Every operation of each handled effect must be covered.
    let mut seen_effects: Vec<DeclKey> = Vec::new();
    for clause in &resolved {
      if seen_effects.contains(&clause.decl.decl) {
        continue;
      }
      seen_effects.push(clause.decl.decl.clone());
      for operation in &clause.decl.operations {
        if !resolved.iter().any(|candidate| {
          candidate.decl.decl == clause.decl.decl && candidate.operation.name == operation.name
        }) {
          self.issues.push(TypeIssue::new(
            MISSING_HANDLER_CLAUSE_CODE,
            format!(
              "handler for `{}` is missing a clause for operation `{}`",
              clause.decl.name, operation.name
            ),
            IssueAt::Expr(id),
          ));
        }
      }
    }
    let return_arg = return_clause.map(|_| self.capture_op_arg(expr, None, false));
    let handled_set: BTreeSet<DeclKey> = handled.iter().cloned().collect();
    if let Some(frame) = self.effect_frames.last_mut() {
      frame.handled.push(handled_set.clone());
      frame.op_calls.push(BTreeMap::new());
    }
    let effects_before = self
      .effect_frames
      .last()
      .map_or(0, |frame| frame.effects.len());
    let vars_before = self
      .effect_frames
      .last()
      .map_or(0, |frame| frame.vars.len());
    let expr_ty = self.infer(expr, None);
    // The residual row: effects the handled expression performs
    // that this handle does not handle (handled effects are
    // filtered out of the frame while it runs). `resume` re-runs
    // the continuation past the operation call, so it performs
    // this residual row — except `Async`, which the trampoline
    // discharges by awaiting the resumed continuation itself, so
    // a `resume(...)` call never needs a user-written `.await`.
    let residual_row = self
      .effect_frames
      .last()
      .map_or_else(EffectRow::empty, |frame| EffectRow {
        effects: frame.effects[effects_before ..]
          .iter()
          .filter(|app| app.decl != DeclKey::core("Async"))
          .cloned()
          .collect(),
        vars: frame.vars[vars_before ..].to_vec(),
      });
    let captured_op_calls = if let Some(frame) = self.effect_frames.last_mut() {
      frame.handled.pop();
      frame.op_calls.pop().unwrap_or_default()
    } else {
      BTreeMap::new()
    };
    for name in &missing_ops {
      let mut performed: Vec<String> = Vec::new();
      if let Some(frame) = self.effect_frames.last() {
        for app in &frame.effects[effects_before ..] {
          if !handled_set.contains(&app.decl) && !performed.contains(&app.name) {
            performed.push(app.name.clone());
          }
        }
      }
      let hint = if performed.is_empty() {
        String::new()
      } else {
        format!(
          "; hint: handled expression performs effect(s) {}; did you forget to import them?",
          performed.join(", ")
        )
      };
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!("handler clause `{name}` names no operation of any effect in scope{hint}"),
        IssueAt::Expr(id),
      ));
    }
    // The result type `R` of the whole `handle`: the `return` clause's
    // result type when one is present (the expected type, else fresh),
    // else the expected type, else the handled expression's type. A
    // `ctl` clause body has type `R` (ADR-0016): `resume` — bound in
    // its scope as `fn(OpRet) -> R` — continues the computation and
    // yields the final `R`, while returning without calling it aborts
    // the `handle` with the clause's value.
    let return_ret_ty = return_clause.map(|_| expected.cloned().unwrap_or_else(|| self.fresh()));
    let handle_result_ty = return_ret_ty
      .clone()
      .unwrap_or_else(|| expected.cloned().unwrap_or_else(|| expr_ty.clone()));
    // Clause bodies: ordinary code of the enclosing function.
    // Each clause is a conditional path, so facts merge over
    // the handled expression's end state and every clause end
    // (may-style for taint/alias, must-agree for genuine/
    // provenance).
    let before_clauses = self.facts_snapshot();
    let mut clause_ends: Vec<super::FactsMap> = Vec::new();
    for clause in &resolved {
      self.check_clause_arity(clause);
      self.restore_facts(before_clauses.clone());
      self.instantiate_row_vars.clear();
      let map = self.instantiate_params(&clause.decl.owner, &clause.decl.generic_params, &[]);
      let ret_ty = Self::subst_params(&map, &clause.operation.ret);
      // U5 (a)/U6: clause parameters are bound in a tracked scope
      // and receive the unified all-facts transfer
      // (`apply_name_facts`, the name-based form of
      // `apply_pattern_facts`) from the operation call sites in
      // the handled expression in this body — the handler analogue
      // of a closure parameter's seeded replay. A pattern
      // parameter is seeded under its fresh `$param<index>` name;
      // the synthetic `let <pattern> = $param<index>` at the top of
      // the clause body (HIR lowering) then replays the transfer
      // through `apply_pattern_facts` per bound name. An operation
      // performed only inside a called function has no same-body
      // call site and likewise stays scope-only.
      let calls = captured_op_calls
        .get(&(clause.decl.decl.clone(), clause.operation.name.clone()))
        .map_or(&[][..], Vec::as_slice);
      let sources = Self::op_param_facts(calls, &clause.params);
      self.push_tracked_scope();
      let bind_before = self.bindings.len();
      for (index, param) in clause.params.iter().enumerate() {
        let op_ty = clause
          .operation
          .params
          .get(index)
          .map_or_else(Type::unknown, |param_ty| Self::subst_params(&map, param_ty));
        let ty = param.ty.map_or(op_ty, |ty_id| {
          self.body_type(ty_id, true, IssueAt::Expr(clause.body))
        });
        let param_sources = sources.get(index).map_or(&[][..], Vec::as_slice);
        if !param_sources.is_empty() {
          self.record_param_transfer(&param.name, ty, param_sources, bind_before);
        } else if let Some(scope) = self.scopes.last_mut() {
          scope.insert(param.name.clone(), ty);
        }
      }
      if clause.operation.ctl
        && !clause.params.iter().any(|param| param.name == "resume")
        && let Some(scope) = self.scopes.last_mut()
      {
        scope.insert(
          "resume".to_owned(),
          Type::function_with_effects(
            vec![ret_ty.clone()],
            handle_result_ty.clone(),
            residual_row.clone(),
          ),
        );
      }
      // A clause written for fewer parameters than the operation has
      // still binds the rest (by position in the signature there are
      // none to name); extra written parameters are an error. An
      // `fn` clause body's type is the operation's return type; a
      // `ctl` clause body's type is the `handle` result `R`.
      let body_expected = if clause.operation.ctl {
        handle_result_ty.clone()
      } else {
        ret_ty
      };
      // ADR-0016: an `fn` clause returns to the operation's caller, so
      // it may perform `Async` only when the operation declares it,
      // and it may not perform a `ctl` effect (an outer one reaches
      // this clause through no handler it can yield to).
      let track_clause = !clause.operation.ctl;
      if track_clause {
        self.fn_clause_trackers.push(FnClauseTracker {
          frame_depth: self.effect_frames.len(),
          handled_len: self
            .effect_frames
            .last()
            .map_or(0, |frame| frame.handled.len()),
          performed: Vec::new(),
          performed_vars: Vec::new(),
        });
      }
      // S5: a clause whose expected type is `()` discards its tail
      // value instead of mismatching it.
      let issues_before = self.issues.len();
      let body_is_unit = self.is_unit_ty(&body_expected);
      if body_is_unit {
        let ty = self.infer_as_unit(clause.body);
        let unit = self.discard_to_unit(&ty);
        if !unit.is_never() {
          self.expr_types.insert(clause.body, unit);
        }
      } else {
        let _ = self.infer(clause.body, Some(&body_expected));
      }
      if clause.operation.ctl && !body_is_unit {
        self.annotate_ctl_clause_hint(issues_before, clause.body);
      }
      if track_clause {
        self.check_fn_clause_exits(&clause.operation, clause.body);
      }
      if track_clause && let Some(tracker) = self.fn_clause_trackers.pop() {
        self.fn_clause_checks.insert(clause.body, FnClauseCheck {
          tracker,
          operation: clause.operation.clone(),
          body: clause.body,
        });
      }
      clause_ends.push(self.facts_snapshot());
      self.pop_tracked_scope();
    }
    self.restore_facts(before_clauses.clone());
    let result = match return_clause {
      Some(HandlerClause::Return { params, body }) => {
        let ret_ty =
          return_ret_ty.unwrap_or_else(|| expected.cloned().unwrap_or_else(|| self.fresh()));
        // U5 (a)/U6: the return clause's first parameter is the
        // handled expression's value — the same unified all-facts
        // transfer as operation parameters, sourced from the
        // handled expression itself; a pattern parameter is
        // seeded under `$param<index>` for its synthetic let.
        self.push_tracked_scope();
        let bind_before = self.bindings.len();
        for (index, param) in params.iter().enumerate() {
          let ty = if let Some(ty_id) = param.ty {
            self.body_type(ty_id, true, IssueAt::Expr(*body))
          } else if index == 0 {
            expr_ty.clone()
          } else {
            self.fresh()
          };
          if index == 0
            && let Some(arg) = &return_arg
          {
            self.record_param_transfer(&param.name, ty, std::slice::from_ref(arg), bind_before);
          } else if let Some(scope) = self.scopes.last_mut() {
            scope.insert(param.name.clone(), ty);
          }
        }
        let ret_is_unit = self.is_unit_ty(&ret_ty);
        let body_ty = if ret_is_unit {
          let ty = self.infer_as_unit(*body);
          let unit = self.discard_to_unit(&ty);
          if !unit.is_never() {
            self.expr_types.insert(*body, unit.clone());
          }
          unit
        } else {
          self.infer(*body, Some(&ret_ty))
        };
        // A `return` clause of a handle with no `ctl` operation is
        // an ordinary arrow applied when the handled expression
        // completes: `break`, `continue` and `?` in it would leave
        // the loop or function enclosing the `handle`, which the
        // arrow cannot do (it would emit a plain `break` outside
        // any loop). Reject them like `fn` clause exits; a plain
        // `return` stays the arrow's own return value.
        if !resolved.iter().any(|clause| clause.operation.ctl) {
          self.check_fn_return_clause_exits(*body);
        }
        clause_ends.push(self.facts_snapshot());
        self.pop_tracked_scope();
        if !ret_is_unit {
          let _ = self.assignable(&ret_ty, &body_ty);
        }
        ret_ty
      },
      // S5: a `()`-expected handle with no `return` clause discards
      // the handled expression's value.
      _ if expected.is_some_and(|ty| self.is_unit_ty(ty)) => Type::unit(),
      _ => expr_ty,
    };
    clause_ends.push(before_clauses);
    self.restore_merged_facts(&clause_ends);
    (result, false)
  }

  /// Reports a clause that names more parameters than its operation
  /// passes: the extra ones would be `undefined`.
  fn check_clause_arity(&mut self, clause: &ResolvedClause) {
    let (written, passed) = (clause.params.len(), clause.operation.params.len());
    if written <= passed {
      return;
    }
    let name = &clause.operation.name;
    let types = clause
      .operation
      .params
      .iter()
      .map(Type::print_abbreviated)
      .collect::<Vec<_>>()
      .join(", ");
    self.issues.push(TypeIssue::new(
      TYPE_MISMATCH_CODE,
      format!(
        "handler clause `{name}` has {written} parameters, but the operation `{name}({types})` passes {passed}"
      ),
      IssueAt::Expr(clause.body),
    ));
  }

  /// ADR-0016: `return`, `?`, `break` and `continue` in an `fn`
  /// clause are errors — the clause returns to the operation's
  /// caller, and leaving the `handle` is what `ctl` is for. A
  /// `break`/`continue` whose loop is inside the clause is an
  /// ordinary one, and exits inside a nested closure are that
  /// closure's own. Each offending kind is reported once per
  /// clause, with help toward `ctl`.
  pub(super) fn check_fn_clause_exits(
    &mut self,
    operation: &crate::signatures::OperationSig,
    clause_body: ExprId,
  ) {
    let mut found: BTreeSet<&'static str> = BTreeSet::new();
    self.scan_fn_clause_exits(clause_body, 0, 0, &mut found);
    let name = &operation.name;
    for kind in found {
      let what = match kind {
        "return" => "`return` tries to leave the enclosing function".to_owned(),
        "propagate" => "`?` tries to return from the enclosing function".to_owned(),
        other => format!("`{other}` tries to leave the loop enclosing the `handle`"),
      };
      self.issues.push(TypeIssue::new(
        EFFECT_MISMATCH_CODE,
        format!(
          "{what} from the `fn` clause for operation `{name}`, but an `fn` clause returns to the operation's caller; help: make operation `{name}` a `ctl` operation so its clause runs as code of the enclosing function"
        ),
        IssueAt::Expr(clause_body),
      ));
    }
  }

  /// `break`, `continue` and `?` in the `return` clause of a
  /// handle with no `ctl` operation: the clause is an ordinary
  /// arrow, so leaving the enclosing loop or function from it is
  /// an error (see the call site). A plain `return` is the arrow's
  /// own return value and stays legal.
  pub(super) fn check_fn_return_clause_exits(&mut self, clause_body: ExprId) {
    let mut found: BTreeSet<&'static str> = BTreeSet::new();
    self.scan_fn_clause_exits(clause_body, 0, 0, &mut found);
    found.remove("return");
    for kind in found {
      let what = match kind {
        "propagate" => "`?` tries to return a failure from the enclosing function".to_owned(),
        other => format!("`{other}` tries to leave the loop enclosing the `handle`"),
      };
      self.issues.push(TypeIssue::new(
        EFFECT_MISMATCH_CODE,
        format!(
          "{what} from the `return` clause of a handle with no `ctl` operation, but the clause runs as an ordinary function when the handled expression completes; help: make an operation of the handle a `ctl` operation so its clauses run as code of the enclosing function"
        ),
        IssueAt::Expr(clause_body),
      ));
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind, like the other analysis walks"
  )]
  fn scan_fn_clause_exits(
    &self,
    id: ExprId,
    loop_depth: usize,
    depth: usize,
    found: &mut BTreeSet<&'static str>,
  ) {
    if depth > 512 {
      return;
    }
    let Some(expr) = self.body.exprs.get(id.index()).cloned() else {
      return;
    };
    match expr {
      Expr::Closure { .. }
      | Expr::ImportMeta
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Unsupported { .. } => {},
      Expr::Return(value) => {
        found.insert("return");
        if let Some(value) = value {
          self.scan_fn_clause_exits(value, loop_depth, depth + 1, found);
        }
      },
      Expr::Propagate(arg) => {
        found.insert("propagate");
        self.scan_fn_clause_exits(arg, loop_depth, depth + 1, found);
      },
      Expr::Break =>
        if loop_depth == 0 {
          found.insert("break");
        },
      Expr::Continue =>
        if loop_depth == 0 {
          found.insert("continue");
        },
      Expr::Block { statements, tail } => {
        for stmt in &statements {
          self.scan_fn_clause_stmt(stmt, loop_depth, depth + 1, found);
        }
        if let Some(tail) = tail {
          self.scan_fn_clause_exits(tail, loop_depth, depth + 1, found);
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        match condition {
          super::IfCondition::Expr(c) => {
            self.scan_fn_clause_exits(c, loop_depth, depth + 1, found);
          },
          super::IfCondition::Let { value, .. } => {
            self.scan_fn_clause_exits(value, loop_depth, depth + 1, found);
          },
        }
        self.scan_fn_clause_exits(then_branch, loop_depth, depth + 1, found);
        if let Some(else_branch) = else_branch {
          self.scan_fn_clause_exits(else_branch, loop_depth, depth + 1, found);
        }
      },
      Expr::Match { subject, arms } => {
        self.scan_fn_clause_exits(subject, loop_depth, depth + 1, found);
        for arm in &arms {
          if let Some(guard) = arm.guard {
            self.scan_fn_clause_exits(guard, loop_depth, depth + 1, found);
          }
          self.scan_fn_clause_exits(arm.body, loop_depth, depth + 1, found);
        }
      },
      Expr::Handle { expr, clauses } => {
        self.scan_fn_clause_exits(expr, loop_depth, depth + 1, found);
        for clause in &clauses {
          let inner = match clause {
            HandlerClause::Operation { body, .. } | HandlerClause::Return { body, .. } => *body,
          };
          self.scan_fn_clause_exits(inner, loop_depth, depth + 1, found);
        }
      },
      Expr::Unsafe(inner) => self.scan_fn_clause_exits(inner, loop_depth, depth + 1, found),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.scan_fn_clause_exits(left, loop_depth, depth + 1, found);
        self.scan_fn_clause_exits(right, loop_depth, depth + 1, found);
      },
      Expr::Unary { arg, .. } | Expr::Try(arg) | Expr::Await(arg) | Expr::Spread(arg) => {
        self.scan_fn_clause_exits(arg, loop_depth, depth + 1, found);
      },
      Expr::Array(elements) | Expr::Tuple(elements) =>
        for e in &elements {
          self.scan_fn_clause_exits(*e, loop_depth, depth + 1, found);
        },
      Expr::Record { fields } =>
        for f in &fields {
          self.scan_fn_clause_exits(f.value(), loop_depth, depth + 1, found);
        },
      Expr::Call { callee, args, .. } => {
        self.scan_fn_clause_exits(callee, loop_depth, depth + 1, found);
        for arg in args {
          match arg {
            CallArg::Positional(value) | CallArg::Spread(value) | CallArg::Named { value, .. } => {
              self.scan_fn_clause_exits(value, loop_depth, depth + 1, found);
            },
          }
        }
      },
      Expr::New { callee, args } => {
        self.scan_fn_clause_exits(callee, loop_depth, depth + 1, found);
        for arg in &args {
          self.scan_fn_clause_exits(*arg, loop_depth, depth + 1, found);
        }
      },
      Expr::Index { object, index } => {
        self.scan_fn_clause_exits(object, loop_depth, depth + 1, found);
        self.scan_fn_clause_exits(index, loop_depth, depth + 1, found);
      },
      Expr::Member { object, .. } => {
        self.scan_fn_clause_exits(object, loop_depth, depth + 1, found);
      },
      Expr::Template { exprs, tag, .. } => {
        if let Some(tag) = tag {
          self.scan_fn_clause_exits(tag, loop_depth, depth + 1, found);
        }
        for e in &exprs {
          self.scan_fn_clause_exits(*e, loop_depth, depth + 1, found);
        }
      },
      Expr::Range { start, end, .. } => {
        self.scan_fn_clause_exits(start, loop_depth, depth + 1, found);
        self.scan_fn_clause_exits(end, loop_depth, depth + 1, found);
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(component) = tag {
          self.scan_fn_clause_exits(component, loop_depth, depth + 1, found);
        }
        for a in &attributes {
          self.scan_fn_clause_exits(a.value(), loop_depth, depth + 1, found);
        }
        for c in &children {
          self.scan_fn_clause_exits(*c, loop_depth, depth + 1, found);
        }
      },
    }
  }

  fn scan_fn_clause_stmt(
    &self,
    stmt: &togi_hir::Statement,
    loop_depth: usize,
    depth: usize,
    found: &mut BTreeSet<&'static str>,
  ) {
    match stmt {
      togi_hir::Statement::Let {
        init, else_block, ..
      } => {
        self.scan_fn_clause_exits(*init, loop_depth, depth + 1, found);
        if let Some(id) = else_block {
          self.scan_fn_clause_exits(*id, loop_depth, depth + 1, found);
        }
      },
      togi_hir::Statement::Assign { target, value, .. } => {
        self.scan_fn_clause_exits(*target, loop_depth, depth + 1, found);
        self.scan_fn_clause_exits(*value, loop_depth, depth + 1, found);
      },
      togi_hir::Statement::Expr(expr) => {
        self.scan_fn_clause_exits(*expr, loop_depth, depth + 1, found);
      },
      togi_hir::Statement::Return(value) => {
        found.insert("return");
        if let Some(value) = value {
          self.scan_fn_clause_exits(*value, loop_depth, depth + 1, found);
        }
      },
      togi_hir::Statement::Break =>
        if loop_depth == 0 {
          found.insert("break");
        },
      togi_hir::Statement::Continue =>
        if loop_depth == 0 {
          found.insert("continue");
        },
      togi_hir::Statement::For { iterable, body, .. } => {
        match iterable {
          super::ForIterable::Expr(id) => {
            self.scan_fn_clause_exits(*id, loop_depth, depth + 1, found);
          },
          super::ForIterable::Range { start, end, .. } => {
            self.scan_fn_clause_exits(*start, loop_depth, depth + 1, found);
            self.scan_fn_clause_exits(*end, loop_depth, depth + 1, found);
          },
        }
        self.scan_fn_clause_exits(*body, loop_depth + 1, depth + 1, found);
      },
      togi_hir::Statement::While { condition, body } => {
        match condition {
          super::IfCondition::Expr(id) => {
            self.scan_fn_clause_exits(*id, loop_depth, depth + 1, found);
          },
          super::IfCondition::Let { value, .. } => {
            self.scan_fn_clause_exits(*value, loop_depth, depth + 1, found);
          },
        }
        self.scan_fn_clause_exits(*body, loop_depth + 1, depth + 1, found);
      },
      togi_hir::Statement::LocalFn { .. } | togi_hir::Statement::Unsupported { .. } => {},
    }
  }

  /// ADR-0016 clause check for an `fn` operation clause, run once the
  /// whole body is inferred: the effects the clause performed directly
  /// (see [`FnClauseTracker`]) must not include `Async` unless the
  /// operation declares it, a `ctl` effect no `handle` inside the
  /// clause handles, or a declared effect variable, which may stand
  /// for either. `Js` and outer `fn` effects need no declaration: they
  /// join the row of the function containing the `handle`.
  pub(super) fn check_fn_clause_effects(&mut self, check: FnClauseCheck) {
    let FnClauseCheck {
      tracker,
      operation,
      body,
    } = check;
    let async_decl = DeclKey::core("Async");
    let mut performed: Vec<EffectApp> = tracker
      .performed
      .into_iter()
      .filter_map(|(app, handled_inner)| (!handled_inner).then_some(app))
      .collect();
    let mut params: BTreeSet<String> = BTreeSet::new();
    for (var, handled_inner) in tracker.performed_vars {
      let row = self.resolve_row(&EffectRow {
        effects: Vec::new(),
        vars: vec![var],
      });
      performed.extend(
        row
          .effects
          .into_iter()
          .filter(|app| !handled_inner.contains(&app.decl)),
      );
      for var in row.vars {
        if let EffectVar::Param { name, .. } = var {
          params.insert(name);
        }
      }
    }
    let name = &operation.name;
    let mut messages: BTreeSet<String> = BTreeSet::new();
    if performed.iter().any(|app| app.decl == async_decl)
      && !operation.effects.contains_decl(&async_decl)
    {
      messages.insert(format!(
        "the `fn` clause for operation `{name}` performs `Async`, but operation `{name}` does not declare it; help: add `with Async` to operation `{name}`"
      ));
    }
    for app in &performed {
      if !app.is_native() && crate::signatures::effect_has_ctl(self.db, self.package, &app.decl) {
        messages.insert(format!(
          "the `fn` clause for operation `{name}` performs the `ctl` effect `{}`; help: make operation `{name}` a `ctl` operation so its clause runs as code of the enclosing function",
          app.name
        ));
      }
    }
    for param in params {
      messages.insert(format!(
        "the `fn` clause for operation `{name}` performs the effect variable `{param}`, which may stand for `Async` or a `ctl` effect; help: make operation `{name}` a `ctl` operation so its clause runs as code of the enclosing function"
      ));
    }
    for message in messages {
      self.issues.push(TypeIssue::new(
        EFFECT_MISMATCH_CODE,
        message,
        IssueAt::Expr(body),
      ));
    }
  }

  /// Captures every per-binding fact carried by `expr` against the
  /// live scopes and `binding_facts` in effect right now.
  fn capture_op_arg(&mut self, expr: ExprId, named: Option<String>, spread: bool) -> CapturedOpArg {
    CapturedOpArg {
      named,
      spread,
      taint: self.value_taint_entries(expr),
      fn_alias: self.fn_alias_entries(expr),
      genuine: self.init_genuine_extern(expr).unwrap_or(false),
      provenance: self.init_provenance(expr),
    }
  }

  /// Records an operation call's live argument facts onto the
  /// innermost enclosing `handle` frame in this function frame that
  /// handles `decl` (stopping at closure boundaries and respecting
  /// shadowing by inner handlers of the same effect). Literal
  /// array/tuple spreads expand element-wise; non-literal spreads
  /// keep a single flagged entry carrying whole-collection facts.
  pub(super) fn record_handled_op_call(
    &mut self,
    decl: &DeclKey,
    operation: &str,
    arg_refs: &[ArgRef],
  ) {
    let target_frame = self.effect_frames.last().and_then(|frame| {
      frame
        .handled
        .iter()
        .enumerate()
        .rev()
        .find_map(|(idx, set)| set.contains(decl).then_some(idx))
    });
    let Some(frame_idx) = target_frame else {
      return;
    };
    let mut captured: Vec<CapturedOpArg> = Vec::new();
    for arg in arg_refs {
      if arg.spread {
        match self.body.exprs.get(arg.expr.index()).cloned() {
          Some(Expr::Array(elems) | Expr::Tuple(elems))
            if elems
              .iter()
              .all(|elem| !matches!(self.body.exprs.get(elem.index()), Some(Expr::Spread(_)))) =>
            for elem in elems {
              captured.push(self.capture_op_arg(elem, None, false));
            },
          _ => captured.push(self.capture_op_arg(arg.expr, None, true)),
        }
      } else {
        captured.push(self.capture_op_arg(arg.expr, arg.named.clone(), false));
      }
    }
    if let Some(frame) = self.effect_frames.last_mut()
      && let Some(slot) = frame.op_calls.get_mut(frame_idx)
    {
      slot
        .entry((decl.clone(), operation.to_owned()))
        .or_default()
        .push(captured);
    }
  }

  /// Maps captured call-site arguments onto each parameter of an
  /// operation clause, by positional index or parameter name. An
  /// unexpanded spread contributes to its own positional slot and
  /// stops positional mapping for later arguments in that call
  /// (named arguments still map by name).
  fn op_param_facts(
    calls: &[Vec<CapturedOpArg>],
    params: &[togi_hir::Param],
  ) -> Vec<Vec<CapturedOpArg>> {
    let names: Vec<&str> = params.iter().map(|param| param.name.as_str()).collect();
    let mut out: Vec<Vec<CapturedOpArg>> = vec![Vec::new(); params.len()];
    for call in calls {
      let mut positional = 0_usize;
      let mut after_spread = false;
      for arg in call {
        if let Some(key) = arg.named.as_deref() {
          if let Some(index) = names.iter().position(|name| *name == key) {
            out[index].push(arg.clone());
          }
          continue;
        }
        if !after_spread && positional < out.len() {
          out[positional].push(arg.clone());
        }
        if arg.spread {
          after_spread = true;
        } else {
          positional += 1;
        }
      }
    }
    out
  }

  /// Records one clause parameter binding and transfers every fact
  /// from `sources` (the captured call-site values it can receive,
  /// U5 (a)): taint and fn-alias may-union slot-wise,
  /// genuine-extern evidence and dep provenance must-agree —
  /// the same aggregation `restore_merged_facts` applies at
  /// branch merges — through the unified writer core.
  fn record_param_transfer(
    &mut self,
    name: &str,
    ty: Type,
    sources: &[CapturedOpArg],
    before: usize,
  ) {
    let mut taint: BTreeMap<TaintSlot, JsConversion> = BTreeMap::new();
    let mut aliases: BTreeMap<TaintSlot, ItemId> = BTreeMap::new();
    let mut genuine = !sources.is_empty();
    let mut provs: Vec<Option<ExternProvenance>> = Vec::new();
    for source in sources {
      for (slot, kind) in &source.taint {
        taint.entry(slot.clone()).or_insert(*kind);
      }
      for (slot, item) in &source.fn_alias {
        aliases.entry(slot.clone()).or_insert(*item);
      }
      genuine = genuine && source.genuine;
      provs.push(source.provenance.clone());
    }
    let prov = match provs.first() {
      Some(first) if provs.iter().all(|candidate| candidate == first) => first.clone(),
      _ => None,
    };
    // No pattern arena entry exists for the seeded name itself
    // (plain name, or `$param<index>` ahead of the synthetic
    // destructuring `let`); consumers read a binding's recorded
    // pattern through `patterns.get`, which yields `None` at this
    // sentinel index (never a `let` pattern shape).
    self.record_binding(name, ty, PatternId(u32::MAX));
    let taint_entries: Vec<(TaintSlot, JsConversion)> = taint.into_iter().collect();
    let alias_entries: Vec<(TaintSlot, ItemId)> = aliases.into_iter().collect();
    self.apply_name_facts(name, &taint_entries, &alias_entries, genuine, prov, before);
  }

  pub(super) fn infer_pipe(
    &mut self,
    pipe_id: ExprId,
    left: ExprId,
    right: ExprId,
    expected: Option<&Type>,
  ) -> Type {
    let right_expr = self.body.exprs.get(right.index()).cloned();
    if let Some(Expr::Call {
      callee,
      args,
      type_args,
      ..
    }) = right_expr
    {
      let mut arg_refs = vec![ArgRef {
        expr: left,
        named: None,
        spread: false,
      }];
      for arg in &args {
        arg_refs.push(match arg {
          CallArg::Positional(id) => ArgRef {
            expr: *id,
            named: None,
            spread: false,
          },
          CallArg::Named { key, value: _ } => ArgRef {
            expr: match arg {
              CallArg::Named { value, .. } => *value,
              _ => left,
            },
            named: Some(key.clone()),
            spread: false,
          },
          CallArg::Spread(id) => ArgRef {
            expr: *id,
            named: None,
            spread: true,
          },
        });
      }
      let result = self.apply_call(right, callee, &arg_refs, &type_args, expected);
      if self.call_definitely_async(right) {
        self.pending_async.insert(pipe_id);
      }
      return result;
    }
    let arg_refs = [ArgRef {
      expr: left,
      named: None,
      spread: false,
    }];
    let result = self.apply_call(right, right, &arg_refs, &[], expected);
    if self.call_definitely_async(right) {
      self.pending_async.insert(pipe_id);
    }
    result
  }
}
