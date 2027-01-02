use super::{
  BinaryOp,
  Checker,
  ConstructorKind,
  ConstructorTarget,
  Expr,
  ExprId,
  FieldSig,
  IssueAt,
  NON_EXHAUSTIVE_MATCH_CODE,
  Pat,
  PatternId,
  REFUTABLE_PARAMETER_CODE,
  Refinement,
  Type,
  TypeData,
  TypeIssue,
  UNREACHABLE_ARM_CODE,
  UnaryOp,
  field_index_for_key,
  pat_contains_opaque,
  print_pat,
};

impl Checker<'_> {
  /// A parameter pattern must match every value of the parameter
  /// type (`togi/refutable-parameter`). Routes through
  /// [`Self::check_refutable_full`] with kind `"parameter"`, like
  /// the `let`/`for` checks below.
  pub(super) fn check_refutable_parameter(&mut self, pattern: PatternId, subject: &Type) {
    self.check_refutable_full(pattern, subject, "parameter");
  }

  /// The exhaustiveness core of [`Self::check_refutable_full`]:
  /// normalized with the match machinery, the pattern is refutable
  /// when `_` is still useful against it. `check_refutable_full`
  /// (which `check_refutable_parameter` and the `let`/`for`
  /// wrappers route through) runs the type-test and `Unknown`
  /// checks first, then calls this. Subjects the analysis cannot
  /// read (still a variable after binding, `Unknown`/`Extern`/
  /// `Never`, or a normalized pattern containing an opaque test)
  /// are not reported.
  pub(super) fn check_irrefutable(&mut self, pattern: PatternId, subject: &Type, kind: &str) {
    let subject = self.resolve(subject);
    if matches!(
      subject.data(),
      TypeData::Var(_) | TypeData::Unknown | TypeData::Extern | TypeData::Never
    ) {
      return;
    }
    let normalized = self.normalize_pattern(pattern, &subject, 0);
    if pat_contains_opaque(&normalized) {
      return;
    }
    let useful = self.useful(
      &[vec![normalized]],
      &[Pat::Wildcard],
      std::slice::from_ref(&subject),
      &[0],
      0,
    );
    if useful.is_some() {
      self.push_refutable_issue(pattern, kind);
    }
  }

  fn push_refutable_issue(&mut self, pattern: PatternId, kind: &str) {
    let message = match kind {
      "for" => "refutable `for` pattern: a `for` pattern must match every element of its iterable"
        .to_owned(),
      "let" => "refutable `let` pattern: a `let` pattern must match every value of its type; \
         use `let … else` or `match` for a pattern that can fail"
        .to_owned(),
      _ => "refutable parameter pattern: a parameter pattern must match every value of its type"
        .to_owned(),
    };
    self.issues.push(TypeIssue::new(
      REFUTABLE_PARAMETER_CODE,
      message,
      IssueAt::Pattern(pattern),
    ));
  }

  /// Plain-`let` irrefutability (owner-approved soundness rule): the
  /// exhaustiveness check above, plus the shapes it cannot read — a
  /// type test (`Int(n)` on `Number`, any type test on
  /// `Unknown`/`Extern`), a literal/range/number-constant pattern
  /// on `Unknown`/`Extern`, and a tuple pattern over an `Array`
  /// subject are runtime tests that can fail, and a constructor
  /// pattern on an `Unknown` subject binds `undefined` on mismatch.
  /// All are reported here; `let … else` never reaches this check.
  pub(super) fn check_refutable_let(&mut self, pattern: PatternId, subject: &Type) {
    self.check_refutable_full(pattern, subject, "let");
  }

  /// The same full irrefutability requirement for a `for` element
  /// pattern (see `check_refutable_let`).
  pub(super) fn check_refutable_for(&mut self, pattern: PatternId, subject: &Type) {
    self.check_refutable_full(pattern, subject, "for");
  }

  /// The unified irrefutability check shared by `let`, `fn`
  /// parameters, and `for` patterns: the type-test refutability
  /// check and the `Unknown` constructor/variant check run first
  /// (they catch shapes the exhaustiveness analysis cannot read,
  /// notably `Int(n)` on `Number`, which normalizes to an opaque
  /// pattern), then the exhaustiveness-based check.
  fn check_refutable_full(&mut self, pattern: PatternId, subject: &Type, kind: &str) {
    let subject = self.resolve(subject);
    if self.let_type_test_refutable(pattern, &subject, 0) {
      self.push_refutable_issue(pattern, kind);
      return;
    }
    if matches!(subject.data(), TypeData::Unknown)
      && (self.pattern_has_constructor(pattern, 0) || self.pattern_is_variant(pattern, 0))
    {
      self.push_refutable_issue(pattern, kind);
      return;
    }
    self.check_irrefutable(pattern, &subject, kind);
  }

  /// Whether `pattern` (against `subject`, tracked through the
  /// `Some`/`Ok`/`Err`, struct/variant constructor, record, tuple
  /// and array nestings) contains a shape that can fail at runtime
  /// on this subject: a type test (or number constant, literal or
  /// range on `Unknown`/`Extern`), or a tuple pattern over an
  /// `Array` subject.
  fn let_type_test_refutable(&mut self, pattern: PatternId, subject: &Type, depth: usize) -> bool {
    if depth > 64 {
      return false;
    }
    let subject = self.resolve(subject);
    let Some(pat) = self.body.patterns.get(pattern.index()).cloned() else {
      return false;
    };
    match &pat {
      togi_hir::Pattern::PathVariant { segments, .. } => match self.resolved_patterns.get(&pattern)
      {
        Some(super::ResolvedPattern::TypeTest) => {
          let test = segments.first().map_or_default(String::as_str);
          matches!(subject.data(), TypeData::Unknown | TypeData::Extern)
            || (test == "Int" && matches!(subject.data(), TypeData::Number))
        },
        Some(super::ResolvedPattern::NumberConstant(_)) => {
          matches!(subject.data(), TypeData::Unknown | TypeData::Extern)
        },
        Some(super::ResolvedPattern::Constructor(_)) =>
          self.let_constructor_refutable(pattern, &pat, &subject, depth),
        _ => false,
      },
      togi_hir::Pattern::Record { fields, .. } => fields.iter().any(|field| {
        let field_ty = match self.resolve(&subject).data().clone() {
          TypeData::Record {
            fields: rec_fields, ..
          } => rec_fields
            .iter()
            .find(|(name, _)| name == &field.key)
            .map_or_else(Type::unknown, |(_, ty)| ty.clone()),
          TypeData::Param { .. } => Type::unknown(),
          _ => self.member_result(&subject, &field.key, IssueAt::Pattern(field.pattern)),
        };
        self.let_type_test_refutable(field.pattern, &field_ty, depth + 1)
      }),
      togi_hir::Pattern::Or(alternatives) =>
        !alternatives.is_empty()
          && alternatives
            .iter()
            .all(|alt| self.let_type_test_refutable(*alt, &subject, depth + 1)),
      togi_hir::Pattern::Tuple(elems) => {
        if matches!(subject.data(), TypeData::Array(_)) {
          return true;
        }
        let TypeData::Tuple(elem_tys) = subject.data().clone() else {
          return false;
        };
        elems.iter().enumerate().any(|(index, elem)| {
          let elem_ty = elem_tys.get(index).cloned().unwrap_or_else(Type::unknown);
          self.let_type_test_refutable(*elem, &elem_ty, depth + 1)
        })
      },
      togi_hir::Pattern::Array(elems) => {
        let elem_ty = match subject.data().clone() {
          TypeData::Array(elem) => (*elem).clone(),
          _ => subject.js_array_elem().unwrap_or_else(Type::unknown),
        };
        elems.iter().any(|elem| match elem {
          togi_hir::ArrayPatternElement::Pattern(sub)
          | togi_hir::ArrayPatternElement::Rest(Some(sub)) =>
            self.let_type_test_refutable(*sub, &elem_ty, depth + 1),
          togi_hir::ArrayPatternElement::Rest(None) => false,
        })
      },
      togi_hir::Pattern::Literal(_) | togi_hir::Pattern::Range { .. } => {
        matches!(subject.data(), TypeData::Unknown | TypeData::Extern)
      },
      _ => false,
    }
  }

  /// Whether a constructor pattern (core `Some`/`Ok`/`Err`, or a
  /// struct/variant with declared fields) contains a refutable
  /// sub-pattern on the field's type (see
  /// [`Self::let_type_test_refutable`]).
  fn let_constructor_refutable(
    &mut self,
    pattern: PatternId,
    pat: &togi_hir::Pattern,
    subject: &Type,
    depth: usize,
  ) -> bool {
    let Some(info) = self.effective_pattern_info(pattern) else {
      return false;
    };
    let subject = self.resolve(subject);
    match info.target.kind {
      super::ConstructorKind::Some | super::ConstructorKind::Ok | super::ConstructorKind::Err => {
        let payload = match info.target.kind {
          super::ConstructorKind::Some => subject.option_inner().unwrap_or_else(Type::unknown),
          super::ConstructorKind::Ok => subject
            .result_args()
            .map_or_else(Type::unknown, |(ok, _)| ok),
          _ => subject
            .result_args()
            .map_or_else(Type::unknown, |(_, err)| err),
        };
        let first = match pat {
          togi_hir::Pattern::PathVariant { fields, .. } =>
            fields.first().map(|field| field.pattern),
          _ => None,
        };
        first.is_some_and(|field| self.let_type_test_refutable(field, &payload, depth + 1))
      },
      super::ConstructorKind::Struct | super::ConstructorKind::Variant => {
        let sigs = self.target_field_sigs(&info.target, &subject);
        info.fields.iter().any(|field| {
          let index = field_index_for_key(&info.target.fields, field.key.as_deref());
          let field_ty = index
            .and_then(|index| sigs.get(index))
            .map_or_else(Type::unknown, |sig| sig.ty.clone());
          self.let_type_test_refutable(field.pattern, &field_ty, depth + 1)
        })
      },
      super::ConstructorKind::None => false,
    }
  }

  /// Whether `pattern` is (or contains under tuple/array/or) a
  /// nullary variant identifier pattern (`None`, `Empty`).
  fn pattern_is_variant(&self, pattern: PatternId, depth: usize) -> bool {
    if depth > 64 {
      return false;
    }
    match self.body.patterns.get(pattern.index()) {
      Some(togi_hir::Pattern::Identifier { .. }) => self.effective_pattern_info(pattern).is_some(),
      Some(togi_hir::Pattern::Tuple(subs)) => subs
        .iter()
        .any(|sub| self.pattern_is_variant(*sub, depth + 1)),
      Some(togi_hir::Pattern::Array(elems)) => elems.iter().any(|elem| match elem {
        togi_hir::ArrayPatternElement::Pattern(sub)
        | togi_hir::ArrayPatternElement::Rest(Some(sub)) =>
          self.pattern_is_variant(*sub, depth + 1),
        togi_hir::ArrayPatternElement::Rest(None) => false,
      }),
      Some(togi_hir::Pattern::Or(alts)) => alts
        .iter()
        .any(|alt| self.pattern_is_variant(*alt, depth + 1)),
      _ => false,
    }
  }

  /// Exhaustiveness and unreachable-arm analysis for one `match`
  /// (ticket 03), over the patterns normalized against the subject
  /// type. The analysis is Maranget's usefulness algorithm (as in
  /// rustc's `pattern_analysis`): a pattern vector `q` is *useful*
  /// against a matrix of earlier rows when some value matches `q`
  /// but no row. The match is exhaustive when `_` is not useful
  /// against the unguarded arms; an arm is unreachable when its
  /// pattern is not useful against the earlier unguarded arms (a
  /// guarded arm's pattern counts for reachability, never coverage).
  /// Subjects with no enumerable constructors (`Unknown`, `Extern`,
  /// `String`, `Number`, …) are exhaustive only through a catch-all
  /// arm: the witness `_` is then the missing pattern. `Extern` and
  /// `Unknown` subjects additionally never record the match as
  /// proven exhaustive, so codegen keeps their runtime throw.
  pub(super) fn analyze_match(
    &mut self,
    match_id: ExprId,
    subject_ty: &Type,
    arms: &[togi_hir::MatchArm],
  ) {
    let subject = self.resolve(subject_ty);
    if matches!(subject.data(), TypeData::Never) {
      self.exhaustive_matches.insert(match_id);
      return;
    }
    // #47: an empty match (`match x { }`) covers nothing — the
    // coverage analysis below reports it as non-exhaustive with
    // the `_` witness, instead of passing check and throwing
    // `non-exhaustive match` at runtime. (A `Never` subject was
    // handled above and stays vacuously exhaustive.) A bracceless
    // fragment (`let x = match y`, a syntax error already) has no
    // `{` in its source range: leave it to the syntax diagnostic.
    if arms.is_empty() && !self.match_has_braces(match_id) {
      return;
    }
    let pats: Vec<Pat> = arms
      .iter()
      .map(|arm| self.normalize_pattern(arm.pattern, &subject, 0))
      .collect();
    // G3(b): an `Extern` subject whose arms are all `Option`
    // constructors reads as a nullable value (`T | null` from
    // JavaScript): analyze coverage against the `Option<Extern>`
    // domain so `Some`/`None` cover it instead of demanding a
    // catch-all. The subject stays open below (no proven-exhaustive
    // record), so codegen keeps its runtime shape test/throw.
    let open_subject = matches!(subject.data(), TypeData::Extern | TypeData::Unknown);
    let subject =
      if matches!(subject.data(), TypeData::Extern) && pats.iter().all(pat_is_option_ctor) {
        Type::option(Type::extern_())
      } else {
        subject
      };
    // Unreachable arms (a warning; emission continues).
    let mut prior: Vec<Vec<Pat>> = Vec::new();
    for (arm, pat) in arms.iter().zip(&pats) {
      if self
        .useful(
          &prior,
          std::slice::from_ref(pat),
          std::slice::from_ref(&subject),
          std::slice::from_ref(&0),
          0,
        )
        .is_none()
      {
        self.issues.push(TypeIssue::warning(
          UNREACHABLE_ARM_CODE,
          "unreachable match arm: earlier arms already match this pattern",
          IssueAt::Pattern(arm.pattern),
        ));
      }
      if arm.guard.is_none() {
        prior.push(vec![pat.clone()]);
      }
    }
    // Coverage by the unguarded arms, collecting up to three missing
    // witnesses for the diagnostic.
    let mut rows: Vec<Vec<Pat>> = arms
      .iter()
      .zip(&pats)
      .filter(|(arm, _)| arm.guard.is_none())
      .map(|(_, pat)| vec![pat.clone()])
      .collect();
    let mut witnesses: Vec<String> = Vec::new();
    for _ in 0 .. 3 {
      match self.useful(
        &rows,
        &[Pat::Wildcard],
        std::slice::from_ref(&subject),
        std::slice::from_ref(&0),
        0,
      ) {
        Some(witness) => {
          witnesses.push(print_pat(&witness[0]));
          rows.push(witness);
        },
        None => break,
      }
    }
    if witnesses.is_empty() {
      if !open_subject {
        self.exhaustive_matches.insert(match_id);
      }
    } else {
      let listing = witnesses
        .iter()
        .map(|witness| format!("`{witness}`"))
        .collect::<Vec<_>>()
        .join(", ");
      self.issues.push(TypeIssue::new(
        NON_EXHAUSTIVE_MATCH_CODE,
        format!(
          "non-exhaustive match: missing {listing}; add an arm for each missing pattern, or a `_` catch-all arm"
        ),
        IssueAt::Expr(match_id),
      ));
    }
  }

  /// G3f: the subject refinements a predicate guard establishes
  /// when it has the given polarity: the payload type for `Option`
  /// subjects known present, and which side a checked `Result` is. An `Option<T>` encodes
  /// presence by identity (`Some(v)` is `v`), so under a
  /// present-guard the subject variable itself has type `T`
  /// (ticket g3f). Recognized forms: `x.isSome()`/`x.isNone()`
  /// calls on a plain name, `!` flipping polarity, and `&&`/`||`
  /// composing the polarity that holds on every path through the
  /// guard. (`== None`/`!= None` guards are a syntax habit since
  /// G3d, so no binary form is recognized here.) A `Result` value is
  /// not its payload at runtime, so `isOk()`, `isErr()` and `.ok`
  /// keep its type and only allow reading `value` or `error`
  /// ([`Self::member_problem`]). `Extern` receivers refine
  /// to themselves (identity), which needs no entry. Refinement
  /// is purely type-side: it lives in ordinary scope frames (see
  /// [`Self::push_guard_refinements`]) and never touches
  /// `BindingFacts` snapshots/merges.
  pub(super) fn guard_refinements(&mut self, cond: ExprId, when_true: bool) -> Vec<Refinement> {
    let Some(expr) = self.body.exprs.get(cond.index()).cloned() else {
      return Vec::new();
    };
    match &expr {
      Expr::Unary {
        op: UnaryOp::Not,
        arg,
      } => self.guard_refinements(*arg, !when_true),
      Expr::Binary {
        op: BinaryOp::And,
        left,
        right,
      } if when_true => {
        let mut refs = self.guard_refinements(*left, true);
        refs.extend(self.guard_refinements(*right, true));
        refs
      },
      Expr::Binary {
        op: BinaryOp::Or,
        left,
        right,
      } if !when_true => {
        let mut refs = self.guard_refinements(*left, false);
        refs.extend(self.guard_refinements(*right, false));
        refs
      },
      Expr::Call { callee, args, .. } => {
        if !args.is_empty() {
          return Vec::new();
        }
        let Some(Expr::Member { object, name }) = self.body.exprs.get(callee.index()).cloned()
        else {
          return Vec::new();
        };
        let present_when_true = match name.as_str() {
          "isSome" => true,
          "isNone" => false,
          "isOk" => return self.result_refinement(object, when_true),
          "isErr" => return self.result_refinement(object, !when_true),
          _ => return Vec::new(),
        };
        if when_true != present_when_true {
          return Vec::new();
        }
        self
          .subject_name(object)
          .and_then(|name| self.present_refinement(&name))
          .into_iter()
          .collect()
      },
      Expr::Member { object, name } if name == "ok" => self.result_refinement(*object, when_true),
      _ => Vec::new(),
    }
  }

  /// The refinement of a `Result` checked by a guard. Like
  /// [`Self::present_refinement`], only for an immutable plain name.
  fn result_refinement(&mut self, object: ExprId, ok: bool) -> Vec<Refinement> {
    let Some(name) = self.subject_name(object) else {
      return Vec::new();
    };
    if self.subject_binding_mutable(&name) {
      return Vec::new();
    }
    let is_result = self
      .lookup(&name)
      .is_some_and(|ty| self.resolve(&ty).result_args().is_some());
    if is_result {
      vec![Refinement::Checked(name, ok)]
    } else {
      Vec::new()
    }
  }

  /// The refined entry for a subject known present: its declared
  /// `Option<T>` becomes `T`, for an immutable live binding only
  /// (a `let mut` subject could be reassigned to `None` after the
  /// guard, invalidating the refinement; parameters carry no
  /// recorded binding and cannot be assigned).
  fn present_refinement(&mut self, name: &str) -> Option<Refinement> {
    if self.subject_binding_mutable(name) {
      return None;
    }
    let declared = self.lookup(name)?;
    let inner = self.resolve(&declared).option_inner()?;
    Some(Refinement::Present(name.to_owned(), inner))
  }

  /// Whether `name`'s live recorded binding is `mut`.
  fn subject_binding_mutable(&self, name: &str) -> bool {
    let Some(index) = self.live_binding_index(name) else {
      return false;
    };
    matches!(
      self.body.patterns.get(self.bindings[index].2.index()),
      Some(
        togi_hir::Pattern::Bind { mutable: true, .. }
          | togi_hir::Pattern::Identifier { mutable: true, .. }
      )
    )
  }

  /// The plain variable name an expression denotes, when it is
  /// one (a one-segment path counts; member chains do not).
  fn subject_name(&self, id: ExprId) -> Option<String> {
    match self.body.exprs.get(id.index()) {
      Some(Expr::Name(name)) => Some(name.clone()),
      Some(Expr::Path(segments)) if segments.len() == 1 => segments.first().cloned(),
      _ => None,
    }
  }

  /// Pushes a scope frame carrying `refs`, shadowing the declared
  /// subject types until [`Self::pop_guard_refinements`]. The
  /// refinements ride ordinary scopes, so inner `let`s shadow
  /// them naturally and popping restores the declared types.
  pub(super) fn push_guard_refinements(&mut self, refs: &[Refinement]) {
    self.push_tracked_scope();
    self.insert_refinements(refs);
  }

  /// Pops the frame [`Self::push_guard_refinements`] pushed.
  pub(super) fn pop_guard_refinements(&mut self) {
    self.pop_tracked_scope();
  }

  /// Applies `refs` to the innermost live scope frame, for the
  /// early-exit shape (`if x.isNone() { return }`): the frame
  /// dies with its enclosing block, so the refinement lasts
  /// exactly to the end of that block.
  pub(super) fn apply_post_exit_refinements(&mut self, refs: &[Refinement]) {
    self.insert_refinements(refs);
  }

  fn insert_refinements(&mut self, refs: &[Refinement]) {
    if let Some(scope) = self.scopes.last_mut() {
      for refinement in refs {
        match refinement {
          Refinement::Present(name, ty) => scope.set_present(name.clone(), ty.clone()),
          Refinement::Checked(name, ok) => scope.set_known_result(name.clone(), *ok),
        }
      }
    }
  }

  /// Whether `pattern` contains a constructor (variant/struct
  /// `PathVariant` or record) sub-pattern (#47 for-loop check): the
  /// refutable shapes whose mismatch binds garbage, as opposed to
  /// array/tuple destructuring.
  pub(super) fn pattern_has_constructor(&self, pattern: PatternId, depth: usize) -> bool {
    if depth > 64 {
      return false;
    }
    match self.body.patterns.get(pattern.index()) {
      Some(togi_hir::Pattern::PathVariant { .. } | togi_hir::Pattern::Record { .. }) => true,
      Some(togi_hir::Pattern::Tuple(subs)) => subs
        .iter()
        .any(|sub| self.pattern_has_constructor(*sub, depth + 1)),
      Some(togi_hir::Pattern::Array(elems)) => elems.iter().any(|elem| match elem {
        togi_hir::ArrayPatternElement::Pattern(sub)
        | togi_hir::ArrayPatternElement::Rest(Some(sub)) =>
          self.pattern_has_constructor(*sub, depth + 1),
        togi_hir::ArrayPatternElement::Rest(None) => false,
      }),
      Some(togi_hir::Pattern::Or(alts)) => alts
        .iter()
        .any(|alt| self.pattern_has_constructor(*alt, depth + 1)),
      Some(togi_hir::Pattern::Range { start, end, .. }) =>
        self.pattern_has_constructor(*start, depth + 1)
          || self.pattern_has_constructor(*end, depth + 1),
      _ => false,
    }
  }

  /// Whether the `match` expression at `match_id` was written with
  /// braces (`match x { }`) as opposed to a bracceless fragment a
  /// syntax error already covers (`let x = match y`).
  fn match_has_braces(&self, match_id: ExprId) -> bool {
    let with = togi_hir::function_body_with_source_map(self.db, self.file, self.item_id);
    let Some(range) = with.source_map.expr_ranges.get(match_id.index()) else {
      return false;
    };
    let text = self.file.text(self.db);
    let start = u32::from(range.start()) as usize;
    let end = u32::from(range.end()) as usize;
    text
      .get(start .. end)
      .is_some_and(|slice| slice.contains('{'))
  }

  /// The constructor information `target`'s fields carry in this
  /// pattern's context: declared fields with types instantiated by
  /// the subject's nominal arguments (or `Extern` when the subject
  /// names no such declaration).
  pub(super) fn target_field_sigs(
    &mut self,
    target: &ConstructorTarget,
    subject: &Type,
  ) -> Vec<FieldSig> {
    let expected_args: Vec<Type> = match self.resolve(subject).data() {
      TypeData::Nominal { args, .. } => args.clone(),
      _ => Vec::new(),
    };
    let variant = (target.kind == ConstructorKind::Variant).then_some(target.name.as_str());
    match self.constructor_origin(target, &[]) {
      Some(origin) => self.constructor_fields(origin, variant, &expected_args).0,
      // A bare package's `@togi` tag carries the field types
      // without a source origin (see `bare_pkg_ctor_fields`).
      None => match self.bare_pkg_ctor_fields(target, &[], &expected_args) {
        Some((_, fields, _)) => fields,
        None => target
          .fields
          .iter()
          .map(|name| FieldSig {
            name: name.clone(),
            ty: Type::extern_(),
          })
          .collect(),
      },
    }
  }
}

/// Whether a normalized pattern is an `Option` constructor (`Some`
/// or `None`), possibly under an or-pattern (G3(b)).
fn pat_is_option_ctor(pat: &Pat) -> bool {
  match pat {
    Pat::Ctor(ctor) => {
      matches!(&ctor.id, super::CtorId::Core(name) if name == "Some" || name == "None")
    },
    Pat::Or(alternatives) => alternatives.iter().all(pat_is_option_ctor),
    _ => false,
  }
}
