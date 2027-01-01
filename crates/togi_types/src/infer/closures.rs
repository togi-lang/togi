use super::{
  Checker,
  EFFECT_MISMATCH_CODE,
  EffectFrame,
  EffectRow,
  ExprId,
  HirTypeId,
  IssueAt,
  LowerCtx,
  ModuleItemTree,
  Scope,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  body_generics,
  row_subset_decl,
};

impl Checker<'_> {
  /// Infers an argument handed to an `Extern` call/`new`/JSX
  /// attribute: an unannotated closure met inside (directly or in an
  /// options record) types its parameters `Extern` unless a known
  /// expected function type says otherwise — the shadow TS checker
  /// validates those parameters against the real `@types/*`
  /// signatures, so no `togi/needs-type-annotation` is owed here.
  /// The depth is reset at every nested call/`new`/JSX boundary
  /// (`apply_call`, `infer_new`, the JSX arm), so only a closure
  /// directly in an extern callback slot — a direct argument, or a
  /// direct field/element of a record/array literal passed as one —
  /// inherits it; a closure handed to a nested togi call does not.
  pub(super) fn infer_extern_arg(&mut self, id: ExprId) -> Type {
    self.extern_arg_depth += 1;
    let ty = self.infer(id, None);
    self.extern_arg_depth -= 1;
    ty
  }

  #[allow(
    clippy::too_many_lines,
    reason = "closure typing: parameters, body frame, declared/expected rows"
  )]
  pub(super) fn infer_closure(
    &mut self,
    id: ExprId,
    params: &[togi_hir::Param],
    return_type: Option<HirTypeId>,
    effects: Option<&[togi_hir::EffectTermHir]>,
    body_id: ExprId,
    expected: Option<&Type>,
  ) -> Type {
    let expected_fn = expected.and_then(|ty| {
      let pruned = self.resolve(ty);
      match pruned.data().clone() {
        TypeData::Function {
          params,
          ret,
          effects,
        } => Some((params, (*ret).clone(), effects)),
        _ => None,
      }
    });
    let declared_row = effects.map(|terms| {
      let shim = ModuleItemTree {
        items: self.tree.items.clone(),
        types: self.body.types.clone(),
      };
      let generics = body_generics(&self.signature);
      let mut ctx = LowerCtx::for_body(
        self.db,
        self.package,
        self.file,
        generics,
        IssueAt::Expr(id),
      );
      let row = ctx.lower_effect_row(&shim, self.file, terms);
      ctx.issues.iter().for_each(|issue| {
        if !self.issues.contains(issue) {
          self.issues.push(issue.clone());
        }
      });
      row
    });
    // Directly in an `Extern` callback slot (see
    // `infer_extern_arg`): an unannotated parameter the body
    // leaves unsolved binds to `Extern` after the body is inferred
    // (below), instead of starting as `Extern` — starting there
    // would stop the body from pinning the parameter (`x => x + 1`
    // passed to `xs.map(…)` must keep `x: Int` so the branded
    // shadow checker can prove the result integral).
    let extern_callback = self.extern_arg_depth > 0;
    let mut scope = Scope::default();
    let mut param_tys: Vec<Type> = Vec::new();
    for (index, param) in params.iter().enumerate() {
      let ty = if let Some(ty_id) = param.ty {
        self.body_type(ty_id, true, IssueAt::ClosureParam {
          expr: id,
          index: u16::try_from(index).unwrap_or(u16::MAX),
        })
      } else if let Some((expected_params, _, _)) = &expected_fn
        && let Some(ty) = expected_params.get(index)
      {
        ty.clone()
      } else {
        self.fresh()
      };
      // An unannotated parameter whose type is still a variable is
      // where a deferred check that never solves is reported
      // (`togi/needs-type-annotation`, see `deferred.rs`).
      if param.ty.is_none()
        && let TypeData::Var(var) = self.resolve(&ty).data()
      {
        let var = *var;
        self.param_var_locations.insert(
          var,
          (
            IssueAt::ClosureParam {
              expr: id,
              index: u16::try_from(index).unwrap_or(u16::MAX),
            },
            param.name.clone(),
          ),
        );
      }
      // #43: an annotated parameter must fit the expected parameter
      // contravariantly, and the closure may not declare more
      // parameters than the expected type has (fewer is fine, as in
      // `assignable_function`). Snapshot so a failed check does not
      // leave a generic instantiation half-bound.
      if let Some((expected_params, _, _)) = &expected_fn {
        let at = IssueAt::ClosureParam {
          expr: id,
          index: u16::try_from(index).unwrap_or(u16::MAX),
        };
        match expected_params.get(index) {
          Some(expected_param) =>
            if param.ty.is_some() {
              let expected_param = expected_param.clone();
              if !self.assignable_snapshot(&ty, &expected_param) {
                self.mismatch(at, &expected_param, &ty);
              }
            },
          None => {
            self.issues.push(TypeIssue::new(
              TYPE_MISMATCH_CODE,
              format!(
                "expected a function with {} parameter(s), found a closure with a parameter at position {} that the expected type does not have",
                expected_params.len(),
                index + 1
              ),
              at,
            ));
          },
        }
      }
      scope.insert(param.name.clone(), ty.clone());
      param_tys.push(ty);
      if let Some(pattern) = param.pattern {
        self.param_patterns.insert(pattern);
      }
    }
    let annotated_ret = return_type
      .map(|ty_id| self.body_type(ty_id, false, IssueAt::ClosureParam { expr: id, index: 0 }));
    let mut ret_ty = annotated_ret
      .clone()
      .or_else(|| expected_fn.as_ref().map(|(_, ret, _)| ret.clone()))
      .unwrap_or_else(|| self.fresh());
    // ADR-0016 Promise crossing: an expected (or annotated, with a
    // declared `Async` row) `Promise<inner>` return means an
    // `Async` closure's body produces `inner`, not the `Promise`.
    // The expected-promise case is deferred until the performed
    // row is known (infer the body unannotated, then decide); the
    // annotated case knows from the declared row up front.
    let promise_inner = |ty: &Type| match self.resolve(ty).data().clone() {
      TypeData::Promise(inner) => Some((*inner).clone()),
      _ => None,
    };
    let declared_async = declared_row
      .as_ref()
      .is_some_and(|row| self.row_definitely_async(row));
    let expected_promise_inner = if annotated_ret.is_none() {
      expected_fn
        .as_ref()
        .and_then(|(_, ret, _)| promise_inner(ret))
    } else {
      None
    };
    let annotated_body_expected = annotated_ret
      .as_ref()
      .filter(|_| declared_async)
      .and_then(promise_inner);
    self.scopes.push(scope);
    self.return_stack.push(ret_ty.clone());
    // A closure gets a fresh row variable's worth of frame: what its
    // body performs is the closure's own row (generalised for named
    // functions only, ADR-0007).
    self.effect_frames.push(EffectFrame::default());
    // A closure body runs only when called: facts after the
    // definition merge over the pre-body state and the body end
    // (may-style for taint/alias, must-agree for genuine/
    // provenance), while flow inside the body is straight-line.
    let before_body = self.facts_snapshot();
    // The extern-argument context ends at this closure: a closure
    // nested in the body is not itself a JS callback.
    let saved_extern_arg_depth = std::mem::replace(&mut self.extern_arg_depth, 0);
    let mut deferred_body_ty: Option<Type> = None;
    // S5: a `()`-returning closure discards its body value.
    let infer_body = |this: &mut Self, expected_ty: &Type| {
      if this.is_unit_ty(expected_ty) {
        let ty = this.infer_as_unit(body_id);
        let unit = this.discard_to_unit(&ty);
        if !unit.is_never() {
          this.expr_types.insert(body_id, unit.clone());
        }
        unit
      } else {
        this.infer(body_id, Some(expected_ty))
      }
    };
    if let Some(inner) = &annotated_body_expected {
      let _ = infer_body(self, inner);
    } else if annotated_ret.is_some() || expected_promise_inner.is_none() && expected_fn.is_some() {
      let _ = infer_body(self, &ret_ty);
    } else if expected_promise_inner.is_some() {
      let inner_is_unit = expected_promise_inner
        .as_ref()
        .is_some_and(|ty| self.is_unit_ty(ty));
      deferred_body_ty = Some(if inner_is_unit {
        let ty = self.infer_as_unit(body_id);
        let unit = self.discard_to_unit(&ty);
        if !unit.is_never() {
          self.expr_types.insert(body_id, unit.clone());
        }
        unit
      } else {
        self.infer(body_id, None)
      });
    } else {
      let body_ty = self.infer(body_id, None);
      let _ = self.assignable(&ret_ty, &body_ty);
    }
    self.extern_arg_depth = saved_extern_arg_depth;
    // An extern-callback parameter the body never pinned (no
    // arithmetic, call or member shape solved it) really is a
    // JavaScript value: bind it to `Extern` now, so no
    // `togi/needs-type-annotation` is owed for it (the shadow TS
    // checker validates it against the real signature). A
    // parameter the body did pin keeps that type.
    if extern_callback {
      for (param, ty) in params.iter().zip(&param_tys) {
        if param.ty.is_none()
          && param.pattern.is_none()
          && let TypeData::Var(var) = self.resolve(ty).data()
        {
          let var = *var;
          let _ = self.bind_var(var, &Type::extern_());
        }
      }
    }
    let body_end = self.facts_snapshot();
    self.restore_merged_facts(&[before_body, body_end]);
    let mut performed = self.effect_frames.pop().unwrap_or_default();
    if self.explain {
      self.keep_closure_edges(id, &mut performed);
    }
    self.return_stack.pop();
    self.scopes.pop();
    let performed_row = EffectRow {
      effects: performed.effects,
      vars: performed.vars,
    };
    let closure_row = match &declared_row {
      Some(declared) => {
        if !row_subset_decl(&self.prune_row(&performed_row), declared) {
          let extra = self.extra_effect_names(declared, &performed_row);
          self.issues.push(TypeIssue::new(
            EFFECT_MISMATCH_CODE,
            format!(
              "this closure performs {} which its declared row `with {}` does not allow",
              extra.join(" + "),
              declared.display()
            ),
            IssueAt::Expr(id),
          ));
        }
        declared.clone()
      },
      None => performed_row,
    };
    if let (Some(inner), Some(body_ty)) = (&expected_promise_inner, &deferred_body_ty) {
      if self.row_definitely_async(&closure_row) {
        if !self.assignable_snapshot(inner, body_ty) {
          let expected_text = expected_fn
            .as_ref()
            .map_or_else(String::new, |(_, ret, _)| {
              self.prune(ret).print_abbreviated()
            });
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            format!(
              "expected {expected_text}, found {}",
              self.prune(body_ty).print_abbreviated()
            ),
            IssueAt::Expr(body_id),
          ));
        }
        ret_ty = inner.clone();
      } else {
        // Not an `Async` crossing: the found return is the body's
        // own type (a pure `Int` return does not become a
        // `Promise` here), checked against the expected `Promise`
        // return now — the deferred body was inferred without an
        // expected type, so no other check compares them.
        if !self.assignable_snapshot(&ret_ty, body_ty) {
          let expected_text = expected_fn
            .as_ref()
            .map_or_else(String::new, |(_, ret, _)| {
              self.prune(ret).print_abbreviated()
            });
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            format!(
              "expected {expected_text}, found {}",
              self.prune(body_ty).print_abbreviated()
            ),
            IssueAt::Expr(body_id),
          ));
        }
        ret_ty.clone_from(body_ty);
      }
    }
    if let Some((_, expected_ret, expected_row)) = &expected_fn
      && !self.async_function_fits_promise(expected_ret, expected_row, &ret_ty, &closure_row)
      && !self.row_assignable(expected_row, &closure_row)
    {
      let extra = self.extra_effect_names(expected_row, &closure_row);
      let expected_text =
        expected.map_or_else(String::new, |ty| self.prune(ty).print_abbreviated());
      self.issues.push(TypeIssue::new(
        EFFECT_MISMATCH_CODE,
        format!(
          "expected {expected_text}, found a function performing {}; the expected type does not allow {}",
          closure_row.display(),
          extra.join(" + ")
        ),
        IssueAt::Expr(id),
      ));
    }
    Type::function_with_effects(param_tys, ret_ty, closure_row)
  }
}
