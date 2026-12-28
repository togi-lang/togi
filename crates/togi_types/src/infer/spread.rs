use super::{
  Checker,
  Expr,
  ExprId,
  IssueAt,
  NO_FIELD_CODE,
  RecordField,
  RowTail,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
};

/// Where a record literal or struct update gets fields, in written
/// order.
pub(super) enum FieldSource {
  /// A written field, checked where it is written.
  Field(String),
  /// `...value`, with the value's type.
  Spread(ExprId, Type),
}

/// What a missing field is reported against.
pub(super) enum SpreadOwner {
  /// A record literal, with the type expected of it.
  Record(Type),
  /// A struct construction, by constructor name.
  Struct(String),
}

/// The fields a literal with a spread must provide.
pub(super) struct SpreadCheck {
  pub(super) at: ExprId,
  pub(super) sources: Vec<FieldSource>,
  pub(super) expected: Vec<(String, Type)>,
  pub(super) owner: SpreadOwner,
}

/// What a spread value is known to provide.
pub(super) enum SpreadShape {
  /// Exactly these fields.
  Fields(Vec<(String, Type)>),
  /// Any field: a JavaScript value, or a value already reported.
  Any,
  /// Not known until inference solves the value's type.
  Unsolved,
  /// The value has no fields to copy.
  Invalid,
}

impl Checker<'_> {
  /// The type a spread in an array literal gives its elements, checked
  /// against `expected` when the literal's element type is known.
  pub(super) fn infer_array_spread(&mut self, value: ExprId, expected: Option<&Type>) -> Type {
    let expected_array = expected
      .filter(|_| self.is_array_literal(value, 0))
      .map(|elem| Type::array(elem.clone()));
    let spread = self.infer(value, expected_array.as_ref());
    let elem = self.iter_elem_type_at(&spread, Some(value));
    self.check_solved(super::DeferredCheck::ArraySpread {
      at: value,
      spread,
      elem: expected.cloned(),
    });
    elem
  }

  /// Whether `id` can only produce an array written at this place, so
  /// it can be checked against the surrounding element type.
  fn is_array_literal(&self, id: ExprId, depth: usize) -> bool {
    if depth > 64 {
      return false;
    }
    match self.body.exprs.get(id.index()) {
      Some(Expr::Array(_)) => true,
      Some(Expr::Block {
        tail: Some(tail), ..
      }) => self.is_array_literal(*tail, depth + 1),
      Some(Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
      }) =>
        self.is_array_literal(*then_branch, depth + 1)
          && self.is_array_literal(*else_branch, depth + 1),
      Some(Expr::Match { arms, .. }) =>
        !arms.is_empty()
          && arms
            .iter()
            .all(|arm| self.is_array_literal(arm.body, depth + 1)),
      _ => false,
    }
  }

  /// See [`super::DeferredCheck::ArraySpread`].
  pub(super) fn check_array_spread(
    &mut self,
    at: ExprId,
    spread: &Type,
    expected: Option<&Type>,
  ) -> bool {
    let spread = self.resolve(spread);
    // A union spreads only when every member does: check each member
    // against the same element type, once all of them are solved.
    if let TypeData::Union(members) = spread.data() {
      let members = members.clone();
      if members
        .iter()
        .any(|member| matches!(self.resolve(member).data(), TypeData::Var(_)))
      {
        return false;
      }
      let mut solved = true;
      for member in &members {
        let member_solved = self.check_array_spread(at, member, expected);
        solved = solved && member_solved;
      }
      return solved;
    }
    let elems = match spread.data() {
      TypeData::Var(_) => return false,
      // An `Unknown` was reported where its elements were read.
      TypeData::Extern | TypeData::Unknown | TypeData::Never => return true,
      TypeData::Tuple(elems) => elems.clone(),
      TypeData::Array(_)
      | TypeData::Set(_)
      | TypeData::Map(..)
      | TypeData::Str
      | TypeData::Literal(_) => vec![self.iter_elem_type(&spread)],
      _ if spread.is_js_array() || spread.is_js_map() => vec![self.iter_elem_type(&spread)],
      _ => {
        let found = self.prune(&spread).print_abbreviated();
        let hint = if spread.option_inner().is_some() {
          "; write `.unwrapOr([])` to spread nothing when it is absent"
        } else {
          ""
        };
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!("expected an iterable value to spread into an array, found {found}{hint}"),
          IssueAt::Expr(at),
        ));
        return true;
      },
    };
    if let Some(expected) = expected
      && !elems.iter().all(|elem| self.assignable(expected, elem))
    {
      let expected = Type::array(expected.clone());
      self.mismatch(IssueAt::Expr(at), &expected, &spread);
    }
    true
  }

  /// Infers `...value` in a record literal or struct update whose
  /// fields have the types `expected`, without the fields written after
  /// the spread. A record literal written in the
  /// spread is checked against those types like the outer fields.
  pub(super) fn infer_field_spread(&mut self, value: ExprId, expected: &[(String, Type)]) -> Type {
    if let Some(Expr::Record { fields }) = self.body.exprs.get(value.index()) {
      let written: Option<Vec<(String, Type)>> = fields
        .iter()
        .map(|field| match field {
          RecordField::Field { key, .. } => expected.iter().find(|(name, _)| name == key).cloned(),
          RecordField::Spread(_) => None,
        })
        .collect();
      if let Some(written) = written {
        let ty = Type::record(written);
        let _ = self.infer(value, Some(&ty));
        return ty;
      }
    }
    let ty = self.infer(value, None);
    self.report_invalid_spread(value, &ty);
    // A value whose type is still a variable here may yet solve to
    // something with no fields to copy: check again at the body's
    // end (the record/struct spread check does the same for its
    // fields, without repeating this report).
    self.check_solved(super::DeferredCheck::InvalidSpread {
      at: value,
      spread: ty.clone(),
    });
    ty
  }

  /// Reports a spread of a value that has no fields to copy, once
  /// per spread expression.
  pub(super) fn report_invalid_spread(&mut self, at: ExprId, ty: &Type) {
    if !matches!(self.spread_shape(ty), SpreadShape::Invalid)
      || !self.invalid_spreads_reported.insert(at)
    {
      return;
    }
    let found = self.prune(ty);
    let message = if found.is_unknown() {
      "cannot spread `Unknown`; decode it first".to_owned()
    } else {
      format!(
        "expected a record or struct to spread, found {}",
        found.print_abbreviated()
      )
    };
    self.issues.push(TypeIssue::new(
      TYPE_MISMATCH_CODE,
      message,
      IssueAt::Expr(at),
    ));
  }

  /// What a value of type `ty` provides when it is spread.
  pub(super) fn spread_shape(&mut self, ty: &Type) -> SpreadShape {
    let ty = self.resolve(ty);
    match ty.data() {
      TypeData::Var(_)
      | TypeData::Record {
        tail: RowTail::Var(_),
        ..
      } => SpreadShape::Unsolved,
      TypeData::Extern | TypeData::Never => SpreadShape::Any,
      TypeData::Record { fields, .. } => SpreadShape::Fields(fields.clone()),
      // The fields of a generic value or an enum value are not known.
      TypeData::Param { .. } | TypeData::Union(_) => SpreadShape::Fields(Vec::new()),
      TypeData::Nominal { decl, .. } if decl.module != "core" => {
        let fields = self
          .nominal_as_record(&ty)
          .and_then(|record| match record.data() {
            TypeData::Record { fields, .. } => Some(fields.clone()),
            _ => None,
          });
        SpreadShape::Fields(fields.unwrap_or_default())
      },
      _ => SpreadShape::Invalid,
    }
  }

  /// Checks that every expected field is provided with a fitting type:
  /// the last source that has a field decides it. `false` when a spread
  /// is not solved yet.
  pub(super) fn check_spread_fields(&mut self, check: &SpreadCheck) -> bool {
    let mut shapes = Vec::new();
    for source in &check.sources {
      if let FieldSource::Spread(at, ty) = source {
        let shape = self.spread_shape(ty);
        if matches!(shape, SpreadShape::Unsolved) {
          return false;
        }
        if matches!(shape, SpreadShape::Invalid) {
          // Solved, at last, to a value with no fields to copy
          // (reported once per spread, here or where it was read).
          self.report_invalid_spread(*at, ty);
        }
        shapes.push(shape);
      }
    }
    let mut missing = Vec::new();
    for (name, expected) in &check.expected {
      let mut provided = false;
      let mut later_shapes = shapes.iter().rev();
      for source in check.sources.iter().rev() {
        let (at, shape) = match source {
          FieldSource::Field(field) if field == name => {
            provided = true;
            break;
          },
          FieldSource::Field(_) => continue,
          FieldSource::Spread(at, _) => (*at, later_shapes.next()),
        };
        let Some(SpreadShape::Fields(fields)) = shape else {
          provided = true;
          break;
        };
        if let Some((_, found)) = fields.iter().find(|(field, _)| field == name) {
          provided = true;
          if !self.assignable(expected, found) {
            let expected = self.prune(expected).print_abbreviated();
            let found = self.prune(found).print_abbreviated();
            self.issues.push(TypeIssue::new(
              TYPE_MISMATCH_CODE,
              format!("expected {expected}, found {found} (field `{name}` of the spread value)"),
              IssueAt::Expr(at),
            ));
          }
          break;
        }
      }
      if !provided {
        missing.push(format!("`{name}`"));
      }
    }
    if !missing.is_empty() {
      let plural = if missing.len() == 1 {
        "field"
      } else {
        "fields"
      };
      let listing = missing.join(", ");
      let message = match &check.owner {
        SpreadOwner::Record(expected) => format!(
          "record literal is missing {plural} {listing} (expected by `{}`); the spread does not provide {}",
          self.prune(expected).print_abbreviated(),
          if missing.len() == 1 { "it" } else { "them" },
        ),
        SpreadOwner::Struct(name) => format!(
          "`{name}` is missing {plural} {listing}, which the spread does not provide; write {} after the spread",
          if missing.len() == 1 { "it" } else { "them" },
        ),
      };
      self.issues.push(TypeIssue::new(
        NO_FIELD_CODE,
        message,
        IssueAt::Expr(check.at),
      ));
    }
    true
  }
}
