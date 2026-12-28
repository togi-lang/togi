use super::{
  ArgRef,
  BTreeMap,
  BTreeSet,
  Checker,
  ConstructorKind,
  ConstructorTarget,
  DeferredCheck,
  Expr,
  ExprId,
  FieldSig,
  IssueAt,
  NO_FIELD_CODE,
  Type,
  TypeData,
  TypeIssue,
  decl_key_of,
  method_suggestion,
  spread::{FieldSource, SpreadCheck, SpreadOwner},
};

impl Checker<'_> {
  pub(super) fn constructor_call(
    &mut self,
    call_id: ExprId,
    target: &ConstructorTarget,
    segments: &[String],
    args: &[ArgRef],
    expected: Option<&Type>,
  ) -> Type {
    match target.kind {
      ConstructorKind::Some => {
        let value_ty = if let Some(ty) = expected.and_then(Type::option_inner) {
          match args.first() {
            Some(arg) => self.infer(arg.expr, Some(&ty)),
            None => ty,
          }
        } else {
          match args.first() {
            Some(arg) => {
              let expr_id = arg.expr;
              self.infer(expr_id, None)
            },
            None => self.fresh(),
          }
        };
        for extra in args.iter().skip(1) {
          let _ = self.infer(extra.expr, None);
        }
        Type::option(value_ty)
      },
      ConstructorKind::None => {
        for arg in args {
          let _ = self.infer(arg.expr, None);
        }
        expected
          .and_then(Type::option_inner)
          .map_or_else(|| Type::option(self.fresh()), Type::option)
      },
      ConstructorKind::Ok => {
        let (value_ty, _) = expected
          .and_then(Type::result_args)
          .unwrap_or_else(|| (self.fresh(), self.fresh()));
        let checked = match args.first() {
          Some(arg) => self.infer(arg.expr, Some(&value_ty)),
          None => value_ty,
        };
        let err_ty = expected
          .and_then(Type::result_args)
          .map_or_else(|| self.fresh(), |(_, err)| err);
        Type::result(checked, err_ty)
      },
      ConstructorKind::Err => {
        let err_ty = expected
          .and_then(Type::result_args)
          .map_or_else(|| self.fresh(), |(_, err)| err);
        let checked = match args.first() {
          Some(arg) => self.infer(arg.expr, Some(&err_ty)),
          None => err_ty,
        };
        let ok_ty = expected
          .and_then(Type::result_args)
          .map_or_else(|| self.fresh(), |(ok, _)| ok);
        Type::result(ok_ty, checked)
      },
      ConstructorKind::Struct | ConstructorKind::Variant =>
        self.constructor_nominal_call(call_id, target, segments, args, expected),
    }
  }

  /// Checks a constructor call's arguments against its fields:
  /// infers each argument against its field's type, reports a named
  /// argument naming no field, and reports fields no argument
  /// provides at the whole call.
  #[allow(
    clippy::too_many_lines,
    reason = "one pass over the constructor arguments and their fields"
  )]
  pub(super) fn check_constructor_args(
    &mut self,
    call_id: ExprId,
    target: &ConstructorTarget,
    is_variant: bool,
    fields: &[FieldSig],
    args: &[ArgRef],
  ) {
    // Every field named (multi-field constructors take named
    // arguments only, ADR-0021): a named argument naming no field
    // is `togi/no-field` (not a positional fill), and a field no
    // argument provides is missing-field, reported at the whole
    // call. A spread supplies the rest, and must have each of them
    // with a fitting type.
    let all_named = !fields.is_empty() && fields.iter().all(|field| field.name.is_some());
    let field_names: Vec<String> = fields
      .iter()
      .filter_map(|field| field.name.clone())
      .collect();
    let display = if is_variant && !target.enum_name.is_empty() {
      format!("{}::{}", target.enum_name, target.name)
    } else {
      target.name.clone()
    };
    let mut provided: BTreeSet<String> = BTreeSet::new();
    let mut spreads: Vec<FieldSource> = Vec::new();
    let expected: Vec<(String, Type)> = fields
      .iter()
      .filter_map(|field| field.name.clone().map(|name| (name, field.ty.clone())))
      .collect();
    let written: BTreeSet<&String> = args
      .iter()
      .filter(|arg| !arg.spread)
      .filter_map(
        |arg| match (&arg.named, self.body.exprs.get(arg.expr.index())) {
          (Some(name), _) | (None, Some(Expr::Name(name))) => Some(name),
          _ => None,
        },
      )
      .collect();
    let unwritten: Vec<(String, Type)> = expected
      .iter()
      .filter(|(name, _)| !written.contains(name))
      .cloned()
      .collect();
    let has_spread = args.iter().any(|arg| arg.spread);
    let mut positional = 0_usize;
    for arg in args {
      if arg.spread {
        // Any other constructor takes no spread, which resolution
        // reports.
        if is_variant || !all_named {
          let _ = self.infer(arg.expr, None);
          continue;
        }
        let ty = self.infer_field_spread(arg.expr, &unwritten);
        spreads.push(FieldSource::Spread(arg.expr, ty));
        continue;
      }
      if let Some(key) = &arg.named {
        if all_named && !field_names.contains(key) {
          let suggestion = method_suggestion(key, &field_names);
          let suffix = suggestion.map_or_else(String::new, |s| format!("; did you mean `{s}`?"));
          let listing = field_names
            .iter()
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>()
            .join(", ");
          self.issues.push(TypeIssue::new(
            NO_FIELD_CODE,
            format!("`{display}` has no field `{key}`{suffix}; its fields are {listing}"),
            IssueAt::Expr(arg.expr),
          ));
          let _ = self.infer(arg.expr, None);
          continue;
        }
        if !all_named && fields.len() == 1 && !field_names.contains(key) {
          // A single unnamed field has no name to give an argument
          // (`Parse(error: …)`): it takes one positional argument.
          self.issues.push(TypeIssue::new(
            NO_FIELD_CODE,
            format!(
              "`{display}` has no named field `{key}`; its single field is unnamed and takes a positional argument: `{display}(…)`"
            ),
            IssueAt::Expr(arg.expr),
          ));
          let _ = self.infer(arg.expr, None);
          continue;
        }
        if field_names.contains(key) {
          provided.insert(key.clone());
        }
        let field_ty = self.constructor_field_type(fields, positional, arg);
        match field_ty {
          Some(field_ty) => {
            self.infer(arg.expr, Some(&field_ty));
          },
          None => {
            let _ = self.infer(arg.expr, None);
          },
        }
        continue;
      }
      // Punning: a bare field-named argument on a multi-field
      // constructor provides that field.
      let punned = (fields.len() > 1)
        .then(|| match self.body.exprs.get(arg.expr.index()) {
          Some(Expr::Name(name)) if field_names.contains(name) => Some(name.clone()),
          _ => None,
        })
        .flatten();
      // A positional argument fills the next field no earlier
      // argument provided (its unnamed/named form is resolution's
      // diagnostic to give; typing it against that field avoids a
      // cascade here).
      let slot = if punned.is_some() || !all_named {
        positional
      } else {
        fields
          .iter()
          .enumerate()
          .find(|(_, field)| {
            field
              .name
              .as_ref()
              .is_some_and(|name| !provided.contains(name))
          })
          .map_or(positional, |(index, _)| index)
      };
      if let Some(name) = &punned {
        provided.insert(name.clone());
      } else if let Some(name) = fields.get(slot).and_then(|field| field.name.clone()) {
        provided.insert(name);
      }
      let field_ty = self.constructor_field_type(fields, slot, arg);
      match field_ty {
        Some(field_ty) => {
          self.infer(arg.expr, Some(&field_ty));
        },
        None => {
          let _ = self.infer(arg.expr, None);
        },
      }
      positional += 1;
    }
    if !all_named || is_variant && has_spread {
      return;
    }
    if spreads.is_empty() {
      self.report_missing_fields(call_id, &display, &field_names, &provided);
    } else {
      let mut sources = spreads;
      sources.extend(provided.into_iter().map(FieldSource::Field));
      self.check_solved(DeferredCheck::Spread(SpreadCheck {
        at: call_id,
        sources,
        expected,
        owner: SpreadOwner::Struct(display),
      }));
    }
  }

  /// Reports `togi/no-field` at a constructor call for every field
  /// no argument provided, spelling the full construction.
  pub(super) fn report_missing_fields(
    &mut self,
    call_id: ExprId,
    display: &str,
    field_names: &[String],
    provided: &BTreeSet<String>,
  ) {
    let missing: Vec<String> = field_names
      .iter()
      .filter(|name| !provided.contains(*name))
      .cloned()
      .collect();
    if missing.is_empty() {
      return;
    }
    let listing = missing
      .iter()
      .map(|name| format!("`{name}`"))
      .collect::<Vec<_>>()
      .join(", ");
    let spelling = field_names
      .iter()
      .map(|name| format!("{name}: …"))
      .collect::<Vec<_>>()
      .join(", ");
    let plural = if missing.len() == 1 {
      "field"
    } else {
      "fields"
    };
    self.issues.push(TypeIssue::new(
      NO_FIELD_CODE,
      format!(
        "`{display}` is missing {plural} {listing}; construct it with `{display} {{ {spelling} }}`"
      ),
      IssueAt::Expr(call_id),
    ));
  }

  pub(super) fn constructor_nominal_call(
    &mut self,
    call_id: ExprId,
    target: &ConstructorTarget,
    segments: &[String],
    args: &[ArgRef],
    expected: Option<&Type>,
  ) -> Type {
    let is_variant = target.kind == ConstructorKind::Variant;
    let origin = self.constructor_origin(target, segments);
    let expected_args_for = |decl: &crate::ty::DeclKey, expected: Option<&Type>| match expected {
      Some(ty) if ty.nominal_decl() == Some(decl) => match ty.data() {
        TypeData::Nominal { args, .. } => args.clone(),
        _ => Vec::new(),
      },
      _ => Vec::new(),
    };
    let (decl, fields, map) = if let Some(origin) = origin {
      let decl = decl_key_of(self.db, origin);
      let expected_args = expected_args_for(&decl, expected);
      let variant_name = if is_variant {
        Some(target.name.as_str())
      } else {
        None
      };
      let (fields, map) = self.constructor_fields(origin, variant_name, &expected_args);
      (decl, fields, map)
    } else if let Some((bare_decl, _fields, _map)) =
      self.bare_pkg_ctor_fields(target, segments, &[])
    {
      // A bare package's `@togi` struct/enum tag: no source origin,
      // but the tag carries the field types under the nominal key
      // the annotation side lowers the same import to.
      let expected_args = expected_args_for(&bare_decl, expected);
      match self.bare_pkg_ctor_fields(target, segments, &expected_args) {
        Some((decl, fields, map)) => (decl, fields, map),
        None => (bare_decl, Vec::new(), BTreeMap::new()),
      }
    } else {
      for arg in args {
        let _ = self.infer(arg.expr, None);
      }
      let name = if is_variant {
        target.enum_name.clone()
      } else {
        target.name.clone()
      };
      return Type::nominal(
        crate::ty::DeclKey::new(self.file.path(self.db).to_owned(), name),
        Vec::new(),
      );
    };
    let nominal_ty = {
      let args_for_nominal: Vec<Type> = map
        .iter()
        .map(|((_, index), ty)| (*index, ty.clone()))
        .collect::<BTreeMap<_, _>>()
        .into_values()
        .collect();
      Type::nominal(decl.clone(), args_for_nominal)
    };
    let result_ty = match &expected {
      Some(ty) if ty.nominal_decl() == Some(&decl) => (*ty).clone(),
      _ => nominal_ty,
    };
    self.check_constructor_args(call_id, target, is_variant, &fields, args);
    result_ty
  }

  pub(super) fn constructor_field_type(
    &self,
    fields: &[FieldSig],
    positional: usize,
    arg: &ArgRef,
  ) -> Option<Type> {
    if let Some(key) = &arg.named
      && let Some(field) = fields
        .iter()
        .find(|field| field.name.as_deref() == Some(key.as_str()))
    {
      return Some(field.ty.clone());
    }
    // Punning: a bare name matching a multi-field field names it.
    match self.body.exprs.get(arg.expr.index()) {
      Some(Expr::Name(name)) if fields.len() > 1 => {
        if let Some(field) = fields
          .iter()
          .find(|field| field.name.as_deref() == Some(name.as_str()))
        {
          return Some(field.ty.clone());
        }
      },
      _ => {},
    }
    fields.get(positional).map(|field| field.ty.clone())
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per constructor kind, plus the bare-package fallback"
  )]
  pub(super) fn constructor_value_type(
    &mut self,
    target: &ConstructorTarget,
    segments: &[String],
    expected: Option<&Type>,
  ) -> Type {
    match target.kind {
      ConstructorKind::Some => {
        let value = self.fresh();
        Type::function(vec![value.clone()], Type::option(value))
      },
      ConstructorKind::None => Type::option(self.fresh()),
      ConstructorKind::Ok => {
        let value = self.fresh();
        Type::function(vec![value.clone()], Type::result(value, self.fresh()))
      },
      ConstructorKind::Err => {
        let err = self.fresh();
        Type::function(vec![err.clone()], Type::result(self.fresh(), err))
      },
      ConstructorKind::Struct | ConstructorKind::Variant => {
        let is_variant = target.kind == ConstructorKind::Variant;
        let Some(origin) = self.constructor_origin(target, segments) else {
          // A bare package's `@togi` struct/enum tag (see
          // `constructor_nominal_call`): typed fields under the
          // package nominal key, no source origin.
          if let Some((bare_decl, _fields, _map)) = self.bare_pkg_ctor_fields(target, segments, &[])
          {
            let expected_args: Vec<Type> = expected
              .and_then(|ty| match self.resolve(ty).data() {
                TypeData::Function { ret, .. } => match ret.data() {
                  TypeData::Nominal {
                    decl: ret_decl,
                    args,
                    ..
                  } if *ret_decl == bare_decl => Some(args.clone()),
                  _ => None,
                },
                _ => None,
              })
              .unwrap_or_default();
            let (decl, fields, map) =
              match self.bare_pkg_ctor_fields(target, segments, &expected_args) {
                Some((decl, fields, map)) => (decl, fields, map),
                None => (bare_decl, Vec::new(), BTreeMap::new()),
              };
            let nominal_args: Vec<Type> = map
              .iter()
              .map(|((_, index), ty)| (*index, ty.clone()))
              .collect::<BTreeMap<_, _>>()
              .into_values()
              .collect();
            let nominal = Type::nominal(decl, nominal_args);
            if fields.is_empty() {
              return nominal;
            }
            return Type::function(
              fields.iter().map(|field| field.ty.clone()).collect(),
              nominal,
            );
          }
          let name = if is_variant {
            target.enum_name.clone()
          } else {
            target.name.clone()
          };
          let nominal = Type::nominal(
            crate::ty::DeclKey::new(self.file.path(self.db).to_owned(), name),
            Vec::new(),
          );
          if target.fields.is_empty() {
            return nominal;
          }
          let params = target
            .fields
            .iter()
            .map(|_| self.fresh())
            .collect::<Vec<_>>();
          return Type::function(params, nominal);
        };
        let decl = decl_key_of(self.db, origin);
        let variant_name = if is_variant {
          Some(target.name.as_str())
        } else {
          None
        };
        // An expected function type whose return is this declaration
        // pins the declaration's generic arguments (`xs.map(UserId)`).
        let expected_args: Vec<Type> = expected
          .and_then(|ty| match self.resolve(ty).data() {
            TypeData::Function { ret, .. } => match ret.data() {
              TypeData::Nominal {
                decl: ret_decl,
                args,
                ..
              } if *ret_decl == decl => Some(args.clone()),
              _ => None,
            },
            _ => None,
          })
          .unwrap_or_default();
        let (fields, map) = self.constructor_fields(origin, variant_name, &expected_args);
        let nominal_args: Vec<Type> = map
          .iter()
          .map(|((_, index), ty)| (*index, ty.clone()))
          .collect::<BTreeMap<_, _>>()
          .into_values()
          .collect();
        let nominal = Type::nominal(decl, nominal_args);
        if fields.is_empty() {
          return nominal;
        }
        Type::function(
          fields.iter().map(|field| field.ty.clone()).collect(),
          nominal,
        )
      },
    }
  }
}
