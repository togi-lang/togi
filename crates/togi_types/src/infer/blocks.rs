use super::{
  ArgRef,
  BuiltinBound,
  Checker,
  EffectOriginKind,
  EffectRow,
  Expr,
  ExprId,
  HABIT_NEW_COLLECTION_CODE,
  HirTypeId,
  IssueAt,
  NOT_CALLABLE_CODE,
  PropagateCheck,
  PropagateKind,
  ResolvedExpr,
  Statement,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  bounds::{SET_ELEM_REQUIREMENT, param_requirement, type_mentions_param},
  is_pure_extern_callee,
  native_js_app,
};

impl Checker<'_> {
  pub(super) fn infer_template(&mut self, exprs: &[ExprId]) -> Type {
    for expr_id in exprs {
      let ty = self.infer(*expr_id, None);
      // A parameter annotated `Unknown` (undecoded, untrusted
      // input) must not be interpolated into a string (ADR-0004):
      // decode it to a concrete type first. The `Extern` hole
      // still passes through unchecked, and an `Unknown` arising
      // from inference itself (a destructured element whose type
      // was never pinned) stays lenient — that is the checker's
      // placeholder, not declared-untrusted data.
      // A `let`-bound local aliasing an `Unknown` (e.g. `let v = u`
      // for an `Unknown` parameter `u`) is tainted the same way.
      // Pattern-bound names (a match arm's `Some(text)`, a parameter
      // pattern) stay lenient: their `Unknown` is the checker's
      // unpinned placeholder, not a declared alias. So the local
      // case additionally requires the name's latest recorded
      // binding to be the pattern of a `let` statement in this body.
      let interpolated_name = match self.body.exprs.get(expr_id.index()) {
        Some(Expr::Name(name)) => Some(name.clone()),
        _ => None,
      };
      let is_unknown_param = interpolated_name.as_ref().is_some_and(|name| {
        self.signature.params.iter().any(|param| {
          param.name == *name && param.ty.as_ref().is_some_and(Type::is_unknown)
        }) || {
          let local_ty = self
            .scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name.as_str()));
          match local_ty {
            Some(bound) => {
              self.resolve(bound).is_unknown()
                && self.bindings.iter().rev().find(|(bound_name, _, _)| bound_name == name).is_some_and(|(_, _, pattern)| {
                  self.body.statements.iter().chain(self.body.exprs.iter().flat_map(|expr| match expr {
                    Expr::Block { statements, .. } => statements.as_slice(),
                    _ => &[],
                  })).any(|statement| matches!(statement, Statement::Let { pattern: let_pattern, .. } if let_pattern == pattern))
                })
            },
            None => self
              .module_lets
              .get(name.as_str())
              .is_some_and(|bound| self.resolve(bound).is_unknown()),
          }
        }
      });
      if is_unknown_param && self.resolve(&ty).is_unknown() {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          "cannot interpolate `Unknown` in a string; decode it first".to_owned(),
          IssueAt::Expr(*expr_id),
        ));
      }
      // Interpolating a value needs a scalar or an `Inspect`
      // type: anything else prints as `[object Object]` in
      // JavaScript. The `Extern` hole and undetermined types
      // pass unchecked, as above.
      let resolved = self.resolve(&ty);
      if !resolved.is_unknown() && !resolved.is_extern() && !resolved.is_never() {
        if super::deferred::mentions_var(&resolved) {
          // The type is not pinned yet (a `None` payload filled in
          // later): check `Inspect` once it settles instead of
          // accepting the interpolation unchecked.
          self.check_bounds_deferred(*expr_id, vec![(
            ty,
            BuiltinBound::Inspect,
            "string interpolation".to_owned(),
          )]);
        } else if !self.satisfies_bound(&resolved, BuiltinBound::Inspect) {
          self.report_unsatisfied_bound(
            *expr_id,
            &resolved,
            BuiltinBound::Inspect,
            "string interpolation",
          );
        }
      }
    }
    Type::string()
  }

  /// A tagged template `` tag`…${expr}…` ``: interpolations pass to the
  /// tag unchecked by `Inspect` (the tag decides how to render them).
  /// An extern tag (e.g. `sql`, `String.raw`) performs the `Js` effect
  /// unless it is a pure built-in (`String.raw`); shadow TS checks its
  /// signature natively. A togi function tag receives the quasis as
  /// `Array<String>` first, then one parameter per interpolation.
  pub(super) fn infer_tagged_template(
    &mut self,
    id: ExprId,
    tag: ExprId,
    exprs: &[ExprId],
  ) -> Type {
    let tag_ty = self.infer(tag, None);
    // Instantiate generics per use: freshen `Unknown` holes inside
    // a function-typed tag (a stored generic tag), as a local
    // function binding's lookup does.
    let tag_ty = if matches!(self.resolve(&tag_ty).data(), TypeData::Function { .. }) {
      self.instantiate_unknown_holes(&tag_ty)
    } else {
      tag_ty
    };
    let pruned = self.resolve(&tag_ty);
    match pruned.data().clone() {
      TypeData::Function {
        params,
        ret,
        effects: row,
      } => {
        if params.len() != exprs.len() + 1 {
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            format!(
              "expected {} arguments, found {}",
              params.len(),
              exprs.len() + 1
            ),
            IssueAt::Expr(id),
          ));
        }
        if let Some(first) = params.first() {
          let strings = Type::array(Type::string());
          if !self.assignable(first, &strings) {
            self.mismatch(IssueAt::Expr(tag), first, &strings);
          }
        }
        // Interpolations infer against their parameter types, so a
        // closure inside `${…}` gets its contextual parameter types.
        for (param, expr) in params.iter().skip(1).zip(exprs.iter()) {
          let expected = param.clone();
          let found = self.infer(*expr, Some(&expected));
          self.capture_argument_mismatch(*expr, &expected, &found);
        }
        for expr in exprs.iter().skip(params.len().saturating_sub(1)) {
          let _ = self.infer(*expr, None);
        }
        // Perform the tag's row, as a call would (after arguments,
        // so row variables they pinned read in bound form).
        self.add_row(&row, id);
        self.call_rows.insert(id, row);
        (*ret).clone()
      },
      TypeData::Var(var_id) => {
        let mut params = vec![Type::array(Type::string())];
        for _ in exprs {
          params.push(self.fresh());
        }
        let ret = self.fresh();
        let row = self.fresh_callback_row();
        let fn_ty = Type::function_with_effects(params.clone(), ret.clone(), row.clone());
        let _ = self.bind_var(var_id, &fn_ty);
        for (param, expr) in params.iter().skip(1).zip(exprs.iter()) {
          let expected = param.clone();
          let found = self.infer(*expr, Some(&expected));
          self.capture_argument_mismatch(*expr, &expected, &found);
        }
        self.add_row(&row, id);
        self.call_rows.insert(id, row);
        ret
      },
      TypeData::Extern => {
        for expr in exprs {
          let _ = self.infer(*expr, None);
        }
        let segments = self.path_segments(tag);
        if !is_pure_extern_callee(&segments) && !self.extern_callee_is_pure(tag) {
          self.perform_extern_call(id, tag);
        }
        self.call_rows.insert(id, EffectRow::empty());
        // `String.raw\`…\`` is pure JS producing a string: type it
        // `String`, not the `Extern` hole, so string members on the
        // result stay pure togi calls.
        if segments.as_slice() == ["String", "raw"] {
          Type::string()
        } else {
          Type::extern_()
        }
      },
      _ => {
        for expr in exprs {
          let _ = self.infer(*expr, None);
        }
        self.issues.push(TypeIssue::new(
          NOT_CALLABLE_CODE,
          format!(
            "expected a function (template tag), found {}",
            pruned.print_abbreviated()
          ),
          IssueAt::Expr(tag),
        ));
        self.call_rows.insert(id, EffectRow::empty());
        Type::extern_()
      },
    }
  }

  /// A `Set` built on a generic element needs the element's `Hash`
  /// bound (`fn uniq<T>(xs: Array<T>)` with a `Set<T>` inside
  /// otherwise silently keeps duplicates for object elements).
  /// Concrete element types keep their `togi/reference-key`
  /// verdict, so only a parameter-built element is checked here.
  fn check_set_elem_hash(&mut self, at: ExprId, elem: &Type) {
    if super::deferred::mentions_var(&self.resolve(elem)) {
      // An unsolved element (a bare `Set::new()`/`new Set([])`):
      // defer until the variable settles, so it is checked against
      // the type later uses pin (`Set<T>` in a generic body, an
      // element added afterwards).
      self.check_bounds_deferred(at, vec![(
        elem.clone(),
        BuiltinBound::Hash,
        SET_ELEM_REQUIREMENT.to_owned(),
      )]);
    } else if type_mentions_param(elem) && !self.satisfies_bound(elem, BuiltinBound::Hash) {
      let requirement = format!("{} of a `Set`", param_requirement(elem));
      let resolved = self.resolve(elem);
      self.report_unsatisfied_bound(at, &resolved, BuiltinBound::Hash, &requirement);
    }
  }

  /// Infers a `new` expression with the extern-argument context
  /// reset (see `apply_call`): depth from an enclosing `Extern`
  /// call's argument must not leak into this constructor's
  /// arguments; an `Extern` constructor re-raises it for its own
  /// direct arguments via `infer_extern_arg`.
  pub(super) fn infer_new(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[ExprId],
    expected: Option<&Type>,
  ) -> Type {
    let saved_extern_arg_depth = std::mem::replace(&mut self.extern_arg_depth, 0);
    let result = self.infer_new_inner(id, callee, args, expected);
    self.extern_arg_depth = saved_extern_arg_depth;
    result
  }

  fn infer_new_inner(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[ExprId],
    expected: Option<&Type>,
  ) -> Type {
    let callee_ty = self.infer(callee, None);
    // A direct `as` cast argument of `new` on an `Extern` (JS class)
    // callee is allowed (ADR-0004), mirroring the `Extern` arm of
    // `apply_function` — including its genuine-extern root rule,
    // so `new g.Foo(…)` on a generic/parameter `g` (whose member
    // merely defaults to `Extern`) does not launder the cast.
    let genuine_extern_callee =
      self.resolve(&callee_ty).is_extern() && self.callee_is_genuine_extern(callee);
    if genuine_extern_callee {
      for arg in args {
        if self.cast_arguments.contains(arg) {
          self.allowed_casts.insert(*arg);
        }
      }
    }
    // `new Map()` / `new Set()` with no arguments are the native
    // collections, typed from the expected type where one pins the
    // type arguments (and fresh elsewhere, pinned by later uses).
    // With one argument they are typed from it (ADR-0024): `new
    // Set(arr)` for `arr: Array<T>` is `Set<T>`, `new Map(entries)`
    // for `entries: Array<(K, V)>` is `Map<K, V>` (a `Set`/`Map`
    // argument already has the collection type).
    let global_collection = match self.body.exprs.get(callee.index()).cloned() {
      Some(Expr::Name(name)) if name == "Map" || name == "Set" => Some(name),
      _ => None,
    }
    // A togi binding called `Map`/`Set` shadows the global (its
    // inferred type is then not the JS-global `Extern` hole).
    .filter(|name| {
      self.resolve(&callee_ty).is_extern()
        && !self.global_name_shadowed(name)
        && !matches!(
          self.resolved_exprs.get(&callee),
          Some(ResolvedExpr::Constructor(_) | ResolvedExpr::Method(_))
        )
    });
    self.check_new_collection(id, global_collection.as_deref());
    // Arguments of an `Extern` constructor (other than the native
    // collections, whose argument is a collection, not a callback)
    // are extern arguments: a direct or record-nested callback's
    // unannotated parameters type as `Extern`.
    let extern_args = self.resolve(&callee_ty).is_extern() && global_collection.is_none();
    let mut arg_tys = Vec::new();
    for arg in args {
      arg_tys.push(if extern_args {
        self.infer_extern_arg(*arg)
      } else {
        self.infer(*arg, None)
      });
    }
    // U5 (c): a `ctl`/`Async` function handed to a genuine extern
    // (JS) constructor escapes to JavaScript exactly like a direct
    // extern-call argument (see `apply_function`'s `Extern` arm):
    // run the same escape check with the constructor parameter's
    // declared promise verdict. The native `Map`/`Set` globals are
    // typed separately below (their argument is a collection, not a
    // JS callback parameter), and the cast allowance above is
    // unaffected.
    if genuine_extern_callee && global_collection.is_none() {
      self.check_new_escapes(callee, args, &arg_tys);
    }
    if let Some(name) = &global_collection
      && args.len() == 1
      && let Some(arg_ty) = arg_tys.first()
    {
      let resolved = self.resolve(arg_ty);
      let candidate = match (name.as_str(), resolved.data().clone()) {
        ("Set", TypeData::Array(elem)) => Some(Type::set((*elem).clone())),
        ("Set", TypeData::Set(_)) | ("Map", TypeData::Map(_, _)) => Some(resolved.clone()),
        ("Map", TypeData::Array(elem)) => match (*elem).data().clone() {
          TypeData::Tuple(mut elems) if elems.len() == 2 => {
            let value = elems.pop().unwrap_or_else(Type::unknown);
            let key = elems.pop().unwrap_or_else(Type::unknown);
            Some(Type::map(key, value))
          },
          // JavaScript entries are two-element arrays (`[['a', 1]]`):
          // the element type is an array, not a tuple, so the key and
          // value types stay fresh for later uses to pin.
          TypeData::Array(_) => Some(Type::map(self.fresh(), self.fresh())),
          _ => None,
        },
        _ => None,
      };
      if let Some(candidate) = candidate {
        if name == "Set"
          && let TypeData::Set(elem) = candidate.data()
        {
          let elem = (**elem).clone();
          self.check_set_elem_hash(id, &elem);
        }
        if let Some(expected_ty) = expected
          && !self.assignable(expected_ty, &candidate)
        {
          self.mismatch(IssueAt::Expr(id), expected_ty, &candidate);
        }
        return candidate;
      }
    }
    if args.is_empty()
      && let Some(name) = &global_collection
    {
      let expected_args = expected.and_then(|ty| match self.resolve(ty).data().clone() {
        TypeData::Map(key, value) if name == "Map" => Some(vec![(*key).clone(), (*value).clone()]),
        TypeData::Set(elem) if name == "Set" => Some(vec![(*elem).clone()]),
        _ => None,
      });
      let mut type_args = expected_args.unwrap_or_default();
      while type_args.len() < usize::from(name == "Map") + 1 {
        type_args.push(self.fresh());
      }
      if name == "Set"
        && let Some(elem) = type_args.first().cloned()
      {
        self.check_set_elem_hash(id, &elem);
      }
      return if name == "Map" {
        Type::map(
          type_args.first().cloned().unwrap_or_else(Type::unknown),
          type_args.get(1).cloned().unwrap_or_else(Type::unknown),
        )
      } else {
        Type::set(type_args.first().cloned().unwrap_or_else(Type::unknown))
      };
    }
    // `new` on an `Extern` value performs `Js`.
    if self.resolve(&callee_ty).is_extern() {
      self.add_effect(native_js_app(), id);
      self.trace_native(id, EffectOriginKind::ExternNew, callee, native_js_app);
    }
    Type::extern_()
  }

  /// Whether a lexical, module-level, or imported binding shadows
  /// the JS global `name` (mirroring how `lookup` resolves a name).
  fn global_name_shadowed(&self, name: &str) -> bool {
    self.scopes.iter().any(|scope| scope.contains_key(name))
      || self.bindings.iter().any(|(bound, _, _)| bound == name)
      || self.signature.params.iter().any(|param| param.name == name)
      || self.body.params.iter().any(|param| param.name == name)
      || self.module_lets.contains_key(name)
      || self.module_let_binds(name)
      || super::queries::module_binding_candidates(self.db, self.file).contains_key(name)
      || super::queries::module_import_bindings(self.db, self.file).contains_key(name)
      || self.imported_signature(name).is_some()
  }

  /// `new Map(...)`/`new Set(...)` are rejected in favor of
  /// `Map::new(...)`/`Set::new(...)`: `new` is for JS extern classes.
  fn check_new_collection(&mut self, id: ExprId, global_collection: Option<&str>) {
    if let Some(name) = global_collection {
      let entries = if name == "Map" {
        "`Map::new(...)` (with tuple pairs, e.g. `Map::new([('a', 1)])`)"
      } else {
        "`Set::new(...)`"
      };
      self.issues.push(TypeIssue::new(
        HABIT_NEW_COLLECTION_CODE,
        format!(
          "`new {name}(...)` is not togi: build collections with {entries}; \
           `new` is only for JS extern classes (e.g. `new URL(...)`)"
        ),
        IssueAt::Expr(id),
      ));
    }
  }

  /// Runs ADR-0016 escape checks on every argument handed to a
  /// genuine extern `new` constructor, expanding literal array/tuple
  /// spreads per element and checking non-literal spreads
  /// unconditionally for `ctl`.
  fn check_new_escapes(&mut self, callee: ExprId, args: &[ExprId], arg_tys: &[Type]) {
    let mut positional_index = 0_usize;
    let mut after_unknown_spread = false;
    for (arg, arg_ty) in args.iter().zip(arg_tys) {
      if let Some(Expr::Spread(inner)) = self.body.exprs.get(arg.index()).cloned() {
        match self.body.exprs.get(inner.index()).cloned() {
          Some(Expr::Array(elems) | Expr::Tuple(elems))
            if elems
              .iter()
              .all(|elem| !matches!(self.body.exprs.get(elem.index()), Some(Expr::Spread(_)))) =>
            for elem in elems {
              let elem_ty = self
                .expr_types
                .get(&elem)
                .cloned()
                .unwrap_or_else(Type::unknown);
              let promise_ok = if after_unknown_spread {
                None
              } else {
                self
                  .extern_param_accepts_promise(callee, None, positional_index)
                  .or_else(|| self.extern_ctor_param_accepts_promise(callee, positional_index))
              };
              self.check_function_escapes_to_js(elem, &elem_ty, promise_ok);
              positional_index += 1;
            },
          _ => {
            self.check_function_escapes_to_js(*arg, arg_ty, None);
            after_unknown_spread = true;
          },
        }
      } else {
        let promise_ok = if after_unknown_spread {
          None
        } else {
          self
            .extern_param_accepts_promise(callee, None, positional_index)
            .or_else(|| self.extern_ctor_param_accepts_promise(callee, positional_index))
        };
        self.check_function_escapes_to_js(*arg, arg_ty, promise_ok);
        positional_index += 1;
      }
    }
  }

  /// Applies a built-in associated constructor (`Map::new()` /
  /// `Set::new()`, optionally with initial entries/items): the
  /// result is the native collection, its type arguments fresh
  /// variables unless a turbofish pinned them; the constructor
  /// itself is pure. One optional argument is accepted — entries
  /// `Array<(K, V)>` for `Map`, items `Array<T>` for `Set` — checked
  /// against the (fresh or turbofish-pinned) type arguments, so a
  /// literal pins them and a variable must fit them.
  pub(super) fn apply_builtin_new(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    name: &str,
    arg_refs: &[ArgRef],
    type_args: &[HirTypeId],
  ) -> Type {
    let arity = if name == "Map" { 2 } else { 1 };
    let mut given: Vec<Type> = Vec::new();
    if !type_args.is_empty() {
      if type_args.len() == arity {
        given = type_args
          .iter()
          .map(|id| self.body_type(*id, false, IssueAt::Expr(call_id)))
          .collect();
      } else {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!(
            "expected {arity} type argument{}, found {}",
            if arity == 1 { "" } else { "s" },
            type_args.len()
          ),
          IssueAt::Expr(call_id),
        ));
      }
    }
    while given.len() < arity {
      given.push(self.fresh());
    }
    // The constructor's parameter type when an argument is given:
    // `Array<(K, V)>` for `Map`, `Array<T>` for `Set`.
    let expected_arg = if name == "Map" {
      Type::array(Type::tuple(vec![
        given.first().cloned().unwrap_or_else(Type::unknown),
        given.get(1).cloned().unwrap_or_else(Type::unknown),
      ]))
    } else {
      Type::array(given.first().cloned().unwrap_or_else(Type::unknown))
    };
    if arg_refs.len() > 1 {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!("expected at most 1 argument, found {}", arg_refs.len()),
        IssueAt::Expr(call_id),
      ));
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
    } else if let Some(arg) = arg_refs.first() {
      if arg.spread {
        let _ = self.infer(arg.expr, None);
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!(
            "`{name}::new` does not accept a spread argument; pass a single `{expected_arg}` value instead"
          ),
          IssueAt::Expr(arg.expr),
        ));
      } else {
        // Infer without the expected type (as `new Map`/`new Set`
        // do), then check once against it: that binds the fresh
        // type arguments from a literal's element types and reports
        // a turbofish/variable mismatch exactly once. A collection
        // of the same kind (`Set::new(s)`, `Map::new(m)`) is also
        // accepted. `Map::new` strictly requires `Array<(K, V)>`
        // tuple pairs (matching `for (k, v) in map`); JavaScript
        // `Array<Array<_>>` entry pairs are not accepted here —
        // they belong to `new Map(...)` only.
        let arg_ty = self.infer(arg.expr, None);
        let resolved = self.resolve(&arg_ty);
        let same_kind_expected = match (name, resolved.data()) {
          ("Map", TypeData::Map(..)) => Some(Type::map(
            given.first().cloned().unwrap_or_else(Type::unknown),
            given.get(1).cloned().unwrap_or_else(Type::unknown),
          )),
          ("Set", TypeData::Set(_)) => Some(Type::set(
            given.first().cloned().unwrap_or_else(Type::unknown),
          )),
          _ => None,
        };
        let effective_expected = same_kind_expected.as_ref().unwrap_or(&expected_arg);
        if !self.assignable(effective_expected, &arg_ty) {
          self.mismatch(IssueAt::Expr(arg.expr), effective_expected, &resolved);
        }
      }
    }
    if name == "Set"
      && let Some(elem) = given.first().cloned()
    {
      // Resolve first: with an entries argument the element type
      // argument is a fresh variable the argument check just bound
      // (to the generic parameter, for `Set::new(xs)`), and the
      // bound check must see that parameter, not the variable.
      let elem = self.resolve(&elem);
      self.check_set_elem_hash(call_id, &elem);
    }
    let result = if name == "Map" {
      let mut given = given.into_iter();
      let key = given.next().unwrap_or_else(Type::unknown);
      let value = given.next().unwrap_or_else(Type::unknown);
      Type::map(key, value)
    } else {
      Type::set(given.into_iter().next().unwrap_or_else(Type::unknown))
    };
    let params = if arg_refs.is_empty() {
      Vec::new()
    } else {
      vec![expected_arg]
    };
    self
      .expr_types
      .insert(callee, Type::function(params, result.clone()));
    self.call_rows.insert(call_id, EffectRow::empty());
    result
  }

  pub(super) fn await_result(&mut self, operand: &Type) -> Type {
    match self.resolve(operand).data().clone() {
      TypeData::Promise(inner_ty) => (*inner_ty).clone(),
      TypeData::Extern => Type::extern_(),
      TypeData::Var(id) => {
        let inner = self.fresh();
        let promise_ty = Type::promise(inner.clone());
        let _ = self.bind_var(id, &promise_ty);
        inner
      },
      _ => operand.clone(),
    }
  }

  /// Whether `ty` is concretely `()` right now (S5): a still-variable
  /// expected type is not a discard slot — it binds to the value type.
  pub(super) fn is_unit_ty(&self, ty: &Type) -> bool {
    matches!(self.resolve(ty).data(), TypeData::Unit)
  }

  /// Infers `id` in a `()`-expected discard slot (S5): a block, `if`,
  /// `match`, `handle` or `unsafe` is inferred against `()` so the
  /// discard propagates to its tail/branches/arms/clauses; any other
  /// expression is inferred unchecked and its type returned for the
  /// caller to map to `()` (or `Never`) via [`Self::discard_to_unit`];
  /// tail callers also record that slot type on `id` (unless
  /// `Never`), so codegen reads the slot, not the discarded value.
  pub(super) fn infer_as_unit(&mut self, id: ExprId) -> Type {
    match self.body.exprs.get(id.index()) {
      Some(
        Expr::Block { .. }
        | Expr::If { .. }
        | Expr::Match { .. }
        | Expr::Handle { .. }
        | Expr::Unsafe(_),
      ) => self.infer(id, Some(&Type::unit())),
      _ => self.infer(id, None),
    }
  }

  /// Maps a discarded branch/tail type to the slot's type: `Never`
  /// (diverging) stays, everything else becomes `()`.
  pub(super) fn discard_to_unit(&self, ty: &Type) -> Type {
    if self.resolve(ty).is_never() {
      Type::never()
    } else {
      Type::unit()
    }
  }

  pub(super) fn infer_block(
    &mut self,
    statements: &[Statement],
    tail: Option<ExprId>,
    expected: Option<&Type>,
  ) -> (Type, bool) {
    self.push_tracked_scope();
    self.hoist_local_fns(statements);
    for statement in statements {
      self.process_statement(statement);
    }
    // #16: a block one of whose statements diverges (`return`/
    // `break`/`continue`, or a `panic`-shaped expression statement)
    // never completes normally, so its type is `Never` — not `()` —
    // even when it has no tail (or an unreachable one). `Never`
    // unifies with a sibling branch's type in `if`/`match` instead
    // of mismatching as `expected (), found Int`.
    let diverges = statements
      .iter()
      .any(|statement| self.stmt_diverges(statement, 0));
    let issue_count_before_tail = self.issues.len();
    // S5: a `()`-expected block discards its tail value instead of
    // mismatching it (`fn f() -> () { xs.push(1) }`).
    let unit_expected = expected.is_some_and(|ty| self.is_unit_ty(ty));
    // An unreachable tail is inferred without the expected type:
    // checking it against `expected` would report mismatches (and
    // bind inference variables) for code that never runs.
    let tail_expected = if diverges { None } else { expected };
    let mut result = tail.map_or_else(Type::unit, |tail_id| {
      if unit_expected && !diverges {
        let ty = self.infer_as_unit(tail_id);
        let unit = self.discard_to_unit(&ty);
        if !unit.is_never() {
          // Codegen returns the tail slot, not the discarded value:
          // record the slot type on the tail itself.
          self.expr_types.insert(tail_id, unit.clone());
        }
        unit
      } else {
        self.infer(tail_id, tail_expected)
      }
    });
    if !diverges
      && !unit_expected
      && let (Some(tail_id), Some(expected_ty)) = (tail, expected)
    {
      self.annotate_unit_tail_hint(issue_count_before_tail, tail_id, expected_ty, &result);
    }
    if diverges {
      result = Type::never();
    }
    self.pop_tracked_scope();
    (result, expected.is_some())
  }

  /// Types one `?` (propagate) operand and records how codegen
  /// must emit it: the operand's type decides `Option` vs `Result`
  /// (an `Extern`/`Unknown` operand stays `Dynamic`), and the
  /// early return is checked against the enclosing function's
  /// return type once that settles (see [`Self::check_propagates`]).
  pub(super) fn propagate_result(&mut self, at: ExprId, inner: ExprId, operand: &Type) -> Type {
    let pruned = self.resolve(operand);
    let (result, kind, err) = if let Some(inner) = pruned.option_inner() {
      (inner, PropagateKind::Option, None)
    } else if let Some((ok, err)) = pruned.result_args() {
      (ok, PropagateKind::Result, Some(err))
    } else if let TypeData::Var(id) = pruned.data() {
      // An unconstrained operand is read as an `Option` of a fresh
      // inner type (the common case); the inner variable is
      // distinct from the operand variable so using the unwrapped
      // value does not rebind the operand itself.
      let id = *id;
      let inner = self.fresh();
      let option_ty = Type::option(inner.clone());
      let _ = self.bind_var(id, &option_ty);
      (inner, PropagateKind::Option, None)
    } else if matches!(pruned.data(), TypeData::Extern | TypeData::Unknown) {
      (pruned, PropagateKind::Dynamic, None)
    } else {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "expected Option or Result, found {}",
          pruned.print_abbreviated()
        ),
        IssueAt::Expr(inner),
      ));
      (Type::extern_(), PropagateKind::Dynamic, None)
    };
    self.propagates.insert(at, kind);
    if kind != PropagateKind::Dynamic
      && let Some(ret) = self.return_stack.last().cloned()
    {
      self.propagate_checks.push(PropagateCheck {
        expr: at,
        kind,
        err,
        ret,
      });
    }
    result
  }

  /// Checks every deferred `?` against the return type its
  /// enclosing function settled on: an `Option` may only propagate
  /// out of an `Option`-returning function (an early `return` with
  /// no value is its `None`), a `Result<T, E>` only out of a
  /// `Result<_, E>` with the same error type, with a conversion
  /// hint for the mismatches a one-method fix repairs. An unsettled
  /// (still a variable), `Extern` or `Unknown` return is the
  /// interim hole and is not reported.
  pub(super) fn check_propagates(&mut self) {
    for check in std::mem::take(&mut self.propagate_checks) {
      let ret = self.resolve(&check.ret);
      self.check_propagate_one(&check, &ret);
    }
  }

  pub(super) fn check_propagate_one(&mut self, check: &PropagateCheck, ret: &Type) {
    let ret_pruned = self.prune(ret);
    let shown = ret_pruned.print_abbreviated();
    let hint = |message: String, issues: &mut Vec<TypeIssue>| {
      issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        message,
        IssueAt::Expr(check.expr),
      ));
    };
    match check.kind {
      PropagateKind::Option => {
        if ret.option_inner().is_some()
          || matches!(
            ret.data(),
            TypeData::Var(_) | TypeData::Extern | TypeData::Unknown | TypeData::Never
          )
        {
          return;
        }
        let convert = if ret.result_args().is_some() {
          "; convert it first with `.okOr(...)`"
        } else {
          "; change the function to return an Option, or handle the absent case here with `match` or `.unwrapOr(...)`"
        };
        hint(
          format!(
            "`?` on an Option returns `None` early, so the function must return an Option, found {shown}{convert}"
          ),
          &mut self.issues,
        );
      },
      PropagateKind::Result => {
        if let Some((_, ret_err)) = ret.result_args() {
          let err = check.err.clone().unwrap_or_else(Type::unknown);
          if self.assignable_snapshot(&ret_err, &err) {
            return;
          }
          let err_shown = self.prune(&err).print_abbreviated();
          hint(
            format!(
              "`?` on a Result with error type {err_shown} returns its `Err` early, but the function returns {shown}; convert the error with `.mapErr(...)`"
            ),
            &mut self.issues,
          );
          return;
        }
        if matches!(
          ret.data(),
          TypeData::Var(_) | TypeData::Extern | TypeData::Unknown | TypeData::Never
        ) {
          return;
        }
        let convert = if ret.option_inner().is_some() {
          "; convert it first with `.ok()`"
        } else {
          "; change the function to return a Result, or handle the error here with `match` or `.unwrapOrElse(...)`"
        };
        hint(
          format!(
            "`?` on a Result returns its `Err` early, so the function must return a Result, found {shown}{convert}"
          ),
          &mut self.issues,
        );
      },
      PropagateKind::Dynamic => {},
    }
  }
}
