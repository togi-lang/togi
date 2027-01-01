use super::{
  ArgContext,
  ArgRef,
  CallArg,
  Checker,
  ConstructorKind,
  EffectRow,
  Expr,
  ExprId,
  HirTypeId,
  IssueAt,
  ResolvedExpr,
  Statement,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  pattern_names,
};

impl Checker<'_> {
  pub(super) fn infer_call(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    args: &[CallArg],
    type_args: &[HirTypeId],
    expected: Option<&Type>,
  ) -> Type {
    let arg_refs: Vec<ArgRef> = args
      .iter()
      .map(|arg| match arg {
        CallArg::Positional(id) => ArgRef {
          expr: *id,
          named: None,
          spread: false,
        },
        CallArg::Named { key, value } => ArgRef {
          expr: *value,
          named: Some(key.clone()),
          spread: false,
        },
        CallArg::Spread(id) => ArgRef {
          expr: *id,
          named: None,
          spread: true,
        },
      })
      .collect();
    self.apply_call(call_id, callee, &arg_refs, type_args, expected)
  }

  /// ADR-0024: `toJs()` is a call-form conversion valid only on
  /// `Array`/`Map` receivers. On a live `JsArray`/`JsMap` (or an
  /// `Extern` receiver) it is rejected before the lenient
  /// fallthrough accepts it through the `Extern` hole and codegen
  /// emits a call to a missing runtime method; a user method
  /// named `toJs` has already won by the time this runs. `None`
  /// when the call is not a rejected `toJs`.
  fn reject_js_conversion_call(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    name: &str,
    object_ty: &Type,
    arg_refs: &[ArgRef],
  ) -> Option<Type> {
    if name != "toJs" || !self.js_conversion_call_rejected(object_ty) {
      return None;
    }
    let shown = self.resolve(object_ty).print_abbreviated();
    self.issues.push(TypeIssue::new(
      TYPE_MISMATCH_CODE,
      format!(
        "`toJs()` copies an `Array`/`Map` to its JavaScript reference kind; it is not available on `{shown}`"
      ),
      IssueAt::Expr(callee),
    ));
    for arg in arg_refs {
      let _ = self.infer(arg.expr, None);
    }
    self.call_rows.insert(call_id, EffectRow::empty());
    Some(Type::extern_())
  }

  /// Applies a call with the extern-argument context reset: an
  /// enclosing `Extern` call's argument depth must not leak across
  /// this call boundary (`externFn(consume(x => …))` — `consume`
  /// is a togi function, so its closure argument is not a JS
  /// callback). A nested call on an `Extern` callee re-raises the
  /// depth for its own direct arguments via `infer_extern_arg`.
  pub(super) fn apply_call(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    arg_refs: &[ArgRef],
    type_args: &[HirTypeId],
    expected: Option<&Type>,
  ) -> Type {
    let saved_extern_arg_depth = std::mem::replace(&mut self.extern_arg_depth, 0);
    let result = self.apply_call_inner(call_id, callee, arg_refs, type_args, expected);
    self.extern_arg_depth = saved_extern_arg_depth;
    result
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per callee kind (constructor, operation, method, member, plain)"
  )]
  fn apply_call_inner(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    arg_refs: &[ArgRef],
    type_args: &[HirTypeId],
    expected: Option<&Type>,
  ) -> Type {
    if let Some(ResolvedExpr::Constructor(target)) = self.resolved_exprs.get(&callee).cloned() {
      // A bare variant several enums provide: the expected type of
      // the whole call is what chooses among the candidates
      // (ADR-0023); a qualified or unique constructor records no
      // candidates and is used as resolved.
      let target = if let Some(candidates) = self.expr_candidates.get(&callee).cloned() {
        let name = target.name.as_str();
        let chosen = self.choose_variant(&candidates, expected, IssueAt::Expr(callee), name);
        self.expr_choices.insert(callee, chosen.clone());
        chosen
      } else {
        target
      };
      let segments = self.path_segments(callee);
      let result = self.constructor_call(call_id, &target, &segments, arg_refs, expected);
      if target.kind == ConstructorKind::Some
        && let Some(inner) = result.option_inner()
      {
        self.some_payloads.insert(call_id, inner);
      }
      return result;
    }
    if let Some(ResolvedExpr::Never(_)) = self.resolved_exprs.get(&callee) {
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Type::never();
    }
    if let Some(ResolvedExpr::Operation(target)) = self.resolved_exprs.get(&callee).cloned() {
      return self.apply_operation(call_id, callee, &target, arg_refs);
    }
    if let Some(ResolvedExpr::Method(target)) = self.resolved_exprs.get(&callee).cloned() {
      return self.apply_method_path(call_id, callee, &target, arg_refs, type_args);
    }
    if let Some(ResolvedExpr::Derived(target)) = self.resolved_exprs.get(&callee).cloned() {
      return self.apply_derived(call_id, callee, &target, arg_refs);
    }
    if matches!(
      self.resolved_exprs.get(&callee),
      Some(ResolvedExpr::InspectBuiltin)
    ) {
      return self.apply_inspect(call_id, callee, arg_refs);
    }
    // The built-in associated constructors (`Map::new()` /
    // `Set::new()`, ADR-0024's native collections).
    if let Some(ResolvedExpr::BuiltinNew(name)) = self.resolved_exprs.get(&callee).cloned() {
      return self.apply_builtin_new(call_id, callee, &name, arg_refs, type_args);
    }
    // The built-in `decode::<T>(raw)` (ADR-0009's inline form): a bare
    // `decode` name resolution did not bind (a local or module-level
    // `decode` shadows it and takes the ordinary paths below).
    if let Some(result) = self.apply_decode_builtin(call_id, callee, arg_refs, type_args) {
      return result;
    }
    // The pure JavaScript numeric coercions (`Number(x)`,
    // `parseInt(s, radix?)`, `parseFloat(s)`): no `Js` effect,
    // result `Number`. A local, module-level or imported binding of
    // the same name shadows the global and takes the ordinary paths.
    if let Some(result) = self.apply_pure_number_global(call_id, callee, arg_refs) {
      return result;
    }
    // A turbofish pins a generic function's type arguments instead of
    // inferring them from the arguments.
    if !type_args.is_empty()
      && let Some(result) = self.apply_turbofish(call_id, callee, arg_refs, type_args)
    {
      return result;
    }
    // A member callee: infer the receiver once. A user method on a
    // nominal receiver wins over the intrinsic and built-in tables
    // (and over a same-named field of function type, for calls); a
    // built-in collection member (the spec table) applies leniently
    // — JavaScript's optional trailing arguments may simply be absent.
    if let Some(Expr::Member { object, name }) = self.body.exprs.get(callee.index()).cloned() {
      let object_ty = self.infer(object, None);
      if let Some((sig, fn_ty)) = self.namespace_function_binding(object, &name) {
        self.expr_types.insert(callee, fn_ty.clone());
        let context = ArgContext::from_signature(&sig, sig.name.clone());
        let instantiated = self.instantiated_generics.clone();
        let result = self.apply_function(call_id, callee, &fn_ty, arg_refs, Some(&context));
        self.check_call_bounds(call_id, &sig, &sig.name.clone(), &instantiated);
        return result;
      }
      // The built-in `Ref<T>` methods are pure and allowed on an
      // immutable binding (that is the point of the cell): no
      // mutability or mutable-capture gate applies.
      let pruned_ref = self.resolve(&object_ty);
      if pruned_ref.is_ref() && matches!(name.as_str(), "get" | "set" | "update") {
        let inner = pruned_ref.ref_inner().unwrap_or_else(Type::unknown);
        return self.apply_ref_member(call_id, &name, &inner, arg_refs);
      }
      if let Some(result) = self.apply_method_member(
        call_id, callee, object, &name, &object_ty, arg_refs, type_args,
      ) {
        return result;
      }
      if let Some(result) =
        self.apply_intrinsic(call_id, callee, &name, &object_ty, arg_refs, expected)
      {
        return result;
      }
      if let Some(result) =
        self.reject_js_conversion_call(call_id, callee, &name, &object_ty, arg_refs)
      {
        return result;
      }
      if let Some(fn_ty) = self.member_function_type(&object_ty, &name) {
        self.expr_types.insert(callee, fn_ty.clone());
        return self.apply_builtin_member(call_id, &fn_ty, arg_refs);
      }
      self.check_no_field(callee, &object_ty, &name);
      let member_ty = self.member_result(&object_ty, &name, IssueAt::Expr(callee));
      self.expr_types.insert(callee, member_ty.clone());
      return self.apply_function(call_id, callee, &member_ty, arg_refs, None);
    }
    // A directly applied closure: see `apply_direct_closure`.
    if type_args.is_empty()
      && let Some(result) = self.apply_direct_closure(call_id, callee, arg_refs, expected)
    {
      return result;
    }
    // A pipe reuses this with the left value already inferred; a plain
    // call infers the callee here.
    let segments = self.path_segments(callee);
    let resolved_sig = self.resolve_callee_signature(&segments);
    let context = resolved_sig
      .as_ref()
      .map(|(sig, _)| ArgContext::from_signature(sig, sig.name.clone()));
    self.instantiated_generics.clear();
    let callee_ty = self.infer(callee, None);
    let instantiated = self.instantiated_generics.clone();
    let result = self.apply_function(call_id, callee, &callee_ty, arg_refs, context.as_ref());
    if let Some((sig, _)) = resolved_sig.as_ref() {
      let callee_name = sig.name.clone();
      self.check_call_bounds(call_id, sig, &callee_name, &instantiated);
    }
    result
  }

  /// Applies a pure numeric global (`Number(x)`, `parseInt(s,
  /// radix?)`, `parseFloat(s)`): no `Js` effect, result `Number`.
  /// `None` when the callee is not a bare unshadowed global of one
  /// of those names.
  pub(super) fn apply_pure_number_global(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    arg_refs: &[ArgRef],
  ) -> Option<Type> {
    let segments = self.path_segments(callee);
    let [name] = segments.as_slice() else {
      return None;
    };
    if !matches!(name.as_str(), "Number" | "parseInt" | "parseFloat") {
      return None;
    }
    // Any binding of the same name shadows the global: a local, a
    // module-level `fn` or `let`, or an import — including a
    // non-togi (JavaScript) import, whose binding has no traced
    // signature but still binds the name in this module.
    let shadowed = self.scopes.iter().any(|scope| scope.contains_key(name))
      || self.module_lets.contains_key(name.as_str())
      || self.tree.items.iter().any(|item| {
        matches!(item, togi_hir::Item::Function(f) if f.name == *name && !f.is_method())
          || matches!(item, togi_hir::Item::Import(import) if import.bindings.iter().any(|binding| binding.local == *name))
      })
      || self.imported_signature(name).is_some()
      || self.tree.items.iter().any(|item| {
        let togi_hir::Item::TopLevel(top) = item else {
          return false;
        };
        let top_body = togi_hir::function_body(self.db, self.file, top.id);
        top_body.statements.iter().any(|statement| {
          matches!(statement, Statement::Let { pattern, .. }
            if pattern_names(top_body, *pattern).iter().any(|bound| bound == name.as_str()))
        })
      });
    if shadowed {
      return None;
    }
    let (min, max) = match name.as_str() {
      "Number" => (0, 1),
      "parseInt" => (1, 2),
      _ => (1, 1),
    };
    if arg_refs.len() < min || arg_refs.len() > max {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "expected {} argument{}, found {}",
          if min == max {
            min.to_string()
          } else {
            format!("{min}..={max}")
          },
          if min == max && min == 1 { "" } else { "s" },
          arg_refs.len()
        ),
        IssueAt::Expr(call_id),
      ));
    }
    for arg in arg_refs {
      let _ = self.infer(arg.expr, None);
    }
    self.call_rows.insert(call_id, EffectRow::empty());
    Some(Type::number())
  }

  /// Applies a built-in `Ref<T>` method (`get`/`set`/`update`):
  /// pure, with no mutability gate — an immutable `let r =
  /// Ref::new(…)` may be mutated through the cell from any closure
  /// that captures `r`.
  pub(super) fn apply_ref_member(
    &mut self,
    call_id: ExprId,
    name: &str,
    inner: &Type,
    arg_refs: &[ArgRef],
  ) -> Type {
    let expected_args = match name {
      "get" => 0,
      _ => 1,
    };
    if arg_refs.len() != expected_args || arg_refs.iter().any(|arg| arg.spread) {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "`Ref::{name}` expected {expected_args} argument{}, found {}",
          if expected_args == 1 { "" } else { "s" },
          arg_refs.len()
        ),
        IssueAt::Expr(call_id),
      ));
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      self.call_rows.insert(call_id, EffectRow::empty());
      return if name == "get" {
        inner.clone()
      } else {
        Type::unit()
      };
    }
    self.call_rows.insert(call_id, EffectRow::empty());
    match name {
      "get" => inner.clone(),
      "set" => {
        let _ = self.infer(arg_refs[0].expr, Some(inner));
        Type::unit()
      },
      _ => {
        // `update(f: fn(T) -> T)`: `f` is invoked by the cell, so
        // the callback's own effect row is performed here.
        let fn_ty = Type::function_with_effects(
          vec![inner.clone()],
          inner.clone(),
          self.fresh_callback_row(),
        );
        let arg_ty = self.infer(arg_refs[0].expr, Some(&fn_ty));
        if let TypeData::Function { effects, .. } = self.resolve(&arg_ty).data().clone() {
          let row = effects;
          self.trace_builtin(call_id, &row, &arg_refs[.. 1]);
          self.add_row(&row, call_id);
        }
        Type::unit()
      },
    }
  }

  /// Applies a directly applied closure (`(x => …)(lhs)`, which is
  /// also how a pipe segment `lhs |> x => …` and a lifted segment
  /// `lhs |> _.method(…)` lower), when every parameter is
  /// unannotated and every argument is positional: infer the
  /// arguments first and hand their types to the closure as its
  /// expected parameter types, so the body is checked against known
  /// types. Inferring the closure first would leave an unannotated
  /// parameter unconstrained while its body is checked —
  /// `x.map(…)` on a fresh variable then defaults to `Option::map`.
  /// `None` (the caller falls back to the ordinary path) for any
  /// other callee or argument shape.
  pub(super) fn apply_direct_closure(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    arg_refs: &[ArgRef],
    expected: Option<&Type>,
  ) -> Option<Type> {
    if !arg_refs
      .iter()
      .all(|arg| arg.named.is_none() && !arg.spread)
    {
      return None;
    }
    let Expr::Closure {
      params,
      return_type,
      effects,
      body,
    } = self.body.exprs.get(callee.index()).cloned()?
    else {
      return None;
    };
    if !params.iter().all(|param| param.ty.is_none()) {
      return None;
    }
    let arg_tys: Vec<Type> = arg_refs
      .iter()
      .map(|arg| self.infer(arg.expr, None))
      .collect();
    if params.len() != arg_tys.len() {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "expected {} arguments, found {}",
          params.len(),
          arg_tys.len()
        ),
        IssueAt::Expr(call_id),
      ));
    }
    let ret_ty = expected.cloned().unwrap_or_else(|| self.fresh());
    let expected_fn = Type::function_with_effects(arg_tys, ret_ty, self.fresh_callback_row());
    let callee_ty = self.infer_closure(
      callee,
      &params,
      return_type,
      effects.as_deref(),
      body,
      Some(&expected_fn),
    );
    self.expr_types.insert(callee, callee_ty.clone());
    if let TypeData::Function {
      params, effects, ..
    } = callee_ty.data()
    {
      self.call_rows.insert(call_id, effects.clone());
      self.trace_call(call_id, callee, effects, params, arg_refs);
      self.add_row(effects, call_id);
    }
    Some(match callee_ty.data() {
      TypeData::Function { ret, .. } => (**ret).clone(),
      _ => Type::extern_(),
    })
  }
}
