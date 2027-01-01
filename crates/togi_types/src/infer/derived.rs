use super::{
  ArgContext,
  ArgRef,
  BuiltinBound,
  Checker,
  DeclKey,
  EffectRow,
  Expr,
  ExprId,
  HirTypeId,
  IssueAt,
  Item,
  MethodTarget,
  NO_METHOD_CODE,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  UNSUPPORTED_DERIVE_CODE,
  enum_variants,
  struct_fields,
  validate_codec_ty,
  visible_methods_of_decl,
};

impl Checker<'_> {
  /// Applies a qualified call (`Type::name(…)`) to the method
  /// resolution classified the callee path as.
  /// The nominal type of the declaration `module`/`name`, with one
  /// fresh inference variable per generic parameter (for derived
  /// signatures): a use like `Box::encode(b)` with `b: Box<Int>`
  /// instantiates the derived function's `T` from its argument
  /// instead of demanding the rigid parameter `Box<T>`.
  pub(super) fn nominal_of_decl(&mut self, module: &str, name: &str) -> Type {
    let mut args = Vec::new();
    if let Some(file) = togi_db::package_file(self.db, self.package, module.to_owned()) {
      let tree = togi_hir::module_item_tree(self.db, file);
      for item in &tree.items {
        let generics = match item {
          togi_hir::Item::Struct(item) if item.name == name => Some(&item.generic_params),
          togi_hir::Item::Enum(item) if item.name == name => Some(&item.generic_params),
          _ => None,
        };
        if let Some(generics) = generics {
          args = generics.iter().map(|_| self.fresh()).collect();
          break;
        }
      }
    }
    Type::nominal(DeclKey::new(module.to_owned(), name.to_owned()), args)
  }

  /// Whether the declaration `decl` derives `Eq` (ADR-0009).
  pub(super) fn nominal_derives_eq(&self, decl: &DeclKey) -> bool {
    let Some(file) = togi_db::package_file(self.db, self.package, decl.module.clone()) else {
      return false;
    };
    let tree = togi_hir::module_item_tree(self.db, file);
    tree.items.iter().any(|item| match item {
      togi_hir::Item::Struct(item) => item.name == decl.name && item.derives.eq,
      togi_hir::Item::Enum(item) => item.name == decl.name && item.derives.eq,
      _ => false,
    })
  }

  /// The types of every field of the user type `ty`, in all variants
  /// for an enum, with its type arguments in place.
  pub(super) fn nominal_field_types(&mut self, ty: &Type) -> Vec<Type> {
    let (Some(origin), TypeData::Nominal { args, .. }) = (self.nominal_origin(ty), ty.data())
    else {
      return Vec::new();
    };
    let (owner, generics, fields): (String, Vec<String>, Vec<Type>) =
      if origin.kind == crate::signatures::DeclKind::Enum {
        let decl = enum_variants(self.db, self.package, origin.file, origin.item);
        let fields = decl
          .variants
          .into_iter()
          .flat_map(|variant| variant.fields)
          .map(|field| field.ty)
          .collect();
        (decl.owner, decl.generic_params, fields)
      } else {
        let decl = struct_fields(self.db, self.package, origin.file, origin.item);
        let fields = decl.fields.into_iter().map(|field| field.ty).collect();
        (decl.owner, decl.generic_params, fields)
      };
    let map = self.instantiate_fields(&owner, &generics, args);
    fields
      .iter()
      .map(|field| Self::subst_params(&map, field))
      .collect()
  }

  /// The function type of a derived associated function (ADR-0009):
  /// `encode: fn(Type) -> Unknown`, `decode: fn(Unknown) ->
  /// Result<Type, String>`, `inspect: fn(Type) -> String`,
  /// `cmp: fn(Type, Type) -> Int`, all pure.
  /// A cross-module use of an unexported type's derived function is
  /// `togi/no-method`, like an unexported method.
  pub(super) fn derived_fn_type(&mut self, target: &togi_hir::DerivedTarget, at: ExprId) -> Type {
    let origin = togi_db::package_file(self.db, self.package, target.module.clone());
    if origin.is_some_and(|file| file != self.file) && !target.exported {
      self.issues.push(TypeIssue::new(
        NO_METHOD_CODE,
        format!(
          "`{}` has no derived `{}`",
          target.type_name,
          target.kind.name()
        ),
        IssueAt::Expr(at),
      ));
      return Type::function(vec![Type::unknown()], Type::extern_());
    }
    let nominal = self.nominal_of_decl(&target.module, &target.type_name);
    match target.kind {
      togi_hir::DerivedKind::Encode => Type::function(vec![nominal], Type::unknown()),
      togi_hir::DerivedKind::Decode =>
        Type::function(vec![Type::unknown()], Type::result(nominal, Type::string())),
      togi_hir::DerivedKind::Inspect => Type::function(vec![nominal], Type::string()),
      togi_hir::DerivedKind::Default => crate::signatures::derived_default_type(nominal),
      togi_hir::DerivedKind::Hash => crate::signatures::derived_hash_type(nominal),
      togi_hir::DerivedKind::Ord => Type::function(vec![nominal.clone(), nominal], Type::int()),
    }
  }

  /// Applies a derived associated-function call (`Type::encode(…)`).
  pub(super) fn apply_derived(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    target: &togi_hir::DerivedTarget,
    arg_refs: &[ArgRef],
  ) -> Type {
    let target = target.clone();
    let fn_ty = self.derived_fn_type(&target, callee);
    self.expr_types.insert(callee, fn_ty.clone());
    self.apply_function(call_id, callee, &fn_ty, arg_refs, None)
  }

  /// Applies an `inspect(value, expected)` call (ADR-0032):
  /// `inspect<T>(value: T, expected: String) -> ()`, pure.
  pub(super) fn apply_inspect(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    arg_refs: &[ArgRef],
  ) -> Type {
    let fn_ty = Type::function(vec![self.fresh(), Type::string()], Type::unit());
    self.expr_types.insert(callee, fn_ty.clone());
    self.apply_function(call_id, callee, &fn_ty, arg_refs, None)
  }

  /// Applies the built-in `decode::<T>(raw) -> Result<T, String>`
  /// (ADR-0009): `T` is pinned by the single turbofish type argument
  /// and validated with the derived codecs' shape rules, so an inline
  /// decode of an `Extern`/function/`Map<Int, _>` shape is diagnosed
  /// exactly like a derived field of that shape would be. The raw
  /// argument is checked against `Unknown` (an `Extern` from
  /// `JSON.parse(…)` passes the boundary hole). The pinned `T` is
  /// recorded for codegen, which reuses its codec generator. `None`
  /// (the ordinary call paths apply) when there is no turbofish, the
  /// callee is not the bare name `decode`, or a local, module-level or
  /// imported `decode` shadows the built-in.
  pub(super) fn apply_decode_builtin(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    arg_refs: &[ArgRef],
    type_args: &[HirTypeId],
  ) -> Option<Type> {
    if type_args.is_empty() || self.path_segments(callee).as_slice() != ["decode"] {
      return None;
    }
    if self.scopes.iter().any(|scope| scope.contains_key("decode"))
      || self.tree.items.iter().any(
        |item| matches!(item, Item::Function(item) if item.name == "decode" && !item.is_method()),
      )
      || self.imported_signature("decode").is_some()
    {
      return None;
    }
    if type_args.len() != 1 {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!("expected 1 type argument, found {}", type_args.len()),
        IssueAt::Expr(call_id),
      ));
      self.decode_calls.insert(call_id, Type::unknown());
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Some(Type::result(Type::unknown(), Type::string()));
    }
    let ty = self.body_type(type_args[0], false, IssueAt::Expr(call_id));
    let mut messages = Vec::new();
    validate_codec_ty(
      self.db,
      self.package,
      &ty,
      "Decode",
      &format!("decode::<{ty}>"),
      0,
      &mut messages,
    );
    messages.sort();
    messages.dedup();
    for message in messages {
      self.issues.push(TypeIssue::new(
        UNSUPPORTED_DERIVE_CODE,
        message,
        IssueAt::Expr(call_id),
      ));
    }
    self.decode_calls.insert(call_id, ty.clone());
    let fn_ty = Type::function(vec![Type::unknown()], Type::result(ty, Type::string()));
    self.expr_types.insert(callee, fn_ty.clone());
    Some(self.apply_function(call_id, callee, &fn_ty, arg_refs, None))
  }

  pub(super) fn apply_method_path(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    target: &MethodTarget,
    arg_refs: &[ArgRef],
    type_args: &[HirTypeId],
  ) -> Type {
    let Some(method) = self.method_decl_of(target) else {
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Type::extern_();
    };
    if method.file != self.file && !target.exported {
      self.issues.push(TypeIssue::new(
        NO_METHOD_CODE,
        format!("`{}` has no method `{}`", target.type_name, target.method),
        IssueAt::Expr(callee),
      ));
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Type::extern_();
    }
    let Some(given) = self.method_given(call_id, &method.signature, type_args) else {
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Type::extern_();
    };
    let fn_ty = self.instantiate_method(&method, None, Some(&given));
    let instantiated = self.instantiated_generics.clone();
    let arity = match fn_ty.data() {
      TypeData::Function { params, .. } => params
        .len()
        .saturating_sub(usize::from(method.signature.has_self)),
      _ => 0,
    };
    self.record_method(call_id, callee, &method, None, arity);
    self.expr_types.insert(callee, fn_ty.clone());
    let context = ArgContext::from_signature(
      &method.signature,
      format!("{}::{}", target.type_name, target.method),
    );
    let result = self.apply_function(call_id, callee, &fn_ty, arg_refs, Some(&context));
    let callee_name = format!("{}::{}", target.type_name, target.method);
    self.check_call_bounds(call_id, &method.signature, &callee_name, &instantiated);
    result
  }

  /// The type of a member used as a value naming a method (no field
  /// of that name — fields win for access): the method's function
  /// type without `self`.
  pub(super) fn member_method_value(
    &mut self,
    id: ExprId,
    object: ExprId,
    object_ty: &Type,
    name: &str,
  ) -> Option<Type> {
    let pruned = self.resolve(object_ty);
    let origin = self.nominal_origin(&pruned)?;
    if self.has_nominal_field(&pruned, name) {
      return None;
    }
    let methods = visible_methods_of_decl(self.db, self.package, origin, self.file);
    let method = methods.iter().find(|m| m.signature.name == name)?.clone();
    let fn_ty = self.instantiate_method(&method, Some(object_ty), None);
    let TypeData::Function {
      params,
      ret,
      effects: row,
    } = fn_ty.data().clone()
    else {
      return Some(Type::extern_());
    };
    let explicit: Vec<Type> = if method.signature.has_self && !params.is_empty() {
      params[1 ..].to_vec()
    } else {
      params
    };
    let arity = explicit.len();
    self.record_method_value(id, &method, Some(object), arity);
    Some(Type::function_with_effects(explicit, (*ret).clone(), row))
  }

  /// The element type of the `Array`/`JsArray` receiver a
  /// `sort`/`toSorted` call at `call_id` sorts.
  fn sort_elem_type(&self, call_id: ExprId) -> Option<Type> {
    let Some(Expr::Call { callee, .. }) = self.body.exprs.get(call_id.index()) else {
      return None;
    };
    let Some(Expr::Member { object, .. }) = self.body.exprs.get(callee.index()) else {
      return None;
    };
    let receiver = self.resolve(&self.expr_types.get(object)?.clone());
    match receiver.data() {
      TypeData::Array(elem) => Some((**elem).clone()),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "JsArray" =>
        args.first().cloned(),
      _ => None,
    }
  }

  /// Applies a built-in collection member's function type: arguments
  /// are checked positionally when a parameter type is known, extra
  /// arguments are inferred unchecked, and only arguments that are
  /// optional in JavaScript may be missing.
  pub(super) fn apply_builtin_member(
    &mut self,
    call_id: ExprId,
    fn_ty: &Type,
    arg_refs: &[ArgRef],
  ) -> Type {
    // `sort()`/`toSorted()` without a comparator order by the
    // elements' `Ord` (JavaScript's string sort is the bug this
    // replaces): the element type must satisfy `Ord`. With a
    // comparator argument the comparator itself orders, and no
    // bound is required.
    let sort_name = self.builtin_member_name(call_id).unwrap_or_default();
    if matches!(sort_name.as_str(), "sort" | "toSorted")
      && arg_refs.is_empty()
      && let Some(elem) = self.sort_elem_type(call_id)
    {
      self.check_bounds_deferred(call_id, vec![(
        elem,
        BuiltinBound::Ord,
        format!("`{sort_name}` without a comparator"),
      )]);
    }
    let TypeData::Function { params, ret, .. } = self.resolve(fn_ty).data().clone() else {
      for arg in arg_refs {
        let _ = self.infer(arg.expr, None);
      }
      return Type::extern_();
    };
    // R1-3: the `Number`/`Int` rounding methods take no arguments
    // and `ieeeEquals`/`Int.div` take exactly one; extra arguments are a
    // compile error (other built-in members keep JavaScript's
    // lenient trailing-argument behaviour).
    if let Some(togi_hir::Expr::Call { callee, .. }) = self.body.exprs.get(call_id.index()).cloned()
      && let Some(togi_hir::Expr::Member { object, name }) =
        self.body.exprs.get(callee.index()).cloned()
    {
      let strict_arity = matches!(name.as_str(), "floor" | "trunc" | "round" | "ceil")
        || name == "ieeeEquals"
        || name == "div";
      let numeric_receiver = self
        .expr_types
        .get(&object)
        .is_some_and(|ty| matches!(self.resolve(ty).data(), TypeData::Number | TypeData::Int));
      let has_spread = arg_refs.iter().any(|arg| arg.spread);
      if strict_arity && numeric_receiver && (has_spread || params.len() != arg_refs.len()) {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          if name == "ieeeEquals" || name == "div" {
            format!("expected 1 argument, found {}", arg_refs.len())
          } else {
            format!("expected 0 arguments, found {}", arg_refs.len())
          },
          IssueAt::Expr(call_id),
        ));
      }
    }
    let storing = self.storing_member_call(call_id);
    // ADR-0007: the nine non-mutating `Array` higher-order methods are
    // effect-polymorphic built-ins, not JavaScript escapes: codegen
    // lowers an effectful callback to an inline loop in the enclosing
    // convention, so its closure is never handed to JavaScript. The
    // escape gate below therefore exempts their callback argument
    // (an opaque spread still fails closed, below).
    let array_hom = self.array_hom_call(call_id);
    let expanded = self.expand_builtin_args(arg_refs);
    self.check_builtin_arity(call_id, &params, &ret, &expanded);
    // `push`, `unshift`, `splice` and `concat` repeat their last parameter.
    let member = self.builtin_member_name(call_id).unwrap_or_default();
    let rest = matches!(member.as_str(), "push" | "unshift" | "splice" | "concat")
      .then(|| params.last())
      .flatten();
    for (expr, param_index, opaque_spread) in &expanded {
      let expr = *expr;
      if *opaque_spread {
        let elements = rest
          .filter(|_| member != "splice")
          .map(|param| Type::array(param.clone()));
        let arg_ty = self.infer(expr, elements.as_ref());
        // Fail closed: the whole spread container escapes, so any
        // function element (ctl at least) is diagnosed. An `Array`
        // higher-order method cannot loop over a spread callback
        // either, so there `Async` is diagnosed as well.
        self.check_function_escapes_to_js(
          expr,
          &arg_ty,
          if array_hom { Some(false) } else { None },
        );
      } else if let Some(expected) = param_index.and_then(|index| params.get(index).or(rest)) {
        let expected = expected.clone();
        let arg_ty = self.infer(expr, Some(&expected));
        // A built-in member is called in JavaScript, so a callback
        // argument escapes to JavaScript (ADR-0016): `ctl` rows are
        // rejected outright, and `Async` rows unless the expected
        // callback return accepts a `Promise` (read here, after
        // inference pinned the expected return variable).
        let promise_ok = match self.resolve(&expected).data().clone() {
          TypeData::Function { ret, .. } =>
            Some(matches!(self.resolve(&ret).data(), TypeData::Promise(_))),
          _ => None,
        };
        // A storing member keeps the value for togi code to
        // retrieve and call: nothing is handed to JavaScript as
        // a callback, so the escape gate does not apply (the
        // element type already constrains the row).
        if !(storing || array_hom && *param_index == Some(0)) {
          self.check_function_escapes_to_js(expr, &arg_ty, promise_ok);
        }
      } else {
        let arg_ty = self.infer(expr, None);
        self.check_function_escapes_to_js(expr, &arg_ty, None);
      }
    }
    let union = self.perform_builtin_callback_rows(call_id, &params, &expanded);
    self.call_rows.insert(call_id, union);
    (*ret).clone()
  }

  /// Whether `call_id` calls one of the nine effect-polymorphic
  /// `Array` higher-order methods (`map`, `filter`, `forEach`, `find`,
  /// `findIndex`, `some`, `every`, `flatMap`, `reduce`) on an `Array`
  /// receiver (ADR-0007).
  fn array_hom_call(&self, call_id: ExprId) -> bool {
    let Some(name) = self.builtin_member_name(call_id) else {
      return false;
    };
    if !matches!(
      name.as_str(),
      "map" | "filter" | "forEach" | "find" | "findIndex" | "some" | "every" | "flatMap" | "reduce"
    ) {
      return false;
    }
    let Some(togi_hir::Expr::Call { callee, .. }) = self.body.exprs.get(call_id.index()) else {
      return false;
    };
    let Some(togi_hir::Expr::Member { object, .. }) = self.body.exprs.get(callee.index()) else {
      return false;
    };
    self
      .expr_types
      .get(object)
      .is_some_and(|ty| matches!(self.resolve(ty).data(), TypeData::Array(_)))
  }

  /// Whether `call_id` is a built-in member call that stores its
  /// element argument (`xs.push(…)`, `m.set(…)`, `s.add(…)`,
  /// `xs.fill(…)`, `xs.concat(…)`, …) rather than invoking it.
  fn storing_member_call(&self, call_id: ExprId) -> bool {
    self.builtin_member_name(call_id).is_some_and(|name| {
      matches!(
        name.as_str(),
        "push"
          | "unshift"
          | "splice"
          | "fill"
          | "concat"
          | "set"
          | "add"
          | "insert"
          | "append"
          | "extend"
      )
    })
  }

  /// The member name a built-in member call uses.
  fn builtin_member_name(&self, call_id: ExprId) -> Option<String> {
    let Some(togi_hir::Expr::Call { callee, .. }) = self.body.exprs.get(call_id.index()) else {
      return None;
    };
    match self.body.exprs.get(callee.index()) {
      Some(togi_hir::Expr::Member { name, .. }) => Some(name.clone()),
      _ => None,
    }
  }

  /// Reports a built-in member called with fewer arguments than it
  /// needs. A spread may supply any number of them.
  fn check_builtin_arity(
    &mut self,
    call_id: ExprId,
    params: &[Type],
    ret: &Type,
    expanded: &[(ExprId, Option<usize>, bool)],
  ) {
    let Some(name) = self.builtin_member_name(call_id) else {
      return;
    };
    let required = match name.as_str() {
      "concat" | "join" | "slice" | "sort" | "toSorted" => 0,
      "padEnd" | "padStart" | "reduce" | "reduceRight" | "splice" | "substring" => 1,
      // Reported with their own exact arity in the caller.
      "div" | "ieeeEquals" => return,
      _ => params.len(),
    };
    if expanded.iter().any(|(_, _, opaque_spread)| *opaque_spread) {
      return;
    }
    if expanded.len() < required {
      let listing = params
        .iter()
        .map(|param| self.prune(param).print_abbreviated())
        .collect::<Vec<_>>()
        .join(", ");
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "expected {required} argument{}, found {}; `{name}` takes ({listing})",
          if required == 1 { "" } else { "s" },
          expanded.len()
        ),
        IssueAt::Expr(call_id),
      ));
    } else if expanded.len() < params.len()
      && matches!(name.as_str(), "reduce" | "reduceRight")
      && let Some(TypeData::Function {
        params: callback, ..
      }) = params.first().map(Type::data)
      && let Some(elem) = callback.get(1)
    {
      // Without a start value the first element is the accumulator.
      let elem = elem.clone();
      let _ = self.assignable(ret, &elem);
    }
  }

  /// Expand call arguments for a built-in member: a literal
  /// array/tuple spread contributes one argument per element
  /// (each checked exactly like a positional argument); any other
  /// spread stays opaque (`None` parameter, flagged) and fails
  /// closed in the caller. Each entry is `(expr, param index,
  /// opaque spread)`.
  fn expand_builtin_args(&self, arg_refs: &[ArgRef]) -> Vec<(ExprId, Option<usize>, bool)> {
    let mut expanded: Vec<(ExprId, Option<usize>, bool)> = Vec::new();
    let mut position = 0_usize;
    for arg in arg_refs {
      if !arg.spread {
        expanded.push((arg.expr, Some(position), false));
        position += 1;
        continue;
      }
      let literal_elems = match self.body.exprs.get(arg.expr.index()).cloned() {
        Some(togi_hir::Expr::Array(elems) | togi_hir::Expr::Tuple(elems))
          if elems.iter().all(|elem| {
            !matches!(
              self.body.exprs.get(elem.index()),
              Some(togi_hir::Expr::Spread(_))
            )
          }) =>
          Some(elems),
        _ => None,
      };
      if let Some(elems) = literal_elems {
        for elem in elems {
          expanded.push((elem, Some(position), false));
          position += 1;
        }
      } else {
        expanded.push((arg.expr, None, true));
        position += 1;
      }
    }
    expanded
  }

  /// Perform the callback rows of a built-in call and return
  /// their union: the call's recorded row is that union (not
  /// empty), so downstream async/effect reading sees what the
  /// built-in actually performs. Opaque spreads fail closed:
  /// every callback row found in the container's elements is
  /// performed.
  fn perform_builtin_callback_rows(
    &mut self,
    call_id: ExprId,
    params: &[Type],
    expanded: &[(ExprId, Option<usize>, bool)],
  ) -> EffectRow {
    // A member that stores its element (`xs.push(…)`, `m.set(…)`,
    // `s.add(…)`, `xs.fill(…)`, `xs.concat(…)`, …) never invokes
    // it: the element's row is not performed by the call, and the
    // call's own convention stays the built-in's (plain). Invoked
    // callbacks (`map`, `sort`, …) keep the union below.
    let storing = self.storing_member_call(call_id);
    if storing {
      return EffectRow::empty();
    }
    let mut performed_rows: Vec<EffectRow> = Vec::new();
    for (expr, param_index, opaque_spread) in expanded {
      let expr = *expr;
      if *opaque_spread {
        let spread_ty = self.resolve(
          &self
            .expr_types
            .get(&expr)
            .cloned()
            .unwrap_or_else(Type::unknown),
        );
        let elem_tys: Vec<Type> = match spread_ty.data().clone() {
          TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => {
            vec![(*elem).clone()]
          },
          TypeData::Tuple(elems) => elems,
          _ => Vec::new(),
        };
        for elem_ty in &elem_tys {
          if let TypeData::Function { effects, .. } = self.resolve(elem_ty).data() {
            let row = effects.clone();
            let spread_arg = ArgRef {
              expr,
              named: None,
              spread: true,
            };
            self.trace_builtin(call_id, &row, std::slice::from_ref(&spread_arg));
            self.add_row(&row, call_id);
            performed_rows.push(row);
          }
        }
        continue;
      }
      if let Some(param) = param_index.and_then(|index| params.get(index)) {
        let param = self.resolve(param);
        if let TypeData::Function { effects, .. } = param.data() {
          let row = effects.clone();
          let arg = ArgRef {
            expr,
            named: None,
            spread: false,
          };
          self.trace_builtin(call_id, &row, std::slice::from_ref(&arg));
          self.add_row(&row, call_id);
          performed_rows.push(row);
        }
      }
    }
    let mut union = EffectRow::empty();
    for row in &performed_rows {
      let resolved = self.resolve_row(row);
      for app in resolved.effects {
        if !union.effects.contains(&app) {
          union.effects.push(app);
        }
      }
      for var in resolved.vars {
        if !union.vars.contains(&var) {
          union.vars.push(var);
        }
      }
    }
    union
  }
}
