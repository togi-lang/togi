use super::{BTreeSet, Checker, EffectApp, EffectRow, RowTail, Type, TypeData};

impl Checker<'_> {
  /// Resolves inference variables (and merged row variables) in `ty`
  /// for a finished result: an unbound variable becomes `Unknown`, an
  /// unbound row variable an open tail.
  pub(super) fn prune(&self, ty: &Type) -> Type {
    self.prune_seen(ty, &mut BTreeSet::new(), true, false)
  }

  /// Like [`Self::prune`] but keeps unbound row variables in
  /// function effects: the stored form of a body result's bindings.
  /// A stored top-level binding is re-instantiated at each use
  /// ([`super::Checker::instantiate_unknown_holes`]), which freshens
  /// each kept row variable (memoized by id, so the outer row and a
  /// callback row sharing one variable stay shared); dropping them
  /// here would silently close an effect-polymorphic alias
  /// (`let myMap = mapEff`) to the pure row. Type variables still
  /// become `Unknown` holes, as in [`Self::prune`].
  pub(super) fn prune_binding(&self, ty: &Type) -> Type {
    self.prune_seen(ty, &mut BTreeSet::new(), true, true)
  }

  /// Like [`Self::prune`] but keeps unbound variables: the working
  /// resolution comparisons bind through.
  pub(super) fn resolve(&self, ty: &Type) -> Type {
    self.prune_seen(ty, &mut BTreeSet::new(), false, false)
  }

  pub(super) fn prune_seen(
    &self,
    ty: &Type,
    seen: &mut BTreeSet<u32>,
    finished: bool,
    keep_row_vars: bool,
  ) -> Type {
    match ty.data() {
      TypeData::Var(id) => {
        if !seen.insert(*id) {
          return Type::unknown();
        }
        if let Some(bound) = self.subs.get(id) {
          let bound = self.prune_seen(bound, seen, finished, keep_row_vars);
          seen.remove(id);
          bound
        } else {
          seen.remove(id);
          if finished {
            Type::unknown()
          } else {
            ty.clone()
          }
        }
      },
      TypeData::Array(elem) => Type::array(self.prune_seen(elem, seen, finished, keep_row_vars)),
      TypeData::Map(key, value) => Type::map(
        self.prune_seen(key, seen, finished, keep_row_vars),
        self.prune_seen(value, seen, finished, keep_row_vars),
      ),
      TypeData::Set(elem) => Type::set(self.prune_seen(elem, seen, finished, keep_row_vars)),
      TypeData::Promise(inner) =>
        Type::promise(self.prune_seen(inner, seen, finished, keep_row_vars)),
      TypeData::Tuple(elems) => Type::tuple(
        elems
          .iter()
          .map(|elem| self.prune_seen(elem, seen, finished, keep_row_vars))
          .collect(),
      ),
      TypeData::Function {
        params,
        ret,
        effects,
      } => self.prune_function(params, ret, effects, seen, finished, keep_row_vars),
      TypeData::Record { fields, tail } =>
        self.prune_record(fields, *tail, seen, finished, keep_row_vars),
      TypeData::Nominal { decl, name, args } => Type::new(TypeData::Nominal {
        decl: decl.clone(),
        name: name.clone(),
        args: args
          .iter()
          .map(|arg| self.prune_seen(arg, seen, finished, keep_row_vars))
          .collect(),
      }),
      TypeData::Union(members) => Type::new(TypeData::Union(
        members
          .iter()
          .map(|member| self.prune_seen(member, seen, finished, keep_row_vars))
          .collect(),
      )),
      _ => ty.clone(),
    }
  }

  pub(super) fn prune_record(
    &self,
    fields: &[(String, Type)],
    tail: RowTail,
    seen: &mut BTreeSet<u32>,
    finished: bool,
    keep_row_vars: bool,
  ) -> Type {
    let mut merged: Vec<(String, Type)> = fields
      .iter()
      .map(|(name, field_ty)| {
        (
          name.clone(),
          self.prune_seen(field_ty, seen, finished, keep_row_vars),
        )
      })
      .collect();
    // A row may have been extended more than once: follow the chain.
    let mut pruned_tail = tail;
    let mut rows: BTreeSet<u32> = BTreeSet::new();
    while let RowTail::Var(id) = pruned_tail {
      let Some(bound) = self.subs.get(&id) else {
        if finished {
          pruned_tail = RowTail::Open;
        }
        break;
      };
      let TypeData::Record {
        fields: bound_fields,
        tail: bound_tail,
      } = bound.data()
      else {
        pruned_tail = RowTail::Open;
        break;
      };
      if !rows.insert(id) {
        pruned_tail = RowTail::Open;
        break;
      }
      for (name, field_ty) in bound_fields {
        if !merged.iter().any(|(existing, _)| existing == name) {
          merged.push((
            name.clone(),
            self.prune_seen(field_ty, seen, finished, keep_row_vars),
          ));
        }
      }
      pruned_tail = *bound_tail;
    }
    Type::new(TypeData::Record {
      fields: merged,
      tail: pruned_tail,
    })
  }

  pub(super) fn prune_function(
    &self,
    params: &[Type],
    ret: &Type,
    effects: &EffectRow,
    seen: &mut BTreeSet<u32>,
    finished: bool,
    keep_row_vars: bool,
  ) -> Type {
    Type::new(TypeData::Function {
      params: params
        .iter()
        .map(|param| self.prune_seen(param, seen, finished, keep_row_vars))
        .collect(),
      ret: Box::new(self.prune_seen(ret, seen, finished, keep_row_vars)),
      effects: if finished && !keep_row_vars {
        self.prune_row(effects)
      } else {
        // Working resolution (and binding storage) keeps row
        // variables convertible: expand bound ones but keep unbound
        // variables in place.
        let resolved = self.resolve_row(effects);
        EffectRow {
          effects: resolved
            .effects
            .iter()
            .map(|app| EffectApp {
              decl: app.decl.clone(),
              name: app.name.clone(),
              args: app
                .args
                .iter()
                .map(|arg| self.prune_seen(arg, seen, finished, keep_row_vars))
                .collect(),
            })
            .collect(),
          vars: resolved.vars.clone(),
        }
      },
    })
  }

  pub(super) fn occurs(&self, id: u32, ty: &Type, depth: usize) -> bool {
    if depth > 64 {
      return true;
    }
    let pruned_ref = ty.clone();
    match pruned_ref.data() {
      TypeData::Var(other) =>
        *other == id
          || self
            .subs
            .get(other)
            .is_some_and(|bound| self.occurs(id, bound, depth + 1)),
      TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
        self.occurs(id, elem, depth + 1),
      TypeData::Map(a, b) => self.occurs(id, a, depth + 1) || self.occurs(id, b, depth + 1),
      TypeData::Tuple(elems) => elems.iter().any(|elem| self.occurs(id, elem, depth + 1)),
      TypeData::Function {
        params,
        ret,
        effects,
      } =>
        params.iter().any(|param| self.occurs(id, param, depth + 1))
          || self.occurs(id, ret, depth + 1)
          || effects
            .effects
            .iter()
            .any(|app| app.args.iter().any(|arg| self.occurs(id, arg, depth + 1))),
      TypeData::Record { fields, .. } => fields
        .iter()
        .any(|(_, field_ty)| self.occurs(id, field_ty, depth + 1)),
      TypeData::Nominal { args, .. } => args.iter().any(|arg| self.occurs(id, arg, depth + 1)),
      TypeData::Union(members) => members
        .iter()
        .any(|member| self.occurs(id, member, depth + 1)),
      _ => false,
    }
  }

  pub(super) fn bind_var(&mut self, id: u32, ty: &Type) -> bool {
    if self.occurs(id, ty, 0) {
      return false;
    }
    self.subs.insert(id, ty.clone());
    true
  }
}
