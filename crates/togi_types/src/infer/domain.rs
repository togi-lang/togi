use super::{
  Checker,
  CtorId,
  CtorInfo,
  DeclKey,
  DomainInfo,
  Item,
  Pat,
  Type,
  TypeData,
  enum_variants,
  lit_key_from_type_text,
  struct_fields,
};

impl Checker<'_> {
  /// The domain of a nominal type declared only by a bare package's
  /// `@togi` struct/enum tag (no source origin): the import binding
  /// whose package module key and exported name match `decl` names
  /// the tag, whose variants/fields are the constructors.
  fn bare_pkg_domain(&mut self, decl: &DeclKey, args: &[Type]) -> Option<DomainInfo> {
    for item in &self.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      let Some(source) = import.source.as_deref() else {
        continue;
      };
      if crate::pkg_interface::bare_pkg_module_key(source).as_ref() != Some(&decl.module) {
        continue;
      }
      for binding in &import.bindings {
        if binding.imported != decl.name {
          continue;
        }
        let Some(decl_tag) = crate::pkg_interface::bare_pkg_type_decl(
          self.db,
          self.package,
          source,
          &binding.imported,
        ) else {
          continue;
        };
        let owner = format!("{}#{}", decl.module, decl.name);
        return Some(match decl_tag {
          crate::pkg_interface::BarePkgTypeDecl::Enum {
            generics, variants, ..
          } => {
            let map = self.instantiate_fields(&owner, &generics, args);
            DomainInfo {
              ctors: variants
                .iter()
                .map(|(name, fields)| CtorInfo {
                  id: CtorId::Variant(decl.clone(), name.clone()),
                  arg_types: fields
                    .iter()
                    .map(|(_, ty)| Self::subst_params(&map, ty))
                    .collect(),
                  arg_names: fields.iter().map(|(name, _)| name.clone()).collect(),
                })
                .collect(),
              complete_possible: true,
            }
          },
          crate::pkg_interface::BarePkgTypeDecl::Struct {
            generics, fields, ..
          } => {
            let map = self.instantiate_fields(&owner, &generics, args);
            DomainInfo {
              ctors: vec![CtorInfo {
                id: CtorId::Struct(decl.clone()),
                arg_types: fields
                  .iter()
                  .map(|(_, ty)| Self::subst_params(&map, ty))
                  .collect(),
                arg_names: fields.iter().map(|(name, _)| name.clone()).collect(),
              }],
              complete_possible: true,
            }
          },
        });
      }
    }
    None
  }

  /// The constructors of one subject type's domain (Maranget's
  /// signature), for splitting a wildcard column. Only domains with
  /// finitely many constructors report `complete_possible`; the
  /// caller decides completeness from which constructors the matrix
  /// column actually mentions. Arrays split by length: exact
  /// lengths up to the largest length any pattern in the column
  /// distinguishes, then one unbounded length.
  #[allow(clippy::too_many_lines, reason = "one arm per subject-type domain")]
  pub(super) fn domain_for(&mut self, ty: &Type, column: &[Pat], min_len: usize) -> DomainInfo {
    let ty = self.resolve(ty);
    match ty.data().clone() {
      TypeData::Bool => DomainInfo {
        ctors: [true, false]
          .into_iter()
          .map(|value| CtorInfo {
            id: CtorId::Bool(value),
            arg_types: Vec::new(),
            arg_names: Vec::new(),
          })
          .collect(),
        complete_possible: true,
      },
      TypeData::Unit => DomainInfo {
        ctors: vec![CtorInfo {
          id: CtorId::Unit,
          arg_types: Vec::new(),
          arg_names: Vec::new(),
        }],
        complete_possible: true,
      },
      TypeData::Tuple(elems) => DomainInfo {
        ctors: vec![CtorInfo {
          id: CtorId::Tuple,
          arg_names: vec![None; elems.len()],
          arg_types: elems,
        }],
        complete_possible: true,
      },
      TypeData::Record { fields, .. } => DomainInfo {
        ctors: vec![CtorInfo {
          id: CtorId::Record,
          arg_types: fields
            .iter()
            .map(|(_, field_ty)| field_ty.clone())
            .collect(),
          arg_names: fields.iter().map(|(name, _)| Some(name.clone())).collect(),
        }],
        complete_possible: true,
      },
      TypeData::Array(elem) => Self::array_domain((*elem).clone(), column, min_len),
      TypeData::Nominal { decl, args, .. } =>
        if decl.module == "core" {
          Self::core_domain(&decl.name, &args)
        } else {
          match self.nominal_decl_origin(&decl, crate::signatures::DeclKind::Enum) {
            Some(origin) => {
              let enums = enum_variants(self.db, self.package, origin.file, origin.item);
              let ctors = enums
                .variants
                .iter()
                .map(|variant| {
                  let (fields, _) = self.constructor_fields(origin, Some(&variant.name), &args);
                  CtorInfo {
                    id: CtorId::Variant(decl.clone(), variant.name.clone()),
                    arg_types: fields.iter().map(|field| field.ty.clone()).collect(),
                    arg_names: fields.iter().map(|field| field.name.clone()).collect(),
                  }
                })
                .collect();
              DomainInfo {
                ctors,
                complete_possible: true,
              }
            },
            None => match self.nominal_decl_origin(&decl, crate::signatures::DeclKind::Struct) {
              Some(origin) => {
                let fields = struct_fields(self.db, self.package, origin.file, origin.item);
                let inst = self.instantiate_fields(&fields.owner, &fields.generic_params, &args);
                DomainInfo {
                  ctors: vec![CtorInfo {
                    id: CtorId::Struct(decl.clone()),
                    arg_types: fields
                      .fields
                      .iter()
                      .map(|field| Self::subst_params(&inst, &field.ty))
                      .collect(),
                    arg_names: fields
                      .fields
                      .iter()
                      .map(|field| field.name.clone())
                      .collect(),
                  }],
                  complete_possible: true,
                }
              },
              None => self
                .bare_pkg_domain(&decl, &args)
                .unwrap_or_else(DomainInfo::opaque),
            },
          }
        },
      TypeData::Literal(text) => DomainInfo {
        ctors: vec![CtorInfo {
          id: CtorId::Lit(lit_key_from_type_text(&text)),
          arg_types: Vec::new(),
          arg_names: Vec::new(),
        }],
        complete_possible: true,
      },
      TypeData::Union(members) => {
        if !members.is_empty()
          && members
            .iter()
            .all(|member| matches!(member.data(), TypeData::Literal(_)))
        {
          DomainInfo {
            ctors: members
              .iter()
              .filter_map(|member| match member.data() {
                TypeData::Literal(text) => Some(CtorInfo {
                  id: CtorId::Lit(lit_key_from_type_text(text)),
                  arg_types: Vec::new(),
                  arg_names: Vec::new(),
                }),
                _ => None,
              })
              .collect(),
            complete_possible: true,
          }
        } else {
          DomainInfo::opaque()
        }
      },
      _ => DomainInfo::opaque(),
    }
  }

  pub(super) fn core_domain(name: &str, args: &[Type]) -> DomainInfo {
    let unknown = || Type::unknown();
    let core = |variant: &str, arg_types: Vec<Type>| CtorInfo {
      id: CtorId::Core(variant.to_owned()),
      arg_types,
      arg_names: vec![None],
    };
    match name {
      "Option" => DomainInfo {
        ctors: vec![
          core("Some", vec![args.first().cloned().unwrap_or_else(unknown)]),
          CtorInfo {
            id: CtorId::Core("None".to_owned()),
            arg_types: Vec::new(),
            arg_names: Vec::new(),
          },
        ],
        complete_possible: true,
      },
      "Result" => DomainInfo {
        ctors: vec![
          core("Ok", vec![args.first().cloned().unwrap_or_else(unknown)]),
          core("Err", vec![args.get(1).cloned().unwrap_or_else(unknown)]),
        ],
        complete_possible: true,
      },
      _ => DomainInfo::opaque(),
    }
  }

  /// An array domain split by length (see [`Self::domain_for`]).
  pub(super) fn array_domain(elem: Type, column: &[Pat], min_len: usize) -> DomainInfo {
    fn visit(pat: &Pat, bounds: &mut (usize, usize)) {
      match pat {
        Pat::Array(ap) => {
          let length = ap.exact.unwrap_or(ap.prefix.len() + ap.suffix.len());
          bounds.0 = bounds.0.max(length);
          bounds.1 = bounds.1.max(ap.suffix.len());
        },
        Pat::Or(alternatives) =>
          for alternative in alternatives {
            visit(alternative, bounds);
          },
        _ => {},
      }
    }
    let mut bounds = (0_usize, 0_usize);
    for pat in column {
      visit(pat, &mut bounds);
    }
    let bound = min_len + bounds.0.saturating_sub(min_len).min(64);
    let max_suffix = bounds.1;
    let mut ctors: Vec<CtorInfo> = (min_len ..= bound)
      .map(|length| CtorInfo {
        id: CtorId::ArrayExact(length),
        arg_types: vec![elem.clone(); length],
        arg_names: vec![None; length],
      })
      .collect();
    let lo = bound + 1;
    let front = lo.saturating_sub(max_suffix);
    let mut tail_types = vec![elem.clone(); front];
    tail_types.push(Type::array(elem));
    let mut tail_names = vec![None; front];
    tail_names.push(None);
    ctors.push(CtorInfo {
      id: CtorId::ArrayInterval { lo, front },
      arg_types: tail_types,
      arg_names: tail_names,
    });
    DomainInfo {
      ctors,
      complete_possible: true,
    }
  }

  /// Maranget's usefulness check: whether some value matches
  /// `query` but no row of `matrix`, returning a witness vector
  /// (in pattern form) when one exists. `mins` runs parallel to
  /// `tys`: the minimum length of each array column (nonzero only
  /// for an unbounded segment's tail argument).
  /// [`Self::useful_inner`] with cycle detection: a state repeated
  /// on the current path (a suffix array pattern over the
  /// unbounded length reduces to itself) reads as not useful —
  /// the coinductive fixed point — instead of descending forever.
  pub(super) fn useful(
    &mut self,
    matrix: &[Vec<Pat>],
    query: &[Pat],
    tys: &[Type],
    mins: &[usize],
    depth: usize,
  ) -> Option<Vec<Pat>> {
    let key = (matrix.to_vec(), query.to_vec(), tys.to_vec(), mins.to_vec());
    if !self.useful_active.insert(key.clone()) {
      return None;
    }
    let result = self.useful_inner(matrix, query, tys, mins, depth);
    self.useful_active.remove(&key);
    result
  }
}
