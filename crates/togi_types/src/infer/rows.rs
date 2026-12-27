use super::{
  BTreeMap,
  BTreeSet,
  Checker,
  DeclKey,
  EffectApp,
  EffectRow,
  EffectVar,
  ExprId,
  FnConvention,
  Type,
};

impl Checker<'_> {
  pub(super) fn fresh(&mut self) -> Type {
    let id = self.next_var;
    self.next_var += 1;
    Type::var(id)
  }

  /// A fresh effect-row inference variable.
  pub(super) const fn fresh_row_var(&mut self) -> u32 {
    let id = self.next_row_var;
    self.next_row_var += 1;
    id
  }

  /// Resolves bound row variables in `row` (recursively, duplicates
  /// collapsed); unbound variables and rigid parameters remain.
  pub(super) fn resolve_row(&self, row: &EffectRow) -> EffectRow {
    self.resolve_row_seen(row, &mut BTreeSet::new())
  }

  pub(super) fn resolve_row_seen(&self, row: &EffectRow, seen: &mut BTreeSet<u32>) -> EffectRow {
    let mut out = EffectRow::empty();
    for app in &row.effects {
      if !out.effects.contains(app) {
        out.effects.push(app.clone());
      }
    }
    for var in &row.vars {
      match var {
        EffectVar::Param { .. } =>
          if !out.vars.contains(var) {
            out.vars.push(var.clone());
          },
        EffectVar::Var(id) => {
          if !seen.insert(*id) {
            continue;
          }
          if let Some(bound) = self.row_subs.get(id).cloned() {
            let merged = self.resolve_row_seen(&bound, seen);
            for app in merged.effects {
              if !out.effects.contains(&app) {
                out.effects.push(app);
              }
            }
            for var in merged.vars {
              if !out.vars.contains(&var) {
                out.vars.push(var);
              }
            }
          } else if !out.vars.contains(var) {
            out.vars.push(var.clone());
          }
          seen.remove(id);
        },
      }
    }
    out
  }

  /// The finished form of a row: bound variables resolved, type
  /// arguments pruned, unbound variables dropped, rigid parameters
  /// kept.
  pub(super) fn prune_row(&self, row: &EffectRow) -> EffectRow {
    let resolved = self.resolve_row(row);
    EffectRow {
      effects: resolved
        .effects
        .iter()
        .map(|app| EffectApp {
          decl: app.decl.clone(),
          name: app.name.clone(),
          args: app.args.iter().map(|arg| self.prune(arg)).collect(),
        })
        .collect(),
      vars: resolved
        .vars
        .iter()
        .filter(|var| matches!(var, EffectVar::Param { .. }))
        .cloned()
        .collect(),
    }
  }

  /// Binds row variable `id` to `row` (which must not contain `id`).
  /// An already-bound variable must accept the new row as well.
  pub(super) fn bind_row_var(&mut self, id: u32, row: &EffectRow) -> bool {
    if self
      .resolve_row(row)
      .vars
      .iter()
      .any(|var| matches!(var, EffectVar::Var(other) if *other == id))
    {
      return false;
    }
    if let Some(existing) = self.row_subs.get(&id).cloned() {
      return self.row_assignable(&existing, row);
    }
    self.row_subs.insert(id, row.clone());
    true
  }

  /// Whether concrete effect `found` fits `expected` (same
  /// declaration, arguments assignable).
  pub(super) fn app_assignable(&mut self, expected: &EffectApp, found: &EffectApp) -> bool {
    expected.decl == found.decl
      && expected.args.len() == found.args.len()
      && expected
        .args
        .iter()
        .zip(&found.args)
        .all(|(expected_arg, found_arg)| {
          let (expected_arg, found_arg) = (expected_arg.clone(), found_arg.clone());
          self.assignable_snapshot(&expected_arg, &found_arg)
        })
  }

  /// Set-based row assignability with a row variable for the open
  /// tail (ADR-0007): every concrete effect of `found` must be named
  /// by `expected` or bound into one of its row variables; a found
  /// row variable binds to what `expected` names beyond `found`; a
  /// found rigid parameter must be named by `expected` or bound into
  /// one of its variables. Extra effects in `expected` are allowed
  /// (a larger declared row).
  pub(super) fn row_assignable(&mut self, expected: &EffectRow, found: &EffectRow) -> bool {
    let exp = self.resolve_row(expected);
    let fnd = self.resolve_row(found);
    let mut remaining: Vec<EffectApp> = Vec::new();
    for app in &fnd.effects {
      if !exp.effects.iter().any(|e| self.app_assignable(e, app)) {
        remaining.push(app.clone());
      }
    }
    let mut exp_vars = exp.vars.clone();
    if !remaining.is_empty() {
      if let Some(position) = exp_vars
        .iter()
        .position(|var| matches!(var, EffectVar::Var(_)))
      {
        let EffectVar::Var(vid) = exp_vars.remove(position) else {
          return false;
        };
        let mut bind = EffectRow {
          effects: remaining,
          vars: Vec::new(),
        };
        bind.vars.extend(fnd.vars);
        bind.vars.extend(exp_vars);
        return self.bind_row_var(vid, &bind);
      }
      return false;
    }
    // Every unmatched rigid parameter: they are all bound into a
    // single expected row variable below (consuming one expected
    // variable per parameter would fail a found row carrying two
    // parameters against one expected variable).
    let unmatched_params: Vec<EffectVar> = fnd
      .vars
      .iter()
      .filter(|var| matches!(var, EffectVar::Param { .. }) && !exp.vars.contains(var))
      .cloned()
      .collect();
    let mut params_bound = false;
    for var in &fnd.vars {
      match var {
        EffectVar::Var(id) => {
          let id = *id;
          let rem_effects: Vec<EffectApp> = exp
            .effects
            .iter()
            .filter(|e| {
              let e = (*e).clone();
              !fnd.effects.iter().any(|f| {
                let f = f.clone();
                self.app_assignable(&e, &f)
              })
            })
            .cloned()
            .collect();
          let bind = EffectRow {
            effects: rem_effects,
            vars: exp.vars.clone(),
          };
          if !self.bind_row_var(id, &bind) {
            return false;
          }
        },
        EffectVar::Param { .. } => {
          if exp.vars.contains(var) || params_bound {
            continue;
          }
          if let Some(position) = exp_vars.iter().position(|v| matches!(v, EffectVar::Var(_))) {
            let EffectVar::Var(vid) = exp_vars.remove(position) else {
              return false;
            };
            params_bound = true;
            let bind = EffectRow {
              effects: Vec::new(),
              vars: unmatched_params.clone(),
            };
            if !self.bind_row_var(vid, &bind) {
              return false;
            }
            continue;
          }
          return false;
        },
      }
    }
    true
  }

  /// The effects (display strings) `found` performs beyond what
  /// `expected` names, for `togi/effect-mismatch` messages.
  pub(super) fn extra_effect_names(
    &mut self,
    expected: &EffectRow,
    found: &EffectRow,
  ) -> Vec<String> {
    let exp = self.resolve_row(expected);
    let fnd = self.resolve_row(found);
    let mut names: Vec<String> = fnd
      .effects
      .iter()
      .filter(|app| !exp.effects.iter().any(|e| self.app_assignable(e, app)))
      .map(EffectApp::display)
      .collect();
    // Canonical order: non-natives first, then Async, then Js.
    let subset = EffectRow {
      effects: fnd
        .effects
        .iter()
        .filter(|app| names.contains(&app.display()))
        .cloned()
        .collect(),
      vars: Vec::new(),
    };
    names = subset
      .sorted_effects()
      .iter()
      .map(EffectApp::display)
      .collect();
    for var in &fnd.vars {
      if let EffectVar::Param { name, .. } = var
        && !exp.vars.contains(var)
      {
        names.push(name.clone());
      }
    }
    names
  }

  /// Performs one concrete effect in the current frame, unless an
  /// enclosing `handle` in this frame handles its declaration.
  pub(super) fn add_effect(&mut self, app: EffectApp, at: ExprId) {
    // ADR-0016: while an `fn` handler clause body is inferred, record
    // effects performed directly in its frame (even ones an enclosing
    // `handle` handles, which never reach the frame's row), tagged
    // with whether a `handle` inside the clause handled them.
    let depth = self.effect_frames.len();
    if depth > 0 && !self.fn_clause_trackers.is_empty() {
      let mut records: Vec<(usize, bool)> = Vec::new();
      for (index, tracker) in self.fn_clause_trackers.iter().enumerate() {
        if tracker.frame_depth != depth {
          continue;
        }
        let handled_inner = self.effect_frames.last().is_some_and(|frame| {
          frame
            .handled
            .get(tracker.handled_len ..)
            .is_some_and(|sets| sets.iter().any(|handled| handled.contains(&app.decl)))
        });
        records.push((index, handled_inner));
      }
      for (index, handled_inner) in records {
        self.fn_clause_trackers[index]
          .performed
          .push((app.clone(), handled_inner));
      }
    }
    let Some(frame) = self.effect_frames.last_mut() else {
      return;
    };
    if frame
      .handled
      .iter()
      .any(|handled| handled.contains(&app.decl))
    {
      return;
    }
    frame.performed_at.entry(app.decl.clone()).or_insert(at);
    if !frame.effects.contains(&app) {
      frame.effects.push(app);
    }
  }

  /// Performs a whole (instantiated) row in the current frame.
  pub(super) fn add_row(&mut self, row: &EffectRow, at: ExprId) {
    let resolved = self.resolve_row(row);
    for app in resolved.effects {
      self.add_effect(app, at);
    }
    let depth = self.effect_frames.len();
    for tracker in &mut self.fn_clause_trackers {
      if tracker.frame_depth != depth {
        continue;
      }
      let inner: BTreeSet<DeclKey> = self
        .effect_frames
        .last()
        .and_then(|frame| frame.handled.get(tracker.handled_len ..))
        .unwrap_or_default()
        .iter()
        .flatten()
        .cloned()
        .collect();
      for var in &resolved.vars {
        tracker.performed_vars.push((var.clone(), inner.clone()));
      }
    }
    if let Some(frame) = self.effect_frames.last_mut() {
      for var in resolved.vars {
        if !frame.vars.contains(&var) {
          frame.vars.push(var);
        }
      }
    }
  }

  /// Whether `found` fits `expected` once its definite `Async`
  /// effect is dropped (an `Async` function value crossing where a
  /// `Promise` return is expected performs no `Async` in the
  /// caller). Row-variable bindings made by a failed attempt are
  /// rolled back.
  pub(super) fn row_assignable_after_dropping_async(
    &mut self,
    expected: &EffectRow,
    found: &EffectRow,
  ) -> bool {
    let saved_rows = self.row_subs.clone();
    let saved_next = self.next_row_var;
    let resolved = self.resolve_row(found);
    let async_decl = DeclKey::core("Async");
    let stripped = EffectRow {
      effects: resolved
        .effects
        .iter()
        .filter(|app| app.decl != async_decl)
        .cloned()
        .collect(),
      vars: resolved.vars.clone(),
    };
    let ok = self.row_assignable(expected, &stripped);
    if !ok {
      self.row_subs = saved_rows;
      self.next_row_var = saved_next;
    }
    ok
  }

  /// Whether `row` definitely contains `Async` (named concretely,
  /// not only through a variable).
  pub(super) fn row_definitely_async(&self, row: &EffectRow) -> bool {
    let async_decl = DeclKey::core("Async");
    self.resolve_row(row).contains_decl(&async_decl)
  }

  /// Whether the recorded call `call_id` definitely performs `Async`.
  pub(super) fn call_definitely_async(&self, call_id: ExprId) -> bool {
    self
      .call_rows
      .get(&call_id)
      .is_some_and(|row| self.row_definitely_async(row))
  }

  /// The calling convention of `row` after solving (ADR-0007):
  /// concrete `Async`/`ctl` bits, plus `enclosing` when a rigid
  /// effect parameter remains. Unbound inference variables (after
  /// resolution) are unconstrained and record as plain.
  pub(super) fn convention_of_row(&self, row: &EffectRow) -> FnConvention {
    let resolved = self.resolve_row(row);
    FnConvention {
      is_async: resolved
        .effects
        .iter()
        .any(|app| app.is_native() && app.name == "Async"),
      is_ctl: resolved
        .effects
        .iter()
        .any(|app| crate::signatures::effect_has_ctl(self.db, self.package, &app.decl)),
      enclosing: resolved
        .vars
        .iter()
        .any(|var| matches!(var, EffectVar::Param { .. })),
    }
  }

  /// Whether `row` needs the evidence argument (ADR-0007): a
  /// handled (non-native) effect or a remaining row variable.
  pub(super) fn row_needs_evidence_of(&self, row: &EffectRow) -> bool {
    let resolved = self.resolve_row(row);
    resolved.effects.iter().any(|app| !app.is_native()) || !resolved.vars.is_empty()
  }

  /// Instantiates a declared row for a use: type arguments are
  /// substituted from `map`, and rigid effect parameters owned by
  /// `owners` become fresh row variables of this checker (one
  /// variable per parameter within the instantiation, via
  /// `instantiate_row_vars`).
  pub(super) fn instantiate_effect_row(
    &mut self,
    row: &EffectRow,
    owners: &[String],
    map: &BTreeMap<(String, u32), Type>,
  ) -> EffectRow {
    EffectRow {
      effects: row
        .effects
        .iter()
        .map(|app| EffectApp {
          decl: app.decl.clone(),
          name: app.name.clone(),
          args: app
            .args
            .iter()
            .map(|arg| Self::subst_params(map, arg))
            .collect(),
        })
        .collect(),
      vars: row
        .vars
        .iter()
        .map(|var| match var {
          EffectVar::Param { owner, index, name } if owners.contains(owner) => {
            let key = (owner.clone(), *index);
            let vid = if let Some(existing) = self.instantiate_row_vars.get(&key) {
              *existing
            } else {
              let fresh = self.fresh_row_var();
              self.instantiate_row_vars.insert(key, fresh);
              fresh
            };
            EffectVar::Var(vid)
          },
          other => other.clone(),
        })
        .collect(),
    }
  }
}
