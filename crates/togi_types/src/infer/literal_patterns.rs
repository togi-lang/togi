use super::{
  Checker,
  CtorId,
  CtorPat,
  INT_EXPECTED_CODE,
  IssueAt,
  LitKey,
  Pat,
  Pattern,
  PatternId,
  ResolvedPattern,
  Type,
  TypeData,
  TypeIssue,
  VariantPatternInfo,
  lit_key_from_type_text,
  lit_key_number,
  parse_int_literal,
  postfix::exceeds_safe_integer_literal,
};

impl Checker<'_> {
  /// A literal pattern against its subject type.
  pub(super) fn normalize_literal(literal: &togi_hir::LiteralPattern, subject: &Type) -> Pat {
    use togi_hir::LiteralPattern;
    match literal {
      LiteralPattern::Bool(value) => match subject.data() {
        TypeData::Bool => Pat::Ctor(CtorPat {
          id: CtorId::Bool(*value),
          args: Vec::new(),
          arg_names: Vec::new(),
          arg_types: Vec::new(),
        }),
        TypeData::Literal(text) => Pat::Lit(lit_key_from_type_text(text)),
        TypeData::Union(_) => Pat::Lit(LitKey::Bool(*value)),
        _ => Pat::Opaque,
      },
      LiteralPattern::String(value) => match subject.data() {
        TypeData::Str | TypeData::Literal(_) | TypeData::Union(_) =>
          Pat::Lit(LitKey::Str(value.clone())),
        _ => Pat::Opaque,
      },
      LiteralPattern::Number(text) => match subject.data() {
        TypeData::Number
        | TypeData::Int
        | TypeData::BigInt
        | TypeData::Literal(_)
        | TypeData::Union(_) => Pat::Lit(lit_key_number(text)),
        _ => Pat::Opaque,
      },
    }
  }

  /// A range pattern: small integer ranges expand to their literal
  /// patterns (so `3..=5` after a `4` arm is still useful); anything
  /// else becomes one opaque literal constructor.
  pub(super) fn normalize_range(
    &self,
    start: PatternId,
    end: PatternId,
    inclusive: bool,
    subject: &Type,
    _depth: usize,
  ) -> Pat {
    let numeric_subject = matches!(
      subject.data(),
      TypeData::Number | TypeData::Int | TypeData::BigInt
    );
    if !numeric_subject {
      return Pat::Opaque;
    }
    let endpoint = |id: PatternId| match self.body.patterns.get(id.index()) {
      Some(Pattern::Literal(togi_hir::LiteralPattern::Number(text))) => parse_int_literal(text),
      _ => None,
    };
    let (Some(lo), Some(hi)) = (endpoint(start), endpoint(end)) else {
      return Pat::Lit(LitKey::Range(format!(
        "{}..{}{}",
        self.pattern_text(start),
        if inclusive { "=" } else { "" },
        self.pattern_text(end)
      )));
    };
    let last = if inclusive { hi } else { hi.saturating_sub(1) };
    if last < lo {
      return Pat::Or(Vec::new());
    }
    let span = last.saturating_sub(lo);
    if span > 1024 {
      return Pat::Lit(LitKey::Range(format!("{lo}..={last}")));
    }
    Pat::Or(
      (lo ..= last)
        .map(|value| Pat::Lit(LitKey::Int(value)))
        .collect(),
    )
  }

  pub(super) fn pattern_text(&self, id: PatternId) -> String {
    match self.body.patterns.get(id.index()) {
      Some(Pattern::Literal(togi_hir::LiteralPattern::Number(text))) => text.clone(),
      _ => "_".to_owned(),
    }
  }

  /// A type-test pattern (`String(s)`): against a subject of the
  /// tested category it matches everything (its sub-pattern decides);
  /// against a disjoint concrete subject it matches nothing; against
  /// an opaque subject (`Unknown` decoding, ADR-0004) it is a
  /// specific test that covers nothing enumerable.
  pub(super) fn normalize_type_test(
    &mut self,
    segments: &[String],
    fields: &[togi_hir::PathVariantField],
    subject: &Type,
    depth: usize,
  ) -> Pat {
    let test = segments.first().map_or_default(String::as_str);
    let matches_category = matches!(
      (test, subject.data()),
      ("String", TypeData::Str)
        | ("Number", TypeData::Number | TypeData::Int)
        | ("Int", TypeData::Int)
        | ("BigInt", TypeData::BigInt)
        | ("Bool", TypeData::Bool)
        | ("Array", TypeData::Array(_))
        | ("Map", TypeData::Map(..))
        | ("Set", TypeData::Set(_))
    );
    let opaque_subject = matches!(
      subject.data(),
      TypeData::Unknown
        | TypeData::Extern
        | TypeData::Var(_)
        | TypeData::Param { .. }
        | TypeData::Never
    );
    if !matches_category {
      // `Int(n)` on a `Number` subject is a specific runtime test
      // (some numbers are integers), not a disjoint one: it covers
      // nothing enumerable, like a type test on an opaque subject.
      let int_on_number = test == "Int" && matches!(subject.data(), TypeData::Number);
      return if opaque_subject || int_on_number {
        Pat::Opaque
      } else {
        Pat::Never
      };
    }
    fields.first().map_or(Pat::Wildcard, |field| {
      self.normalize_pattern(field.pattern, subject, depth + 1)
    })
  }

  /// R1-1: an integer pattern literal beyond the safe range
  /// against an `Int` subject (`match x { 9007199254740993 => … }`)
  /// is an `Int`-expected error; JavaScript would round it and the
  /// arm could never match as written. Nested patterns are walked
  /// with an unknown subject, so only the subject-typed levels
  /// (the arm pattern itself and its range endpoints / or-branches)
  /// are checked.
  pub(super) fn check_int_pattern_literal(&mut self, id: PatternId, _subject: &Type) {
    self.check_int_pattern_literal_inner(id, 0);
  }

  fn check_int_pattern_literal_inner(&mut self, id: PatternId, depth: usize) {
    if depth > 256 {
      return;
    }
    let Some(pattern) = self.body.patterns.get(id.index()).cloned() else {
      return;
    };
    match &pattern {
      Pattern::Literal(togi_hir::LiteralPattern::Number(text)) => {
        if exceeds_safe_integer_literal(text) {
          let already = self.issues.iter().any(|issue| {
            issue.code == INT_EXPECTED_CODE && matches!(issue.at, IssueAt::Pattern(at) if at == id)
          });
          if !already {
            self.issues.push(TypeIssue::new(
              INT_EXPECTED_CODE,
              format!(
                "integer literal `{text}` exceeds the safe integer range (Number.MAX_SAFE_INTEGER = 9007199254740991)"
              ),
              IssueAt::Pattern(id),
            ));
          }
        }
      },
      Pattern::Range { start, end, .. } => {
        self.check_int_pattern_literal_inner(*start, depth + 1);
        self.check_int_pattern_literal_inner(*end, depth + 1);
      },
      Pattern::Or(alts) | Pattern::Tuple(alts) =>
        for alt in alts {
          self.check_int_pattern_literal_inner(*alt, depth + 1);
        },
      Pattern::Array(elems) =>
        for elem in elems {
          match elem {
            togi_hir::ArrayPatternElement::Pattern(sub)
            | togi_hir::ArrayPatternElement::Rest(Some(sub)) => {
              self.check_int_pattern_literal_inner(*sub, depth + 1);
            },
            togi_hir::ArrayPatternElement::Rest(None) => {},
          }
        },
      Pattern::Record { fields, .. } =>
        for field in fields {
          self.check_int_pattern_literal_inner(field.pattern, depth + 1);
        },
      Pattern::PathVariant { fields, .. } =>
        for field in fields {
          self.check_int_pattern_literal_inner(field.pattern, depth + 1);
        },
      _ => {},
    }
  }

  /// The pattern information inference resolved for `id`: its final
  /// choice when one was recorded, else resolution's classification.
  pub(super) fn effective_pattern_info(&self, id: PatternId) -> Option<VariantPatternInfo> {
    if let Some(info) = self.pattern_choices.get(&id) {
      return Some(info.clone());
    }
    match self.resolved_patterns.get(&id) {
      Some(ResolvedPattern::Constructor(info)) => Some(info.clone()),
      _ => None,
    }
  }
}
