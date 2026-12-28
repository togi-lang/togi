use super::{
  ArrayData,
  Checker,
  ConstructorKind,
  CtorId,
  CtorPat,
  DeclOrigin,
  LitKey,
  Pat,
  Pattern,
  PatternId,
  ResolvedPattern,
  Type,
  TypeData,
  VariantPatternInfo,
  field_index_for_key,
  local_decl,
};

impl Checker<'_> {
  /// Normalizes one pattern against a subject type for the
  /// exhaustiveness analysis: bindings and `_` become wildcards,
  /// constructors become [`Pat::Ctor`]s whose identity is the
  /// declaration (so variants of different enums never unify),
  /// literals become literal constructors, ranges of small integers
  /// expand to their literals, and a pattern that cannot be read
  /// against the subject (a type test on an opaque subject, a
  /// record pattern on `Unknown`, …) becomes [`Pat::Opaque`] — a
  /// specific test that covers nothing enumerable.
  #[allow(clippy::too_many_lines, reason = "one arm per pattern form")]
  pub(super) fn normalize_pattern(&mut self, id: PatternId, subject: &Type, depth: usize) -> Pat {
    if depth > 128 {
      return Pat::Opaque;
    }
    let subject = self.resolve(subject);
    let Some(pattern) = self.body.patterns.get(id.index()).cloned() else {
      return Pat::Opaque;
    };
    match &pattern {
      Pattern::Bind { .. } | Pattern::Wildcard | Pattern::Rest => Pat::Wildcard,
      Pattern::Identifier { name, mutable } => {
        match self.effective_pattern_info(id) {
          Some(info) => self.normalize_ctor_pattern(id, &info, &subject, depth),
          // A PascalCase name resolution could not classify is an
          // unknown variant (already diagnosed): it binds nothing
          // and must not read as a catch-all here.
          None if !mutable && name.chars().next().is_some_and(char::is_uppercase) => Pat::Opaque,
          None => Pat::Wildcard,
        }
      },
      Pattern::Literal(literal) => Self::normalize_literal(literal, &subject),
      Pattern::Range {
        start,
        end,
        inclusive,
      } => self.normalize_range(*start, *end, *inclusive, &subject, depth),
      Pattern::Or(alternatives) => {
        let alternatives = alternatives.clone();
        Pat::Or(
          alternatives
            .iter()
            .map(|alt| self.normalize_pattern(*alt, &subject, depth + 1))
            .collect(),
        )
      },
      Pattern::Tuple(elements) => {
        let elements = elements.clone();
        match subject.data().clone() {
          TypeData::Tuple(elems) => {
            let mut args = Vec::new();
            for (index, element) in elements.iter().enumerate() {
              let elem_ty = elems.get(index).cloned().unwrap_or_else(Type::extern_);
              args.push(self.normalize_pattern(*element, &elem_ty, depth + 1));
            }
            while args.len() < elems.len() {
              args.push(Pat::Wildcard);
            }
            let arg_names = vec![None; args.len()];
            Pat::Ctor(CtorPat {
              id: CtorId::Tuple,
              args,
              arg_names,
              arg_types: elems,
            })
          },
          _ => Pat::Opaque,
        }
      },
      Pattern::Array(elements) => {
        let elements = elements.clone();
        // A `JsArray` subject (ADR-0024) destructures like `Array`;
        // its rest element is a fresh `Array` (JS rest semantics).
        let array_elem = match subject.data().clone() {
          TypeData::Array(elem) => Some((*elem).clone()),
          _ => subject.js_array_elem(),
        };
        array_elem.map_or(Pat::Opaque, |elem_ty| {
          let mut prefix = Vec::new();
          let mut suffix = Vec::new();
          let mut middle: Option<Pat> = None;
          let mut seen_rest = false;
          for element in &elements {
            match element {
              togi_hir::ArrayPatternElement::Pattern(sub) => {
                let normalized = self.normalize_pattern(*sub, &elem_ty, depth + 1);
                if seen_rest {
                  suffix.push(normalized);
                } else {
                  prefix.push(normalized);
                }
              },
              togi_hir::ArrayPatternElement::Rest(Some(sub)) => {
                let array_ty = Type::array(elem_ty.clone());
                middle = Some(self.normalize_pattern(*sub, &array_ty, depth + 1));
                seen_rest = true;
              },
              togi_hir::ArrayPatternElement::Rest(None) => {
                middle = Some(Pat::Wildcard);
                seen_rest = true;
              },
            }
          }
          let exact = if seen_rest { None } else { Some(prefix.len()) };
          Pat::Array(ArrayData {
            prefix,
            middle: Box::new(middle.unwrap_or(Pat::Wildcard)),
            suffix,
            exact,
          })
        })
      },
      Pattern::Record { fields, .. } => {
        let fields = fields.clone();
        match subject.data().clone() {
          TypeData::Record {
            fields: subject_fields,
            ..
          } => {
            let mut args = Vec::new();
            let mut arg_types = Vec::new();
            let mut arg_names = Vec::new();
            for (name, ty) in &subject_fields {
              arg_types.push(ty.clone());
              arg_names.push(Some(name.clone()));
              let sub = fields.iter().find(|field| field.key == *name);
              args.push(sub.map_or(Pat::Wildcard, |field| {
                self.normalize_pattern(field.pattern, ty, depth + 1)
              }));
            }
            Pat::Ctor(CtorPat {
              id: CtorId::Record,
              args,
              arg_names,
              arg_types,
            })
          },
          TypeData::Nominal {
            decl,
            args: decl_args,
            ..
          } => self
            .nominal_decl_origin(&decl, crate::signatures::DeclKind::Struct)
            .map_or(Pat::Opaque, |origin| {
              let (sigs, _) = self.constructor_fields(origin, None, &decl_args);
              let mut args = Vec::new();
              let mut arg_types = Vec::new();
              let mut arg_names = Vec::new();
              for sig in &sigs {
                arg_types.push(sig.ty.clone());
                arg_names.push(sig.name.clone());
                let sub = sig
                  .name
                  .as_ref()
                  .and_then(|name| fields.iter().find(|field| field.key == *name));
                args.push(sub.map_or(Pat::Wildcard, |field| {
                  self.normalize_pattern(field.pattern, &sig.ty, depth + 1)
                }));
              }
              Pat::Ctor(CtorPat {
                id: CtorId::Struct(decl.clone()),
                args,
                arg_names,
                arg_types,
              })
            }),
          _ => Pat::Opaque,
        }
      },
      Pattern::PathVariant {
        segments, fields, ..
      } => match self.resolved_patterns.get(&id).cloned() {
        Some(ResolvedPattern::Constructor(_)) => {
          let Some(info) = self.effective_pattern_info(id) else {
            return Pat::Opaque;
          };
          let _ = (segments, fields);
          self.normalize_ctor_pattern(id, &info, &subject, depth)
        },
        Some(ResolvedPattern::TypeTest) => {
          let segments = segments.clone();
          let fields = fields.clone();
          self.normalize_type_test(&segments, &fields, &subject, depth)
        },
        Some(ResolvedPattern::NumberConstant(constant)) => match subject.data() {
          TypeData::Number | TypeData::Int | TypeData::BigInt => Pat::Lit(match constant {
            togi_hir::NumberConstant::NaN => LitKey::Float(f64::NAN.to_bits()),
            togi_hir::NumberConstant::Infinity => LitKey::Float(f64::INFINITY.to_bits()),
          }),
          _ => Pat::Opaque,
        },
        None => Pat::Opaque,
      },
      Pattern::Unsupported { .. } => Pat::Opaque,
    }
  }

  /// The origin of the declaration `decl` when it is a declaration of
  /// `kind` in its module (the subject-side lookup of
  /// [`Self::candidate_decl`]).
  pub(super) fn nominal_decl_origin(
    &self,
    decl: &crate::ty::DeclKey,
    kind: crate::signatures::DeclKind,
  ) -> Option<DeclOrigin> {
    let file = togi_db::package_file(self.db, self.package, decl.module.clone())?;
    let tree = togi_hir::module_item_tree(self.db, file);
    let origin = local_decl(tree, file, &decl.name)?;
    (origin.kind == kind).then_some(origin)
  }

  /// The constructor pattern `info` (the effective, possibly
  /// inference-chosen target) matches against the subject.
  pub(super) fn normalize_ctor_pattern(
    &mut self,
    _id: PatternId,
    info: &VariantPatternInfo,
    subject: &Type,
    depth: usize,
  ) -> Pat {
    let target = &info.target;
    match target.kind {
      ConstructorKind::Some | ConstructorKind::Ok | ConstructorKind::Err => {
        let payload = match target.kind {
          ConstructorKind::Some => subject.option_inner().unwrap_or_else(Type::extern_),
          ConstructorKind::Ok => subject
            .result_args()
            .map_or_else(Type::extern_, |(ok, _)| ok),
          _ => subject
            .result_args()
            .map_or_else(Type::extern_, |(_, err)| err),
        };
        let arg = info.fields.first().map_or(Pat::Wildcard, |field| {
          self.normalize_pattern(field.pattern, &payload, depth + 1)
        });
        Pat::Ctor(CtorPat {
          id: CtorId::Core(target.name.clone()),
          args: vec![arg],
          arg_names: vec![None],
          arg_types: vec![payload],
        })
      },
      ConstructorKind::None => Pat::Ctor(CtorPat {
        id: CtorId::Core("None".to_owned()),
        args: Vec::new(),
        arg_names: Vec::new(),
        arg_types: Vec::new(),
      }),
      ConstructorKind::Variant | ConstructorKind::Struct => {
        let sigs = self.target_field_sigs(target, subject);
        let origin_decl = self.candidate_decl(target);
        let mut args: Vec<Pat> = sigs.iter().map(|_| Pat::Wildcard).collect();
        let mut arg_types: Vec<Type> = sigs.iter().map(|sig| sig.ty.clone()).collect();
        let mut arg_names: Vec<Option<String>> = sigs.iter().map(|sig| sig.name.clone()).collect();
        if args.is_empty() && !target.fields.is_empty() {
          // No declaration was found; keep the written fields as
          // opaque arguments under the target's own shape.
          arg_types = target.fields.iter().map(|_| Type::extern_()).collect();
          arg_names.clone_from(&target.fields);
          args = target.fields.iter().map(|_| Pat::Wildcard).collect();
        }
        for field in &info.fields {
          let Some(index) = field_index_for_key(&target.fields, field.key.as_deref()) else {
            continue;
          };
          if index >= args.len() {
            continue;
          }
          args[index] = self.normalize_pattern(field.pattern, &arg_types[index].clone(), depth + 1);
        }
        let id = match target.kind {
          ConstructorKind::Variant => CtorId::Variant(
            origin_decl.unwrap_or_else(|| {
              crate::ty::DeclKey::new(target.enum_name.clone(), target.name.clone())
            }),
            target.name.clone(),
          ),
          _ => CtorId::Struct(origin_decl.unwrap_or_else(|| {
            crate::ty::DeclKey::new(self.file.path(self.db).to_owned(), target.name.clone())
          })),
        };
        Pat::Ctor(CtorPat {
          id,
          args,
          arg_names,
          arg_types,
        })
      },
    }
  }
}
