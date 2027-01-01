use super::{
  BTreeMap,
  BTreeSet,
  BinaryOp,
  Checker,
  ConstructorKind,
  ConstructorTarget,
  DeclOrigin,
  EffectOriginKind,
  Expr,
  ExprId,
  FieldSig,
  ForIterable,
  INT_EXPECTED_CODE,
  IfCondition,
  IssueAt,
  Item,
  ItemId,
  MISSING_ANNOTATION_CODE,
  Pattern,
  PatternId,
  RECURSIVE_INFERENCE_CODE,
  Statement,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  enum_variants,
  native_js_app,
  resolve_decl_for_path,
  struct_fields,
  walk_expr,
};

/// `(decl key, instantiated fields, generic map)` of a constructor
/// declared by a bare package's `@togi` tag.
type BarePkgCtorFields = (
  crate::ty::DeclKey,
  Vec<FieldSig>,
  BTreeMap<(String, u32), Type>,
);

impl Checker<'_> {
  /// Resolves a constructor target to its declaration origin, using the
  /// written path when the callee/pattern carries one.
  pub(super) fn constructor_origin(
    &self,
    target: &ConstructorTarget,
    written: &[String],
  ) -> Option<DeclOrigin> {
    let type_segments: &[String] = if target.kind == ConstructorKind::Variant && written.len() > 1 {
      &written[.. written.len() - 1]
    } else {
      written
    };
    if !type_segments.is_empty()
      && let Some(origin) = resolve_decl_for_path(self.db, self.package, self.file, type_segments)
    {
      return Some(origin);
    }
    let fallback: Vec<String> = if target.kind == ConstructorKind::Struct {
      vec![target.name.clone()]
    } else {
      vec![target.enum_name.clone()]
    };
    if fallback[0].is_empty() {
      return None;
    }
    resolve_decl_for_path(self.db, self.package, self.file, &fallback)
  }

  /// Field types of a constructor (instantiated), plus its nominal type
  /// factory: `(fields, decl key)`.
  pub(super) fn constructor_fields(
    &mut self,
    origin: DeclOrigin,
    variant: Option<&str>,
    given_args: &[Type],
  ) -> (Vec<FieldSig>, BTreeMap<(String, u32), Type>) {
    let (owner, generic_names, variant_fields) = match origin.kind {
      crate::signatures::DeclKind::Struct => {
        let fields = struct_fields(self.db, self.package, origin.file, origin.item);
        (
          fields.owner.clone(),
          fields.generic_params.clone(),
          fields.fields,
        )
      },
      crate::signatures::DeclKind::Enum => {
        let enums = enum_variants(self.db, self.package, origin.file, origin.item);
        let found = variant
          .and_then(|name| {
            enums
              .variants
              .iter()
              .find(|candidate| candidate.name == name)
          })
          .map_or_else(Vec::new, |found| found.fields.clone());
        (enums.owner.clone(), enums.generic_params, found)
      },
      crate::signatures::DeclKind::Alias
      | crate::signatures::DeclKind::Effect
      | crate::signatures::DeclKind::EffectAlias => (String::new(), Vec::new(), Vec::new()),
    };
    let map = self.instantiate_fields(&owner, &generic_names, given_args);
    let instantiated = variant_fields
      .iter()
      .map(|field| FieldSig {
        name: field.name.clone(),
        ty: Self::subst_params(&map, &field.ty),
      })
      .collect();
    (instantiated, map)
  }

  /// The `(decl key, instantiated fields, generic map)` of a
  /// constructor whose declaration lives in a bare package's `@togi`
  /// interface (no togi source origin exists for it): the import
  /// binding introducing the written type name names the package and
  /// the exported declaration, whose tag carries the field types.
  /// `None` for every other constructor (and for namespace paths,
  /// whose bare-package form has no declaration origin either).
  pub(super) fn bare_pkg_ctor_fields(
    &mut self,
    target: &ConstructorTarget,
    written: &[String],
    given_args: &[Type],
  ) -> Option<BarePkgCtorFields> {
    let local = match target.kind {
      ConstructorKind::Variant if written.len() > 1 => written.first()?.as_str(),
      ConstructorKind::Variant => target.enum_name.as_str(),
      _ => written.first().map_or(target.name.as_str(), String::as_str),
    };
    if local.is_empty() {
      return None;
    }
    let mut found = None;
    for item in &self.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      if let Some(binding) = import
        .bindings
        .iter()
        .find(|binding| binding.local == local)
      {
        found = Some((import.source.clone(), binding.imported.clone()));
        break;
      }
    }
    let (source, imported) = found?;
    let source = source.as_deref()?;
    let decl = crate::pkg_interface::bare_pkg_type_decl(self.db, self.package, source, &imported)?;
    let (generics, raw_fields) = match (target.kind, decl) {
      (
        ConstructorKind::Struct,
        crate::pkg_interface::BarePkgTypeDecl::Struct { generics, fields },
      ) => (generics, fields),
      (
        ConstructorKind::Variant,
        crate::pkg_interface::BarePkgTypeDecl::Enum {
          generics, variants, ..
        },
      ) => {
        let fields = variants
          .iter()
          .find(|(variant, _)| variant == &target.name)
          .map(|(_, fields)| fields.clone())?;
        (generics, fields)
      },
      _ => return None,
    };
    let module = crate::pkg_interface::bare_pkg_module_key(source)?;
    let owner = format!("{module}#{imported}");
    let map = self.instantiate_fields(&owner, &generics, given_args);
    let fields = raw_fields
      .iter()
      .map(|(name, ty)| FieldSig {
        name: name.clone(),
        ty: Self::subst_params(&map, ty),
      })
      .collect();
    Some((crate::ty::DeclKey::new(module, imported), fields, map))
  }

  /// Pre-binds a block's local `fn` names to fresh variables
  /// (ticket 04 hoisting): calls before the declaration line and
  /// sibling recursion resolve against them, and each definition
  /// unifies its variable with the closure type when processed.
  pub(super) fn hoist_local_fns(&mut self, statements: &[Statement]) {
    for statement in statements {
      if let Statement::LocalFn { name, .. } = statement {
        let ty = self.fresh();
        if let Some(scope) = self.scopes.last_mut()
          && !scope.contains_key(name)
        {
          scope.insert(name.clone(), ty);
          if self.explain
            && let Statement::LocalFn { definition, .. } = statement
          {
            scope.bind_closure(name, *definition);
          }
        }
      }
    }
  }

  /// Types one local `fn` definition (ticket 04): parameter types are
  /// required, as for private functions; a (self-)recursive one needs
  /// a return type; the inferred closure type unifies with the
  /// hoisted variable for its name.
  pub(super) fn process_local_fn(&mut self, name: &str, definition: ExprId) {
    let Some(Expr::Closure {
      params,
      return_type,
      ..
    }) = self.body.exprs.get(definition.index()).cloned()
    else {
      return;
    };
    for (index, param) in params.iter().enumerate() {
      if param.ty.is_none() {
        let message = param.pattern_text.as_ref().map_or_else(
          || {
            format!(
              "parameter `{}` needs a type annotation (write `{}: <type>`)",
              param.name, param.name
            )
          },
          |pattern| {
            format!(
              "parameter pattern `{pattern}` needs a type annotation (write `{pattern}: <type>`)"
            )
          },
        );
        self.issues.push(TypeIssue::new(
          MISSING_ANNOTATION_CODE,
          message,
          IssueAt::ClosureParam {
            expr: definition,
            index: u16::try_from(index).unwrap_or(u16::MAX),
          },
        ));
      }
    }
    if return_type.is_none() && self.local_fn_is_recursive(definition, name) {
      self.issues.push(TypeIssue::new(
        RECURSIVE_INFERENCE_CODE,
        format!("function `{name}` is recursive and needs a return type"),
        IssueAt::Expr(definition),
      ));
    }
    let ty = self.infer(definition, None);
    let variable = self
      .scopes
      .last()
      .and_then(|scope| scope.get(name).cloned());
    if let Some(variable) = &variable {
      let _ = self.assignable(variable, &ty);
    }
    if let Some(scope) = self.scopes.last_mut() {
      scope.insert(name.to_owned(), ty);
      if self.explain {
        scope.bind_closure(name, definition);
      }
    }
  }

  /// Whether a local `fn` body references its own name (through the
  /// call-graph reference walk, with its parameters bound).
  pub(super) fn local_fn_is_recursive(&self, definition: ExprId, name: &str) -> bool {
    let mut targets = BTreeMap::new();
    targets.insert(name.to_owned(), 0_usize);
    let mut edges = BTreeSet::new();
    walk_expr(
      &self.body,
      definition,
      &BTreeSet::new(),
      &targets,
      &mut edges,
      0,
    );
    edges.contains(&0)
  }

  pub(super) fn process_statement(&mut self, statement: &Statement) {
    match statement {
      Statement::LocalFn { name, definition } => {
        self.process_local_fn(name, *definition);
      },
      Statement::Let {
        pattern,
        init,
        ty,
        else_block,
      } => {
        self.process_let_stmt(*pattern, *init, *ty, *else_block);
      },
      Statement::Assign {
        target,
        operator,
        value,
      } => {
        self.process_assign(*target, *operator, *value);
      },
      Statement::Expr(id) => {
        let _ = self.infer(*id, None);
      },
      Statement::Return(value) => {
        self.infer_return(*value);
      },
      Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
      Statement::For {
        pattern,
        iterable,
        body,
      } => {
        self.process_for(*pattern, iterable, *body);
      },
      Statement::While { condition, body } => {
        // May-analysis: the body may run zero times, so facts
        // after the loop merge the pre-loop state and the
        // body-end state (a clean assignment in the body never
        // cleans the zero-iteration path; must-facts decided
        // only in the body drop to no-evidence).
        let before_loop = self.facts_snapshot();
        self.push_tracked_scope();
        match condition {
          IfCondition::Expr(id) => {
            let _ = self.infer(*id, None);
          },
          IfCondition::Let { pattern, value } => {
            let subject = self.infer(*value, None);
            let subject = self.pattern_subject(*value, subject, [*pattern]);
            let entries = self.value_taint_entries(*value);
            let alias_entries = self.fn_alias_entries(*value);
            let genuines = self.pattern_genuines(*value, *pattern, false);
            let provenances = self.pattern_provenances(*value, *pattern);
            let bind_before = self.bindings.len();
            self.bind_pattern(*pattern, &subject);
            self.apply_pattern_facts(
              *pattern,
              &entries,
              &alias_entries,
              &genuines,
              &provenances,
              bind_before,
            );
          },
        }
        let _ = self.infer(*body, None);
        let body_end = self.facts_snapshot();
        self.pop_tracked_scope();
        self.restore_merged_facts(&[before_loop, body_end]);
      },
    }
  }

  pub(super) fn process_for(&mut self, pattern: PatternId, iterable: &ForIterable, body: ExprId) {
    // A `for` bind is an element extraction from the iterable:
    // container slots (Index/field) collapse to the element's
    // Whole taint/alias through the shared pattern transfer.
    let mut elem_entries: Vec<(super::TaintSlot, super::expr::JsConversion)> = Vec::new();
    let mut elem_aliases: Vec<(super::TaintSlot, ItemId)> = Vec::new();
    let mut elem_genuines: Vec<(String, bool)> = Vec::new();
    let mut elem_provenances: Vec<(String, Option<super::ExternProvenance>)> = Vec::new();
    let elem = match iterable {
      ForIterable::Range { start, end, .. } => {
        let start_ty = self.infer(*start, None);
        let end_ty = self.infer(*end, None);
        self.check_int(*start, &start_ty);
        self.check_int(*end, &end_ty);
        Type::int()
      },
      ForIterable::Expr(id) => {
        let iterated = self.infer(*id, None);
        elem_entries = self
          .value_taint_entries(*id)
          .into_iter()
          .map(|(_, kind)| (super::TaintSlot::Whole, kind))
          .collect();
        if elem_entries.is_empty()
          && let Some(kind) = self.transfer_taint(*id)
        {
          elem_entries.push((super::TaintSlot::Whole, kind));
        }
        elem_aliases = self
          .fn_alias_entries(*id)
          .into_iter()
          .map(|(_, item)| (super::TaintSlot::Whole, item))
          .collect();
        elem_genuines = self.pattern_genuines(*id, pattern, true);
        elem_provenances = self.pattern_provenances(*id, pattern);
        self.iter_elem_type_at(&iterated, Some(*id))
      },
    };
    // May-analysis, as for `while`: the body may run zero times.
    let before_loop = self.facts_snapshot();
    self.push_tracked_scope();
    let bind_before = self.bindings.len();
    self.bind_pattern(pattern, &elem);
    // #47: an element that does not match a *constructor* pattern
    // would bind garbage (`for Some(x) in [Some(1), None]` prints
    // `NaN` for the `None` element). Array/tuple destructuring
    // patterns stay legal (a documented corpus feature,
    // `for [key, value] in pairs`), matching `let` semantics.
    if self.pattern_has_constructor(pattern, 0) {
      self.check_irrefutable(pattern, &elem, "for");
    }
    self.apply_pattern_facts(
      pattern,
      &elem_entries,
      &elem_aliases,
      &elem_genuines,
      &elem_provenances,
      bind_before,
    );
    let _ = self.infer(body, None);
    let body_end = self.facts_snapshot();
    self.pop_tracked_scope();
    self.restore_merged_facts(&[before_loop, body_end]);
  }

  pub(super) fn process_assign(
    &mut self,
    target: ExprId,
    operator: Option<BinaryOp>,
    value: ExprId,
  ) {
    // Assignment flows through the target binding (ADR-0024):
    // a tainted value taints it, a clean one clears it, decided
    // against the bindings in effect before the value is inferred.
    self.update_assign_taint(target, operator.is_some(), value);
    let target_ty = self.infer(target, None);
    // A member/index write on an `Extern` value performs `Js`
    // (reading a member does not).
    let object_id = match self.body.exprs.get(target.index()) {
      Some(Expr::Member { object, .. } | Expr::Index { object, .. }) => Some(*object),
      _ => None,
    };
    let object_is_js = object_id.is_some_and(|object| {
      self.expr_types.get(&object).is_some_and(|object_ty| {
        self.resolve(object_ty).is_extern()
          || self.resolve(object_ty).is_js_array()
          || self.resolve(object_ty).is_js_map()
      })
    });
    if object_id.is_some_and(|object| self.write_reaches_js(object)) {
      // An index/member write on an `Extern` value performs `Js`
      // (reading a member does not); the same holds for a write
      // through a live `JsArray`/`JsMap` reference (ADR-0024), also
      // when it goes on into a togi value stored there.
      self.add_effect(native_js_app(), target);
      self.trace_native(target, EffectOriginKind::ExternWrite, target, native_js_app);
    }
    // A property assignment on an `Extern` (JS-reference) object
    // (`channel.onmessage = e => …`, `pc.onicecandidate = e => …`)
    // is an extern callback slot, exactly like an `Extern` call
    // argument: infer the RHS in that context so an unannotated
    // closure parameter binds to `Extern` when the body leaves it
    // unsolved, instead of demanding `togi/needs-type-annotation`.
    // A plain togi struct/record field is not a JS reference, so
    // its assignment keeps the ordinary expected-type inference.
    let extern_member_write = operator.is_none()
      && object_is_js
      && matches!(
        self.body.exprs.get(target.index()),
        Some(Expr::Member { .. })
      );
    let mut assigned_value_ty: Option<Type> = None;
    match operator {
      Some(op) => {
        let value_ty = self.infer(value, None);
        // ADR-0004: `x += u` (and `u += x`) reject the undecoded
        // `Unknown` side; `binary_result` runs undiagnosed here, so
        // report it directly. `Extern` keeps passing through.
        let target_pruned = self.resolve(&target_ty);
        let value_pruned = self.resolve(&value_ty);
        if target_pruned.is_unknown() {
          self.mismatch(IssueAt::Expr(target), &value_pruned, &target_pruned);
        } else if value_pruned.is_unknown() {
          self.mismatch(IssueAt::Expr(value), &target_pruned, &value_pruned);
        }
        let _ = self.binary_result(op, &target_ty, &value_ty, value, target, false);
      },
      None => {
        if !self.resolve(&target_ty).is_extern()
          && !matches!(self.resolve(&target_ty).data(), TypeData::Var(_))
        {
          // A concrete target type (e.g. `Int` for `JsArray<Int>.length`)
          // is always checked, even on a `JsArray`/`JsMap`/`Extern`
          // object: `a.length = 1.5` must mismatch against `Int`.
          let expected = target_ty.clone();
          let found = self.infer(value, None);
          assigned_value_ty = Some(found.clone());
          if !self.assignable_snapshot(&expected, &found)
            && !self.try_widen_mut_binding(target, &expected, &found)
          {
            // Re-run for real to bind/record precisely once.
            self.mismatch(IssueAt::Expr(value), &expected, &found);
          }
        } else if extern_member_write {
          // Only an `Extern`/unresolved-`Var` target may take the
          // extern-callback inference above (the `channel.onmessage`
          // shape); it must not bypass concrete checking.
          assigned_value_ty = Some(self.infer_extern_arg(value));
        } else {
          assigned_value_ty = Some(self.infer(value, None));
        }
      },
    }
    // ADR-0016: storing a function value into a member/index of an
    // extern-typed object hands it to JavaScript exactly like an
    // extern-call argument does, so the same escape check applies
    // (the `Async` half against the member's declared type).
    if operator.is_none()
      && object_is_js
      && let Some(value_ty) = assigned_value_ty
    {
      let promise_ok = self.extern_member_accepts_promise(target);
      self.check_function_escapes_to_js(value, &value_ty, promise_ok);
    }
  }

  /// ADR-0017: an inferred `let mut` binding takes the join of its
  /// assignments — `x = 2.5` after `let mut x = 1` widens `x` to
  /// `Number` instead of failing. Only a plain-name target with a
  /// live, mutable, unannotated binding widens, and only when the
  /// join is a proper supertype of both sides (an incompatible
  /// assignment joins to `Unknown` and keeps the mismatch).
  pub(super) fn try_widen_mut_binding(
    &mut self,
    target: ExprId,
    current: &Type,
    found: &Type,
  ) -> bool {
    let Some(Expr::Name(name)) = self.body.exprs.get(target.index()).cloned() else {
      return false;
    };
    let Some(index) = self.live_binding_index(&name) else {
      return false;
    };
    if self.annotated_bindings.contains(&index) {
      return false;
    }
    let mutable = matches!(
      self.body.patterns.get(self.bindings[index].2.index()),
      Some(Pattern::Bind { mutable: true, .. } | Pattern::Identifier { mutable: true, .. })
    );
    if !mutable {
      return false;
    }
    let joined = self.join_types(current, found);
    if joined.is_unknown() || joined == self.resolve(current) {
      return false;
    }
    // Widening a function's row changes how it is called, and calls (or
    // closures) before this assignment were already checked against the
    // narrower row.
    if holds_function(&self.prune(&joined)) {
      return false;
    }
    if !self.assignable_snapshot(&joined, current) || !self.assignable_snapshot(&joined, found) {
      return false;
    }
    self.bindings[index].1.clone_from(&joined);
    if let Some(frame) = self
      .scopes
      .iter()
      .rposition(|scope| scope.contains_key(&name))
    {
      self.scopes[frame].insert(name, joined);
    }
    true
  }

  pub(super) fn check_int(&mut self, at_id: ExprId, ty: &Type) {
    let pruned = self.resolve(ty);
    if pruned.is_int() || pruned.is_extern() {
      return;
    }
    if matches!(pruned.data(), TypeData::Var(_)) {
      // A still-variable type is an unbound inference variable
      // (`resolve` keeps variables, unlike `prune`), which an Int
      // fits. A genuine `Unknown` (ADR-0004) instead falls through
      // to the diagnostic below: decode it before using it as an
      // `Int`. (`Extern` keeps passing through the interim hole.)
      return;
    }
    self.issues.push(TypeIssue::new(
      INT_EXPECTED_CODE,
      format!("expected Int, found {pruned}"),
      IssueAt::Expr(at_id),
    ));
  }

  pub(super) fn iter_elem_type(&mut self, iterated: &Type) -> Type {
    self.iter_elem_type_at(iterated, None)
  }

  /// `iter_elem_type` with an optional site: an `Unknown` iterable
  /// is rejected at the site when one is known (ADR-0004, `for x in
  /// u {}`); pattern subjects (no site) keep the silent `Extern`.
  pub(super) fn iter_elem_type_at(&mut self, iterated: &Type, at: Option<ExprId>) -> Type {
    let pruned = self.resolve(iterated);
    if pruned.is_unknown()
      && let Some(at_id) = at
    {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        "cannot iterate `Unknown`; decode it first".to_owned(),
        IssueAt::Expr(at_id),
      ));
      return Type::extern_();
    }
    if let Some(elem) = pruned.js_array_elem() {
      return elem;
    }
    if let Some((key, value)) = pruned.js_map_args() {
      return Type::tuple(vec![key, value]);
    }
    match pruned.data() {
      TypeData::Array(elem) | TypeData::Set(elem) => (**elem).clone(),
      TypeData::Map(key, value) => Type::tuple(vec![(**key).clone(), (**value).clone()]),
      TypeData::Str => Type::string(),
      TypeData::Tuple(elems) => {
        let mut joined: Option<Type> = None;
        for elem in elems {
          joined =
            Some(joined.map_or_else(|| elem.clone(), |current| self.join_types(&current, elem)));
        }
        joined.unwrap_or_else(Type::unknown)
      },
      TypeData::Nominal { .. } =>
        if let Some((ok, _)) = pruned.result_args() {
          ok
        } else {
          Type::extern_()
        },
      _ => Type::extern_(),
    }
  }

  pub(super) fn join_types(&mut self, a: &Type, b: &Type) -> Type {
    let a_pruned = self.resolve(a);
    let b_pruned = self.resolve(b);
    if a_pruned == b_pruned {
      return a_pruned;
    }
    if a_pruned.is_never() {
      return b_pruned;
    }
    if b_pruned.is_never() {
      return a_pruned;
    }
    if a_pruned.is_extern() {
      return b_pruned;
    }
    if b_pruned.is_extern() {
      return a_pruned;
    }
    match (a_pruned.data(), b_pruned.data()) {
      (TypeData::Int, TypeData::Number) | (TypeData::Number, TypeData::Int) => Type::number(),
      _ =>
        if self.assignable_snapshot(&a_pruned, &b_pruned) {
          a_pruned
        } else if self.assignable_snapshot(&b_pruned, &a_pruned) {
          b_pruned
        } else {
          Type::unknown()
        },
    }
  }

  pub(super) fn infer_return(&mut self, value: Option<ExprId>) {
    let expected = self.return_stack.last().cloned();
    match value {
      Some(id) => match &expected {
        Some(expected) => {
          self.infer(id, Some(expected));
        },
        None => {
          let _ = self.infer(id, None);
        },
      },
      None => {
        if let Some(expected) = &expected
          && !self.assignable_snapshot(expected, &Type::unit())
        {
          let unit = Type::unit();
          self.mismatch(IssueAt::Item, expected, &unit);
        }
      },
    }
  }

  pub(super) fn literal_check(
    &mut self,
    id: ExprId,
    candidate: &str,
    base: &Type,
    expected: &Type,
  ) {
    let expected_pruned = self.resolve(expected);
    match expected_pruned.data() {
      TypeData::Union(members) => {
        let members = members.clone();
        let ok = members.iter().any(|member| {
          matches!(member.data(), TypeData::Literal(text) if text.as_str() == candidate)
            || self.assignable_snapshot(member, base)
        });
        if !ok {
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            format!(
              "expected {}, found {}",
              expected_pruned.print_abbreviated(),
              candidate
            ),
            IssueAt::Expr(id),
          ));
        }
      },
      TypeData::Literal(text) =>
        if text.as_str() != candidate {
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            format!(
              "expected {}, found {}",
              expected_pruned.print_abbreviated(),
              candidate
            ),
            IssueAt::Expr(id),
          ));
        },
      _ =>
        if !self.assignable(expected, base) {
          self.mismatch(IssueAt::Expr(id), expected, base);
        },
    }
  }
}

/// Whether a value of `ty` is, or directly holds, a function.
fn holds_function(ty: &Type) -> bool {
  match ty.data() {
    TypeData::Function { .. } => true,
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => holds_function(elem),
    TypeData::Map(key, value) => holds_function(key) || holds_function(value),
    TypeData::Union(members) | TypeData::Tuple(members) => members.iter().any(holds_function),
    TypeData::Record { fields, .. } => fields.iter().any(|(_, field)| holds_function(field)),
    TypeData::Nominal { args, .. } => args.iter().any(holds_function),
    _ => false,
  }
}
