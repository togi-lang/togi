use super::{
  BTreeMap,
  BTreeSet,
  CallArg,
  Checker,
  ConstructorKind,
  DEPTH_EXCEEDED_CODE,
  Expr,
  ExprId,
  FxHashSet,
  HABIT_AS_CAST_CODE,
  INT_EXPECTED_CODE,
  IssueAt,
  JsxAttribute,
  MAX_DEPTH,
  NO_FIELD_CODE,
  NO_METHOD_CODE,
  ResolvedExpr,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  UnaryOp,
  method_suggestion,
  native_js_app,
};

/// The built-in collection conversions (ADR-0024): `Array::from` /
/// `Map::from` copy a live `JsArray`/`JsMap` into the value kind,
/// and the `fromJsUnchecked` forms reinterpret without copying
/// (allowed only inside `unsafe { ... }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JsConversion {
  ArrayFrom,
  MapFrom,
  ArrayFromJsUnchecked,
  MapFromJsUnchecked,
}

impl JsConversion {
  pub(super) const fn spelling(self) -> &'static str {
    match self {
      Self::ArrayFrom => "Array::from",
      Self::MapFrom => "Map::from",
      Self::ArrayFromJsUnchecked => "Array::fromJsUnchecked",
      Self::MapFromJsUnchecked => "Map::fromJsUnchecked",
    }
  }

  pub(super) const fn is_unchecked(self) -> bool {
    matches!(self, Self::ArrayFromJsUnchecked | Self::MapFromJsUnchecked)
  }

  const fn is_map(self) -> bool {
    matches!(self, Self::MapFrom | Self::MapFromJsUnchecked)
  }
}

impl Checker<'_> {
  pub(super) fn infer(&mut self, id: ExprId, expected: Option<&Type>) -> Type {
    if self.depth > MAX_DEPTH {
      // Fail closed: an unchecked subtree must not pass as `Extern`
      // (which is assignable to and from every type). Report once
      // per body; the `Extern` fallback only keeps inference total
      // so the remaining nodes still get checked.
      if !self.depth_exceeded_reported {
        self.depth_exceeded_reported = true;
        self.issues.push(TypeIssue::new(
          DEPTH_EXCEEDED_CODE,
          format!(
            "expression is nested too deeply for type checking (depth exceeds {MAX_DEPTH}); \
             split it into smaller expressions"
          ),
          IssueAt::Expr(id),
        ));
      }
      return Type::extern_();
    }
    // A cast argument inferred inside `unsafe { … }` is allowed
    // there (ADR-0004); the remaining allowed context (a direct
    // argument of an extern call) is marked by `apply_function`.
    if self.unsafe_depth > 0 && self.cast_arguments.contains(&id) {
      self.allowed_casts.insert(id);
    }
    // The slot this expression flows into (ADR-0007): the first
    // expected type inference checks it against wins, so an outer
    // context's slot is not displaced by an inner re-check.
    if let Some(expected_ty) = expected {
      self
        .expected_types
        .entry(id)
        .or_insert_with(|| expected_ty.clone());
    }
    let Some(expr) = self.body.exprs.get(id.index()).cloned() else {
      return Type::unknown();
    };
    self.depth += 1;
    let coercions = self.coercion_count();
    let (result, handled) = self.infer_inner(id, &expr, expected);
    self.depth -= 1;
    self.check_safe_int_literal(id, &expr);
    self.expr_types.insert(id, result.clone());
    if !handled
      && let Some(expected_ty) = expected
      && !self.assignable(expected_ty, &result)
    {
      self.mismatch(IssueAt::Expr(id), expected_ty, &result);
    }
    // Audit #56: an `Extern` value flowing into a function-typed
    // expected type performs `Js` here (the direct-call arm in
    // `apply_function` only sees calls on the extern itself).
    if let Some(expected_ty) = expected {
      self.note_extern_fn_coercion(id, expected_ty, &result, coercions);
    }
    result
  }

  /// Reports each `as` cast inference never saw in an allowed
  /// context (`unsafe { … }`, or a direct argument of an extern
  /// (JS) call): `togi/habit-as-cast` (ADR-0004). One report per
  /// cast argument, however many casts wrap it.
  pub(super) fn check_casts(&mut self) {
    let mut reported: FxHashSet<ExprId> = FxHashSet::default();
    for cast in self.body.casts.clone() {
      // Record the asserted type for the shadow checker (G3(a)):
      // resolving here also surfaces an unresolvable cast type the
      // same way an annotation would.
      if let Some(ty) = cast.ty {
        let asserted = self.body_type(ty, false, IssueAt::Expr(cast.argument));
        self.cast_types.insert(cast.argument, asserted);
      }
      if !self.allowed_casts.contains(&cast.argument) && reported.insert(cast.argument) {
        self.issues.push(TypeIssue::new(
          HABIT_AS_CAST_CODE,
          "`as` casts are only allowed inside `unsafe { … }` or as an argument to an extern (JS) call"
            .to_owned(),
          IssueAt::Expr(cast.argument),
        ));
      }
    }
  }

  /// ADR-0017: an integer literal that cannot be represented
  /// exactly (outside the safe range `-(2^53 - 1)..=2^53 - 1`) is a
  /// compile error in every position — `Int`, `Number`, or
  /// unannotated inference — because JavaScript would silently
  /// round it. Checked here, on the whole (possibly negated)
  /// literal. Fraction/exponent spellings are `Number` literals,
  /// not integer literals, and `…n` spellings are `BigInt`s;
  /// `exceeds_safe_integer` leaves both untouched.
  pub(super) fn check_safe_int_literal(&mut self, id: ExprId, expr: &Expr) {
    let (text, literal_id) = match expr {
      Expr::NumberLiteral(text) => (text.as_str(), id),
      Expr::Unary {
        op: UnaryOp::Negate | UnaryOp::Plus,
        arg,
      } => match self.body.exprs.get(arg.index()) {
        Some(Expr::NumberLiteral(text)) => (text.as_str(), *arg),
        _ => return,
      },
      _ => return,
    };
    if !exceeds_safe_integer(text) {
      return;
    }
    // One report per literal: a plain literal already reported by
    // the `postfix.rs` check (or a negated/plus literal already
    // reported at its inner literal) is not reported again here.
    let already = self.issues.iter().any(|issue| {
      issue.code == INT_EXPECTED_CODE
        && matches!(issue.at, IssueAt::Expr(at) if at == id || at == literal_id)
    });
    if !already {
      self.issues.push(TypeIssue::new(
        INT_EXPECTED_CODE,
        format!(
          "integer literal `{text}` exceeds the safe integer range (Number.MAX_SAFE_INTEGER = 9007199254740991)"
        ),
        IssueAt::Expr(id),
      ));
    }
  }

  /// Whether the callee at `callee` is the path `Ref::new` with no
  /// resolution classification of its own (a user-defined `Ref::new`
  /// method records one and wins).
  pub(super) fn is_ref_new_path(&mut self, callee: ExprId) -> bool {
    if self.resolved_exprs.contains_key(&callee) {
      return false;
    }
    let segments = self.path_segments(callee);
    segments.len() == 2 && segments[0] == "Ref" && segments[1] == "new"
  }

  /// Whether the callee at `callee` is the path `Int::from` with no
  /// resolution classification of its own (a user-defined
  /// `Int::from` method records one and wins).
  pub(super) fn is_int_from_path(&mut self, callee: ExprId) -> bool {
    if self.resolved_exprs.contains_key(&callee) {
      return false;
    }
    let segments = self.path_segments(callee);
    segments.len() == 2 && segments[0] == "Int" && segments[1] == "from"
  }

  /// Whether the callee at `callee` is the path `Int::parse` with no
  /// resolution classification of its own (a user-defined
  /// `Int::parse` method records one and wins).
  pub(super) fn is_int_parse_path(&mut self, callee: ExprId) -> bool {
    if self.resolved_exprs.contains_key(&callee) {
      return false;
    }
    let segments = self.path_segments(callee);
    segments.len() == 2 && segments[0] == "Int" && segments[1] == "parse"
  }

  /// The built-in collection conversion `callee` names (`Array::from`,
  /// `Map::from`, `Array::fromJsUnchecked`, `Map::fromJsUnchecked`;
  /// ADR-0024), with no resolution classification of its own (a
  /// user-defined method of the same path records one and wins).
  pub(super) fn js_conversion_kind(&mut self, callee: ExprId) -> Option<JsConversion> {
    if self.resolved_exprs.contains_key(&callee) {
      return None;
    }
    let segments = self.path_segments(callee);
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

  /// Reports the `fromJsUnchecked` conversions outside
  /// `unsafe { ... }` (ADR-0024: the caller vouches that JavaScript
  /// keeps no reference to the aliased value).
  fn check_js_conversion_unsafe(&mut self, id: ExprId, kind: JsConversion) {
    if kind.is_unchecked() && self.unsafe_depth == 0 {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "`{}` is only allowed inside `unsafe {{ ... }}`: it aliases the JavaScript value without a copy",
          kind.spelling()
        ),
        IssueAt::Expr(id),
      ));
    }
  }

  /// A fresh result type for a miscalled conversion (arity/spread
  /// errors): the value kind with unconstrained elements, so the
  /// surrounding expression still checks.
  fn js_conversion_fresh_result(&mut self, kind: JsConversion) -> Type {
    if kind.is_map() {
      let key = self.fresh();
      let value = self.fresh();
      Type::map(key, value)
    } else {
      Type::array(self.fresh())
    }
  }

  /// Infers the single argument of a collection conversion call
  /// (ADR-0024) and returns the value-kind result: `Array::from`
  /// copies a `JsArray<T>` to `Array<T>`, `Map::from` a `JsMap<K, V>`
  /// to `Map<K, V>`; the `fromJsUnchecked` forms share the types
  /// (codegen alone distinguishes copy from alias). A plain
  /// `Array`/`Map` argument is accepted too (copying is copying;
  /// an extern `T[]` may still project to the value kind), as are
  /// the interim `Extern`/`Unknown` holes; any other concrete type
  /// is a mismatch.
  fn infer_js_conversion(
    &mut self,
    id: ExprId,
    kind: JsConversion,
    args: &[CallArg],
    expected: Option<&Type>,
  ) -> (Type, bool) {
    self.check_js_conversion_unsafe(id, kind);
    // `Array::from(source, map)`: `Array<B>` with
    // `map: fn(A, Int) -> B`, over a string, array-like or
    // iterable source (`A` is its element type).
    if kind == JsConversion::ArrayFrom
      && args.len() == 2
      && matches!(&args[0], CallArg::Positional(_))
      && matches!(&args[1], CallArg::Positional(_))
    {
      let (source_id, map_id) = match (&args[0], &args[1]) {
        (CallArg::Positional(source), CallArg::Positional(map)) => (*source, *map),
        _ => unreachable!("checked above"),
      };
      let source_ty = self.infer(source_id, None);
      let elem = match self.resolve(&source_ty).data().clone() {
        TypeData::Str => Type::string(),
        TypeData::Array(elem) | TypeData::Set(elem) => (*elem).clone(),
        TypeData::Extern | TypeData::Unknown | TypeData::Var(_) | TypeData::Param { .. } =>
          source_ty.js_array_elem().unwrap_or_else(|| self.fresh()),
        TypeData::Nominal { .. } =>
          if let Some(elem) = source_ty.js_array_elem() {
            elem
          } else {
            self.issues.push(TypeIssue::new(
              TYPE_MISMATCH_CODE,
              format!(
                "`Array::from` expects a string, array-like or iterable source, found `{}`",
                source_ty.print_abbreviated()
              ),
              IssueAt::Expr(source_id),
            ));
            self.fresh()
          },
        other => {
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            format!(
              "`Array::from` expects a string, array-like or iterable source, found `{}`",
              Type::new(other).print_abbreviated()
            ),
            IssueAt::Expr(source_id),
          ));
          self.fresh()
        },
      };
      let mapped = self.fresh();
      let expected_map = Type::function(vec![elem, Type::int()], mapped.clone());
      let map_ty = self.infer(map_id, Some(&expected_map));
      // As everywhere in JavaScript, a mapper may ignore the index.
      if let TypeData::Function { params, .. } = self.resolve(&map_ty).data()
        && params.len() > 2
      {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!(
            "`Array::from` mapper takes the element and its index, found {} parameters",
            params.len()
          ),
          IssueAt::Expr(map_id),
        ));
      }
      return (Type::array(mapped), false);
    }
    if args.len() == 1 {
      match &args[0] {
        CallArg::Positional(arg_id) | CallArg::Named { value: arg_id, .. } => {
          let arg_ty = self.infer(*arg_id, None);
          let result = self.js_conversion_result(kind, &arg_ty, *arg_id, expected);
          return (result, false);
        },
        CallArg::Spread(arg_id) => {
          let _ = self.infer(*arg_id, None);
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            format!(
              "`{}` does not accept a spread argument; pass a single value instead",
              kind.spelling()
            ),
            IssueAt::Expr(*arg_id),
          ));
          return (self.js_conversion_fresh_result(kind), false);
        },
      }
    }
    self.issues.push(TypeIssue::new(
      TYPE_MISMATCH_CODE,
      format!("expected 1 argument, found {}", args.len()),
      IssueAt::Expr(id),
    ));
    for arg in args {
      match arg {
        CallArg::Positional(arg_id)
        | CallArg::Named { value: arg_id, .. }
        | CallArg::Spread(arg_id) => {
          let _ = self.infer(*arg_id, None);
        },
      }
    }
    (self.js_conversion_fresh_result(kind), false)
  }

  /// The value-kind result type of a conversion applied to an
  /// argument of type `arg_ty` (see [`Self::infer_js_conversion`]).
  fn js_conversion_result(
    &mut self,
    kind: JsConversion,
    arg_ty: &Type,
    at: ExprId,
    expected: Option<&Type>,
  ) -> Type {
    let pruned = self.resolve(arg_ty);
    if kind.is_map() {
      if let Some((key, value)) = pruned.js_map_args() {
        return Type::map(key, value);
      }
      return match pruned.data().clone() {
        TypeData::Map(key, value) => Type::map((*key).clone(), (*value).clone()),
        TypeData::Var(var_id) => {
          let (key, value) = match expected.map(|ty| self.resolve(ty)) {
            Some(ty) => match ty.data().clone() {
              TypeData::Map(key, value) => ((*key).clone(), (*value).clone()),
              _ => (self.fresh(), self.fresh()),
            },
            None => (self.fresh(), self.fresh()),
          };
          let _ = self.bind_var(var_id, &Type::js_map(key.clone(), value.clone()));
          Type::map(key, value)
        },
        TypeData::Extern | TypeData::Unknown | TypeData::Param { .. } =>
          self.js_conversion_fresh_result(kind),
        _ => {
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            format!(
              "`{}` expects a `JsMap` argument, found `{}`",
              kind.spelling(),
              pruned.print_abbreviated()
            ),
            IssueAt::Expr(at),
          ));
          self.js_conversion_fresh_result(kind)
        },
      };
    }
    if let Some(elem) = pruned.js_array_elem() {
      return Type::array(elem);
    }
    match pruned.data().clone() {
      TypeData::Array(elem) => Type::array((*elem).clone()),
      TypeData::Var(var_id) => {
        let elem = match expected.map(|ty| self.resolve(ty)) {
          Some(ty) => match ty.data().clone() {
            TypeData::Array(elem) => (*elem).clone(),
            _ => self.fresh(),
          },
          None => self.fresh(),
        };
        let _ = self.bind_var(var_id, &Type::js_array(elem.clone()));
        Type::array(elem)
      },
      TypeData::Extern | TypeData::Unknown | TypeData::Param { .. } =>
        self.js_conversion_fresh_result(kind),
      _ => {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!(
            "`{}` expects a `JsArray` argument, found `{}`",
            kind.spelling(),
            pruned.print_abbreviated()
          ),
          IssueAt::Expr(at),
        ));
        self.js_conversion_fresh_result(kind)
      },
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "the expression dispatch, with scoped forms split out"
  )]
  pub(super) fn infer_inner(
    &mut self,
    id: ExprId,
    expr: &Expr,
    expected: Option<&Type>,
  ) -> (Type, bool) {
    // A qualified method path used as a value (`Shape::area`): the
    // method's function type, `self` included.
    if let Some(ResolvedExpr::Method(target)) = self.resolved_exprs.get(&id).cloned()
      && !matches!(expr, Expr::Call { .. })
    {
      let Some(method) = self.method_decl_of(&target) else {
        return (Type::extern_(), true);
      };
      if method.file != self.file && !target.exported {
        self.issues.push(TypeIssue::new(
          NO_METHOD_CODE,
          format!("`{}` has no method `{}`", target.type_name, target.method),
          IssueAt::Expr(id),
        ));
        return (Type::extern_(), true);
      }
      let fn_ty = self.instantiate_method(&method, None, None);
      let arity = match fn_ty.data() {
        TypeData::Function { params, .. } => params
          .len()
          .saturating_sub(usize::from(method.signature.has_self)),
        _ => 0,
      };
      self.record_method_value(id, &method, None, arity);
      return (fn_ty, false);
    }
    // A classified constructor used as a value.
    if let Some(ResolvedExpr::Constructor(target)) = self.resolved_exprs.get(&id).cloned()
      && !matches!(expr, Expr::Call { .. })
    {
      let target = if let Some(candidates) = self.expr_candidates.get(&id).cloned() {
        let name = target.name.as_str();
        let chosen = self.choose_variant(&candidates, expected, IssueAt::Expr(id), name);
        self.expr_choices.insert(id, chosen.clone());
        chosen
      } else {
        target
      };
      let segments = self.path_segments(id);
      let ty = self.constructor_value_type(&target, &segments, expected);
      if target.kind == ConstructorKind::Some
        && let TypeData::Function { params, .. } = ty.data()
        && let Some(payload) = params.first()
      {
        let payload = payload.clone();
        self.some_payloads.insert(id, payload);
      }
      return (ty, false);
    }
    // An effect operation used as a value: its function type carries
    // the effect's row, so calling it later performs the effect.
    if let Some(ResolvedExpr::Operation(target)) = self.resolved_exprs.get(&id).cloned()
      && !matches!(expr, Expr::Call { .. })
    {
      let origin_file = togi_db::package_file(self.db, self.package, target.module.clone());
      if origin_file.is_some_and(|file| file != self.file) && !target.exported {
        self.issues.push(TypeIssue::new(
          NO_METHOD_CODE,
          format!(
            "`{}` has no operation `{}`",
            target.effect, target.operation
          ),
          IssueAt::Expr(id),
        ));
        return (Type::extern_(), true);
      }
      if target.ctl {
        self.effect_uses.push((
          id,
          "not supported yet: using a ctl operation as a value".to_owned(),
        ));
      }
      return (
        self.operation_type(&target).unwrap_or_else(Type::extern_),
        false,
      );
    }
    if let Some(ResolvedExpr::Number(_)) = self.resolved_exprs.get(&id) {
      return (Type::number(), false);
    }
    // A derived associated function used as a value
    // (`User::encode` handed to a higher-order function).
    if let Some(ResolvedExpr::Derived(target)) = self.resolved_exprs.get(&id).cloned()
      && !matches!(expr, Expr::Call { .. })
    {
      let ty = self.derived_fn_type(&target, id);
      return (ty, false);
    }
    // The `inspect` built-in used as a value.
    if matches!(
      self.resolved_exprs.get(&id),
      Some(ResolvedExpr::InspectBuiltin)
    ) && !matches!(expr, Expr::Call { .. })
    {
      let ty = Type::function(vec![self.fresh(), Type::string()], Type::unit());
      return (ty, false);
    }
    // `Map::new` / `Set::new` as a value: a nullary constructor of
    // the native collection, its type arguments still to be pinned.
    if let Some(ResolvedExpr::BuiltinNew(name)) = self.resolved_exprs.get(&id).cloned()
      && !matches!(expr, Expr::Call { .. })
    {
      let result = if name == "Map" {
        let key = self.fresh();
        let value = self.fresh();
        Type::map(key, value)
      } else {
        Type::set(self.fresh())
      };
      return (Type::function(Vec::new(), result), false);
    }
    // The built-in `Int::from(n: Number) -> Option<Int>` (ADR-0017):
    // pure (no `Js` effect), accepting `Number` or `Int` (an `Int`
    // fits a `Number` parameter).
    if let Expr::Call { callee, args, .. } = expr
      && self.is_int_from_path(*callee)
    {
      if args.len() == 1 {
        match &args[0] {
          CallArg::Positional(arg_id) => {
            let _ = self.infer(*arg_id, Some(&Type::number()));
          },
          CallArg::Named { value, .. } => {
            let _ = self.infer(*value, Some(&Type::number()));
          },
          CallArg::Spread(arg_id) => {
            let _ = self.infer(*arg_id, None);
            self.issues.push(TypeIssue::new(
              TYPE_MISMATCH_CODE,
              "`Int::from` does not accept a spread argument; pass a single `Number` value instead"
                .to_owned(),
              IssueAt::Expr(*arg_id),
            ));
          },
        }
      } else {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!("expected 1 argument, found {}", args.len()),
          IssueAt::Expr(id),
        ));
        for arg in args {
          match arg {
            CallArg::Positional(arg_id)
            | CallArg::Named { value: arg_id, .. }
            | CallArg::Spread(arg_id) => {
              let _ = self.infer(*arg_id, None);
            },
          }
        }
      }
      return (Type::option(Type::int()), false);
    }
    // The built-in `Int::parse(s: String) -> Option<Int>`: strict
    // base-10 parsing (codegen rejects empty/whitespace/floats/
    // trailing garbage and out-of-safe-range values), pure.
    if let Expr::Call { callee, args, .. } = expr
      && self.is_int_parse_path(*callee)
    {
      if args.len() == 1 {
        match &args[0] {
          CallArg::Positional(arg_id) => {
            let _ = self.infer(*arg_id, Some(&Type::string()));
          },
          CallArg::Named { value, .. } => {
            let _ = self.infer(*value, Some(&Type::string()));
          },
          CallArg::Spread(arg_id) => {
            let _ = self.infer(*arg_id, None);
            self.issues.push(TypeIssue::new(
              TYPE_MISMATCH_CODE,
              "`Int::parse` does not accept a spread argument; pass a single `String` value instead"
                .to_owned(),
              IssueAt::Expr(*arg_id),
            ));
          },
        }
      } else {
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!("expected 1 argument, found {}", args.len()),
          IssueAt::Expr(id),
        ));
        for arg in args {
          match arg {
            CallArg::Positional(arg_id)
            | CallArg::Named { value: arg_id, .. }
            | CallArg::Spread(arg_id) => {
              let _ = self.infer(*arg_id, None);
            },
          }
        }
      }
      return (Type::option(Type::int()), false);
    }
    // The built-in `Ref::new(value: T) -> Ref<T>`: pure (no `Js`
    // effect); the resulting cell is an ordinary immutable binding
    // whose `get`/`set`/`update` methods mutate through it.
    if let Expr::Call { callee, args, .. } = expr
      && self.is_ref_new_path(*callee)
    {
      if args.len() == 1 {
        match &args[0] {
          CallArg::Positional(arg_id) | CallArg::Named { value: arg_id, .. } => {
            let arg_ty = self.infer(*arg_id, None);
            return (Type::ref_(arg_ty), false);
          },
          CallArg::Spread(arg_id) => {
            let _ = self.infer(*arg_id, None);
            self.issues.push(TypeIssue::new(
              TYPE_MISMATCH_CODE,
              "`Ref::new` does not accept a spread argument; pass a single value instead"
                .to_owned(),
              IssueAt::Expr(*arg_id),
            ));
            return (Type::ref_(self.fresh()), false);
          },
        }
      }
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!("expected 1 argument, found {}", args.len()),
        IssueAt::Expr(id),
      ));
      for arg in args {
        match arg {
          CallArg::Positional(arg_id)
          | CallArg::Named { value: arg_id, .. }
          | CallArg::Spread(arg_id) => {
            let _ = self.infer(*arg_id, None);
          },
        }
      }
      return (Type::ref_(self.fresh()), false);
    }
    // The built-in collection conversions `Array::from` /
    // `Map::from` / `…::fromJsUnchecked` (ADR-0024): pure (no `Js`
    // effect; reads of a live collection are effect-free like
    // `slice`), the unchecked forms gated on `unsafe` depth.
    if let Expr::Call { callee, args, .. } = expr
      && let Some(kind) = self.js_conversion_kind(*callee)
    {
      return self.infer_js_conversion(id, kind, args, expected);
    }
    // `Ref::new` used as a value: its (pure) function type.
    if matches!(expr, Expr::Path(_)) && self.is_ref_new_path(id) {
      let inner = self.fresh();
      return (
        Type::function(vec![inner.clone()], Type::ref_(inner)),
        false,
      );
    }
    // `Int::from` used as a value: its (pure) function type.
    if matches!(expr, Expr::Path(_)) && self.is_int_from_path(id) {
      return (
        Type::function(vec![Type::number()], Type::option(Type::int())),
        false,
      );
    }
    // `Int::parse` used as a value: its (pure) function type.
    if matches!(expr, Expr::Path(_)) && self.is_int_parse_path(id) {
      return (
        Type::function(vec![Type::string()], Type::option(Type::int())),
        false,
      );
    }
    // A collection conversion used as a value (`Array::from` in a
    // pipe or handed to a higher-order function): its (pure)
    // function type over the live reference kind. The unchecked
    // forms are gated here too, so a pipe outside `unsafe` cannot
    // smuggle one in.
    if matches!(expr, Expr::Path(_))
      && let Some(kind) = self.js_conversion_kind(id)
    {
      self.check_js_conversion_unsafe(id, kind);
      let ty = if kind.is_map() {
        let key = self.fresh();
        let value = self.fresh();
        Type::function(
          vec![Type::js_map(key.clone(), value.clone())],
          Type::map(key, value),
        )
      } else {
        let elem = self.fresh();
        Type::function(vec![Type::js_array(elem.clone())], Type::array(elem))
      };
      return (ty, false);
    }
    if let Some(result) = self.infer_simple(expr, expected) {
      return result;
    }
    if let Some(result) = self.infer_postfix(id, expr, expected) {
      return result;
    }
    match expr {
      Expr::ImportMeta => {
        // `import.meta` is the JS module metadata object: reading
        // it is a JavaScript interaction, so it performs `Js`
        // (like an extern call/new), and its type is `Extern`.
        self.add_effect(native_js_app(), id);
        (Type::extern_(), false)
      },
      Expr::Name(name) => {
        // A bare-package `@togi` interface import (ADR-0028) carries
        // its real function type (params/return/effect row); a local
        // or same-module binding of the same name still wins.
        let pkg_ty = if self.scopes.iter().any(|scope| scope.contains_key(name))
          || self.module_level_binds(name)
        {
          None
        } else {
          self.tree.items.iter().find_map(|item| {
            let togi_hir::Item::Import(import) = item else {
              return None;
            };
            let binding = import.bindings.iter().find(|b| b.local == *name)?;
            if binding.kind != togi_hir::ImportBindingKind::Named {
              return None;
            }
            let source = import.source.as_deref()?;
            crate::pkg_interface::bare_pkg_fn_type(self.db, self.package, source, &binding.imported)
          })
        };
        // Instantiate a generic `@togi` package function's parameters
        // (`fn id<T>(x: T) -> T`) with fresh inference variables, so
        // `id(21)` infers `T = Int` instead of mismatching the rigid `T`.
        let pkg_ty = pkg_ty.map(|ty| {
          let mut owners = BTreeSet::new();
          collect_param_owners(&ty, &mut owners);
          if owners.is_empty() {
            ty
          } else {
            // Fresh row-variable cache for this instantiation:
            // stale entries from an enclosing inference (keyed by
            // owner/index) must not be reused here.
            let saved_row_vars = std::mem::take(&mut self.instantiate_row_vars);
            let mut map: BTreeMap<(String, u32), Type> = BTreeMap::new();
            let mut out = ty.clone();
            for owner in &owners {
              out = self.instantiate_with(&mut map, owner, &out);
            }
            self.instantiate_row_vars = saved_row_vars;
            out
          }
        });
        // A bare-package plain function goes through its lowered
        // signature instead, so its bounds survive: instantiation
        // records `instantiated_generics` for `check_call_bounds`.
        let bare_sig = if self.scopes.iter().any(|scope| scope.contains_key(name))
          || self.module_level_binds(name)
        {
          None
        } else {
          self.bare_imported_signature(name)
        };
        let ty = match bare_sig {
          Some(sig) => {
            let row = sig.effects.clone();
            self.signature_function_type(&sig, row.as_ref())
          },
          None => pkg_ty
            .or_else(|| self.lookup(name))
            .unwrap_or_else(|| self.fresh()),
        };
        (ty, false)
      },
      Expr::Path(_) => (Type::extern_(), false),
      Expr::Array(elems) => self.infer_array(elems, expected),
      Expr::Tuple(elems) => self.infer_tuple(elems, expected),
      Expr::Record { fields } => self.infer_record(id, fields, expected),
      Expr::Template { exprs, tag, .. } => match tag {
        Some(tag) => {
          let result = self.infer_tagged_template(id, *tag, exprs);
          if self.call_definitely_async(id) {
            self.pending_async.insert(id);
          }
          (result, false)
        },
        None => (self.infer_template(exprs), false),
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => self.infer_if(id, condition, *then_branch, *else_branch, expected),
      Expr::Pipe { left, right } => {
        let result = self.infer_pipe(id, *left, *right, expected);
        (result, false)
      },
      Expr::New { callee, args } => (self.infer_new(id, *callee, args, expected), true),
      Expr::Match { subject, arms } => self.infer_match(id, *subject, arms, expected),
      Expr::Handle { expr, clauses } => self.infer_handle(id, *expr, clauses, expected),
      Expr::Call {
        callee,
        args,
        type_args,
        ..
      } => {
        let result = self.infer_call(id, *callee, args, type_args, expected);
        if self.call_definitely_async(id) {
          self.pending_async.insert(id);
        }
        (result, false)
      },
      Expr::Closure {
        params,
        return_type,
        effects,
        body,
      } => {
        let ty = self.infer_closure(
          id,
          params,
          *return_type,
          effects.as_deref(),
          *body,
          expected,
        );
        (ty, true)
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        // A JSX element/fragment is a `Jsx` (ADR-0018); its tag,
        // attribute and child expressions are checked normally so their
        // effects (e.g. `Js`/`Log`) propagate. A component tag is an
        // implicit call of the component function with the props, so
        // its effect row is performed here exactly as a direct call's
        // would be (unless an enclosing `handle` handles it), and its
        // attributes are checked against the component's props type
        // (see `jsx_props_fields`) when that type is known.
        // The component's type in explain mode, for the origin edge.
        let mut component_ty: Option<Type> = None;
        // A callback attribute's parameters are JS values only on
        // an intrinsic tag or an `Extern`-typed component tag.
        // `props.is_none()` alone must not decide this: an
        // unresolved togi component (`fn Card(props)`) also has no
        // known props type, and its callbacks are togi closures
        // whose parameters infer normally.
        let (component_row, props, component_display, extern_tag) =
          if let togi_hir::JsxTag::Component(tag_expr) = tag {
            let tag_ty = self.infer(*tag_expr, None);
            let resolved = self.resolve(&tag_ty);
            if self.explain {
              component_ty = Some(Self::unresolved_function(&tag_ty, &resolved).clone());
            }
            let row = resolved.effect_row();
            let extern_tag = resolved.is_extern();
            let props = self.jsx_props_fields(*tag_expr, &resolved);
            let display = self
              .path_segments(*tag_expr)
              .last()
              .cloned()
              .unwrap_or_else(|| "component".to_owned());
            (row, props, display, extern_tag)
          } else {
            (None, None, String::new(), true)
          };
        // The extern-argument context ends at this element (as at
        // a call): only a direct attribute value on an intrinsic
        // or `Extern` tag below re-raises it — never `children`
        // (of a togi component above all) or a nested call.
        let saved_extern_arg_depth = std::mem::replace(&mut self.extern_arg_depth, 0);
        let mut provided: BTreeSet<String> = BTreeSet::new();
        let mut has_spread = false;
        for attribute in attributes {
          match attribute {
            JsxAttribute::Spread(value) => {
              has_spread = true;
              provided.clear();
              // An intrinsic tag or an `Extern` component: a
              // callback attribute's parameters are JavaScript
              // values, typed `Extern`.
              let _ = if extern_tag {
                self.infer_extern_arg(*value)
              } else {
                self.infer(*value, None)
              };
            },
            JsxAttribute::Field { key, value } => {
              // `key` is the runtime's third argument, never a prop.
              if key == "key" {
                let _ = self.infer(*value, None);
                continue;
              }
              provided.insert(key.clone());
              let field_ty = props.as_ref().and_then(|(fields, _)| {
                fields
                  .iter()
                  .find(|(name, _)| name == key)
                  .map(|(_, ty)| ty.clone())
              });
              match (props.as_ref(), field_ty) {
                (_, Some(field_ty)) => {
                  let _ = self.infer(*value, Some(&field_ty));
                },
                (Some((fields, open)), None) if key == "children" => {
                  // A togi component's `children` prop is a togi
                  // value, not a JS callback slot: infer normally.
                  let _ = (fields, open);
                  let _ = self.infer(*value, None);
                },
                (Some((fields, false)), None) => {
                  let field_names: Vec<String> =
                    fields.iter().map(|(name, _)| name.clone()).collect();
                  let suggestion = method_suggestion(key, &field_names);
                  let suffix =
                    suggestion.map_or_else(String::new, |s| format!("; did you mean `{s}`?"));
                  let listing = field_names
                    .iter()
                    .map(|name| format!("`{name}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                  self.issues.push(TypeIssue::new(
                    NO_FIELD_CODE,
                    format!(
                      "`{component_display}` has no prop `{key}`{suffix}; its props are {listing}"
                    ),
                    IssueAt::Expr(*value),
                  ));
                  let _ = self.infer(*value, None);
                },
                _ => {
                  // An intrinsic tag or an `Extern` component:
                  // callback parameters are JavaScript values,
                  // typed `Extern`.
                  let _ = if extern_tag {
                    self.infer_extern_arg(*value)
                  } else {
                    self.infer(*value, None)
                  };
                },
              }
            },
          }
        }
        if !children.is_empty() {
          provided.insert("children".to_owned());
        }
        let is_component = matches!(tag, togi_hir::JsxTag::Component(_));
        for child in children {
          // An `Extern`-typed component's render-prop child
          // (`<For each={xs}>{item => …}</For>`) is a JavaScript
          // callback slot like its callback attributes: a direct
          // closure child infers its parameters `Extern`. A togi
          // component (known props or unresolved) keeps normal
          // inference, so its closure parameters still owe
          // annotations. Intrinsic tags keep normal inference here.
          let is_closure = matches!(
            self.body.exprs.get(child.index()),
            Some(Expr::Closure { .. })
          );
          if is_component && extern_tag && is_closure {
            self.infer_extern_arg(*child);
          } else {
            self.infer(*child, None);
          }
        }
        if let Some((fields, _)) = &props
          && !has_spread
        {
          let missing: Vec<String> = fields
            .iter()
            .filter(|(name, ty)| !provided.contains(name) && !self.resolve(ty).may_be_empty())
            .map(|(name, _)| name.clone())
            .collect();
          if !missing.is_empty() {
            let listing = missing
              .iter()
              .map(|name| format!("`{name}`"))
              .collect::<Vec<_>>()
              .join(", ");
            let plural = if missing.len() == 1 { "prop" } else { "props" };
            self.issues.push(TypeIssue::new(
              NO_FIELD_CODE,
              format!("`{component_display}` is missing required {plural} {listing}"),
              IssueAt::Expr(id),
            ));
          }
        }
        if let Some(row) = component_row {
          self.call_rows.insert(id, row.clone());
          if let togi_hir::JsxTag::Component(tag_expr) = tag
            && let Some(component_ty) = &component_ty
          {
            self.trace_component(id, *tag_expr, component_ty, attributes);
          }
          self.add_row(&row, id);
        }
        self.extern_arg_depth = saved_extern_arg_depth;
        (Type::jsx(), false)
      },
      Expr::Block { statements, tail } => self.infer_block(statements, *tail, expected),
      // The simple shapes above are handled by `infer_simple`;
      // this arm keeps the match exhaustive (and covers Unsupported).
      _ => (Type::extern_(), true),
    }
  }
}

/// Collects the owners of every `TypeData::Param` occurring in `ty`
/// (including nested function types and effect-row arguments).
fn collect_param_owners(ty: &Type, owners: &mut BTreeSet<String>) {
  match ty.data() {
    TypeData::Param { owner, .. } => {
      owners.insert(owner.clone());
    },
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
      collect_param_owners(elem, owners),
    TypeData::Map(key, value) => {
      collect_param_owners(key, owners);
      collect_param_owners(value, owners);
    },
    TypeData::Tuple(elems) =>
      for elem in elems {
        collect_param_owners(elem, owners);
      },
    TypeData::Function {
      params,
      ret,
      effects,
    } => {
      for param in params {
        collect_param_owners(param, owners);
      }
      collect_param_owners(ret, owners);
      for app in &effects.effects {
        for arg in &app.args {
          collect_param_owners(arg, owners);
        }
      }
      // Effect-parameter owners too (ADR-0007): a bare package's
      // `apply<e>` must freshen `e` like its type parameters, or
      // the rigid parameter leaks into the caller's row.
      for var in &effects.vars {
        if let crate::ty::EffectVar::Param { owner, .. } = var {
          owners.insert(owner.clone());
        }
      }
    },
    TypeData::Record { fields, .. } =>
      for (_, field_ty) in fields {
        collect_param_owners(field_ty, owners);
      },
    TypeData::Nominal { args, .. } | TypeData::Union(args) =>
      for arg in args {
        collect_param_owners(arg, owners);
      },
    _ => {},
  }
}

/// Whether an integer literal spelling denotes a magnitude beyond
/// `Number.MAX_SAFE_INTEGER` (9007199254740991). Fraction/exponent
/// spellings and `…n` (`BigInt`) literals are not integer literals.
fn exceeds_safe_integer(text: &str) -> bool {
  super::postfix::exceeds_safe_integer_literal(text)
}
