use super::{
  ArgRef,
  Checker,
  EFFECT_MISMATCH_CODE,
  EffectRow,
  EffectVar,
  Expr,
  ExprId,
  IntrinsicCall,
  IntrinsicCallKind,
  IssueAt,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
};

impl Checker<'_> {
  /// Infers one argument of an intrinsic method call against its
  /// expected type; a missing or spread argument infers unchecked.
  pub(super) fn intrinsic_arg(
    &mut self,
    args: &[ArgRef],
    index: usize,
    expected: Option<&Type>,
  ) -> Type {
    match args.get(index) {
      Some(arg) if !arg.spread => self.infer(arg.expr, expected),
      Some(arg) => self.infer(arg.expr, None),
      None => expected.cloned().unwrap_or_else(|| self.fresh()),
    }
  }

  /// The payload type an expected `Option`/`Result` would pin for
  /// a method whose result is an `Option`/`Result` (the `U` in
  /// `map`/`andThen`), when the call site wrote one.
  pub(super) fn expected_inner(&self, expected: Option<&Type>, is_result: bool) -> Option<Type> {
    let expected = self.resolve(expected?);
    if is_result {
      expected.result_args().map(|(ok, _)| ok)
    } else {
      expected.option_inner()
    }
  }

  /// G3g: the declared `Option<T>` payload `T` for a plain-name
  /// receiver currently refined to `T` by a G3f guard, else `None`.
  pub(super) fn refined_declared_inner(&self, callee: ExprId) -> Option<Type> {
    let Expr::Member { object, .. } = self.body.exprs.get(callee.index())? else {
      return None;
    };
    self.declared_option_inner(*object)
  }

  /// The payload `T` of the `Option<T>` the plain name `object` was
  /// declared with, where a guard has refined it to `T`. A binding of
  /// the same name inside the guard is not the refined one.
  pub(super) fn declared_option_inner(&self, object: ExprId) -> Option<Type> {
    let name = match self.body.exprs.get(object.index()) {
      Some(Expr::Name(name)) => name,
      Some(Expr::Path(segments)) if segments.len() == 1 => segments.first()?,
      _ => return None,
    };
    let scope = self
      .scopes
      .iter()
      .rev()
      .find(|scope| scope.contains_key(name))?;
    scope.present(name).map(|inner| self.resolve(inner))
  }

  /// Types a call to an `Option`/`Result` intrinsic method
  /// (ADR-0024 names, the spec's list): the receiver's type picks
  /// the method table, `Option<T>` methods are separate from
  /// `Result<T, E>` ones, and the call is recorded for codegen's
  /// inline emission. `None` when the name is no intrinsic, when
  /// `map` belongs to a collection receiver, or when the receiver
  /// is `Extern` (the interim hole: an ordinary member call,
  /// unchecked), except the `isSome`/`isNone` predicates, which an
  /// `Extern` receiver takes as the G3 nullable-domain guards
  /// (`Option<Extern>`): recorded as intrinsics returning `Bool`,
  /// so codegen emits the loose `!= null`/`== null` test that is
  /// correct for a JavaScript `null` (and an `undefined` absence);
  /// and `unwrapOr`, which an `Extern` receiver (a nullable
  /// JavaScript value such as `string | null`) also takes as the
  /// `Option<Extern>` intrinsic returning `Extern`: JavaScript
  /// has no `unwrapOr` method, so leaving it an ordinary member
  /// call would emit a call to a method that does not exist at
  /// runtime, while recording it emits the same loose null test
  /// with the default on the absent branch. Other methods keep
  /// the hole.
  /// An `Unknown` receiver is rejected instead
  /// (ADR-0004). A variable receiver binds to the table the
  /// method name (or an expected `Option`/`Result` result) calls
  /// for; an ambiguous method defaults to `Option`, as `?` does.
  #[allow(
    clippy::too_many_lines,
    reason = "receiver classification plus the two method tables' shared framing"
  )]
  pub(super) fn apply_intrinsic(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    name: &str,
    object_ty: &Type,
    arg_refs: &[ArgRef],
    expected: Option<&Type>,
  ) -> Option<Type> {
    let kind = IntrinsicCallKind::from_method(name)?;
    let pruned = self.resolve(object_ty);
    let result_only = kind.is_result_only();
    let option_only = kind.is_option_only();
    // G3g: a G3f-refined receiver's current type is the payload,
    // but intrinsic classification consults its declared type;
    // ordinary uses keep the refined type.
    let declared_inner = if pruned.option_inner().is_none() && pruned.result_args().is_none() {
      self.refined_declared_inner(callee)
    } else {
      None
    };
    let (is_result, ok_ty, err_ty): (bool, Type, Option<Type>) =
      if let Some(inner) = pruned.option_inner() {
        (false, inner, None)
      } else if let Some((ok, err)) = pruned.result_args() {
        (true, ok, Some(err))
      } else if let Some(inner) = declared_inner {
        (false, inner, None)
      } else if matches!(pruned.data(), TypeData::Unknown) {
        // ADR-0004: an undecoded `Unknown` receiver has no
        // Option/Result methods — decode it into a concrete type
        // first instead of falling through to the unchecked hole.
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!(
            "`{name}` is an Option/Result method, found {}",
            pruned.print_abbreviated()
          ),
          IssueAt::Expr(callee),
        ));
        for arg in arg_refs {
          let _ = self.infer(arg.expr, None);
        }
        return Some(Type::extern_());
      } else if matches!(pruned.data(), TypeData::Extern) && kind.is_extern_guard() {
        // G3(c): the predicate guards on a nullable extern value;
        // `unwrapOr` defaults it (see the doc comment).
        (false, Type::extern_(), None)
      } else if matches!(pruned.data(), TypeData::Extern)
        || kind == IntrinsicCallKind::Map && !matches!(pruned.data(), TypeData::Var(_))
      {
        // The opaque hole, and `map` on a collection receiver
        // (an ordinary JavaScript call, handled by the caller).
        return None;
      } else if let TypeData::Var(id) = pruned.data() {
        let id = *id;
        let from_expected = !result_only
          && matches!(
            kind,
            IntrinsicCallKind::Map | IntrinsicCallKind::AndThen | IntrinsicCallKind::OrElse
          )
          && expected.is_some_and(|ty| self.resolve(ty).result_args().is_some());
        let ok = self.fresh();
        if result_only || from_expected {
          let err = self.fresh();
          let _ = self.bind_var(id, &Type::result(ok.clone(), err.clone()));
          (true, ok, Some(err))
        } else {
          let _ = self.bind_var(id, &Type::option(ok.clone()));
          (false, ok, None)
        }
      } else {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!(
            "`{name}` is an Option/Result method, found {}",
            pruned.print_abbreviated()
          ),
          IssueAt::Expr(callee),
        ));
        for arg in arg_refs {
          let _ = self.infer(arg.expr, None);
        }
        return Some(Type::extern_());
      };
    self.intrinsic_calls.insert(call_id, IntrinsicCall {
      method: name.to_owned(),
      kind,
      is_result,
    });
    if (option_only && is_result) || (result_only && !is_result) {
      let (owner, other) = if is_result {
        ("Result", "an Option")
      } else {
        ("Option", "a Result")
      };
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!("`{name}` is a {owner} method, not {other} value"),
        IssueAt::Expr(callee),
      ));
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Some(Type::extern_());
    }
    let arity = kind.arity();
    if arg_refs.len() != arity {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!("expected {arity} arguments, found {}", arg_refs.len()),
        IssueAt::Expr(call_id),
      ));
    }
    let (param, ret) = if is_result {
      let err = err_ty.unwrap_or_else(Type::unknown);
      self.result_intrinsic(kind, &ok_ty, &err, arg_refs, expected)
    } else {
      self.option_intrinsic(kind, &ok_ty, arg_refs, expected)
    };
    // The intrinsic itself is pure (spec), but a callback it invokes
    // performs its own effects here.
    if let Some(param_ty) = &param
      && let Some(row) = self.resolve(param_ty).effect_row()
    {
      // A callback whose row concretely performs `Async` can only be
      // emitted by calling it, which would store the promise as the
      // `Option`/`Result` payload — a wrong value. (A literal closure
      // is never inlined here: its `.await` escapes the enclosing
      // function.) The same holds for a concrete `ctl` callback that
      // is not a literal closure (those inline into the branch, where
      // the enclosing generator drives them). Effect-variable rows
      // stay accepted: each variant inlines or delegates statically.
      let is_function = matches!(self.resolve(param_ty).data(), TypeData::Function { .. });
      let arg = arg_refs.first().filter(|arg| !arg.spread);
      let literal_closure = arg.is_some_and(|arg| {
        matches!(
          self.body.exprs.get(arg.expr.index()),
          Some(Expr::Closure { .. })
        )
      });
      let ctl_names: Vec<String> = row
        .effects
        .iter()
        .filter(|app| crate::signatures::effect_has_ctl(self.db, self.package, &app.decl))
        .map(|app| app.name.clone())
        .collect();
      // Only kinds that invoke the argument have this problem:
      // `unwrapOr` merely returns its default value, function or not.
      let invokes = matches!(
        kind,
        IntrinsicCallKind::Map
          | IntrinsicCallKind::MapErr
          | IntrinsicCallKind::AndThen
          | IntrinsicCallKind::OrElse
          | IntrinsicCallKind::UnwrapOrElse
      );
      let rejected = invokes
        && is_function
        && arg.is_some()
        && (self.row_definitely_async(&row) || (!ctl_names.is_empty() && !literal_closure));
      if rejected {
        let what = if self.row_definitely_async(&row) {
          "an `Async` function".to_owned()
        } else {
          format!(
            "a function performing ctl effect{} {}",
            if ctl_names.len() == 1 { "" } else { "s" },
            ctl_names.join(", ")
          )
        };
        self.issues.push(TypeIssue::new(
          EFFECT_MISMATCH_CODE,
          format!(
            "{what} cannot be passed to `{name}` here: the {owner} would \
             hold its promise or generator as a value; map over an \
             `Array`, or handle the effect inside the callback",
            owner = if is_result { "Result" } else { "Option" },
          ),
          IssueAt::Expr(arg.expect("checked above").expr),
        ));
      }
      self.trace_builtin(call_id, &row, arg_refs);
      self.add_row(&row, call_id);
    }
    let params = param.map_or_else(Vec::new, |param| vec![param]);
    self
      .expr_types
      .insert(callee, Type::function(params, ret.clone()));
    Some(ret)
  }

  /// A fresh row variable row for an effect-polymorphic callback.
  pub(super) fn fresh_callback_row(&mut self) -> EffectRow {
    EffectRow {
      effects: Vec::new(),
      vars: vec![EffectVar::Var(self.fresh_row_var())],
    }
  }

  /// An intrinsic callback type: effect-polymorphic (a fresh row
  /// variable), like the built-in collection callbacks.
  pub(super) fn callback_type(&mut self, params: Vec<Type>, ret: Type) -> Type {
    let row = self.fresh_callback_row();
    Type::function_with_effects(params, ret, row)
  }

  /// The `Option<T>` intrinsic method tables: each arm infers the
  /// (at most one) argument against the type the method dictates
  /// and returns the argument type and the result type.
  pub(super) fn option_intrinsic(
    &mut self,
    kind: IntrinsicCallKind,
    ok_ty: &Type,
    arg_refs: &[ArgRef],
    expected: Option<&Type>,
  ) -> (Option<Type>, Type) {
    match kind {
      IntrinsicCallKind::UnwrapOr => {
        self.intrinsic_arg(arg_refs, 0, Some(ok_ty));
        (Some(ok_ty.clone()), ok_ty.clone())
      },
      IntrinsicCallKind::UnwrapOrElse => {
        let fn_ty = self.callback_type(Vec::new(), ok_ty.clone());
        self.intrinsic_arg(arg_refs, 0, Some(&fn_ty));
        (Some(fn_ty), ok_ty.clone())
      },
      IntrinsicCallKind::Map => {
        let out = self
          .expected_inner(expected, false)
          .unwrap_or_else(|| self.fresh());
        let fn_ty = self.callback_type(vec![ok_ty.clone()], out.clone());
        self.intrinsic_arg(arg_refs, 0, Some(&fn_ty));
        (Some(fn_ty), Type::option(out))
      },
      IntrinsicCallKind::AndThen => {
        let out = self
          .expected_inner(expected, false)
          .unwrap_or_else(|| self.fresh());
        let fn_ty = self.callback_type(vec![ok_ty.clone()], Type::option(out.clone()));
        self.intrinsic_arg(arg_refs, 0, Some(&fn_ty));
        (Some(fn_ty), Type::option(out))
      },
      IntrinsicCallKind::OrElse => {
        let fn_ty = self.callback_type(Vec::new(), Type::option(ok_ty.clone()));
        self.intrinsic_arg(arg_refs, 0, Some(&fn_ty));
        (Some(fn_ty), Type::option(ok_ty.clone()))
      },
      IntrinsicCallKind::Expect => {
        let message = Type::string();
        self.intrinsic_arg(arg_refs, 0, Some(&message));
        (Some(message), ok_ty.clone())
      },
      IntrinsicCallKind::OkOr => {
        let err = match expected {
          Some(ty) => self
            .resolve(ty)
            .result_args()
            .map_or_else(|| self.fresh(), |(_, err)| err),
          None => self.fresh(),
        };
        self.intrinsic_arg(arg_refs, 0, Some(&err));
        (Some(err.clone()), Type::result(ok_ty.clone(), err))
      },
      IntrinsicCallKind::IsSome | IntrinsicCallKind::IsNone => (None, Type::bool_()),
      _ => (None, ok_ty.clone()),
    }
  }

  /// The `Result<T, E>` intrinsic method tables: `map` transforms
  /// the `Ok` value, `mapErr` the error, `ok`/`err` project to
  /// `Option`, and the rest mirror `Option`'s payload rules.
  pub(super) fn result_intrinsic(
    &mut self,
    kind: IntrinsicCallKind,
    ok_ty: &Type,
    err_ty: &Type,
    arg_refs: &[ArgRef],
    expected: Option<&Type>,
  ) -> (Option<Type>, Type) {
    match kind {
      IntrinsicCallKind::UnwrapOr => {
        self.intrinsic_arg(arg_refs, 0, Some(ok_ty));
        (Some(ok_ty.clone()), ok_ty.clone())
      },
      IntrinsicCallKind::UnwrapOrElse => {
        let fn_ty = self.callback_type(vec![err_ty.clone()], ok_ty.clone());
        self.intrinsic_arg(arg_refs, 0, Some(&fn_ty));
        (Some(fn_ty), ok_ty.clone())
      },
      IntrinsicCallKind::Map => {
        let out = self
          .expected_inner(expected, true)
          .unwrap_or_else(|| self.fresh());
        let fn_ty = self.callback_type(vec![ok_ty.clone()], out.clone());
        self.intrinsic_arg(arg_refs, 0, Some(&fn_ty));
        (Some(fn_ty), Type::result(out, err_ty.clone()))
      },
      IntrinsicCallKind::MapErr => {
        let out = expected
          .and_then(|ty| self.resolve(ty).result_args())
          .map_or_else(|| self.fresh(), |(_, err)| err);
        let fn_ty = self.callback_type(vec![err_ty.clone()], out.clone());
        self.intrinsic_arg(arg_refs, 0, Some(&fn_ty));
        (Some(fn_ty), Type::result(ok_ty.clone(), out))
      },
      IntrinsicCallKind::AndThen => {
        let out = self
          .expected_inner(expected, true)
          .unwrap_or_else(|| self.fresh());
        let fn_ty = self.callback_type(
          vec![ok_ty.clone()],
          Type::result(out.clone(), err_ty.clone()),
        );
        self.intrinsic_arg(arg_refs, 0, Some(&fn_ty));
        (Some(fn_ty), Type::result(out, err_ty.clone()))
      },
      IntrinsicCallKind::OrElse => {
        let out = expected
          .and_then(|ty| self.resolve(ty).result_args())
          .map_or_else(|| self.fresh(), |(_, err)| err);
        let fn_ty = self.callback_type(
          vec![err_ty.clone()],
          Type::result(ok_ty.clone(), out.clone()),
        );
        self.intrinsic_arg(arg_refs, 0, Some(&fn_ty));
        (Some(fn_ty), Type::result(ok_ty.clone(), out))
      },
      IntrinsicCallKind::Expect => {
        let message = Type::string();
        self.intrinsic_arg(arg_refs, 0, Some(&message));
        (Some(message), ok_ty.clone())
      },
      IntrinsicCallKind::Ok => (None, Type::option(ok_ty.clone())),
      IntrinsicCallKind::Err => (None, Type::option(err_ty.clone())),
      IntrinsicCallKind::IsOk | IntrinsicCallKind::IsErr => (None, Type::bool_()),
      _ => (None, ok_ty.clone()),
    }
  }
}
