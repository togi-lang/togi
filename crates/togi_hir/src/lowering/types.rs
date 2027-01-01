use super::{
  AnyTogiEffectTerm,
  AnyTogiPattern,
  AnyTogiType,
  AstNode,
  BuiltinBound,
  Diagnostic,
  EffectTermHir,
  Param,
  TextRange,
  TogiFieldList,
  TogiParameter,
  TogiParameters,
  TogiTypeParameters,
  Type,
  TypeField,
  TypeId,
  name_range,
  name_text,
};

/// A `fn` signature lowered into an arena: plain data plus the parallel
/// name ranges for the source map.
#[derive(Default)]
pub(super) struct Signature {
  pub(super) params: Vec<Param>,
  pub(super) param_ranges: Vec<TextRange>,
  pub(super) generic_params: Vec<String>,
  pub(super) generic_bounds: Vec<Vec<BuiltinBound>>,
  pub(super) generic_ranges: Vec<TextRange>,
  pub(super) return_type: Option<TypeId>,
  pub(super) effects: Option<Vec<EffectTermHir>>,
}

/// Lowers the parameter/return/generic parts of a signature into `types`.
/// Shared by the item tree (which reports type diagnostics) and bodies
/// (which re-lower quietly; see `BodyBuilder::lower_fn_signature`).
pub(super) fn lower_signature_parts(
  parameters: Option<TogiParameters>,
  return_type: Option<togi_syntax::TogiReturnType>,
  effects: Option<togi_syntax::TogiEffectRow>,
  type_parameters: Option<TogiTypeParameters>,
  types: &mut TypeBuilder,
) -> Signature {
  let (params, param_ranges) = parameters.map_or_else(
    || (Vec::new(), Vec::new()),
    |parameters| lower_params(&parameters, types),
  );
  let return_type = return_type
    .and_then(|ret| ret.ty().ok())
    .map(|ty| types.lower_type(&ty));
  let effects = effects
    .and_then(|row| row.effects().ok())
    .map(|term| lower_effect_terms(&term, types));
  let (generic_params, generic_bounds, generic_ranges) =
    lower_generic_params(type_parameters, &mut types.diagnostics);
  Signature {
    params,
    param_ranges,
    generic_params,
    generic_bounds,
    generic_ranges,
    return_type,
    effects,
  }
}

/// Lowers an effect sum (`Async + State<String> + e`) into flat terms.
pub(super) fn lower_effect_terms(
  term: &AnyTogiEffectTerm,
  types: &mut TypeBuilder,
) -> Vec<EffectTermHir> {
  match term {
    AnyTogiEffectTerm::TogiEffect(effect) => {
      let name = effect
        .name()
        .ok()
        .map_or_else(String::new, |name| name_text(&name));
      let mut args = Vec::new();
      if let Some(arguments) = effect.type_arguments() {
        // Manual scan (see `lower_effect_header`): no panicking slot.
        for child in arguments.syntax().children() {
          if child.kind() != togi_syntax::TogiSyntaxKind::TOGI_TYPE_ARGUMENT_LIST {
            continue;
          }
          for arg_node in child.children() {
            if let Some(argument) = AnyTogiType::cast(arg_node) {
              args.push(types.lower_type(&argument));
            }
          }
        }
      }
      vec![EffectTermHir { name, args }]
    },
    AnyTogiEffectTerm::TogiEffectSum(sum) => {
      let mut terms = Vec::new();
      if let Ok(left) = sum.left() {
        terms.extend(lower_effect_terms(&left, types));
      }
      if let Ok(right) = sum.right() {
        terms.extend(lower_effect_terms(&right, types));
      }
      terms
    },
  }
}

/// The parameter nodes of a parameter list, bogus ones dropped (they
/// already carry a Param placeholder from `lower_params`).
pub(super) fn syntax_parameters(parameters: Option<TogiParameters>) -> Vec<TogiParameter> {
  parameters.map_or_else(Vec::new, |parameters| {
    let list = parameters.items();
    (&list).into_iter().flatten().collect()
  })
}

pub(super) fn lower_params(
  parameters: &TogiParameters,
  types: &mut TypeBuilder,
) -> (Vec<Param>, Vec<TextRange>) {
  let list = parameters.items();
  let mut params = Vec::new();
  let mut ranges = Vec::new();
  for (index, parameter) in (&list).into_iter().enumerate() {
    if let Ok(parameter) = parameter {
      let (param, range) = lower_parameter(&parameter, types, index);
      ranges.push(range);
      params.push(param);
    } else {
      ranges.push(parameters.range());
      params.push(Param {
        name: "_".to_owned(),
        mutable: false,
        ty: None,
        pattern: None,
        pattern_text: None,
      });
    }
  }
  (params, ranges)
}

/// One parameter: its name (or a fresh placeholder for a pattern
/// parameter), its range, and its lowered type annotation when it has
/// one. A plain binding identifier (`x`, `mut x`, `self`) keeps its
/// name; anything else (tuple/record/array/variant patterns, literals,
/// `_`, a bare `PascalCase` name that resolution may classify as a
/// variant) becomes `$param<index>` with the written pattern text kept
/// for diagnostics — the body lowering destructures it with a
/// synthetic `let` (see `BodyBuilder::param_pattern_lets`).
pub(super) fn lower_parameter(
  parameter: &TogiParameter,
  types: &mut TypeBuilder,
  index: usize,
) -> (Param, TextRange) {
  let ty = parameter
    .type_annotation()
    .and_then(|annotation| annotation.ty().ok())
    .map(|ty| types.lower_type(&ty));
  let plain: Option<(String, bool, TextRange)> = match parameter.pattern().ok() {
    Some(AnyTogiPattern::TogiWildcardPattern(_)) =>
      Some(("_".to_owned(), false, parameter.range())),
    Some(AnyTogiPattern::TogiIdentifierPattern(identifier)) => {
      let name = identifier
        .name()
        .ok()
        .map_or_else(String::new, |name| name_text(&name));
      let mutable = identifier.mut_token().is_some();
      // `self`, `mut x` and a lowercase name always bind; a bare
      // PascalCase name may be a nullary variant, so it stays a pattern.
      let binds = name == "self"
        || mutable
        || name
          .chars()
          .next()
          .is_some_and(|c| c.is_lowercase() || c == '_');
      binds.then(|| {
        let range = identifier
          .name()
          .ok()
          .map_or_else(|| parameter.range(), |name| name_range(&name));
        (name, mutable, range)
      })
    },
    _ => None,
  };
  if let Some((name, mutable, range)) = plain {
    (
      Param {
        name,
        mutable,
        ty,
        pattern: None,
        pattern_text: None,
      },
      range,
    )
  } else {
    let pattern_text = parameter.pattern().ok().map(|pattern| {
      let text = pattern.syntax().text_trimmed().to_string();
      text.split_whitespace().collect::<Vec<_>>().join(" ")
    });
    (
      Param {
        name: format!("$param{index}"),
        mutable: false,
        ty,
        pattern: None,
        pattern_text,
      },
      parameter
        .pattern()
        .map_or_else(|_| parameter.range(), |pattern| pattern.range()),
    )
  }
}

pub(super) fn lower_generic_params(
  type_parameters: Option<TogiTypeParameters>,
  diagnostics: &mut Vec<Diagnostic>,
) -> (Vec<String>, Vec<Vec<BuiltinBound>>, Vec<TextRange>) {
  let Some(type_parameters) = type_parameters else {
    return (Vec::new(), Vec::new(), Vec::new());
  };
  let list = type_parameters.parameters();
  let mut names = Vec::new();
  let mut bounds = Vec::new();
  let mut ranges = Vec::new();
  for parameter in &list {
    let Ok(parameter) = parameter else {
      continue;
    };
    let Ok(name) = parameter.name() else {
      continue;
    };
    ranges.push(name_range(&name));
    names.push(name_text(&name));
    bounds.push(lower_generic_bounds(&parameter, diagnostics));
  }
  (names, bounds, ranges)
}

/// The bounds of one generic parameter (`Eq + Ord`, in source order).
/// An unknown bound name is a `togi/unknown-bound` diagnostic at the
/// name and contributes no bound; known bounds around it still lower.
pub(super) fn lower_generic_bounds(
  parameter: &togi_syntax::TogiGenericParameter,
  diagnostics: &mut Vec<Diagnostic>,
) -> Vec<BuiltinBound> {
  let Some(bounds) = parameter.bounds() else {
    return Vec::new();
  };
  let list = bounds.bounds();
  let mut lowered = Vec::new();
  for bound in &list {
    let Ok(bound) = bound else {
      continue;
    };
    let text = name_text(&bound);
    match BuiltinBound::from_name(&text) {
      Some(bound) =>
        if !lowered.contains(&bound) {
          lowered.push(bound);
        },
      None => diagnostics.push(
        Diagnostic::new(
          "togi/unknown-bound",
          format!("unknown bound `{text}`: expected Eq, Ord, Hash or Inspect"),
          name_range(&bound),
        )
        .with_hint("write `Eq`, `Ord`, `Hash` or `Inspect`"),
      ),
    }
  }
  lowered
}

/// Whether a `( … )` / `{ … }` run opens with a brace: named-field
/// construction and patterns use braces, a single unnamed field
/// parentheses (ADR-0021).
pub(super) fn brace_delimited(first_token_kind: Option<togi_syntax::TogiSyntaxKind>) -> bool {
  first_token_kind == Some(togi_syntax::TogiSyntaxKind::L_CURLY)
}

pub(super) fn lower_opt_fields(
  fields: Option<togi_syntax::TogiStructFields>,
  types: &mut TypeBuilder,
) -> (Vec<TypeField>, Vec<TextRange>) {
  fields.map_or_else(
    || (Vec::new(), Vec::new()),
    |fields| lower_fields(&fields.fields(), types),
  )
}

pub(super) fn lower_fields(
  list: &TogiFieldList,
  types: &mut TypeBuilder,
) -> (Vec<TypeField>, Vec<TextRange>) {
  let mut fields = Vec::new();
  let mut ranges = Vec::new();
  for field in list {
    let Ok(field) = field else {
      continue;
    };
    let ty = match field.ty() {
      Ok(ty) => types.lower_type(&ty),
      Err(_) => types.push_unsupported("bogus types".to_owned(), field.range()),
    };
    ranges.push(
      field
        .name()
        .map_or_else(|| field.range(), |name| name_range(&name)),
    );
    fields.push(TypeField {
      name: field.name().map(|name| name_text(&name)),
      ty,
    });
  }
  (fields, ranges)
}

/// Accumulates one type arena plus its parallel ranges and diagnostics.
#[derive(Default)]
pub(super) struct TypeBuilder {
  pub(super) types: Vec<Type>,
  pub(super) ranges: Vec<TextRange>,
  pub(super) diagnostics: Vec<Diagnostic>,
}

impl TypeBuilder {
  pub(super) fn push(&mut self, ty: Type, range: TextRange) -> TypeId {
    let id = TypeId(u32::try_from(self.types.len()).unwrap_or(u32::MAX));
    self.types.push(ty);
    self.ranges.push(range);
    id
  }

  pub(super) fn push_unsupported(&mut self, message: String, range: TextRange) -> TypeId {
    self.push(Type::Unsupported { message }, range)
  }

  pub(super) fn lower_type(&mut self, ty: &AnyTogiType) -> TypeId {
    let range = ty.range();
    match ty {
      AnyTogiType::TogiReferenceType(reference) => {
        let mut names = Vec::new();
        let mut first_range = None;
        let list = reference.names();
        for segment in &list {
          let Ok(name) = segment else {
            continue;
          };
          if first_range.is_none() {
            first_range = Some(name_range(&name));
          }
          names.push(name_text(&name));
        }
        let mut args = Vec::new();
        if let Some(arguments) = reference.type_arguments() {
          let list = arguments.items();
          for argument in (&list).into_iter().flatten() {
            args.push(self.lower_type(&argument));
          }
        }
        self.push(
          Type::Reference { names, args },
          first_range.unwrap_or(range),
        )
      },
      AnyTogiType::TogiTupleType(tuple) => {
        let mut elements = Vec::new();
        let list = tuple.elements();
        for element in (&list).into_iter().flatten() {
          elements.push(self.lower_type(&element));
        }
        self.push(Type::Tuple(elements), range)
      },
      AnyTogiType::TogiRecordType(record) => {
        let (fields, _) = lower_fields(&record.fields(), self);
        self.push(Type::Record(fields), range)
      },
      AnyTogiType::TogiLiteralType(literal) => {
        let text = literal
          .value()
          .ok()
          .map_or_else(String::new, |token| token.text_trimmed().to_owned());
        self.push(Type::Literal(text), range)
      },
      AnyTogiType::TogiParenthesizedType(parenthesized) => match parenthesized.ty() {
        Ok(inner) => self.lower_type(&inner),
        Err(_) => self.push_unsupported("bogus types".to_owned(), range),
      },
      AnyTogiType::TogiFunctionType(function) => {
        let mut params = Vec::new();
        if let Ok(parameters) = function.parameters() {
          let list = parameters.items();
          for parameter in (&list).into_iter().flatten() {
            params.push(self.lower_type(&parameter));
          }
        }
        let ret = function
          .return_type()
          .and_then(|ret| ret.ty().ok())
          .map(|ty| self.lower_type(&ty));
        let effects = function
          .effects()
          .and_then(|row| row.effects().ok())
          .map_or_else(Vec::new, |term| lower_effect_terms(&term, self));
        self.push(
          Type::Function {
            params,
            ret,
            effects,
          },
          range,
        )
      },
      AnyTogiType::TogiUnionType(union) => {
        let mut types = Vec::new();
        let list = union.types();
        for element in (&list).into_iter().flatten() {
          types.push(self.lower_type(&element));
        }
        self.push(Type::Union(types), range)
      },
      AnyTogiType::TogiRefinementType(refinement) => {
        // The predicate is lowered into the owning body's refinements
        // where a body exists (see `BodyBuilder::lower_refinements`);
        // the type arena keeps the base type.
        let inner = match refinement.ty() {
          Ok(ty) => self.lower_type(&ty),
          Err(_) => self.push_unsupported("bogus types".to_owned(), range),
        };
        self.push(Type::Refined(inner), range)
      },
      AnyTogiType::TogiBogusType(_) => self.push_unsupported("bogus types".to_owned(), range),
    }
  }
}
