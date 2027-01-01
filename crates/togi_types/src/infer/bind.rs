use super::{
  Checker,
  ConstructorKind,
  ConstructorTarget,
  DEPTH_EXCEEDED_CODE,
  IssueAt,
  MAX_DEPTH,
  NO_FIELD_CODE,
  Pattern,
  PatternId,
  ResolvedPattern,
  Type,
  TypeData,
  TypeIssue,
  VariantPatternField,
  VariantPatternInfo,
  pattern_field_runtime_key,
};

impl Checker<'_> {
  pub(super) fn record_binding(&mut self, name: &str, ty: Type, at: PatternId) {
    self.bindings.push((name.to_owned(), ty.clone(), at));
    if let Some(scope) = self.scopes.last_mut() {
      scope.insert(name.to_owned(), ty);
    }
  }

  /// Binds `id`, tracking pattern nesting for
  /// [`Self::fitted_subject`]'s `nested` (1 at the outermost
  /// pattern, more inside sub-patterns).
  pub(super) fn bind_pattern(&mut self, id: PatternId, subject: &Type) {
    self.pattern_nesting += 1;
    self.bind_pattern_inner(id, subject);
    self.pattern_nesting -= 1;
  }

  fn bind_pattern_inner(&mut self, id: PatternId, subject: &Type) {
    if self.depth > MAX_DEPTH {
      // Same fail-closed rule as `infer`: report once per body
      // instead of silently leaving the deep bindings unbound.
      if !self.depth_exceeded_reported {
        self.depth_exceeded_reported = true;
        self.issues.push(TypeIssue::new(
          DEPTH_EXCEEDED_CODE,
          format!(
            "pattern is nested too deeply for type checking (depth exceeds {MAX_DEPTH}); \
             split it into smaller patterns"
          ),
          IssueAt::Pattern(id),
        ));
      }
      return;
    }
    self.depth += 1;
    self.pattern_types.insert(id, subject.clone());
    let Some(pattern) = self.body.patterns.get(id.index()).cloned() else {
      self.depth -= 1;
      return;
    };
    if let Some(resolved) = self.resolved_patterns.get(&id).cloned() {
      let nested = self.pattern_nesting > 1;
      self.bind_resolved_pattern(id, &pattern, &resolved, subject, nested);
      self.depth -= 1;
      return;
    }
    let subject = self.fitted_subject(id, subject, self.pattern_nesting > 1);
    match &pattern {
      Pattern::Bind { name, .. } | Pattern::Identifier { name, .. } => {
        self.record_binding(name, subject, id);
      },
      Pattern::Wildcard | Pattern::Rest | Pattern::Literal(_) | Pattern::Unsupported { .. } => {},
      Pattern::Tuple(subs) => {
        let elems = self.tuple_elem_types(&subject, subs.len());
        for (sub, elem_ty) in subs.iter().zip(elems) {
          self.bind_pattern(*sub, &elem_ty);
        }
      },
      Pattern::Array(elems) => self.bind_array_pattern(elems, &subject),
      Pattern::Or(alts) => self.bind_or_pattern(id, alts, &subject),
      Pattern::Range { start, end, .. } => {
        self.bind_pattern(*start, &subject);
        self.bind_pattern(*end, &subject);
      },
      Pattern::Record { fields, .. } => {
        let keys: Vec<String> = fields.iter().map(|field| field.key.clone()).collect();
        self.open_record_subject(&subject, &keys);
        for field in fields {
          let field_ty = self.record_field_type(&subject, &field.key, field.pattern);
          self.bind_pattern(field.pattern, &field_ty);
        }
      },
      Pattern::PathVariant { fields, .. } =>
        for field in fields {
          self.bind_pattern(field.pattern, &Type::extern_());
        },
    }
    self.depth -= 1;
  }

  /// Binds an array pattern against `subject`. A tuple subject (a
  /// `Map<K, V>` entry is the `(K, V)` tuple `for [k, v] in map`
  /// takes apart) binds each element at its own tuple position, not
  /// at the joined element type: joining `K` and `V` would collapse
  /// both bindings to `Unknown`. A rest element binds the joined
  /// type of the tuple's middle.
  fn bind_array_pattern(&mut self, elems: &[togi_hir::ArrayPatternElement], subject: &Type) {
    let tuple_elems = match self.resolve(subject).data() {
      TypeData::Tuple(elems) => Some(elems.clone()),
      _ => None,
    };
    let elem_ty = self.iter_elem_type(subject);
    let rest_at = elems
      .iter()
      .position(|elem| matches!(elem, togi_hir::ArrayPatternElement::Rest(_)));
    let pre = rest_at.unwrap_or(elems.len());
    let post = elems.len() - pre - usize::from(rest_at.is_some());
    for (index, elem) in elems.iter().enumerate() {
      match elem {
        togi_hir::ArrayPatternElement::Pattern(sub) => {
          let bound = tuple_elems.as_ref().map_or_else(
            || elem_ty.clone(),
            |tuple_elems| {
              let at = if rest_at.is_some() && index > pre {
                tuple_elems.len().checked_sub(post + pre + 1 - index)
              } else {
                Some(index)
              };
              at.and_then(|at| tuple_elems.get(at))
                .cloned()
                .unwrap_or_else(|| {
                  // Past the end of the tuple: fall back to the
                  // joined element type.
                  elem_ty.clone()
                })
            },
          );
          self.bind_pattern(*sub, &bound);
        },
        togi_hir::ArrayPatternElement::Rest(Some(sub)) => {
          let array_ty = tuple_elems.as_ref().map_or_else(
            || Type::array(elem_ty.clone()),
            |tuple_elems| {
              let end = tuple_elems.len().saturating_sub(post);
              let middle: &[Type] = if pre <= end {
                &tuple_elems[pre .. end]
              } else {
                &[]
              };
              let joined = middle.iter().fold(None::<Type>, |acc, elem| {
                Some(acc.map_or_else(|| elem.clone(), |current| self.join_types(&current, elem)))
              });
              Type::array(joined.unwrap_or_else(|| elem_ty.clone()))
            },
          );
          self.bind_pattern(*sub, &array_ty);
        },
        togi_hir::ArrayPatternElement::Rest(None) => {},
      }
    }
  }

  /// Binds an or-pattern (#47): every alternative binds the same
  /// names, and a name bound at different types by different
  /// alternatives (`Ok(v) | Err(v)` with `v: Int` in one arm and
  /// `v: String` in the other) is a mismatch — the binding must not
  /// silently take the last alternative's type. The scope is reset
  /// to the first alternative's types so later uses still see a
  /// deterministic type.
  pub(super) fn bind_or_pattern(&mut self, id: PatternId, alts: &[PatternId], subject: &Type) {
    let mut alt_bindings: Vec<Vec<(String, Type)>> = Vec::new();
    for alt in alts {
      let start = self.bindings.len();
      self.bind_pattern(*alt, subject);
      alt_bindings.push(
        self.bindings[start ..]
          .iter()
          .map(|(name, ty, _)| (name.clone(), ty.clone()))
          .collect(),
      );
    }
    let Some(first) = alt_bindings.first().cloned() else {
      return;
    };
    for (name, ty) in &first {
      for other in alt_bindings.iter().skip(1) {
        let Some((_, other_ty)) = other.iter().rev().find(|(n, _)| n == name) else {
          continue;
        };
        if !self.assignable_snapshot(ty, other_ty) || !self.assignable_snapshot(other_ty, ty) {
          let (found, expected) = (self.prune(other_ty), self.prune(ty));
          self.issues.push(TypeIssue::new(
            super::TYPE_MISMATCH_CODE,
            format!(
              "or-pattern binds `{name}` at different types: expected {}, found {}",
              expected.print_abbreviated(),
              found.print_abbreviated()
            ),
            IssueAt::Pattern(id),
          ));
          if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.clone(), ty.clone());
          }
          break;
        }
      }
    }
  }

  /// The runtime field keys of a constructor pattern's written fields
  /// against `target`, mirroring resolution's assignment (explicit
  /// name, punning, then declaration order) without diagnostics: for
  /// a bare variant inference chose among several candidates, the
  /// keys resolution assigned belong to its first candidate.
  pub(super) fn recompute_pattern_fields(
    &self,
    target: &ConstructorTarget,
    pattern: &Pattern,
  ) -> Vec<VariantPatternField> {
    let written = match pattern {
      Pattern::PathVariant { fields, .. } => fields.clone(),
      _ => Vec::new(),
    };
    let mut assigned = vec![false; target.fields.len()];
    let mut fields = Vec::new();
    for field in &written {
      let bind_name = match self.body.patterns.get(field.pattern.index()) {
        Some(Pattern::Bind { name, .. } | Pattern::Identifier { name, .. }) => Some(name.clone()),
        _ => None,
      };
      let (index, fallback): (Option<usize>, String) = field.name.as_ref().map_or_else(
        || {
          let named_index = bind_name.as_deref().and_then(|name| {
            target
              .fields
              .iter()
              .position(|field_name| field_name.as_deref() == Some(name))
          });
          let index = named_index
            .filter(|index| !assigned[*index])
            .or_else(|| assigned.iter().position(|done| !*done));
          (index, bind_name.unwrap_or_default())
        },
        |key_name| {
          let index = target
            .fields
            .iter()
            .position(|field_name| field_name.as_deref() == Some(key_name.as_str()));
          (index, key_name.clone())
        },
      );
      if let Some(index) = index {
        assigned[index] = true;
      }
      fields.push(VariantPatternField {
        key: pattern_field_runtime_key(target, index, &fallback),
        pattern: field.pattern,
      });
    }
    fields
  }

  #[allow(clippy::too_many_lines, reason = "one arm per resolved pattern kind")]
  pub(super) fn bind_resolved_pattern(
    &mut self,
    id: PatternId,
    pattern: &Pattern,
    resolved: &ResolvedPattern,
    subject: &Type,
    nested: bool,
  ) {
    match resolved {
      ResolvedPattern::Constructor(info) => {
        // A bare variant several enums provide: the subject type
        // chooses (ADR-0023), and the field keys are recomputed
        // against the chosen target.
        let effective: VariantPatternInfo = if let Some(candidates) =
          self.pattern_candidates.get(&id).cloned()
        {
          let name = candidates.first().expect("candidates exist").name.clone();
          let chosen = self.choose_variant(&candidates, Some(subject), IssueAt::Pattern(id), &name);
          let recomputed = VariantPatternInfo {
            fields: self.recompute_pattern_fields(&chosen, pattern),
            target: chosen,
          };
          self.pattern_choices.insert(id, recomputed.clone());
          recomputed
        } else {
          info.clone()
        };
        let info = &effective;
        let target = &info.target;
        let subject = &self.fitted_subject(id, subject, nested);
        // Core `Option`/`Result` patterns bind the payload type
        // directly (there is no declaration to look fields up in).
        let resolved_subject = self.resolve(subject);
        let core_payload = match target.kind {
          ConstructorKind::Some => resolved_subject.option_inner(),
          ConstructorKind::Ok => resolved_subject.result_args().map(|(ok, _)| ok),
          ConstructorKind::Err => resolved_subject.result_args().map(|(_, err)| err),
          ConstructorKind::None | ConstructorKind::Struct | ConstructorKind::Variant => None,
        };
        if let Some(payload) = core_payload {
          for field in &info.fields {
            self.bind_pattern(field.pattern, &payload);
          }
          return;
        }
        let segments = match pattern {
          Pattern::PathVariant { segments, .. } => segments.clone(),
          Pattern::Identifier { name, .. } => vec![name.clone()],
          _ => Vec::new(),
        };
        let expected_args: Vec<Type> = match self.resolve(subject).data() {
          TypeData::Nominal { args, .. } => args.clone(),
          _ => Vec::new(),
        };
        let fields = match self.constructor_origin(target, &segments) {
          Some(origin) => {
            let variant = (target.kind == ConstructorKind::Variant).then_some(target.name.as_str());
            self.constructor_fields(origin, variant, &expected_args).0
          },
          // A bare package's `@togi` struct/enum tag: typed fields
          // without a source origin (see `bare_pkg_ctor_fields`).
          None => self
            .bare_pkg_ctor_fields(target, &segments, &expected_args)
            .map_or_default(|(_, fields, _)| fields),
        };
        for field in &info.fields {
          let field_ty = field.key.as_ref().map_or_else(
            || {
              fields
                .first()
                .map_or_else(|| (*subject).clone(), |first| first.ty.clone())
            },
            |key| {
              fields
                .iter()
                .find(|candidate| candidate.name.as_deref() == Some(key.as_str()))
                .map_or_else(
                  || {
                    if fields.len() == 1 && fields[0].name.is_none() {
                      fields[0].ty.clone()
                    } else {
                      Type::extern_()
                    }
                  },
                  |found| found.ty.clone(),
                )
            },
          );
          self.bind_pattern(field.pattern, &field_ty);
        }
      },
      ResolvedPattern::TypeTest => {
        if let Pattern::PathVariant {
          segments, fields, ..
        } = pattern
        {
          if let Some(name) = segments.first() {
            self.check_type_test(id, name);
          }
          let Some(first) = fields.first() else {
            return;
          };
          let bound = match segments.first().map(String::as_str) {
            Some("String") => Type::string(),
            Some("Number") => Type::number(),
            Some("Int") => Type::int(),
            Some("BigInt") => Type::big_int(),
            Some("Bool") => Type::bool_(),
            Some("Array") => Type::array(self.fresh()),
            Some("Map") => Type::map(self.fresh(), self.fresh()),
            Some("Set") => Type::set(self.fresh()),
            _ => Type::extern_(),
          };
          self.bind_pattern(first.pattern, &bound);
        }
      },
      ResolvedPattern::NumberConstant(_) => {
        let _ = self.fitted_subject(id, subject, nested);
      },
    }
  }

  pub(super) fn tuple_elem_types(&mut self, subject: &Type, count: usize) -> Vec<Type> {
    let pruned = self.resolve(subject);
    if let Some(elem) = pruned.js_array_elem() {
      return vec![elem; count];
    }
    match pruned.data() {
      TypeData::Tuple(elems) => (0 .. count)
        .map(|index| elems.get(index).cloned().unwrap_or_else(Type::extern_))
        .collect(),
      TypeData::Array(elem) => vec![(**elem).clone(); count],
      TypeData::Var(id) => {
        let id = *id;
        let elems: Vec<Type> = (0 .. count).map(|_| self.fresh()).collect();
        let tuple_ty = Type::tuple(elems.clone());
        let _ = self.bind_var(id, &tuple_ty);
        elems
      },
      _ => vec![Type::extern_(); count],
    }
  }

  /// The type the record pattern field `key: at` binds from, reporting
  /// a field the subject does not have.
  pub(super) fn record_field_type(&mut self, subject: &Type, key: &str, at: PatternId) -> Type {
    let pruned = self.resolve(subject);
    // A method is not a field, and a union provides the field only
    // when every member does (`{length}` on `Array`/`String` is a
    // field on both and stays valid).
    if let Some(message) = self.pattern_field_problem(&pruned, key, at) {
      self
        .issues
        .push(TypeIssue::new(NO_FIELD_CODE, message, IssueAt::Pattern(at)));
      return Type::extern_();
    }
    if let Some(message) = self.member_problem(&pruned, key, None) {
      self
        .issues
        .push(TypeIssue::new(NO_FIELD_CODE, message, IssueAt::Pattern(at)));
      return Type::extern_();
    }
    let ty = self.member_result(&pruned, key, IssueAt::Pattern(at));
    // A pattern on a collection has no shadow check to catch a member
    // outside the built-in table.
    if ty.is_extern()
      && matches!(
        pruned.data(),
        TypeData::Array(_)
          | TypeData::Str
          | TypeData::Map(..)
          | TypeData::Set(_)
          | TypeData::Tuple(_)
          | TypeData::Promise(_)
      )
    {
      let found = self.prune(&pruned).print_abbreviated();
      self.issues.push(TypeIssue::new(
        NO_FIELD_CODE,
        format!("{found} has no field `{key}`"),
        IssueAt::Pattern(at),
      ));
    }
    ty
  }
}
