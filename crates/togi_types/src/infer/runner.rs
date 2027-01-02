use super::{
  BTreeMap,
  BTreeSet,
  BindingType,
  Body,
  BodyTypes,
  CallArg,
  Checker,
  Db,
  DeclKey,
  EFFECT_NAME_CLASH_CODE,
  EffectFrame,
  EffectRow,
  Expr,
  ExprId,
  ForIterable,
  FxHashSet,
  HandlerClause,
  IfCondition,
  IssueAt,
  Item,
  ItemId,
  MAX_DEPTH,
  MISSING_AWAIT_CODE,
  NEEDS_TYPE_ANNOTATION_CODE,
  Package,
  Pattern,
  PatternId,
  RECURSIVE_INFERENCE_CODE,
  RecordField,
  Scope,
  SourceFile,
  Statement,
  Type,
  TypeData,
  TypeIssue,
  UNHANDLED_EFFECT_CODE,
  collect_function_rows,
  contract_impure_form,
  discarded_value_exprs,
  effect_name_clash,
  item_signature,
  pattern_names,
};

impl<'a> Checker<'a> {
  pub(super) fn new(
    db: &'a dyn Db,
    package: Package,
    file: SourceFile,
    item: ItemId,
    body: &Body,
  ) -> Self {
    let tree = togi_hir::module_item_tree(db, file);
    let signature = item_signature(db, package, file, item).clone();
    let resolved = togi_hir::resolve_body(db, package, file, item);
    let is_function_item = matches!(tree.items.get(item.index()), Some(Item::Function(_)));
    let include_item_tail = signature.return_type.is_none() && is_function_item;
    let include_flexible_tail =
      is_function_item && signature.return_type.is_none() && body.is_block;
    Self {
      db,
      package,
      file,
      item_id: item,
      body: body.clone(),
      tree,
      signature,
      resolved_exprs: resolved.exprs.iter().cloned().collect(),
      resolved_patterns: resolved.patterns.iter().cloned().collect(),
      expr_candidates: resolved.expr_candidates.iter().cloned().collect(),
      pattern_candidates: resolved.pattern_candidates.iter().cloned().collect(),
      write_roots: resolved.write_roots.iter().cloned().collect(),
      expr_choices: BTreeMap::new(),
      pattern_choices: BTreeMap::new(),
      exhaustive_matches: BTreeSet::new(),
      propagates: BTreeMap::new(),
      propagate_checks: Vec::new(),
      deferred: Vec::new(),
      param_var_locations: BTreeMap::new(),
      invalid_spreads_reported: FxHashSet::default(),
      extern_vars: FxHashSet::default(),
      pattern_nesting: 0,
      intrinsic_calls: BTreeMap::new(),
      some_payloads: BTreeMap::new(),
      decode_calls: BTreeMap::new(),
      method_calls: BTreeMap::new(),
      method_values: BTreeMap::new(),
      useful_active: FxHashSet::default(),
      subs: BTreeMap::new(),
      next_var: 0,
      row_subs: BTreeMap::new(),
      next_row_var: 0,
      instantiate_row_vars: BTreeMap::new(),
      instantiated_generics: BTreeMap::new(),
      key_instantiations: Vec::new(),
      keyed_params: Vec::new(),
      effect_frames: Vec::new(),
      explain: false,
      edges: BTreeMap::new(),
      pending_async: BTreeSet::new(),
      fn_clause_trackers: Vec::new(),
      fn_clause_checks: BTreeMap::new(),
      task_calls: Vec::new(),
      call_rows: BTreeMap::new(),
      expected_types: BTreeMap::new(),
      effect_uses: Vec::new(),
      handle_effects: BTreeMap::new(),
      ctl_handle_effects: BTreeMap::new(),
      effect_mismatch_extra: None,
      scc_overrides: None,
      scopes: vec![Scope::default()],
      scope_binding_marks: Vec::new(),
      owned_scope_depths: Vec::new(),
      dead_binding_ranges: Vec::new(),
      issues: Vec::new(),
      expr_types: BTreeMap::new(),
      pattern_types: BTreeMap::new(),
      param_patterns: body
        .params
        .iter()
        .filter_map(|param| param.pattern)
        .collect(),
      discarded_values: discarded_value_exprs(body),
      unit_tail_ifs: super::postfix::unit_tail_if_exprs(body, include_item_tail),
      flexible_tail_exprs: super::postfix::flexible_tail_exprs(body, include_flexible_tail),
      extern_arg_depth: 0,
      bindings: Vec::new(),
      annotated_bindings: BTreeSet::new(),
      return_stack: Vec::new(),
      unsafe_depth: 0,
      binding_facts: BTreeMap::new(),
      cast_arguments: body.casts.iter().map(|cast| cast.argument).collect(),
      allowed_casts: FxHashSet::default(),
      cast_types: BTreeMap::new(),
      depth: 0,
      depth_exceeded_reported: false,
      module_lets: BTreeMap::new(),
      fn_taint_cache: std::cell::RefCell::new(BTreeMap::new()),
      fn_taint_in_progress: std::cell::RefCell::new(BTreeSet::new()),
      fn_taint_cuts: std::cell::Cell::new(0),
      sccs: None,
    }
  }

  /// A checker for module-wide syntactic scans (taint, provenance,
  /// traced module closures): it carries no body of its own (the
  /// scans fold foreign bodies only, fetched through `db`), so the
  /// shared salsa queries in `queries.rs` can run them once per
  /// module instead of once per checked body.
  pub(super) fn module_scan(db: &'a dyn Db, package: Package, file: SourceFile) -> Self {
    let tree = togi_hir::module_item_tree(db, file);
    Self {
      db,
      package,
      file,
      item_id: ItemId(0),
      body: Body::empty(Vec::new()),
      tree,
      signature: crate::signatures::FnSignature::default(),
      resolved_exprs: BTreeMap::new(),
      resolved_patterns: BTreeMap::new(),
      expr_candidates: BTreeMap::new(),
      pattern_candidates: BTreeMap::new(),
      write_roots: BTreeMap::new(),
      expr_choices: BTreeMap::new(),
      pattern_choices: BTreeMap::new(),
      exhaustive_matches: BTreeSet::new(),
      propagates: BTreeMap::new(),
      propagate_checks: Vec::new(),
      deferred: Vec::new(),
      param_var_locations: BTreeMap::new(),
      invalid_spreads_reported: FxHashSet::default(),
      extern_vars: FxHashSet::default(),
      pattern_nesting: 0,
      intrinsic_calls: BTreeMap::new(),
      some_payloads: BTreeMap::new(),
      decode_calls: BTreeMap::new(),
      method_calls: BTreeMap::new(),
      method_values: BTreeMap::new(),
      useful_active: FxHashSet::default(),
      subs: BTreeMap::new(),
      next_var: 0,
      row_subs: BTreeMap::new(),
      next_row_var: 0,
      instantiate_row_vars: BTreeMap::new(),
      instantiated_generics: BTreeMap::new(),
      key_instantiations: Vec::new(),
      keyed_params: Vec::new(),
      effect_frames: Vec::new(),
      pending_async: BTreeSet::new(),
      fn_clause_trackers: Vec::new(),
      fn_clause_checks: BTreeMap::new(),
      task_calls: Vec::new(),
      call_rows: BTreeMap::new(),
      expected_types: BTreeMap::new(),
      effect_uses: Vec::new(),
      handle_effects: BTreeMap::new(),
      ctl_handle_effects: BTreeMap::new(),
      effect_mismatch_extra: None,
      scc_overrides: None,
      scopes: vec![Scope::default()],
      scope_binding_marks: Vec::new(),
      owned_scope_depths: Vec::new(),
      dead_binding_ranges: Vec::new(),
      issues: Vec::new(),
      expr_types: BTreeMap::new(),
      pattern_types: BTreeMap::new(),
      param_patterns: BTreeSet::new(),
      discarded_values: BTreeSet::new(),
      unit_tail_ifs: BTreeSet::new(),
      flexible_tail_exprs: BTreeSet::new(),
      extern_arg_depth: 0,
      bindings: Vec::new(),
      annotated_bindings: BTreeSet::new(),
      return_stack: Vec::new(),
      unsafe_depth: 0,
      binding_facts: BTreeMap::new(),
      cast_arguments: FxHashSet::default(),
      allowed_casts: FxHashSet::default(),
      cast_types: BTreeMap::new(),
      depth: 0,
      depth_exceeded_reported: false,
      module_lets: BTreeMap::new(),
      fn_taint_cache: std::cell::RefCell::new(BTreeMap::new()),
      fn_taint_in_progress: std::cell::RefCell::new(BTreeSet::new()),
      fn_taint_cuts: std::cell::Cell::new(0),
      sccs: None,
      explain: false,
      edges: BTreeMap::new(),
    }
  }

  /// Seeds the outermost scope with the function's parameters (their
  /// signature types; a missing annotation is a fresh variable so the
  /// body can still be checked) and reports `togi/recursive-inference`
  /// for a private function in a recursive call-graph cycle, whose
  /// return type cannot be inferred (ADR-0003). Exported functions
  /// already get `togi/missing-return-type` from their signature, so
  /// they are exempt. Returns the parameter variables in declaration
  /// order (their pruned types feed the `togi/missing-annotation` fix).
  pub(super) fn seed_function_params(&mut self) -> Vec<Type> {
    let mut param_vars: Vec<Type> = Vec::new();
    for (index, param) in self.signature.params.clone().into_iter().enumerate() {
      let unannotated = param.ty.is_none();
      let ty = param.ty.unwrap_or_else(|| self.fresh());
      // As for closures (`closures.rs`): a deferred check still
      // waiting on this variable at the body's end is reported at
      // the parameter as `togi/needs-type-annotation`.
      if unannotated && let TypeData::Var(var) = ty.data() {
        let var = *var;
        self.param_var_locations.insert(
          var,
          (
            IssueAt::Param(u16::try_from(index).unwrap_or(u16::MAX)),
            param.name.clone(),
          ),
        );
      }
      if let Some(scope) = self.scopes.first_mut() {
        scope.insert(param.name, ty.clone());
      }
      param_vars.push(ty);
    }
    if self.signature.return_type.is_none()
      && !self.signature.exported
      && self.in_same_cyclic_scc(self.item_id)
    {
      let name = self.signature.name.clone();
      self.issues.push(TypeIssue::new(
        RECURSIVE_INFERENCE_CODE,
        format!("function `{name}` is recursive and needs a return type"),
        IssueAt::Item,
      ));
    }
    param_vars
  }

  /// Checks `#[invariant(...)]` clauses on `while` loops (ADR-0029):
  /// each must be a pure `Bool` expression, exactly like a
  /// `#[requires(...)]` clause (same diagnostics:
  /// `togi/type-mismatch` for a non-`Bool` invariant,
  /// `togi/contract-effect` for an impure one). The effect frame,
  /// pending-async set and deferred `?` checks are snapshotted and
  /// restored around each clause, so an invariant's effects never
  /// join the body's own row.
  ///
  /// Each clause is inferred in the scope in effect at its loop
  /// statement (resolution already checks names in that exact scope,
  /// before any `while let` pattern binds), not in the end-of-body
  /// scope: a later `let` shadowing a name must neither condemn a
  /// valid invariant nor rescue an invalid one. The loop scope is
  /// reconstructed by a lexical walk of the body (see
  /// [`Self::invariant_loop_scope`]); when that reconstruction fails
  /// (the walk hits its depth guard before locating the loop, say)
  /// the invariant is reported unresolved — it is never type-checked
  /// against the end-of-body scope, which could silently rescue or
  /// condemn it.
  pub(super) fn check_loop_invariants(&mut self, param_vars: &[Type]) {
    if self.body.loop_invariants.is_empty() {
      return;
    }
    let bool_ty = Type::bool_();
    for invariant in self.body.loop_invariants.clone() {
      let frame_before = self.effect_frames.clone();
      let pending_before = self.pending_async.clone();
      let propagates_before = self.propagate_checks.len();
      let effect_uses_before = self.effect_uses.len();
      let impure_form = contract_impure_form(&self.body, invariant.expr);
      // Never fall back to the end-of-body scope: when the loop
      // scope cannot be reconstructed, report the invariant
      // unresolved instead of guessing.
      match self.invariant_loop_scope(&invariant, param_vars) {
        Some(scope) => {
          let saved_scopes = std::mem::replace(&mut self.scopes, vec![scope.into()]);
          let _ = self.infer(invariant.expr, Some(&bool_ty));
          self.scopes = saved_scopes;
        },
        None => self.issues.push(TypeIssue::new(
          "togi/invalid-contract",
          "`#[invariant(...)]` loop invariant scope unresolved: not \
           type-checked, because the loop's scope could not be \
           reconstructed",
          IssueAt::Expr(invariant.expr),
        )),
      }
      let frame_after = self.effect_frames.first().cloned().unwrap_or_default();
      let frame_before_head = frame_before.first().cloned().unwrap_or_default();
      let performed_effects = frame_after.effects.len() > frame_before_head.effects.len()
        || frame_after.vars.len() > frame_before_head.vars.len();
      let impure = impure_form
        || performed_effects
        || self.propagate_checks.len() > propagates_before
        || self.effect_uses.len() > effect_uses_before;
      self.effect_frames = frame_before;
      self.pending_async = pending_before;
      self.propagate_checks.truncate(propagates_before);
      if impure {
        self.issues.push(TypeIssue::new(
          "togi/contract-effect",
          "`#[invariant(...)]` loop invariant must be pure: specifications \
           may not perform effects",
          IssueAt::Expr(invariant.expr),
        ));
      }
    }
  }

  /// Reconstructs the scope in effect at `invariant`'s loop statement
  /// as one flat name-to-type map: the seeded parameter types,
  /// shadowed in lexical order by every `let` (or pattern binder)
  /// binding before the loop in its enclosing scopes, with exited
  /// blocks and closure/handler scopes popped. Binding types come
  /// from the body's recorded bindings, keyed by the binding
  /// pattern that introduced each name, so a shadow written after
  /// the loop contributes nothing. Returns `None` when no `while`
  /// statement matches the invariant's condition and body.
  fn invariant_loop_scope(
    &mut self,
    invariant: &togi_hir::LoopInvariant,
    param_vars: &[Type],
  ) -> Option<BTreeMap<String, Type>> {
    let mut binding_tys: BTreeMap<PatternId, Type> = BTreeMap::new();
    for (_, ty, pattern) in &self.bindings {
      binding_tys.entry(*pattern).or_insert_with(|| ty.clone());
    }
    let mut initial: BTreeMap<String, Type> = BTreeMap::new();
    for (param, ty) in self.signature.params.iter().zip(param_vars) {
      initial.insert(param.name.clone(), ty.clone());
    }
    let mut scopes = vec![initial];
    let mut found: Option<BTreeMap<String, Type>> = None;
    let statements = self.body.statements.clone();
    self.walk_invariant_statements(
      &statements,
      &binding_tys,
      &invariant.condition,
      invariant.body,
      &mut scopes,
      &mut found,
      0,
    );
    found
  }

  /// Binds a pattern's recorded names into the innermost scope, using
  /// the types recorded for their leaf patterns. Leaves with no
  /// recorded binding (a bare variant, say) bind nothing.
  fn bind_invariant_pattern(
    &self,
    pattern: PatternId,
    binding_tys: &BTreeMap<PatternId, Type>,
    scopes: &mut [BTreeMap<String, Type>],
  ) {
    let mut leaves: Vec<(String, PatternId)> = Vec::new();
    collect_pattern_leaves(&self.body, pattern, 0, &mut leaves);
    if let Some(scope) = scopes.last_mut() {
      for (name, leaf) in leaves {
        if let Some(ty) = binding_tys.get(&leaf) {
          scope.insert(name, ty.clone());
        }
      }
    }
  }

  #[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    reason = "one arm per statement kind in the scope reconstruction walk"
  )]
  fn walk_invariant_statements(
    &mut self,
    statements: &[Statement],
    binding_tys: &BTreeMap<PatternId, Type>,
    target_condition: &IfCondition,
    target_body: ExprId,
    scopes: &mut Vec<BTreeMap<String, Type>>,
    found: &mut Option<BTreeMap<String, Type>>,
    depth: usize,
  ) {
    if depth > MAX_DEPTH {
      return;
    }
    // Local `fn` names are hoisted over the whole statement list.
    for statement in statements {
      if let Statement::LocalFn { name, definition } = statement
        && let Some(scope) = scopes.last_mut()
        && !scope.contains_key(name)
      {
        let ty = self
          .expr_types
          .get(definition)
          .cloned()
          .unwrap_or_else(|| self.fresh());
        scope.insert(name.clone(), ty);
      }
    }
    for statement in statements {
      match statement {
        Statement::LocalFn { name, definition } => {
          let (name, definition) = (name.clone(), *definition);
          self.walk_invariant_expr(
            definition,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
          if let Some(scope) = scopes.last_mut() {
            let ty = self
              .expr_types
              .get(&definition)
              .cloned()
              .unwrap_or_else(|| self.fresh());
            scope.insert(name, ty);
          }
        },
        Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          let (pattern, init, else_block) = (*pattern, *init, *else_block);
          self.walk_invariant_expr(
            init,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
          if let Some(else_id) = else_block {
            self.walk_invariant_expr(
              else_id,
              binding_tys,
              target_condition,
              target_body,
              scopes,
              found,
              depth + 1,
            );
          }
          self.bind_invariant_pattern(pattern, binding_tys, scopes);
        },
        Statement::Assign { target, value, .. } => {
          let (target, value) = (*target, *value);
          self.walk_invariant_expr(
            target,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
          self.walk_invariant_expr(
            value,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        },
        Statement::Expr(id) => {
          let id = *id;
          self.walk_invariant_expr(
            id,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        },
        Statement::Return(value) =>
          if let Some(id) = value {
            let id = *id;
            self.walk_invariant_expr(
              id,
              binding_tys,
              target_condition,
              target_body,
              scopes,
              found,
              depth + 1,
            );
          },
        Statement::For {
          pattern,
          iterable,
          body,
        } => {
          let (pattern, body) = (*pattern, *body);
          match iterable {
            ForIterable::Range { start, end, .. } => {
              let (start, end) = (*start, *end);
              self.walk_invariant_expr(
                start,
                binding_tys,
                target_condition,
                target_body,
                scopes,
                found,
                depth + 1,
              );
              self.walk_invariant_expr(
                end,
                binding_tys,
                target_condition,
                target_body,
                scopes,
                found,
                depth + 1,
              );
            },
            ForIterable::Expr(id) => {
              let id = *id;
              self.walk_invariant_expr(
                id,
                binding_tys,
                target_condition,
                target_body,
                scopes,
                found,
                depth + 1,
              );
            },
          }
          scopes.push(BTreeMap::new());
          self.bind_invariant_pattern(pattern, binding_tys, scopes);
          self.walk_invariant_expr(
            body,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
          scopes.pop();
        },
        Statement::While { condition, body } => {
          let (condition, body) = (*condition, *body);
          // The invariant resolves at the loop statement, before any
          // `while let` pattern binding: snapshot that scope now.
          if found.is_none() && condition == *target_condition && body == target_body {
            *found = Some(flatten_scopes(scopes));
          }
          match &condition {
            IfCondition::Expr(id) => {
              let id = *id;
              self.walk_invariant_expr(
                id,
                binding_tys,
                target_condition,
                target_body,
                scopes,
                found,
                depth + 1,
              );
              self.walk_invariant_expr(
                body,
                binding_tys,
                target_condition,
                target_body,
                scopes,
                found,
                depth + 1,
              );
            },
            IfCondition::Let { pattern, value } => {
              let (pattern, value) = (*pattern, *value);
              self.walk_invariant_expr(
                value,
                binding_tys,
                target_condition,
                target_body,
                scopes,
                found,
                depth + 1,
              );
              scopes.push(BTreeMap::new());
              self.bind_invariant_pattern(pattern, binding_tys, scopes);
              self.walk_invariant_expr(
                body,
                binding_tys,
                target_condition,
                target_body,
                scopes,
                found,
                depth + 1,
              );
              scopes.pop();
            },
          }
        },
        Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
      }
    }
  }

  #[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    reason = "one arm per expression kind in the scope reconstruction walk"
  )]
  fn walk_invariant_expr(
    &mut self,
    id: ExprId,
    binding_tys: &BTreeMap<PatternId, Type>,
    target_condition: &IfCondition,
    target_body: ExprId,
    scopes: &mut Vec<BTreeMap<String, Type>>,
    found: &mut Option<BTreeMap<String, Type>>,
    depth: usize,
  ) {
    if depth > MAX_DEPTH {
      return;
    }
    let Some(expr) = self.body.exprs.get(id.index()).cloned() else {
      return;
    };
    match &expr {
      Expr::Call { callee, args, .. } => {
        let callee = *callee;
        self.walk_invariant_expr(
          callee,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
        for arg in args {
          let arg_id = match arg {
            CallArg::Positional(arg_id)
            | CallArg::Spread(arg_id)
            | CallArg::Named { value: arg_id, .. } => *arg_id,
          };
          self.walk_invariant_expr(
            arg_id,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        }
      },
      Expr::Block { statements, tail } => {
        scopes.push(BTreeMap::new());
        self.walk_invariant_statements(
          statements,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
        if let Some(tail) = tail {
          let tail = *tail;
          self.walk_invariant_expr(
            tail,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        }
        scopes.pop();
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let (then_branch, else_branch) = (*then_branch, *else_branch);
        match condition {
          IfCondition::Expr(cond) => {
            let cond = *cond;
            self.walk_invariant_expr(
              cond,
              binding_tys,
              target_condition,
              target_body,
              scopes,
              found,
              depth + 1,
            );
            self.walk_invariant_expr(
              then_branch,
              binding_tys,
              target_condition,
              target_body,
              scopes,
              found,
              depth + 1,
            );
          },
          IfCondition::Let { pattern, value } => {
            let (pattern, value) = (*pattern, *value);
            self.walk_invariant_expr(
              value,
              binding_tys,
              target_condition,
              target_body,
              scopes,
              found,
              depth + 1,
            );
            scopes.push(BTreeMap::new());
            self.bind_invariant_pattern(pattern, binding_tys, scopes);
            self.walk_invariant_expr(
              then_branch,
              binding_tys,
              target_condition,
              target_body,
              scopes,
              found,
              depth + 1,
            );
            scopes.pop();
          },
        }
        if let Some(else_id) = else_branch {
          self.walk_invariant_expr(
            else_id,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        }
      },
      Expr::Match { subject, arms } => {
        let subject = *subject;
        self.walk_invariant_expr(
          subject,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
        for arm in arms {
          scopes.push(BTreeMap::new());
          self.bind_invariant_pattern(arm.pattern, binding_tys, scopes);
          if let Some(guard) = arm.guard {
            self.walk_invariant_expr(
              guard,
              binding_tys,
              target_condition,
              target_body,
              scopes,
              found,
              depth + 1,
            );
          }
          let arm_body = arm.body;
          self.walk_invariant_expr(
            arm_body,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
          scopes.pop();
        }
      },
      Expr::Handle { expr, clauses } => {
        let expr_id = *expr;
        self.walk_invariant_expr(
          expr_id,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
        for clause in clauses {
          let (params, clause_body) = match clause {
            HandlerClause::Operation { params, body, .. }
            | HandlerClause::Return { params, body } => (params, *body),
          };
          scopes.push(BTreeMap::new());
          for param in params {
            let ty = match param.ty {
              Some(ty_id) => self.body_type(ty_id, false, IssueAt::Expr(id)),
              None => self.fresh(),
            };
            if let Some(scope) = scopes.last_mut() {
              scope.insert(param.name.clone(), ty);
            }
          }
          self.walk_invariant_expr(
            clause_body,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
          scopes.pop();
        }
      },
      Expr::Member { object, .. } => {
        let object = *object;
        self.walk_invariant_expr(
          object,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
      },
      Expr::Record { fields } =>
        for field in fields {
          let value = match field {
            RecordField::Field { value, .. } => *value,
            RecordField::Spread(spread) => *spread,
          };
          self.walk_invariant_expr(
            value,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(tag_expr) = tag {
          let tag_expr = *tag_expr;
          self.walk_invariant_expr(
            tag_expr,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        }
        for attribute in attributes {
          let value = attribute.value();
          self.walk_invariant_expr(
            value,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        }
        for child in children {
          let child = *child;
          self.walk_invariant_expr(
            child,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        }
      },
      Expr::Array(elems) | Expr::Tuple(elems) =>
        for elem in elems {
          let elem = *elem;
          self.walk_invariant_expr(
            elem,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        },
      Expr::Template { exprs, tag, .. } =>
        for elem in tag.iter().chain(exprs.iter()) {
          let elem = *elem;
          self.walk_invariant_expr(
            elem,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        },
      Expr::Unary { arg, .. } => {
        let arg = *arg;
        self.walk_invariant_expr(
          arg,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
      },
      Expr::Binary { left, right, .. }
      | Expr::Range {
        start: left,
        end: right,
        ..
      }
      | Expr::Index {
        object: left,
        index: right,
      }
      | Expr::Pipe { left, right } => {
        let (left, right) = (*left, *right);
        self.walk_invariant_expr(
          left,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
        self.walk_invariant_expr(
          right,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
      },
      Expr::New { callee, args } => {
        let callee = *callee;
        self.walk_invariant_expr(
          callee,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
        for arg in args {
          let arg = *arg;
          self.walk_invariant_expr(
            arg,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        }
      },
      Expr::Propagate(inner)
      | Expr::Try(inner)
      | Expr::Await(inner)
      | Expr::Unsafe(inner)
      | Expr::Spread(inner) => {
        let inner = *inner;
        self.walk_invariant_expr(
          inner,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
      },
      Expr::Return(value) =>
        if let Some(inner) = value {
          let inner = *inner;
          self.walk_invariant_expr(
            inner,
            binding_tys,
            target_condition,
            target_body,
            scopes,
            found,
            depth + 1,
          );
        },
      Expr::Closure { params, body, .. } => {
        let fn_params: Vec<Type> = self
          .expr_types
          .get(&id)
          .map_or_else(Vec::new, |ty| match self.resolve(ty).data().clone() {
            TypeData::Function { params, .. } => params,
            _ => Vec::new(),
          });
        scopes.push(BTreeMap::new());
        for (index, param) in params.iter().enumerate() {
          let ty = fn_params
            .get(index)
            .cloned()
            .unwrap_or_else(|| self.fresh());
          if let Some(scope) = scopes.last_mut() {
            scope.insert(param.name.clone(), ty.clone());
          }
          if let Some(pattern) = param.pattern {
            for name in pattern_names(&self.body, pattern) {
              if let Some(scope) = scopes.last_mut() {
                scope.insert(name, ty.clone());
              }
            }
            self.bind_invariant_pattern(pattern, binding_tys, scopes);
          }
        }
        let body = *body;
        self.walk_invariant_expr(
          body,
          binding_tys,
          target_condition,
          target_body,
          scopes,
          found,
          depth + 1,
        );
        scopes.pop();
      },
      Expr::ImportMeta
      | Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => {},
    }
  }

  /// Reports `togi/needs-type-annotation` for each unannotated
  /// top-level `let` binding whose pruned type (after this item is
  /// solved) still has an `Unknown` hole outside a function type
  /// (S6b). The diagnostic names the binding and its inferred
  /// type; a deliberate dynamic hole (a `.try` error payload) is
  /// annotated (`Unknown`/`Extern`) to pass.
  fn check_top_level_let_annotations(&mut self, bindings: &[BindingType]) {
    for statement in self.body.statements.clone() {
      let Statement::Let {
        pattern, ty: None, ..
      } = statement
      else {
        continue;
      };
      let mut leaves: Vec<(String, PatternId)> = Vec::new();
      collect_pattern_leaves(&self.body, pattern, 0, &mut leaves);
      for (name, leaf) in leaves {
        if name == "_" {
          continue;
        }
        let Some(binding) = bindings.iter().find(|binding| binding.pattern == leaf) else {
          continue;
        };
        if super::lookup::undetermined_outside_function(&binding.ty) {
          self.issues.push(TypeIssue::new(
            NEEDS_TYPE_ANNOTATION_CODE,
            format!(
              "top-level `let {name}` needs a type annotation: its inferred type `{}` has an undetermined `Unknown` part outside a function type; annotate the binding so every use shares one type (for a deliberate dynamic value such as a `.try` error payload, annotate the hole `Unknown`)",
              binding.ty
            ),
            IssueAt::Pattern(leaf),
          ));
        }
      }
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "the whole-body driver: seed, statements, tail, prune"
  )]
  pub(super) fn run(&mut self) -> BodyTypes {
    self.effect_frames.push(EffectFrame::default());
    let is_function = matches!(
      self.tree.items.get(self.item_id.index()),
      Some(Item::Function(_))
    );
    // An omitted return type stays a fresh variable: a tail
    // `if`/`match` may still pin it (agreeing branches, or an
    // explicit `return <value>` earlier in the body). Only when
    // the branches disagree while the variable is still open does
    // the tail discard to `()` (`flexible_tail_exprs`, `postfix.rs`).
    let expected_ret: Option<Type> = if is_function {
      Some(
        self
          .signature
          .return_type
          .clone()
          .unwrap_or_else(|| self.fresh()),
      )
    } else {
      None
    };
    if let Some(ret) = &expected_ret {
      self.return_stack.push(ret.clone());
    }
    let param_vars = if is_function {
      self.seed_function_params()
    } else {
      Vec::new()
    };
    if is_function {
      self.check_contracts();
      self.check_refinements();
      self.check_termination();
    }
    self.hoist_local_fns(&self.body.statements.clone());
    for statement in self.body.statements.clone() {
      self.process_statement(&statement);
    }
    let mut return_type = expected_ret.clone();
    if let Some(tail) = self.body.tail {
      // As in `infer_block` (item #26): a body one of whose
      // statements diverges never reaches its tail, so an
      // unreachable tail is inferred without the expected type.
      let body_diverges = self
        .body
        .statements
        .iter()
        .any(|statement| self.stmt_diverges(statement, 0));
      if is_function && self.signature.return_type.is_some() {
        let issue_count_before_tail = self.issues.len();
        // S5: a `-> ()` function discards its tail value.
        let unit_ret = expected_ret.as_ref().is_some_and(|ty| self.is_unit_ty(ty));
        let tail_ty = if unit_ret && !body_diverges {
          let ty = self.infer_as_unit(tail);
          let unit = self.discard_to_unit(&ty);
          if !unit.is_never() {
            self.expr_types.insert(tail, unit.clone());
          }
          unit
        } else {
          self.infer(
            tail,
            if body_diverges {
              None
            } else {
              expected_ret.as_ref()
            },
          )
        };
        if !body_diverges
          && !unit_ret
          && let Some(expected_ty) = &expected_ret
        {
          self.annotate_unit_tail_hint(issue_count_before_tail, tail, expected_ty, &tail_ty);
        }
      } else {
        // Pass the still-open return variable so a flexible tail
        // `if`/`match` can pin it — or discard itself to `()` —
        // and an explicit `return`/`?` that already pinned it is
        // seen by the tail as a concrete expectation instead.
        let tail_ty = self.infer(
          tail,
          if body_diverges {
            None
          } else {
            expected_ret.as_ref()
          },
        );
        if is_function && !body_diverges {
          let ret = expected_ret.unwrap_or_else(Type::unknown);
          let _ = self.assignable(&ret, &tail_ty);
        }
      }
    }
    self.check_loop_invariants(&param_vars);
    // Deferred `?` checks run now that inferred return variables
    // have settled, and before anything is pruned for the result.
    self.check_propagates();
    self.run_deferred_checks();
    self.check_casts();
    self.check_writes();
    // Effects: every definitely-async call not awaited is reported,
    // and the performed row is settled against the declaration rule
    // (exported functions must declare their row; top-level code may
    // perform only the natives).
    let performed_at: BTreeMap<DeclKey, ExprId> = self
      .effect_frames
      .first()
      .map_or_else(BTreeMap::new, |frame| frame.performed_at.clone());
    let performed_raw = self
      .effect_frames
      .first()
      .map_or_else(EffectRow::empty, |frame| EffectRow {
        effects: frame.effects.clone(),
        vars: frame.vars.clone(),
      });
    let performed = self.prune_row(&performed_raw);
    if self.explain {
      self.settle_frame();
    }
    for check in std::mem::take(&mut self.fn_clause_checks).into_values() {
      self.check_fn_clause_effects(check);
    }
    self.check_task_closure_rows();
    for id in std::mem::take(&mut self.pending_async) {
      self.issues.push(TypeIssue::new(
        MISSING_AWAIT_CODE,
        "this call definitely performs `Async`, so it must be followed by `.await`".to_owned(),
        IssueAt::Expr(id),
      ));
    }
    let is_top_level = matches!(
      self.tree.items.get(self.item_id.index()),
      Some(Item::TopLevel(_) | Item::ExportDefault(_))
    );
    if is_top_level {
      for app in &performed.effects {
        if app.is_native() {
          continue;
        }
        let at = performed_at
          .get(&app.decl)
          .map_or(IssueAt::Item, |id| IssueAt::Expr(*id));
        self.issues.push(TypeIssue::new(
          UNHANDLED_EFFECT_CODE,
          format!(
            "top-level code performs `{}`; handle it with `handle` or move it into a function",
            app.display()
          ),
          at,
        ));
      }
    }
    if is_function && !performed.is_empty() {
      self.check_declared_row(&performed);
    }
    if is_function {
      if let Some(ret) = &return_type {
        let pruned = self.prune(ret);
        return_type = Some(pruned);
      }
    } else {
      return_type = None;
    }
    let expr_types: Vec<(ExprId, Type)> = self
      .body
      .exprs
      .iter()
      .enumerate()
      .map(|(index, _)| {
        let id = ExprId(u32::try_from(index).unwrap_or(u32::MAX));
        (
          id,
          self
            .expr_types
            .get(&id)
            .map_or_else(Type::unknown, |ty| self.prune(ty)),
        )
      })
      .collect();
    let pattern_types = self
      .body
      .patterns
      .iter()
      .enumerate()
      .map(|(index, _)| {
        let id = PatternId(u32::try_from(index).unwrap_or(u32::MAX));
        (
          id,
          self
            .pattern_types
            .get(&id)
            .map_or_else(Type::unknown, |ty| self.prune(ty)),
        )
      })
      .collect();
    let bindings: Vec<BindingType> = self
      .bindings
      .iter()
      .map(|(name, ty, pattern)| BindingType {
        name: name.clone(),
        // Stored bindings keep unbound row variables (see
        // `prune_binding`): uses re-instantiate them per use, so an
        // effect-polymorphic top-level alias stays polymorphic.
        ty: self.prune_binding(ty),
        pattern: *pattern,
      })
      .collect();
    // S6b (Rust-style B′): a top-level `let` resolves once at its
    // declaration; an undetermined binding (an `Unknown` hole
    // outside a function type after this item is solved) is
    // reported here, at the declaration, instead of being
    // re-typed per use. Annotated bindings, fn-typed bindings
    // (per-use instantiation), and `Extern` bindings are exempt.
    if matches!(
      self.tree.items.get(self.item_id.index()),
      Some(Item::TopLevel(_))
    ) {
      self.check_top_level_let_annotations(&bindings);
    }
    let param_types: Vec<Type> = param_vars.iter().map(|ty| self.prune(ty)).collect();
    // Effect-name clashes (ADR-0007): two different effects sharing
    // one name make a row unusable as a handlers object. Reported
    // once per clashing name per body, at the first place the row
    // appears (performed site, declared row, then expression and
    // parameter types in order).
    {
      let mut candidates: Vec<(String, DeclKey, DeclKey, IssueAt)> = Vec::new();
      let mut consider = |row: &EffectRow, at: IssueAt| -> () {
        if let Some((name, first, second)) = effect_name_clash(row)
          && !candidates.iter().any(|(seen, _, _, _)| seen == &name)
        {
          candidates.push((name, first, second, at));
        }
      };
      if let Some((_, _, second)) = effect_name_clash(&performed) {
        let at = performed_at
          .get(&second)
          .map_or(IssueAt::Item, |id| IssueAt::Expr(*id));
        consider(&performed, at);
      }
      if let Some(declared) = &self.signature.effects {
        consider(declared, IssueAt::Item);
      }
      for (id, ty) in &expr_types {
        let mut rows = Vec::new();
        collect_function_rows(ty, &mut rows);
        for row in &rows {
          consider(row, IssueAt::Expr(*id));
        }
      }
      for (index, ty) in param_types.iter().enumerate() {
        let mut rows = Vec::new();
        collect_function_rows(ty, &mut rows);
        for row in &rows {
          consider(
            row,
            IssueAt::Param(u16::try_from(index).unwrap_or(u16::MAX)),
          );
        }
      }
      for (name, first, second, at) in candidates {
        self.issues.push(TypeIssue::new(
          EFFECT_NAME_CLASH_CODE,
          format!(
            "two different effects are both named `{name}` (`{}`, `{}`) in one row; handlers are keyed by effect name",
            first.module, second.module
          ),
          at,
        ));
      }
    }
    self.check_reference_keys(&expr_types);
    // Calling conventions after solving (ADR-0007): each call's
    // instantiated row, pruned through the substitutions it earned.
    let call_conventions: Vec<(ExprId, super::FnConvention)> = self
      .call_rows
      .iter()
      .map(|(id, row)| (*id, self.convention_of_row(row)))
      .collect();
    // Slots flow into composites inference typed without an
    // expected type (ADR-0007): fill them before conventions are
    // computed from `expected_types`.
    self.propagate_expr_slots();
    let value_conventions: Vec<(ExprId, super::ValueConvention)> = expr_types
      .iter()
      .filter_map(|(id, ty)| {
        let own_row = ty.effect_row();
        let slot = self.expected_types.get(id).and_then(|expected| {
          let pruned = self.prune(expected);
          let param_count = match pruned.data() {
            crate::TypeData::Function { params, .. } => Some(params.len()),
            _ => None,
          };
          pruned.effect_row().map(|row| {
            (
              self.convention_of_row(&row),
              self.row_needs_evidence_of(&row),
              param_count,
            )
          })
        });
        // A value with no function row of its own (a JavaScript
        // function like `Math.max`, typed `Extern`) still records
        // a convention when its slot is a function type, so
        // codegen can adapt it to the slot's evidence (ADR-0007).
        if own_row.is_none() && slot.is_none() {
          return None;
        }
        Some((*id, super::ValueConvention {
          own: own_row
            .as_ref()
            .map_or_else(super::FnConvention::default, |row| {
              self.convention_of_row(row)
            }),
          slot: slot.map(|(convention, _, _)| convention),
          own_needs_evidence: own_row
            .as_ref()
            .is_some_and(|row| self.row_needs_evidence_of(row)),
          slot_needs_evidence: slot.is_some_and(|(_, needs, _)| needs),
          slot_param_count: slot.and_then(|(_, _, count)| count),
        }))
      })
      .collect();
    BodyTypes {
      expr_types,
      pattern_types,
      bindings,
      return_type,
      param_types,
      issues: std::mem::take(&mut self.issues),
      expr_ctors: self
        .expr_choices
        .iter()
        .map(|(id, t)| (*id, t.clone()))
        .collect(),
      pattern_ctors: self
        .pattern_choices
        .iter()
        .map(|(id, info)| (*id, info.clone()))
        .collect(),
      exhaustive_matches: self.exhaustive_matches.iter().copied().collect(),
      propagates: self
        .propagates
        .iter()
        .map(|(id, kind)| (*id, *kind))
        .collect(),
      intrinsic_calls: self
        .intrinsic_calls
        .iter()
        .map(|(id, call)| (*id, call.clone()))
        .collect(),
      some_payloads: self
        .some_payloads
        .iter()
        .map(|(id, ty)| (*id, self.prune(ty)))
        .collect(),
      cast_types: self
        .cast_types
        .iter()
        .map(|(id, ty)| (*id, self.prune(ty)))
        .collect(),
      decode_calls: self
        .decode_calls
        .iter()
        .map(|(id, ty)| (*id, self.prune(ty)))
        .collect(),
      method_calls: self
        .method_calls
        .iter()
        .map(|(id, call)| (*id, call.clone()))
        .collect(),
      method_values: self
        .method_values
        .iter()
        .map(|(id, value)| (*id, value.clone()))
        .collect(),
      effect_row: Some(performed),
      effect_uses: std::mem::take(&mut self.effect_uses),
      handle_effects: std::mem::take(&mut self.handle_effects)
        .into_iter()
        .collect(),
      ctl_handle_effects: std::mem::take(&mut self.ctl_handle_effects)
        .into_iter()
        .collect(),
      call_conventions,
      value_conventions,
      keyed_params: std::mem::take(&mut self.keyed_params),
    }
  }
}

/// Flattens a scope stack into one map (inner scopes win).
fn flatten_scopes(scopes: &[BTreeMap<String, Type>]) -> BTreeMap<String, Type> {
  let mut flat: BTreeMap<String, Type> = BTreeMap::new();
  for scope in scopes {
    for (name, ty) in scope {
      flat.insert(name.clone(), ty.clone());
    }
  }
  flat
}

/// Collects a pattern's binding leaves (`name` with its leaf pattern
/// ID) in writing order.
fn collect_pattern_leaves(
  body: &Body,
  id: PatternId,
  depth: usize,
  out: &mut Vec<(String, PatternId)>,
) {
  if depth > MAX_DEPTH {
    return;
  }
  let Some(pattern) = body.patterns.get(id.index()) else {
    return;
  };
  match pattern {
    Pattern::Bind { name, .. } | Pattern::Identifier { name, .. } => {
      out.push((name.clone(), id));
    },
    Pattern::Tuple(subs) | Pattern::Or(subs) =>
      for sub in subs {
        let sub = *sub;
        collect_pattern_leaves(body, sub, depth + 1, out);
      },
    Pattern::Array(elems) =>
      for elem in elems {
        let sub = match elem {
          togi_hir::ArrayPatternElement::Pattern(sub)
          | togi_hir::ArrayPatternElement::Rest(Some(sub)) => Some(*sub),
          togi_hir::ArrayPatternElement::Rest(None) => None,
        };
        if let Some(sub) = sub {
          collect_pattern_leaves(body, sub, depth + 1, out);
        }
      },
    Pattern::Range { start, end, .. } => {
      let (start, end) = (*start, *end);
      collect_pattern_leaves(body, start, depth + 1, out);
      collect_pattern_leaves(body, end, depth + 1, out);
    },
    Pattern::Record { fields, .. } =>
      for field in fields {
        let sub = field.pattern;
        collect_pattern_leaves(body, sub, depth + 1, out);
      },
    Pattern::PathVariant { fields, .. } =>
      for field in fields {
        let sub = field.pattern;
        collect_pattern_leaves(body, sub, depth + 1, out);
      },
    Pattern::Wildcard | Pattern::Rest | Pattern::Literal(_) | Pattern::Unsupported { .. } => {},
  }
}
