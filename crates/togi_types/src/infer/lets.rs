use super::{
  BTreeMap,
  BTreeSet,
  Body,
  CallArg,
  Checker,
  Expr,
  ExprId,
  HirTypeId,
  IfCondition,
  IssueAt,
  Item,
  ItemId,
  PatternId,
  RecordField,
  Statement,
  Type,
  expr::JsConversion,
  pattern_names,
};

impl Checker<'_> {
  pub(super) fn process_let_stmt(
    &mut self,
    pattern: PatternId,
    init: ExprId,
    ty: Option<HirTypeId>,
    else_block: Option<ExprId>,
  ) {
    let annotation = ty.map(|ty_id| self.body_type(ty_id, false, IssueAt::BodyType(ty_id)));
    // Taint is decided against the bindings in effect before this
    // `let` (an alias chain reads the previous binding of a name),
    // while the binding indices it marks are those recorded by
    // the `bind_pattern` below. Entries are slot-wise: a record
    // literal taints only its tainted fields, so a sibling clean
    // field stays callable.
    let taint_entries = self.value_taint_entries(init);
    let alias_entries = self.fn_alias_entries(init);
    // Genuine-extern provenance, decided against the same
    // pre-`let` bindings, per bound name through its pattern
    // selector: a binding initialized from a member access/call
    // on a non-genuine receiver is itself non-genuine, so
    // extracting `g.take` into `let h` cannot launder an
    // as-cast allowance through `h(...)`.
    let pattern_genuines = self.pattern_genuines(init, pattern, false);
    let pattern_provenances = self.pattern_provenances(init, pattern);
    if let Some(else_id) = else_block {
      // #47: the `else` block must diverge. Inferring it against
      // `Never` only catches a tail *value*; a block that falls
      // through (statements only, or empty) types as `()` and used
      // to pass, binding the guarded names from a failed match.
      let issues_before = self.issues.len();
      let else_ty = self.infer(else_id, Some(&Type::never()));
      if !self.expr_diverges(else_id, 0) && self.issues.len() == issues_before {
        self.mismatch(IssueAt::Expr(else_id), &Type::never(), &else_ty);
      }
    }
    let subject = if let Some(ann) = &annotation {
      self.infer(init, Some(ann));
      ann.clone()
    } else {
      let subject = self.infer(init, None);
      self.pattern_subject(init, subject, [pattern])
    };
    let before = self.bindings.len();
    self.bind_pattern(pattern, &subject);
    if self.explain {
      self.mark_closure_binding(pattern, init);
    }
    if annotation.is_some() {
      for index in before .. self.bindings.len() {
        self.annotated_bindings.insert(index);
      }
    }
    // One shared transfer for every bound name: a plain bind
    // copies source slots slot-for-slot; a destructuring bind
    // (single or many, shorthand or renamed) takes the source
    // entry reaching its selector as its own Whole taint/alias,
    // and its genuine-extern provenance is recorded (false when
    // there is no positive evidence).
    self.apply_pattern_facts(
      pattern,
      &taint_entries,
      &alias_entries,
      &pattern_genuines,
      &pattern_provenances,
      before,
    );
    if self.param_patterns.contains(&pattern) {
      self.check_refutable_parameter(pattern, &subject);
    } else if else_block.is_none() {
      // Soundness (owner-approved): a plain `let` pattern must match
      // every value of its type — a refutable pattern would bind
      // `undefined` on mismatch. `let … else` (above) and `match`
      // handle the failing case explicitly.
      self.check_refutable_let(pattern, &subject);
    }
  }

  /// Whether expression `id` cannot complete normally (#47):
  /// it types as `Never`, or it is a `return`/`break`/`continue`
  /// form, a block one of whose statements (or tail) diverges, an
  /// `if` whose both branches diverge, or a `match` whose arms
  /// all diverge. Anything else falls through.
  pub(super) fn expr_diverges(&self, id: ExprId, depth: usize) -> bool {
    if depth > 64 {
      return false;
    }
    // A match is gated on proven exhaustiveness below, ahead of
    // the `Never` shortcut: a non-exhaustive match whose arms all
    // diverge currently joins to `Never`, but it does not diverge
    // as a proven-exhaustive match does.
    if matches!(self.body.exprs.get(id.index()), Some(Expr::Match { .. }))
      && !self.exhaustive_matches.contains(&id)
    {
      return false;
    }
    match self.body.exprs.get(id.index()) {
      Some(Expr::Return(_) | Expr::Break | Expr::Continue) => true,
      Some(Expr::Block { statements, tail }) =>
        statements
          .iter()
          .any(|statement| self.stmt_diverges(statement, depth + 1))
          || tail.is_some_and(|tail| self.expr_diverges(tail, depth + 1)),
      Some(Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
      }) =>
        self.expr_diverges(*then_branch, depth + 1) && self.expr_diverges(*else_branch, depth + 1),
      // An `if` without `else` falls through when the condition is
      // false even though its type is the then-branch's (`Never`
      // when that branch diverges), so it never diverges here.
      Some(Expr::If { .. }) => false,
      // A non-exhaustive match falls through (or throws at runtime
      // via codegen's guard), so only a proven-exhaustive match
      // whose arms all diverge itself diverges.
      Some(Expr::Match { arms, .. }) =>
        self.exhaustive_matches.contains(&id)
          && !arms.is_empty()
          && arms
            .iter()
            .all(|arm| self.expr_diverges(arm.body, depth + 1)),
      // Structural forms are settled above; any other expression
      // diverges exactly when it was typed `Never` (a `panic`-shaped
      // call, a `throw`, …). The type alone must not decide the
      // structural forms: an `if` without `else` typing as `Never`
      // does not diverge, and trusting it would type a following
      // tail unreachable.
      _ => self
        .expr_types
        .get(&id)
        .is_some_and(|ty| self.resolve(ty).is_never()),
    }
  }

  pub(super) fn stmt_diverges(&self, statement: &Statement, depth: usize) -> bool {
    match statement {
      Statement::Return(_) | Statement::Break | Statement::Continue => true,
      Statement::Expr(id) => self.expr_diverges(*id, depth),
      _ => false,
    }
  }

  fn unsafe_taint_any(
    &mut self,
    ids: &[ExprId],
    in_unsafe: bool,
    depth: usize,
  ) -> Option<JsConversion> {
    for id in ids {
      if let Some(kind) = self.unsafe_taint_in(*id, in_unsafe, depth) {
        return Some(kind);
      }
    }
    None
  }

  #[allow(clippy::too_many_lines, reason = "one arm per expression kind")]
  pub(super) fn unsafe_taint_in(
    &mut self,
    id: ExprId,
    in_unsafe: bool,
    depth: usize,
  ) -> Option<JsConversion> {
    if depth > 256 {
      return None;
    }
    match self.body.exprs.get(id.index())?.clone() {
      Expr::Unsafe(inner) => self.unsafe_taint_in(inner, true, depth + 1),
      Expr::Path(_) => {
        let kind = self.js_conversion_kind(id)?;
        if in_unsafe && kind.is_unchecked() {
          Some(kind)
        } else {
          None
        }
      },
      Expr::Name(name) => self.unsafe_tainted_kind(&name),
      Expr::Closure { body, .. } => self.unsafe_taint_in(body, in_unsafe, depth + 1),
      Expr::Block { statements, tail } => {
        for statement in &statements {
          if let Some(kind) = self.unsafe_taint_in_statement(statement, in_unsafe, depth + 1) {
            return Some(kind);
          }
        }
        tail.and_then(|tail| self.unsafe_taint_in(tail, in_unsafe, depth + 1))
      },
      Expr::Call { callee, args, .. } => {
        if let Some(kind) = self.unsafe_taint_in(callee, in_unsafe, depth + 1) {
          return Some(kind);
        }
        if let Some(kind) = self.module_fn_return_taint(callee) {
          return Some(kind);
        }
        for arg in &args {
          let arg_id = match arg {
            CallArg::Positional(arg_id)
            | CallArg::Named { value: arg_id, .. }
            | CallArg::Spread(arg_id) => *arg_id,
          };
          if let Some(kind) = self.unsafe_taint_in(arg_id, in_unsafe, depth + 1) {
            return Some(kind);
          }
        }
        None
      },
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        self.unsafe_taint_any(&[left, right], in_unsafe, depth + 1),
      Expr::Range { start, end, .. } => self.unsafe_taint_any(&[start, end], in_unsafe, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Spread(arg)
      | Expr::Propagate(arg)
      | Expr::Try(arg)
      | Expr::Await(arg) => self.unsafe_taint_in(arg, in_unsafe, depth + 1),
      // Field-sensitive: a member/index read takes the taint of
      // its from-root slot (or the whole binding), not the whole
      // container's taint — a record with one tainted field does
      // not taint reads of its clean fields. A slot holding a
      // same-module function whose return is tainted reads as
      // that function's return taint.
      Expr::Member { .. } | Expr::Index { .. } => self
        .chain_taint(id, depth + 1)
        .or_else(|| self.module_fn_return_taint(id)),
      Expr::Array(elems) | Expr::Tuple(elems) =>
        self.unsafe_taint_any(&elems, in_unsafe, depth + 1),
      Expr::Record { fields } => {
        for field in &fields {
          let value = match field {
            RecordField::Field { value, .. } => *value,
            RecordField::Spread(spread) => *spread,
          };
          if let Some(kind) = self.unsafe_taint_in(value, in_unsafe, depth + 1) {
            return Some(kind);
          }
        }
        None
      },
      Expr::Template { exprs, tag, .. } => self.unsafe_taint_any(
        &tag.iter().chain(exprs.iter()).copied().collect::<Vec<_>>(),
        in_unsafe,
        depth + 1,
      ),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          IfCondition::Expr(cond) => self.unsafe_taint_in(cond, in_unsafe, depth + 1),
          IfCondition::Let { value, .. } => self.unsafe_taint_in(value, in_unsafe, depth + 1),
        };
        in_condition
          .or_else(|| self.unsafe_taint_in(then_branch, in_unsafe, depth + 1))
          .or_else(|| {
            else_branch.and_then(|else_id| self.unsafe_taint_in(else_id, in_unsafe, depth + 1))
          })
      },
      Expr::Match { subject, arms } => {
        if let Some(kind) = self.unsafe_taint_in(subject, in_unsafe, depth + 1) {
          return Some(kind);
        }
        for arm in arms {
          if let Some(guard) = arm.guard
            && let Some(kind) = self.unsafe_taint_in(guard, in_unsafe, depth + 1)
          {
            return Some(kind);
          }
          if let Some(kind) = self.unsafe_taint_in(arm.body, in_unsafe, depth + 1) {
            return Some(kind);
          }
        }
        None
      },
      Expr::Handle { expr, clauses } => {
        if let Some(kind) = self.unsafe_taint_in(expr, in_unsafe, depth + 1) {
          return Some(kind);
        }
        for clause in clauses {
          let body = match clause {
            togi_hir::HandlerClause::Operation { body, .. }
            | togi_hir::HandlerClause::Return { body, .. } => body,
          };
          if let Some(kind) = self.unsafe_taint_in(body, in_unsafe, depth + 1) {
            return Some(kind);
          }
        }
        None
      },
      Expr::New { callee, args } => self
        .unsafe_taint_in(callee, in_unsafe, depth + 1)
        .or_else(|| self.unsafe_taint_any(&args, in_unsafe, depth + 1)),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        let in_tag = match tag {
          togi_hir::JsxTag::Component(tag_expr) =>
            self.unsafe_taint_in(tag_expr, in_unsafe, depth + 1),
          togi_hir::JsxTag::Intrinsic(_) | togi_hir::JsxTag::Fragment => None,
        };
        if let Some(kind) = in_tag {
          return Some(kind);
        }
        for attribute in attributes {
          if let Some(kind) = self.unsafe_taint_in(attribute.value(), in_unsafe, depth + 1) {
            return Some(kind);
          }
        }
        self.unsafe_taint_any(&children, in_unsafe, depth + 1)
      },
      Expr::Return(value) =>
        value.and_then(|value| self.unsafe_taint_in(value, in_unsafe, depth + 1)),
      _ => None,
    }
  }

  fn unsafe_taint_in_statement(
    &mut self,
    statement: &Statement,
    in_unsafe: bool,
    depth: usize,
  ) -> Option<JsConversion> {
    match statement {
      Statement::Let {
        init, else_block, ..
      } => self
        .unsafe_taint_in(*init, in_unsafe, depth)
        .or_else(|| else_block.and_then(|id| self.unsafe_taint_in(id, in_unsafe, depth))),
      Statement::Assign { target, value, .. } =>
        self.unsafe_taint_any(&[*target, *value], in_unsafe, depth),
      Statement::Expr(id)
      | Statement::Return(Some(id))
      | Statement::LocalFn { definition: id, .. } => self.unsafe_taint_in(*id, in_unsafe, depth),
      Statement::For { iterable, body, .. } => {
        let in_iterable = match iterable {
          togi_hir::ForIterable::Range { start, end, .. } =>
            self.unsafe_taint_any(&[*start, *end], in_unsafe, depth),
          togi_hir::ForIterable::Expr(id) => self.unsafe_taint_in(*id, in_unsafe, depth),
        };
        in_iterable.or_else(|| self.unsafe_taint_in(*body, in_unsafe, depth))
      },
      Statement::While { condition, body } => {
        let in_condition = match condition {
          IfCondition::Expr(id) => self.unsafe_taint_in(*id, in_unsafe, depth),
          IfCondition::Let { value, .. } => self.unsafe_taint_in(*value, in_unsafe, depth),
        };
        in_condition.or_else(|| self.unsafe_taint_in(*body, in_unsafe, depth))
      },
      Statement::Return(None)
      | Statement::Break
      | Statement::Continue
      | Statement::Unsupported { .. } => None,
    }
  }

  // Cross-body taint scan: module-level `let`s and same-module
  // functions returning an unchecked conversion cannot be seen
  // through this checker's scopes/bindings (they live in other
  // items' bodies), so they are scanned syntactically, tracking
  // sequential `let`/assignment updates within each scanned body.
  // `depth` bounds expression nesting within one body; `hop`
  // bounds crossings between bodies (cycles included).

  /// The unchecked-conversion kind a module-level `let name`
  /// binding derives from: the union (may-analysis) over every
  /// write to that binding anywhere in the module — the defining
  /// top-level `let`, assignments in top-level bodies (including
  /// nested conditional blocks), and assignments inside function
  /// and closure bodies where `name` is not locally bound. A
  /// clean may-write never clears another write's taint; the
  /// binding is clean only when every write to it is clean.
  pub(super) fn module_binding_taint(&self, name: &str) -> Option<JsConversion> {
    self.module_binding_taint_depth(name, 0)
  }

  fn module_binding_taint_depth(&self, name: &str, hop: usize) -> Option<JsConversion> {
    if hop > 16 {
      return None;
    }
    // Memoized module-wide by remaining hop budget through the
    // salsa query (taint is monotone in budget), so every body
    // in the module shares one computation per (name, budget)
    // instead of recomputing per checked body — the per-body
    // checker lifecycle previously discarded the cache at every
    // item boundary.
    super::queries::module_binding_taint_q(
      self.db,
      self.package,
      self.file,
      name.to_owned(),
      u32::try_from(16 - hop).unwrap_or(0),
    )
  }

  pub(super) fn compute_module_binding_taint(
    &self,
    name: &str,
    hop: usize,
  ) -> Option<JsConversion> {
    // Only a name a top-level `let` actually binds can be a
    // module binding with may-writes; anything else (function
    // names, unknowns) is clean here without scanning function
    // bodies — keeping this body's salsa dependencies off every
    // other item's body unless a module `let` is in play.
    if !self.module_let_binds(name) {
      return None;
    }
    let mut found: Option<JsConversion> = None;
    for item in &self.tree.items {
      let (id, module_top) = match item {
        Item::TopLevel(top) => (top.id, true),
        Item::Function(function) => (function.id, false),
        Item::ExportDefault(default) => (default.id, false),
        _ => continue,
      };
      let body = togi_hir::function_body(self.db, self.file, id);
      let mut locals: BTreeMap<String, Option<JsConversion>> = BTreeMap::new();
      let mut bound: BTreeSet<String> = BTreeSet::new();
      for param in &body.params {
        locals.insert(param.name.clone(), None);
        bound.insert(param.name.clone());
        if let Some(pattern) = param.pattern {
          for bound_name in pattern_names(body, pattern) {
            locals.insert(bound_name.clone(), None);
            bound.insert(bound_name);
          }
        }
      }
      self.collect_module_writes_stmts(
        body,
        &body.statements,
        name,
        module_top,
        &mut locals,
        &mut bound,
        hop + 1,
        &mut found,
      );
      if found.is_none()
        && let Some(tail) = body.tail
      {
        self.collect_module_writes_expr(
          body,
          tail,
          name,
          &mut locals,
          &mut bound,
          hop + 1,
          &mut found,
          0,
        );
      }
      if found.is_some() {
        return found;
      }
    }
    found
  }

  /// Walks one scanned body's statements sequentially (the same
  /// local-taint simulation as `scan_stmt_taint`, plus lexical
  /// bound-name tracking), recording the first tainted write to
  /// the module binding `name` in `found`. `module_top` marks
  /// the outermost statement list of a top-level item, whose
  /// `let`s define (not shadow) module bindings.
  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one walk over a scanned body, one arm per statement kind"
  )]
  fn collect_module_writes_stmts(
    &self,
    body: &Body,
    statements: &[Statement],
    name: &str,
    module_top: bool,
    locals: &mut BTreeMap<String, Option<JsConversion>>,
    bound: &mut BTreeSet<String>,
    hop: usize,
    found: &mut Option<JsConversion>,
  ) {
    for statement in statements {
      if found.is_some() {
        return;
      }
      match statement {
        Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          self.collect_module_writes_expr(body, *init, name, locals, bound, hop, found, 0);
          let taint = self.scan_transfer_taint(body, *init, locals, hop);
          let bound_names = pattern_names(body, *pattern);
          if module_top
            && bound_names.iter().any(|bound_name| bound_name == name)
            && let Some(kind) = taint
          {
            *found = Some(kind);
            return;
          }
          for bound_name in bound_names {
            locals.insert(bound_name.clone(), taint);
            if !module_top {
              bound.insert(bound_name);
            }
          }
          if let Some(else_id) = else_block {
            self.collect_module_writes_expr(body, *else_id, name, locals, bound, hop, found, 0);
          }
        },
        Statement::Assign {
          target,
          operator,
          value,
        } => {
          self.collect_module_writes_expr(body, *value, name, locals, bound, hop, found, 0);
          self.collect_module_writes_expr(body, *target, name, locals, bound, hop, found, 0);
          let taint = self.scan_transfer_taint(body, *value, locals, hop);
          match body.exprs.get(target.index()).cloned() {
            Some(Expr::Name(written)) => {
              let effective = if operator.is_some() {
                locals.get(&written).copied().flatten().or(taint)
              } else {
                taint
              };
              if written == name && !bound.contains(&written) {
                if let Some(kind) = effective {
                  *found = Some(kind);
                  return;
                }
              } else {
                locals.insert(written, effective);
              }
            },
            Some(Expr::Member { .. } | Expr::Index { .. }) => {
              if let Some(kind) = taint
                && let Some(root) = scan_root_name(body, *target)
              {
                if root == name && !bound.contains(&root) {
                  *found = Some(kind);
                  return;
                }
                locals.insert(root, Some(kind));
              }
            },
            _ => {},
          }
        },
        Statement::Expr(id)
        | Statement::Return(Some(id))
        | Statement::LocalFn { definition: id, .. } => {
          self.collect_module_writes_expr(body, *id, name, locals, bound, hop, found, 0);
        },
        Statement::For {
          pattern,
          iterable,
          body: loop_body,
        } => {
          let elem = match iterable {
            togi_hir::ForIterable::Range { start, end, .. } => {
              self.collect_module_writes_expr(body, *start, name, locals, bound, hop, found, 0);
              self.collect_module_writes_expr(body, *end, name, locals, bound, hop, found, 0);
              self
                .scan_expr_taint(body, *start, false, locals, 0, hop)
                .or_else(|| self.scan_expr_taint(body, *end, false, locals, 0, hop))
            },
            togi_hir::ForIterable::Expr(id) => {
              self.collect_module_writes_expr(body, *id, name, locals, bound, hop, found, 0);
              self.scan_expr_taint(body, *id, false, locals, 0, hop)
            },
          };
          let mut inner_locals = locals.clone();
          let mut inner_bound = bound.clone();
          for bound_name in pattern_names(body, *pattern) {
            inner_locals.insert(bound_name.clone(), elem);
            inner_bound.insert(bound_name);
          }
          self.collect_module_writes_expr(
            body,
            *loop_body,
            name,
            &mut inner_locals,
            &mut inner_bound,
            hop,
            found,
            0,
          );
        },
        Statement::While {
          condition,
          body: loop_body,
        } => {
          let mut inner_locals = locals.clone();
          let mut inner_bound = bound.clone();
          match condition {
            IfCondition::Expr(id) => {
              self.collect_module_writes_expr(
                body,
                *id,
                name,
                &mut inner_locals,
                &mut inner_bound,
                hop,
                found,
                0,
              );
            },
            IfCondition::Let { pattern, value } => {
              self.collect_module_writes_expr(
                body,
                *value,
                name,
                &mut inner_locals,
                &mut inner_bound,
                hop,
                found,
                0,
              );
              let taint = self.scan_transfer_taint(body, *value, locals, hop);
              for bound_name in pattern_names(body, *pattern) {
                inner_locals.insert(bound_name.clone(), taint);
                inner_bound.insert(bound_name);
              }
            },
          }
          self.collect_module_writes_expr(
            body,
            *loop_body,
            name,
            &mut inner_locals,
            &mut inner_bound,
            hop,
            found,
            0,
          );
        },
        Statement::Return(None)
        | Statement::Break
        | Statement::Continue
        | Statement::Unsupported { .. } => {},
      }
    }
  }

  /// Recursively walks an expression of a scanned body for writes
  /// to the module binding `name` (nested blocks, conditionals,
  /// loop and handler bodies, closures), with branch-local
  /// clones of the sequential locals/bound state merged back
  /// may-style for names that already existed outside the branch.
  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one walk over a scanned body, one arm per expression kind"
  )]
  fn collect_module_writes_expr(
    &self,
    body: &Body,
    id: ExprId,
    name: &str,
    locals: &mut BTreeMap<String, Option<JsConversion>>,
    bound: &mut BTreeSet<String>,
    hop: usize,
    found: &mut Option<JsConversion>,
    depth: usize,
  ) {
    if found.is_some() || depth > 256 {
      return;
    }
    let Some(expr) = body.exprs.get(id.index()).cloned() else {
      return;
    };
    match expr {
      Expr::Block { statements, tail } => {
        let mut inner_locals = locals.clone();
        let mut inner_bound = bound.clone();
        self.collect_module_writes_stmts(
          body,
          &statements,
          name,
          false,
          &mut inner_locals,
          &mut inner_bound,
          hop,
          found,
        );
        if let Some(tail) = tail {
          self.collect_module_writes_expr(
            body,
            tail,
            name,
            &mut inner_locals,
            &mut inner_bound,
            hop,
            found,
            depth + 1,
          );
        }
        merge_locals_back(locals, &inner_locals);
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let mut cond_locals = locals.clone();
        let mut cond_bound = bound.clone();
        match condition {
          IfCondition::Expr(cond) => {
            self.collect_module_writes_expr(
              body,
              cond,
              name,
              &mut cond_locals,
              &mut cond_bound,
              hop,
              found,
              depth + 1,
            );
          },
          IfCondition::Let { pattern, value } => {
            self.collect_module_writes_expr(
              body,
              value,
              name,
              &mut cond_locals,
              &mut cond_bound,
              hop,
              found,
              depth + 1,
            );
            let taint = self.scan_transfer_taint(body, value, &mut cond_locals, hop);
            for bound_name in pattern_names(body, pattern) {
              cond_locals.insert(bound_name.clone(), taint);
              cond_bound.insert(bound_name);
            }
          },
        }
        merge_locals_back(locals, &cond_locals);
        let mut then_locals = cond_locals.clone();
        let mut then_bound = cond_bound.clone();
        self.collect_module_writes_expr(
          body,
          then_branch,
          name,
          &mut then_locals,
          &mut then_bound,
          hop,
          found,
          depth + 1,
        );
        merge_locals_back(locals, &then_locals);
        if let Some(else_id) = else_branch {
          self.collect_module_writes_expr(
            body,
            else_id,
            name,
            &mut cond_locals,
            &mut cond_bound,
            hop,
            found,
            depth + 1,
          );
          merge_locals_back(locals, &cond_locals);
        }
      },
      Expr::Match { subject, arms } => {
        self.collect_module_writes_expr(body, subject, name, locals, bound, hop, found, depth + 1);
        let subject_taint = self.scan_transfer_taint(body, subject, locals, hop);
        for arm in &arms {
          let mut inner_locals = locals.clone();
          let mut inner_bound = bound.clone();
          for bound_name in pattern_names(body, arm.pattern) {
            inner_locals.insert(bound_name.clone(), subject_taint);
            inner_bound.insert(bound_name);
          }
          if let Some(guard) = arm.guard {
            self.collect_module_writes_expr(
              body,
              guard,
              name,
              &mut inner_locals,
              &mut inner_bound,
              hop,
              found,
              depth + 1,
            );
          }
          self.collect_module_writes_expr(
            body,
            arm.body,
            name,
            &mut inner_locals,
            &mut inner_bound,
            hop,
            found,
            depth + 1,
          );
          merge_locals_back(locals, &inner_locals);
        }
      },
      Expr::Closure {
        params,
        body: inner_body,
        ..
      } => {
        let mut inner_locals = locals.clone();
        let mut inner_bound = bound.clone();
        for param in &params {
          inner_locals.insert(param.name.clone(), None);
          inner_bound.insert(param.name.clone());
          if let Some(pattern) = param.pattern {
            for bound_name in pattern_names(body, pattern) {
              inner_locals.insert(bound_name.clone(), None);
              inner_bound.insert(bound_name);
            }
          }
        }
        self.collect_module_writes_expr(
          body,
          inner_body,
          name,
          &mut inner_locals,
          &mut inner_bound,
          hop,
          found,
          depth + 1,
        );
      },
      Expr::Handle { expr, clauses } => {
        self.collect_module_writes_expr(body, expr, name, locals, bound, hop, found, depth + 1);
        for clause in &clauses {
          let (params, clause_body) = match clause {
            togi_hir::HandlerClause::Operation { params, body, .. }
            | togi_hir::HandlerClause::Return { params, body } => (params, *body),
          };
          let mut inner_locals = locals.clone();
          let mut inner_bound = bound.clone();
          for param in params {
            inner_locals.insert(param.name.clone(), None);
            inner_bound.insert(param.name.clone());
            if let Some(pattern) = param.pattern {
              for bound_name in pattern_names(body, pattern) {
                inner_locals.insert(bound_name.clone(), None);
                inner_bound.insert(bound_name);
              }
            }
          }
          self.collect_module_writes_expr(
            body,
            clause_body,
            name,
            &mut inner_locals,
            &mut inner_bound,
            hop,
            found,
            depth + 1,
          );
        }
      },
      Expr::Call { callee, args, .. } => {
        self.collect_module_writes_expr(body, callee, name, locals, bound, hop, found, depth + 1);
        for arg in &args {
          let arg_id = match arg {
            CallArg::Positional(arg_id)
            | CallArg::Named { value: arg_id, .. }
            | CallArg::Spread(arg_id) => *arg_id,
          };
          self.collect_module_writes_expr(body, arg_id, name, locals, bound, hop, found, depth + 1);
        }
      },
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.collect_module_writes_expr(body, left, name, locals, bound, hop, found, depth + 1);
        self.collect_module_writes_expr(body, right, name, locals, bound, hop, found, depth + 1);
      },
      Expr::Range { start, end, .. } => {
        self.collect_module_writes_expr(body, start, name, locals, bound, hop, found, depth + 1);
        self.collect_module_writes_expr(body, end, name, locals, bound, hop, found, depth + 1);
      },
      Expr::Unary { arg, .. }
      | Expr::Spread(arg)
      | Expr::Propagate(arg)
      | Expr::Try(arg)
      | Expr::Await(arg)
      | Expr::Unsafe(arg)
      | Expr::Member { object: arg, .. } =>
        self.collect_module_writes_expr(body, arg, name, locals, bound, hop, found, depth + 1),
      Expr::Index { object, index } => {
        self.collect_module_writes_expr(body, object, name, locals, bound, hop, found, depth + 1);
        self.collect_module_writes_expr(body, index, name, locals, bound, hop, found, depth + 1);
      },
      Expr::Array(elems) | Expr::Tuple(elems) =>
        for elem in &elems {
          self.collect_module_writes_expr(body, *elem, name, locals, bound, hop, found, depth + 1);
        },
      Expr::Record { fields } =>
        for field in &fields {
          let value = match field {
            RecordField::Field { value, .. } => *value,
            RecordField::Spread(spread) => *spread,
          };
          self.collect_module_writes_expr(body, value, name, locals, bound, hop, found, depth + 1);
        },
      Expr::Template { exprs, tag, .. } =>
        for expr_id in tag.iter().chain(exprs.iter()) {
          self.collect_module_writes_expr(
            body,
            *expr_id,
            name,
            locals,
            bound,
            hop,
            found,
            depth + 1,
          );
        },
      Expr::New { callee, args } => {
        self.collect_module_writes_expr(body, callee, name, locals, bound, hop, found, depth + 1);
        for arg in args {
          self.collect_module_writes_expr(body, arg, name, locals, bound, hop, found, depth + 1);
        }
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(tag_expr) = tag {
          self.collect_module_writes_expr(
            body,
            tag_expr,
            name,
            locals,
            bound,
            hop,
            found,
            depth + 1,
          );
        }
        for attribute in &attributes {
          self.collect_module_writes_expr(
            body,
            attribute.value(),
            name,
            locals,
            bound,
            hop,
            found,
            depth + 1,
          );
        }
        for child in &children {
          self.collect_module_writes_expr(body, *child, name, locals, bound, hop, found, depth + 1);
        }
      },
      Expr::Return(Some(value)) => {
        self.collect_module_writes_expr(body, value, name, locals, bound, hop, found, depth + 1);
      },
      _ => {},
    }
  }

  /// Whether any module-level `let` binds `name` (clean or not).
  pub(super) fn module_let_binds(&self, name: &str) -> bool {
    // Shared across bodies through the salsa query: the full
    // binding-name set is a pure function of the module tree
    // (see `queries.rs`), computed once per file.
    super::queries::module_let_bindings(self.db, self.file).contains(name)
  }

  fn module_fn_return_taint(&self, callee: ExprId) -> Option<JsConversion> {
    let item = self.fn_alias_of_expr(callee)?;
    self.fn_return_taint_depth(item, 0)
  }

  /// The return taint of the same-module function `name`, when no
  /// module-level `let` shadows that name.
  fn scan_named_fn_return(&self, name: &str, hop: usize) -> Option<JsConversion> {
    if self.module_let_binds(name) {
      return None;
    }
    for item in &self.tree.items {
      if let Item::Function(fn_item) = item
        && fn_item.name == name
        && !fn_item.is_method()
      {
        return self.fn_return_taint_depth(fn_item.id, hop);
      }
    }
    None
  }

  /// Whether `item`'s body returns (tail or `return`) a value
  /// deriving from an `unsafe`-wrapped unchecked conversion.
  fn fn_return_taint_depth(&self, item: ItemId, hop: usize) -> Option<JsConversion> {
    if hop > 16 {
      return None;
    }
    // Memoized by remaining hop budget (taint is monotone in
    // budget): a result computed with at least this call's budget
    // is reused. The scan depends only on `item` and the budget
    // (its sequential locals seed from the item's own parameters),
    // never on the call site. A re-entrant call to an item already
    // being scanned carries no taint: the enclosing frame scans
    // the same body with a larger budget, and taint is an
    // existential over those occurrences, so the cut result equals
    // the hop-bounded unfolding. Results computed above a cut are
    // poisoned and never cached (a later top-level call must see
    // the cut item's own occurrences).
    let budget = 16 - hop;
    if let Some((cached_budget, result)) = self.fn_taint_cache.borrow().get(&item).copied()
      && cached_budget >= budget
    {
      return result;
    }
    if !self.fn_taint_in_progress.borrow_mut().insert(item) {
      self.fn_taint_cuts.set(self.fn_taint_cuts.get() + 1);
      return None;
    }
    let cuts_before = self.fn_taint_cuts.get();
    let result = self.compute_fn_return_taint(item, hop);
    self.fn_taint_in_progress.borrow_mut().remove(&item);
    if self.fn_taint_cuts.get() == cuts_before {
      let mut cache = self.fn_taint_cache.borrow_mut();
      let entry = cache.entry(item).or_insert((0, None));
      if budget > entry.0 {
        *entry = (budget, result);
      }
    }
    result
  }

  fn compute_fn_return_taint(&self, item: ItemId, hop: usize) -> Option<JsConversion> {
    let body = togi_hir::function_body(self.db, self.file, item);
    let mut locals: BTreeMap<String, Option<JsConversion>> = BTreeMap::new();
    for param in &body.params {
      locals.insert(param.name.clone(), None);
      if let Some(pattern) = param.pattern {
        for bound in pattern_names(body, pattern) {
          locals.insert(bound, None);
        }
      }
    }
    let mut escaped = None;
    for statement in &body.statements {
      if escaped.is_none() {
        escaped = self.scan_stmt_taint(body, statement, &mut locals, hop + 1);
      }
    }
    if let Some(kind) = escaped {
      return Some(kind);
    }
    body
      .tail
      .and_then(|tail| self.scan_expr_taint(body, tail, false, &mut locals, 0, hop + 1))
  }

  /// The same-module function declaration a scanned-body
  /// reference denotes syntactically: a direct name not shadowed
  /// in `locals`, or a record/array literal field/element
  /// holding it (through `unsafe`/block wrappers).
  fn scan_fn_ref_item(
    &self,
    body: &Body,
    id: ExprId,
    locals: &BTreeMap<String, Option<JsConversion>>,
  ) -> Option<ItemId> {
    self.scan_fn_ref_item_depth(body, id, locals, 0)
  }

  fn scan_fn_ref_item_depth(
    &self,
    body: &Body,
    id: ExprId,
    locals: &BTreeMap<String, Option<JsConversion>>,
    depth: usize,
  ) -> Option<ItemId> {
    if depth > 64 {
      return None;
    }
    match body.exprs.get(id.index())?.clone() {
      Expr::Name(name) =>
        if locals.contains_key(&name) {
          None
        } else {
          self.module_fn_item(&name)
        },
      Expr::Unsafe(inner) => self.scan_fn_ref_item_depth(body, inner, locals, depth + 1),
      Expr::Block {
        tail: Some(tail), ..
      } => self.scan_fn_ref_item_depth(body, tail, locals, depth + 1),
      Expr::Member { object, name } => match body.exprs.get(object.index())?.clone() {
        Expr::Record { fields } => fields.iter().find_map(|field| match field {
          RecordField::Field { key, value } if key == &name =>
            self.scan_fn_ref_item_depth(body, *value, locals, depth + 1),
          _ => None,
        }),
        _ => None,
      },
      Expr::Index { object, .. } => match body.exprs.get(object.index())?.clone() {
        Expr::Array(elems) | Expr::Tuple(elems) => elems
          .iter()
          .find_map(|elem| self.scan_fn_ref_item_depth(body, *elem, locals, depth + 1)),
        _ => None,
      },
      _ => None,
    }
  }

  /// The scan transfer for a stored value: its scanned taint,
  /// or — when the value is a reference to a same-module
  /// function whose return is tainted — that return taint
  /// encoded on the receiving binding, mirroring mainline's
  /// fn-alias entries so a later call through the binding is
  /// seen by the scan.
  fn scan_transfer_taint(
    &self,
    body: &Body,
    id: ExprId,
    locals: &mut BTreeMap<String, Option<JsConversion>>,
    hop: usize,
  ) -> Option<JsConversion> {
    let taint = self.scan_expr_taint(body, id, false, locals, 0, hop);
    taint.or_else(|| {
      self
        .scan_fn_ref_item(body, id, locals)
        .and_then(|item| self.fn_return_taint_depth(item, hop))
    })
  }

  /// Sequential-scan one statement of another body: `let` and
  /// plain-name assignment update `locals` (set/clear), a tainted
  /// member/index store taints its root binding, and a `return`
  /// value's taint is reported.
  fn scan_stmt_taint(
    &self,
    body: &Body,
    statement: &Statement,
    locals: &mut BTreeMap<String, Option<JsConversion>>,
    hop: usize,
  ) -> Option<JsConversion> {
    match statement {
      Statement::Let { pattern, init, .. } => {
        let taint = self.scan_transfer_taint(body, *init, locals, hop);
        for bound in pattern_names(body, *pattern) {
          locals.insert(bound, taint);
        }
        None
      },
      Statement::Assign {
        target,
        operator,
        value,
      } => {
        let taint = self.scan_transfer_taint(body, *value, locals, hop);
        match body.exprs.get(target.index()).cloned() {
          Some(Expr::Name(name)) => {
            let effective = if operator.is_some() {
              locals.get(&name).copied().flatten().or(taint)
            } else {
              taint
            };
            locals.insert(name, effective);
          },
          Some(Expr::Member { .. } | Expr::Index { .. }) => {
            if let Some(kind) = taint
              && let Some(root) = scan_root_name(body, *target)
            {
              locals.insert(root, Some(kind));
            }
          },
          _ => {},
        }
        None
      },
      Statement::Expr(id) => {
        let _ = self.scan_expr_taint(body, *id, false, locals, 0, hop);
        None
      },
      Statement::Return(value) =>
        value.and_then(|id| self.scan_expr_taint(body, id, false, locals, 0, hop)),
      Statement::LocalFn { name, definition } => {
        let taint = self.scan_expr_taint(body, *definition, false, locals, 0, hop);
        locals.insert(name.clone(), taint);
        None
      },
      Statement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        let elem = match iterable {
          togi_hir::ForIterable::Range { start, end, .. } => self
            .scan_expr_taint(body, *start, false, locals, 0, hop)
            .or_else(|| self.scan_expr_taint(body, *end, false, locals, 0, hop)),
          togi_hir::ForIterable::Expr(id) => self.scan_expr_taint(body, *id, false, locals, 0, hop),
        };
        let mut inner = locals.clone();
        for bound in pattern_names(body, *pattern) {
          inner.insert(bound, elem);
        }
        let body_taint = self.scan_expr_taint(body, *loop_body, false, &mut inner, 0, hop);
        // The loop may run: assignments to pre-existing locals
        // merge back may-style, as in mainline.
        merge_locals_back(locals, &inner);
        body_taint
      },
      Statement::While {
        condition,
        body: loop_body,
      } => {
        let mut inner = locals.clone();
        match condition {
          IfCondition::Expr(id) => {
            let _ = self.scan_expr_taint(body, *id, false, &mut inner, 0, hop);
          },
          IfCondition::Let { pattern, value } => {
            let taint = self.scan_transfer_taint(body, *value, &mut inner, hop);
            for bound in pattern_names(body, *pattern) {
              inner.insert(bound, taint);
            }
          },
        }
        let body_taint = self.scan_expr_taint(body, *loop_body, false, &mut inner, 0, hop);
        merge_locals_back(locals, &inner);
        body_taint
      },
      Statement::Break | Statement::Continue | Statement::Unsupported { .. } => None,
    }
  }

  /// Whether expression `id` of another body derives from an
  /// `unsafe`-wrapped unchecked conversion, given the sequential
  /// local taints in `locals` (a present clean entry shadows
  /// module bindings; an absent name falls back to them).
  #[allow(clippy::too_many_lines, reason = "one arm per expression kind")]
  fn scan_expr_taint(
    &self,
    body: &Body,
    id: ExprId,
    in_unsafe: bool,
    locals: &mut BTreeMap<String, Option<JsConversion>>,
    depth: usize,
    hop: usize,
  ) -> Option<JsConversion> {
    if depth > 256 {
      return None;
    }
    let scan = |this: &Self, id: ExprId, locals: &mut BTreeMap<String, Option<JsConversion>>| {
      this.scan_expr_taint(body, id, in_unsafe, locals, depth + 1, hop)
    };
    match body.exprs.get(id.index())?.clone() {
      Expr::Unsafe(inner) => self.scan_expr_taint(body, inner, true, locals, depth + 1, hop),
      Expr::Path(segments) => {
        let kind = syntactic_js_conversion(&segments)?;
        if in_unsafe && kind.is_unchecked() {
          Some(kind)
        } else {
          None
        }
      },
      Expr::Name(name) => locals.get(&name).map_or_else(
        || self.module_binding_taint_depth(&name, hop + 1),
        |taint| *taint,
      ),
      Expr::Closure {
        params,
        body: inner_body,
        ..
      } => {
        let mut inner = locals.clone();
        for param in &params {
          inner.insert(param.name.clone(), None);
          if let Some(pattern) = param.pattern {
            for bound in pattern_names(body, pattern) {
              inner.insert(bound, None);
            }
          }
        }
        self.scan_expr_taint(body, inner_body, in_unsafe, &mut inner, depth + 1, hop)
      },
      Expr::Block { statements, tail } => {
        let mut inner = locals.clone();
        let mut escaped = None;
        for statement in &statements {
          if escaped.is_none() {
            escaped = self.scan_stmt_taint(body, statement, &mut inner, hop);
          }
        }
        let tail_taint = escaped.or_else(|| {
          tail.and_then(|tail| {
            self.scan_expr_taint(body, tail, in_unsafe, &mut inner, depth + 1, hop)
          })
        });
        // Assignments to pre-existing locals inside the block
        // flow out may-style, as in mainline.
        merge_locals_back(locals, &inner);
        tail_taint
      },
      Expr::Call { callee, args, .. } => {
        if let Some(kind) = scan(self, callee, locals) {
          return Some(kind);
        }
        if let Some(Expr::Name(name)) = body.exprs.get(callee.index()).cloned()
          && !locals.contains_key(&name)
          && let Some(kind) = self.scan_named_fn_return(&name, hop + 1)
        {
          return Some(kind);
        }
        if let Some(item) = self.scan_fn_ref_item(body, callee, locals)
          && let Some(kind) = self.fn_return_taint_depth(item, hop + 1)
        {
          return Some(kind);
        }
        for arg in &args {
          let arg_id = match arg {
            CallArg::Positional(arg_id)
            | CallArg::Named { value: arg_id, .. }
            | CallArg::Spread(arg_id) => *arg_id,
          };
          if let Some(kind) = scan(self, arg_id, locals) {
            return Some(kind);
          }
        }
        None
      },
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        scan(self, left, locals).or_else(|| scan(self, right, locals)),
      Expr::Range { start, end, .. } =>
        scan(self, start, locals).or_else(|| scan(self, end, locals)),
      Expr::Unary { arg, .. }
      | Expr::Spread(arg)
      | Expr::Propagate(arg)
      | Expr::Try(arg)
      | Expr::Await(arg)
      | Expr::Member { object: arg, .. } => scan(self, arg, locals),
      Expr::Index { object, index } =>
        scan(self, object, locals).or_else(|| scan(self, index, locals)),
      Expr::Array(elems) | Expr::Tuple(elems) =>
        elems.iter().find_map(|elem| scan(self, *elem, locals)),
      Expr::Record { fields } => {
        for field in &fields {
          let value = match field {
            RecordField::Field { value, .. } => *value,
            RecordField::Spread(spread) => *spread,
          };
          if let Some(kind) = scan(self, value, locals) {
            return Some(kind);
          }
        }
        None
      },
      Expr::Template { exprs, tag, .. } => tag
        .iter()
        .chain(exprs.iter())
        .find_map(|expr| scan(self, *expr, locals)),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let mut cond_locals = locals.clone();
        let in_condition = match condition {
          IfCondition::Expr(cond) => scan(self, cond, &mut cond_locals),
          IfCondition::Let { pattern, value } => {
            let taint = self.scan_transfer_taint(body, value, &mut cond_locals, hop);
            for bound in pattern_names(body, pattern) {
              cond_locals.insert(bound, taint);
            }
            taint
          },
        };
        merge_locals_back(locals, &cond_locals);
        // Each branch runs on a clone of the condition state;
        // its end state merges back may-style, exactly as
        // mainline merges branch taint snapshots — a branch
        // assignment tainting a pre-existing local (the
        // HIGH-4 `if c { x = unsafe { … } }` shape) survives.
        let mut then_locals = cond_locals.clone();
        let then_taint = scan(self, then_branch, &mut then_locals);
        merge_locals_back(locals, &then_locals);
        let else_taint = else_branch.and_then(|else_id| {
          let mut else_locals = cond_locals.clone();
          let taint = scan(self, else_id, &mut else_locals);
          merge_locals_back(locals, &else_locals);
          taint
        });
        in_condition.or(then_taint).or(else_taint)
      },
      Expr::Match { subject, arms } => {
        let subject_taint = scan(self, subject, locals).or_else(|| {
          self
            .scan_fn_ref_item(body, subject, locals)
            .and_then(|item| self.fn_return_taint_depth(item, hop))
        });
        if let Some(kind) = subject_taint
          && arms.is_empty()
        {
          return Some(kind);
        }
        let mut arm_taint = None;
        for arm in &arms {
          let mut inner = locals.clone();
          // Pattern binds inherit the subject taint (transfer
          // site), and arm-end writes merge back may-style.
          for bound in pattern_names(body, arm.pattern) {
            inner.insert(bound, subject_taint);
          }
          if let Some(guard) = arm.guard
            && let Some(kind) = scan(self, guard, &mut inner)
          {
            arm_taint = Some(kind);
          }
          if arm_taint.is_none()
            && let Some(kind) = scan(self, arm.body, &mut inner)
          {
            arm_taint = Some(kind);
          }
          merge_locals_back(locals, &inner);
          if arm_taint.is_some() {
            return arm_taint;
          }
        }
        // A subject taint alone is not the match value's taint
        // unless an arm body carries it (handled above).
        None
      },
      Expr::Handle { expr, clauses } => {
        if let Some(kind) = scan(self, expr, locals) {
          return Some(kind);
        }
        for clause in &clauses {
          let (params, clause_body) = match clause {
            togi_hir::HandlerClause::Operation { params, body, .. }
            | togi_hir::HandlerClause::Return { params, body } => (params, *body),
          };
          let mut inner = locals.clone();
          for param in params {
            inner.insert(param.name.clone(), None);
            if let Some(pattern) = param.pattern {
              for bound in pattern_names(body, pattern) {
                inner.insert(bound, None);
              }
            }
          }
          if let Some(kind) = scan(self, clause_body, &mut inner) {
            return Some(kind);
          }
        }
        None
      },
      Expr::New { callee, args } =>
        scan(self, callee, locals).or_else(|| args.iter().find_map(|arg| scan(self, *arg, locals))),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        let in_tag = match tag {
          togi_hir::JsxTag::Component(tag_expr) => scan(self, tag_expr, locals),
          togi_hir::JsxTag::Intrinsic(_) | togi_hir::JsxTag::Fragment => None,
        };
        if let Some(kind) = in_tag {
          return Some(kind);
        }
        for attribute in &attributes {
          if let Some(kind) = scan(self, attribute.value(), locals) {
            return Some(kind);
          }
        }
        children.iter().find_map(|child| scan(self, *child, locals))
      },
      Expr::Return(value) => value.and_then(|value| scan(self, value, locals)),
      _ => None,
    }
  }
}

/// The built-in collection conversion a written path names,
/// syntactically (no resolution of the scanned body: a user
/// definition shadowing these exact builtin paths would be
/// over-approximated as the conversion).
fn syntactic_js_conversion(segments: &[String]) -> Option<JsConversion> {
  match (
    segments.first().map(String::as_str),
    segments.get(1).map(String::as_str),
    segments.len(),
  ) {
    (Some("Array"), Some("from"), 2) => Some(JsConversion::ArrayFrom),
    (Some("Map"), Some("from"), 2) => Some(JsConversion::MapFrom),
    (Some("Array"), Some("fromJsUnchecked"), 2) => Some(JsConversion::ArrayFromJsUnchecked),
    (Some("Map"), Some("fromJsUnchecked"), 2) => Some(JsConversion::MapFromJsUnchecked),
    _ => None,
  }
}

/// Merges a branch-local sequential-locals end state back into
/// the outer state may-style: names that already existed outside
/// keep a taint any branch end carries; block-local names do not
/// leak. A branch clearing a name never clears its outer taint.
fn merge_locals_back(
  outer: &mut BTreeMap<String, Option<JsConversion>>,
  inner: &BTreeMap<String, Option<JsConversion>>,
) {
  for (name, taint) in inner {
    if outer.contains_key(name)
      && let Some(kind) = taint
    {
      outer.insert(name.clone(), Some(*kind));
    }
  }
}

/// The root binding name under a member/index chain in `body`.
fn scan_root_name(body: &Body, mut target: ExprId) -> Option<String> {
  for _ in 0 .. 64 {
    match body.exprs.get(target.index())?.clone() {
      Expr::Name(name) => return Some(name),
      Expr::Member { object, .. } | Expr::Index { object, .. } => target = object,
      _ => return None,
    }
  }
  None
}
