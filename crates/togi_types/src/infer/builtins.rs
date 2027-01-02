use super::{
  Checker,
  DeferredCheck,
  Expr,
  ExprId,
  IssueAt,
  Type,
  TypeData,
  TypeIssue,
  enum_variants,
  local_decl,
  struct_fields,
};

/// Collection methods that mutate their receiver in place (ADR-0024).
///
/// The union of `Array`'s, `Map`'s, and `Set`'s mutating methods:
/// callers gate on whether a receiver binding needs `let mut`.
/// Per-receiver splits live in `mutating_collection_method` below.
pub const MUTATING_COLLECTION_METHODS: &[&str] = &[
  "push",
  "pop",
  "shift",
  "unshift",
  "splice",
  "sort",
  "reverse",
  "fill",
  "copyWithin",
  "set",
  "delete",
  "clear",
  "add",
];

impl Checker<'_> {
  /// Whether `name` mutates a receiver of this type (ADR-0024):
  /// `Array`'s `push`/`pop`/`shift`/`unshift`/`splice`/`sort`/
  /// `reverse`/`fill`/`copyWithin`, `Map`'s `set`/`delete`/`clear`,
  /// `Set`'s `add`/`delete`/`clear`. Such calls need a `let mut`
  /// receiver binding; the gate lives in `apply_function`, which
  /// routes them around the lenient built-in path below.
  pub(super) fn mutating_collection_method(&self, receiver: &Type, name: &str) -> bool {
    let pruned = self.resolve(receiver);
    // ADR-0024: the same names mutate a live `JsArray`/`JsMap`; the
    // gate differs (immutable bindings allowed — the call performs
    // `Js` instead, see `apply_mutating_collection_call`).
    if pruned.is_js_array() {
      return matches!(
        name,
        "push"
          | "pop"
          | "shift"
          | "unshift"
          | "splice"
          | "sort"
          | "reverse"
          | "fill"
          | "copyWithin"
      );
    }
    if pruned.is_js_map() {
      return matches!(name, "set" | "delete" | "clear");
    }
    match pruned.data() {
      TypeData::Array(_) => matches!(
        name,
        "push"
          | "pop"
          | "shift"
          | "unshift"
          | "splice"
          | "sort"
          | "reverse"
          | "fill"
          | "copyWithin"
      ),
      TypeData::Map(..) => matches!(name, "set" | "delete" | "clear"),
      TypeData::Set(_) => matches!(name, "add" | "delete" | "clear"),
      _ => false,
    }
  }

  /// The function type of a built-in collection member from the spec
  /// table (`Array`/`String`/`Map`/`Set` members with JavaScript's own
  /// names and shapes, ADR-0024), or `None` outside the table — those
  /// members stay `Extern` (unchecked) this round. Mutating
  /// collection methods return `None` here so a call falls through
  /// to `apply_function`, which gates them on receiver mutability.
  pub(super) fn member_function_type(&mut self, receiver: &Type, name: &str) -> Option<Type> {
    if self.mutating_collection_method(receiver, name) {
      return None;
    }
    self.builtin_member_function_type(receiver, name)
  }

  /// The full spec-table function type, mutating rows included:
  /// `member_result` reads it so a mutating call still types its
  /// arguments and result after the gate in `apply_function`.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per receiver kind of the spec table"
  )]
  pub(super) fn builtin_member_function_type(
    &mut self,
    receiver: &Type,
    name: &str,
  ) -> Option<Type> {
    let pruned = self.resolve(receiver);
    let function = |params: Vec<Type>, ret: Type| Some(Type::function(params, ret));
    match pruned.data().clone() {
      // ADR-0024: `xs.toJs()` is the explicit copy of a value
      // `Array`/`Map` into its live JavaScript reference kind. It
      // is handled here rather than in `array_member_type` so a
      // `JsArray` receiver (which delegates there) does not gain
      // a `toJs` row.
      TypeData::Array(elem) =>
        if name == "toJs" {
          function(Vec::new(), Type::js_array((*elem).clone()))
        } else {
          self.array_member_type((*elem).clone(), name)
        },
      // ADR-0017's rounding methods: pure, and the result is an `Int`
      // whenever the rounded value is a safe integer in practice —
      // codegen lowers them to `Math.floor`/`trunc`/`round`/`ceil`.
      TypeData::Number => match name {
        "floor" | "trunc" | "round" | "ceil" => function(Vec::new(), Type::int()),
        // ADR-0025: pure IEEE-754 strict equality as a method;
        // `NaN.ieeeEquals(NaN)` is `false` (it lowers to `===`).
        "ieeeEquals" => function(vec![Type::number()], Type::bool_()),
        _ => None,
      },
      // ADR-0017: `a.div(b)` is pure truncating integer division on
      // an `Int` receiver (no effect row); codegen lowers it to
      // `Math.trunc(a / b)`. A `Number` receiver has no `div` row.
      TypeData::Int => match name {
        "floor" | "trunc" | "round" | "ceil" => function(Vec::new(), Type::int()),
        "ieeeEquals" => function(vec![Type::number()], Type::bool_()),
        "div" => function(vec![Type::int()], Type::int()),
        _ => None,
      },
      TypeData::Str => match name {
        "split" => function(vec![Type::string()], Type::array(Type::string())),
        "trim" | "trimStart" | "trimEnd" | "toUpperCase" | "toLowerCase" =>
          function(Vec::new(), Type::string()),
        "startsWith" | "endsWith" | "includes" => function(vec![Type::string()], Type::bool_()),
        "indexOf" => function(vec![Type::string()], Type::int()),
        "replace" | "replaceAll" => function(vec![Type::string(), Type::string()], Type::string()),
        "padStart" | "padEnd" => function(vec![Type::int(), Type::string()], Type::string()),
        "repeat" | "charAt" => function(vec![Type::int()], Type::string()),
        "substring" | "slice" => function(vec![Type::int(), Type::int()], Type::string()),
        // JavaScript returns `NaN` out of range, and `NaN` is a
        // `Number`, not an `Int` (ADR-0017).
        "charCodeAt" => function(vec![Type::int()], Type::number()),
        "at" => function(vec![Type::int()], Type::option(Type::string())),
        "concat" => function(vec![Type::string()], Type::string()),
        _ => None,
      },
      TypeData::Map(key, value) => {
        let (key, value) = ((*key).clone(), (*value).clone());
        match name {
          "get" => function(vec![key], Type::option(value)),
          // ADR-0024: `m.toJs()` copies a `Map` into a live `JsMap`.
          "toJs" => function(Vec::new(), Type::js_map(key, value)),
          "set" => function(vec![key.clone(), value.clone()], Type::map(key, value)),
          // `forEach` is a typed built-in (not the `Extern` hole) so
          // its callback's effects are performed and the ADR-0016
          // escape gate applies: an `Async`/`ctl` callback is
          // rejected there, never handed to JavaScript's `forEach`.
          "forEach" => {
            let out = self.fresh();
            function(
              vec![Type::function_with_effects(
                vec![value.clone(), key.clone(), Type::map(key, value)],
                out,
                self.fresh_callback_row(),
              )],
              Type::unit(),
            )
          },
          "has" | "delete" => function(vec![key], Type::bool_()),
          "clear" => function(Vec::new(), Type::unit()),
          // JavaScript iterators have no togi type: honestly `Extern`.
          "keys" | "values" | "entries" => function(Vec::new(), Type::extern_()),
          _ => None,
        }
      },
      // ADR-0024: live `JsArray`/`JsMap` receivers share the plain
      // collections' member table, except in-place methods return
      // the receiver type itself.
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "JsArray" => {
        let elem = args.first().cloned().unwrap_or_else(Type::unknown);
        self.js_array_member_type(elem, name)
      },
      TypeData::Nominal { decl, args, .. } if decl.module == "core" && decl.name == "JsMap" => {
        let key = args.first().cloned().unwrap_or_else(Type::unknown);
        let value = args.get(1).cloned().unwrap_or_else(Type::unknown);
        let js_map = Type::js_map(key.clone(), value.clone());
        match name {
          "get" => function(vec![key], Type::option(value)),
          "set" => function(vec![key, value], js_map),
          "forEach" => {
            let out = self.fresh();
            function(
              vec![Type::function_with_effects(
                vec![value, key, js_map],
                out,
                self.fresh_callback_row(),
              )],
              Type::unit(),
            )
          },
          "has" | "delete" => function(vec![key], Type::bool_()),
          "clear" => function(Vec::new(), Type::unit()),
          "keys" | "values" | "entries" => function(Vec::new(), Type::extern_()),
          _ => None,
        }
      },
      TypeData::Set(elem) => {
        let elem = (*elem).clone();
        match name {
          "add" => function(vec![elem.clone()], Type::set(elem)),
          // As for `Map::forEach` above: a typed row so an `Async`/
          // `ctl` callback meets the escape gate, never JavaScript.
          "forEach" => {
            let out = self.fresh();
            function(
              vec![Type::function_with_effects(
                vec![elem.clone(), elem.clone(), Type::set(elem)],
                out,
                self.fresh_callback_row(),
              )],
              Type::unit(),
            )
          },
          "clear" => function(Vec::new(), Type::unit()),
          "has" | "delete" => function(vec![elem], Type::bool_()),
          // JavaScript iterators have no togi type: honestly `Extern`
          // (as for `Map` above).
          "keys" | "values" | "entries" => function(Vec::new(), Type::extern_()),
          _ => None,
        }
      },
      _ => None,
    }
  }

  /// Whether `receiver` is one of the live JavaScript reference
  /// kinds or the `Extern` hole (ADR-0024): a `toJs()` call on
  /// such a receiver is rejected rather than falling through to
  /// the lenient member path, because codegen lowers only a
  /// direct `Array`/`Map` call and anything else would emit a
  /// runtime `a.toJs is not a function`.
  pub(super) fn js_conversion_call_rejected(&self, receiver: &Type) -> bool {
    let pruned = self.resolve(receiver);
    matches!(pruned.data(), TypeData::Extern)
      || (matches!(
        pruned.data(),
        TypeData::Nominal { decl, .. } if decl.module == "core" && (decl.name == "JsArray" || decl.name == "JsMap")
      ))
  }

  /// Whether a bare `receiver.toJs` member value is rejected
  /// (ADR-0024): `toJs` is a call-form conversion with no value
  /// lowering, so on an `Array`/`Map`/`JsArray`/`JsMap`/`Extern`
  /// receiver binding it would bind a missing property, not the
  /// copy arrow.
  pub(super) fn js_conversion_value_rejected(&self, receiver: &Type) -> bool {
    let pruned = self.resolve(receiver);
    matches!(
      pruned.data(),
      TypeData::Array(_) | TypeData::Map(..) | TypeData::Extern
    ) || (matches!(
      pruned.data(),
      TypeData::Nominal { decl, .. } if decl.module == "core" && (decl.name == "JsArray" || decl.name == "JsMap")
    ))
  }

  /// The `JsArray<T>` rows: the `Array<T>` table reused, with the
  /// in-place `sort`/`reverse` returning the live receiver type
  /// (fresh-result rows — `map`, `slice`, … — keep returning plain
  /// `Array`, exactly as JavaScript produces a new array).
  pub(super) fn js_array_member_type(&mut self, elem: Type, name: &str) -> Option<Type> {
    let mut ty = self.array_member_type(elem.clone(), name)?;
    if matches!(name, "sort" | "reverse")
      && let TypeData::Function {
        params,
        ret,
        effects,
      } = ty.data().clone()
      && *ret == Type::array(elem.clone())
    {
      ty = Type::function_with_effects(params, Type::js_array(elem), effects);
    }
    Some(ty)
  }

  /// The `Array<T>` rows of the built-in member table.
  pub(super) fn array_member_type(&mut self, elem: Type, name: &str) -> Option<Type> {
    let function = |params: Vec<Type>, ret: Type| Some(Type::function(params, ret));
    let array_ty = Type::array(elem.clone());
    // Callbacks are effect-polymorphic: their row is a fresh row
    // variable the performed-effects accumulator reads back after
    // the argument is checked (ADR-0007).
    let pred = Type::function_with_effects(
      vec![elem.clone(), Type::int(), array_ty.clone()],
      Type::bool_(),
      self.fresh_callback_row(),
    );
    let cmp = Type::function_with_effects(
      vec![elem.clone(), elem.clone()],
      Type::number(),
      self.fresh_callback_row(),
    );
    match name {
      "map" => {
        let out = self.fresh();
        function(
          vec![Type::function_with_effects(
            vec![elem, Type::int(), array_ty],
            out.clone(),
            self.fresh_callback_row(),
          )],
          Type::array(out),
        )
      },
      "filter" => function(vec![pred], array_ty),
      "find" | "findLast" => function(vec![pred], Type::option(elem)),
      "findIndex" | "findLastIndex" => function(vec![pred], Type::int()),
      "some" | "every" => function(vec![pred], Type::bool_()),
      "flatMap" => {
        let out = self.fresh();
        function(
          vec![Type::function_with_effects(
            vec![elem, Type::int(), array_ty],
            Type::array(out.clone()),
            self.fresh_callback_row(),
          )],
          Type::array(out),
        )
      },
      "flat" => {
        let inner = match self.resolve(&elem).data().clone() {
          TypeData::Array(inner_ty) => *inner_ty,
          TypeData::Var(id) => {
            let out = self.fresh();
            let elem_array = Type::array(out.clone());
            let _ = self.bind_var(id, &elem_array);
            out
          },
          _ => Type::unknown(),
        };
        function(Vec::new(), Type::array(inner))
      },
      "forEach" => {
        let out = self.fresh();
        function(
          vec![Type::function_with_effects(
            vec![elem, Type::int(), array_ty],
            out,
            self.fresh_callback_row(),
          )],
          Type::unit(),
        )
      },
      "includes" => function(vec![elem], Type::bool_()),
      "indexOf" | "push" | "unshift" => function(vec![elem], Type::int()),
      "fill" => function(vec![elem], array_ty),
      "splice" => function(vec![Type::int(), Type::int(), elem], array_ty),
      "join" => function(vec![Type::string()], Type::string()),
      "slice" => function(vec![Type::int(), Type::int()], array_ty),
      "concat" => function(vec![array_ty.clone()], array_ty),
      "pop" => function(Vec::new(), Type::option(elem)),
      "at" => function(vec![Type::int()], Type::option(elem)),
      "reduce" | "reduceRight" => {
        let acc = self.fresh();
        function(
          vec![
            Type::function_with_effects(
              vec![acc.clone(), elem, Type::int(), array_ty],
              acc.clone(),
              self.fresh_callback_row(),
            ),
            acc.clone(),
          ],
          acc,
        )
      },
      "sort" | "toSorted" => function(vec![cmp], array_ty),
      // JavaScript iterators have no togi type: honestly `Extern`
      // (as for `Map`/`Set`).
      "entries" | "keys" | "values" => function(Vec::new(), Type::extern_()),
      "toReversed" | "reverse" => function(Vec::new(), array_ty),
      _ => None,
    }
  }

  /// The field names a receiver type is known to have, with the
  /// spelling a `togi/no-field` message uses for it: a record type's
  /// declared fields, or a nominal struct's. `None` for every other
  /// receiver (enums search their variants leniently, `Extern` /
  /// `Unknown` / variables are the interim hole, collections and the
  /// core types have their own member tables).
  pub(super) fn known_field_names(&mut self, object_ty: &Type) -> Option<(String, Vec<String>)> {
    let pruned = self.resolve(object_ty);
    match pruned.data().clone() {
      TypeData::Record { fields, .. } => Some((
        "record".to_owned(),
        fields.into_iter().map(|(name, _)| name).collect(),
      )),
      TypeData::Nominal { name, .. } => {
        let record = self.nominal_as_record(&pruned)?;
        let fields = match record.data() {
          TypeData::Record { fields, .. } => fields
            .iter()
            .map(|(field_name, _)| field_name.clone())
            .collect(),
          _ => Vec::new(),
        };
        Some((format!("`{name}`"), fields))
      },
      _ => None,
    }
  }

  /// Whether the member access at `id` reads a field of a `.try`
  /// error slot: `<result>.error.<field>` where the result's error
  /// type is the deliberate dynamic `Unknown` of ADR-0013 (S6b).
  /// Thrown JS values are read field-wise (`error.message`), like
  /// `Extern` member access; every other `Unknown` receiver keeps
  /// the decode-first diagnostic below.
  fn is_try_error_slot_access(&self, id: ExprId) -> bool {
    let Some(Expr::Member { object, .. }) = self.body.exprs.get(id.index()) else {
      return false;
    };
    let Some(Expr::Member {
      object: inner,
      name: slot,
    }) = self.body.exprs.get(object.index())
    else {
      return false;
    };
    if slot != "error" {
      return false;
    }
    let Some(inner_ty) = self.expr_types.get(inner) else {
      return false;
    };
    let resolved = self.resolve(inner_ty);
    match resolved.result_args() {
      Some((_, err)) => matches!(self.resolve(&err).data(), TypeData::Unknown),
      None => false,
    }
  }

  /// Reports `togi/no-field` when a member access or call names no
  /// member the receiver is known to have (see
  /// [`Self::member_problem`]): the misspelling a newcomer would
  /// otherwise meet as a silent `undefined` at runtime.
  pub(super) fn check_no_field(&mut self, id: ExprId, object_ty: &Type, name: &str) {
    if matches!(self.resolve(object_ty).data(), TypeData::Unknown)
      && !self.is_try_error_slot_access(id)
    {
      self.issues.push(TypeIssue::new(
        togi_db::TYPE_MISMATCH_CODE,
        format!("cannot access field `{name}` on `Unknown`; decode it first"),
        IssueAt::Expr(id),
      ));
      return;
    }
    let known = match self.body.exprs.get(id.index()) {
      Some(Expr::Member { object, .. }) => self.known_result(*object),
      _ => None,
    };
    self.check_solved(DeferredCheck::Member {
      at: id,
      object: object_ty.clone(),
      name: name.to_owned(),
      known,
    });
  }

  /// Whether `local` is introduced by an import whose source is a
  /// JavaScript dependency (a bare package, a `node:` module, a
  /// relative `.js` path, …) rather than a local togi module
  /// (`./x.tg`/`../x.tgx`): `Some(false)` for a togi-module
  /// import, `None` when no import binding introduces the name.
  /// Aliased and namespace bindings count alike: the binding's
  /// local name is what the source names.
  fn import_is_js_dep(&self, local: &str) -> Option<bool> {
    let imports = super::queries::module_import_bindings(self.db, self.file);
    let binding = imports.get(local).and_then(|bindings| bindings.first())?;
    binding
      .source
      .as_deref()
      .map(|source| !togi_hir::is_togi_specifier(source))
  }

  /// Whether `name` is bound by a scope frame this checker sees
  /// (a parameter, a `let`, a pattern). `module_lets` is not
  /// consulted here: `lookup` caches import types there too, so
  /// it cannot tell a module binding from an import.
  fn name_is_locally_bound(&self, name: &str) -> bool {
    self.scopes.iter().any(|scope| scope.contains_key(name))
      || self.signature.params.iter().any(|param| param.name == name)
      || self.body.params.iter().any(|param| param.name == name)
  }

  /// Positive-evidence genuineness for a root/plain name: a
  /// binding recorded genuine at its transfer, a JS-dependency
  /// import no local binding shadows, or a JavaScript global.
  /// `None` means no positive evidence (a parameter, a module
  /// binding, an unknown): callers must treat that as NOT
  /// genuine — there is no default-allow fallback anywhere.
  fn name_genuine_evidence(&self, name: &str) -> Option<bool> {
    if let Some(genuine) = self.binding_genuine_extern(name) {
      return Some(genuine);
    }
    if self.name_is_locally_bound(name) {
      return Some(false);
    }
    // A module-level `let` shadows any import of the same name (as
    // in `lookup`): its genuineness is its syntactic dep
    // provenance — an extracted dep object (`let api = dep.api`)
    // is genuine, a locally built module object is not.
    if self.module_let_binds(name) {
      return Some(self.module_binding_provenance(name).is_some());
    }
    if let Some(js_dep) = self.import_is_js_dep(name) {
      return Some(js_dep);
    }
    // A module-level binding resolved through `module_lets` (and
    // not an import, handled above) is a togi root, not a JS one.
    if self.module_lets.contains_key(name) {
      return Some(false);
    }
    togi_hir::JS_GLOBALS.contains(&name).then_some(true)
  }

  /// Whether the root binding `name` of a member/index chain is a
  /// genuine JavaScript root for as-cast allowance (ADR-0004):
  /// see `name_genuine_evidence`. Generic, parameter, variable
  /// and local-module roots are not genuine, however their
  /// members resolve to the `Extern` hole.
  fn chain_root_is_genuine(&self, name: &str) -> bool {
    self.name_genuine_evidence(name).unwrap_or(false)
  }

  /// The root binding name under a member/index chain (through a
  /// call-free chain only): `g.inner.take` roots at `g`.
  fn chain_root_name(&self, mut target: ExprId) -> Option<String> {
    for _ in 0 .. 64 {
      match self.body.exprs.get(target.index())?.clone() {
        Expr::Name(name) => return Some(name),
        Expr::Path(segments) => return segments.first().cloned(),
        Expr::Member { object, .. } | Expr::Index { object, .. } => target = object,
        _ => return None,
      }
    }
    None
  }

  /// Whether an `Extern`-typed callee is genuinely an extern
  /// (JS) call, as opposed to the `Extern` hole `member_result`
  /// defaults unknown members of `Param`/`Var`/`Unknown` (and other
  /// concrete) receivers to (ADR-0004): a direct `as` cast
  /// argument is only allowed for the genuine case. A member (or
  /// index) chain counts only when its root binding is a genuine
  /// JavaScript root (see `chain_root_is_genuine`); a plain name
  /// counts by its binding's recorded genuineness, its import
  /// kind, or — for a parameter/global `Extern` value itself —
  /// the plain-call marking it always had.
  pub(super) fn callee_is_genuine_extern(&self, callee: ExprId) -> bool {
    self.callee_is_genuine_extern_depth(callee, 0)
  }

  fn callee_is_genuine_extern_depth(&self, callee: ExprId, depth: usize) -> bool {
    if depth > 64 {
      return false;
    }
    match self.body.exprs.get(callee.index()).cloned() {
      Some(Expr::Name(name)) => self.name_genuine_evidence(&name).unwrap_or(false),
      Some(Expr::Path(segments)) => segments
        .first()
        .is_some_and(|root| self.chain_root_is_genuine(root)),
      Some(Expr::Member { .. } | Expr::Index { .. }) => {
        self
          .chain_root_name(callee)
          .is_some_and(|root| self.chain_root_is_genuine(&root))
          // A computed receiver tracing to a dep object (`f().register(…)`
          // through a closure/`fn` return, a pipe capture) is a
          // genuine JS call by its traced provenance.
          || self.init_provenance(callee).is_some()
      },
      // Decision (documented): an `unsafe`-wrapped callee counts
      // genuine only when the wrapped expression is itself a
      // genuine member-access/call/name on a genuine root — the
      // wrapper neither creates nor destroys genuineness (hence
      // the merged `Call`/`Unsafe` arm). A call result tracing to
      // a dep object counts for the same reason as above.
      Some(Expr::Call { callee: inner, .. } | Expr::Unsafe(inner)) =>
        self.callee_is_genuine_extern_depth(inner, depth + 1)
          || self.init_provenance(callee).is_some(),
      Some(Expr::Block {
        tail: Some(tail), ..
      }) => self.callee_is_genuine_extern_depth(tail, depth + 1),
      // Decision (documented): a conditional callee is genuine
      // only when every branch that can produce it is genuine.
      Some(Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
      }) =>
        self.callee_is_genuine_extern_depth(then_branch, depth + 1)
          && self.callee_is_genuine_extern_depth(else_branch, depth + 1),
      Some(Expr::Match { arms, .. }) =>
        !arms.is_empty()
          && arms
            .iter()
            .all(|arm| self.callee_is_genuine_extern_depth(arm.body, depth + 1)),
      // No positive evidence through the root walk: NOT genuine.
      _ => false,
    }
  }

  /// The genuine-extern decision for an initializer/transfer
  /// source used as provenance for the bindings it creates: a
  /// member/index access or a call is decided by its
  /// callee/receiver chain, a plain name by its positive
  /// evidence (`name_genuine_evidence`), `unsafe`/block wrappers
  /// by their wrapped expression, conditionals only when every
  /// branch is genuine, and array/tuple literals only when
  /// every element is. `None` (a shape with no such evidence)
  /// must be treated by callers as NOT genuine.
  pub(super) fn init_genuine_extern(&self, init: ExprId) -> Option<bool> {
    self.init_genuine_extern_depth(init, 0)
  }

  fn init_genuine_extern_depth(&self, init: ExprId, depth: usize) -> Option<bool> {
    if depth > 64 {
      return None;
    }
    match self.body.exprs.get(init.index())?.clone() {
      Expr::Member { .. } | Expr::Index { .. } | Expr::Call { .. } =>
        Some(self.callee_is_genuine_extern(init)),
      Expr::Name(name) => self.name_genuine_evidence(&name),
      Expr::Path(segments) => segments
        .first()
        .map(|root| self.chain_root_is_genuine(root)),
      Expr::Unsafe(inner) => self.init_genuine_extern_depth(inner, depth + 1),
      Expr::Block {
        tail: Some(tail), ..
      } => self.init_genuine_extern_depth(tail, depth + 1),
      Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
      } => Some(
        self
          .init_genuine_extern_depth(then_branch, depth + 1)
          .unwrap_or(false)
          && self
            .init_genuine_extern_depth(else_branch, depth + 1)
            .unwrap_or(false),
      ),
      Expr::Match { arms, .. } => Some(
        !arms.is_empty()
          && arms.iter().all(|arm| {
            self
              .init_genuine_extern_depth(arm.body, depth + 1)
              .unwrap_or(false)
          }),
      ),
      Expr::Array(elems) | Expr::Tuple(elems) => Some(
        !elems.is_empty()
          && elems.iter().all(|elem| {
            self
              .init_genuine_extern_depth(*elem, depth + 1)
              .unwrap_or(false)
          }),
      ),
      _ => None,
    }
  }

  pub(super) fn member_result(&mut self, object_ty: &Type, name: &str, at: IssueAt) -> Type {
    let pruned = self.resolve(object_ty);
    // #46: a rigid generic parameter has no members — `x.length`
    // on `T` must not fall through to the `Extern` default below
    // and then satisfy whatever type the context expects.
    if let TypeData::Param { name: param, .. } = pruned.data() {
      let param = param.clone();
      self.issues.push(TypeIssue::new(
        super::TYPE_MISMATCH_CODE,
        format!("cannot use member `{name}` on a value of generic type `{param}`"),
        at,
      ));
      return Type::extern_();
    }
    match pruned.data() {
      TypeData::Tuple(elems) => togi_hir::parse_tuple_index(name)
        .and_then(|index| elems.get(index).cloned())
        .unwrap_or_else(Type::extern_),
      TypeData::Array(_) | TypeData::Str | TypeData::Map(..) | TypeData::Set(_) => {
        let sized = (name == "length"
          && matches!(pruned.data(), TypeData::Array(_) | TypeData::Str))
          || (name == "size" && matches!(pruned.data(), TypeData::Map(..) | TypeData::Set(_)));
        if sized {
          Type::int()
        } else {
          self
            .builtin_member_function_type(&pruned, name)
            .unwrap_or_else(Type::extern_)
        }
      },
      TypeData::Record { fields, .. } => fields
        .iter()
        .find(|(field_name, _)| field_name == name)
        .map_or_else(Type::extern_, |(_, ty)| ty.clone()),
      TypeData::Nominal { decl, args, .. } => {
        let (decl, args) = (decl.clone(), args.clone());
        // ADR-0024: `JsArray.length` / `JsMap.size` read as `Int`;
        // other members use the built-in table (mutating rows
        // included, so the gate in `apply_mutating_collection_call`
        // still types the call).
        if decl.module == "core" && (decl.name == "JsArray" || decl.name == "JsMap") {
          let sized = (decl.name == "JsArray" && name == "length")
            || (decl.name == "JsMap" && name == "size");
          return if sized {
            Type::int()
          } else {
            self
              .builtin_member_function_type(&pruned, name)
              .unwrap_or_else(Type::extern_)
          };
        }
        if decl.module == "core" && decl.name == "Result" {
          return match name {
            "ok" => Type::bool_(),
            "value" => args.first().cloned().unwrap_or_else(Type::unknown),
            "error" => args.get(1).cloned().unwrap_or_else(Type::unknown),
            _ => Type::extern_(),
          };
        }
        // A struct field, an enum variant field, or the tag: search the
        // declaration (later tickets strip this to the matched variant).
        if let Some(record) = self.nominal_as_record(&pruned)
          && let TypeData::Record { fields, .. } = record.data()
          && let Some((_, ty)) = fields.iter().find(|(field_name, _)| field_name == name)
        {
          return ty.clone();
        }
        self
          .nominal_field(&pruned, name)
          .unwrap_or_else(Type::extern_)
      },
      _ => Type::extern_(),
    }
  }

  pub(super) fn nominal_field(&mut self, ty: &Type, name: &str) -> Option<Type> {
    let (decl, args) = match ty.data() {
      TypeData::Nominal { decl, args, .. } => (decl.clone(), args.clone()),
      _ => return None,
    };
    let file = togi_db::package_file(self.db, self.package, decl.module.clone())?;
    let tree = togi_hir::module_item_tree(self.db, file);
    let origin = local_decl(tree, file, &decl.name)?;
    if origin.kind != crate::signatures::DeclKind::Enum {
      return None;
    }
    let enums = enum_variants(self.db, self.package, file, origin.item);
    if enums.tag == name {
      return Some(Type::string());
    }
    let map = self.instantiate_fields(&enums.owner, &enums.generic_params, &args);
    for variant in &enums.variants {
      for field in &variant.fields {
        if field.name.as_deref() == Some(name) {
          return Some(Self::subst_params(&map, &field.ty));
        }
      }
      if variant.fields.len() == 1 && variant.fields[0].name.is_none() && name == "value" {
        return Some(Self::subst_params(&map, &variant.fields[0].ty));
      }
    }
    None
  }

  /// For a nominal struct type: its name and the constructor-call
  /// spelling (`User { name: …, age: … }`, or `UserId(…)` for a
  /// single unnamed field) used in diagnostics. `None`
  /// for enums, core types and non-nominals.
  pub(super) fn nominal_struct_constructor(&self, ty: &Type) -> Option<(String, String)> {
    let (decl, name) = match ty.data() {
      TypeData::Nominal { decl, name, .. } => (decl.clone(), name.clone()),
      _ => return None,
    };
    if decl.module == "core" {
      return None;
    }
    let file = togi_db::package_file(self.db, self.package, decl.module.clone())?;
    let tree = togi_hir::module_item_tree(self.db, file);
    let origin = local_decl(tree, file, &decl.name)?;
    if origin.kind != crate::signatures::DeclKind::Struct {
      return None;
    }
    let fields = struct_fields(self.db, self.package, file, origin.item);
    let parts: Vec<String> = fields
      .fields
      .iter()
      .map(|field| {
        field
          .name
          .as_ref()
          .map_or_else(|| "…".to_owned(), |field_name| format!("{field_name}: …"))
      })
      .collect();
    let all_named =
      !fields.fields.is_empty() && fields.fields.iter().all(|field| field.name.is_some());
    if all_named {
      Some((name.clone(), format!("{name} {{ {} }}", parts.join(", "))))
    } else {
      Some((name.clone(), format!("{name}({})", parts.join(", "))))
    }
  }
}
