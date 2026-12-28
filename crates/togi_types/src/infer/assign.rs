use super::{
  Checker,
  EffectRow,
  ExprId,
  FxHashSet,
  RowTail,
  Type,
  TypeData,
  local_decl,
  struct_fields,
};

/// Records every inference variable in `ty` (already resolved).
fn record_vars(ty: &Type, out: &mut FxHashSet<u32>) {
  match ty.data() {
    TypeData::Var(id) => {
      out.insert(*id);
    },
    TypeData::Array(inner) | TypeData::Set(inner) | TypeData::Promise(inner) =>
      record_vars(inner, out),
    TypeData::Map(key, value) => {
      record_vars(key, out);
      record_vars(value, out);
    },
    TypeData::Tuple(types) | TypeData::Union(types) | TypeData::Nominal { args: types, .. } =>
      for ty in types {
        record_vars(ty, out);
      },
    TypeData::Record { fields, .. } =>
      for (_, field) in fields {
        record_vars(field, out);
      },
    TypeData::Function { params, ret, .. } => {
      for param in params {
        record_vars(param, out);
      }
      record_vars(ret, out);
    },
    _ => {},
  }
}

impl Checker<'_> {
  /// Whether `found` fits `expected`, binding inference variables as
  /// needed. The rules: `Extern` fits and is fit by everything;
  /// `Unknown` accepts any argument but fits nothing else; `Int` fits
  /// `Number` but not vice versa; `Never` fits everything; records are
  /// width-subtyped (a fresh literal's excess fields are reported by
  /// the literal checker, not here).
  pub(super) fn assignable(&mut self, expected: &Type, found: &Type) -> bool {
    let expected = self.resolve(expected);
    let found = self.resolve(found);
    if expected.is_extern() || found.is_extern() {
      // `Extern` fits a variable without binding it, but the value
      // at this use really is `Extern`: remember the variables
      // involved so a deferred check waiting on them is not
      // reported as an annotation escape (`deferred.rs`).
      record_vars(&expected, &mut self.extern_vars);
      record_vars(&found, &mut self.extern_vars);
      return true;
    }
    if found.is_never() {
      return true;
    }
    if expected.is_unknown() {
      return true;
    }
    if expected == found {
      // Identical types fit trivially — in particular a variable
      // fits itself, which `bind_var` would refuse as an occurs
      // cycle (a constructor reusing the expected type's variable).
      return true;
    }
    // An unbound expected variable binds to whatever it is given,
    // `Unknown` included: otherwise a fresh parameter variable
    // checked against an `Unknown` argument (an annotation, or an
    // error-recovery type) would report "expected Unknown, found
    // Unknown" instead of binding.
    if let TypeData::Var(id) = expected.data() {
      let id = *id;
      return self.bind_var(id, &found);
    }
    if found.is_unknown() {
      return false;
    }
    match (expected.data(), found.data()) {
      (TypeData::Var(id), _) => {
        let id = *id;
        self.bind_var(id, &found)
      },
      (_, TypeData::Var(id)) => {
        let id = *id;
        self.bind_var(id, &expected)
      },
      (TypeData::Number, TypeData::Int) => true,
      (TypeData::Int, TypeData::Number) => false,
      (TypeData::Union(members), _) => {
        let members = members.clone();
        members
          .iter()
          .any(|member| self.assignable_snapshot(member, &found))
      },
      (_, TypeData::Union(members)) => {
        let members = members.clone();
        members.iter().all(|member| {
          let member = member.clone();
          self.assignable(&expected, &member)
        })
      },
      // Mutable containers are invariant in their element types:
      // `Array<Int>` widened to `Array<Number>` could then be
      // pushed a `Number`. `Promise` is read-only (awaited), so it
      // stays covariant.
      (TypeData::Array(e), TypeData::Array(f)) | (TypeData::Set(e), TypeData::Set(f)) => {
        let (e, f) = (e.clone(), f.clone());
        self.invariant_assignable(&e, &f)
      },
      (TypeData::Promise(e), TypeData::Promise(f)) => {
        let (e, f) = (e.clone(), f.clone());
        self.assignable(&e, &f)
      },
      (TypeData::Map(ek, ev), TypeData::Map(fk, fv)) => {
        let (ek, ev, fk, fv) = (ek.clone(), ev.clone(), fk.clone(), fv.clone());
        self.invariant_assignable(&ek, &fk) && self.invariant_assignable(&ev, &fv)
      },
      (TypeData::Tuple(es), TypeData::Tuple(fs)) =>
        es.len() == fs.len()
          && es
            .iter()
            .zip(fs.iter())
            .all(|(e, f)| self.assignable(&e.clone(), &f.clone())),
      (
        TypeData::Function {
          params: ep,
          ret: er,
          effects: ee,
        },
        TypeData::Function {
          params: fp,
          ret: fr,
          effects: fe,
        },
      ) => self.assignable_function(ep, er, ee, fp, fr, fe),
      (TypeData::Record { .. }, TypeData::Record { .. }) =>
        self.record_assignable(&expected, &found),
      (TypeData::Nominal { .. }, TypeData::Nominal { .. }) =>
        self.nominal_assignable(&expected, &found),
      // Nominal types never convert to or from records (ADR-0021):
      // structs are built with their constructor, not a literal.
      _ => expected == found,
    }
  }

  pub(super) fn assignable_function(
    &mut self,
    ep: &[Type],
    er: &Type,
    ee: &EffectRow,
    fp: &[Type],
    fr: &Type,
    fe: &EffectRow,
  ) -> bool {
    // Parameters are contravariant: a found function must accept
    // every argument the expected type promises to pass, and may
    // declare fewer parameters than the expected type has (the
    // rest are ignored, as in TypeScript — `xs.map(UserId)`).
    let params_ok = fp.len() <= ep.len()
      && fp
        .iter()
        .zip(ep.iter())
        .all(|(f, e)| self.assignable(&f.clone(), &e.clone()));
    if !params_ok {
      return false;
    }
    // ADR-0016: an `Async` function fits where the expected return
    // accepts a `Promise` of its return — the caller then performs
    // no `Async` (the shadow renders an `Async` row exactly so).
    if self.async_function_fits_promise(er, ee, fr, fe) {
      return true;
    }
    if !self.assignable(er, fr) {
      return false;
    }
    if self.row_assignable(ee, fe) {
      true
    } else {
      if self.effect_mismatch_extra.is_none() {
        self.effect_mismatch_extra = Some(self.extra_effect_names(ee, fe));
      }
      false
    }
  }

  /// Whether a found function performing `Async` fits an expected
  /// function whose return is a `Promise` of the found return and
  /// whose row admits the found row without `Async` (ADR-0016).
  pub(super) fn async_function_fits_promise(
    &mut self,
    expected_ret: &Type,
    expected_row: &EffectRow,
    found_ret: &Type,
    found_row: &EffectRow,
  ) -> bool {
    if !self.row_definitely_async(found_row) {
      return false;
    }
    let TypeData::Promise(inner) = self.resolve(expected_ret).data().clone() else {
      return false;
    };
    let inner = (*inner).clone();
    self.assignable_snapshot(&inner, found_ret)
      && self.row_assignable_after_dropping_async(expected_row, found_row)
  }

  pub(super) fn nominal_assignable(&mut self, expected: &Type, found: &Type) -> bool {
    let (
      TypeData::Nominal {
        decl: ed, args: ea, ..
      },
      TypeData::Nominal {
        decl: fd, args: fa, ..
      },
    ) = (expected.data(), found.data())
    else {
      return false;
    };
    if ed != fd {
      return false;
    }
    // `Ref<T>` is a mutable cell (`set`/`update` write a `T`), so
    // its argument is invariant: `Ref<Int>` must not widen to
    // `Ref<Number>`, or `set(1.5)` corrupts the cell.
    let invariant = ed.module == "core" && ed.name == "Ref";
    let (ea, fa) = (ea.clone(), fa.clone());
    ea.len() == fa.len()
      && ea.iter().zip(fa.iter()).all(|(e, f)| {
        let (e, f) = (e.clone(), f.clone());
        if invariant {
          self.invariant_assignable(&e, &f)
        } else {
          self.assignable(&e, &f)
        }
      })
  }

  /// Invariance: `found` fits `expected` and the reverse. The
  /// reverse check is snapshotted so a failed reverse attempt
  /// leaves no bindings behind.
  pub(super) fn invariant_assignable(&mut self, expected: &Type, found: &Type) -> bool {
    self.assignable(expected, found) && self.assignable_snapshot(found, expected)
  }

  pub(super) fn assignable_snapshot(&mut self, expected: &Type, found: &Type) -> bool {
    let saved = self.subs.clone();
    let saved_next = self.next_var;
    let saved_rows = self.row_subs.clone();
    let saved_next_row = self.next_row_var;
    let saved_cache = self.instantiate_row_vars.clone();
    let saved_extra = self.effect_mismatch_extra.clone();
    let saved_extern_vars = self.extern_vars.clone();
    let ok = self.assignable(expected, found);
    if !ok {
      self.subs = saved;
      self.next_var = saved_next;
      self.row_subs = saved_rows;
      self.next_row_var = saved_next_row;
      self.instantiate_row_vars = saved_cache;
      self.effect_mismatch_extra = saved_extra;
      self.extern_vars = saved_extern_vars;
    }
    ok
  }

  pub(super) fn record_assignable(&mut self, expected: &Type, found: &Type) -> bool {
    let (
      TypeData::Record {
        fields: expected_fields,
        ..
      },
      TypeData::Record {
        fields: found_fields,
        tail: found_tail,
      },
    ) = (expected.data(), found.data())
    else {
      return false;
    };
    let (expected_fields, found_fields, found_tail) =
      (expected_fields.clone(), found_fields.clone(), *found_tail);
    let mut missing: Vec<(String, Type)> = Vec::new();
    for (name, expected_ty) in &expected_fields {
      match found_fields
        .iter()
        .find(|(found_name, _)| found_name == name)
      {
        Some((_, found_ty)) => {
          let (expected_ty, found_ty) = (expected_ty.clone(), found_ty.clone());
          if !self.assignable(&expected_ty, &found_ty) {
            return false;
          }
        },
        None => match found_tail {
          RowTail::Var(_) => missing.push((name.clone(), expected_ty.clone())),
          // #42: only an *expected* open tail accepts extra found
          // fields. A found open tail (a `{ a: Int }` parameter)
          // does not possess the missing field, so widening it to a
          // wider record fails, exactly like a closed row.
          RowTail::Open | RowTail::Closed => return false,
        },
      }
    }
    if let RowTail::Var(id) = found_tail
      && !missing.is_empty()
    {
      // Go through `bind_var` so the occurs check runs (a missing
      // field mentioning the tail variable itself must not bind).
      let bound = Type::new(TypeData::Record {
        fields: missing,
        tail: RowTail::Closed,
      });
      if !self.bind_var(id, &bound) {
        return false;
      }
    }
    true
  }

  /// The fields of a nominal struct type, instantiated with its
  /// arguments; `None` for enums and non-nominals. Used for field
  /// access and constructor suggestions only — never for assignability
  /// (ADR-0021: a record is not a struct).
  pub(super) fn nominal_as_record(&mut self, ty: &Type) -> Option<Type> {
    let (decl, args) = match ty.data() {
      TypeData::Nominal { decl, args, .. } => (decl.clone(), args.clone()),
      _ => return None,
    };
    if decl.module == "core" {
      return None;
    }
    let file = togi_db::package_file(self.db, self.package, decl.module.clone())?;
    let tree = togi_hir::module_item_tree(self.db, file);
    let origin = local_decl(&tree, file, &decl.name)?;
    if origin.kind != crate::signatures::DeclKind::Struct {
      return None;
    }
    let fields = struct_fields(self.db, self.package, file, origin.item);
    let inst = self.instantiate_fields(&fields.owner, &fields.generic_params, &args);
    let lowered: Vec<(String, Type)> = fields
      .fields
      .iter()
      .filter_map(|field| {
        field
          .name
          .clone()
          .map(|name| (name, Self::subst_params(&inst, &field.ty)))
      })
      .collect();
    Some(Type::record(lowered))
  }

  /// The props a JSX component tag is checked against: its fields and
  /// whether further props are allowed (an open record parameter).
  /// A single record/struct parameter (`fn Badge(props: Props)` or
  /// `fn Badge(props: { title: String })`) gives the fields directly;
  /// any other parameter list gives one field per named parameter
  /// (`fn Badge(title: String, count: Int)`). `None` when the tag's
  /// type is not a known function (an `Extern`/variable component
  /// stays unchecked, as before).
  pub(super) fn jsx_props_fields(
    &mut self,
    tag_expr: ExprId,
    resolved: &Type,
  ) -> Option<(Vec<(String, Type)>, bool)> {
    let TypeData::Function { params, .. } = resolved.data() else {
      return None;
    };
    if params.is_empty() {
      return Some((Vec::new(), false));
    }
    if params.len() == 1 {
      let param = self.resolve(&params[0]);
      match param.data() {
        TypeData::Record { fields, tail } => {
          return Some((fields.clone(), *tail != RowTail::Closed));
        },
        TypeData::Nominal { .. } => {
          if let Some(record) = self.nominal_as_record(&param)
            && let TypeData::Record { fields, .. } = record.data()
          {
            return Some((fields.clone(), false));
          }
        },
        _ => {},
      }
    }
    let segments = self.path_segments(tag_expr);
    let (sig, _) = self.resolve_callee_signature(&segments)?;
    // An unannotated parameter has no props type to check against
    // (its missing-annotation diagnostic already stands).
    if sig.params.iter().any(|param| param.ty.is_none()) {
      return None;
    }
    let fn_ty = self.instantiate_signature(&sig, None, None, None);
    let sig_params = match fn_ty.data() {
      TypeData::Function { params, .. } => params.clone(),
      _ => Vec::new(),
    };
    let fields = sig
      .params
      .iter()
      .enumerate()
      .map(|(index, param)| {
        let ty = sig_params
          .get(index)
          .cloned()
          .or_else(|| param.ty.clone())
          .unwrap_or_else(|| self.fresh());
        (param.name.clone(), ty)
      })
      .collect();
    Some((fields, false))
  }
}
