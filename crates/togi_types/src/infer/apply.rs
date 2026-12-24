use togi_db::{ASSIGN_TO_IMMUTABLE_CODE, MUTABLE_CAPTURE_CODE};

use super::{
  ArgContext,
  ArgRef,
  BTreeMap,
  BTreeSet,
  BindingFacts,
  Body,
  Checker,
  DeclKey,
  EFFECT_MISMATCH_CODE,
  EffectOriginKind,
  EffectRow,
  Expr,
  ExprId,
  ExternProvenance,
  FactsMap,
  HirTypeId,
  IssueAt,
  Item,
  ItemId,
  Pattern,
  PatternId,
  ResolvedPattern,
  Scope,
  SourceFile,
  Statement,
  TYPE_MISMATCH_CODE,
  TaintSlot,
  Type,
  TypeData,
  TypeIssue,
  contains_unknown,
  expr::JsConversion,
  fn_effect_row,
  fn_return_type,
  is_pure_extern_callee,
  item_signature,
  native_js_app,
  selectors::{SelectorValue, apply_selector, pattern_bind_selectors},
};

/// Must-analysis merge for one must-fact across boundary
/// snapshots: the value survives only when every snapshot agrees
/// on it (`None`/absent counts as a value here, so a fact decided
/// in only one branch drops to no-evidence rather than leaking
/// the branch's decision onto paths that never took it).
fn must_agree<T: Clone + PartialEq>(values: impl Iterator<Item = Option<T>>) -> Option<T> {
  let mut values = values;
  let first = values.next()?;
  if values.all(|value| value == first) {
    first
  } else {
    None
  }
}

impl Checker<'_> {
  /// Resolves a turbofish call (`id::<String>(…)`) to its function's
  /// signature with the written type arguments pinned. `None` when the
  /// callee is no plain (local or imported) function — the generic
  /// path then applies (methods on nominal types arrive in ticket 05).
  pub(super) fn apply_turbofish(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    arg_refs: &[ArgRef],
    type_args: &[HirTypeId],
  ) -> Option<Type> {
    let segments = self.path_segments(callee);
    let (sig, origin_item) = self.resolve_callee_signature(&segments)?;
    if type_args.len() != sig.generic_params.len() {
      let expected = sig.generic_params.len();
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "expected {expected} type argument{}, found {}",
          if expected == 1 { "" } else { "s" },
          type_args.len()
        ),
        IssueAt::Expr(call_id),
      ));
      return None;
    }
    let given: Vec<Type> = type_args
      .iter()
      .map(|id| self.body_type(*id, false, IssueAt::Expr(call_id)))
      .collect();
    let inferred_ret = origin_item.and_then(|(origin_file, item)| {
      if sig.return_type.is_some() {
        None
      } else {
        fn_return_type(self.db, self.package, origin_file, item)
          .filter(|ret| !contains_unknown(ret))
      }
    });
    let row = origin_item.and_then(|(origin_file, item)| {
      if sig.effects.is_some() {
        None
      } else {
        Some(fn_effect_row(self.db, self.package, origin_file, item))
      }
    });
    let fn_ty = self.instantiate_signature(&sig, inferred_ret.as_ref(), row.as_ref(), Some(&given));
    self.expr_types.insert(callee, fn_ty.clone());
    let context = ArgContext::from_signature(&sig, sig.name.clone());
    Some(self.apply_function(call_id, callee, &fn_ty, arg_refs, Some(&context)))
  }

  /// The signature a plain callee path names: a same-module function
  /// (with its item, for inferred returns), an imported function, or a
  /// namespace-qualified imported function. A locally bound name
  /// shadows all of these and resolves to `None`.
  pub(super) fn resolve_callee_signature(
    &self,
    segments: &[String],
  ) -> Option<(crate::signatures::FnSignature, Option<(SourceFile, ItemId)>)> {
    let first = segments.first()?;
    if self.scopes.iter().any(|scope| scope.contains_key(first)) {
      return None;
    }
    match segments {
      [name] => {
        for item in &self.tree.items {
          if let Item::Function(fn_item) = item
            && fn_item.name == *name
            && !fn_item.is_method()
          {
            let sig = item_signature(self.db, self.package, self.file, fn_item.id);
            return Some((sig, Some((self.file, fn_item.id))));
          }
        }
        self.imported_signature(name)
      },
      [namespace, exported] => {
        let module = crate::signatures::namespace_module(
          self.db,
          self.package,
          &self.tree,
          self.file,
          namespace,
        )?;
        let (origin_file, origin_name) = crate::signatures::export_origin(
          self.db,
          self.package,
          module,
          exported,
          &mut BTreeSet::new(),
        )?;
        let origin_tree = togi_hir::module_item_tree(self.db, origin_file);
        for item in &origin_tree.items {
          if let Item::Function(fn_item) = item
            && fn_item.name == origin_name
            && !fn_item.is_method()
          {
            let sig = item_signature(self.db, self.package, origin_file, fn_item.id);
            return Some((sig, Some((origin_file, fn_item.id))));
          }
        }
        None
      },
      _ => None,
    }
  }

  /// Gates a mutating collection call (`xs.push(…)`, `m.set(…)`,
  /// `s.add(…)`, ADR-0024) on its receiver binding: a plain name
  /// bound without `let mut` (an immutable `let`, a parameter, …)
  /// is `togi/assign-to-immutable`. A tabled member's function type
  /// is then applied leniently, exactly as the built-in path did;
  /// untabled mutating names keep the ordinary `apply_function`
  /// handling (`None` here). Non-name receivers and receivers whose
  /// mutability this checker cannot see (module bindings, imports)
  /// are not gated.
  pub(super) fn apply_mutating_collection_call(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    callee_ty: &Type,
    arg_refs: &[ArgRef],
  ) -> Option<Type> {
    let Expr::Member { object, name } = self.body.exprs.get(callee.index())?.clone() else {
      return None;
    };
    let receiver_ty = self.expr_types.get(&object)?.clone();
    if !self.mutating_collection_method(&receiver_ty, &name) {
      return None;
    }
    // ADR-0024: a `JsArray`/`JsMap` is a live JavaScript reference —
    // mutating it through any holder (immutable binding, computed
    // receiver, closure capture) is allowed, but the call performs
    // `Js`, so the enclosing declaration must write `with Js` (the
    // declared-row check then rejects a missing row).
    let pruned_receiver = self.resolve(&receiver_ty);
    if pruned_receiver.is_js_array() || pruned_receiver.is_js_map() {
      self.add_effect(native_js_app(), object);
      self.trace_native(call_id, EffectOriginKind::ExternCall, callee, native_js_app);
    } else {
      match self.body.exprs.get(object.index())?.clone() {
        Expr::Name(receiver) => match self.binding_mutable(&receiver, object) {
          Some(false) => {
            self.issues.push(TypeIssue::new(
              ASSIGN_TO_IMMUTABLE_CODE,
              format!(
                "cannot call mutating method `{name}` on immutable binding `{receiver}`; \
               declare it with `let mut`"
              ),
              IssueAt::Expr(object),
            ));
          },
          // ADR-0006: a closure cannot capture a `let mut` binding
          // mutably, so `xs.push(…)` inside a closure over an outer
          // `let mut xs` is a mutable-capture error.
          Some(true) if self.is_mutable_capture(&receiver, object) => {
            self.issues.push(TypeIssue::new(
              MUTABLE_CAPTURE_CODE,
              format!(
                "cannot call mutating method `{name}` on `{receiver}` inside a closure \
               because it is a `let mut` binding declared outside the closure; \
               return the new value, or keep the state outside the closure \
               (hint: for shared mutable state across closures, use an immutable \
               `Ref::new(...)` cell and mutate it with `set`/`update`)"
              ),
              IssueAt::Expr(object),
            ));
          },
          _ => {},
        },
        // R2-4: a mutating call on a computed receiver (`a[0].push(2)`,
        // `r.items.push(2)`) would mutate through a shallow copy and
        // leak to aliases; only a `let mut` binding may be mutated.
        Expr::Index { .. } | Expr::Member { .. } => {
          self.issues.push(TypeIssue::new(
            ASSIGN_TO_IMMUTABLE_CODE,
            format!(
              "cannot call mutating method `{name}` on a non-binding receiver; \
             bind it with `let mut` first"
            ),
            IssueAt::Expr(object),
          ));
        },
        _ => {},
      }
    }
    match self.resolve(callee_ty).data().clone() {
      TypeData::Function { .. } => Some(self.apply_builtin_member(call_id, callee_ty, arg_refs)),
      _ => None,
    }
  }

  /// Pushes a scope together with its mutability-tracking mark
  /// (R2-4): bindings recorded before this push belong to outer
  /// scopes, and bindings recorded inside are dead once it pops.
  pub(super) fn push_tracked_scope(&mut self) {
    self.scopes.push(Scope::default());
    self.scope_binding_marks.push(self.bindings.len());
    self.owned_scope_depths.push(self.scopes.len());
  }

  /// Pops a tracked scope (see [`Self::push_tracked_scope`]).
  pub(super) fn pop_tracked_scope(&mut self) {
    self.scopes.pop();
    self.owned_scope_depths.pop();
    if let Some(mark) = self.scope_binding_marks.pop() {
      self.dead_binding_ranges.push((mark, self.bindings.len()));
    }
  }

  /// Whether binding index `index` was recorded inside a tracked
  /// scope that has since exited.
  fn binding_is_dead(&self, index: usize) -> bool {
    self
      .dead_binding_ranges
      .iter()
      .any(|(start, end)| index >= *start && index < *end)
  }

  /// The unchecked conversion kind `name` is tainted with, when
  /// its current binding was recorded from an `unsafe`-wrapped
  /// `fromJsUnchecked` value (ADR-0024): the latest live binding
  /// in the innermost scope frame holding `name` decides, so a
  /// later non-tainted `let` shadowing the name clears the taint
  /// and an exited tracked scope contributes nothing. A name held
  /// only by an untracked (closure/handler parameter) frame is a
  /// parameter, never tainted.
  pub(super) fn unsafe_tainted_kind(&self, name: &str) -> Option<JsConversion> {
    self.slot_taint_of_name(name, None)
  }

  /// The taint of one slot of `name`'s current binding: the whole
  /// binding's taint, or (when `slot` is given) that named-field /
  /// indexed slot's taint. A name no live scope frame binds falls
  /// back to its module-level binding taint (whole-slot only).
  fn slot_taint_of_name(&self, name: &str, slot: Option<&TaintSlot>) -> Option<JsConversion> {
    let (found, index) = self.live_binding_scan(name);
    if !found {
      return self.module_binding_taint(name);
    }
    let index = index?;
    let facts = self.binding_facts.get(&index)?;
    facts
      .taint
      .get(&TaintSlot::Whole)
      .copied()
      .or_else(|| slot.and_then(|slot| facts.taint.get(slot).copied()))
  }

  /// A snapshot of all binding facts, saved at a conditional
  /// boundary so branch ends can be merged back.
  pub(super) fn facts_snapshot(&self) -> FactsMap {
    self.binding_facts.clone()
  }

  /// Restores a facts snapshot wholesale.
  pub(super) fn restore_facts(&mut self, snapshot: FactsMap) {
    self.binding_facts = snapshot;
  }

  /// Restores the merge of `snapshots`, per field: taint and
  /// fn-alias are may-facts (a slot is present after the boundary
  /// when it was present before it or at the end of any branch
  /// that ran; first snapshot wins a slot), while genuine-extern
  /// evidence and dep provenance are must-facts (they survive
  /// only when every snapshot agrees, else they drop to
  /// no-evidence: genuine then falls back to root-name evidence,
  /// provenance yields no `.d.ts` verdict, both conservative for
  /// the gates they feed).
  pub(super) fn restore_merged_facts(&mut self, snapshots: &[FactsMap]) {
    let mut merged: FactsMap = FactsMap::new();
    let mut indices: BTreeSet<usize> = BTreeSet::new();
    for snapshot in snapshots {
      indices.extend(snapshot.keys().copied());
    }
    for index in indices {
      let mut facts = BindingFacts::default();
      for snapshot in snapshots {
        if let Some(snapshot_facts) = snapshot.get(&index) {
          for (slot, kind) in &snapshot_facts.taint {
            facts.taint.entry(slot.clone()).or_insert(*kind);
          }
          for (slot, item) in &snapshot_facts.fn_alias {
            facts.fn_alias.entry(slot.clone()).or_insert(*item);
          }
        }
      }
      facts.genuine = must_agree(
        snapshots
          .iter()
          .map(|snapshot| snapshot.get(&index).and_then(|f| f.genuine)),
      );
      facts.provenance = must_agree(
        snapshots
          .iter()
          .map(|snapshot| snapshot.get(&index).and_then(|f| f.provenance.clone())),
      );
      if !facts.is_empty() {
        merged.insert(index, facts);
      }
    }
    self.binding_facts = merged;
  }

  /// Sets (or, for `None`, clears) one slot of one binding.
  fn set_slot_taint(&mut self, index: usize, slot: TaintSlot, kind: Option<JsConversion>) {
    match kind {
      Some(kind) => {
        self
          .binding_facts
          .entry(index)
          .or_default()
          .taint
          .insert(slot, kind);
      },
      None =>
        if let Some(facts) = self.binding_facts.get_mut(&index) {
          facts.taint.remove(&slot);
        },
    }
  }

  /// The single slot-path derivation for every member/index
  /// callee, store and read: `(root expression, from-root hops in
  /// root-to-leaf order, index expressions along the chain)`.
  /// Reads and writes both key slots by the hop nearest the root
  /// (see `chain_root_slot`), so a multi-hop store (`o.a.b = …`)
  /// and a multi-hop read (`o.a.b(…)`) always agree on the slot.
  /// This is the one place chain shape is interpreted for taint.
  fn chain_path(&self, id: ExprId) -> Option<(ExprId, Vec<TaintSlot>, Vec<ExprId>)> {
    let mut hops: Vec<TaintSlot> = Vec::new();
    let mut index_exprs: Vec<ExprId> = Vec::new();
    let mut cur = id;
    for _ in 0 .. 64 {
      match self.body.exprs.get(cur.index())?.clone() {
        Expr::Member { object, name } => {
          hops.push(TaintSlot::Field(name));
          cur = object;
        },
        Expr::Index { object, index } => {
          hops.push(TaintSlot::Index);
          index_exprs.push(index);
          cur = object;
        },
        _ => {
          hops.reverse();
          return Some((cur, hops, index_exprs));
        },
      }
    }
    None
  }

  /// The root binding name and from-root slot under a
  /// member/index chain: `(root, slot, single_hop)` where the
  /// slot is the hop nearest the root (the whole chain's taint
  /// is conservatively attributed there), or `Index` for a plain
  /// name (an element store/call on the binding itself).
  fn chain_root_slot(&self, target: ExprId) -> Option<(String, TaintSlot, bool)> {
    let (root_expr, hops, _) = self.chain_path(target)?;
    let Expr::Name(name) = self.body.exprs.get(root_expr.index())?.clone() else {
      return None;
    };
    let single = hops.len() == 1;
    let slot = hops.first().cloned().unwrap_or(TaintSlot::Index);
    Some((name, slot, single))
  }

  /// The taint of a member/index chain expression: the slot
  /// nearest its root name binding (whole-binding taint also
  /// counts) — the same slot a store through this chain writes —
  /// an index expression's own taint, or — for a computed root —
  /// the root expression's taint.
  pub(super) fn chain_taint(&mut self, id: ExprId, depth: usize) -> Option<JsConversion> {
    if depth > 256 {
      return None;
    }
    let Some((root_expr, hops, index_exprs)) = self.chain_path(id) else {
      return self.unsafe_taint_in(id, false, depth + 1);
    };
    let slot = hops.first();
    let root_taint = match self.body.exprs.get(root_expr.index()).cloned() {
      Some(Expr::Name(root)) => self.slot_taint_of_name(&root, slot),
      _ => self.unsafe_taint_in(root_expr, false, depth + 1),
    };
    root_taint.or_else(|| {
      index_exprs
        .iter()
        .find_map(|index| self.unsafe_taint_in(*index, false, depth + 1))
    })
  }

  /// The shared transfer read: the unchecked-conversion taint an
  /// expression's value carries, decided against the bindings in
  /// effect now. Every transfer site (let, assignment,
  /// destructuring, pattern subject, container read, call result)
  /// flows through this / `value_taint_entries` / the cross-body
  /// scan counterparts, never ad-hoc slot logic.
  pub(super) fn transfer_taint(&mut self, id: ExprId) -> Option<JsConversion> {
    self.unsafe_taint_in(id, false, 0)
  }

  /// The taint entries a value carries into a binding it is
  /// stored in, slot by slot: a record literal taints only its
  /// tainted fields, an array/tuple literal its indexed slot, a
  /// name copy mirrors the source binding's slots, a member/index
  /// read takes the slot it read, and anything else (a call
  /// result, a closure, a block) taints the whole binding.
  pub(super) fn value_taint_entries(&mut self, value: ExprId) -> Vec<(TaintSlot, JsConversion)> {
    self.value_taint_entries_in(value, false, 0)
  }

  fn value_taint_entries_in(
    &mut self,
    value: ExprId,
    in_unsafe: bool,
    depth: usize,
  ) -> Vec<(TaintSlot, JsConversion)> {
    let whole = |this: &mut Self| {
      this
        .unsafe_taint_in(value, in_unsafe, 0)
        .map_or_else(Vec::new, |kind| vec![(TaintSlot::Whole, kind)])
    };
    if depth > 64 {
      return whole(self);
    }
    match self.body.exprs.get(value.index()).cloned() {
      Some(Expr::Unsafe(inner)) => self.value_taint_entries_in(inner, true, depth + 1),
      Some(Expr::Block {
        statements,
        tail: Some(tail),
      }) if statements.is_empty() => self.value_taint_entries_in(tail, in_unsafe, depth + 1),
      Some(Expr::Record { fields }) => {
        let mut entries = Vec::new();
        for field in &fields {
          match field {
            togi_hir::RecordField::Field {
              key,
              value: field_value,
            } =>
              if let Some(kind) = self.unsafe_taint_in(*field_value, in_unsafe, 0) {
                entries.push((TaintSlot::Field(key.clone()), kind));
              },
            togi_hir::RecordField::Spread(spread) => {
              if let Some(kind) = self.unsafe_taint_in(*spread, in_unsafe, 0) {
                entries.push((TaintSlot::Whole, kind));
              }
            },
          }
        }
        entries
      },
      Some(Expr::Array(elems) | Expr::Tuple(elems)) => elems
        .iter()
        .find_map(|elem| self.unsafe_taint_in(*elem, in_unsafe, 0))
        .map_or_else(Vec::new, |kind| vec![(TaintSlot::Index, kind)]),
      Some(Expr::Name(name)) => {
        let (found, index) = self.live_binding_scan(&name);
        match (found, index) {
          (true, Some(source)) => self
            .binding_facts
            .get(&source)
            .map_or_else(Vec::new, |facts| {
              facts
                .taint
                .iter()
                .map(|(slot, kind)| (slot.clone(), *kind))
                .collect()
            }),
          (true, None) => Vec::new(),
          (false, _) => self
            .module_binding_taint(&name)
            .map_or_else(Vec::new, |kind| vec![(TaintSlot::Whole, kind)]),
        }
      },
      Some(Expr::Member { .. } | Expr::Index { .. }) => self
        .chain_taint(value, depth)
        .map_or_else(Vec::new, |kind| vec![(TaintSlot::Whole, kind)]),
      _ => whole(self),
    }
  }

  /// Whether `pattern` binds its subject whole (a plain name),
  /// as opposed to destructuring it: a resolved constructor
  /// pattern is not a plain bind even when written as one name.
  fn pattern_is_plain_bind(&self, pattern: PatternId) -> bool {
    match self.body.patterns.get(pattern.index()) {
      Some(Pattern::Bind { .. } | Pattern::Identifier { .. }) => !matches!(
        self.resolved_patterns.get(&pattern),
        Some(ResolvedPattern::Constructor(_))
      ),
      _ => false,
    }
  }

  /// The bindings recorded at/after `before` for `pattern`, each
  /// with its selectors (consumed in `pattern_names` order).
  fn bound_pattern_selectors(
    &self,
    pattern: PatternId,
    before: usize,
  ) -> Vec<(usize, String, Vec<Vec<TaintSlot>>)> {
    let mut selectors: Vec<(String, Vec<Vec<TaintSlot>>)> =
      pattern_bind_selectors(&self.body, pattern, &|id, pat| {
        matches!(
          self.resolved_patterns.get(&id),
          Some(ResolvedPattern::Constructor(_))
        ) && matches!(pat, Pattern::Bind { .. } | Pattern::Identifier { .. })
      })
      .into_iter()
      .rev()
      .collect();
    let mut out = Vec::new();
    for (index, (bound, _, _)) in self.bindings.iter().enumerate().skip(before) {
      if let Some(position) = selectors.iter().rposition(|(name, _)| name == bound) {
        let (_, selector) = selectors.remove(position);
        out.push((index, bound.clone(), selector));
      }
    }
    out
  }

  /// Applies every transferred fact to the bindings `pattern`
  /// just recorded at/after `before`: source taint `taint_entries`
  /// and fn-alias `alias_entries` slot-wise (a plain bind copies
  /// the entries slot-for-slot so later member/index reads stay
  /// field-sensitive; a destructuring bind takes the entry that
  /// reaches its selector as its own `Whole` taint/alias, so a
  /// plain name read (`g(a)`) is caught), plus the precomputed
  /// genuine-extern evidence and dep provenance per bound name.
  /// Absence of positive genuine evidence is recorded as `false`
  /// (not genuine), never left to a default-allow fallback; a
  /// binding without provenance carries none.
  pub(super) fn apply_pattern_facts(
    &mut self,
    pattern: PatternId,
    taint_entries: &[(TaintSlot, JsConversion)],
    alias_entries: &[(TaintSlot, ItemId)],
    genuines: &[(String, bool)],
    provenances: &[(String, Option<ExternProvenance>)],
    before: usize,
  ) {
    let bound = self.bound_pattern_selectors(pattern, before);
    let plain = self.pattern_is_plain_bind(pattern);
    self.apply_bound_facts(
      &bound,
      plain,
      taint_entries,
      alias_entries,
      genuines,
      provenances,
      before,
    );
  }

  /// The name-based counterpart of [`Self::apply_pattern_facts`]
  /// for a plain parameter bound by name with no pattern arena
  /// entry (handler clause parameters, U5 (a)): the binding(s)
  /// recorded at/after `before` under `name` take the entries
  /// slot-for-slot (plain-bind semantics), plus the single
  /// genuine-extern decision and dep provenance.
  pub(super) fn apply_name_facts(
    &mut self,
    name: &str,
    taint_entries: &[(TaintSlot, JsConversion)],
    alias_entries: &[(TaintSlot, ItemId)],
    genuine: bool,
    prov: Option<ExternProvenance>,
    before: usize,
  ) {
    let bound: Vec<(usize, String, Vec<Vec<TaintSlot>>)> = self
      .bindings
      .iter()
      .enumerate()
      .skip(before)
      .filter(|(_, (bound_name, _, _))| bound_name == name)
      .map(|(index, (bound_name, _, _))| (index, bound_name.clone(), Vec::new()))
      .collect();
    self.apply_bound_facts(
      &bound,
      true,
      taint_entries,
      alias_entries,
      &[(name.to_owned(), genuine)],
      &[(name.to_owned(), prov)],
      before,
    );
  }

  #[allow(
    clippy::too_many_arguments,
    reason = "the unified writer core takes every transferred fact kind"
  )]
  fn apply_bound_facts(
    &mut self,
    bound: &[(usize, String, Vec<Vec<TaintSlot>>)],
    plain: bool,
    taint_entries: &[(TaintSlot, JsConversion)],
    alias_entries: &[(TaintSlot, ItemId)],
    genuines: &[(String, bool)],
    provenances: &[(String, Option<ExternProvenance>)],
    before: usize,
  ) {
    if plain {
      for (index, _, _) in bound {
        for (slot, kind) in taint_entries {
          self
            .binding_facts
            .entry(*index)
            .or_default()
            .taint
            .insert(slot.clone(), *kind);
        }
        for (slot, item) in alias_entries {
          self
            .binding_facts
            .entry(*index)
            .or_default()
            .fn_alias
            .insert(slot.clone(), *item);
        }
      }
    } else {
      for (index, name, selectors) in bound {
        for (slot, kind) in taint_entries {
          // May-analysis: any alternative's selector reaching the
          // tainted entry taints the shared binding.
          if selectors.iter().any(|selector| {
            apply_selector(EntryReach::new(name, slot), selector).is_some_and(|reach| reach.reached)
          }) {
            self
              .binding_facts
              .entry(*index)
              .or_default()
              .taint
              .insert(TaintSlot::Whole, *kind);
          }
        }
        for (slot, item) in alias_entries {
          if selectors.iter().any(|selector| {
            apply_selector(EntryReach::new(name, slot), selector).is_some_and(|reach| reach.reached)
          }) {
            self
              .binding_facts
              .entry(*index)
              .or_default()
              .fn_alias
              .insert(TaintSlot::Whole, *item);
          }
        }
      }
    }
    let mut pending_genuine: Vec<(String, bool)> = genuines.to_vec();
    let mut pending_prov: Vec<(String, Option<ExternProvenance>)> = provenances.to_vec();
    for (index, (bound_name, _, _)) in self.bindings.iter().enumerate().skip(before) {
      if let Some(position) = pending_genuine
        .iter()
        .rposition(|(name, _)| name == bound_name)
      {
        let (_, genuine) = pending_genuine.remove(position);
        self.binding_facts.entry(index).or_default().genuine = Some(genuine);
      }
      if let Some(position) = pending_prov
        .iter()
        .rposition(|(name, _)| name == bound_name)
      {
        let (_, prov) = pending_prov.remove(position);
        let facts = self.binding_facts.entry(index).or_default();
        facts.provenance = prov;
      }
    }
  }

  /// The same-module function declaration `name`, when no
  /// module-level `let` shadows it.
  pub(super) fn module_fn_item(&self, name: &str) -> Option<ItemId> {
    if self.module_let_binds(name) {
      return None;
    }
    for item in &self.tree.items {
      if let Item::Function(fn_item) = item
        && fn_item.name == name
        && !fn_item.is_method()
      {
        return Some(fn_item.id);
      }
    }
    None
  }

  /// The same-module function a reference expression denotes:
  /// a direct declaration name, a local alias recorded for the
  /// binding/slot it reads, or a field/element of a record/array
  /// literal holding the declaration. `None` for anything with
  /// no such positive evidence.
  pub(super) fn fn_alias_of_expr(&self, id: ExprId) -> Option<ItemId> {
    self.fn_alias_of_expr_depth(id, 0)
  }

  fn fn_alias_of_expr_depth(&self, id: ExprId, depth: usize) -> Option<ItemId> {
    if depth > 64 {
      return None;
    }
    match self.body.exprs.get(id.index())?.clone() {
      Expr::Name(name) => {
        let (found, index) = self.live_binding_scan(&name);
        if found {
          let index = index?;
          return self
            .binding_facts
            .get(&index)
            .and_then(|facts| facts.fn_alias.get(&TaintSlot::Whole).copied());
        }
        self.module_fn_item(&name)
      },
      Expr::Unsafe(inner) => self.fn_alias_of_expr_depth(inner, depth + 1),
      Expr::Block {
        tail: Some(tail), ..
      } => self.fn_alias_of_expr_depth(tail, depth + 1),
      Expr::Member { object, name } => {
        if let Some(item) = self.fn_alias_of_chain_slot(id) {
          return Some(item);
        }
        match self.body.exprs.get(object.index())?.clone() {
          Expr::Record { fields } => fields.iter().find_map(|field| match field {
            togi_hir::RecordField::Field { key, value } if key == &name =>
              self.fn_alias_of_expr_depth(*value, depth + 1),
            _ => None,
          }),
          _ => None,
        }
      },
      Expr::Index { object, .. } => {
        if let Some(item) = self.fn_alias_of_chain_slot(id) {
          return Some(item);
        }
        match self.body.exprs.get(object.index())?.clone() {
          Expr::Array(elems) | Expr::Tuple(elems) => elems
            .iter()
            .find_map(|elem| self.fn_alias_of_expr_depth(*elem, depth + 1)),
          _ => None,
        }
      },
      _ => None,
    }
  }

  /// The alias recorded at the from-root slot a member/index
  /// chain reads (the unified slot of `chain_root_slot`).
  fn fn_alias_of_chain_slot(&self, id: ExprId) -> Option<ItemId> {
    let (root, slot, _) = self.chain_root_slot(id)?;
    let (found, index) = self.live_binding_scan(&root);
    if !found {
      return None;
    }
    let index = index?;
    let facts = self.binding_facts.get(&index)?;
    facts
      .fn_alias
      .get(&slot)
      .copied()
      .or_else(|| facts.fn_alias.get(&TaintSlot::Whole).copied())
  }

  /// The fn-alias entries a value carries into a binding, slot
  /// by slot — the alias counterpart of `value_taint_entries`.
  pub(super) fn fn_alias_entries(&self, value: ExprId) -> Vec<(TaintSlot, ItemId)> {
    self.fn_alias_entries_depth(value, 0)
  }

  fn fn_alias_entries_depth(&self, value: ExprId, depth: usize) -> Vec<(TaintSlot, ItemId)> {
    if depth > 64 {
      return Vec::new();
    }
    match self.body.exprs.get(value.index()).cloned() {
      Some(Expr::Unsafe(inner)) => self.fn_alias_entries_depth(inner, depth + 1),
      Some(Expr::Block {
        tail: Some(tail), ..
      }) => self.fn_alias_entries_depth(tail, depth + 1),
      Some(Expr::Record { fields }) => {
        let mut entries = Vec::new();
        for field in &fields {
          if let togi_hir::RecordField::Field { key, value: fv } = field
            && let Some(item) = self.fn_alias_of_expr_depth(*fv, depth + 1)
          {
            entries.push((TaintSlot::Field(key.clone()), item));
          }
        }
        entries
      },
      Some(Expr::Array(elems) | Expr::Tuple(elems)) => elems
        .iter()
        .find_map(|elem| self.fn_alias_of_expr_depth(*elem, depth + 1))
        .map_or_else(Vec::new, |item| vec![(TaintSlot::Index, item)]),
      Some(Expr::Name(name)) => {
        let (found, index) = self.live_binding_scan(&name);
        match (found, index) {
          (true, Some(source)) => self
            .binding_facts
            .get(&source)
            .map_or_else(Vec::new, |facts| {
              facts
                .fn_alias
                .iter()
                .map(|(slot, item)| (slot.clone(), *item))
                .collect()
            }),
          (true, None) => Vec::new(),
          (false, _) => self
            .module_fn_item(&name)
            .map_or_else(Vec::new, |item| vec![(TaintSlot::Whole, item)]),
        }
      },
      Some(Expr::Member { .. } | Expr::Index { .. }) => self
        .fn_alias_of_expr_depth(value, depth + 1)
        .map_or_else(Vec::new, |item| vec![(TaintSlot::Whole, item)]),
      _ => Vec::new(),
    }
  }

  /// Genuine-extern provenance per bound name of `pattern` for a
  /// value read from `source`, decided before the pattern binds
  /// (against the pre-bind bindings). `element` marks a `for`
  /// element extraction: the iterable's own genuineness is then
  /// replaced by its elements' (all must be genuine).
  pub(super) fn pattern_genuines(
    &self,
    source: ExprId,
    pattern: PatternId,
    element: bool,
  ) -> Vec<(String, bool)> {
    pattern_bind_selectors(&self.body, pattern, &|id, pat| {
      matches!(
        self.resolved_patterns.get(&id),
        Some(ResolvedPattern::Constructor(_))
      ) && matches!(pat, Pattern::Bind { .. } | Pattern::Identifier { .. })
    })
    .into_iter()
    .map(|(name, selectors)| {
      // Must-analysis counterpart of the or-pattern union: a
      // shared bind is genuine only when every alternative's
      // selector is genuine.
      let genuine = if element && selectors.iter().all(Vec::is_empty) {
        self.genuine_for_element(source)
      } else {
        !selectors.is_empty()
          && selectors
            .iter()
            .all(|selector| self.genuine_for_selector(source, selector))
      };
      (name, genuine)
    })
    .collect()
  }

  fn genuine_for_element(&self, source: ExprId) -> bool {
    match self.body.exprs.get(source.index()).cloned() {
      Some(Expr::Unsafe(inner)) => self.genuine_for_element(inner),
      Some(Expr::Block {
        tail: Some(tail), ..
      }) => self.genuine_for_element(tail),
      Some(Expr::Array(elems) | Expr::Tuple(elems)) =>
        !elems.is_empty()
          && elems
            .iter()
            .all(|elem| self.init_genuine_extern(*elem).unwrap_or(false)),
      _ => self.init_genuine_extern(source).unwrap_or(false),
    }
  }

  /// Whether the value at `selector` in `source` is positively
  /// a genuine extern: record/array literals are followed to the
  /// selected field/element; anything else is decided by the
  /// root walk in `init_genuine_extern`. Deliberately not merged
  /// with `value_for_selector` (lookup.rs): its record
  /// arm is any-field (a spread counts for any wanted field) where
  /// the traced walk is first-match, its block arm follows only
  /// the tail where the traced walk must-agrees over block exits,
  /// and its bool/`init_genuine_extern` fallback differs from the
  /// traced walk's provenance fallback.
  fn genuine_for_selector(&self, source: ExprId, selector: &[TaintSlot]) -> bool {
    self.genuine_for_selector_depth(source, selector, 0)
  }

  fn genuine_for_selector_depth(
    &self,
    source: ExprId,
    selector: &[TaintSlot],
    depth: usize,
  ) -> bool {
    if depth > 64 {
      return false;
    }
    match self.body.exprs.get(source.index()).cloned() {
      Some(Expr::Unsafe(inner)) => self.genuine_for_selector_depth(inner, selector, depth + 1),
      Some(Expr::Block {
        tail: Some(tail), ..
      }) => self.genuine_for_selector_depth(tail, selector, depth + 1),
      Some(Expr::Record { fields }) if !selector.is_empty() => {
        let TaintSlot::Field(want) = &selector[0] else {
          return self.init_genuine_extern(source).unwrap_or(false);
        };
        fields.iter().any(|field| {
          let field_value = match field {
            togi_hir::RecordField::Field { key, value } if key == want => Some(*value),
            togi_hir::RecordField::Field { .. } => None,
            togi_hir::RecordField::Spread(spread) => Some(*spread),
          };
          field_value
            .is_some_and(|value| self.genuine_for_selector_depth(value, &selector[1 ..], depth + 1))
        })
      },
      Some(Expr::Array(elems) | Expr::Tuple(elems)) if !selector.is_empty() =>
        !elems.is_empty()
          && elems
            .iter()
            .all(|elem| self.genuine_for_selector_depth(*elem, &selector[1 ..], depth + 1)),
      _ => self.init_genuine_extern(source).unwrap_or(false),
    }
  }

  /// Dep provenance per bound name of `pattern` for a value read
  /// from `source`, decided before the pattern binds (against the
  /// pre-bind bindings), through each name's selector: a whole
  /// bind copies the source provenance, a destructured field
  /// appends its step, and record/array literals are followed to
  /// the selected field/element (as in `genuine_for_selector`).
  /// Names whose alternatives disagree carry no provenance.
  pub(super) fn pattern_provenances(
    &self,
    source: ExprId,
    pattern: PatternId,
  ) -> Vec<(String, Option<ExternProvenance>)> {
    pattern_bind_selectors(&self.body, pattern, &|id, pat| {
      matches!(
        self.resolved_patterns.get(&id),
        Some(ResolvedPattern::Constructor(_))
      ) && matches!(pat, Pattern::Bind { .. } | Pattern::Identifier { .. })
    })
    .into_iter()
    .map(|(name, selectors)| {
      let mut candidates: Vec<Option<ExternProvenance>> = selectors
        .iter()
        .map(|selector| self.provenance_for_selector(source, selector, 0))
        .collect();
      let prov = if !candidates.is_empty()
        && candidates
          .iter()
          .all(|candidate| candidate == &candidates[0])
      {
        candidates.remove(0)
      } else {
        None
      };
      (name, prov)
    })
    .collect()
  }

  /// The dep provenance recorded for `name`'s current binding at
  /// its transfer (see `BindingFacts::provenance` in `mod.rs`).
  pub(super) fn binding_provenance(&self, name: &str) -> Option<ExternProvenance> {
    self.live_binding_index(name).and_then(|index| {
      self
        .binding_facts
        .get(&index)
        .and_then(|facts| facts.provenance.clone())
    })
  }

  /// Whether a scope frame this checker sees decisively binds
  /// `name` (a parameter or a tracked local binding).
  pub(super) fn name_locally_live(&self, name: &str) -> bool {
    self.live_binding_scan(name).0
  }

  /// The genuine-extern decision recorded for `name`'s current
  /// binding at its `let` (see `BindingFacts::genuine` in
  /// `mod.rs`): `Some(true)`/`Some(false)` when the initializer
  /// was a member access/call (or alias) whose genuineness was
  /// decided, `None` when no live local binding decides (a
  /// parameter, an import, a module binding, …) — callers then
  /// fall back to the root-name determination.
  pub(super) fn binding_genuine_extern(&self, name: &str) -> Option<bool> {
    let (found, index) = self.live_binding_scan(name);
    if !found {
      return None;
    }
    index.and_then(|index| {
      self
        .binding_facts
        .get(&index)
        .and_then(|facts| facts.genuine)
    })
  }

  /// `(a scope frame decisively binds name, its latest live
  /// binding index)`: an untracked (parameter) frame or a frame
  /// whose latest binding is clean decides with no index, so
  /// module-level bindings never leak through a shadow.
  fn live_binding_scan(&self, name: &str) -> (bool, Option<usize>) {
    let Some(frame) = self
      .scopes
      .iter()
      .enumerate()
      .rev()
      .find_map(|(index, scope)| scope.contains_key(name).then_some(index))
    else {
      return (false, None);
    };
    let mark = match frame {
      0 => 0,
      frame_index => {
        let Some(position) = self
          .owned_scope_depths
          .iter()
          .position(|depth| *depth == frame_index + 1)
        else {
          return (true, None);
        };
        let Some(mark) = self.scope_binding_marks.get(position) else {
          return (true, None);
        };
        *mark
      },
    };
    for (index, (bound_name, _, _)) in self.bindings.iter().enumerate().rev() {
      if index < mark {
        break;
      }
      if bound_name != name || self.binding_is_dead(index) {
        continue;
      }
      return (true, Some(index));
    }
    (true, None)
  }

  /// The latest live binding index for `name`, when one decides.
  pub(super) fn live_binding_index(&self, name: &str) -> Option<usize> {
    self.live_binding_scan(name).1
  }

  /// Records an assignment's taint effect, decided against the
  /// bindings in effect before the value is inferred (the caller
  /// invokes this first). A plain-name target takes the value's
  /// taint entries wholesale — a clean reassignment clears every
  /// slot (straight-line flow; conditional branches are merged
  /// back may-style at their boundaries) — while a compound
  /// target keeps any taint it had. A direct field store sets or
  /// clears exactly that field's slot; an index store (and any
  /// deeper chain store) taints its from-root slot when the
  /// value is tainted and never clears on a clean value (other
  /// slots may still hold tainted values). A name with no live
  /// local binding (a module-level `let mut` assigned from a
  /// function) is not tracked here; the module scan covers it.
  pub(super) fn update_assign_taint(&mut self, target: ExprId, compound: bool, value: ExprId) {
    match self.body.exprs.get(target.index()).cloned() {
      Some(Expr::Name(name)) => {
        let Some(index) = self.live_binding_index(&name) else {
          return;
        };
        let entries = self.value_taint_entries(value);
        let alias_entries = self.fn_alias_entries(value);
        let genuine = self.init_genuine_extern(value).unwrap_or(false);
        let provenance = if compound {
          None
        } else {
          self.init_provenance(value)
        };
        if compound {
          let effective = self
            .binding_facts
            .get(&index)
            .and_then(|facts| facts.taint.get(&TaintSlot::Whole).copied())
            .or_else(|| entries.first().map(|(_, kind)| *kind));
          self.set_slot_taint(index, TaintSlot::Whole, effective);
          if let Some(facts) = self.binding_facts.get_mut(&index) {
            facts.provenance = None;
          }
          return;
        }
        // Wholesale replace: a plain-name assignment rewrites
        // every fact of the binding from the assigned value.
        let facts = self.binding_facts.entry(index).or_default();
        facts.taint.clear();
        for (slot, kind) in entries {
          facts.taint.insert(slot, kind);
        }
        facts.fn_alias.clear();
        for (slot, item) in alias_entries {
          facts.fn_alias.insert(slot, item);
        }
        facts.genuine = Some(genuine);
        facts.provenance = provenance;
      },
      Some(Expr::Member { .. } | Expr::Index { .. }) => {
        let Some((root, slot, single_hop)) = self.chain_root_slot(target) else {
          return;
        };
        let Some(index) = self.live_binding_index(&root) else {
          return;
        };
        let value_taint = self.unsafe_taint_in(value, false, 0);
        let alias_item = self.fn_alias_of_expr(value);
        let genuine = self.init_genuine_extern(value).unwrap_or(false);
        let effective = if compound {
          self.slot_taint_of_name(&root, Some(&slot)).or(value_taint)
        } else {
          value_taint
        };
        match effective {
          Some(kind) => self.set_slot_taint(index, slot.clone(), Some(kind)),
          // A clean direct field store cleans that field; deeper
          // chains and index stores keep their slot (may-write
          // through an unknown sub-path).
          None if single_hop && !compound && matches!(slot, TaintSlot::Field(_)) => {
            self.set_slot_taint(index, slot.clone(), None);
          },
          None => {},
        }
        match alias_item {
          Some(item) if !compound => {
            self
              .binding_facts
              .entry(index)
              .or_default()
              .fn_alias
              .insert(slot, item);
          },
          _ if single_hop && !compound && matches!(slot, TaintSlot::Field(_)) => {
            if let Some(facts) = self.binding_facts.get_mut(&index) {
              facts.fn_alias.remove(&slot);
            }
          },
          _ => {},
        }
        if !genuine {
          self.binding_facts.entry(index).or_default().genuine = Some(false);
        }
      },
      _ => {},
    }
  }

  /// A tainted value handed to a mutating collection call
  /// (`push`/`set`/`add`/…) is stored into the receiver, so the
  /// receiver binding's element (or from-root field) slot becomes
  /// tainted.
  fn taint_via_mutating_call(&mut self, callee: ExprId, arg_refs: &[ArgRef]) {
    let Some(Expr::Member { object, name }) = self.body.exprs.get(callee.index()).cloned() else {
      return;
    };
    if !matches!(
      name.as_str(),
      "push" | "set" | "add" | "insert" | "append" | "extend"
    ) {
      return;
    }
    let kind = arg_refs
      .iter()
      .find_map(|arg| self.unsafe_taint_in(arg.expr, false, 0));
    let alias_item = arg_refs
      .iter()
      .find_map(|arg| self.fn_alias_of_expr(arg.expr));
    if (kind.is_some() || alias_item.is_some())
      && let Some((root, slot, _)) = self.chain_root_slot(object)
      && let Some(index) = self.live_binding_index(&root)
    {
      if let Some(kind) = kind {
        self.set_slot_taint(index, slot.clone(), Some(kind));
      }
      if let Some(item) = alias_item {
        self
          .binding_facts
          .entry(index)
          .or_default()
          .fn_alias
          .insert(slot, item);
      }
    }
  }

  /// The mutability of the latest live pattern binding of `name`
  /// recorded at or after binding index `mark`.
  fn live_binding_mutable(&self, name: &str, mark: usize) -> Option<bool> {
    for (index, (bound_name, _, pattern)) in self.bindings.iter().enumerate().rev() {
      if index < mark {
        break;
      }
      if bound_name != name || self.binding_is_dead(index) {
        continue;
      }
      return match self.body.patterns.get(pattern.index()) {
        Some(Pattern::Bind { mutable, .. } | Pattern::Identifier { mutable, .. }) => Some(*mutable),
        // A binding with no pattern arena entry (a plain handler
        // clause parameter, U5 (a)) carries no pattern mutability:
        // undecided here, so callers fall back to the parameter
        // scan that reads the declared `mut`.
        None => None,
        _ => Some(false),
      };
    }
    None
  }

  /// Whether the object expression at `root` is or contains
  /// `target` (lexical containment over expressions and statements).
  #[allow(clippy::too_many_lines, reason = "one arm per expression kind")]
  fn expr_contains(&self, root: ExprId, target: ExprId, depth: usize) -> bool {
    if depth > 256 {
      return false;
    }
    if root == target {
      return true;
    }
    let Some(expr) = self.body.exprs.get(root.index()) else {
      return false;
    };
    let any = |ids: &[ExprId], this: &Self| {
      ids
        .iter()
        .any(|id| this.expr_contains(*id, target, depth + 1))
    };
    match expr {
      Expr::Binary { left, right, .. }
      | Expr::Range {
        start: left,
        end: right,
        ..
      }
      | Expr::Pipe { left, right } =>
        self.expr_contains(*left, target, depth + 1)
          || self.expr_contains(*right, target, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Spread(arg)
      | Expr::Unsafe(arg)
      | Expr::Propagate(arg)
      | Expr::Try(arg)
      | Expr::Await(arg)
      | Expr::Member { object: arg, .. }
      | Expr::Closure { body: arg, .. } => self.expr_contains(*arg, target, depth + 1),
      Expr::Index { object, index } =>
        self.expr_contains(*object, target, depth + 1)
          || self.expr_contains(*index, target, depth + 1),
      Expr::Array(elems) | Expr::Tuple(elems) => any(elems, self),
      Expr::Record { fields } => fields.iter().any(|field| match field {
        togi_hir::RecordField::Field { value, .. } => self.expr_contains(*value, target, depth + 1),
        togi_hir::RecordField::Spread(spread) => self.expr_contains(*spread, target, depth + 1),
      }),
      Expr::Template { exprs, .. } => any(exprs, self),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          togi_hir::IfCondition::Expr(id) => self.expr_contains(*id, target, depth + 1),
          togi_hir::IfCondition::Let { value, .. } => self.expr_contains(*value, target, depth + 1),
        };
        in_condition
          || self.expr_contains(*then_branch, target, depth + 1)
          || else_branch.is_some_and(|id| self.expr_contains(id, target, depth + 1))
      },
      Expr::New { callee, args } =>
        self.expr_contains(*callee, target, depth + 1) || any(args, self),
      Expr::Match { subject, arms } =>
        self.expr_contains(*subject, target, depth + 1)
          || arms.iter().any(|arm| {
            arm
              .guard
              .is_some_and(|id| self.expr_contains(id, target, depth + 1))
              || self.expr_contains(arm.body, target, depth + 1)
          }),
      Expr::Handle { expr, clauses } =>
        self.expr_contains(*expr, target, depth + 1)
          || clauses.iter().any(|clause| match clause {
            togi_hir::HandlerClause::Operation { body, .. }
            | togi_hir::HandlerClause::Return { body, .. } =>
              self.expr_contains(*body, target, depth + 1),
          }),
      Expr::Call { callee, args, .. } =>
        self.expr_contains(*callee, target, depth + 1)
          || args.iter().any(|arg| {
            let id = match arg {
              togi_hir::CallArg::Positional(id)
              | togi_hir::CallArg::Named { value: id, .. }
              | togi_hir::CallArg::Spread(id) => *id,
            };
            self.expr_contains(id, target, depth + 1)
          }),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        let in_tag = match tag {
          togi_hir::JsxTag::Component(id) => self.expr_contains(*id, target, depth + 1),
          togi_hir::JsxTag::Intrinsic(_) | togi_hir::JsxTag::Fragment => false,
        };
        in_tag
          || attributes
            .iter()
            .any(|attribute| self.expr_contains(attribute.value(), target, depth + 1))
          || any(children, self)
      },
      Expr::Block { statements, tail } =>
        statements.iter().any(|statement| match statement {
          Statement::Let {
            init, else_block, ..
          } =>
            self.expr_contains(*init, target, depth + 1)
              || else_block.is_some_and(|id| self.expr_contains(id, target, depth + 1)),
          Statement::Assign {
            target: t, value, ..
          } =>
            self.expr_contains(*t, target, depth + 1)
              || self.expr_contains(*value, target, depth + 1),
          Statement::Expr(id)
          | Statement::Return(Some(id))
          | Statement::LocalFn { definition: id, .. } => self.expr_contains(*id, target, depth + 1),
          Statement::Return(None)
          | Statement::Break
          | Statement::Continue
          | Statement::Unsupported { .. } => false,
          Statement::For { iterable, body, .. } => {
            let in_iterable = match iterable {
              togi_hir::ForIterable::Range { start, end, .. } =>
                self.expr_contains(*start, target, depth + 1)
                  || self.expr_contains(*end, target, depth + 1),
              togi_hir::ForIterable::Expr(id) => self.expr_contains(*id, target, depth + 1),
            };
            in_iterable || self.expr_contains(*body, target, depth + 1)
          },
          Statement::While { condition, body } => {
            let in_condition = match condition {
              togi_hir::IfCondition::Expr(id) => self.expr_contains(*id, target, depth + 1),
              togi_hir::IfCondition::Let { value, .. } =>
                self.expr_contains(*value, target, depth + 1),
            };
            in_condition || self.expr_contains(*body, target, depth + 1)
          },
        }) || tail.is_some_and(|id| self.expr_contains(id, target, depth + 1)),
      Expr::Return(value) => value.is_some_and(|id| self.expr_contains(id, target, depth + 1)),
      _ => false,
    }
  }

  /// The mutability of `name` as a parameter of the closure — or
  /// handler clause — that lexically contains `object` (R2-4):
  /// sibling closures with same-named parameters never interfere,
  /// because only a closure/clause whose body contains the receiver
  /// expression is considered, and nested candidates resolve to the
  /// innermost one. Handler-clause parameters carry their declared
  /// `mut` (or lack of it: an undeclared handler parameter is
  /// immutable and rejects mutating calls like an immutable fn
  /// parameter).
  fn closure_param_mutable(&self, name: &str, object: ExprId) -> Option<bool> {
    let param_mutable = |params: &[togi_hir::Param]| {
      params.iter().find_map(|param| {
        if param.name == name {
          Some(param.mutable)
        } else {
          param
            .pattern
            .and_then(|pattern| Self::pattern_binding_mutable(&self.body, pattern, name, 0))
        }
      })
    };
    let mut candidates: Vec<(ExprId, ExprId, bool)> = Vec::new();
    for (index, expr) in self.body.exprs.iter().enumerate() {
      let id = ExprId(u32::try_from(index).unwrap_or(u32::MAX));
      match expr {
        Expr::Closure { params, body, .. } =>
          if let Some(mutable) = param_mutable(params) {
            candidates.push((id, *body, mutable));
          },
        Expr::Handle { clauses, .. } =>
          for clause in clauses {
            let (params, clause_body) = match clause {
              togi_hir::HandlerClause::Operation { params, body, .. }
              | togi_hir::HandlerClause::Return { params, body } => (params, *body),
            };
            if let Some(mutable) = param_mutable(params) {
              candidates.push((id, clause_body, mutable));
            }
          },
        _ => {},
      }
    }
    let containing: Vec<(ExprId, ExprId, bool)> = candidates
      .into_iter()
      .filter(|(_, body, _)| self.expr_contains(*body, object, 0))
      .collect();
    match containing.len() {
      0 => None,
      1 => containing.first().map(|(_, _, mutable)| *mutable),
      _ => {
        // Innermost: the candidate contained in the most others.
        let mut best: Option<(usize, bool)> = None;
        for (closure_id, _, mutable) in &containing {
          let score = containing
            .iter()
            .filter(|(other_id, other_body, _)| {
              other_id != closure_id && self.expr_contains(*other_body, *closure_id, 0)
            })
            .count();
          if best.is_none_or(|(best_score, _)| score >= best_score) {
            best = Some((score, *mutable));
          }
        }
        best.map(|(_, mutable)| mutable)
      },
    }
  }

  /// Whether `object` (a mutating-method receiver for `name`) sits
  /// inside a closure that does not itself bind `name` (ADR-0006):
  /// only the innermost containing closure matters, and a binding
  /// in its parameters or body (without crossing a nested closure)
  /// makes the capture local, not outer.
  fn is_mutable_capture(&self, name: &str, object: ExprId) -> bool {
    let mut candidates: Vec<(ExprId, ExprId, Vec<togi_hir::Param>)> = Vec::new();
    for (index, expr) in self.body.exprs.iter().enumerate() {
      let Expr::Closure { params, body, .. } = expr else {
        continue;
      };
      if self.expr_contains(*body, object, 0) {
        candidates.push((
          ExprId(u32::try_from(index).unwrap_or(u32::MAX)),
          *body,
          params.clone(),
        ));
      }
    }
    if candidates.is_empty() {
      return false;
    }
    // Innermost: the candidate contained in the most others.
    let mut best: Option<(usize, ExprId, Vec<togi_hir::Param>)> = None;
    for (closure_id, body, params) in &candidates {
      let score = candidates
        .iter()
        .filter(|(other_id, other_body, _)| {
          other_id != closure_id && self.expr_contains(*other_body, *closure_id, 0)
        })
        .count();
      if best
        .as_ref()
        .is_none_or(|(best_score, _, _)| score >= *best_score)
      {
        best = Some((score, *body, params.clone()));
      }
    }
    let Some((_, body, params)) = best else {
      return false;
    };
    let param_binds = params.iter().any(|param| {
      param.name == name
        || param.pattern.is_some_and(|pattern| {
          Self::pattern_binding_mutable(&self.body, pattern, name, 0).is_some()
        })
    });
    !param_binds && !self.expr_binds_name(body, name, 0)
  }

  fn pattern_binds_name(&self, pattern: PatternId, name: &str) -> bool {
    Self::pattern_binding_mutable(&self.body, pattern, name, 0).is_some()
  }

  /// Whether expression `root` binds `name` (a `let`, loop or match
  /// pattern) without crossing a nested closure boundary.
  #[allow(clippy::too_many_lines, reason = "one arm per expression kind")]
  fn expr_binds_name(&self, root: ExprId, name: &str, depth: usize) -> bool {
    if depth > 256 {
      return false;
    }
    let Some(expr) = self.body.exprs.get(root.index()) else {
      return false;
    };
    let any = |ids: &[ExprId], this: &Self| {
      ids
        .iter()
        .any(|id| this.expr_binds_name(*id, name, depth + 1))
    };
    match expr {
      // A nested `Closure` falls through to the wildcard: a binding
      // inside it is not a binding of this scope.
      Expr::Block { statements, tail } =>
        statements
          .iter()
          .any(|statement| self.statement_binds_name(statement, name, depth + 1))
          || tail.is_some_and(|id| self.expr_binds_name(id, name, depth + 1)),
      Expr::Match { subject, arms } =>
        self.expr_binds_name(*subject, name, depth + 1)
          || arms.iter().any(|arm| {
            self.pattern_binds_name(arm.pattern, name)
              || arm
                .guard
                .is_some_and(|id| self.expr_binds_name(id, name, depth + 1))
              || self.expr_binds_name(arm.body, name, depth + 1)
          }),
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let in_condition = match condition {
          togi_hir::IfCondition::Let { pattern, value } =>
            self.pattern_binds_name(*pattern, name) || self.expr_binds_name(*value, name, depth + 1),
          togi_hir::IfCondition::Expr(id) => self.expr_binds_name(*id, name, depth + 1),
        };
        in_condition
          || self.expr_binds_name(*then_branch, name, depth + 1)
          || else_branch.is_some_and(|id| self.expr_binds_name(id, name, depth + 1))
      },
      Expr::Handle { expr, clauses } =>
        self.expr_binds_name(*expr, name, depth + 1)
          || clauses.iter().any(|clause| match clause {
            togi_hir::HandlerClause::Operation { params, body, .. }
            | togi_hir::HandlerClause::Return { params, body, .. } =>
              params.iter().any(|param| {
                param.name == name
                  || param
                    .pattern
                    .is_some_and(|pattern| self.pattern_binds_name(pattern, name))
              }) || self.expr_binds_name(*body, name, depth + 1),
          }),
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } =>
        self.expr_binds_name(*left, name, depth + 1)
          || self.expr_binds_name(*right, name, depth + 1),
      Expr::Range { start, end, .. } =>
        self.expr_binds_name(*start, name, depth + 1) || self.expr_binds_name(*end, name, depth + 1),
      Expr::Unary { arg, .. }
      | Expr::Spread(arg)
      | Expr::Unsafe(arg)
      | Expr::Propagate(arg)
      | Expr::Try(arg)
      | Expr::Await(arg)
      | Expr::Member { object: arg, .. } => self.expr_binds_name(*arg, name, depth + 1),
      Expr::Index { object, index } =>
        self.expr_binds_name(*object, name, depth + 1)
          || self.expr_binds_name(*index, name, depth + 1),
      Expr::Array(elems) | Expr::Tuple(elems) => any(elems, self),
      Expr::Record { fields } => fields.iter().any(|field| match field {
        togi_hir::RecordField::Field { value, .. } => self.expr_binds_name(*value, name, depth + 1),
        togi_hir::RecordField::Spread(spread) => self.expr_binds_name(*spread, name, depth + 1),
      }),
      Expr::Template { exprs, .. } => any(exprs, self),
      Expr::New { callee, args } =>
        self.expr_binds_name(*callee, name, depth + 1) || any(args, self),
      Expr::Call { callee, args, .. } =>
        self.expr_binds_name(*callee, name, depth + 1)
          || args.iter().any(|arg| {
            let id = match arg {
              togi_hir::CallArg::Positional(id)
              | togi_hir::CallArg::Named { value: id, .. }
              | togi_hir::CallArg::Spread(id) => *id,
            };
            self.expr_binds_name(id, name, depth + 1)
          }),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        let in_tag = match tag {
          togi_hir::JsxTag::Component(id) => self.expr_binds_name(*id, name, depth + 1),
          togi_hir::JsxTag::Intrinsic(_) | togi_hir::JsxTag::Fragment => false,
        };
        in_tag
          || attributes
            .iter()
            .any(|attribute| self.expr_binds_name(attribute.value(), name, depth + 1))
          || any(children, self)
      },
      Expr::Return(value) => value.is_some_and(|id| self.expr_binds_name(id, name, depth + 1)),
      _ => false,
    }
  }

  fn statement_binds_name(&self, statement: &Statement, name: &str, depth: usize) -> bool {
    if depth > 256 {
      return false;
    }
    match statement {
      Statement::Let {
        pattern,
        init,
        else_block,
        ..
      } =>
        self.pattern_binds_name(*pattern, name)
          || self.expr_binds_name(*init, name, depth + 1)
          || else_block.is_some_and(|id| self.expr_binds_name(id, name, depth + 1)),
      Statement::Assign { target, value, .. } =>
        self.expr_binds_name(*target, name, depth + 1)
          || self.expr_binds_name(*value, name, depth + 1),
      Statement::Expr(id)
      | Statement::Return(Some(id))
      | Statement::LocalFn { definition: id, .. } => self.expr_binds_name(*id, name, depth + 1),
      Statement::For {
        pattern,
        iterable,
        body,
      } => {
        let in_iterable = match iterable {
          togi_hir::ForIterable::Range { start, end, .. } =>
            self.expr_binds_name(*start, name, depth + 1)
              || self.expr_binds_name(*end, name, depth + 1),
          togi_hir::ForIterable::Expr(id) => self.expr_binds_name(*id, name, depth + 1),
        };
        self.pattern_binds_name(*pattern, name)
          || in_iterable
          || self.expr_binds_name(*body, name, depth + 1)
      },
      Statement::While { condition, body } => {
        let in_condition = match condition {
          togi_hir::IfCondition::Let { pattern, value } =>
            self.pattern_binds_name(*pattern, name) || self.expr_binds_name(*value, name, depth + 1),
          togi_hir::IfCondition::Expr(id) => self.expr_binds_name(*id, name, depth + 1),
        };
        in_condition || self.expr_binds_name(*body, name, depth + 1)
      },
      Statement::Return(None)
      | Statement::Break
      | Statement::Continue
      | Statement::Unsupported { .. } => false,
    }
  }

  /// Whether the binding `name` currently refers to was declared
  /// `mut`: the latest recorded pattern binding, else a function or
  /// closure parameter of that name. `None` when this checker has
  /// no such binding (a module-level binding, an import, a global).
  pub(super) fn binding_mutable(&self, name: &str, object: ExprId) -> Option<bool> {
    // The innermost scope frame that currently binds `name`
    // decides: inner scopes shadow outer ones, and exited tracked
    // scopes no longer contribute bindings (R2-4).
    let frame = self
      .scopes
      .iter()
      .enumerate()
      .rev()
      .find_map(|(index, scope)| scope.contains_key(name).then_some(index));
    match frame {
      Some(0) => {
        if let Some(mutable) = self.live_binding_mutable(name, 0) {
          return Some(mutable);
        }
        if let Some(param) = self.body.params.iter().find(|param| param.name == name) {
          return Some(param.mutable);
        }
        if let Some(param) = self
          .signature
          .params
          .iter()
          .find(|param| param.name == name)
        {
          return Some(param.mutable);
        }
        if let Some(mutable) = self.closure_param_mutable(name, object) {
          return Some(mutable);
        }
        None
      },
      Some(frame_index) => {
        if let Some(position) = self
          .owned_scope_depths
          .iter()
          .position(|depth| *depth == frame_index + 1)
        {
          let mark = self.scope_binding_marks[position];
          // In a tracked frame, a live binding recorded in it (or a
          // still-live deeper tracked frame, which would have been
          // the innermost frame instead) decides; a binding with
          // no pattern mutability (a plain handler clause
          // parameter) defers to the parameter scan; names hoisted
          // into the frame without a pattern binding are immutable.
          if let Some(mutable) = self.live_binding_mutable(name, mark) {
            return Some(mutable);
          }
          if let Some(mutable) = self.closure_param_mutable(name, object) {
            return Some(mutable);
          }
          return Some(false);
        }
        // An untracked frame is a closure/handle parameter frame.
        if let Some(mutable) = self.closure_param_mutable(name, object) {
          return Some(mutable);
        }
        if let Some(param) = self.body.params.iter().find(|param| param.name == name) {
          return Some(param.mutable);
        }
        if let Some(param) = self
          .signature
          .params
          .iter()
          .find(|param| param.name == name)
        {
          return Some(param.mutable);
        }
        None
      },
      None => self.module_binding_mutable(name),
    }
  }

  /// Fallback for bindings this body's scopes never saw: a
  /// top-level `let` in another item body of this module, last
  /// binding wins.
  fn module_binding_mutable(&self, name: &str) -> Option<bool> {
    for item in self.tree.items.iter().rev() {
      let Item::TopLevel(top) = item else {
        continue;
      };
      let top_body = togi_hir::function_body(self.db, self.file, top.id);
      for statement in top_body.statements.iter().rev() {
        if let Statement::Let { pattern, .. } = statement
          && let Some(mutable) = Self::pattern_binding_mutable(&top_body, *pattern, name, 0)
        {
          return Some(mutable);
        }
      }
    }
    None
  }

  /// Whether `pattern` binds `name` without `mut`, searching nested
  /// patterns (depth-guarded against broken trees).
  fn pattern_binding_mutable(
    body: &Body,
    pattern: PatternId,
    name: &str,
    depth: u32,
  ) -> Option<bool> {
    if depth > 64 {
      return None;
    }
    match body.patterns.get(pattern.index())? {
      Pattern::Bind { name: n, mutable } | Pattern::Identifier { name: n, mutable }
        if n == name =>
        Some(*mutable),
      Pattern::Tuple(subs) | Pattern::Or(subs) => subs
        .iter()
        .find_map(|sub| Self::pattern_binding_mutable(body, *sub, name, depth + 1)),
      Pattern::Array(elems) => elems.iter().find_map(|elem| match elem {
        togi_hir::ArrayPatternElement::Pattern(sub)
        | togi_hir::ArrayPatternElement::Rest(Some(sub)) =>
          Self::pattern_binding_mutable(body, *sub, name, depth + 1),
        togi_hir::ArrayPatternElement::Rest(None) => None,
      }),
      Pattern::Record { fields, .. } => fields
        .iter()
        .find_map(|field| Self::pattern_binding_mutable(body, field.pattern, name, depth + 1)),
      Pattern::PathVariant { fields, .. } => fields
        .iter()
        .find_map(|field| Self::pattern_binding_mutable(body, field.pattern, name, depth + 1)),
      Pattern::Range { start, end, .. } =>
        Self::pattern_binding_mutable(body, *start, name, depth + 1)
          .or_else(|| Self::pattern_binding_mutable(body, *end, name, depth + 1)),
      _ => None,
    }
  }

  /// The taint a callee expression's value carries, for any
  /// callee shape: the unified transfer (`transfer_taint`), with
  /// `if`/`match` callees decided branch-wise — the callee value
  /// is one branch's value, so branch taints union (may-analysis)
  /// and a tainted condition/subject alone does not taint a clean
  /// result. An `unsafe` block inside the callee expression
  /// counts when the call itself is at depth 0 (the transfer's
  /// `Unsafe` arm), so `(unsafe { Array::fromJsUnchecked })(a)`
  /// and `(if c { unsafe { … } } else { … })(a)` are caught here
  /// rather than only at a plain name/member/index/call callee.
  fn callee_expr_taint(&mut self, callee: ExprId, depth: usize) -> Option<JsConversion> {
    if depth > 64 {
      return None;
    }
    match self.body.exprs.get(callee.index()).cloned() {
      Some(Expr::If {
        then_branch,
        else_branch,
        ..
      }) => self
        .callee_expr_taint(then_branch, depth + 1)
        .or_else(|| else_branch.and_then(|else_id| self.callee_expr_taint(else_id, depth + 1))),
      Some(Expr::Match { arms, .. }) => arms
        .iter()
        .find_map(|arm| self.callee_expr_taint(arm.body, depth + 1)),
      _ => self.transfer_taint(callee),
    }
  }

  /// ADR-0024: a value tainted by an `unsafe`-wrapped
  /// `fromJsUnchecked` may only be called inside `unsafe { ... }`,
  /// exactly like spelling the conversion at the call site —
  /// aliasing it as a value, or wrapping the callee expression
  /// (parentheses, a block, a conditional), cannot launder the
  /// gate. This also covers the
  /// pipe form, whose right-hand name reaches here as the callee,
  /// and callees that read the tainted value out of a container
  /// (member/index) or are the result of a call that produced it
  /// (a tainted callee, or a same-module function returning it).
  fn check_tainted_callee(&mut self, callee: ExprId) {
    if self.unsafe_depth != 0 {
      return;
    }
    // A mutating collection method (`aliased.push(…)`) runs on
    // the receiver *value* — which a conversion result binding
    // legitimately is — it does not read a stored function out
    // of a tainted container, so it is not the escape this
    // flags. (Other method-style members never reach here:
    // user methods, intrinsics and built-in members are
    // applied before `apply_function`.)
    if let Some(Expr::Member { object, name }) = self.body.exprs.get(callee.index()).cloned()
      && self
        .expr_types
        .get(&object)
        .is_some_and(|receiver_ty| self.mutating_collection_method(receiver_ty, &name))
    {
      return;
    }
    let (kind, name) = match self.body.exprs.get(callee.index()).cloned() {
      Some(Expr::Name(name)) => match self.unsafe_tainted_kind(&name) {
        Some(kind) => (kind, Some(name)),
        None => return,
      },
      _ => match self.callee_expr_taint(callee, 0) {
        Some(kind) => (kind, None),
        None => return,
      },
    };
    let message = name.as_ref().map_or_else(
      || {
        format!(
          "`{}` is only allowed inside `unsafe {{ ... }}`: it aliases the JavaScript value without a copy",
          kind.spelling()
        )
      },
      |name| {
        format!(
          "`{}` (bound as `{name}`) is only allowed inside `unsafe {{ ... }}`: it aliases the JavaScript value without a copy",
          kind.spelling()
        )
      },
    );
    self.issues.push(TypeIssue::new(
      TYPE_MISMATCH_CODE,
      message,
      IssueAt::Expr(callee),
    ));
  }

  /// Rejects a function value handed to JavaScript at `arg` that
  /// JavaScript cannot call (ADR-0016): a function whose row still
  /// performs a `ctl` effect (JavaScript receives a generator it
  /// never drives — the effect must be handled inside the callback,
  /// which codegen classifies by the same effect-level test,
  /// `effect_has_ctl`), and — only when the parameter's declared
  /// return is positively known not to accept a `Promise`
  /// (`promise_ok == Some(false)`) — a function performing `Async`
  /// (the floating-promise bug). Function values nested in
  /// containers, and functions a handed-over function returns, are
  /// checked with the `Promise` question undecided (`None`):
  /// only the `ctl` prohibition is unconditional. Row variables
  /// are not definite effects and never trigger this gate.
  pub(super) fn check_function_escapes_to_js(
    &mut self,
    arg: ExprId,
    arg_ty: &Type,
    promise_ok: Option<bool>,
  ) {
    self.check_function_escapes_to_js_depth(arg, arg_ty, promise_ok, 0);
    // A wrapped/identity-forwarded argument (`id(cb)`, a pipe
    // through an identity closure, an `if` selecting `cb`) keeps
    // an undecided inference variable as its recorded type: the
    // closure value's effects never unified into it. Re-read the
    // argument under the structural type substitution (see
    // `substituted_type_of`) and check that type too, dropping
    // duplicates of what the recorded type already reported.
    let Some(traced_ty) =
      self.substituted_type_of(arg, 0, &BTreeSet::new(), &BTreeMap::new(), &BTreeMap::new())
    else {
      return;
    };
    if traced_ty == *arg_ty {
      return;
    }
    let before = self.issues.len();
    self.check_function_escapes_to_js_depth(arg, &traced_ty, promise_ok, 0);
    let mut index = self.issues.len();
    while index > before {
      index -= 1;
      if self.issues[.. before].contains(&self.issues[index]) {
        self.issues.remove(index);
      }
    }
  }

  fn check_function_escapes_to_js_depth(
    &mut self,
    arg: ExprId,
    arg_ty: &Type,
    promise_ok: Option<bool>,
    depth: usize,
  ) {
    if depth > 8 {
      return;
    }
    let pruned = self.resolve(arg_ty);
    match pruned.data().clone() {
      TypeData::Function { ret, effects, .. } => {
        let row = self.resolve_row(&effects);
        let ctl_names: Vec<String> = row
          .effects
          .iter()
          .filter(|app| crate::signatures::effect_has_ctl(self.db, self.package, &app.decl))
          .map(|app| app.name.clone())
          .collect();
        if !ctl_names.is_empty() {
          self.issues.push(TypeIssue::new(
            EFFECT_MISMATCH_CODE,
            format!(
              "a function performing ctl effect{} {} cannot be handed to JavaScript: \
               JavaScript cannot drive its generator frames; handle the effect \
               inside the callback",
              if ctl_names.len() == 1 { "" } else { "s" },
              ctl_names.join(", ")
            ),
            IssueAt::Expr(arg),
          ));
        } else if promise_ok == Some(false) && row.contains_decl(&DeclKey::core("Async")) {
          self.issues.push(TypeIssue::new(
            EFFECT_MISMATCH_CODE,
            "an `Async` function cannot be handed to a JavaScript parameter whose \
             declared return does not accept a `Promise`; `spawn` it, or pass it \
             where the declared return accepts a `Promise`"
              .to_owned(),
            IssueAt::Expr(arg),
          ));
        }
        let ret = (*ret).clone();
        self.check_function_escapes_to_js_depth(arg, &ret, None, depth + 1);
      },
      TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) => {
        let elem = (*elem).clone();
        self.check_function_escapes_to_js_depth(arg, &elem, None, depth + 1);
      },
      TypeData::Map(key, value) => {
        let (key, value) = ((*key).clone(), (*value).clone());
        self.check_function_escapes_to_js_depth(arg, &key, None, depth + 1);
        self.check_function_escapes_to_js_depth(arg, &value, None, depth + 1);
      },
      TypeData::Tuple(elems) =>
        for elem in elems {
          self.check_function_escapes_to_js_depth(arg, &elem, None, depth + 1);
        },
      TypeData::Record { fields, .. } =>
        for (_, field_ty) in fields {
          self.check_function_escapes_to_js_depth(arg, &field_ty, None, depth + 1);
        },
      TypeData::Nominal { args, .. } =>
        for arg_ty in args {
          self.check_function_escapes_to_js_depth(arg, &arg_ty, None, depth + 1);
        },
      _ => {},
    }
  }

  /// Applies a call whose callee type is the unbound variable
  /// `id`: bind it to a fresh function type over fresh parameter
  /// and return variables, check the arguments, and perform the
  /// fresh row. An unbound callee variable gets a fresh row
  /// variable, not a pure type: locking it to `fn(…) -> R` would
  /// silently drop the effects of whatever it later binds to.
  pub(super) fn apply_unbound_var_callee(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    id: u32,
    arg_refs: &[ArgRef],
  ) -> Type {
    let params: Vec<Type> = arg_refs.iter().map(|_| self.fresh()).collect();
    let ret = self.fresh();
    let row = self.fresh_callback_row();
    let fn_ty = Type::function_with_effects(params.clone(), ret.clone(), row.clone());
    let _ = self.bind_var(id, &fn_ty);
    for (index, arg) in arg_refs.iter().enumerate() {
      if arg.spread {
        let _ = self.infer(arg.expr, None);
      } else if let Some(param) = params.get(index) {
        let param = param.clone();
        let _ = self.infer(arg.expr, Some(&param));
      } else {
        let _ = self.infer(arg.expr, None);
      }
    }
    // As in the `Function` arm: replay a traced closure body's
    // escapes under the seeded provenances.
    self.scan_traced_call_escapes(callee, arg_refs);
    self.perform_call(call_id, callee, &fn_ty, &fn_ty, arg_refs);
    self.call_rows.insert(call_id, row);
    ret
  }

  pub(super) fn apply_function(
    &mut self,
    call_id: ExprId,
    callee: ExprId,
    callee_ty: &Type,
    arg_refs: &[ArgRef],
    context: Option<&ArgContext>,
  ) -> Type {
    self.check_tainted_callee(callee);
    self.taint_via_mutating_call(callee, arg_refs);
    if let Some(ty) = self.apply_mutating_collection_call(call_id, callee, callee_ty, arg_refs) {
      return ty;
    }
    let pruned = self.resolve(callee_ty);
    match pruned.data().clone() {
      TypeData::Function {
        params,
        ret,
        effects: row,
      } => {
        self.call_rows.insert(call_id, row);
        let has_spread = arg_refs.iter().any(|arg| arg.spread);
        if !has_spread && params.len() != arg_refs.len() {
          self.issues.push(TypeIssue::new(
            TYPE_MISMATCH_CODE,
            format!(
              "expected {} arguments, found {}",
              params.len(),
              arg_refs.len()
            ),
            IssueAt::Expr(call_id),
          ));
        }
        for (index, arg) in arg_refs.iter().enumerate() {
          if arg.spread {
            let _ = self.infer(arg.expr, None);
          } else if let Some(expected) = params.get(index) {
            let expected = expected.clone();
            let before = self.issues.len();
            let found = self.infer(arg.expr, Some(&expected));
            self.capture_argument_mismatch(arg.expr, &expected, &found);
            // Label a mismatch at this argument with the parameter
            // it was checked against, when the callee's signature
            // names it: "expected String, found Int (parameter
            // `name` of `greet`)".
            if let Some(context) = context
              && let Some(param) = context.params.get(index)
            {
              for issue in &mut self.issues[before ..] {
                if issue.at == IssueAt::Expr(arg.expr)
                  && issue.code == TYPE_MISMATCH_CODE
                  && issue.message.starts_with("expected ")
                {
                  issue.message = format!(
                    "{} (parameter `{param}` of `{}`)",
                    issue.message, context.callee
                  );
                }
              }
            }
          } else {
            let _ = self.infer(arg.expr, None);
          }
        }
        // ADR-0016 traced bodies: a call tracing to a closure in
        // this body replays the closure's escapes under the
        // arguments' seeded provenances (a member call on a
        // substituted parameter the body was inferred without).
        self.scan_traced_call_escapes(callee, arg_refs);
        // The callee's row is performed by the call (after argument
        // checking, so row variables the arguments pinned are read
        // in their bound form).
        self.perform_call(call_id, callee, callee_ty, &pruned, arg_refs);
        (*ret).clone()
      },
      TypeData::Var(id) => self.apply_unbound_var_callee(call_id, callee, id, arg_refs),
      // ADR-0004: `Unknown` is deliberately not this arm — an
      // undecoded value cannot be called; it falls through to the
      // type-mismatch arm below. `Extern` keeps the interim hole.
      TypeData::Extern => {
        // A direct `as` cast argument of an extern (JS) call is
        // allowed (ADR-0004): the caller asserts the value matches
        // what JavaScript expects at this boundary. Only a
        // genuinely extern callee counts — see
        // `callee_is_genuine_extern`: a resolved `Extern` type
        // alone also arises from `member_result`'s default for
        // generic/`Var`/`Unknown` receivers and from values
        // extracted out of them, and those must not launder the
        // cast.
        let genuine_extern = self.callee_is_genuine_extern(callee);
        self.check_extern_call_args(callee, genuine_extern, arg_refs);
        // Every call on an `Extern` value performs `Js`, except the
        // pure built-in list (one table: `is_pure_extern_callee`) and
        // imported functions known pure by annotation or config
        // (ADR-0016 sources 2+3).
        if pruned.is_extern()
          && !is_pure_extern_callee(&self.path_segments(callee))
          && !self.extern_callee_is_pure(callee)
        {
          self.perform_extern_call(call_id, callee);
        }
        self.call_rows.insert(call_id, EffectRow::empty());
        Type::extern_()
      },
      _ => {
        for arg in arg_refs {
          let _ = self.infer(arg.expr, None);
        }
        self.issues.push(TypeIssue::new(
          TYPE_MISMATCH_CODE,
          format!("expected a function, found {}", pruned.print_abbreviated()),
          IssueAt::Expr(callee),
        ));
        Type::extern_()
      },
    }
  }

  /// Audit #56/E-1: an `Extern` value coerced to a function type
  /// (passed as a callback, bound to a `fn` type, returned as one)
  /// performs `Js` at the coercion site, exactly as calling the
  /// extern directly would — unless the value's path is a known
  /// pure extern callee (the same sources as a direct call).
  /// Without this, `apply(console.log, s)` laundered the effect
  /// through the callee's empty declared row.
  ///
  /// `coercions` is the [`Self::coercion_count`] from before `value` was
  /// checked.
  pub(super) fn note_extern_fn_coercion(
    &mut self,
    value: ExprId,
    expected: &Type,
    found: &Type,
    coercions: usize,
  ) {
    if !self.extern_fn_coercion(expected, found, 0) {
      return;
    }
    if is_pure_extern_callee(&self.path_segments(value)) || self.extern_callee_is_pure(value) {
      return;
    }
    self.perform_extern_coercion(value, coercions);
  }

  /// Whether `found` is an `Extern` (possibly nested in the same
  /// composite shape as `expected`) coerced into a function type.
  fn extern_fn_coercion(&self, expected: &Type, found: &Type, depth: usize) -> bool {
    if depth > 32 {
      return false;
    }
    let expected = self.resolve(expected);
    let found = self.resolve(found);
    let (expected_data, found_data) = (expected.data().clone(), found.data().clone());
    match (&expected_data, &found_data) {
      (TypeData::Function { .. }, TypeData::Extern) => true,
      (TypeData::Union(members), _) => members
        .iter()
        .any(|member| self.extern_fn_coercion(member, &found, depth + 1)),
      (TypeData::Array(e), TypeData::Array(f))
      | (TypeData::Set(e), TypeData::Set(f))
      | (TypeData::Promise(e), TypeData::Promise(f)) => self.extern_fn_coercion(e, f, depth + 1),
      (TypeData::Map(ek, ev), TypeData::Map(fk, fv)) =>
        self.extern_fn_coercion(ek, fk, depth + 1) || self.extern_fn_coercion(ev, fv, depth + 1),
      (TypeData::Tuple(es), TypeData::Tuple(fs)) => es
        .iter()
        .zip(fs.iter())
        .any(|(e, f)| self.extern_fn_coercion(e, f, depth + 1)),
      (TypeData::Record { fields: ef, .. }, TypeData::Record { fields: ff, .. }) =>
        ef.iter().any(|(name, expected_ty)| {
          ff.iter()
            .find(|(found_name, _)| found_name == name)
            .is_some_and(|(_, found_ty)| self.extern_fn_coercion(expected_ty, found_ty, depth + 1))
        }),
      (
        TypeData::Nominal {
          decl: edecl,
          args: eargs,
          ..
        },
        TypeData::Nominal {
          decl: fdecl,
          args: fargs,
          ..
        },
      ) if edecl == fdecl => eargs
        .iter()
        .zip(fargs.iter())
        .any(|(e, f)| self.extern_fn_coercion(e, f, depth + 1)),
      _ => false,
    }
  }

  /// Infers arguments of an `Extern` call, allows direct `as` casts
  /// on genuine extern callees, and runs ADR-0016 escape checks —
  /// expanding literal array/tuple spreads per element and checking
  /// non-literal spreads unconditionally for `ctl`.
  fn check_extern_call_args(&mut self, callee: ExprId, genuine_extern: bool, arg_refs: &[ArgRef]) {
    let mut positional_index = 0_usize;
    let mut after_unknown_spread = false;
    for arg in arg_refs {
      if genuine_extern && !arg.spread && self.cast_arguments.contains(&arg.expr) {
        self.allowed_casts.insert(arg.expr);
      }
      let arg_ty = self.infer(arg.expr, None);
      if arg.spread {
        if genuine_extern {
          match self.body.exprs.get(arg.expr.index()).cloned() {
            Some(Expr::Array(elems) | Expr::Tuple(elems))
              if elems.iter().all(|elem| {
                !matches!(self.body.exprs.get(elem.index()), Some(Expr::Spread(_)))
              }) =>
              for elem in elems {
                let elem_ty = self
                  .expr_types
                  .get(&elem)
                  .cloned()
                  .unwrap_or_else(Type::unknown);
                let promise_ok = if after_unknown_spread {
                  None
                } else {
                  self.extern_param_accepts_promise(callee, None, positional_index)
                };
                self.check_function_escapes_to_js(elem, &elem_ty, promise_ok);
                positional_index += 1;
              },
            _ => {
              self.check_function_escapes_to_js(arg.expr, &arg_ty, None);
              after_unknown_spread = true;
            },
          }
        } else {
          after_unknown_spread = true;
        }
      } else {
        if genuine_extern {
          let promise_ok = if after_unknown_spread && arg.named.is_none() {
            None
          } else {
            self.extern_param_accepts_promise(callee, arg.named.as_deref(), positional_index)
          };
          self.check_function_escapes_to_js(arg.expr, &arg_ty, promise_ok);
        }
        if arg.named.is_none() {
          positional_index += 1;
        }
      }
    }
  }

  /// Reports a synthetic `_` capture (`$capture => …`) passed where a
  /// non-function is expected: the capture lifted the innermost call
  /// argument, so it can never satisfy this parameter — and a
  /// closure's expected-type check is otherwise skipped, leaving
  /// only a confusing downstream mismatch. Names the trap and the
  /// two spellings that mean what the writer most likely meant.
  pub(super) fn capture_argument_mismatch(&mut self, arg: ExprId, expected: &Type, found: &Type) {
    let is_capture = matches!(
      self.body.exprs.get(arg.index()),
      Some(Expr::Closure { params, .. })
        if params.len() == 1 && params[0].name == "$capture" && params[0].ty.is_none()
    );
    if !is_capture {
      return;
    }
    let expected_pruned = self.resolve(expected);
    let found_pruned = self.resolve(found);
    let expected_is_function = matches!(
      expected_pruned.data(),
      TypeData::Function { .. } | TypeData::Var(_) | TypeData::Extern | TypeData::Unknown
    );
    if !expected_is_function && matches!(found_pruned.data(), TypeData::Function { .. }) {
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "expected {}, found {} from a `_` capture; a `_` lifts \
           only the innermost call argument, so this capture is \
           the argument to the inner call, not the outer one — \
           write an explicit arrow `x => f(..., x.field)` or \
           compose it with the outer call as `_.field >> f(..., _)`",
          expected_pruned.print_abbreviated(),
          found_pruned.print_abbreviated(),
        ),
        IssueAt::Expr(arg),
      ));
    }
  }
}

/// Whether a source-slot entry reaches a destructured bind,
/// as a [`SelectorValue`]: the query is whether any step of the
/// bind's selector reaches the entry (`Whole` always reaches; an
/// `Index`/`Field(f)` entry reaches when the selector contains
/// that step, or the bound name itself is the field).
struct EntryReach<'a> {
  slot: &'a TaintSlot,
  reached: bool,
}

impl<'a> EntryReach<'a> {
  fn new(bound: &str, slot: &'a TaintSlot) -> Self {
    let reached =
      matches!(slot, TaintSlot::Whole) || matches!(slot, TaintSlot::Field(field) if field == bound);
    Self { slot, reached }
  }
}

impl SelectorValue<TaintSlot> for EntryReach<'_> {
  const FIRST_STEP_ONLY: bool = false;

  fn selector_step(mut self, step: &TaintSlot) -> Option<Self> {
    self.reached |= match self.slot {
      TaintSlot::Whole => true,
      TaintSlot::Index => step == &TaintSlot::Index,
      TaintSlot::Field(field) => {
        matches!(step, TaintSlot::Field(step_field) if step_field == field)
      },
    };
    Some(self)
  }
}
