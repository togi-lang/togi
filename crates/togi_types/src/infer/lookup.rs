use super::{
  ArgRef,
  BTreeMap,
  BTreeSet,
  Body,
  CallArg,
  Checker,
  EffectRow,
  Expr,
  ExprId,
  ExternProvenance,
  HirTypeId,
  IfCondition,
  IssueAt,
  Item,
  ItemId,
  LowerCtx,
  ModuleItemTree,
  OperationTarget,
  Pattern,
  PatternId,
  SourceFile,
  Statement,
  TaintSlot,
  Type,
  TypeData,
  body_generics,
  call_graph_sccs,
  contains_unknown,
  fn_effect_row,
  fn_return_type,
  infer_body,
  item_signature,
  pattern_names,
};

/// One call argument's traced dep provenance, in call order:
/// `named` is the argument key for a named argument (`None` for a
/// positional one, which also covers spreads, flagged by `spread`
/// and carrying no usable per-parameter provenance). `ty` is the
/// argument's type as known at the traced call site (the traced
/// scan fills it; the provenance-only walks leave it `None`).
#[derive(Clone)]
struct ArgProv {
  named: Option<String>,
  prov: Option<ExternProvenance>,
  ty: Option<Type>,
  spread: bool,
}

/// Caller-argument type substitutions of a traced-body scan,
/// by parameter/binding name (see `seed_param_type_subs`).
type TypeSubs = BTreeMap<String, Type>;

/// The provenance a call with evaluated arguments `args` gives the
/// parameter at positional `index` (or named `param`): a named
/// argument for the parameter wins, else the positional argument at
/// that index; a spread or a missing argument carries none.
fn arg_prov_for(args: &[ArgProv], index: usize, param: &str) -> Option<ExternProvenance> {
  if let Some(arg) = args.iter().find(|arg| arg.named.as_deref() == Some(param)) {
    return if arg.spread { None } else { arg.prov.clone() };
  }
  let positional = args.iter().filter(|arg| arg.named.is_none()).nth(index)?;
  if positional.spread {
    None
  } else {
    positional.prov.clone()
  }
}

/// The type a call with evaluated arguments `args` gives the
/// parameter at positional `index` (or named `param`), as in
/// `arg_prov_for`.
fn arg_ty_for(args: &[ArgProv], index: usize, param: &str) -> Option<Type> {
  if let Some(arg) = args.iter().find(|arg| arg.named.as_deref() == Some(param)) {
    return if arg.spread { None } else { arg.ty.clone() };
  }
  let positional = args.iter().filter(|arg| arg.named.is_none()).nth(index)?;
  if positional.spread {
    None
  } else {
    positional.ty.clone()
  }
}

/// The one type every candidate carries, when they are all
/// present and equal; `None` otherwise (the caller then keeps
/// the recorded type).
fn agree_type(candidates: Vec<Option<Type>>) -> Option<Type> {
  let mut candidates = candidates.into_iter();
  let first = candidates.next()??;
  if candidates.all(|candidate| candidate.as_ref() == Some(&first)) {
    Some(first)
  } else {
    None
  }
}

/// The provenance a pattern-bound name carries from source
/// provenance `arg` through its `selectors`: every alternative
/// must agree, as in `syn_pattern_provenances`.
fn selector_agree_prov(
  arg: Option<&ExternProvenance>,
  selectors: &[Vec<TaintSlot>],
) -> Option<ExternProvenance> {
  let mut candidates: Vec<Option<ExternProvenance>> = selectors
    .iter()
    .map(|selector| arg.and_then(|prov| provenance_apply_selector(prov.clone(), selector)))
    .collect();
  if !candidates.is_empty()
    && candidates
      .iter()
      .all(|candidate| candidate == &candidates[0])
  {
    candidates.remove(0)
  } else {
    None
  }
}

/// The traced provenances of one call's `args` in scanned `body`
/// under `locals` (the `syn_provenance` counterpart of
/// `call_arg_provs`).
fn syn_call_arg_provs(
  checker: &Checker<'_>,
  body: &Body,
  args: &[CallArg],
  locals: &BTreeMap<String, Option<ExternProvenance>>,
  depth: usize,
) -> Vec<ArgProv> {
  args
    .iter()
    .map(|arg| {
      let (named, id, spread) = match arg {
        CallArg::Positional(id) => (None, *id, false),
        CallArg::Named { key, value } => (Some(key.clone()), *value, false),
        CallArg::Spread(id) => (None, *id, true),
      };
      ArgProv {
        named,
        prov: checker.syn_provenance(body, id, locals, depth),
        ty: None,
        spread,
      }
    })
    .collect()
}

/// The `syn_provenance` locals of a traced closure/`fn` body called
/// with arguments `args`: `outer` cloned, then every parameter of
/// `params` (defined in `body`) bound to its caller's argument
/// provenance by position/name — a pattern parameter's bound names
/// through their selectors — replacing any outer entry, exactly as
/// a parameter shadows an outer binding. Parameters no argument
/// reaches carry none.
fn seed_syn_locals(
  body: &Body,
  params: &[togi_hir::Param],
  args: &[ArgProv],
  outer: &BTreeMap<String, Option<ExternProvenance>>,
) -> BTreeMap<String, Option<ExternProvenance>> {
  let mut locals = outer.clone();
  for (index, param) in params.iter().enumerate() {
    let arg = arg_prov_for(args, index, &param.name);
    match param.pattern {
      Some(pattern) => {
        // The synthetic `$paramN` carries the whole argument
        // provenance: the destructure replay at the top of the body
        // (`let <pattern> = $paramN`) re-derives each bound name's
        // provenance from it, so seeding `None` here would clobber
        // the caller-arg provenance seeded for the bound names.
        locals.insert(param.name.clone(), arg.clone());
        for (bound, selectors) in syn_pattern_selectors(body, pattern) {
          locals.insert(bound, selector_agree_prov(arg.as_ref(), &selectors));
        }
      },
      None => {
        locals.insert(param.name.clone(), arg);
      },
    }
  }
  locals
}

/// The substitution/shadow state of a traced closure body in the
/// `init_provenance_depth` walk, called with arguments `args`:
/// the outer substitutions/shadows with every parameter of
/// `params` (defined in `body`) replaced by its caller's argument
/// provenance by position/name (pattern bounds through their
/// selectors), so body references to a parameter resolve to the
/// argument the call site passed.
fn seed_param_subs(
  body: &Body,
  params: &[togi_hir::Param],
  args: &[ArgProv],
  outer_subs: &BTreeMap<String, Option<ExternProvenance>>,
  outer_shadowed: &BTreeSet<String>,
) -> (BTreeMap<String, Option<ExternProvenance>>, BTreeSet<String>) {
  let mut subs = outer_subs.clone();
  let mut shadowed = outer_shadowed.clone();
  for (index, param) in params.iter().enumerate() {
    let arg = arg_prov_for(args, index, &param.name);
    subs.remove(&param.name);
    shadowed.remove(&param.name);
    match param.pattern {
      Some(pattern) => {
        // As in `seed_syn_locals`: the synthetic `$paramN` carries
        // the whole argument provenance so the destructure replay
        // re-derives the bound names from the caller's argument.
        subs.insert(param.name.clone(), arg.clone());
        for (bound, selectors) in syn_pattern_selectors(body, pattern) {
          subs.remove(&bound);
          shadowed.remove(&bound);
          subs.insert(bound, selector_agree_prov(arg.as_ref(), &selectors));
        }
      },
      None => {
        subs.insert(param.name.clone(), arg);
      },
    }
  }
  (subs, shadowed)
}

/// Child expressions of one statement (for reachability walks).
fn stmt_expr_children(stmt: &Statement) -> Vec<ExprId> {
  match stmt {
    Statement::Let {
      init, else_block, ..
    } => else_block.map_or_else(|| vec![*init], |else_id| vec![*init, else_id]),
    Statement::Assign { target, value, .. } => vec![*target, *value],
    Statement::Expr(id) | Statement::Return(Some(id)) => vec![*id],
    Statement::LocalFn { definition, .. } => vec![*definition],
    Statement::For { iterable, body, .. } => {
      let mut ids = vec![*body];
      if let togi_hir::ForIterable::Expr(iterable) = iterable {
        ids.push(*iterable);
      }
      if let togi_hir::ForIterable::Range { start, end, .. } = iterable {
        ids.push(*start);
        ids.push(*end);
      }
      ids
    },
    Statement::While { condition, body } => {
      let mut ids = vec![*body];
      match condition {
        IfCondition::Expr(cond) => ids.push(*cond),
        IfCondition::Let { value, .. } => ids.push(*value),
      }
      ids
    },
    Statement::Return(None)
    | Statement::Break
    | Statement::Continue
    | Statement::Unsupported { .. } => Vec::new(),
  }
}

/// Child expressions of one expression in `body` (for reachability).
#[allow(
  clippy::too_many_lines,
  reason = "one arm per expression kind in the reachability walk"
)]
fn expr_children(body: &Body, expr: &Expr) -> Vec<ExprId> {
  let _ = body;
  match expr {
    Expr::Name(_)
    | Expr::Path(_)
    | Expr::StringLiteral(_)
    | Expr::NumberLiteral(_)
    | Expr::BooleanLiteral(_)
    | Expr::Break
    | Expr::Continue
    | Expr::Unsupported { .. } => Vec::new(),
    Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => vec![*left, *right],
    Expr::Unary { arg, .. }
    | Expr::Spread(arg)
    | Expr::Propagate(arg)
    | Expr::Try(arg)
    | Expr::Await(arg)
    | Expr::Unsafe(arg) => vec![*arg],
    Expr::Array(elems) | Expr::Tuple(elems) => elems.clone(),
    Expr::Record { fields } => fields
      .iter()
      .map(|field| match field {
        togi_hir::RecordField::Field { value, .. } => *value,
        togi_hir::RecordField::Spread(spread) => *spread,
      })
      .collect(),
    Expr::Template { exprs, .. } => exprs.clone(),
    Expr::If {
      condition,
      then_branch,
      else_branch,
    } => {
      let mut ids = vec![
        match condition {
          IfCondition::Expr(cond) => *cond,
          IfCondition::Let { value, .. } => *value,
        },
        *then_branch,
      ];
      ids.extend(*else_branch);
      ids
    },
    Expr::Range { start, end, .. } => vec![*start, *end],
    Expr::New { callee, args } => {
      let mut ids = vec![*callee];
      ids.extend(args.iter().copied());
      ids
    },
    Expr::Index { object, index } => vec![*object, *index],
    Expr::Match { subject, arms } => {
      let mut ids = vec![*subject];
      for arm in arms {
        ids.extend(arm.guard);
        ids.push(arm.body);
      }
      ids
    },
    Expr::Return(value) => value.iter().copied().collect(),
    Expr::Member { object, .. } => vec![*object],
    Expr::Call { callee, args, .. } => {
      let mut ids = vec![*callee];
      for arg in args {
        ids.push(match arg {
          CallArg::Positional(arg) | CallArg::Spread(arg) => *arg,
          CallArg::Named { value, .. } => *value,
        });
      }
      ids
    },
    Expr::Closure { body, .. } => vec![*body],
    Expr::Handle { expr, clauses } => {
      let mut ids = vec![*expr];
      for clause in clauses {
        match clause {
          togi_hir::HandlerClause::Operation {
            body: clause_body, ..
          }
          | togi_hir::HandlerClause::Return {
            body: clause_body, ..
          } => ids.push(*clause_body),
        }
      }
      ids
    },
    Expr::Jsx {
      tag,
      attributes,
      children,
    } => {
      let mut ids = Vec::new();
      if let togi_hir::JsxTag::Component(tag_expr) = tag {
        ids.push(*tag_expr);
      }
      for attribute in attributes {
        ids.push(attribute.value());
      }
      ids.extend(children.iter().copied());
      ids
    },
    Expr::Block { statements, tail } => {
      let mut ids: Vec<ExprId> = statements.iter().flat_map(stmt_expr_children).collect();
      ids.extend(*tail);
      ids
    },
  }
}

/// Every expression index reachable from `root` in `body`.
fn reachable_exprs(body: &Body, root: ExprId) -> BTreeSet<usize> {
  let mut seen: BTreeSet<usize> = BTreeSet::new();
  let mut stack = vec![root];
  while let Some(id) = stack.pop() {
    if !seen.insert(id.index()) {
      continue;
    }
    if let Some(expr) = body.exprs.get(id.index()) {
      stack.extend(expr_children(body, expr));
    }
  }
  seen
}

/// A closure value resolved in the body being checked, with the
/// substitution/shadow state its captured environment traces under
/// (factory/block locals layered under the caller's state).
/// One traced block exit: its value expression (`None` for a
/// bare `return`) with the substitution state at that point.
type TracedBlockExit = (
  Option<ExprId>,
  BTreeMap<String, Option<ExternProvenance>>,
  BTreeSet<String>,
);

/// One scanned block exit: its value expression with the
/// sequential locals in effect at that point.
type SynBlockExit = (Option<ExprId>, BTreeMap<String, Option<ExternProvenance>>);

struct TracedClosure {
  params: Vec<togi_hir::Param>,
  body: ExprId,
  subs: BTreeMap<String, Option<ExternProvenance>>,
  shadowed: BTreeSet<String>,
  /// Caller-argument types the captured environment traces under,
  /// threaded alongside `subs` through factory calls and returned
  /// closures so a factory-captured parameter keeps the outer call
  /// site's argument type (see `seed_param_type_subs`).
  type_subs: TypeSubs,
}

/// One traced block exit with the type-substitution state in effect
/// at that point, alongside the provenance state.
type TracedBlockExitT = (
  Option<ExprId>,
  BTreeMap<String, Option<ExternProvenance>>,
  BTreeSet<String>,
  TypeSubs,
);

/// A closure value resolved syntactically in some scanned body,
/// with that body's sequential locals as its captured environment.
struct SynClosure {
  body: Body,
  params: Vec<togi_hir::Param>,
  inner: ExprId,
  locals: BTreeMap<String, Option<ExternProvenance>>,
}

/// Whether tracing a callee through a closure binding decided
/// its provenance (`Traced`, possibly carrying none) or did not
/// apply (`Untraced`, identifiers fall through to the declared
/// return-type provenance).
enum TracedCall {
  Untraced,
  Traced(Option<ExternProvenance>),
}

/// Whether a computed receiver carries traced provenance for the
/// escape verdicts: `Untracked` leaves the syntactic-root checks
/// in charge; `Verdict` carries the (possibly undecidable)
/// verdict.
enum ReceiverVerdict {
  Untracked,
  Verdict(Option<bool>),
}

impl Checker<'_> {
  pub(super) fn lookup(&mut self, name: &str) -> Option<Type> {
    for scope in self.scopes.iter().rev() {
      if let Some(ty) = scope.get(name) {
        return Some(ty.clone());
      }
    }
    if let Some(ty) = self.module_lets.get(name) {
      return Some(ty.clone());
    }
    // A top-level `let` (annotation cached) or function of this module.
    if let Some(ty) = self.module_binding(name) {
      self.module_lets.insert(name.to_owned(), ty.clone());
      return Some(ty);
    }
    // An import.
    if let Some(ty) = self.import_binding_type(name) {
      self.module_lets.insert(name.to_owned(), ty.clone());
      return Some(ty);
    }
    if togi_hir::JS_GLOBALS.contains(&name) {
      return Some(Type::extern_());
    }
    None
  }

  pub(super) fn module_binding(&mut self, name: &str) -> Option<Type> {
    for item in self.tree.items.clone() {
      match &item {
        Item::Function(fn_item) if fn_item.name == name && !fn_item.is_method() => {
          return Some(self.module_fn_type(fn_item.id));
        },
        Item::TopLevel(top) => {
          if let Some(ty) = self.top_level_let_annotation(top.id, name) {
            return Some(ty);
          }
          // Only probe this item's inferred binding type when it
          // actually binds `name`: probing every top-level item would
          // create query dependencies the call-graph SCC cannot see
          // (and could cycle through `fn_return_type`).
          let top_body = togi_hir::function_body(self.db, self.file, top.id);
          let binds_name = top_body.statements.iter().any(|statement| {
            matches!(statement, Statement::Let { pattern, .. }
              if pattern_names(&top_body, *pattern).iter().any(|bound| bound == name))
          });
          if !binds_name {
            continue;
          }
          // An unannotated top-level `let` from an earlier item (or any
          // top-level `let` seen from a function body): reuse that
          // item's inferred binding type when it is fully determined.
          // Top-level-to-top-level lookups only go backwards in source
          // order, so this chain cannot cycle.
          if self.allows_top_infer(top.id)
            && !self.in_same_cyclic_scc(top.id)
            && let Some(bound) = infer_body(self.db, self.package, self.file, top.id)
              .bindings
              .iter()
              .find(|binding| binding.name == name)
              .map(|binding| binding.ty.clone())
            && !contains_unknown(&bound)
            && !bound.is_extern()
          {
            return Some(bound);
          }
        },
        _ => {},
      }
    }
    None
  }

  /// Whether inferring the top-level item `target` from this body is
  /// acyclic: function/export-default bodies may read any top-level
  /// `let`; a top-level body may read only earlier ones (sequential
  /// top-level scope).
  pub(super) fn allows_top_infer(&self, target: ItemId) -> bool {
    match self.tree.items.get(self.item_id.index()) {
      Some(Item::Function(_) | Item::ExportDefault(_)) => true,
      Some(Item::TopLevel(_)) => target.index() < self.item_id.index(),
      _ => false,
    }
  }

  /// The annotation of a top-level `let name: T = …` item, if written.
  pub(super) fn top_level_let_annotation(&self, item: ItemId, name: &str) -> Option<Type> {
    let body = togi_hir::function_body(self.db, self.file, item);
    for statement in &body.statements {
      if let Statement::Let {
        pattern,
        ty: Some(ty),
        ..
      } = statement
        && let Some(Pattern::Identifier { name: bound, .. } | Pattern::Bind { name: bound, .. }) =
          body.patterns.get(pattern.index())
        && bound == name
      {
        let shim = ModuleItemTree {
          items: self.tree.items.clone(),
          types: body.types.clone(),
        };
        let mut ctx2 = LowerCtx::for_body(
          self.db,
          self.package,
          self.file,
          BTreeMap::new(),
          IssueAt::Item,
        );
        return Some(ctx2.lower(&shim, self.file, *ty, false));
      }
    }
    None
  }

  /// The call-graph components of this module, fetched lazily (see
  /// [`call_graph_sccs`]).
  pub(super) fn scc_map(&mut self) -> &BTreeMap<u32, (u32, bool)> {
    self.sccs.get_or_insert_with(|| {
      call_graph_sccs(self.db, self.package, self.file)
        .into_iter()
        .map(|(index, component, cyclic)| (index, (component, cyclic)))
        .collect()
    })
  }

  /// Whether `other` shares a cyclic call-graph component with the item
  /// being checked. Such pairs must never be inferred through each
  /// other (the return type cannot be discovered mutually), which is
  /// what keeps salsa query cycles impossible here.
  pub(super) fn in_same_cyclic_scc(&mut self, other: ItemId) -> bool {
    let mine = u32::try_from(self.item_id.index()).unwrap_or(u32::MAX);
    let theirs = u32::try_from(other.index()).unwrap_or(u32::MAX);
    let map = self.scc_map();
    match (map.get(&mine), map.get(&theirs)) {
      (Some((component, cyclic)), Some((other_component, _))) =>
        component == other_component && *cyclic,
      _ => false,
    }
  }

  /// Instantiates a signature into a function type: parameters and the
  /// given return type share one fresh variable per generic parameter.
  /// `given_args` (a turbofish) pins the generic parameters directly;
  /// a parameter without an annotation gets a fresh variable.
  pub(super) fn instantiate_signature(
    &mut self,
    sig: &crate::signatures::FnSignature,
    ret_override: Option<&Type>,
    row_override: Option<&EffectRow>,
    given_args: Option<&[Type]>,
  ) -> Type {
    let sig = sig.clone();
    self.instantiate_row_vars.clear();
    let mut map: BTreeMap<(String, u32), Type> = BTreeMap::new();
    if let Some(given) = given_args {
      for (index, ty) in given.iter().enumerate() {
        map.insert(
          (sig.owner.clone(), u32::try_from(index).unwrap_or(u32::MAX)),
          ty.clone(),
        );
      }
    }
    let owner = sig.owner.clone();
    let mut params: Vec<Type> = Vec::new();
    for param in &sig.params {
      let ty = match &param.ty {
        Some(ty) => self.instantiate_with(&mut map, &owner, ty),
        None => self.fresh(),
      };
      params.push(ty);
    }
    let ret = match ret_override.or(sig.return_type.as_ref()) {
      Some(ty) => {
        let ty = ty.clone();
        self.instantiate_with(&mut map, &owner, &ty)
      },
      None => self.fresh(),
    };
    let owners = vec![owner.clone()];
    let row = row_override
      .or(sig.effects.as_ref())
      .map_or_else(EffectRow::empty, |declared| {
        self.instantiate_effect_row(declared, &owners, &map)
      });
    Type::function_with_effects(params, ret, row)
  }

  /// The row a same-module callee `item` should be checked against:
  /// an SCC-compute override, else its declared row, else (when the
  /// caller is not the callee itself) its inferred row from
  /// [`fn_effect_row`].
  pub(super) fn callee_row(
    &self,
    sig: &crate::signatures::FnSignature,
    item: ItemId,
  ) -> Option<EffectRow> {
    if let Some(row) = &sig.effects {
      return Some(row.clone());
    }
    if let Some(override_row) = self
      .scc_overrides
      .as_ref()
      .and_then(|overrides| overrides.get(&item).cloned())
    {
      return Some(override_row);
    }
    if item == self.item_id {
      // A self-call: the body's own performed row already counts
      // every direct effect; the recursive call adds nothing new.
      return None;
    }
    Some(fn_effect_row(self.db, self.package, self.file, item))
  }

  /// The type of a same-module function used as a value: its annotated
  /// signature, or — when the return type is unannotated and the
  /// function is not in a recursive cycle — the inferred return type
  /// from [`fn_return_type`]. An inferred return with undetermined
  /// parts (`Unknown` after pruning) falls back to a fresh variable,
  /// as before SCC propagation existed.
  pub(super) fn module_fn_type(&mut self, item: ItemId) -> Type {
    let sig = item_signature(self.db, self.package, self.file, item);
    let row = self.callee_row(&sig, item);
    if sig.return_type.is_some() || self.in_same_cyclic_scc(item) {
      return self.instantiate_signature(&sig, None, row.as_ref(), None);
    }
    match fn_return_type(self.db, self.package, self.file, item) {
      Some(ret) if !contains_unknown(&ret) =>
        self.instantiate_signature(&sig, Some(&ret), row.as_ref(), None),
      _ => self.instantiate_signature(&sig, None, row.as_ref(), None),
    }
  }

  pub(super) fn signature_function_type(
    &mut self,
    sig: &crate::signatures::FnSignature,
    row_override: Option<&EffectRow>,
  ) -> Type {
    self.instantiate_signature(sig, None, row_override, None)
  }

  /// The signature of the imported function `name` refers to (traced
  /// to its origin declaration), with its origin item.
  pub(super) fn imported_signature(
    &self,
    name: &str,
  ) -> Option<(crate::signatures::FnSignature, Option<(SourceFile, ItemId)>)> {
    for item in &self.tree.items {
      if let Item::Import(import) = item
        && let Some(binding) = import.bindings.iter().find(|binding| binding.local == name)
      {
        let source = import.source.as_deref()?;
        let target =
          crate::signatures::target_module(self.db, self.package, self.file.path(self.db), source)?;
        if binding.kind == togi_hir::ImportBindingKind::Namespace {
          return None;
        }
        let (origin_file, origin_name) = crate::signatures::export_origin(
          self.db,
          self.package,
          target,
          &binding.imported,
          &mut BTreeSet::new(),
        )?;
        let origin_tree = togi_hir::module_item_tree(self.db, origin_file);
        for origin_item in &origin_tree.items {
          if let Item::Function(fn_item) = origin_item
            && fn_item.name == origin_name
            && !fn_item.is_method()
          {
            return Some((
              item_signature(self.db, self.package, origin_file, fn_item.id),
              Some((origin_file, fn_item.id)),
            ));
          }
        }
        return None;
      }
    }
    None
  }

  /// The signature and instantiated function type of a namespace-
  /// qualified imported togi function (`ns.exported`), if `object`
  /// names an unshadowed namespace import whose export is a function
  /// (including re-exports). Returns `None` for JavaScript/npm
  /// namespaces, locally shadowed names, and non-function exports.
  pub(super) fn namespace_function_binding(
    &mut self,
    object: ExprId,
    name: &str,
  ) -> Option<(crate::signatures::FnSignature, Type)> {
    let Some(Expr::Name(namespace)) = self.body.exprs.get(object.index()) else {
      return None;
    };
    let (sig, origin) = self.resolve_callee_signature(&[namespace.clone(), name.to_owned()])?;
    let inferred_ret = if sig.return_type.is_some() {
      None
    } else {
      origin.and_then(|(origin_file, item)| {
        fn_return_type(self.db, self.package, origin_file, item)
          .filter(|ret| !contains_unknown(ret))
      })
    };
    let row = self.imported_row(&sig, origin);
    let fn_ty = self.instantiate_signature(&sig, inferred_ret.as_ref(), row.as_ref(), None);
    Some((sig, fn_ty))
  }

  /// The row an imported callee performs: its declared row, else its
  /// inferred row from its origin module.
  pub(super) fn imported_row(
    &self,
    sig: &crate::signatures::FnSignature,
    origin: Option<(SourceFile, ItemId)>,
  ) -> Option<EffectRow> {
    if let Some(row) = &sig.effects {
      return Some(row.clone());
    }
    origin.map(|(file, item)| fn_effect_row(self.db, self.package, file, item))
  }

  /// The function type of an imported effect operation `name`, if the
  /// import names one (`import { log } from …`).
  pub(super) fn imported_operation_type(&mut self, name: &str) -> Option<Type> {
    for item in &self.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      let Some(binding) = import.bindings.iter().find(|binding| binding.local == name) else {
        continue;
      };
      if binding.kind != togi_hir::ImportBindingKind::Named {
        return None;
      }
      let source = import.source.as_deref()?;
      let target =
        crate::signatures::target_module(self.db, self.package, self.file.path(self.db), source)?;
      let (origin_file, origin_name) = crate::signatures::export_origin(
        self.db,
        self.package,
        target,
        &binding.imported,
        &mut BTreeSet::new(),
      )?;
      let origin_tree = togi_hir::module_item_tree(self.db, origin_file);
      for origin_item in &origin_tree.items {
        if let Item::Effect(effect_item) = origin_item
          && effect_item
            .operations
            .iter()
            .any(|operation| operation.name == origin_name)
        {
          let target = OperationTarget {
            effect: effect_item.name.clone(),
            operation: origin_name.clone(),
            module: origin_file.path(self.db).to_owned(),
            item: u32::try_from(effect_item.id.index()).unwrap_or(u32::MAX),
            exported: true,
            ctl: effect_item
              .operations
              .iter()
              .find(|operation| operation.name == origin_name)
              .is_some_and(|operation| operation.ctl),
          };
          return self.operation_type(&target);
        }
      }
      return None;
    }
    None
  }

  pub(super) fn import_binding_type(&mut self, name: &str) -> Option<Type> {
    if let Some((sig, origin)) = self.imported_signature(name) {
      let row = self.imported_row(&sig, origin);
      return Some(self.signature_function_type(&sig, row.as_ref()));
    }
    if let Some(ty) = self.imported_operation_type(name) {
      return Some(ty);
    }
    // An import that names no origin function (a value, a namespace, a
    // JavaScript module) is the interim `Extern`.
    for item in &self.tree.items {
      if let Item::Import(import) = item
        && import.bindings.iter().any(|binding| binding.local == name)
      {
        return Some(Type::extern_());
      }
    }
    None
  }

  /// Whether a module-level `let`/`fn` item of this module binds
  /// `name`, shadowing any import of the same name. This is a
  /// syntactic scan (no type inference), mirroring the bindings
  /// [`lookup`](Self::lookup) prefers over imports.
  fn module_level_binds(&self, name: &str) -> bool {
    for item in &self.tree.items {
      match &item {
        Item::Function(fn_item) if !fn_item.is_method() && fn_item.name == name => {
          return true;
        },
        Item::TopLevel(top) => {
          let body = togi_hir::function_body(self.db, self.file, top.id);
          let binds = body.statements.iter().any(|statement| {
            matches!(statement, Statement::Let { pattern, .. }
              if pattern_names(&body, *pattern).iter().any(|bound| bound == name))
          });
          if binds {
            return true;
          }
        },
        _ => {},
      }
    }
    false
  }

  /// Whether the `Extern` callee at `callee` is an imported function
  /// known pure (ADR-0016 sources 2+3): annotated
  /// `/* @__NO_SIDE_EFFECTS__ */` in the dependency, or listed in a
  /// `togi.pureFunctions` config. A local scope binding or a
  /// module-level `let`/`fn` shadowing the import name disqualifies
  /// it; a namespace import counts only its direct member
  /// (`dep.fn()`).
  pub(super) fn extern_callee_is_pure(&mut self, callee: ExprId) -> bool {
    let segments = self.path_segments(callee);
    let Some(head) = segments.first() else {
      return false;
    };
    if self.scopes.iter().any(|scope| scope.contains_key(head)) {
      return false;
    }
    if self.module_level_binds(head) {
      return false;
    }
    for item in self.tree.items.clone() {
      let Item::Import(import) = &item else {
        continue;
      };
      let Some(source) = import.source.as_deref() else {
        continue;
      };
      let Some(binding) = import
        .bindings
        .iter()
        .find(|binding| &binding.local == head)
      else {
        continue;
      };
      let imported = if binding.kind == togi_hir::ImportBindingKind::Namespace {
        if segments.len() != 2 {
          return false;
        }
        segments[1].clone()
      } else {
        if segments.len() != 1 {
          return false;
        }
        binding.imported.clone()
      };
      if crate::pkg_interface::split_bare(source).is_some() {
        return crate::pkg_interface::bare_pkg_fn_is_pure(self.db, self.package, source, &imported);
      }
      let file_abs = std::path::Path::new(self.package.root(self.db)).join(self.file.path(self.db));
      let from_dir = file_abs.parent().map_or_else(
        || std::path::Path::new(".").to_path_buf(),
        std::path::Path::to_path_buf,
      );
      return crate::pkg_interface::relative_fn_is_pure(&from_dir, source, &imported);
    }
    false
  }

  /// Whether the declared return of the `arg_index`-th (or named
  /// `arg_name`) parameter of the genuine extern callee at `callee`
  /// accepts a `Promise`, read from the imported function's `.d.ts`
  /// declaration (ADR-0016): `Some(true)`/`Some(false)` on positive
  /// evidence, `None` when the callee is no import of this module
  /// (a JavaScript global, a member chain on a computed receiver,
  /// a shadowed name) or the declaration shape is undecidable.
  #[allow(
    clippy::too_many_lines,
    reason = "provenance pre-check plus the import-root verdict chains"
  )]
  pub(super) fn extern_param_accepts_promise(
    &mut self,
    callee: ExprId,
    arg_name: Option<&str>,
    arg_index: usize,
  ) -> Option<bool> {
    let segments = self.path_segments(callee);
    let head = segments.first()?;
    // A receiver binding carrying dep provenance (an extracted
    // `dep.api`, a destructured member, a call result on a dep root)
    // is decided by that provenance through the member chain the
    // callee spelling adds, not by its syntactic root shape.
    if let Some(prov) = self.head_provenance(head) {
      if let Some(verdict) =
        self.provenance_param_verdict(&prov, &segments[1 ..], arg_name, arg_index)
      {
        return Some(verdict);
      }
      let full = provenance_full_chain(&prov, &segments[1 ..]);
      return full.last().and_then(|member| {
        crate::pkg_interface::dts_param_accepts_promise(
          self.db,
          self.package,
          self.file.path(self.db),
          provenance_source(&prov),
          member,
          arg_name,
          arg_index,
        )
      });
    }
    // A computed receiver (`f().register(…)`, `($capture).register(…)`
    // inside a pipe): decompose the member chain to its base
    // expression and decide by the base's traced provenance.
    if let ReceiverVerdict::Verdict(verdict) =
      self.receiver_param_verdict(callee, arg_name, arg_index)
    {
      return verdict;
    }
    if self.scopes.iter().any(|scope| scope.contains_key(head)) || self.module_level_binds(head) {
      return None;
    }
    for item in &self.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      let Some(binding) = import
        .bindings
        .iter()
        .find(|binding| &binding.local == head)
      else {
        continue;
      };
      let source = import.source.as_deref()?;
      if binding.kind != togi_hir::ImportBindingKind::Namespace && segments.len() > 1 {
        // A member call on a named-import object (`api.register(cb)`,
        // `api.sub.register(cb)`): resolve the root binding's type,
        // then walk member → member… to the called member — that
        // verdict is authoritative. Only when the walk is undecidable
        // fall back to the member name as a top-level declaration
        // (exactly as for a direct `register(cb)` import).
        let chain: Vec<String> = segments[1 ..].to_vec();
        if let Some(verdict) = self.dts_member_param_accepts_promise(
          source,
          &binding.imported.clone(),
          &chain,
          arg_name,
          arg_index,
        ) {
          return Some(verdict);
        }
        let member = segments.last()?.clone();
        return crate::pkg_interface::dts_param_accepts_promise(
          self.db,
          self.package,
          self.file.path(self.db),
          source,
          &member,
          arg_name,
          arg_index,
        );
      }
      if binding.kind == togi_hir::ImportBindingKind::Namespace && segments.len() > 2 {
        // A member-chain call through a namespace import
        // (`dep.api.register(cb)`, `dep.a.b.register(cb)`): the
        // first member is the exported root object, the rest of the
        // chain walks its type member by member.
        let chain: Vec<String> = segments[2 ..].to_vec();
        if let Some(verdict) = self.dts_member_param_accepts_promise(
          source,
          &segments[1].clone(),
          &chain,
          arg_name,
          arg_index,
        ) {
          return Some(verdict);
        }
        let member = segments.last()?.clone();
        return crate::pkg_interface::dts_param_accepts_promise(
          self.db,
          self.package,
          self.file.path(self.db),
          source,
          &member,
          arg_name,
          arg_index,
        );
      }
      let imported = if binding.kind == togi_hir::ImportBindingKind::Namespace {
        if segments.len() != 2 {
          return None;
        }
        segments[1].clone()
      } else {
        if segments.len() != 1 {
          return None;
        }
        binding.imported.clone()
      };
      return crate::pkg_interface::dts_param_accepts_promise(
        self.db,
        self.package,
        self.file.path(self.db),
        source,
        &imported,
        arg_name,
        arg_index,
      );
    }
    None
  }

  /// Whether the declared type of the member at `target` (an
  /// assignment target such as `el.onclick`) accepts a function
  /// performing `Async`: read from the root import's `.d.ts` object
  /// declaration (`export declare const el: { onclick: () => void }`).
  /// `Some(false)` only on positive evidence of a concrete
  /// non-`Promise` return; `None` otherwise (the `ctl` prohibition
  /// in `check_function_escapes_to_js` is unconditional).
  pub(super) fn extern_member_accepts_promise(&mut self, target: ExprId) -> Option<bool> {
    // A computed receiver (`f().onclick = …`): decide by the
    // receiver base's traced provenance through the member chain.
    if let Some((base, chain)) = member_chain_base(&self.body, target)
      && !chain.is_empty()
      && !matches!(
        self.body.exprs.get(base.index()),
        Some(Expr::Name(_) | Expr::Path(_))
      )
      && let Some(prov) = self.init_provenance(base)
    {
      return self.provenance_member_verdict(&prov, &chain);
    }
    let segments = self.path_segments(target);
    if segments.len() < 2 {
      return None;
    }
    let head = segments.first()?;
    // As for member calls, a provenance-tracked receiver (`let el =
    // dep.el; el.onclick = …`) is decided by its dep provenance
    // through the assigned member chain.
    if let Some(prov) = self.head_provenance(head) {
      return self.provenance_member_verdict(&prov, &segments[1 ..]);
    }
    if self.scopes.iter().any(|scope| scope.contains_key(head)) || self.module_level_binds(head) {
      return None;
    }
    for item in &self.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      let Some(binding) = import
        .bindings
        .iter()
        .find(|binding| &binding.local == head)
      else {
        continue;
      };
      let source = import.source.as_deref()?;
      let (object_name, chain): (String, Vec<String>) =
        if binding.kind == togi_hir::ImportBindingKind::Namespace {
          if segments.len() < 3 {
            return None;
          }
          (segments[1].clone(), segments[2 ..].to_vec())
        } else {
          (binding.imported.clone(), segments[1 ..].to_vec())
        };
      let text = self.read_extern_dts_text(source)?;
      return dts_member_value_accepts_promise(&text, &object_name, &chain, 0);
    }
    None
  }

  /// The dep provenance of the receiver binding `head`, when a
  /// local provenance-tracked binding or a module-level `let`
  /// decides it: `Some` is authoritative for the escape checks,
  /// `None` with a deciding local/module binding means no
  /// provenance (the syntactic import-root checks then stand down),
  /// and `None` otherwise leaves the import-root checks in charge.
  fn head_provenance(&self, head: &str) -> Option<ExternProvenance> {
    if let Some(prov) = self.binding_provenance(head) {
      return Some(prov);
    }
    if self.name_locally_live(head) {
      return None;
    }
    if self.module_level_binds(head) {
      return self.module_binding_provenance(head);
    }
    None
  }

  /// The `Promise` verdict for a member call whose receiver is a
  /// computed expression (`f().register(…)`, a pipe capture):
  /// `Some(verdict)` when the receiver base carries traced
  /// provenance, `None` when it carries none (the syntactic-root
  /// checks then stand). The verdict itself may be `None` on
  /// undecidable declarations, exactly as for a tracked head.
  fn receiver_param_verdict(
    &self,
    callee: ExprId,
    arg_name: Option<&str>,
    arg_index: usize,
  ) -> ReceiverVerdict {
    let Some((base, chain)) = member_chain_base(&self.body, callee) else {
      return ReceiverVerdict::Untracked;
    };
    if chain.is_empty() {
      return ReceiverVerdict::Untracked;
    }
    let Some(prov) = self.init_provenance(base) else {
      return ReceiverVerdict::Untracked;
    };
    let verdict = self.provenance_param_verdict(&prov, &chain, arg_name, arg_index);
    let verdict = verdict.or_else(|| {
      let full = provenance_full_chain(&prov, &chain);
      full.last().and_then(|member| {
        crate::pkg_interface::dts_param_accepts_promise(
          self.db,
          self.package,
          self.file.path(self.db),
          provenance_source(&prov),
          member,
          arg_name,
          arg_index,
        )
      })
    });
    ReceiverVerdict::Verdict(verdict)
  }

  /// The `Promise` verdict for one parameter of the function at
  /// `rest` (the callee chain past its provenance-tracked head) of
  /// the value carrying `prov`.
  fn provenance_param_verdict(
    &self,
    prov: &ExternProvenance,
    rest: &[String],
    arg_name: Option<&str>,
    arg_index: usize,
  ) -> Option<bool> {
    let text = self.read_extern_dts_text(provenance_source(prov))?;
    match prov {
      ExternProvenance::Namespace(_) => {
        let (object, chain) = rest.split_first()?;
        dts_member_param_accepts_promise(&text, object, chain, arg_name, arg_index, 0)
      },
      ExternProvenance::Object {
        object_name, chain, ..
      } => {
        let mut full = chain.clone();
        full.extend(rest.iter().cloned());
        if full.is_empty() {
          // The alias itself is the called function: its top-level
          // declaration's parameter decides.
          let params = dts_top_level_fn_params_text(&text, object_name)?;
          dts_param_verdict(&params, arg_name, arg_index)
        } else {
          dts_member_param_accepts_promise(&text, object_name, &full, arg_name, arg_index, 0)
        }
      },
      ExternProvenance::Inline { inner, chain, .. } => {
        let mut full = chain.clone();
        full.extend(rest.iter().cloned());
        if full.is_empty() {
          return None;
        }
        dts_inner_param_accepts_promise(&text, inner, &full, arg_name, arg_index, 0)
      },
    }
  }

  /// Whether the member value at the end of `rest` (the assignment
  /// target chain past its provenance-tracked head) accepts a
  /// `Promise`, for the value carrying `prov`.
  fn provenance_member_verdict(&self, prov: &ExternProvenance, rest: &[String]) -> Option<bool> {
    let text = self.read_extern_dts_text(provenance_source(prov))?;
    match prov {
      ExternProvenance::Namespace(_) => {
        let (object, chain) = rest.split_first()?;
        if chain.is_empty() {
          return None;
        }
        dts_member_value_accepts_promise(&text, object, chain, 0)
      },
      ExternProvenance::Object {
        object_name, chain, ..
      } => {
        let mut full = chain.clone();
        full.extend(rest.iter().cloned());
        dts_member_value_accepts_promise(&text, object_name, &full, 0)
      },
      ExternProvenance::Inline { inner, chain, .. } => {
        let mut full = chain.clone();
        full.extend(rest.iter().cloned());
        dts_inner_value_accepts_promise(&text, inner, &full, 0)
      },
    }
  }

  /// The dep provenance of the root `name` in this body: a recorded
  /// local binding, a deciding local binding without provenance
  /// (no evidence is `None`, never a fall-through to the import),
  /// a module-level binding's syntactic provenance, or the import
  /// binding itself.
  pub(super) fn name_provenance(&self, name: &str) -> Option<ExternProvenance> {
    // A pipe capture (`api |> _.register(…)` lowers the right side
    // to `$capture => $capture.register(…)`, applied to the piped
    // value): the capture carries the piped receiver's provenance
    // while that closure body is inferred. Piped values that
    // themselves read a capture resolve to none here (the scan
    // shadows `$capture`), so nested captures stay conservative.
    if name == "$capture"
      && let Some(prov) = self.pipe_capture_provenance()
    {
      return Some(prov);
    }
    if let Some(prov) = self.binding_provenance(name) {
      return Some(prov);
    }
    if self.name_locally_live(name) {
      return None;
    }
    if self.module_level_binds(name) {
      return self.module_binding_provenance(name);
    }
    self.import_provenance(name)
  }

  /// The provenances of every pipe-capture closure's piped value
  /// in this body, when the provenanced ones all agree on one: an
  /// unprovenanced capture neither matches nor poisons the others
  /// (name-only fallback; expression sites use
  /// `pipe_capture_provenance_for`).
  fn pipe_capture_provenance(&self) -> Option<ExternProvenance> {
    let mut shadowed = BTreeSet::new();
    shadowed.insert("$capture".to_owned());
    let mut result: Option<ExternProvenance> = None;
    for expr in &self.body.exprs {
      let Expr::Pipe { left, right } = expr else {
        continue;
      };
      let Some(Expr::Closure { params, .. }) = self.body.exprs.get(right.index()).cloned() else {
        continue;
      };
      if params.len() != 1 || params[0].name != "$capture" {
        continue;
      }
      let Some(prov) = self.init_provenance_depth(*left, 0, &shadowed, &BTreeMap::new()) else {
        continue;
      };
      if result.as_ref().is_none() {
        result = Some(prov);
      } else if result.as_ref() != Some(&prov) {
        return None;
      }
    }
    result
  }

  /// The provenance the `$capture` at expression `capture` carries:
  /// only its own pipe's left side, found as the innermost pipe
  /// capture closure whose body reaches `capture`, resolved under
  /// the caller's tracing substitution (`shadowed`/`subs`): a pipe
  /// inside a traced closure body resolves its left side through
  /// the seeded parameter substitutions, so `x |> _.register(…)`
  /// inside `(x) => …` called with a provenanced argument carries
  /// that argument's provenance at the capture. An unprovenanced
  /// owning pipe carries none and poisons no other capture.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn pipe_capture_provenance_for(
    &self,
    capture: ExprId,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    let mut best: Option<(usize, ExprId)> = None;
    for expr in &self.body.exprs {
      let Expr::Pipe { left, right } = expr else {
        continue;
      };
      let Some(Expr::Closure {
        params,
        body: inner,
        ..
      }) = self.body.exprs.get(right.index()).cloned()
      else {
        continue;
      };
      if params.len() != 1 || params[0].name != "$capture" {
        continue;
      }
      let reached = reachable_exprs(&self.body, inner);
      if !reached.contains(&capture.index()) {
        continue;
      }
      let size = reached.len();
      if best.as_ref().is_none_or(|(best_size, _)| size < *best_size) {
        best = Some((size, *left));
      }
    }
    let (_, left) = best?;
    // The capture's own `$capture` shadows any outer capture, but
    // every other name in the left side resolves under the caller's
    // tracing substitution (seeded parameters included).
    let mut capture_shadowed = shadowed.clone();
    capture_shadowed.insert("$capture".to_owned());
    let mut capture_subs = subs.clone();
    capture_subs.remove("$capture");
    self.init_provenance_depth(left, 0, &capture_shadowed, &capture_subs)
  }

  /// The dep provenance an import binding introduces: the whole
  /// namespace, or the imported object itself, for any non-togi
  /// source (bare packages and relative `.js`/`.d.ts` alike).
  fn import_provenance(&self, local: &str) -> Option<ExternProvenance> {
    for item in &self.tree.items {
      let Item::Import(item) = item else {
        continue;
      };
      let Some(binding) = item.bindings.iter().find(|binding| binding.local == local) else {
        continue;
      };
      let source = item.source.as_deref()?;
      if togi_hir::is_togi_specifier(source) {
        return None;
      }
      return Some(match binding.kind {
        togi_hir::ImportBindingKind::Namespace => ExternProvenance::Namespace(source.to_owned()),
        _ => ExternProvenance::Object {
          source: source.to_owned(),
          object_name: binding.imported.clone(),
          chain: Vec::new(),
        },
      });
    }
    None
  }

  /// The dep provenance of an initializer/transfer source in this
  /// body: a member/path access appends to its root's provenance, a
  /// call on a provenance-tracked callee takes its declared return
  /// type's object provenance, a plain name takes its root's
  /// provenance, wrappers recurse, and conditionals only when
  /// every branch agrees. `None` carries no provenance.
  pub(super) fn init_provenance(&self, init: ExprId) -> Option<ExternProvenance> {
    self.init_provenance_depth(init, 0, &BTreeSet::new(), &BTreeMap::new())
  }

  /// `shadowed` names (parameters of a closure whose body is being
  /// traced without a call's arguments, e.g. the closure as a
  /// value) resolve to no provenance; `subs` substitutes traced
  /// call parameters (and a pipe's capture parameter) by the
  /// caller argument's provenance while the callee body is traced.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn init_provenance_depth(
    &self,
    init: ExprId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    if depth > 64 {
      return None;
    }
    match self.body.exprs.get(init.index())?.clone() {
      Expr::Name(name) => {
        if let Some(prov) = subs.get(&name) {
          return prov.clone();
        }
        if shadowed.contains(&name) {
          return None;
        }
        if name == "$capture" {
          return self.pipe_capture_provenance_for(init, shadowed, subs);
        }
        self.name_provenance(&name)
      },
      Expr::Path(segments) => {
        let root = segments.first()?;
        if let Some(Some(prov)) = subs.get(root) {
          return Some(provenance_append_path(prov.clone(), &segments[1 ..]));
        }
        if subs.contains_key(root) || shadowed.contains(root) {
          return None;
        }
        if root == "$capture" {
          let prov = self.pipe_capture_provenance_for(init, shadowed, subs)?;
          return Some(provenance_append_path(prov, &segments[1 ..]));
        }
        let prov = self.name_provenance(root)?;
        Some(provenance_append_path(prov, &segments[1 ..]))
      },
      Expr::Member { object, name } => {
        let prov = self.init_provenance_depth(object, depth + 1, shadowed, subs)?;
        Some(provenance_append(prov, &name))
      },
      Expr::Call { callee, args, .. } => {
        let arg_provs = self.call_arg_provs(&args, depth + 1, shadowed, subs);
        self.traced_call_provenance(callee, &arg_provs, depth + 1, shadowed, subs)
      },
      Expr::Pipe { left, right } =>
        self.pipe_result_provenance(left, right, depth + 1, shadowed, subs),
      Expr::Closure { params, body, .. } =>
        self.closure_body_provenance(&params, body, depth + 1, shadowed, subs),
      Expr::Unsafe(inner) => self.init_provenance_depth(inner, depth + 1, shadowed, subs),
      Expr::Block { statements, tail } =>
        self.traced_block_value_provenance(&statements, tail, depth + 1, shadowed, subs),
      Expr::Return(Some(value)) => self.init_provenance_depth(value, depth + 1, shadowed, subs),
      Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
      } => {
        let then_prov = self.init_provenance_depth(then_branch, depth + 1, shadowed, subs)?;
        let else_prov = self.init_provenance_depth(else_branch, depth + 1, shadowed, subs)?;
        (then_prov == else_prov).then_some(then_prov)
      },
      Expr::Match { arms, .. } => {
        let mut result: Option<ExternProvenance> = None;
        for (index, arm) in arms.iter().enumerate() {
          let prov = self.init_provenance_depth(arm.body, depth + 1, shadowed, subs)?;
          if index == 0 {
            result = Some(prov);
          } else if result.as_ref() != Some(&prov) {
            return None;
          }
        }
        result
      },
      _ => None,
    }
  }

  /// Statement-level transfer for a traced block: sequential
  /// `let`/assignment provenance under the current substitution,
  /// so a block local bound from a substituted parameter carries
  /// that provenance to the tail. A binding whose value resolves
  /// to closure(s) is left out of the substitutions (its identity
  /// is recovered by `resolve_traced_closure_value` at call sites,
  /// not by a provenance value): leaving it out (rather than
  /// poisoning it with `None`) is what lets a block-local closure
  /// binding (`let h = (x) => x; h`) resolve at the tail.
  /// One statement of sequential transfer for a traced block:
  /// updates `subs`/`shadowed` in place.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn traced_block_apply_stmt(
    &self,
    statement: &Statement,
    depth: usize,
    shadowed: &mut BTreeSet<String>,
    subs: &mut BTreeMap<String, Option<ExternProvenance>>,
  ) {
    match statement {
      Statement::Let { pattern, init, .. } => {
        if self
          .resolve_traced_closure_value(
            *init,
            depth,
            shadowed,
            subs,
            &TypeSubs::new(),
            &mut BTreeSet::new(),
          )
          .is_some()
        {
          for name in pattern_names(&self.body, *pattern) {
            subs.remove(&name);
            shadowed.remove(&name);
          }
        } else {
          for (name, prov) in
            self.traced_pattern_provenances(*init, *pattern, depth, shadowed, subs)
          {
            subs.insert(name.clone(), prov);
            shadowed.remove(&name);
          }
        }
      },
      Statement::Assign {
        target,
        operator,
        value,
      } =>
        if let Some(Expr::Name(name)) = self.body.exprs.get(target.index()).cloned() {
          if operator.is_some() {
            subs.insert(name.clone(), None);
          } else if self
            .resolve_traced_closure_value(
              *value,
              depth,
              shadowed,
              subs,
              &TypeSubs::new(),
              &mut BTreeSet::new(),
            )
            .is_some()
          {
            subs.remove(&name);
          } else {
            let prov = self.init_provenance_depth(*value, depth, shadowed, subs);
            subs.insert(name.clone(), prov);
          }
          shadowed.remove(&name);
        },
      Statement::LocalFn { name, .. } => {
        subs.remove(name);
        shadowed.remove(name);
      },
      _ => {},
    }
  }

  /// The exits of a traced block: every direct `return` statement
  /// with the substitution state in effect at that point, plus the
  /// final state for the tail. A bare `return` records `None` as
  /// its value expression. Returns nested inside inner blocks or
  /// branches of a block's statements are not collected here —
  /// they surface only when that inner expression is itself the
  /// traced value (a documented limit of the traced walk).
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn traced_block_exits(
    &self,
    statements: &[Statement],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> (
    Vec<TracedBlockExit>,
    BTreeMap<String, Option<ExternProvenance>>,
    BTreeSet<String>,
  ) {
    let mut block_subs = subs.clone();
    let mut block_shadowed = shadowed.clone();
    let mut exits = Vec::new();
    for statement in statements {
      if let Statement::Return(value) = statement {
        exits.push((*value, block_subs.clone(), block_shadowed.clone()));
      }
      self.traced_block_apply_stmt(statement, depth + 1, &mut block_shadowed, &mut block_subs);
    }
    (exits, block_subs, block_shadowed)
  }

  /// The exits of a traced block with type-substitution states:
  /// like `traced_block_exits`, but replaying the sequential
  /// `let`/assignment type transfer (`scan_block_apply_type_stmt`)
  /// alongside the provenance transfer, so each exit and the tail
  /// carry the caller-argument types in effect at that point.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn traced_block_exits_typed(
    &self,
    statements: &[Statement],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
  ) -> (
    Vec<TracedBlockExitT>,
    BTreeMap<String, Option<ExternProvenance>>,
    BTreeSet<String>,
    TypeSubs,
  ) {
    let mut block_subs = subs.clone();
    let mut block_shadowed = shadowed.clone();
    let mut block_type_subs = type_subs.clone();
    let mut exits = Vec::new();
    for statement in statements {
      if let Statement::Return(value) = statement {
        exits.push((
          *value,
          block_subs.clone(),
          block_shadowed.clone(),
          block_type_subs.clone(),
        ));
      }
      self.scan_block_apply_type_stmt(
        statement,
        depth + 1,
        &block_shadowed,
        &block_subs,
        &mut block_type_subs,
      );
      self.traced_block_apply_stmt(statement, depth + 1, &mut block_shadowed, &mut block_subs);
    }
    (exits, block_subs, block_shadowed, block_type_subs)
  }

  /// The substitution state of a branch binding `pattern` from
  /// `source`: provenance and type substitutions layered over the
  /// current state, with the bound names unshadowed.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn branch_state_for_pattern(
    &self,
    source: ExprId,
    pattern: PatternId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
  ) -> (
    BTreeMap<String, Option<ExternProvenance>>,
    BTreeSet<String>,
    TypeSubs,
  ) {
    let mut branch_subs = subs.clone();
    let mut branch_shadowed = shadowed.clone();
    let mut branch_type_subs = type_subs.clone();
    for (name, prov) in self.traced_pattern_provenances(source, pattern, depth, shadowed, subs) {
      branch_subs.insert(name.clone(), prov);
      branch_shadowed.remove(&name);
    }
    for (name, ty) in
      self.pattern_substituted_types(source, pattern, depth, shadowed, subs, type_subs)
    {
      match ty {
        Some(ty) => {
          branch_type_subs.insert(name, ty);
        },
        None => {
          branch_type_subs.remove(&name);
        },
      }
    }
    (branch_subs, branch_shadowed, branch_type_subs)
  }

  /// The provenance of a traced block's value: every exit (direct
  /// `return`s at their statement points, plus the tail under the
  /// final state) must carry the same provenance, as in
  /// `syn_fn_return_provenance` — a bare return or a disagreeing
  /// exit carries none.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn traced_block_value_provenance(
    &self,
    statements: &[Statement],
    tail: Option<ExprId>,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    let (exits, final_subs, final_shadowed) =
      self.traced_block_exits(statements, depth, shadowed, subs);
    let mut result: Option<ExternProvenance> = None;
    let mut seen_exit = false;
    for (value, exit_subs, exit_shadowed) in &exits {
      let prov = value
        .and_then(|value| self.init_provenance_depth(value, depth + 1, exit_shadowed, exit_subs))?;
      if !seen_exit {
        result = Some(prov);
        seen_exit = true;
      } else if result.as_ref() != Some(&prov) {
        return None;
      }
    }
    if let Some(tail) = tail {
      let prov = self.init_provenance_depth(tail, depth + 1, &final_shadowed, &final_subs)?;
      if !seen_exit {
        result = Some(prov);
      } else if result.as_ref() != Some(&prov) {
        return None;
      }
    }
    result
  }

  /// Pattern provenances of a traced transfer in this body under
  /// the current substitution (see `traced_provenance_for_selector`).
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn traced_pattern_provenances(
    &self,
    source: ExprId,
    pattern: PatternId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Vec<(String, Option<ExternProvenance>)> {
    syn_pattern_selectors(&self.body, pattern)
      .into_iter()
      .map(|(name, selectors)| {
        let mut candidates: Vec<Option<ExternProvenance>> = selectors
          .iter()
          .map(|selector| {
            self.traced_provenance_for_selector(source, selector, depth, shadowed, subs)
          })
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

  /// The traced provenance at `selector` in `source` under the
  /// current substitution: record/array literals are followed,
  /// blocks scan their statements for the tail, anything else
  /// applies the selector to the source provenance.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  pub(super) fn traced_provenance_for_selector(
    &self,
    source: ExprId,
    selector: &[TaintSlot],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    if depth > 64 {
      return None;
    }
    if selector.is_empty() {
      return self.init_provenance_depth(source, depth, shadowed, subs);
    }
    match self.body.exprs.get(source.index()).cloned() {
      Some(Expr::Unsafe(inner)) =>
        self.traced_provenance_for_selector(inner, selector, depth + 1, shadowed, subs),
      Some(Expr::Block { statements, tail }) => {
        let (exits, final_subs, final_shadowed) =
          self.traced_block_exits(&statements, depth + 1, shadowed, subs);
        let mut result: Option<ExternProvenance> = None;
        let mut seen_exit = false;
        for (value, exit_subs, exit_shadowed) in &exits {
          let prov = value.and_then(|value| {
            self.traced_provenance_for_selector(
              value,
              selector,
              depth + 1,
              exit_shadowed,
              exit_subs,
            )
          })?;
          if !seen_exit {
            result = Some(prov);
            seen_exit = true;
          } else if result.as_ref() != Some(&prov) {
            return None;
          }
        }
        if let Some(tail) = tail {
          let prov = self.traced_provenance_for_selector(
            tail,
            selector,
            depth + 1,
            &final_shadowed,
            &final_subs,
          )?;
          if !seen_exit {
            result = Some(prov);
          } else if result.as_ref() != Some(&prov) {
            return None;
          }
        }
        result
      },
      Some(Expr::Return(Some(value))) =>
        self.traced_provenance_for_selector(value, selector, depth + 1, shadowed, subs),
      Some(Expr::Record { fields }) if matches!(&selector[0], TaintSlot::Field(_)) => {
        let TaintSlot::Field(want) = &selector[0] else {
          return None;
        };
        fields
          .iter()
          .find_map(|field| match field {
            togi_hir::RecordField::Field { key, value } if key == want => Some(*value),
            togi_hir::RecordField::Spread(spread) => Some(*spread),
            togi_hir::RecordField::Field { .. } => None,
          })
          .and_then(|value| {
            self.traced_provenance_for_selector(value, &selector[1 ..], depth + 1, shadowed, subs)
          })
      },
      Some(Expr::Array(elems) | Expr::Tuple(elems)) if matches!(&selector[0], TaintSlot::Index) => {
        let mut result: Option<ExternProvenance> = None;
        for (index, elem) in elems.iter().enumerate() {
          let prov = self.traced_provenance_for_selector(
            *elem,
            &selector[1 ..],
            depth + 1,
            shadowed,
            subs,
          )?;
          if index == 0 {
            result = Some(prov);
          } else if result.as_ref() != Some(&prov) {
            return None;
          }
        }
        result
      },
      _ => {
        let prov = self.init_provenance_depth(source, depth, shadowed, subs)?;
        provenance_apply_selector(prov, selector)
      },
    }
  }

  /// The closure value(s) expression `expr` evaluates to in this
  /// body under the tracing context, when it resolves through
  /// closure literals, binding alias chains, block tails, and
  /// factory calls (a call whose callee resolves to closures
  /// whose bodies resolve to closures). `None` when any step is
  /// unknown or a binding is not wholly closure-valued; `visited`
  /// bounds alias cycles and the recursion depth is capped.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the tracing walk"
  )]
  fn resolve_traced_closure_value(
    &self,
    expr: ExprId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
    visited: &mut BTreeSet<String>,
  ) -> Option<Vec<TracedClosure>> {
    if depth > 32 {
      return None;
    }
    match self.body.exprs.get(expr.index())?.clone() {
      Expr::Closure { params, body, .. } => {
        let mut env_subs = subs.clone();
        let mut env_shadowed = shadowed.clone();
        let mut env_type_subs = type_subs.clone();
        for param in &params {
          env_subs.remove(&param.name);
          env_shadowed.remove(&param.name);
          env_type_subs.remove(&param.name);
          if let Some(pattern) = param.pattern {
            for bound in pattern_names(&self.body, pattern) {
              env_subs.remove(&bound);
              env_shadowed.remove(&bound);
              env_type_subs.remove(&bound);
            }
          }
        }
        Some(vec![TracedClosure {
          params,
          body,
          subs: env_subs,
          shadowed: env_shadowed,
          type_subs: env_type_subs,
        }])
      },
      Expr::Name(name) => {
        if subs.contains_key(&name) || type_subs.contains_key(&name) || shadowed.contains(&name) {
          return None;
        }
        if !visited.insert(name.clone()) {
          return None;
        }
        let inits = closure_binding_inits(&self.body, &name);
        if inits.is_empty() {
          return None;
        }
        let mut out = Vec::new();
        for init in &inits {
          let mut branch = visited.clone();
          let mut resolved = self.resolve_traced_closure_value(
            *init,
            depth + 1,
            shadowed,
            subs,
            type_subs,
            &mut branch,
          )?;
          out.append(&mut resolved);
        }
        Some(out)
      },
      Expr::Call { callee, args, .. } => {
        let arg_provs = self.call_arg_provs_typed(&args, depth + 1, shadowed, subs, type_subs);
        self.resolve_call_result_closures(
          callee,
          &arg_provs,
          depth + 1,
          shadowed,
          subs,
          type_subs,
          visited,
        )
      },
      Expr::Pipe { left, right } => {
        let left_arg = ArgProv {
          named: None,
          prov: self.init_provenance_depth(left, depth + 1, shadowed, subs),
          ty: self.substituted_type_of(left, depth + 1, shadowed, subs, type_subs),
          spread: false,
        };
        match self.body.exprs.get(right.index())?.clone() {
          Expr::Call { callee, args, .. } => {
            let mut arg_provs = vec![left_arg];
            arg_provs.extend(self.call_arg_provs_typed(
              &args,
              depth + 1,
              shadowed,
              subs,
              type_subs,
            ));
            self.resolve_call_result_closures(
              callee,
              &arg_provs,
              depth + 1,
              shadowed,
              subs,
              type_subs,
              visited,
            )
          },
          _ => self.resolve_call_result_closures(
            right,
            &[left_arg],
            depth + 1,
            shadowed,
            subs,
            type_subs,
            visited,
          ),
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch: Some(else_branch),
      } => {
        let (branch_subs, branch_shadowed, branch_type_subs) = match condition {
          IfCondition::Expr(_) => (subs.clone(), shadowed.clone(), type_subs.clone()),
          IfCondition::Let { pattern, value } =>
            self.branch_state_for_pattern(value, pattern, depth + 1, shadowed, subs, type_subs),
        };
        let mut out = Vec::new();
        for branch in [then_branch, else_branch] {
          let mut fresh = visited.clone();
          let mut resolved = self.resolve_traced_closure_value(
            branch,
            depth + 1,
            &branch_shadowed,
            &branch_subs,
            &branch_type_subs,
            &mut fresh,
          )?;
          out.append(&mut resolved);
        }
        Some(out)
      },
      Expr::Match { subject, arms } => {
        if arms.is_empty() {
          return None;
        }
        let mut out = Vec::new();
        for arm in &arms {
          let (arm_subs, arm_shadowed, arm_type_subs) = self.branch_state_for_pattern(
            subject,
            arm.pattern,
            depth + 1,
            shadowed,
            subs,
            type_subs,
          );
          let mut fresh = visited.clone();
          let mut resolved = self.resolve_traced_closure_value(
            arm.body,
            depth + 1,
            &arm_shadowed,
            &arm_subs,
            &arm_type_subs,
            &mut fresh,
          )?;
          out.append(&mut resolved);
        }
        Some(out)
      },
      Expr::Block { statements, tail } => {
        let (exits, final_subs, final_shadowed, final_type_subs) =
          self.traced_block_exits_typed(&statements, depth + 1, shadowed, subs, type_subs);
        if exits.is_empty() && tail.is_none() {
          return None;
        }
        let mut out = Vec::new();
        for (value, exit_subs, exit_shadowed, exit_type_subs) in &exits {
          let value = (*value)?;
          let mut branch = visited.clone();
          let mut resolved = self.resolve_traced_closure_value(
            value,
            depth + 1,
            exit_shadowed,
            exit_subs,
            exit_type_subs,
            &mut branch,
          )?;
          out.append(&mut resolved);
        }
        if let Some(tail) = tail {
          let mut resolved = self.resolve_traced_closure_value(
            tail,
            depth + 1,
            &final_shadowed,
            &final_subs,
            &final_type_subs,
            visited,
          )?;
          out.append(&mut resolved);
        }
        Some(out)
      },
      Expr::Unsafe(inner) =>
        self.resolve_traced_closure_value(inner, depth + 1, shadowed, subs, type_subs, visited),
      Expr::Return(Some(value)) =>
        self.resolve_traced_closure_value(value, depth + 1, shadowed, subs, type_subs, visited),
      _ => None,
    }
  }

  /// The closure value(s) of calling the closures `callee`
  /// resolves to with `args` (already evaluated in the caller's
  /// tracing context, types included): each factory body's value
  /// resolved under its seeded provenance and type substitutions,
  /// so a callback captured by a returned closure keeps the outer
  /// call site's argument type at any factory depth.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn resolve_call_result_closures(
    &self,
    callee: ExprId,
    args: &[ArgProv],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
    visited: &mut BTreeSet<String>,
  ) -> Option<Vec<TracedClosure>> {
    let factories =
      self.resolve_traced_closure_value(callee, depth + 1, shadowed, subs, type_subs, visited)?;
    let mut out = Vec::new();
    for factory in &factories {
      let (inner_subs, inner_shadowed) = seed_param_subs(
        &self.body,
        &factory.params,
        args,
        &factory.subs,
        &factory.shadowed,
      );
      let inner_type_subs = self.seed_param_type_subs(&factory.params, args, &factory.type_subs);
      let mut fresh: BTreeSet<String> = visited.clone();
      let mut resolved = self.resolve_traced_closure_value(
        factory.body,
        depth + 1,
        &inner_shadowed,
        &inner_subs,
        &inner_type_subs,
        &mut fresh,
      )?;
      out.append(&mut resolved);
    }
    Some(out)
  }

  /// The traced provenances of one call's `args` in this body's
  /// current tracing context, each carrying its substituted type
  /// (see `substituted_type_of`) for type-seeding down the trace.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn call_arg_provs_typed(
    &self,
    args: &[CallArg],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
  ) -> Vec<ArgProv> {
    let mut arg_provs = self.call_arg_provs(args, depth, shadowed, subs);
    for (arg_prov, arg) in arg_provs.iter_mut().zip(args) {
      let arg_id = match arg {
        CallArg::Positional(arg_id)
        | CallArg::Named { value: arg_id, .. }
        | CallArg::Spread(arg_id) => *arg_id,
      };
      arg_prov.ty = if arg_prov.spread {
        None
      } else {
        self.substituted_type_of(arg_id, depth, shadowed, subs, type_subs)
      };
    }
    arg_provs
  }

  /// The traced call provenance of resolved `closures` called
  /// with `args`: `Traced` when they all agree (an undecidable
  /// body leaves the call untraced).
  fn trace_traced_closures(
    &self,
    closures: &[TracedClosure],
    args: &[ArgProv],
    depth: usize,
  ) -> TracedCall {
    let mut result: Option<ExternProvenance> = None;
    for (index, closure) in closures.iter().enumerate() {
      let (inner_subs, inner_shadowed) = seed_param_subs(
        &self.body,
        &closure.params,
        args,
        &closure.subs,
        &closure.shadowed,
      );
      let Some(prov) =
        self.init_provenance_depth(closure.body, depth + 1, &inner_shadowed, &inner_subs)
      else {
        return TracedCall::Untraced;
      };
      if index == 0 {
        result = Some(prov);
      } else if result.as_ref() != Some(&prov) {
        return TracedCall::Traced(None);
      }
    }
    TracedCall::Traced(result)
  }

  /// The provenance of a closure body's value (the closure as a
  /// value, no call arguments): the body traced with the closure's
  /// parameters shadowed and any same-named outer substitution
  /// dropped.
  fn closure_body_provenance(
    &self,
    params: &[togi_hir::Param],
    body: ExprId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    let mut inner_shadowed = shadowed.clone();
    let mut param_names: BTreeSet<String> = BTreeSet::new();
    for param in params {
      param_names.insert(param.name.clone());
      if let Some(pattern) = param.pattern {
        param_names.extend(pattern_names(&self.body, pattern));
      }
    }
    inner_shadowed.extend(param_names.iter().cloned());
    let inner_subs: BTreeMap<String, Option<ExternProvenance>> = subs
      .iter()
      .filter(|(name, _)| !param_names.contains(*name))
      .map(|(name, prov)| (name.clone(), prov.clone()))
      .collect();
    self.init_provenance_depth(body, depth, &inner_shadowed, &inner_subs)
  }

  /// The provenance of a closure body called with arguments
  /// `args` (already evaluated in the caller's tracing context):
  /// the body traced with each parameter substituted by its
  /// argument's provenance by position/name.
  fn call_closure_body_provenance(
    &self,
    params: &[togi_hir::Param],
    body: ExprId,
    args: &[ArgProv],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    let (inner_subs, inner_shadowed) = seed_param_subs(&self.body, params, args, subs, shadowed);
    self.init_provenance_depth(body, depth, &inner_shadowed, &inner_subs)
  }

  /// The traced provenances of one call's `args` in this body's
  /// current tracing context.
  fn call_arg_provs(
    &self,
    args: &[CallArg],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Vec<ArgProv> {
    args
      .iter()
      .map(|arg| {
        let (named, id, spread) = match arg {
          CallArg::Positional(id) => (None, *id, false),
          CallArg::Named { key, value } => (Some(key.clone()), *value, false),
          CallArg::Spread(id) => (None, *id, true),
        };
        ArgProv {
          named,
          prov: self.init_provenance_depth(id, depth, shadowed, subs),
          ty: None,
          spread,
        }
      })
      .collect()
  }

  /// The provenance of a pipe result: the piped value flows as
  /// the first argument through the pipe — a capture closure body
  /// traced with its parameter substituted by the piped value's
  /// provenance, a call on the right traced as that call with the
  /// piped value prepended, anything else traced as a call of the
  /// right side on the piped value.
  fn pipe_result_provenance(
    &self,
    left: ExprId,
    right: ExprId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    let left_prov = self.init_provenance_depth(left, depth, shadowed, subs);
    let left_arg = ArgProv {
      named: None,
      prov: left_prov,
      ty: None,
      spread: false,
    };
    match self.body.exprs.get(right.index())?.clone() {
      Expr::Closure { params, body, .. } =>
        self.call_closure_body_provenance(&params, body, &[left_arg], depth, shadowed, subs),
      Expr::Call { callee, args, .. } => {
        let mut arg_provs = vec![left_arg];
        arg_provs.extend(self.call_arg_provs(&args, depth, shadowed, subs));
        self.traced_call_provenance(callee, &arg_provs, depth, shadowed, subs)
      },
      _ => self.traced_call_provenance(right, &[left_arg], depth, shadowed, subs),
    }
  }

  /// The provenance of calling the value at `callee` with
  /// arguments `args` (already evaluated in the caller's tracing
  /// context): a closure callee traces its body with parameters
  /// substituted by `args`, a plain name traces a same-module
  /// `fn`'s returns or a closure binding's bodies when every
  /// write to it is a closure, and anything else keeps the
  /// declared return-type provenance of the callee's own
  /// provenance.
  fn traced_call_provenance(
    &self,
    callee: ExprId,
    args: &[ArgProv],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    match self.body.exprs.get(callee.index())?.clone() {
      Expr::Closure { params, body, .. } =>
        self.call_closure_body_provenance(&params, body, args, depth, shadowed, subs),
      Expr::Name(name) => {
        if !subs.contains_key(&name) && !shadowed.contains(&name) {
          if let TracedCall::Traced(traced) =
            self.local_closure_call_provenance(callee, args, depth, shadowed, subs)
          {
            return traced;
          }
          if !self.name_locally_live(&name)
            && !self.module_let_binds(&name)
            && let Some(item) = self.module_fn_item(&name)
          {
            return self.syn_fn_return_provenance(item, args, depth);
          }
          if self.module_let_binds(&name)
            && let TracedCall::Traced(traced) =
              self.module_closure_call_provenance(&name, args, depth)
          {
            return traced;
          }
        }
        if let Some(prov) =
          self.syn_delegated_call_provenance(callee, args, depth + 1, shadowed, subs)
        {
          return Some(prov);
        }
        let callee_prov = self.init_provenance_depth(callee, depth, shadowed, subs)?;
        self.call_result_provenance(&callee_prov)
      },
      _ => {
        if let Some(closures) = self.resolve_traced_closure_value(
          callee,
          depth + 1,
          shadowed,
          subs,
          &TypeSubs::new(),
          &mut BTreeSet::new(),
        ) && let TracedCall::Traced(traced) =
          self.trace_traced_closures(&closures, args, depth + 1)
        {
          return traced;
        }
        if let Some(prov) =
          self.syn_delegated_call_provenance(callee, args, depth + 1, shadowed, subs)
        {
          return Some(prov);
        }
        let callee_prov = self.init_provenance_depth(callee, depth, shadowed, subs)?;
        self.call_result_provenance(&callee_prov)
      },
    }
  }

  /// The traced call provenance of the local binding at `callee`
  /// when every write to it in this body resolves to closure
  /// value(s) (directly, through alias chains, or as a factory
  /// call result): their bodies' provenances, only when they all
  /// agree. `Untraced` means the binding is no closure binding here.
  fn local_closure_call_provenance(
    &self,
    callee: ExprId,
    args: &[ArgProv],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> TracedCall {
    let Some(closures) = self.resolve_traced_closure_value(
      callee,
      depth + 1,
      shadowed,
      subs,
      &TypeSubs::new(),
      &mut BTreeSet::new(),
    ) else {
      return TracedCall::Untraced;
    };
    self.trace_traced_closures(&closures, args, depth + 1)
  }

  /// Scans the bodies of the closures `callee` traces to when
  /// called with `args` (already evaluated at the call site) for
  /// escapes to JavaScript that the seeded parameter provenance
  /// decides: a member call on a substituted parameter
  /// (`x.register(cb)`), a destructured parameter field called
  /// directly (`let { register } = x; register(cb)`), a pipe
  /// capture on the parameter (`x |> _.register(cb)`), and member
  /// assignments through the parameter — the same escapes the
  /// mainline inference checks when the receiver is provenanced
  /// directly, replayed here under the call's substitutions
  /// because a closure body is inferred once, before any call
  /// site pins its parameters. Closures defined in another body
  /// (module-level bindings, `fn` declarations) are not scanned:
  /// their argument types are not recorded in this checker.
  pub(super) fn scan_traced_call_escapes(&mut self, callee: ExprId, args: &[ArgRef]) {
    let arg_provs: Vec<ArgProv> = args
      .iter()
      .map(|arg| ArgProv {
        named: arg.named.clone(),
        prov: if arg.spread {
          None
        } else {
          self.init_provenance(arg.expr)
        },
        ty: if arg.spread {
          None
        } else {
          self.substituted_type_of(
            arg.expr,
            0,
            &BTreeSet::new(),
            &BTreeMap::new(),
            &TypeSubs::new(),
          )
        },
        spread: arg.spread,
      })
      .collect();
    let Some(closures) = self.resolve_traced_closure_value(
      callee,
      0,
      &BTreeSet::new(),
      &BTreeMap::new(),
      &TypeSubs::new(),
      &mut BTreeSet::new(),
    ) else {
      return;
    };
    for closure in &closures {
      let (inner_subs, inner_shadowed) = seed_param_subs(
        &self.body,
        &closure.params,
        &arg_provs,
        &closure.subs,
        &closure.shadowed,
      );
      let inner_type_subs =
        self.seed_param_type_subs(&closure.params, &arg_provs, &closure.type_subs);
      self.scan_traced_body_expr(
        closure.body,
        &inner_shadowed,
        &inner_subs,
        &inner_type_subs,
        0,
      );
    }
  }

  /// The type a scanned expression carries under the traced call's
  /// type substitution, recursing structurally through the forms a
  /// parameter-derived value can flow through: a plain name a
  /// substitution binds resolves to the caller's argument type
  /// (its definition-time type is a fresh parameter variable that
  /// knows nothing of the call site's `Async`/`ctl` row); `if` and
  /// `match` arms and block exits must all agree; a block tail
  /// replays its `let`/assignment transfers; a call (or pipe)
  /// traces its callee's body return position with the call's
  /// argument types substituted, identity callees included; a
  /// closure literal rebuilds its return type from its body under
  /// the captured substitution; a member/index selection follows
  /// the substituted base type. Any shape the recursion cannot
  /// decide (disagreement, an untraced callee) keeps its recorded
  /// definition-time type.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the substitution walk"
  )]
  pub(super) fn substituted_type_of(
    &self,
    expr: ExprId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
  ) -> Option<Type> {
    let recorded = self.expr_types.get(&expr).cloned();
    if depth > 32 {
      return recorded;
    }
    match self.body.exprs.get(expr.index())?.clone() {
      Expr::Name(name) => type_subs.get(&name).cloned().or(recorded),
      Expr::Unsafe(inner) | Expr::Return(Some(inner)) => self
        .substituted_type_of(inner, depth + 1, shadowed, subs, type_subs)
        .or(recorded),
      Expr::If {
        condition,
        then_branch,
        else_branch: Some(else_branch),
      } => {
        let (branch_subs, branch_shadowed, branch_type_subs) = match condition {
          IfCondition::Expr(_) => (subs.clone(), shadowed.clone(), type_subs.clone()),
          IfCondition::Let { pattern, value } =>
            self.branch_state_for_pattern(value, pattern, depth + 1, shadowed, subs, type_subs),
        };
        let candidates = [then_branch, else_branch]
          .into_iter()
          .map(|branch| {
            self.substituted_type_of(
              branch,
              depth + 1,
              &branch_shadowed,
              &branch_subs,
              &branch_type_subs,
            )
          })
          .collect();
        agree_type(candidates).or(recorded)
      },
      Expr::Match { subject, arms } if !arms.is_empty() => {
        let candidates: Vec<Option<Type>> = arms
          .iter()
          .map(|arm| {
            let (arm_subs, arm_shadowed, arm_type_subs) = self.branch_state_for_pattern(
              subject,
              arm.pattern,
              depth + 1,
              shadowed,
              subs,
              type_subs,
            );
            self.substituted_type_of(
              arm.body,
              depth + 1,
              &arm_shadowed,
              &arm_subs,
              &arm_type_subs,
            )
          })
          .collect();
        agree_type(candidates).or(recorded)
      },
      Expr::Block { statements, tail } => {
        let (exits, final_subs, final_shadowed, final_type_subs) =
          self.traced_block_exits_typed(&statements, depth + 1, shadowed, subs, type_subs);
        let mut candidates: Vec<Option<Type>> = Vec::new();
        for (value, exit_subs, exit_shadowed, exit_type_subs) in &exits {
          candidates.push(value.and_then(|value| {
            self.substituted_type_of(value, depth + 1, exit_shadowed, exit_subs, exit_type_subs)
          }));
        }
        if let Some(tail) = tail {
          candidates.push(self.substituted_type_of(
            tail,
            depth + 1,
            &final_shadowed,
            &final_subs,
            &final_type_subs,
          ));
        }
        agree_type(candidates).or(recorded)
      },
      Expr::Call { callee, args, .. } => {
        let arg_provs = self.call_arg_provs_typed(&args, depth + 1, shadowed, subs, type_subs);
        self
          .traced_call_return_type(callee, &arg_provs, depth + 1, shadowed, subs, type_subs)
          .or(recorded)
      },
      Expr::Pipe { left, right } => {
        let left_arg = ArgProv {
          named: None,
          prov: self.init_provenance_depth(left, depth + 1, shadowed, subs),
          ty: self.substituted_type_of(left, depth + 1, shadowed, subs, type_subs),
          spread: false,
        };
        let traced = match self.body.exprs.get(right.index())?.clone() {
          Expr::Call { callee, args, .. } => {
            let mut arg_provs = vec![left_arg];
            arg_provs.extend(self.call_arg_provs_typed(
              &args,
              depth + 1,
              shadowed,
              subs,
              type_subs,
            ));
            self.traced_call_return_type(callee, &arg_provs, depth + 1, shadowed, subs, type_subs)
          },
          _ =>
            self.traced_call_return_type(right, &[left_arg], depth + 1, shadowed, subs, type_subs),
        };
        traced.or(recorded)
      },
      Expr::Closure { params, body, .. } => {
        let recorded_ty = recorded.clone()?;
        let TypeData::Function {
          params: fn_params,
          effects,
          ..
        } = self.resolve(&recorded_ty).data().clone()
        else {
          return recorded;
        };
        let mut env_shadowed = shadowed.clone();
        let mut env_subs = subs.clone();
        let mut env_type_subs = type_subs.clone();
        for param in &params {
          env_shadowed.insert(param.name.clone());
          env_subs.remove(&param.name);
          env_type_subs.remove(&param.name);
          if let Some(pattern) = param.pattern {
            for bound in pattern_names(&self.body, pattern) {
              env_shadowed.insert(bound.clone());
              env_subs.remove(&bound);
              env_type_subs.remove(&bound);
            }
          }
        }
        self
          .substituted_type_of(body, depth + 1, &env_shadowed, &env_subs, &env_type_subs)
          .map_or(recorded, |ret| {
            Some(Type::function_with_effects(fn_params, ret, effects))
          })
      },
      Expr::Member { object, name } => {
        let base = self.substituted_type_of(object, depth + 1, shadowed, subs, type_subs)?;
        self
          .type_for_selector(&base, &[TaintSlot::Field(name)])
          .or(recorded)
      },
      Expr::Index { object, .. } => {
        let base = self.substituted_type_of(object, depth + 1, shadowed, subs, type_subs)?;
        self
          .type_for_selector(&base, &[TaintSlot::Index])
          .or(recorded)
      },
      _ => recorded,
    }
  }

  /// The return-position type of calling the closures `callee`
  /// resolves to with `args` (already evaluated, types included,
  /// in the caller's tracing context): each closure body's type
  /// under its seeded provenance/type substitutions, only when
  /// every resolved closure agrees. `None` when the callee does
  /// not resolve to closures in this body.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn traced_call_return_type(
    &self,
    callee: ExprId,
    args: &[ArgProv],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
  ) -> Option<Type> {
    if depth > 32 {
      return None;
    }
    let closures = self.resolve_traced_closure_value(
      callee,
      depth + 1,
      shadowed,
      subs,
      type_subs,
      &mut BTreeSet::new(),
    )?;
    let candidates: Vec<Option<Type>> = closures
      .iter()
      .map(|closure| {
        let (inner_subs, inner_shadowed) = seed_param_subs(
          &self.body,
          &closure.params,
          args,
          &closure.subs,
          &closure.shadowed,
        );
        let inner_type_subs = self.seed_param_type_subs(&closure.params, args, &closure.type_subs);
        self.substituted_type_of(
          closure.body,
          depth + 1,
          &inner_shadowed,
          &inner_subs,
          &inner_type_subs,
        )
      })
      .collect();
    agree_type(candidates)
  }

  /// The type at `selector` in `ty`: record fields and homogeneous
  /// container elements are followed; anything else is undecidable.
  fn type_for_selector(&self, ty: &Type, selector: &[TaintSlot]) -> Option<Type> {
    if selector.is_empty() {
      return Some(ty.clone());
    }
    let resolved = self.resolve(ty);
    match &selector[0] {
      TaintSlot::Whole => self.type_for_selector(ty, &selector[1 ..]),
      TaintSlot::Field(want) => match resolved.data() {
        TypeData::Record { fields, .. } => fields
          .iter()
          .find(|(name, _)| name == want)
          .and_then(|(_, field_ty)| self.type_for_selector(field_ty, &selector[1 ..])),
        _ => None,
      },
      TaintSlot::Index => match resolved.data().clone() {
        TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
          self.type_for_selector(&elem, &selector[1 ..]),
        TypeData::Tuple(elems) => {
          let mut result: Option<Type> = None;
          for (index, elem) in elems.iter().enumerate() {
            let elem_ty = self.type_for_selector(elem, &selector[1 ..])?;
            if index == 0 {
              result = Some(elem_ty);
            } else if result.as_ref() != Some(&elem_ty) {
              return None;
            }
          }
          result
        },
        _ => None,
      },
    }
  }

  /// The type a pattern-bound name carries from argument type
  /// `arg` through its `selectors`: every alternative must agree,
  /// as in `selector_agree_prov`.
  fn selector_agree_type(&self, arg: Option<&Type>, selectors: &[Vec<TaintSlot>]) -> Option<Type> {
    let mut candidates: Vec<Option<Type>> = selectors
      .iter()
      .map(|selector| arg.and_then(|ty| self.type_for_selector(ty, selector)))
      .collect();
    if !candidates.is_empty()
      && candidates
        .iter()
        .all(|candidate| candidate == &candidates[0])
    {
      candidates.remove(0)
    } else {
      None
    }
  }

  /// The type substitutions of a traced closure body called with
  /// arguments `args`: `outer` with every parameter replaced by
  /// its caller's argument type by position/name (pattern bounds
  /// through their selectors; the synthetic `$paramN` carries the
  /// whole argument type so the body's destructure replay
  /// re-derives the bound names from it, as in `seed_param_subs`).
  /// A parameter no argument reaches, or reached only by a spread,
  /// drops any outer entry.
  fn seed_param_type_subs(
    &self,
    params: &[togi_hir::Param],
    args: &[ArgProv],
    outer: &TypeSubs,
  ) -> TypeSubs {
    let mut subs = outer.clone();
    for (index, param) in params.iter().enumerate() {
      let arg = arg_ty_for(args, index, &param.name);
      subs.remove(&param.name);
      match param.pattern {
        Some(pattern) => {
          if let Some(ty) = &arg {
            subs.insert(param.name.clone(), ty.clone());
          }
          for (bound, selectors) in syn_pattern_selectors(&self.body, pattern) {
            subs.remove(&bound);
            if let Some(ty) = self.selector_agree_type(arg.as_ref(), &selectors) {
              subs.insert(bound, ty);
            }
          }
        },
        None =>
          if let Some(ty) = arg {
            subs.insert(param.name.clone(), ty);
          },
      }
    }
    subs
  }

  /// Pattern-bound types of a traced transfer in this body under
  /// the current type substitution (the type counterpart of
  /// `traced_pattern_provenances`).
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn pattern_substituted_types(
    &self,
    source: ExprId,
    pattern: PatternId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
  ) -> Vec<(String, Option<Type>)> {
    let source_ty = self.substituted_type_of(source, depth, shadowed, subs, type_subs);
    syn_pattern_selectors(&self.body, pattern)
      .into_iter()
      .map(|(name, selectors)| {
        (
          name,
          self.selector_agree_type(source_ty.as_ref(), &selectors),
        )
      })
      .collect()
  }

  /// One statement of sequential type transfer for a traced scan:
  /// updates `type_subs` in place, mirroring
  /// `traced_block_apply_stmt` for provenances (a binding resolving
  /// to closure(s) leaves the map, its recorded types then stand).
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn scan_block_apply_type_stmt(
    &self,
    statement: &Statement,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &mut TypeSubs,
  ) {
    match statement {
      Statement::Let { pattern, init, .. } => {
        if self
          .resolve_traced_closure_value(
            *init,
            depth,
            shadowed,
            subs,
            type_subs,
            &mut BTreeSet::new(),
          )
          .is_some()
        {
          for name in pattern_names(&self.body, *pattern) {
            type_subs.remove(&name);
          }
        } else {
          for (name, ty) in
            self.pattern_substituted_types(*init, *pattern, depth, shadowed, subs, type_subs)
          {
            match ty {
              Some(ty) => {
                type_subs.insert(name, ty);
              },
              None => {
                type_subs.remove(&name);
              },
            }
          }
        }
      },
      Statement::Assign {
        target,
        operator,
        value,
      } =>
        if let Some(Expr::Name(name)) = self.body.exprs.get(target.index()).cloned() {
          if operator.is_some()
            || self
              .resolve_traced_closure_value(
                *value,
                depth,
                shadowed,
                subs,
                type_subs,
                &mut BTreeSet::new(),
              )
              .is_some()
          {
            type_subs.remove(&name);
          } else {
            match self.substituted_type_of(*value, depth, shadowed, subs, type_subs) {
              Some(ty) => {
                type_subs.insert(name, ty);
              },
              None => {
                type_subs.remove(&name);
              },
            }
          }
        },
      Statement::LocalFn { name, .. } => {
        type_subs.remove(name);
      },
      _ => {},
    }
  }

  /// The `Promise` verdict for one argument of a scanned call,
  /// decided by `prov` through `rest` exactly as
  /// `receiver_param_verdict`/`head_provenance` decide it mainline.
  fn scanned_param_verdict(
    &self,
    prov: &ExternProvenance,
    rest: &[String],
    arg_name: Option<&str>,
    arg_index: usize,
  ) -> Option<bool> {
    self
      .provenance_param_verdict(prov, rest, arg_name, arg_index)
      .or_else(|| {
        let full = provenance_full_chain(prov, rest);
        full.last().and_then(|member| {
          crate::pkg_interface::dts_param_accepts_promise(
            self.db,
            self.package,
            self.file.path(self.db),
            provenance_source(prov),
            member,
            arg_name,
            arg_index,
          )
        })
      })
  }

  /// Runs the ADR-0016 escape check for one scanned argument,
  /// dropping a duplicate of an issue the mainline inference
  /// already emitted for the same argument (definition-time
  /// checks of the same body, an earlier traced call). The
  /// argument's type is read under the type substitution: a
  /// forwarded parameter carries its caller's argument type (and
  /// effect row), never its definition-time fresh variable.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn scanned_escape_check(
    &mut self,
    arg: ExprId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
    promise_ok: Option<bool>,
  ) {
    let Some(arg_ty) = self.substituted_type_of(arg, depth, shadowed, subs, type_subs) else {
      return;
    };
    let before = self.issues.len();
    self.check_function_escapes_to_js(arg, &arg_ty, promise_ok);
    let mut index = self.issues.len();
    while index > before {
      index -= 1;
      if self.issues[.. before].contains(&self.issues[index]) {
        self.issues.remove(index);
      }
    }
  }

  /// The escape checks of one scanned call: `callee` with
  /// arguments `args` (plus a piped `prepend` value as argument
  /// 0 when present), its receiver/callee provenance resolved
  /// under the tracing substitution.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn scan_call_escapes(
    &mut self,
    callee: ExprId,
    args: &[(ExprId, Option<String>, bool)],
    prepend: Option<ExprId>,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
    depth: usize,
  ) {
    let offset = usize::from(prepend.is_some());
    let mut checks: Vec<(ExprId, Option<String>, usize)> = Vec::new();
    if let Some(prepend) = prepend {
      checks.push((prepend, None, 0));
    }
    for (index, (expr, named, spread)) in args.iter().enumerate() {
      if !spread {
        checks.push((*expr, named.clone(), index + offset));
      }
    }
    let Some((base, chain)) = member_chain_base(&self.body, callee) else {
      return;
    };
    let (prov, rest): (Option<ExternProvenance>, Vec<String>) = if chain.is_empty() {
      (
        self.init_provenance_depth(callee, depth, shadowed, subs),
        Vec::new(),
      )
    } else {
      (
        self.init_provenance_depth(base, depth, shadowed, subs),
        chain,
      )
    };
    let Some(prov) = prov else {
      return;
    };
    for (arg, named, index) in &checks {
      let verdict = self.scanned_param_verdict(&prov, &rest, named.as_deref(), *index);
      self.scanned_escape_check(*arg, depth, shadowed, subs, type_subs, verdict);
    }
  }

  /// Scans the closures `callee` resolves to under the current
  /// substitution, called with `args`, for nested escapes.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  fn scan_nested_traced_call(
    &mut self,
    callee: ExprId,
    args: &[ArgProv],
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
    depth: usize,
  ) {
    let Some(closures) = self.resolve_traced_closure_value(
      callee,
      depth + 1,
      shadowed,
      subs,
      type_subs,
      &mut BTreeSet::new(),
    ) else {
      return;
    };
    for closure in &closures {
      let (inner_subs, inner_shadowed) = seed_param_subs(
        &self.body,
        &closure.params,
        args,
        &closure.subs,
        &closure.shadowed,
      );
      let inner_type_subs = self.seed_param_type_subs(&closure.params, args, &closure.type_subs);
      self.scan_traced_body_expr(
        closure.body,
        &inner_shadowed,
        &inner_subs,
        &inner_type_subs,
        depth + 1,
      );
    }
  }

  /// One scanned statement of a traced body (see
  /// `scan_traced_call_escapes`): walks its expressions under the
  /// substitution in effect at the statement.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per statement kind in the tracing walk"
  )]
  fn scan_traced_body_stmt(
    &mut self,
    statement: &Statement,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
    depth: usize,
  ) {
    match statement {
      Statement::Let {
        init, else_block, ..
      } => {
        self.scan_traced_body_expr(*init, shadowed, subs, type_subs, depth);
        if let Some(else_id) = else_block {
          self.scan_traced_body_expr(*else_id, shadowed, subs, type_subs, depth);
        }
      },
      Statement::Assign {
        target,
        operator,
        value,
      } => {
        self.scan_traced_body_expr(*target, shadowed, subs, type_subs, depth);
        self.scan_traced_body_expr(*value, shadowed, subs, type_subs, depth);
        if operator.is_none()
          && let Some((base, chain)) = member_chain_base(&self.body, *target)
          && !chain.is_empty()
          && let Some(prov) = self.init_provenance_depth(base, depth, shadowed, subs)
        {
          let verdict = self.provenance_member_verdict(&prov, &chain);
          self.scanned_escape_check(*value, depth, shadowed, subs, type_subs, verdict);
        }
      },
      Statement::Expr(id) | Statement::Return(Some(id)) => {
        self.scan_traced_body_expr(*id, shadowed, subs, type_subs, depth);
      },
      Statement::LocalFn { .. }
      | Statement::Return(None)
      | Statement::Break
      | Statement::Continue
      | Statement::Unsupported { .. } => {},
      Statement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        match iterable {
          togi_hir::ForIterable::Expr(id) => {
            self.scan_traced_body_expr(*id, shadowed, subs, type_subs, depth);
          },
          togi_hir::ForIterable::Range { start, end, .. } => {
            self.scan_traced_body_expr(*start, shadowed, subs, type_subs, depth);
            self.scan_traced_body_expr(*end, shadowed, subs, type_subs, depth);
          },
        }
        let mut inner_subs = subs.clone();
        let mut inner_shadowed = shadowed.clone();
        let mut inner_type_subs = type_subs.clone();
        for name in pattern_names(&self.body, *pattern) {
          inner_subs.insert(name.clone(), None);
          inner_shadowed.remove(&name);
          inner_type_subs.remove(&name);
        }
        self.scan_traced_body_expr(
          *loop_body,
          &inner_shadowed,
          &inner_subs,
          &inner_type_subs,
          depth + 1,
        );
      },
      Statement::While {
        condition,
        body: loop_body,
      } => {
        let mut inner_subs = subs.clone();
        let mut inner_shadowed = shadowed.clone();
        let mut inner_type_subs = type_subs.clone();
        match condition {
          IfCondition::Expr(id) => {
            self.scan_traced_body_expr(*id, shadowed, subs, type_subs, depth);
          },
          IfCondition::Let { pattern, value } => {
            self.scan_traced_body_expr(*value, shadowed, subs, type_subs, depth);
            for (name, prov) in
              self.traced_pattern_provenances(*value, *pattern, depth, shadowed, subs)
            {
              inner_subs.insert(name.clone(), prov);
              inner_shadowed.remove(&name);
            }
            for (name, ty) in
              self.pattern_substituted_types(*value, *pattern, depth, shadowed, subs, type_subs)
            {
              match ty {
                Some(ty) => {
                  inner_type_subs.insert(name, ty);
                },
                None => {
                  inner_type_subs.remove(&name);
                },
              }
            }
          },
        }
        self.scan_traced_body_expr(
          *loop_body,
          &inner_shadowed,
          &inner_subs,
          &inner_type_subs,
          depth + 1,
        );
      },
    }
  }

  /// Scans one expression of a traced body for escapes decided
  /// by the seeded substitution: member calls and assignments,
  /// pipe captures, and nested traced calls, with block-local
  /// transfers replayed statement by statement. A closure
  /// literal's body is scanned only through a traced call.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the tracing walk"
  )]
  fn scan_traced_body_expr(
    &mut self,
    id: ExprId,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
    depth: usize,
  ) {
    if depth > 32 {
      return;
    }
    let Some(expr) = self.body.exprs.get(id.index()).cloned() else {
      return;
    };
    match expr {
      Expr::Call { callee, args, .. } => {
        let scanned_args: Vec<(ExprId, Option<String>, bool)> = args
          .iter()
          .map(|arg| match arg {
            CallArg::Positional(arg_id) => (*arg_id, None, false),
            CallArg::Named { key, value } => (*value, Some(key.clone()), false),
            CallArg::Spread(arg_id) => (*arg_id, None, true),
          })
          .collect();
        self.scan_call_escapes(
          callee,
          &scanned_args,
          None,
          shadowed,
          subs,
          type_subs,
          depth,
        );
        let mut arg_provs = self.call_arg_provs(&args, depth + 1, shadowed, subs);
        for (arg_prov, arg) in arg_provs.iter_mut().zip(&args) {
          let arg_id = match arg {
            CallArg::Positional(arg_id)
            | CallArg::Named { value: arg_id, .. }
            | CallArg::Spread(arg_id) => *arg_id,
          };
          arg_prov.ty = if arg_prov.spread {
            None
          } else {
            self.substituted_type_of(arg_id, depth + 1, shadowed, subs, type_subs)
          };
        }
        self.scan_nested_traced_call(callee, &arg_provs, shadowed, subs, type_subs, depth);
        if !matches!(
          self.body.exprs.get(callee.index()),
          Some(Expr::Closure { .. })
        ) {
          self.scan_traced_body_expr(callee, shadowed, subs, type_subs, depth + 1);
        }
        for arg in &args {
          let arg_id = match arg {
            CallArg::Positional(arg_id)
            | CallArg::Named { value: arg_id, .. }
            | CallArg::Spread(arg_id) => *arg_id,
          };
          self.scan_traced_body_expr(arg_id, shadowed, subs, type_subs, depth + 1);
        }
      },
      Expr::Pipe { left, right } => {
        let left_prov = self.init_provenance_depth(left, depth, shadowed, subs);
        let left_arg = ArgProv {
          named: None,
          prov: left_prov,
          ty: self.substituted_type_of(left, depth + 1, shadowed, subs, type_subs),
          spread: false,
        };
        self.scan_traced_body_expr(left, shadowed, subs, type_subs, depth + 1);
        match self.body.exprs.get(right.index()).cloned() {
          Some(Expr::Closure { params, body, .. }) => {
            let (inner_subs, inner_shadowed) = seed_param_subs(
              &self.body,
              &params,
              std::slice::from_ref(&left_arg),
              subs,
              shadowed,
            );
            let inner_type_subs = self.seed_param_type_subs(&params, &[left_arg], type_subs);
            self.scan_traced_body_expr(
              body,
              &inner_shadowed,
              &inner_subs,
              &inner_type_subs,
              depth + 1,
            );
          },
          Some(Expr::Call { callee, args, .. }) => {
            let scanned_args: Vec<(ExprId, Option<String>, bool)> = args
              .iter()
              .map(|arg| match arg {
                CallArg::Positional(arg_id) => (*arg_id, None, false),
                CallArg::Named { key, value } => (*value, Some(key.clone()), false),
                CallArg::Spread(arg_id) => (*arg_id, None, true),
              })
              .collect();
            self.scan_call_escapes(
              callee,
              &scanned_args,
              Some(left),
              shadowed,
              subs,
              type_subs,
              depth,
            );
            let mut arg_provs = vec![left_arg];
            let mut rest_provs = self.call_arg_provs(&args, depth + 1, shadowed, subs);
            for (arg_prov, arg) in rest_provs.iter_mut().zip(&args) {
              let arg_id = match arg {
                CallArg::Positional(arg_id)
                | CallArg::Named { value: arg_id, .. }
                | CallArg::Spread(arg_id) => *arg_id,
              };
              arg_prov.ty = if arg_prov.spread {
                None
              } else {
                self.substituted_type_of(arg_id, depth + 1, shadowed, subs, type_subs)
              };
            }
            arg_provs.extend(rest_provs);
            self.scan_nested_traced_call(callee, &arg_provs, shadowed, subs, type_subs, depth);
            if !matches!(
              self.body.exprs.get(callee.index()),
              Some(Expr::Closure { .. })
            ) {
              self.scan_traced_body_expr(callee, shadowed, subs, type_subs, depth + 1);
            }
            for arg in &args {
              let arg_id = match arg {
                CallArg::Positional(arg_id)
                | CallArg::Named { value: arg_id, .. }
                | CallArg::Spread(arg_id) => *arg_id,
              };
              self.scan_traced_body_expr(arg_id, shadowed, subs, type_subs, depth + 1);
            }
          },
          _ => {
            self.scan_call_escapes(right, &[], Some(left), shadowed, subs, type_subs, depth);
            self.scan_nested_traced_call(right, &[left_arg], shadowed, subs, type_subs, depth);
            if !matches!(
              self.body.exprs.get(right.index()),
              Some(Expr::Closure { .. })
            ) {
              self.scan_traced_body_expr(right, shadowed, subs, type_subs, depth + 1);
            }
          },
        }
      },
      Expr::Block { statements, tail } => {
        let mut block_subs = subs.clone();
        let mut block_shadowed = shadowed.clone();
        let mut block_type_subs = type_subs.clone();
        for statement in &statements {
          self.scan_traced_body_stmt(
            statement,
            &block_shadowed,
            &block_subs,
            &block_type_subs,
            depth + 1,
          );
          self.scan_block_apply_type_stmt(
            statement,
            depth + 1,
            &block_shadowed,
            &block_subs,
            &mut block_type_subs,
          );
          self.traced_block_apply_stmt(statement, depth + 1, &mut block_shadowed, &mut block_subs);
        }
        if let Some(tail) = tail {
          self.scan_traced_body_expr(
            tail,
            &block_shadowed,
            &block_subs,
            &block_type_subs,
            depth + 1,
          );
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let mut branch_subs = subs.clone();
        let mut branch_shadowed = shadowed.clone();
        let mut branch_type_subs = type_subs.clone();
        match condition {
          IfCondition::Expr(cond) => {
            self.scan_traced_body_expr(cond, shadowed, subs, type_subs, depth + 1);
          },
          IfCondition::Let { pattern, value } => {
            self.scan_traced_body_expr(value, shadowed, subs, type_subs, depth + 1);
            for (name, prov) in
              self.traced_pattern_provenances(value, pattern, depth, shadowed, subs)
            {
              branch_subs.insert(name.clone(), prov);
              branch_shadowed.remove(&name);
            }
            for (name, ty) in
              self.pattern_substituted_types(value, pattern, depth, shadowed, subs, type_subs)
            {
              match ty {
                Some(ty) => {
                  branch_type_subs.insert(name, ty);
                },
                None => {
                  branch_type_subs.remove(&name);
                },
              }
            }
          },
        }
        self.scan_traced_body_expr(
          then_branch,
          &branch_shadowed,
          &branch_subs,
          &branch_type_subs,
          depth + 1,
        );
        if let Some(else_id) = else_branch {
          self.scan_traced_body_expr(
            else_id,
            &branch_shadowed,
            &branch_subs,
            &branch_type_subs,
            depth + 1,
          );
        }
      },
      Expr::Match { subject, arms } => {
        self.scan_traced_body_expr(subject, shadowed, subs, type_subs, depth + 1);
        for arm in &arms {
          let mut arm_subs = subs.clone();
          let mut arm_shadowed = shadowed.clone();
          let mut arm_type_subs = type_subs.clone();
          for (name, prov) in
            self.traced_pattern_provenances(subject, arm.pattern, depth, shadowed, subs)
          {
            arm_subs.insert(name.clone(), prov);
            arm_shadowed.remove(&name);
          }
          for (name, ty) in
            self.pattern_substituted_types(subject, arm.pattern, depth, shadowed, subs, type_subs)
          {
            match ty {
              Some(ty) => {
                arm_type_subs.insert(name, ty);
              },
              None => {
                arm_type_subs.remove(&name);
              },
            }
          }
          if let Some(guard) = arm.guard {
            self.scan_traced_body_expr(guard, &arm_shadowed, &arm_subs, &arm_type_subs, depth + 1);
          }
          self.scan_traced_body_expr(
            arm.body,
            &arm_shadowed,
            &arm_subs,
            &arm_type_subs,
            depth + 1,
          );
        }
      },
      Expr::Closure { .. } => {},
      _ =>
        for child in expr_children(&self.body, &expr) {
          self.scan_traced_body_expr(child, shadowed, subs, type_subs, depth + 1);
        },
    }
  }

  /// The syntactic-world call provenance of `callee` with the
  /// tracing substitutions carried over as sequential locals:
  /// resolves bindings the mainline walk cannot (a local factory
  /// result whose factory is a module-level closure, and kin).
  /// Only a positive provenance is taken from this delegation.
  fn syn_delegated_call_provenance(
    &self,
    callee: ExprId,
    args: &[ArgProv],
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    if depth > 32 {
      return None;
    }
    let mut locals = subs.clone();
    for name in shadowed {
      locals.entry(name.clone()).or_insert(None);
    }
    self.syn_call_provenance(&self.body, callee, args, &locals, depth + 1)
  }

  /// The traced call provenance of the module-level `let` binding
  /// `name` when every write to it module-wide resolves to closure
  /// value(s), evaluated syntactically in their defining bodies.
  /// `Untraced` means no closure binding decides it.
  fn module_closure_call_provenance(
    &self,
    name: &str,
    args: &[ArgProv],
    depth: usize,
  ) -> TracedCall {
    let mut closures: Vec<SynClosure> = Vec::new();
    let mut seen = false;
    for item in &self.tree.items {
      let Item::TopLevel(top) = item else {
        continue;
      };
      let body = togi_hir::function_body(self.db, self.file, top.id);
      for init in closure_binding_inits(&body, name) {
        seen = true;
        let mut visited: BTreeSet<String> = BTreeSet::new();
        visited.insert(name.to_owned());
        let Some(mut resolved) =
          self.syn_resolve_closure_value(&body, init, &BTreeMap::new(), depth + 1, &mut visited)
        else {
          return TracedCall::Untraced;
        };
        closures.append(&mut resolved);
      }
    }
    if !seen {
      return TracedCall::Untraced;
    }
    self.syn_trace_closures(&closures, args, depth + 1)
  }

  /// The provenance of a call result on the provenance-tracked
  /// callee `prov`: the object provenance of its declared return
  /// type in the dependency's `.d.ts`, when resolvable.
  fn call_result_provenance(&self, prov: &ExternProvenance) -> Option<ExternProvenance> {
    let source = provenance_source(prov).to_owned();
    let text = self.read_extern_dts_text(&source)?;
    let inner = call_return_inner(&text, prov)?;
    Some(ExternProvenance::Inline {
      source,
      inner,
      chain: Vec::new(),
    })
  }

  /// The syntactic dep provenance of the module-level binding
  /// `name`: every write to it module-wide (its defining top-level
  /// `let`s and assignments anywhere it is not locally shadowed)
  /// must carry the same provenance.
  pub(super) fn module_binding_provenance(&self, name: &str) -> Option<ExternProvenance> {
    self.module_binding_provenance_depth(name, 0)
  }

  fn module_binding_provenance_depth(&self, name: &str, depth: usize) -> Option<ExternProvenance> {
    if depth > 16 || !self.module_let_binds(name) {
      return None;
    }
    // Memoized by remaining depth budget (taint is monotone in
    // budget): a result computed with at least this call's budget
    // is reused verbatim, keeping alias cycles between module
    // bindings polynomial instead of exponential. A name already
    // being computed is a cycle and carries no provenance.
    let budget = 16 - depth;
    if let Some((cached_budget, result)) = self.module_prov_cache.borrow().get(name).cloned()
      && cached_budget >= budget
    {
      return result;
    }
    if !self
      .module_prov_in_progress
      .borrow_mut()
      .insert(name.to_owned())
    {
      return None;
    }
    let result = self.compute_module_binding_provenance(name, depth);
    self.module_prov_in_progress.borrow_mut().remove(name);
    let mut cache = self.module_prov_cache.borrow_mut();
    let entry = cache.entry(name.to_owned()).or_insert((0, None));
    if budget > entry.0 {
      *entry = (budget, result.clone());
    }
    result
  }

  fn compute_module_binding_provenance(
    &self,
    name: &str,
    depth: usize,
  ) -> Option<ExternProvenance> {
    let mut writes: Vec<Option<ExternProvenance>> = Vec::new();
    for item in &self.tree.items {
      let (id, module_top) = match item {
        Item::TopLevel(top) => (top.id, true),
        Item::Function(function) => (function.id, false),
        Item::ExportDefault(default) => (default.id, false),
        _ => continue,
      };
      let body = togi_hir::function_body(self.db, self.file, id);
      let mut locals: BTreeMap<String, Option<ExternProvenance>> = BTreeMap::new();
      let mut bound: BTreeSet<String> = BTreeSet::new();
      for param in &body.params {
        locals.insert(param.name.clone(), None);
        bound.insert(param.name.clone());
        if let Some(pattern) = param.pattern {
          for bound_name in pattern_names(&body, pattern) {
            locals.insert(bound_name.clone(), None);
            bound.insert(bound_name);
          }
        }
      }
      self.syn_collect_stmts(
        &body,
        &body.statements,
        name,
        module_top,
        &mut locals,
        &mut bound,
        depth,
        &mut writes,
        0,
      );
      if let Some(tail) = body.tail {
        self.syn_collect_expr(
          &body,
          tail,
          name,
          &mut locals,
          &mut bound,
          depth,
          &mut writes,
          0,
        );
      }
    }
    if !writes.is_empty() && writes.iter().all(|write| write == &writes[0]) {
      writes[0].clone()
    } else {
      None
    }
  }

  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one walk over a scanned body, one arm per statement kind"
  )]
  fn syn_collect_stmts(
    &self,
    body: &Body,
    statements: &[Statement],
    target: &str,
    module_top: bool,
    locals: &mut BTreeMap<String, Option<ExternProvenance>>,
    bound: &mut BTreeSet<String>,
    depth: usize,
    writes: &mut Vec<Option<ExternProvenance>>,
    expr_depth: usize,
  ) {
    for statement in statements {
      match statement {
        Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          self.syn_collect_expr(
            body, *init, target, locals, bound, depth, writes, expr_depth,
          );
          let provs = self.syn_pattern_provenances(body, *init, *pattern, locals, depth);
          let bound_names = pattern_names(body, *pattern);
          if module_top && bound_names.iter().any(|bound_name| bound_name == target) {
            writes.push(
              provs
                .iter()
                .find(|(bound_name, _)| bound_name == target)
                .and_then(|(_, prov)| prov.clone()),
            );
          }
          for (bound_name, prov) in provs {
            locals.insert(bound_name.clone(), prov);
            if !module_top {
              bound.insert(bound_name);
            }
          }
          if let Some(else_id) = else_block {
            self.syn_collect_expr(
              body, *else_id, target, locals, bound, depth, writes, expr_depth,
            );
          }
        },
        Statement::Assign {
          target: assign_target,
          operator,
          value,
        } => {
          self.syn_collect_expr(
            body, *value, target, locals, bound, depth, writes, expr_depth,
          );
          self.syn_collect_expr(
            body,
            *assign_target,
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth,
          );
          let prov = if operator.is_some() {
            None
          } else {
            self.syn_provenance(body, *value, locals, depth)
          };
          if let Some(Expr::Name(written)) = body.exprs.get(assign_target.index()).cloned()
            && written == target
            && !bound.contains(&written)
          {
            writes.push(prov);
          } else if let Some(Expr::Name(written)) = body.exprs.get(assign_target.index()).cloned() {
            locals.insert(written, prov);
          }
        },
        Statement::Expr(id) | Statement::Return(Some(id)) => {
          self.syn_collect_expr(body, *id, target, locals, bound, depth, writes, expr_depth);
        },
        Statement::LocalFn {
          name: fn_name,
          definition,
        } => {
          self.syn_collect_expr(
            body,
            *definition,
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth,
          );
          locals.insert(fn_name.clone(), None);
          if !module_top {
            bound.insert(fn_name.clone());
          }
        },
        Statement::For {
          pattern,
          iterable,
          body: loop_body,
        } => {
          match iterable {
            togi_hir::ForIterable::Range { start, end, .. } => {
              self.syn_collect_expr(
                body, *start, target, locals, bound, depth, writes, expr_depth,
              );
              self.syn_collect_expr(body, *end, target, locals, bound, depth, writes, expr_depth);
            },
            togi_hir::ForIterable::Expr(id) => {
              self.syn_collect_expr(body, *id, target, locals, bound, depth, writes, expr_depth);
            },
          }
          let mut inner_locals = locals.clone();
          let mut inner_bound = bound.clone();
          for bound_name in pattern_names(body, *pattern) {
            inner_locals.insert(bound_name.clone(), None);
            inner_bound.insert(bound_name);
          }
          self.syn_collect_expr(
            body,
            *loop_body,
            target,
            &mut inner_locals,
            &mut inner_bound,
            depth,
            writes,
            expr_depth,
          );
          syn_merge_locals_back(locals, &inner_locals);
        },
        Statement::While {
          condition,
          body: loop_body,
        } => {
          let mut inner_locals = locals.clone();
          let mut inner_bound = bound.clone();
          match condition {
            IfCondition::Expr(id) => {
              self.syn_collect_expr(
                body,
                *id,
                target,
                &mut inner_locals,
                &mut inner_bound,
                depth,
                writes,
                expr_depth,
              );
            },
            IfCondition::Let { pattern, value } => {
              self.syn_collect_expr(
                body,
                *value,
                target,
                &mut inner_locals,
                &mut inner_bound,
                depth,
                writes,
                expr_depth,
              );
              for (bound_name, prov) in
                self.syn_pattern_provenances(body, *value, *pattern, locals, depth)
              {
                inner_locals.insert(bound_name.clone(), prov);
                inner_bound.insert(bound_name);
              }
            },
          }
          self.syn_collect_expr(
            body,
            *loop_body,
            target,
            &mut inner_locals,
            &mut inner_bound,
            depth,
            writes,
            expr_depth,
          );
          syn_merge_locals_back(locals, &inner_locals);
        },
        Statement::Return(None)
        | Statement::Break
        | Statement::Continue
        | Statement::Unsupported { .. } => {},
      }
    }
  }

  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one walk over a scanned body, one arm per expression kind"
  )]
  fn syn_collect_expr(
    &self,
    body: &Body,
    id: ExprId,
    target: &str,
    locals: &mut BTreeMap<String, Option<ExternProvenance>>,
    bound: &mut BTreeSet<String>,
    depth: usize,
    writes: &mut Vec<Option<ExternProvenance>>,
    expr_depth: usize,
  ) {
    if expr_depth > 256 {
      return;
    }
    let Some(expr) = body.exprs.get(id.index()).cloned() else {
      return;
    };
    match expr {
      Expr::Block { statements, tail } => {
        let mut inner_locals = locals.clone();
        let mut inner_bound = bound.clone();
        self.syn_collect_stmts(
          body,
          &statements,
          target,
          false,
          &mut inner_locals,
          &mut inner_bound,
          depth,
          writes,
          expr_depth + 1,
        );
        if let Some(tail) = tail {
          self.syn_collect_expr(
            body,
            tail,
            target,
            &mut inner_locals,
            &mut inner_bound,
            depth,
            writes,
            expr_depth + 1,
          );
        }
        syn_merge_locals_back(locals, &inner_locals);
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let mut cond_locals = locals.clone();
        let mut cond_bound = bound.clone();
        match condition {
          IfCondition::Expr(cond) => {
            self.syn_collect_expr(
              body,
              cond,
              target,
              &mut cond_locals,
              &mut cond_bound,
              depth,
              writes,
              expr_depth + 1,
            );
          },
          IfCondition::Let { pattern, value } => {
            self.syn_collect_expr(
              body,
              value,
              target,
              &mut cond_locals,
              &mut cond_bound,
              depth,
              writes,
              expr_depth + 1,
            );
            for (bound_name, prov) in
              self.syn_pattern_provenances(body, value, pattern, locals, depth)
            {
              cond_locals.insert(bound_name.clone(), prov);
              cond_bound.insert(bound_name);
            }
          },
        }
        syn_merge_locals_back(locals, &cond_locals);
        let mut then_locals = cond_locals.clone();
        let mut then_bound = cond_bound.clone();
        self.syn_collect_expr(
          body,
          then_branch,
          target,
          &mut then_locals,
          &mut then_bound,
          depth,
          writes,
          expr_depth + 1,
        );
        syn_merge_locals_back(locals, &then_locals);
        if let Some(else_id) = else_branch {
          let mut else_locals = cond_locals.clone();
          let mut else_bound = cond_bound.clone();
          self.syn_collect_expr(
            body,
            else_id,
            target,
            &mut else_locals,
            &mut else_bound,
            depth,
            writes,
            expr_depth + 1,
          );
          syn_merge_locals_back(locals, &else_locals);
        }
      },
      Expr::Match { subject, arms } => {
        self.syn_collect_expr(
          body,
          subject,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
        for arm in &arms {
          let mut inner_locals = locals.clone();
          let mut inner_bound = bound.clone();
          for (bound_name, prov) in
            self.syn_pattern_provenances(body, subject, arm.pattern, locals, depth)
          {
            inner_locals.insert(bound_name.clone(), prov);
            inner_bound.insert(bound_name);
          }
          if let Some(guard) = arm.guard {
            self.syn_collect_expr(
              body,
              guard,
              target,
              &mut inner_locals,
              &mut inner_bound,
              depth,
              writes,
              expr_depth + 1,
            );
          }
          self.syn_collect_expr(
            body,
            arm.body,
            target,
            &mut inner_locals,
            &mut inner_bound,
            depth,
            writes,
            expr_depth + 1,
          );
          syn_merge_locals_back(locals, &inner_locals);
        }
      },
      Expr::Closure {
        params,
        body: inner_body,
        ..
      } => {
        let mut inner_locals = locals.clone();
        let mut inner_bound = bound.clone();
        for param in &params {
          inner_locals.insert(param.name.clone(), None);
          inner_bound.insert(param.name.clone());
          if let Some(pattern) = param.pattern {
            for bound_name in pattern_names(body, pattern) {
              inner_locals.insert(bound_name.clone(), None);
              inner_bound.insert(bound_name);
            }
          }
        }
        self.syn_collect_expr(
          body,
          inner_body,
          target,
          &mut inner_locals,
          &mut inner_bound,
          depth,
          writes,
          expr_depth + 1,
        );
      },
      Expr::Handle { expr, clauses } => {
        self.syn_collect_expr(
          body,
          expr,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
        for clause in &clauses {
          let (params, clause_body) = match clause {
            togi_hir::HandlerClause::Operation { params, body, .. }
            | togi_hir::HandlerClause::Return { params, body } => (params, *body),
          };
          let mut inner_locals = locals.clone();
          let mut inner_bound = bound.clone();
          for param in params {
            inner_locals.insert(param.name.clone(), None);
            inner_bound.insert(param.name.clone());
            if let Some(pattern) = param.pattern {
              for bound_name in pattern_names(body, pattern) {
                inner_locals.insert(bound_name.clone(), None);
                inner_bound.insert(bound_name);
              }
            }
          }
          self.syn_collect_expr(
            body,
            clause_body,
            target,
            &mut inner_locals,
            &mut inner_bound,
            depth,
            writes,
            expr_depth + 1,
          );
        }
      },
      Expr::Call { callee, args, .. } => {
        self.syn_collect_expr(
          body,
          callee,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
        for arg in &args {
          let arg_id = match arg {
            togi_hir::CallArg::Positional(arg_id)
            | togi_hir::CallArg::Named { value: arg_id, .. }
            | togi_hir::CallArg::Spread(arg_id) => *arg_id,
          };
          self.syn_collect_expr(
            body,
            arg_id,
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth + 1,
          );
        }
      },
      Expr::Binary { left, right, .. } | Expr::Pipe { left, right } => {
        self.syn_collect_expr(
          body,
          left,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
        self.syn_collect_expr(
          body,
          right,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
      },
      Expr::Range { start, end, .. } => {
        self.syn_collect_expr(
          body,
          start,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
        self.syn_collect_expr(
          body,
          end,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
      },
      Expr::Unary { arg, .. }
      | Expr::Spread(arg)
      | Expr::Propagate(arg)
      | Expr::Try(arg)
      | Expr::Await(arg)
      | Expr::Unsafe(arg)
      | Expr::Member { object: arg, .. } => {
        self.syn_collect_expr(
          body,
          arg,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
      },
      Expr::Index { object, index } => {
        self.syn_collect_expr(
          body,
          object,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
        self.syn_collect_expr(
          body,
          index,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
      },
      Expr::Array(elems) | Expr::Tuple(elems) =>
        for elem in &elems {
          self.syn_collect_expr(
            body,
            *elem,
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth + 1,
          );
        },
      Expr::Record { fields } =>
        for field in &fields {
          let value = match field {
            togi_hir::RecordField::Field { value, .. } => *value,
            togi_hir::RecordField::Spread(spread) => *spread,
          };
          self.syn_collect_expr(
            body,
            value,
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth + 1,
          );
        },
      Expr::Template { exprs, .. } =>
        for expr_id in &exprs {
          self.syn_collect_expr(
            body,
            *expr_id,
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth + 1,
          );
        },
      Expr::New { callee, args } => {
        self.syn_collect_expr(
          body,
          callee,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
        for arg in args {
          self.syn_collect_expr(
            body,
            arg,
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth + 1,
          );
        }
      },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let togi_hir::JsxTag::Component(tag_expr) = tag {
          self.syn_collect_expr(
            body,
            tag_expr,
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth + 1,
          );
        }
        for attribute in &attributes {
          self.syn_collect_expr(
            body,
            attribute.value(),
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth + 1,
          );
        }
        for child in &children {
          self.syn_collect_expr(
            body,
            *child,
            target,
            locals,
            bound,
            depth,
            writes,
            expr_depth + 1,
          );
        }
      },
      Expr::Return(Some(value)) => {
        self.syn_collect_expr(
          body,
          value,
          target,
          locals,
          bound,
          depth,
          writes,
          expr_depth + 1,
        );
      },
      _ => {},
    }
  }

  /// Pattern provenances of a syntactic transfer in body `body`,
  /// resolved against sequential `locals` (a present clean entry
  /// shadows module bindings; an absent name falls back to them).
  fn syn_pattern_provenances(
    &self,
    body: &Body,
    source: ExprId,
    pattern: PatternId,
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
  ) -> Vec<(String, Option<ExternProvenance>)> {
    syn_pattern_selectors(body, pattern)
      .into_iter()
      .map(|(name, selectors)| {
        let mut candidates: Vec<Option<ExternProvenance>> = selectors
          .iter()
          .map(|selector| self.syn_provenance_for_selector(body, source, selector, locals, depth))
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

  /// The exits of a scanned block: every direct `return`
  /// statement with the sequential `locals` in effect at that
  /// point (prefix scans, as in `traced_block_exits`), plus the
  /// final locals for the tail.
  fn syn_block_exits(
    &self,
    body: &Body,
    statements: &[Statement],
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
  ) -> (
    Vec<SynBlockExit>,
    BTreeMap<String, Option<ExternProvenance>>,
  ) {
    let mut exits = Vec::new();
    for (index, statement) in statements.iter().enumerate() {
      if let Statement::Return(value) = statement {
        let at_point = self.syn_block_locals(body, &statements[.. index], locals, depth + 1);
        exits.push((*value, at_point));
      }
    }
    let final_locals = self.syn_block_locals(body, statements, locals, depth + 1);
    (exits, final_locals)
  }

  /// The syntactic provenance of a scanned block's value: every
  /// exit (direct `return`s, plus the tail) must agree, mirroring
  /// `traced_block_value_provenance`.
  fn syn_block_value_provenance(
    &self,
    body: &Body,
    statements: &[Statement],
    tail: Option<ExprId>,
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
  ) -> Option<ExternProvenance> {
    let (exits, final_locals) = self.syn_block_exits(body, statements, locals, depth);
    let mut result: Option<ExternProvenance> = None;
    let mut seen_exit = false;
    for (value, exit_locals) in &exits {
      let prov =
        value.and_then(|value| self.syn_provenance(body, value, exit_locals, depth + 1))?;
      if !seen_exit {
        result = Some(prov);
        seen_exit = true;
      } else if result.as_ref() != Some(&prov) {
        return None;
      }
    }
    if let Some(tail) = tail {
      let prov = self.syn_provenance(body, tail, &final_locals, depth + 1)?;
      if !seen_exit {
        result = Some(prov);
      } else if result.as_ref() != Some(&prov) {
        return None;
      }
    }
    result
  }

  /// Sequential `locals` after scanning a traced block's
  /// statements: `let`/assignment provenances transfer to later
  /// uses; a binding resolving to closure(s) leaves the map (its
  /// identity is recovered at call sites by resolution).
  fn syn_block_locals(
    &self,
    body: &Body,
    statements: &[Statement],
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
  ) -> BTreeMap<String, Option<ExternProvenance>> {
    let mut current = locals.clone();
    for statement in statements {
      match statement {
        Statement::Let { pattern, init, .. } => {
          if self
            .syn_resolve_closure_value(body, *init, &current, depth + 1, &mut BTreeSet::new())
            .is_some()
          {
            for name in pattern_names(body, *pattern) {
              current.remove(&name);
            }
          } else {
            for (name, prov) in self.syn_pattern_provenances(body, *init, *pattern, &current, depth)
            {
              current.insert(name, prov);
            }
          }
        },
        Statement::Assign {
          target,
          operator,
          value,
        } =>
          if let Some(Expr::Name(name)) = body.exprs.get(target.index()).cloned() {
            if operator.is_some() {
              current.insert(name, None);
            } else if self
              .syn_resolve_closure_value(body, *value, &current, depth + 1, &mut BTreeSet::new())
              .is_some()
            {
              current.remove(&name);
            } else {
              let prov = self.syn_provenance(body, *value, &current, depth);
              current.insert(name, prov);
            }
          },
        Statement::LocalFn { name, .. } => {
          current.remove(name);
        },
        _ => {},
      }
    }
    current
  }

  /// The closure value(s) `expr` evaluates to in scanned `body`
  /// under sequential `locals`, through closure literals, binding
  /// alias chains (local or module-level), block tails, and
  /// factory calls. `None` when any step is unknown.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per closure-value shape in the resolution walk"
  )]
  fn syn_resolve_closure_value(
    &self,
    body: &Body,
    expr: ExprId,
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
    visited: &mut BTreeSet<String>,
  ) -> Option<Vec<SynClosure>> {
    if depth > 32 {
      return None;
    }
    match body.exprs.get(expr.index())?.clone() {
      Expr::Closure {
        params,
        body: inner,
        ..
      } => {
        let mut env = locals.clone();
        for param in &params {
          env.remove(&param.name);
          if let Some(pattern) = param.pattern {
            for bound in pattern_names(body, pattern) {
              env.remove(&bound);
            }
          }
        }
        Some(vec![SynClosure {
          body: body.clone(),
          params,
          inner,
          locals: env,
        }])
      },
      Expr::Name(name) => {
        if locals.contains_key(&name) {
          return None;
        }
        if !visited.insert(name.clone()) {
          return None;
        }
        let inits = closure_binding_inits(body, &name);
        if !inits.is_empty() {
          let mut out = Vec::new();
          for init in &inits {
            let mut branch = visited.clone();
            let mut resolved =
              self.syn_resolve_closure_value(body, *init, locals, depth + 1, &mut branch)?;
            out.append(&mut resolved);
          }
          return Some(out);
        }
        if !self.module_let_binds(&name) {
          return None;
        }
        let mut out = Vec::new();
        let mut seen = false;
        for item in &self.tree.items {
          let Item::TopLevel(top) = item else {
            continue;
          };
          let def_body = togi_hir::function_body(self.db, self.file, top.id);
          for init in closure_binding_inits(&def_body, &name) {
            seen = true;
            let mut branch = visited.clone();
            let mut resolved = self.syn_resolve_closure_value(
              &def_body,
              init,
              &BTreeMap::new(),
              depth + 1,
              &mut branch,
            )?;
            out.append(&mut resolved);
          }
        }
        seen.then_some(out)
      },
      Expr::Call { callee, args, .. } => {
        let mut branch = visited.clone();
        let factories =
          self.syn_resolve_closure_value(body, callee, locals, depth + 1, &mut branch)?;
        let arg_provs = syn_call_arg_provs(self, body, &args, locals, depth + 1);
        let mut out = Vec::new();
        for factory in &factories {
          let inner_locals =
            seed_syn_locals(&factory.body, &factory.params, &arg_provs, &factory.locals);
          let mut fresh = visited.clone();
          let mut resolved = self.syn_resolve_closure_value(
            &factory.body,
            factory.inner,
            &inner_locals,
            depth + 1,
            &mut fresh,
          )?;
          out.append(&mut resolved);
        }
        Some(out)
      },
      Expr::Block { statements, tail } => {
        let (exits, final_locals) = self.syn_block_exits(body, &statements, locals, depth + 1);
        if exits.is_empty() && tail.is_none() {
          return None;
        }
        let mut out = Vec::new();
        for (value, exit_locals) in &exits {
          let value = (*value)?;
          let mut branch = visited.clone();
          let mut resolved =
            self.syn_resolve_closure_value(body, value, exit_locals, depth + 1, &mut branch)?;
          out.append(&mut resolved);
        }
        if let Some(tail) = tail {
          let mut resolved =
            self.syn_resolve_closure_value(body, tail, &final_locals, depth + 1, visited)?;
          out.append(&mut resolved);
        }
        Some(out)
      },
      Expr::Unsafe(inner) =>
        self.syn_resolve_closure_value(body, inner, locals, depth + 1, visited),
      Expr::Return(Some(value)) =>
        self.syn_resolve_closure_value(body, value, locals, depth + 1, visited),
      _ => None,
    }
  }

  /// The traced call provenance of resolved syntactic `closures`
  /// called with `args`, only when they all agree.
  fn syn_trace_closures(
    &self,
    closures: &[SynClosure],
    args: &[ArgProv],
    depth: usize,
  ) -> TracedCall {
    let mut result: Option<ExternProvenance> = None;
    for (index, closure) in closures.iter().enumerate() {
      let inner_locals = seed_syn_locals(&closure.body, &closure.params, args, &closure.locals);
      let Some(prov) = self.syn_provenance(&closure.body, closure.inner, &inner_locals, depth + 1)
      else {
        return TracedCall::Untraced;
      };
      if index == 0 {
        result = Some(prov);
      } else if result.as_ref() != Some(&prov) {
        return TracedCall::Traced(None);
      }
    }
    TracedCall::Traced(result)
  }

  fn syn_provenance_for_selector(
    &self,
    body: &Body,
    source: ExprId,
    selector: &[TaintSlot],
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
  ) -> Option<ExternProvenance> {
    if depth > 64 {
      return None;
    }
    if selector.is_empty() {
      return self.syn_provenance(body, source, locals, depth);
    }
    match body.exprs.get(source.index()).cloned() {
      Some(Expr::Unsafe(inner)) =>
        self.syn_provenance_for_selector(body, inner, selector, locals, depth + 1),
      Some(Expr::Block { statements, tail }) => {
        let (exits, final_locals) = self.syn_block_exits(body, &statements, locals, depth + 1);
        let mut result: Option<ExternProvenance> = None;
        let mut seen_exit = false;
        for (value, exit_locals) in &exits {
          let prov = value.and_then(|value| {
            self.syn_provenance_for_selector(body, value, selector, exit_locals, depth + 1)
          })?;
          if !seen_exit {
            result = Some(prov);
            seen_exit = true;
          } else if result.as_ref() != Some(&prov) {
            return None;
          }
        }
        if let Some(tail) = tail {
          let prov =
            self.syn_provenance_for_selector(body, tail, selector, &final_locals, depth + 1)?;
          if !seen_exit {
            result = Some(prov);
          } else if result.as_ref() != Some(&prov) {
            return None;
          }
        }
        result
      },
      Some(Expr::Return(Some(value))) =>
        self.syn_provenance_for_selector(body, value, selector, locals, depth + 1),
      Some(Expr::Record { fields }) if matches!(&selector[0], TaintSlot::Field(_)) => {
        let TaintSlot::Field(want) = &selector[0] else {
          return None;
        };
        fields
          .iter()
          .find_map(|field| match field {
            togi_hir::RecordField::Field { key, value } if key == want => Some(*value),
            _ => None,
          })
          .and_then(|value| {
            self.syn_provenance_for_selector(body, value, &selector[1 ..], locals, depth + 1)
          })
      },
      Some(Expr::Array(elems) | Expr::Tuple(elems)) if matches!(&selector[0], TaintSlot::Index) => {
        let mut result: Option<ExternProvenance> = None;
        for (index, elem) in elems.iter().enumerate() {
          let prov =
            self.syn_provenance_for_selector(body, *elem, &selector[1 ..], locals, depth + 1)?;
          if index == 0 {
            result = Some(prov);
          } else if result.as_ref() != Some(&prov) {
            return None;
          }
        }
        result
      },
      _ => {
        let prov = self.syn_provenance(body, source, locals, depth)?;
        provenance_apply_selector(prov, selector)
      },
    }
  }

  /// The syntactic dep provenance of expression `id` in body
  /// `body`, given sequential `locals`.
  fn syn_provenance(
    &self,
    body: &Body,
    id: ExprId,
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
  ) -> Option<ExternProvenance> {
    if depth > 64 {
      return None;
    }
    match body.exprs.get(id.index())?.clone() {
      Expr::Name(name) => self.syn_name_provenance(&name, locals, depth),
      Expr::Path(segments) => {
        let prov = self.syn_name_provenance(segments.first()?, locals, depth)?;
        Some(provenance_append_path(prov, &segments[1 ..]))
      },
      Expr::Member { object, name } => {
        let prov = self.syn_provenance(body, object, locals, depth + 1)?;
        Some(provenance_append(prov, &name))
      },
      Expr::Call { callee, args, .. } => {
        let arg_provs = syn_call_arg_provs(self, body, &args, locals, depth + 1);
        self.syn_call_provenance(body, callee, &arg_provs, locals, depth + 1)
      },
      Expr::Closure {
        params,
        body: inner,
        ..
      } => {
        let inner_locals = seed_syn_locals(body, &params, &[], locals);
        self.syn_provenance(body, inner, &inner_locals, depth + 1)
      },
      Expr::Pipe { left, right } => {
        let left_arg = ArgProv {
          named: None,
          prov: self.syn_provenance(body, left, locals, depth + 1),
          ty: None,
          spread: false,
        };
        match body.exprs.get(right.index()).cloned() {
          Some(Expr::Closure {
            params,
            body: inner,
            ..
          }) => {
            let inner_locals = seed_syn_locals(body, &params, &[left_arg], locals);
            self.syn_provenance(body, inner, &inner_locals, depth + 1)
          },
          Some(Expr::Call { callee, args, .. }) => {
            let mut arg_provs = vec![left_arg];
            arg_provs.extend(syn_call_arg_provs(self, body, &args, locals, depth + 1));
            self.syn_call_provenance(body, callee, &arg_provs, locals, depth + 1)
          },
          _ => self.syn_call_provenance(body, right, &[left_arg], locals, depth + 1),
        }
      },
      Expr::Unsafe(inner) => self.syn_provenance(body, inner, locals, depth + 1),
      Expr::Block { statements, tail } =>
        self.syn_block_value_provenance(body, &statements, tail, locals, depth + 1),
      Expr::Return(Some(value)) => self.syn_provenance(body, value, locals, depth + 1),
      Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
      } => {
        let then_prov = self.syn_provenance(body, then_branch, locals, depth + 1)?;
        let else_prov = self.syn_provenance(body, else_branch, locals, depth + 1)?;
        (then_prov == else_prov).then_some(then_prov)
      },
      Expr::Match { arms, .. } => {
        let mut result: Option<ExternProvenance> = None;
        for (index, arm) in arms.iter().enumerate() {
          let prov = self.syn_provenance(body, arm.body, locals, depth + 1)?;
          if index == 0 {
            result = Some(prov);
          } else if result.as_ref() != Some(&prov) {
            return None;
          }
        }
        result
      },
      _ => None,
    }
  }

  /// The provenance of calling `callee` in scanned `body` with
  /// arguments `args` (already evaluated against `locals`): a
  /// closure callee traces its body with parameters substituted
  /// by `args`, a plain name traces a same-module `fn`'s returns,
  /// a module-level or local closure binding's bodies, and
  /// anything else keeps the declared return-type provenance of
  /// the callee's own provenance.
  fn syn_call_provenance(
    &self,
    body: &Body,
    callee: ExprId,
    args: &[ArgProv],
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
  ) -> Option<ExternProvenance> {
    match body.exprs.get(callee.index()).cloned() {
      Some(Expr::Closure {
        params,
        body: inner,
        ..
      }) => {
        let inner_locals = seed_syn_locals(body, &params, args, locals);
        self.syn_provenance(body, inner, &inner_locals, depth + 1)
      },
      Some(Expr::Name(name)) => {
        if !locals.contains_key(&name)
          && !self.module_let_binds(&name)
          && let Some(item) = self.module_fn_item(&name)
        {
          return self.syn_fn_return_provenance(item, args, depth + 1);
        }
        if let TracedCall::Traced(traced) =
          self.syn_local_closure_call_provenance(body, &name, args, locals, depth)
        {
          return traced;
        }
        if !locals.contains_key(&name)
          && self.module_let_binds(&name)
          && let TracedCall::Traced(traced) =
            self.module_closure_call_provenance(&name, args, depth)
        {
          return traced;
        }
        let callee_prov = self.syn_provenance(body, callee, locals, depth + 1)?;
        self.call_result_provenance(&callee_prov)
      },
      _ => {
        if let Some(closures) =
          self.syn_resolve_closure_value(body, callee, locals, depth + 1, &mut BTreeSet::new())
          && let TracedCall::Traced(traced) = self.syn_trace_closures(&closures, args, depth + 1)
        {
          return traced;
        }
        let callee_prov = self.syn_provenance(body, callee, locals, depth + 1)?;
        self.call_result_provenance(&callee_prov)
      },
    }
  }

  /// The traced call provenance of the local binding `name` of
  /// scanned `body` when every write to it there resolves to
  /// closure value(s) (directly, through alias chains, or as a
  /// factory call result): their bodies' provenances under
  /// `locals` with parameters substituted by `args`, only when
  /// they all agree. A name present in `locals` (a seeded
  /// parameter or a non-closure block local) never resolves here.
  fn syn_local_closure_call_provenance(
    &self,
    body: &Body,
    name: &str,
    args: &[ArgProv],
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
  ) -> TracedCall {
    if locals.contains_key(name) {
      return TracedCall::Untraced;
    }
    let inits = closure_binding_inits(body, name);
    if inits.is_empty() {
      return TracedCall::Untraced;
    }
    let mut closures: Vec<SynClosure> = Vec::new();
    for init in &inits {
      let mut visited: BTreeSet<String> = BTreeSet::new();
      visited.insert(name.to_owned());
      let Some(mut resolved) =
        self.syn_resolve_closure_value(body, *init, locals, depth + 1, &mut visited)
      else {
        return TracedCall::Untraced;
      };
      closures.append(&mut resolved);
    }
    self.syn_trace_closures(&closures, args, depth + 1)
  }

  fn syn_name_provenance(
    &self,
    name: &str,
    locals: &BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
  ) -> Option<ExternProvenance> {
    if let Some(prov) = locals.get(name) {
      return prov.clone();
    }
    if self.module_let_binds(name) {
      return self.module_binding_provenance_depth(name, depth + 1);
    }
    self.import_provenance(name)
  }

  /// The syntactic dep provenance every exit of the same-module
  /// `fn` `item` returns when called with arguments `args` (tail
  /// plus explicit returns, must-agree): the sequential-locals
  /// scan of its body seeded with the parameters substituted by
  /// `args`, mirroring `fn_return_taint_depth` for provenance.
  fn syn_fn_return_provenance(
    &self,
    item: ItemId,
    args: &[ArgProv],
    depth: usize,
  ) -> Option<ExternProvenance> {
    if depth > 32 {
      return None;
    }
    let body = togi_hir::function_body(self.db, self.file, item);
    let mut locals = seed_syn_locals(&body, &body.params, args, &BTreeMap::new());
    let mut exits: Vec<Option<ExternProvenance>> = Vec::new();
    self.syn_ret_stmts(&body, &body.statements, &mut locals, depth, &mut exits);
    if let Some(tail) = body.tail {
      let tail_prov = self.syn_ret_value(&body, tail, &mut locals, depth, &mut exits);
      exits.push(tail_prov);
    }
    let mut result: Option<ExternProvenance> = None;
    for (index, exit) in exits.iter().enumerate() {
      let exit = exit.clone()?;
      if index == 0 {
        result = Some(exit);
      } else if result.as_ref() != Some(&exit) {
        return None;
      }
    }
    result
  }

  /// Sequential statement scan for `syn_fn_return_provenance`:
  /// `let`/assignment update `locals`, returns record exits.
  #[allow(clippy::too_many_arguments, reason = "one scan walk state")]
  fn syn_ret_stmts(
    &self,
    body: &Body,
    statements: &[Statement],
    locals: &mut BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
    exits: &mut Vec<Option<ExternProvenance>>,
  ) {
    for statement in statements {
      match statement {
        Statement::Let { pattern, init, .. } => {
          for (bound, prov) in self.syn_pattern_provenances(body, *init, *pattern, locals, depth) {
            locals.insert(bound, prov);
          }
        },
        Statement::Assign {
          target,
          operator,
          value,
        } => {
          let prov = if operator.is_some() {
            None
          } else {
            self.syn_provenance(body, *value, locals, depth)
          };
          if let Some(Expr::Name(name)) = body.exprs.get(target.index()).cloned() {
            locals.insert(name, prov);
          }
        },
        Statement::Return(Some(id)) => {
          exits.push(self.syn_provenance(body, *id, locals, depth));
        },
        Statement::Return(None) => exits.push(None),
        Statement::Expr(id) => {
          let _ = self.syn_ret_value(body, *id, locals, depth, exits);
        },
        Statement::LocalFn { name, definition } => {
          let prov = self.syn_provenance(body, *definition, locals, depth);
          locals.insert(name.clone(), prov);
        },
        Statement::For {
          pattern,
          body: loop_body,
          ..
        } => {
          let mut inner = locals.clone();
          for bound in pattern_names(body, *pattern) {
            inner.insert(bound, None);
          }
          let _ = self.syn_ret_value(body, *loop_body, &mut inner, depth, exits);
        },
        Statement::While {
          body: loop_body, ..
        } => {
          let mut inner = locals.clone();
          let _ = self.syn_ret_value(body, *loop_body, &mut inner, depth, exits);
        },
        Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
      }
    }
  }

  /// The value provenance of one expression of a scanned body,
  /// recording any nested `return` exits on the way (returns inside
  /// a closure are its own, never recorded here).
  #[allow(clippy::too_many_arguments, reason = "one scan walk state")]
  fn syn_ret_value(
    &self,
    body: &Body,
    id: ExprId,
    locals: &mut BTreeMap<String, Option<ExternProvenance>>,
    depth: usize,
    exits: &mut Vec<Option<ExternProvenance>>,
  ) -> Option<ExternProvenance> {
    if depth > 64 {
      return None;
    }
    match body.exprs.get(id.index())?.clone() {
      Expr::Block { statements, tail } => {
        let mut inner = locals.clone();
        self.syn_ret_stmts(body, &statements, &mut inner, depth, exits);
        let value = tail.and_then(|tail| self.syn_ret_value(body, tail, &mut inner, depth, exits));
        syn_merge_locals_back(locals, &inner);
        value
      },
      Expr::If {
        then_branch,
        else_branch,
        ..
      } => {
        let mut then_locals = locals.clone();
        let then_prov = self.syn_ret_value(body, then_branch, &mut then_locals, depth, exits);
        syn_merge_locals_back(locals, &then_locals);
        let else_prov = else_branch.and_then(|else_id| {
          let mut else_locals = locals.clone();
          self.syn_ret_value(body, else_id, &mut else_locals, depth, exits)
        })?;
        (then_prov.as_ref() == Some(&else_prov)).then_some(else_prov)
      },
      Expr::Match { subject, arms } => {
        let mut result: Option<ExternProvenance> = None;
        for (index, arm) in arms.iter().enumerate() {
          let mut inner = locals.clone();
          for (bound, prov) in
            self.syn_pattern_provenances(body, subject, arm.pattern, &inner, depth)
          {
            inner.insert(bound, prov);
          }
          let prov = self.syn_ret_value(body, arm.body, &mut inner, depth, exits)?;
          if index == 0 {
            result = Some(prov);
          } else if result.as_ref() != Some(&prov) {
            return None;
          }
        }
        result
      },
      Expr::Return(Some(value)) => {
        exits.push(self.syn_provenance(body, value, locals, depth));
        None
      },
      Expr::Return(None) => {
        exits.push(None);
        None
      },
      _ => self.syn_provenance(body, id, locals, depth),
    }
  }

  /// The `Promise` verdict for one parameter of a member of the
  /// imported object `imported`, following `chain` through nested
  /// object member types to the called member.
  fn dts_member_param_accepts_promise(
    &self,
    source: &str,
    imported: &str,
    chain: &[String],
    arg_name: Option<&str>,
    arg_index: usize,
  ) -> Option<bool> {
    let text = self.read_extern_dts_text(source)?;
    dts_member_param_accepts_promise(&text, imported, chain, arg_name, arg_index, 0)
  }

  /// Reads the `.d.ts` text a relative or bare specifier resolves
  /// to, in the same resolution order as shadow resolution
  /// (`pkg_interface::dts_text_for_specifier`: `exports` with the
  /// `types` condition first, then top-level `types`/`typings`,
  /// then the conventional fallbacks; relative specifiers prefer
  /// the written `.d.ts`).
  fn read_extern_dts_text(&self, source: &str) -> Option<String> {
    crate::pkg_interface::dts_text_for_specifier(
      self.db,
      self.package,
      self.file.path(self.db),
      source,
    )
  }

  pub(super) fn body_type(&mut self, id: HirTypeId, top_param: bool, at: IssueAt) -> Type {
    let shim = ModuleItemTree {
      items: self.tree.items.clone(),
      types: self.body.types.clone(),
    };
    let generics = body_generics(&self.signature);
    let mut ctx = LowerCtx::for_body(self.db, self.package, self.file, generics, at);
    let lowered = ctx.lower(&shim, self.file, id, top_param);
    ctx.issues.iter().for_each(|issue| {
      if !self.issues.contains(issue) {
        self.issues.push(issue.clone());
      }
    });
    lowered
  }

  /// The path segments of a name/path/member expression (`a.b.c`,
  /// `a::B::C` — both flatten the same way here).
  pub(super) fn path_segments(&mut self, id: ExprId) -> Vec<String> {
    let mut depth = 0;
    self.path_segments_inner(id, &mut depth)
  }

  pub(super) fn path_segments_inner(&mut self, id: ExprId, depth: &mut usize) -> Vec<String> {
    if *depth > 64 {
      return Vec::new();
    }
    *depth += 1;
    let Some(expr) = self.body.exprs.get(id.index()).cloned() else {
      return Vec::new();
    };
    match &expr {
      Expr::Name(name) => vec![name.clone()],
      Expr::Path(segments) => segments.clone(),
      Expr::Member { object, name } => {
        let mut segments = self.path_segments_inner(*object, depth);
        segments.push(name.clone());
        segments
      },
      _ => Vec::new(),
    }
  }
}

/// Every initializer expression written to the plain binding
/// `name` in `body`: pattern `let`s (plain name only), plain-name
/// assignments, and local `fn` definitions, from the body's
/// statements and every nested block's statements.
fn closure_binding_inits(body: &Body, name: &str) -> Vec<ExprId> {
  fn push_stmt(body: &Body, stmt: &Statement, name: &str, out: &mut Vec<ExprId>) {
    match stmt {
      Statement::Let { pattern, init, .. } => {
        if let Some(Pattern::Bind { name: bound, .. } | Pattern::Identifier { name: bound, .. }) =
          body.patterns.get(pattern.index())
          && bound == name
        {
          out.push(*init);
        }
      },
      Statement::Assign { target, value, .. } => {
        if let Some(Expr::Name(written)) = body.exprs.get(target.index()).cloned()
          && written == name
        {
          out.push(*value);
        }
      },
      Statement::LocalFn {
        name: fn_name,
        definition,
      } if fn_name == name => {
        out.push(*definition);
      },
      _ => {},
    }
  }
  let mut out = Vec::new();
  for stmt in &body.statements {
    push_stmt(body, stmt, name, &mut out);
  }
  for expr in &body.exprs {
    if let Expr::Block { statements, .. } = expr {
      for stmt in statements {
        push_stmt(body, stmt, name, &mut out);
      }
    }
  }
  out
}

/// The base expression and member chain of a member expression:
/// `f().a.b` decomposes to `(f(), [a, b])`.
fn member_chain_base(body: &Body, mut id: ExprId) -> Option<(ExprId, Vec<String>)> {
  let mut chain = Vec::new();
  for _ in 0 .. 64 {
    match body.exprs.get(id.index())?.clone() {
      Expr::Member { object, name } => {
        chain.push(name);
        id = object;
      },
      _ => break,
    }
  }
  chain.reverse();
  Some((id, chain))
}

/// Appends one member step to a provenance (`dep.api` from the
/// namespace, `api.sub` from the object, …).
pub(super) fn provenance_append(prov: ExternProvenance, member: &str) -> ExternProvenance {
  match prov {
    ExternProvenance::Namespace(source) => ExternProvenance::Object {
      source,
      object_name: member.to_owned(),
      chain: Vec::new(),
    },
    ExternProvenance::Object {
      source,
      object_name,
      mut chain,
    } => {
      chain.push(member.to_owned());
      ExternProvenance::Object {
        source,
        object_name,
        chain,
      }
    },
    ExternProvenance::Inline {
      source,
      inner,
      mut chain,
    } => {
      chain.push(member.to_owned());
      ExternProvenance::Inline {
        source,
        inner,
        chain,
      }
    },
  }
}

/// Appends a path's tail segments to a provenance.
fn provenance_append_path(prov: ExternProvenance, segments: &[String]) -> ExternProvenance {
  let mut current = prov;
  for segment in segments {
    current = provenance_append(current, segment);
  }
  current
}

/// Applies a pattern selector to a provenance: field steps append
/// to the chain (the first field of a namespace becomes its object
/// root); an index step or a field step on an inline value with no
/// matching member shape carries no provenance.
pub(super) fn provenance_apply_selector(
  prov: ExternProvenance,
  selector: &[TaintSlot],
) -> Option<ExternProvenance> {
  let mut current = prov;
  for slot in selector {
    let TaintSlot::Field(field) = slot else {
      return None;
    };
    current = provenance_append(current, field);
  }
  Some(current)
}

/// The dependency source a provenance reads its `.d.ts` from.
fn provenance_source(prov: &ExternProvenance) -> &str {
  match prov {
    ExternProvenance::Namespace(source)
    | ExternProvenance::Object { source, .. }
    | ExternProvenance::Inline { source, .. } => source,
  }
}

/// The full member chain a provenance plus the use-site tail
/// `rest` names (for the member-name fallback verdict).
fn provenance_full_chain(prov: &ExternProvenance, rest: &[String]) -> Vec<String> {
  match prov {
    ExternProvenance::Namespace(_) => rest.to_vec(),
    ExternProvenance::Object { chain, .. } | ExternProvenance::Inline { chain, .. } => {
      let mut full = chain.clone();
      full.extend(rest.iter().cloned());
      full
    },
  }
}

/// The object-type inner text a call on the provenance-tracked
/// callee `prov` returns, read from `text`.
fn call_return_inner(text: &str, prov: &ExternProvenance) -> Option<String> {
  match prov {
    ExternProvenance::Namespace(_) => None,
    ExternProvenance::Object {
      object_name, chain, ..
    } =>
      if chain.is_empty() {
        let ret = dts_top_level_fn_return_text(text, object_name)?;
        dts_type_to_object_inner(text, &ret, 0)
      } else {
        let inner = dts_object_inner(text, object_name, 0)?;
        member_chain_fn_return_inner(text, &inner, chain)
      },
    ExternProvenance::Inline { inner, chain, .. } =>
      if chain.is_empty() {
        None
      } else {
        member_chain_fn_return_inner(text, inner, chain)
      },
  }
}

/// The object inner text the last member of `chain` on the object
/// type `inner` returns (walking `chain` member by member).
fn member_chain_fn_return_inner(full: &str, inner: &str, chain: &[String]) -> Option<String> {
  let (last, head) = chain.split_last()?;
  let mut current = inner.to_owned();
  for seg in head {
    let segment = dts_member_segment(&current, seg)?;
    let ty = dts_member_type_text(&segment, seg)?;
    current = dts_type_to_object_inner(full, &ty, 1)?;
  }
  let segment = dts_member_segment(&current, last)?;
  let ret = dts_member_fn_return_text(&segment, last)?;
  dts_type_to_object_inner(full, &ret, 1)
}

/// Merges a branch-local sequential-locals end state back into the
/// outer state may-style: names that already existed outside keep
/// whatever provenance any branch end carries.
fn syn_merge_locals_back(
  outer: &mut BTreeMap<String, Option<ExternProvenance>>,
  inner: &BTreeMap<String, Option<ExternProvenance>>,
) {
  for (name, prov) in inner {
    if outer.contains_key(name) && prov.is_some() {
      outer.insert(name.clone(), prov.clone());
    }
  }
}

/// Binding names of `pattern` in `body` with their selectors: a
/// syntactic copy of the checker's pattern-selector walk for
/// bodies other than the one being checked.
fn syn_pattern_selectors(body: &Body, pattern: PatternId) -> Vec<(String, Vec<Vec<TaintSlot>>)> {
  fn walk(
    body: &Body,
    pattern: PatternId,
    selector: &mut Vec<TaintSlot>,
    out: &mut Vec<(String, Vec<Vec<TaintSlot>>)>,
    depth: usize,
  ) {
    if depth > 64 {
      return;
    }
    let Some(pat) = body.patterns.get(pattern.index()).cloned() else {
      return;
    };
    match pat {
      Pattern::Bind { name, .. } | Pattern::Identifier { name, .. } => {
        out.push((name, vec![selector.clone()]));
      },
      Pattern::Tuple(subs) =>
        for sub in subs {
          selector.push(TaintSlot::Index);
          walk(body, sub, selector, out, depth + 1);
          selector.pop();
        },
      Pattern::Or(subs) => {
        let mut collected: Vec<(String, Vec<Vec<TaintSlot>>, usize)> = Vec::new();
        for (sub_index, sub) in subs.iter().enumerate() {
          let mut sub_out = Vec::new();
          walk(body, *sub, selector, &mut sub_out, depth + 1);
          collected.extend(
            sub_out
              .into_iter()
              .map(|(name, selectors)| (name, selectors, sub_index)),
          );
        }
        let mut by_name: BTreeMap<String, (BTreeSet<usize>, Vec<Vec<TaintSlot>>)> = BTreeMap::new();
        for (name, selectors, sub_index) in &collected {
          let (seen, union) = by_name.entry(name.clone()).or_default();
          seen.insert(*sub_index);
          union.extend(selectors.iter().cloned());
        }
        for (name, selectors, _) in &mut collected {
          if let Some((seen, union)) = by_name.get(name)
            && seen.len() > 1
          {
            selectors.clone_from(union);
          }
        }
        out.extend(
          collected
            .into_iter()
            .map(|(name, selectors, _)| (name, selectors)),
        );
      },
      Pattern::Array(elems) =>
        for elem in elems {
          match elem {
            togi_hir::ArrayPatternElement::Pattern(sub)
            | togi_hir::ArrayPatternElement::Rest(Some(sub)) => {
              selector.push(TaintSlot::Index);
              walk(body, sub, selector, out, depth + 1);
              selector.pop();
            },
            togi_hir::ArrayPatternElement::Rest(None) => {},
          }
        },
      Pattern::Record { fields, .. } =>
        for field in fields {
          selector.push(TaintSlot::Field(field.key.clone()));
          walk(body, field.pattern, selector, out, depth + 1);
          selector.pop();
        },
      Pattern::PathVariant { fields, .. } =>
        for field in fields {
          let bind_name = match body.patterns.get(field.pattern.index()) {
            Some(Pattern::Bind { name, .. } | Pattern::Identifier { name, .. }) =>
              Some(name.clone()),
            _ => None,
          };
          let slot = field.name.as_ref().map_or_else(
            || bind_name.map_or(TaintSlot::Index, TaintSlot::Field),
            |name| TaintSlot::Field(name.clone()),
          );
          selector.push(slot);
          walk(body, field.pattern, selector, out, depth + 1);
          selector.pop();
        },
      Pattern::Range { start, end, .. } => {
        walk(body, start, selector, out, depth + 1);
        walk(body, end, selector, out, depth + 1);
      },
      Pattern::Wildcard | Pattern::Rest | Pattern::Literal(_) | Pattern::Unsupported { .. } => {},
    }
  }
  let mut out = Vec::new();
  walk(body, pattern, &mut Vec::new(), &mut out, 0);
  out
}

/// A `d.ts` member call verdict: the parameter at `arg_index` (or
/// `arg_name`) of the last member of `chain` on object `imported`.
fn dts_member_param_accepts_promise(
  text: &str,
  imported: &str,
  chain: &[String],
  arg_name: Option<&str>,
  arg_index: usize,
  depth: usize,
) -> Option<bool> {
  if depth > 8 || chain.is_empty() {
    return None;
  }
  let inner = dts_object_inner(text, imported, depth)?;
  dts_inner_param_accepts_promise(text, &inner, chain, arg_name, arg_index, depth)
}

/// The inner-based member call verdict: `inner` is the object type
/// text the chain starts from, `full` the whole `.d.ts` (for named
/// references inside member types).
fn dts_inner_param_accepts_promise(
  full: &str,
  inner: &str,
  chain: &[String],
  arg_name: Option<&str>,
  arg_index: usize,
  depth: usize,
) -> Option<bool> {
  if depth > 8 || chain.is_empty() {
    return None;
  }
  let (last, head) = chain.split_last()?;
  let mut current = inner.to_owned();
  for seg in head {
    let segment = dts_member_segment(&current, seg)?;
    let ty = dts_member_type_text(&segment, seg)?;
    current = dts_type_to_object_inner(full, &ty, depth + 1)?;
  }
  let segment = dts_member_segment(&current, last)?;
  let params = dts_member_params_text(&segment, last)?;
  dts_param_verdict(&params, arg_name, arg_index)
}

/// A `d.ts` member value verdict: whether the last member of
/// `chain` on object `imported` is a function type whose declared
/// return accepts a `Promise`.
fn dts_member_value_accepts_promise(
  text: &str,
  imported: &str,
  chain: &[String],
  depth: usize,
) -> Option<bool> {
  if depth > 8 || chain.is_empty() {
    return None;
  }
  let inner = dts_object_inner(text, imported, depth)?;
  dts_inner_value_accepts_promise(text, &inner, chain, depth)
}

/// The inner-based member value verdict (see
/// [`dts_inner_param_accepts_promise`]).
fn dts_inner_value_accepts_promise(
  full: &str,
  inner: &str,
  chain: &[String],
  depth: usize,
) -> Option<bool> {
  if depth > 8 || chain.is_empty() {
    return None;
  }
  let (last, head) = chain.split_last()?;
  let mut current = inner.to_owned();
  for seg in head {
    let segment = dts_member_segment(&current, seg)?;
    let ty = dts_member_type_text(&segment, seg)?;
    current = dts_type_to_object_inner(full, &ty, depth + 1)?;
  }
  let segment = dts_member_segment(&current, last)?;
  dts_member_fn_return_verdict(&segment, last)
}

/// The declared return-type text of a top-level function `name` in
/// `text` (`function name(…): Ret`, a const function type, or a
/// const arrow value).
fn dts_top_level_fn_return_text(text: &str, name: &str) -> Option<String> {
  dts_top_level_fn(text, name).and_then(|(_, ret)| ret)
}

/// The declared parameter-list text of a top-level function `name`.
fn dts_top_level_fn_params_text(text: &str, name: &str) -> Option<String> {
  dts_top_level_fn(text, name).map(|(params, _)| params)
}

fn dts_top_level_fn(text: &str, name: &str) -> Option<(String, Option<String>)> {
  if let Some(after) = dts_decl_after_name(text, &["function"], name) {
    let rest = text[after ..].trim_start();
    let rest = dts_strip_generics_prefix(rest);
    if let Some(rest) = rest
      && rest.starts_with('(')
    {
      let close = dts_matching(rest, 0, '(', ')')?;
      let params = rest[1 .. close].to_owned();
      let tail = rest[close + 1 ..].trim_start();
      let returned = tail
        .strip_prefix(':')
        .map(|text| text.trim().trim_end_matches(';').trim().to_owned());
      return Some((params, returned));
    }
  }
  if let Some(after) = dts_decl_after_name(text, &["const", "let", "var"], name) {
    let rest = text[after ..].trim_start();
    if let Some(ty) = rest.strip_prefix(':') {
      let ty = dts_strip_outer_parens(ty.trim().trim_end_matches(';'));
      let (params, returned) = dts_fn_type_parts(ty)?;
      return Some((params, Some(returned)));
    }
    if let Some(value) = rest.strip_prefix('=') {
      let value = dts_strip_outer_parens(value.trim());
      let (params, returned) = dts_fn_type_parts(value)?;
      return Some((params, Some(returned)));
    }
  }
  None
}

/// `ty` without a leading `<…>` generic parameter list, when present.
fn dts_strip_generics_prefix(ty: &str) -> Option<&str> {
  let ty = ty.trim_start();
  if ty.starts_with('<') {
    let close = dts_matching(ty, 0, '<', '>')?;
    Some(ty[close + 1 ..].trim_start())
  } else {
    Some(ty)
  }
}

/// The `(params, return)` texts of a function type text
/// (`(…) => Ret`, generics allowed before the parens).
fn dts_fn_type_parts(ty: &str) -> Option<(String, String)> {
  let ty = dts_strip_generics_prefix(ty.trim())?;
  if !ty.starts_with('(') {
    return None;
  }
  let close = dts_matching(ty, 0, '(', ')')?;
  let tail = ty[close + 1 ..].trim_start();
  let ret = tail.strip_prefix("=>")?.trim().trim_end_matches(';').trim();
  Some((ty[1 .. close].to_owned(), ret.to_owned()))
}

/// The `{…}` inner text of the object type `imported` names: a
/// `const imported: {…}` / `type` / `interface` declaration (or a
/// named type it references), else a `const imported = {…}` value.
fn dts_object_inner(text: &str, imported: &str, depth: usize) -> Option<String> {
  if depth > 8 {
    return None;
  }
  if let Some(after) = dts_decl_after_name(text, &["const", "let", "var"], imported) {
    let rest = text[after ..].trim_start();
    if let Some(ty) = rest.strip_prefix(':') {
      return dts_type_to_object_inner(text, ty, depth + 1);
    }
    if let Some(value) = rest.strip_prefix('=') {
      let value = value.trim_start();
      if value.starts_with('{') {
        let close = dts_matching(value, 0, '{', '}')?;
        return Some(value[1 .. close].to_owned());
      }
    }
    return None;
  }
  dts_named_type_inner(text, imported, depth)
}

/// The object `{…}` inner text a type text denotes: a brace block
/// directly, or a named interface/type alias it references.
fn dts_type_to_object_inner(full: &str, ty: &str, depth: usize) -> Option<String> {
  if depth > 8 {
    return None;
  }
  let ty = dts_strip_outer_parens(ty.trim().trim_end_matches(';'));
  if ty.starts_with('{') {
    let close = dts_matching(ty, 0, '{', '}')?;
    return Some(ty[1 .. close].to_owned());
  }
  // A named (possibly qualified/generic) reference: follow its
  // interface/alias declaration.
  let name = ty
    .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$' || c == '.'))
    .next()?
    .rsplit('.')
    .next()?;
  if name.is_empty() {
    return None;
  }
  dts_named_type_inner(full, name, depth + 1)
}

/// The `{…}` inner text of `interface <name> … {…}` or
/// `type <name> … = {…}` (following a further alias reference).
fn dts_named_type_inner(text: &str, name: &str, depth: usize) -> Option<String> {
  if depth > 8 {
    return None;
  }
  if let Some(after) = dts_decl_after_name(text, &["interface"], name) {
    let brace = text[after ..].find('{')? + after;
    let close = dts_matching(text, brace, '{', '}')?;
    return Some(text[brace + 1 .. close].to_owned());
  }
  if let Some(after) = dts_decl_after_name(text, &["type"], name) {
    let rest = text[after ..].trim_start();
    let rest = if let Some(stripped) = rest.strip_prefix('<') {
      let close = dts_matching(&format!("<{stripped}"), 0, '<', '>')?;
      rest[close + 1 ..].trim_start()
    } else {
      rest
    };
    let ty = rest.strip_prefix('=')?.trim_start();
    return dts_type_to_object_inner(text, ty, depth + 1);
  }
  None
}

/// Byte index just past the declaration of `name` introduced by
/// any of `keywords` (`const api`, `interface Api`, …).
fn dts_decl_after_name(text: &str, keywords: &[&str], name: &str) -> Option<usize> {
  let mut start = 0;
  while let Some(rel) = text[start ..].find(name) {
    let at = start + rel;
    let before_ok = text[.. at]
      .chars()
      .next_back()
      .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$'));
    let after_idx = at + name.len();
    let after_ok = text[after_idx ..]
      .chars()
      .next()
      .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$'));
    if before_ok
      && after_ok
      && keywords
        .iter()
        .any(|kw| dts_prev_word_is(text[.. at].trim_end(), kw))
    {
      return Some(after_idx);
    }
    start = at + name.len();
  }
  None
}

fn dts_prev_word_is(before: &str, kw: &str) -> bool {
  let word: String = before
    .chars()
    .rev()
    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
    .collect::<String>()
    .chars()
    .rev()
    .collect();
  word == kw
}

/// The raw segment text of member `member` inside an object-type
/// inner text (to its top-level `;`/`,`/next-member boundary).
fn dts_member_segment(inner: &str, member: &str) -> Option<String> {
  let mut i = 0;
  let mut depth: i32 = 0;
  while i < inner.len() {
    let ch = inner[i ..].chars().next()?;
    // The `>` of a `=>` does not close a `<…>`; closers never drive
    // the depth below the top level (a negative depth would hide
    // every later member from the `depth == 0` test below).
    let arrow_gt = ch == '>' && inner[.. i].ends_with('=');
    match ch {
      '(' | '[' | '{' | '<' => depth += 1,
      ')' | ']' | '}' => depth = (depth - 1).max(0),
      '>' if !arrow_gt => depth = (depth - 1).max(0),
      _ => {},
    }
    if depth == 0 && (ch.is_alphabetic() || ch == '_' || ch == '$') {
      let word_end = inner[i ..]
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .map_or(inner.len(), |rel| i + rel);
      if &inner[i .. word_end] == member {
        let next = inner[word_end ..].trim_start();
        if next.starts_with('(') || next.starts_with(':') || next.starts_with('?') {
          return Some(inner[i .. dts_member_end(inner, i)].trim().to_owned());
        }
      }
      i = word_end;
      continue;
    }
    i += ch.len_utf8();
  }
  None
}

fn dts_member_end(inner: &str, start: usize) -> usize {
  let mut depth: i32 = 0;
  let mut i = start;
  while i < inner.len() {
    let ch = inner[i ..].chars().next().unwrap_or(' ');
    let arrow_gt = ch == '>' && inner[.. i].ends_with('=');
    match ch {
      '(' | '[' | '{' | '<' => depth += 1,
      ')' | ']' | '}' => depth = (depth - 1).max(0),
      '>' if !arrow_gt => depth = (depth - 1).max(0),
      ';' | ',' if depth <= 0 => return i,
      '\n' if depth <= 0 => {
        let so_far = inner[start .. i].trim_end();
        let complete = so_far.contains(':') || so_far.contains("=>") || so_far.ends_with(')');
        let dangling = so_far.ends_with(':')
          || so_far.ends_with(',')
          || so_far.ends_with("=>")
          || so_far.ends_with('|');
        if complete && !dangling {
          return i;
        }
      },
      _ => {},
    }
    i += ch.len_utf8();
  }
  inner.len()
}

/// The declared type text of a member: after its `:` for a
/// property, or a reconstructed `(params) => ret` for a method.
fn dts_member_type_text(segment: &str, member: &str) -> Option<String> {
  let after = segment.strip_prefix(member)?;
  let after = after
    .trim_start()
    .strip_prefix('?')
    .unwrap_or(after)
    .trim_start();
  if let Some(ty) = after.strip_prefix(':') {
    return Some(ty.trim().trim_end_matches(';').trim().to_owned());
  }
  if after.starts_with('(') {
    let close = dts_matching(after, 0, '(', ')')?;
    let params = &after[..= close];
    let tail = after[close + 1 ..].trim_start();
    let returned = tail.strip_prefix(':').map_or("any", str::trim);
    return Some(format!(
      "{params} => {}",
      returned.trim_end_matches(';').trim()
    ));
  }
  None
}

/// The parameter-list text of a member: a method's own parens, or
/// the parens of its property function type.
fn dts_member_params_text(segment: &str, member: &str) -> Option<String> {
  let after = segment.strip_prefix(member)?;
  let after = after
    .trim_start()
    .strip_prefix('?')
    .unwrap_or(after)
    .trim_start();
  if after.starts_with('(') {
    let close = dts_matching(after, 0, '(', ')')?;
    return Some(after[1 .. close].to_owned());
  }
  let ty = after.strip_prefix(':')?.trim_start();
  let ty = dts_strip_outer_parens(ty);
  if ty.starts_with('(') {
    let close = dts_matching(ty, 0, '(', ')')?;
    // The parens must be the function's own (followed by `=>`).
    if ty[close + 1 ..].trim_start().starts_with("=>") {
      return Some(ty[1 .. close].to_owned());
    }
  }
  None
}

/// The declared return-type text of a member (method return
/// annotation or property function type).
fn dts_member_fn_return_text(segment: &str, member: &str) -> Option<String> {
  let after = segment.strip_prefix(member)?;
  let after = after
    .trim_start()
    .strip_prefix('?')
    .unwrap_or(after)
    .trim_start();
  if after.starts_with('(') {
    let close = dts_matching(after, 0, '(', ')')?;
    let tail = after[close + 1 ..].trim_start();
    let returned = tail.strip_prefix(':')?;
    return Some(returned.trim().trim_end_matches(';').trim().to_owned());
  }
  let ty = after.strip_prefix(':')?;
  let ty = dts_strip_outer_parens(ty.trim().trim_end_matches(';'));
  let arrow = dts_fn_arrow(ty)?;
  Some(
    ty[arrow + 2 ..]
      .trim()
      .trim_end_matches(';')
      .trim()
      .to_owned(),
  )
}

/// Whether a member's own declared return accepts a `Promise`
/// (property function type or method return annotation).
fn dts_member_fn_return_verdict(segment: &str, member: &str) -> Option<bool> {
  let after = segment.strip_prefix(member)?;
  let after = after
    .trim_start()
    .strip_prefix('?')
    .unwrap_or(after)
    .trim_start();
  if after.starts_with('(') {
    let close = dts_matching(after, 0, '(', ')')?;
    let tail = after[close + 1 ..].trim_start();
    let returned = tail.strip_prefix(':')?;
    return dts_ret_verdict(returned);
  }
  let ty = after.strip_prefix(':')?;
  dts_fn_return_verdict(ty)
}

/// The verdict for one parameter of a parameter list: its type
/// must be a function type whose return is the answer.
fn dts_param_verdict(params: &str, arg_name: Option<&str>, arg_index: usize) -> Option<bool> {
  let params = dts_split_top_level(params, ',');
  let param = match arg_name {
    Some(want) => params.iter().find(|p| {
      let name = p
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches('?');
      name == want
    })?,
    None => params.get(arg_index)?,
  };
  let colon = dts_find_top_level(param, ':')?;
  dts_fn_return_verdict(param[colon + 1 ..].trim())
}

fn dts_fn_return_verdict(ty: &str) -> Option<bool> {
  let ty = dts_strip_outer_parens(ty.trim().trim_end_matches(';'));
  let arrow = dts_fn_arrow(ty)?;
  dts_ret_verdict(&ty[arrow + 2 ..])
}

fn dts_ret_verdict(ret: &str) -> Option<bool> {
  let parts = dts_split_top_level(ret.trim().trim_end_matches(';'), '|');
  let mut saw = false;
  let mut all_concrete = true;
  for part in &parts {
    let part = dts_strip_outer_parens(part.trim());
    if part.is_empty() {
      continue;
    }
    saw = true;
    if part.starts_with("PromiseLike") || part.starts_with("Promise") {
      return Some(true);
    }
    let token: String = part
      .chars()
      .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
      .collect();
    if !matches!(
      token.as_str(),
      "void"
        | "undefined"
        | "null"
        | "never"
        | "number"
        | "string"
        | "boolean"
        | "bigint"
        | "symbol"
        | "object"
    ) {
      all_concrete = false;
    }
  }
  if saw && all_concrete {
    Some(false)
  } else {
    None
  }
}

fn dts_fn_arrow(text: &str) -> Option<usize> {
  let mut depth: i32 = 0;
  let chars: Vec<(usize, char)> = text.char_indices().collect();
  for (pos, (idx, ch)) in chars.iter().enumerate() {
    match ch {
      '(' | '[' | '{' | '<' => depth += 1,
      ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
      '=' if depth <= 0 && chars.get(pos + 1).is_some_and(|(_, c)| *c == '>') => {
        return Some(*idx);
      },
      _ => {},
    }
  }
  None
}

fn dts_strip_outer_parens(mut text: &str) -> &str {
  loop {
    let trimmed = text.trim();
    if trimmed.starts_with('(')
      && let Some(close) = dts_matching(trimmed, 0, '(', ')')
      && trimmed[close + 1 ..].trim().is_empty()
    {
      text = &trimmed[1 .. close];
    } else {
      return trimmed;
    }
  }
}

/// Index of the `close_ch` matching the `open_ch` at `open`,
/// honouring string literals and comments.
fn dts_matching(text: &str, open: usize, open_ch: char, close_ch: char) -> Option<usize> {
  let chars: Vec<(usize, char)> = text[open ..].char_indices().collect();
  let mut depth: i32 = 0;
  let mut in_str: Option<char> = None;
  let mut i = 0;
  while i < chars.len() {
    let (rel, ch) = chars[i];
    let idx = open + rel;
    i += 1;
    if let Some(q) = in_str {
      if ch == q {
        in_str = None;
      } else if ch == '\\' {
        i += 1;
      }
      continue;
    }
    match ch {
      '"' | '\'' | '`' => in_str = Some(ch),
      '/' if chars.get(i).is_some_and(|(_, c)| *c == '/') => {
        while i < chars.len() && chars[i].1 != '\n' {
          i += 1;
        }
      },
      '/' if chars.get(i).is_some_and(|(_, c)| *c == '*') => {
        i += 1;
        while i < chars.len() {
          let c = chars[i].1;
          i += 1;
          if c == '*' && chars.get(i).is_some_and(|(_, next)| *next == '/') {
            i += 1;
            break;
          }
        }
      },
      c if c == open_ch => depth += 1,
      c if c == close_ch => {
        if close_ch == '>' && text[.. idx].ends_with('-') {
          continue;
        }
        depth -= 1;
        if depth == 0 {
          return Some(idx);
        }
      },
      _ => {},
    }
  }
  None
}

fn dts_find_top_level(text: &str, target: char) -> Option<usize> {
  let mut depth: i32 = 0;
  for (idx, ch) in text.char_indices() {
    match ch {
      '<' if text[.. idx].ends_with('-') => {},
      '(' | '[' | '{' | '<' => depth += 1,
      ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
      c if c == target && depth <= 0 => return Some(idx),
      _ => {},
    }
  }
  None
}

fn dts_split_top_level(text: &str, sep: char) -> Vec<String> {
  let mut out = Vec::new();
  let mut depth: i32 = 0;
  let mut start = 0;
  for (idx, ch) in text.char_indices() {
    match ch {
      '<' if text[.. idx].ends_with('-') => {},
      '(' | '[' | '{' | '<' => depth += 1,
      ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
      c if c == sep && depth <= 0 => {
        out.push(text[start .. idx].to_owned());
        start = idx + ch.len_utf8();
      },
      _ => {},
    }
  }
  out.push(text[start ..].to_owned());
  out
}
