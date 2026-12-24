use std::{
  cell::RefCell,
  hash::{Hash, Hasher},
  rc::Rc,
};

use rustc_hash::{FxHashMap, FxHasher};

use super::{
  ArgRef,
  BTreeMap,
  BTreeSet,
  Body,
  CallArg,
  Checker,
  EffectApp,
  EffectRow,
  EffectVar,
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
  selectors::{SelectorValue, apply_selector, pattern_bind_selectors},
};

/// One call argument's traced dep provenance, in call order:
/// `named` is the argument key for a named argument (`None` for a
/// positional one). A non-literal spread stays one flagged entry
/// carrying its source collection's whole provenance to its own
/// positional slot (U5 (b)); literal spreads expand per element
/// at evaluation time. `ty` is the
/// argument's type as known at the traced call site (the traced
/// scan fills it; the provenance-only walks leave it `None`).
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct ArgProv {
  named: Option<String>,
  prov: Option<ExternProvenance>,
  ty: Option<Type>,
  spread: bool,
}

/// Caller-argument type substitutions of a traced-body scan,
/// by parameter/binding name (see `seed_params`).
type TypeSubs = BTreeMap<String, Type>;

/// The provenance a call with evaluated arguments `args` gives the
/// parameter at positional `index` (or named `param`): a named
/// argument for the parameter wins, else the positional argument at
/// that index; a missing argument carries none. A spread argument
/// (U5 (b)) carries its source collection's whole provenance — a
/// must-agree value, so every spliced element carries it — to its
/// own positional slot only; literal spreads are expanded
/// per-element at evaluation time and never reach here flagged.
fn arg_prov_for(args: &[ArgProv], index: usize, param: &str) -> Option<ExternProvenance> {
  if let Some(arg) = args.iter().find(|arg| arg.named.as_deref() == Some(param)) {
    return arg.prov.clone();
  }
  for (pos, arg) in args.iter().filter(|arg| arg.named.is_none()).enumerate() {
    if pos == index {
      return arg.prov.clone();
    }
    if arg.spread {
      // An unexpanded spread has unknown runtime arity, so later
      // positional arguments cannot be aligned to fixed parameter slots.
      return None;
    }
  }
  None
}

/// The type a call with evaluated arguments `args` gives the
/// parameter at positional `index` (or named `param`), as in
/// `arg_prov_for`.
fn arg_ty_for(args: &[ArgProv], index: usize, param: &str) -> Option<Type> {
  if let Some(arg) = args.iter().find(|arg| arg.named.as_deref() == Some(param)) {
    return if arg.spread { None } else { arg.ty.clone() };
  }
  for (pos, arg) in args.iter().filter(|arg| arg.named.is_none()).enumerate() {
    if pos == index {
      return if arg.spread { None } else { arg.ty.clone() };
    }
    if arg.spread {
      return None;
    }
  }
  None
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
/// must agree, as in the pattern transfers of the fold.
fn selector_agree_prov(
  arg: Option<&ExternProvenance>,
  selectors: &[Vec<TaintSlot>],
) -> Option<ExternProvenance> {
  let mut candidates: Vec<Option<ExternProvenance>> = selectors
    .iter()
    .map(|selector| arg.and_then(|prov| apply_selector(prov.clone(), selector)))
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

/// How a provenance fold resolves a name absent from its
/// `locals`: `Traced` folds the body being checked (recorded
/// binding provenances, locally-live bindings, module bindings,
/// imports, pipe captures, recorded types); `Foreign` folds
/// another body of the module (sequential locals, then module
/// bindings, then imports; no recorded types).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProvResolve {
  Traced,
  Foreign,
}

/// The context of one provenance fold: the resolver for names
/// absent from `locals`, plus foreign-Body carriage (`foreign`
/// is `None` for the checker's own body), and the sequential
/// substitutions in effect. `locals` maps a name to its traced
/// provenance — a present `None` is traced-and-provenanceless
/// and shadows the resolver fallback, subsuming the old traced
/// walk's separate shadowed set and the syntactic walk's
/// sequential locals in one map; `type_subs` carries caller
/// argument types under the same names.
/// One fold-scoped memo of `value_provenance` results, shared by
/// every context clone derived within a single fold (checker state
/// the fold reads — recorded types, binding facts, substitutions —
/// is frozen for the fold's duration, so `(body, expr, locals,
/// type_subs, resolve, depth)` determines the result). Keyed by a
/// structural hash pair of the folded body (`(0, 0)` for the
/// checker's own body), never by pointer: foreign bodies arrive as
/// fresh clones per resolution.
type ProvMemoKey = (
  (u64, u64),
  ExprId,
  Vec<(String, Option<ExternProvenance>)>,
  Vec<(String, Type)>,
  bool,
  usize,
);
pub(super) type ProvMemo =
  Rc<RefCell<FxHashMap<ProvMemoKey, (Option<ExternProvenance>, Option<Type>)>>>;

#[derive(Clone)]
struct ProvCtx<'a> {
  foreign: Option<&'a Body>,
  resolve: ProvResolve,
  locals: BTreeMap<String, Option<ExternProvenance>>,
  type_subs: TypeSubs,
  memo: ProvMemo,
  body_key: (u64, u64),
}

fn prov_body_key(body: &Body) -> (u64, u64) {
  let mut first = FxHasher::default();
  0u8.hash(&mut first);
  body.hash(&mut first);
  let mut second = FxHasher::default();
  1u8.hash(&mut second);
  body.hash(&mut second);
  (first.finish(), second.finish())
}

impl<'a> ProvCtx<'a> {
  fn traced() -> Self {
    Self {
      foreign: None,
      resolve: ProvResolve::Traced,
      locals: BTreeMap::new(),
      type_subs: BTreeMap::new(),
      memo: Rc::new(RefCell::new(FxHashMap::default())),
      body_key: (0, 0),
    }
  }

  fn foreign(body: &'a Body) -> Self {
    Self {
      foreign: Some(body),
      resolve: ProvResolve::Foreign,
      locals: BTreeMap::new(),
      type_subs: BTreeMap::new(),
      memo: Rc::new(RefCell::new(FxHashMap::default())),
      body_key: prov_body_key(body),
    }
  }
}

/// A closure value resolved by the provenance fold, with the
/// substitution state its captured environment traces under
/// (the defining body's `locals`/`type_subs` with its own
/// parameters removed). `body` is `None` when the closure lives
/// in the checker's current body, else the owning foreign body.
struct ResolvedClosure {
  body: Option<Body>,
  params: Vec<togi_hir::Param>,
  inner: ExprId,
  locals: BTreeMap<String, Option<ExternProvenance>>,
  type_subs: TypeSubs,
  resolve: ProvResolve,
  memo: ProvMemo,
  body_key: (u64, u64),
}

impl ResolvedClosure {
  fn ctx(&self) -> ProvCtx<'_> {
    ProvCtx {
      foreign: self.body.as_ref(),
      resolve: self.resolve,
      locals: self.locals.clone(),
      type_subs: self.type_subs.clone(),
      memo: self.memo.clone(),
      body_key: self.body_key,
    }
  }
}

/// Whether `ty` mentions an inference variable anywhere inside it
/// (checker-local state that must never key a module-wide cache).
fn type_contains_var(ty: &Type) -> bool {
  match ty.data() {
    TypeData::Var(_) => true,
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
      type_contains_var(elem),
    TypeData::Map(key, value) => type_contains_var(key) || type_contains_var(value),
    TypeData::Tuple(elems) | TypeData::Union(elems) => elems.iter().any(type_contains_var),
    TypeData::Function { params, ret, .. } =>
      params.iter().any(type_contains_var) || type_contains_var(ret),
    TypeData::Record { fields, .. } => fields
      .iter()
      .any(|(_, field_ty)| type_contains_var(field_ty)),
    TypeData::Nominal { args, .. } => args.iter().any(type_contains_var),
    _ => false,
  }
}

/// The body a fold context folds: the foreign body it carries,
/// else the checker's own body passed as `current`.
fn body_of<'c>(ctx: &ProvCtx<'c>, current: &'c Body) -> &'c Body {
  ctx.foreign.unwrap_or(current)
}

/// Whether tracing a callee through a closure binding decided
/// its provenance (`Traced`, possibly carrying none) or did not
/// apply (`Untraced`, identifiers fall through to the declared
/// return-type provenance).
#[derive(Clone)]
pub(super) enum TracedCall {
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

/// The one provenance every candidate carries, when they are all
/// present and equal; `None` otherwise.
fn agree_prov(candidates: Vec<Option<ExternProvenance>>) -> Option<ExternProvenance> {
  let mut candidates = candidates.into_iter();
  let first = candidates.next()??;
  if candidates.all(|candidate| candidate.as_ref() == Some(&first)) {
    Some(first)
  } else {
    None
  }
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
pub(super) fn expr_children(body: &Body, expr: &Expr) -> Vec<ExprId> {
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

/// Whether `ty` has an `Unknown` hole outside any function type
/// (S6b): such a top-level binding is undetermined at declaration
/// and needs an annotation. Holes inside a function type are
/// generic instantiation variables; `Extern` is a deliberate
/// JS-side type, not a hole.
pub(super) fn undetermined_outside_function(ty: &Type) -> bool {
  match ty.data() {
    TypeData::Unknown => true,
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
      undetermined_outside_function(elem),
    TypeData::Map(key, value) =>
      undetermined_outside_function(key) || undetermined_outside_function(value),
    TypeData::Tuple(elems) | TypeData::Union(elems) =>
      elems.iter().any(undetermined_outside_function),
    TypeData::Record { fields, .. } => fields
      .iter()
      .any(|(_, field_ty)| undetermined_outside_function(field_ty)),
    TypeData::Nominal { args, .. } => args.iter().any(undetermined_outside_function),
    // Holes inside a function type instantiate per use (`let g =
    // Array::from`); a function-typed binding is never itself
    // undetermined at declaration.
    _ => false,
  }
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
    // A generic function is not cached (N20): its type carries the
    // fresh variables of one instantiation, so caching it would pin
    // every later use in the body to the first use's instantiation
    // (`id(1)` then `id('a')`). Each lookup re-instantiates instead.
    if let Some(ty) = self.module_binding(name) {
      let generic_fn = self.module_fn_item(name).is_some_and(|item| {
        !item_signature(self.db, self.package, self.file, item)
          .generic_params
          .is_empty()
      });
      if !generic_fn {
        self.module_lets.insert(name.to_owned(), ty.clone());
      }
      return Some(ty);
    }
    // An import (same no-cache rule for a generic imported function).
    if let Some(ty) = self.import_binding_type(name) {
      let generic_fn = self
        .imported_signature(name)
        .is_some_and(|(sig, _)| !sig.generic_params.is_empty());
      if !generic_fn {
        self.module_lets.insert(name.to_owned(), ty.clone());
      }
      return Some(ty);
    }
    if togi_hir::JS_GLOBALS.contains(&name) {
      return Some(Type::extern_());
    }
    None
  }

  pub(super) fn module_binding(&mut self, name: &str) -> Option<Type> {
    // Which bindings are visible mirrors HIR resolution
    // (`resolution/bodies.rs`): a top-level statement body sees the
    // top-level `let`s before it; a `fn` body (called later, if at
    // all) sees them all. Within the visible set the *last* binding
    // of a name wins (#45: shadowing resolves to the nearest
    // binding, never the first).
    let caller_is_top_level = matches!(
      self.tree.items.get(self.item_id.index()),
      Some(Item::TopLevel(_))
    );
    let mut found: Option<Type> = None;
    for item in self.tree.items.clone() {
      if caller_is_top_level && item.id().index() >= self.item_id.index() {
        break;
      }
      match &item {
        Item::Function(fn_item) if fn_item.name == name && !fn_item.is_method() => {
          found = Some(self.module_fn_type(fn_item.id));
        },
        Item::TopLevel(top) => {
          if let Some(ty) = self.top_level_let_annotation(top.id, name) {
            found = Some(ty);
            continue;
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
          // item's inferred binding type. Top-level-to-top-level
          // lookups only go backwards in source order, so this chain
          // cannot cycle.
          //
          // S6b (Rust-style B′, owner ruling 2026-12-22): a top-level
          // binding's type is resolved ONCE at its declaration and
          // stored; every use reads the stored type (cached in
          // `module_lets` by `lookup`). Holes outside a function
          // type stay `Unknown` — the declaring item reports them
          // as `togi/needs-type-annotation` (see `runner.rs`), so a
          // use requiring a concrete type mismatches instead of
          // silently re-typing the binding per use (#44:
          // `let mut xs = []`, `xs.push(1)`, `let s: String =
          // xs[0]` used to check clean and print `undefined`).
          // Holes *inside* a function type are instantiation
          // variables instead: a stored generic fn item
          // (`let g = Array::from`) is instantiated at each use
          // like a module-level generic function. An `Extern`
          // binding likewise stays `Extern` (a deliberate JS-side
          // type, not an inference hole).
          if self.allows_top_infer(top.id)
            && !self.in_same_cyclic_scc(top.id)
            && let Some(bound) = infer_body(self.db, self.package, self.file, top.id)
              .bindings
              .iter()
              .find(|binding| binding.name == name)
              .map(|binding| binding.ty.clone())
          {
            found = Some(self.instantiate_unknown_holes(&bound));
          } else if binds_name {
            found = None;
          }
        },
        _ => {},
      }
    }
    found
  }

  /// Instantiates the `Unknown` holes of a stored top-level binding
  /// type that sit inside a function type (S6b), together with the
  /// stored effect-row variables kept by binding storage: a stored
  /// function (`let g = Array::from`, `let myMap = mapEff`) is
  /// instantiated at each use like a module-level generic function,
  /// effect rows included. Holes outside any function type
  /// (an empty array's element, `None`'s payload, a `.try` error
  /// slot) stay `Unknown` — they are undetermined, not generic —
  /// so a later use requiring a concrete type is a mismatch
  /// (annotate the binding to pin it) rather than a fresh variable
  /// that agrees with anything.
  pub(super) fn instantiate_unknown_holes(&mut self, ty: &Type) -> Type {
    // One memo per instantiation: a stored row variable shared by
    // an outer function row and a callback row (`with e` on both)
    // must freshen to a single variable of this checker, or the
    // call's result row and its callback row would disagree.
    let mut row_memo: BTreeMap<u32, u32> = BTreeMap::new();
    self.instantiate_unknown_holes_in(ty, false, &mut row_memo)
  }

  fn instantiate_unknown_holes_in(
    &mut self,
    ty: &Type,
    in_function: bool,
    row_memo: &mut BTreeMap<u32, u32>,
  ) -> Type {
    match ty.data().clone() {
      TypeData::Unknown if in_function => self.fresh(),
      TypeData::Array(elem) =>
        Type::array(self.instantiate_unknown_holes_in(&elem, in_function, row_memo)),
      TypeData::Set(elem) =>
        Type::set(self.instantiate_unknown_holes_in(&elem, in_function, row_memo)),
      TypeData::Promise(elem) =>
        Type::promise(self.instantiate_unknown_holes_in(&elem, in_function, row_memo)),
      TypeData::Map(key, value) => Type::map(
        self.instantiate_unknown_holes_in(&key, in_function, row_memo),
        self.instantiate_unknown_holes_in(&value, in_function, row_memo),
      ),
      TypeData::Tuple(elems) => Type::tuple(
        elems
          .iter()
          .map(|elem| self.instantiate_unknown_holes_in(elem, in_function, row_memo))
          .collect(),
      ),
      TypeData::Function {
        params,
        ret,
        effects,
      } => {
        let params: Vec<Type> = params
          .iter()
          .map(|param| self.instantiate_unknown_holes_in(param, true, row_memo))
          .collect();
        let ret = self.instantiate_unknown_holes_in(&ret, true, row_memo);
        // Stored row variables (kept by `prune_binding`) instantiate
        // per use exactly like `Unknown` holes inside the function;
        // effect arguments' holes freshen too. Rigid parameters
        // pass through unchanged.
        let effects = EffectRow {
          effects: effects
            .effects
            .iter()
            .map(|app| EffectApp {
              decl: app.decl.clone(),
              name: app.name.clone(),
              args: app
                .args
                .iter()
                .map(|arg| self.instantiate_unknown_holes_in(arg, true, row_memo))
                .collect(),
            })
            .collect(),
          vars: effects
            .vars
            .iter()
            .map(|var| match var {
              EffectVar::Var(id) => {
                let fresh = *row_memo.entry(*id).or_insert_with(|| self.fresh_row_var());
                EffectVar::Var(fresh)
              },
              param @ EffectVar::Param { .. } => param.clone(),
            })
            .collect(),
        };
        Type::function_with_effects(params, ret, effects)
      },
      TypeData::Record { fields, tail } => Type::new(TypeData::Record {
        fields: fields
          .iter()
          .map(|(name, field_ty)| {
            (
              name.clone(),
              self.instantiate_unknown_holes_in(field_ty, in_function, row_memo),
            )
          })
          .collect(),
        tail,
      }),
      TypeData::Nominal { decl, name, args } => Type::new(TypeData::Nominal {
        decl,
        name,
        args: args
          .iter()
          .map(|arg| self.instantiate_unknown_holes_in(arg, in_function, row_memo))
          .collect(),
      }),
      TypeData::Union(members) => Type::new(TypeData::Union(
        members
          .iter()
          .map(|member| self.instantiate_unknown_holes_in(member, in_function, row_memo))
          .collect(),
      )),
      _ => ty.clone(),
    }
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
  pub(super) fn module_level_binds(&self, name: &str) -> bool {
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
      return crate::pkg_interface::relative_fn_is_pure(
        self.db,
        self.package,
        &from_dir,
        source,
        &imported,
      );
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

  /// The `Promise` verdict for one constructor parameter of a
  /// genuine extern class callee (`new dep.Foo(cb)`, U5 (c)): the
  /// member/function verdicts above do not read class
  /// declarations, so a `class Foo { constructor(…) }` declaration
  /// in the callee's `.d.ts` votes here with the same
  /// must-agree-over-overloads rule as `dts_param_accepts_promise`.
  /// `None` when the callee is no tracked class or no constructor
  /// decides.
  pub(super) fn extern_ctor_param_accepts_promise(
    &mut self,
    callee: ExprId,
    arg_index: usize,
  ) -> Option<bool> {
    let segments = self.path_segments(callee);
    let head = segments.first()?;
    if let Some(prov) = self.head_provenance(head) {
      let class_name = match &prov {
        ExternProvenance::Namespace(_) if segments.len() == 2 => segments[1].clone(),
        ExternProvenance::Object {
          object_name, chain, ..
        } if chain.is_empty() && segments.len() == 1 => object_name.clone(),
        _ => return None,
      };
      let text = self.read_extern_dts_text(provenance_source(&prov))?;
      return dts_ctor_verdict(&text, &class_name, arg_index);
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
      let class_name = if binding.kind == togi_hir::ImportBindingKind::Namespace {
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
      let text = self.read_extern_dts_text(source)?;
      return dts_ctor_verdict(&text, &class_name, arg_index);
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
    let mut capture_ctx = ProvCtx::traced();
    capture_ctx.locals.insert("$capture".to_owned(), None);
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
      let Some(prov) = self.value_provenance(&capture_ctx, *left, 0).0 else {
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
  /// the caller's tracing substitution: a pipe
  /// inside a traced closure body resolves its left side through
  /// the seeded parameter substitutions, so `x |> _.register(…)`
  /// inside `(x) => …` called with a provenanced argument carries
  /// that argument's provenance at the capture. An unprovenanced
  /// owning pipe carries none and poisons no other capture.
  fn pipe_capture_provenance_for(
    &self,
    capture: ExprId,
    ctx: &ProvCtx<'_>,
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
    let mut capture_ctx = ctx.clone();
    capture_ctx.locals.insert("$capture".to_owned(), None);
    capture_ctx.type_subs.remove("$capture");
    self.value_provenance(&capture_ctx, left, 0).0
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

  /// The type recorded for `id` during this body's inference, in
  /// a traced fold; a foreign fold has no recorded types.
  fn recorded_type(&self, ctx: &ProvCtx<'_>, id: ExprId) -> Option<Type> {
    if ctx.resolve == ProvResolve::Traced {
      self.expr_types.get(&id).cloned()
    } else {
      None
    }
  }

  /// The dep provenance of an initializer/transfer source in this
  /// body: a member/path access appends to its root's provenance, a
  /// call on a provenance-tracked callee takes its declared return
  /// type's object provenance, a plain name takes its root's
  /// provenance, wrappers recurse, and conditionals only when
  /// every branch agrees. `None` carries no provenance.
  pub(super) fn init_provenance(&self, init: ExprId) -> Option<ExternProvenance> {
    self.value_provenance(&ProvCtx::traced(), init, 0).0
  }

  /// The provenance a name absent from the fold's `locals`
  /// resolves to: in a traced fold, this body's recorded binding
  /// provenance, a deciding local binding without provenance
  /// (no evidence is `None`, never a fall-through to the
  /// import), a module-level binding's syntactic provenance, or
  /// the import binding itself; in a foreign fold, the module
  /// binding or import only.
  fn resolve_name(&self, ctx: &ProvCtx<'_>, name: &str, depth: usize) -> Option<ExternProvenance> {
    match ctx.resolve {
      ProvResolve::Traced => self.name_provenance(name),
      ProvResolve::Foreign =>
        if self.module_let_binds(name) {
          self.module_binding_provenance_depth(name, depth + 1)
        } else {
          self.import_provenance(name)
        },
    }
  }

  /// The one provenance fold: expression `id` under `ctx` as
  /// `(provenance, type)`. Names present in `locals` resolve
  /// there (a present `None` shadows the fallback); a call
  /// traces its callee (`call_provenance`) and its
  /// closure-resolving return type (`call_return_type`); blocks
  /// must-agree over every exit (`block_exits`, nested returns
  /// collected) plus the tail. The type channel mirrors the
  /// traced type substitution: undecidable shapes keep the
  /// recorded type, and past depth 32 the recorded type stands
  /// outright. Pattern bindings in `if let`/`match` arms trace
  /// the type channel only, as both predecessor walks did for
  /// provenances.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the unified fold"
  )]
  fn value_provenance(
    &self,
    ctx: &ProvCtx<'_>,
    id: ExprId,
    depth: usize,
  ) -> (Option<ExternProvenance>, Option<Type>) {
    let key: ProvMemoKey = (
      ctx.body_key,
      id,
      ctx
        .locals
        .iter()
        .map(|(name, prov)| (name.clone(), prov.clone()))
        .collect(),
      ctx
        .type_subs
        .iter()
        .map(|(name, ty)| (name.clone(), ty.clone()))
        .collect(),
      ctx.resolve == ProvResolve::Foreign,
      depth,
    );
    if let Some(hit) = ctx.memo.borrow().get(&key) {
      return hit.clone();
    }
    let result = self.value_provenance_uncached(ctx, id, depth);
    ctx.memo.borrow_mut().insert(key, result.clone());
    result
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the unified fold"
  )]
  fn value_provenance_uncached(
    &self,
    ctx: &ProvCtx<'_>,
    id: ExprId,
    depth: usize,
  ) -> (Option<ExternProvenance>, Option<Type>) {
    let recorded = self.recorded_type(ctx, id);
    if depth > 64 {
      return (None, recorded);
    }
    let body = body_of(ctx, &self.body);
    let (prov, ty) = match body.exprs.get(id.index()).cloned() {
      Some(Expr::Name(name)) => {
        let prov = ctx.locals.get(&name).map_or_else(
          || {
            if ctx.resolve == ProvResolve::Traced && name == "$capture" {
              self.pipe_capture_provenance_for(id, ctx)
            } else {
              self.resolve_name(ctx, &name, depth)
            }
          },
          std::clone::Clone::clone,
        );
        let ty = ctx
          .type_subs
          .get(&name)
          .cloned()
          .or_else(|| recorded.clone());
        (prov, ty)
      },
      Some(Expr::Path(segments)) => {
        let prov = segments
          .first()
          .and_then(|root| match ctx.locals.get(root) {
            Some(Some(prov)) => Some(provenance_append_path(prov.clone(), &segments[1 ..])),
            Some(None) => None,
            None => {
              let base = if ctx.resolve == ProvResolve::Traced && root == "$capture" {
                self.pipe_capture_provenance_for(id, ctx)
              } else {
                self.resolve_name(ctx, root, depth)
              };
              base.map(|prov| provenance_append_path(prov, &segments[1 ..]))
            },
          });
        (prov, recorded.clone())
      },
      Some(Expr::Member { object, name }) => {
        let (base_prov, base_ty) = self.value_provenance(ctx, object, depth + 1);
        let prov = base_prov.map(|prov| provenance_append(prov, &name));
        let ty = base_ty.and_then(|base_ty| {
          self
            .type_for_selector(&base_ty, &[TaintSlot::Field(name.clone())])
            .or_else(|| recorded.clone())
        });
        (prov, ty)
      },
      Some(Expr::Index { object, .. }) => {
        // U4: an index step has no member name to append, but the
        // element of a dep array carries the array member's
        // provenance to the verdict consumers exactly as a `for`
        // element over the same iterable does (U1): the verdict
        // resolves the member chain against the element type the
        // array member denotes. The type channel keeps the index
        // selector (element type), as before.
        let (base_prov, base_ty) = self.value_provenance(ctx, object, depth + 1);
        let ty = base_ty.and_then(|base_ty| {
          self
            .type_for_selector(&base_ty, &[TaintSlot::Index])
            .or_else(|| recorded.clone())
        });
        (base_prov, ty)
      },
      Some(Expr::Await(arg)) => {
        // U4: awaiting unwraps one `Promise<…>` layer to the value
        // inside, which keeps the promise value's provenance. For
        // an `Inline` provenance the verdict consumers read member
        // chains at the top level of the inner type text, so a
        // `Promise<…>` result type is unwrapped textually here;
        // other provenances keep their chain (a verdict lookup
        // that cannot resolve them stays undecided, never wrong).
        // The type side keeps the recorded (already unwrapped)
        // type, not the promise's.
        let (prov, _) = self.value_provenance(ctx, arg, depth + 1);
        (prov.map(unwrap_promise_inner), recorded.clone())
      },
      Some(Expr::Propagate(arg)) => {
        // U4: `?` unwraps a `Result`/`Option` to the value inside,
        // which keeps the wrapped value's provenance. The type
        // side keeps the recorded (already unwrapped) type.
        let (prov, _) = self.value_provenance(ctx, arg, depth + 1);
        (prov, recorded.clone())
      },
      Some(Expr::Try(_)) => {
        // U4 documented None: `.try` wraps its value in a fresh
        // `Result<_, Unknown>`, so the result is not the dep
        // object. The verdict consumers (member-call/member-value
        // verdicts and traced substitution) read provenance as
        // "this value is that object", so inheriting the wrapped
        // value's provenance would verdict the wrapper as the
        // object. `None` is the sound direction.
        (None, recorded.clone())
      },
      Some(Expr::New { .. }) => {
        // U4 documented None: `new` builds a fresh instance of the
        // callee's class; the instance is not the constructor
        // object, so callee provenance would verdict instance
        // member calls against the constructor's own `.d.ts`
        // declarations. The `new` escape check itself is U5's, at
        // the construction site. `None` is the sound direction.
        (None, recorded.clone())
      },
      Some(Expr::Handle { expr, clauses }) => {
        // U4: with no `return` clause and no aborting `ctl` clause,
        // a handle evaluates to its expression's value, so the
        // provenance (and traced type) flows through. A `return`
        // clause transforms the value, so provenance drops to
        // `None`. A `ctl` clause can abort without calling `resume`
        // and yield its own body's value as the handle result, so
        // provenance and type must agree across `expr` and every
        // `ctl` clause body.
        if clauses
          .iter()
          .any(|clause| matches!(clause, togi_hir::HandlerClause::Return { .. }))
        {
          (None, recorded.clone())
        } else {
          let ctl_clauses: Vec<(&[togi_hir::Param], ExprId)> = clauses
            .iter()
            .filter_map(|clause| match clause {
              togi_hir::HandlerClause::Operation {
                name,
                params,
                body: clause_body,
              } if self.clause_is_ctl(name) => Some((params.as_slice(), *clause_body)),
              _ => None,
            })
            .collect();
          if ctl_clauses.is_empty() {
            let (prov, ty) = self.value_provenance(ctx, expr, depth + 1);
            (prov, ty.or_else(|| recorded.clone()))
          } else {
            let (expr_prov, expr_ty) = self.value_provenance(ctx, expr, depth + 1);
            let mut provs = vec![expr_prov];
            let mut tys = vec![expr_ty];
            for (params, clause_body) in ctl_clauses {
              let mut clause_ctx = ctx.clone();
              clause_ctx.locals.insert("resume".to_owned(), None);
              clause_ctx.type_subs.remove("resume");
              for param in params {
                clause_ctx.locals.insert(param.name.clone(), None);
                clause_ctx.type_subs.remove(&param.name);
                if let Some(pattern) = param.pattern {
                  for bound in pattern_names(body, pattern) {
                    clause_ctx.locals.insert(bound.clone(), None);
                    clause_ctx.type_subs.remove(&bound);
                  }
                }
              }
              let (c_prov, c_ty) = self.value_provenance(&clause_ctx, clause_body, depth + 1);
              provs.push(c_prov);
              tys.push(c_ty);
            }
            (
              agree_prov(provs),
              agree_type(tys).or_else(|| recorded.clone()),
            )
          }
        }
      },
      Some(Expr::Jsx { .. }) => {
        // U4 documented None: a JSX element is a fresh element
        // value built from the tag/attributes/children; it is not
        // any of them, so no attribute or child's provenance may
        // verdict member calls on the element. `None` is the
        // sound direction for every verdict consumer.
        (None, recorded.clone())
      },
      Some(Expr::Template { .. }) => {
        // U4 documented None: a template literal evaluates to a
        // string, not to any interpolated value, so an
        // interpolation's provenance must not verdict the string.
        // `None` is the sound direction for every verdict consumer.
        (None, recorded.clone())
      },
      Some(Expr::Spread(arg)) => {
        // U4: a spread value denotes the collection being spread
        // (its elements are spliced here); as a fold value it
        // carries that collection's provenance. Whole-array
        // must-agree over the surrounding literal separates the
        // spliced elements from clean siblings. (Spread call
        // *arguments* are U5's, at the call site.)
        let (prov, ty) = self.value_provenance(ctx, arg, depth + 1);
        (prov, ty.or_else(|| recorded.clone()))
      },
      Some(Expr::Record { fields }) => {
        // U4: the whole record carries a provenance only when
        // every field value (a spread field contributes its
        // argument's) agrees on the same one — must-agree, as at
        // branch merges. The type side keeps the recorded type.
        let candidates: Vec<Option<ExternProvenance>> = fields
          .iter()
          .map(|field| {
            let value = match field {
              togi_hir::RecordField::Field { value, .. } | togi_hir::RecordField::Spread(value) =>
                *value,
            };
            self.value_provenance(ctx, value, depth + 1).0
          })
          .collect();
        (agree_prov(candidates), recorded.clone())
      },
      Some(Expr::Array(elems) | Expr::Tuple(elems)) => {
        // U4: the whole array/tuple carries a provenance only when
        // every element agrees on the same one — must-agree, as at
        // branch merges. The type side keeps the recorded type.
        let candidates: Vec<Option<ExternProvenance>> = elems
          .iter()
          .map(|elem| self.value_provenance(ctx, *elem, depth + 1).0)
          .collect();
        (agree_prov(candidates), recorded.clone())
      },
      Some(Expr::Call { callee, args, .. }) => {
        let arg_provs = self.eval_call_args(ctx, &args, depth + 1);
        let prov = self.call_provenance(ctx, callee, &arg_provs, depth + 1);
        let ty = self
          .call_return_type(ctx, callee, &arg_provs, depth + 1)
          .or_else(|| recorded.clone());
        (prov, ty)
      },
      Some(Expr::Pipe { left, right }) => {
        let (left_prov, left_ty) = self.value_provenance(ctx, left, depth + 1);
        let left_arg = ArgProv {
          named: None,
          prov: left_prov,
          ty: left_ty,
          spread: false,
        };
        match body.exprs.get(right.index()).cloned() {
          Some(Expr::Closure {
            params,
            body: inner,
            ..
          }) => {
            let seeded = self.seed_params(ctx, &params, std::slice::from_ref(&left_arg));
            let (prov, ty) = self.value_provenance(&seeded, inner, depth + 1);
            (prov, ty.or_else(|| recorded.clone()))
          },
          Some(Expr::Call { callee, args, .. }) => {
            let mut arg_provs = vec![left_arg];
            arg_provs.extend(self.eval_call_args(ctx, &args, depth + 1));
            let prov = self.call_provenance(ctx, callee, &arg_provs, depth + 1);
            let ty = self
              .call_return_type(ctx, callee, &arg_provs, depth + 1)
              .or_else(|| recorded.clone());
            (prov, ty)
          },
          _ => {
            let prov = self.call_provenance(ctx, right, std::slice::from_ref(&left_arg), depth + 1);
            let ty = self
              .call_return_type(ctx, right, &[left_arg], depth + 1)
              .or_else(|| recorded.clone());
            (prov, ty)
          },
        }
      },
      Some(Expr::Closure {
        params,
        body: inner,
        ..
      }) => {
        let mut inner_ctx = ctx.clone();
        for param in &params {
          inner_ctx.locals.insert(param.name.clone(), None);
          inner_ctx.type_subs.remove(&param.name);
          if let Some(pattern) = param.pattern {
            for bound in pattern_names(body, pattern) {
              inner_ctx.locals.insert(bound.clone(), None);
              inner_ctx.type_subs.remove(&bound);
            }
          }
        }
        let (prov, body_ty) = self.value_provenance(&inner_ctx, inner, depth + 1);
        let ty = recorded.clone().and_then(|recorded_ty| {
          match self.resolve(&recorded_ty).data().clone() {
            TypeData::Function {
              params: fn_params,
              effects,
              ..
            } => body_ty.map_or_else(
              || Some(recorded_ty.clone()),
              |ret| Some(Type::function_with_effects(fn_params, ret, effects)),
            ),
            _ => Some(recorded_ty),
          }
        });
        (prov, ty)
      },
      Some(Expr::Unsafe(inner) | Expr::Return(Some(inner))) => {
        let (prov, ty) = self.value_provenance(ctx, inner, depth + 1);
        (prov, ty.or_else(|| recorded.clone()))
      },
      Some(Expr::Block { statements, tail }) => {
        let (mut exits, final_ctx) = self.block_exits(ctx, &statements, depth + 1);
        if let Some(tail) = tail {
          self.collect_expr_exits(&final_ctx, tail, depth + 1, &mut exits);
        }
        let mut pairs: Vec<(Option<ExternProvenance>, Option<Type>)> = exits
          .iter()
          .map(|(value, exit_ctx)| {
            value.as_ref().map_or((None, None), |value| {
              self.value_provenance(exit_ctx, *value, depth + 1)
            })
          })
          .collect();
        if let Some(tail) = tail {
          pairs.push(self.value_provenance(&final_ctx, tail, depth + 1));
        }
        let provs: Vec<Option<ExternProvenance>> =
          pairs.iter().map(|(prov, _)| prov.clone()).collect();
        let tys: Vec<Option<Type>> = pairs.into_iter().map(|(_, ty)| ty).collect();
        (
          agree_prov(provs),
          agree_type(tys).or_else(|| recorded.clone()),
        )
      },
      Some(Expr::If {
        condition,
        then_branch,
        else_branch: Some(else_branch),
      }) => {
        let then_ctx = match condition {
          IfCondition::Expr(_) => None,
          IfCondition::Let { pattern, value } =>
            Some(self.pattern_ctx(ctx, value, pattern, depth + 1)),
        };
        let (then_prov, then_ty) = then_ctx.as_ref().map_or_else(
          || self.value_provenance(ctx, then_branch, depth + 1),
          |then_ctx| {
            (
              self.value_provenance(ctx, then_branch, depth + 1).0,
              self.value_provenance(then_ctx, then_branch, depth + 1).1,
            )
          },
        );
        let (else_prov, else_ty) = self.value_provenance(ctx, else_branch, depth + 1);
        let prov = match (then_prov, else_prov) {
          (Some(then_prov), Some(else_prov)) if then_prov == else_prov => Some(then_prov),
          _ => None,
        };
        let ty = agree_type(vec![then_ty, else_ty]).or_else(|| recorded.clone());
        (prov, ty)
      },
      Some(Expr::Match { subject, arms }) => {
        let mut provs = Vec::new();
        let mut tys = Vec::new();
        for arm in &arms {
          provs.push(self.value_provenance(ctx, arm.body, depth + 1).0);
          let arm_ctx = self.pattern_ctx(ctx, subject, arm.pattern, depth + 1);
          tys.push(self.value_provenance(&arm_ctx, arm.body, depth + 1).1);
        }
        (
          agree_prov(provs),
          agree_type(tys).or_else(|| recorded.clone()),
        )
      },
      // Remaining kinds carry no whole-value provenance: literals
      // and computed values (`Binary`, `Unary`, `Range`) are fresh
      // values that are not any operand; an `If` without `else`
      // agrees its then-branch against the implicit unit (`None`);
      // `Return(None)`/`Break`/`Continue` carry no value. Every
      // verdict consumer reads `None` as "no evidence", the sound
      // direction for shapes with no identity to preserve. The
      // type side keeps the recorded type.
      _ => (None, recorded.clone()),
    };
    let ty = if depth > 32 { recorded } else { ty };
    (prov, ty)
  }

  /// The provenance at `selector` in `source` in this body under
  /// an empty traced substitution (the entry `pattern_provenances`
  /// in apply.rs decides pattern transfers through).
  pub(super) fn provenance_for_selector(
    &self,
    source: ExprId,
    selector: &[TaintSlot],
    depth: usize,
  ) -> Option<ExternProvenance> {
    self.value_for_selector(&ProvCtx::traced(), source, selector, depth)
  }

  /// The provenance at `selector` in `source` under `ctx`:
  /// record/array literals are followed (a spread counts for a
  /// wanted record field at its position), blocks must-agree
  /// over every exit plus the tail, anything else applies the
  /// selector to the source provenance.
  fn value_for_selector(
    &self,
    ctx: &ProvCtx<'_>,
    source: ExprId,
    selector: &[TaintSlot],
    depth: usize,
  ) -> Option<ExternProvenance> {
    if depth > 64 {
      return None;
    }
    if selector.is_empty() {
      return self.value_provenance(ctx, source, depth).0;
    }
    let body = body_of(ctx, &self.body);
    match body.exprs.get(source.index()).cloned() {
      Some(Expr::Unsafe(inner)) => self.value_for_selector(ctx, inner, selector, depth + 1),
      Some(Expr::Block { statements, tail }) => {
        let (mut exits, final_ctx) = self.block_exits(ctx, &statements, depth + 1);
        if let Some(tail) = tail {
          self.collect_expr_exits(&final_ctx, tail, depth + 1, &mut exits);
        }
        let mut candidates: Vec<Option<ExternProvenance>> = exits
          .iter()
          .map(|(value, exit_ctx)| {
            value.and_then(|value| self.value_for_selector(exit_ctx, value, selector, depth + 1))
          })
          .collect();
        if let Some(tail) = tail {
          candidates.push(self.value_for_selector(&final_ctx, tail, selector, depth + 1));
        }
        agree_prov(candidates)
      },
      Some(Expr::Return(Some(value))) => self.value_for_selector(ctx, value, selector, depth + 1),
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
          .and_then(|value| self.value_for_selector(ctx, value, &selector[1 ..], depth + 1))
      },
      Some(Expr::Array(elems) | Expr::Tuple(elems)) if matches!(&selector[0], TaintSlot::Index) => {
        let mut candidates = Vec::new();
        for elem in &elems {
          candidates.push(self.value_for_selector(ctx, *elem, &selector[1 ..], depth + 1));
        }
        agree_prov(candidates)
      },
      _ => {
        let prov = self.value_provenance(ctx, source, depth).0?;
        apply_selector(prov, selector)
      },
    }
  }

  /// Pattern-bound `(provenance, type)` facts of a transfer of
  /// `source` through `pattern` under `ctx`: the provenance
  /// channel follows the source value at each bound name's
  /// selectors (`value_for_selector`, alternatives must agree);
  /// the type channel selects from the source type.
  fn pattern_facts(
    &self,
    ctx: &ProvCtx<'_>,
    source: ExprId,
    pattern: PatternId,
    depth: usize,
  ) -> Vec<(String, Option<ExternProvenance>, Option<Type>)> {
    let body = body_of(ctx, &self.body);
    let (_, source_ty) = self.value_provenance(ctx, source, depth);
    pattern_bind_selectors(body, pattern, &|_, _| false)
      .into_iter()
      .map(|(name, selectors)| {
        let candidates: Vec<Option<ExternProvenance>> = selectors
          .iter()
          .map(|selector| self.value_for_selector(ctx, source, selector, depth))
          .collect();
        (
          name,
          agree_prov(candidates),
          self.selector_agree_type(source_ty.as_ref(), &selectors),
        )
      })
      .collect()
  }

  /// The substitution state of a branch binding `pattern` from
  /// `source`: provenance and type substitutions layered over
  /// `ctx`, with the bound names present (unshadowed).
  fn pattern_ctx<'x>(
    &self,
    ctx: &ProvCtx<'x>,
    source: ExprId,
    pattern: PatternId,
    depth: usize,
  ) -> ProvCtx<'x> {
    let mut branch = ctx.clone();
    for (name, prov, ty) in self.pattern_facts(ctx, source, pattern, depth) {
      branch.locals.insert(name.clone(), prov);
      match ty {
        Some(ty) => {
          branch.type_subs.insert(name, ty);
        },
        None => {
          branch.type_subs.remove(&name);
        },
      }
    }
    branch
  }

  /// The substitution state of a closure/`fn` body called with
  /// arguments `args`: `outer` with every parameter of `params`
  /// replaced by its caller's argument provenance and type by
  /// position/name (pattern bounds through their selectors; the
  /// synthetic `$paramN` carries the whole argument so the
  /// body's destructure replay re-derives the bound names).
  fn seed_params<'x>(
    &self,
    outer: &ProvCtx<'x>,
    params: &[togi_hir::Param],
    args: &[ArgProv],
  ) -> ProvCtx<'x> {
    let body = body_of(outer, &self.body);
    let mut ctx = outer.clone();
    for (index, param) in params.iter().enumerate() {
      let arg_prov = arg_prov_for(args, index, &param.name);
      let arg_ty = arg_ty_for(args, index, &param.name);
      ctx.locals.remove(&param.name);
      ctx.type_subs.remove(&param.name);
      if let Some(pattern) = param.pattern {
        ctx.locals.insert(param.name.clone(), arg_prov.clone());
        if let Some(ty) = &arg_ty {
          ctx.type_subs.insert(param.name.clone(), ty.clone());
        }
        for (bound, selectors) in pattern_bind_selectors(body, pattern, &|_, _| false) {
          ctx.locals.remove(&bound);
          ctx.type_subs.remove(&bound);
          ctx.locals.insert(
            bound.clone(),
            selector_agree_prov(arg_prov.as_ref(), &selectors),
          );
          if let Some(ty) = self.selector_agree_type(arg_ty.as_ref(), &selectors) {
            ctx.type_subs.insert(bound, ty);
          }
        }
      } else {
        ctx.locals.insert(param.name.clone(), arg_prov);
        if let Some(ty) = arg_ty {
          ctx.type_subs.insert(param.name.clone(), ty);
        }
      }
    }
    ctx
  }

  /// One statement of sequential transfer for a block fold:
  /// updates `ctx` in place. A binding whose value resolves to
  /// closure(s) leaves the substitutions (its identity is
  /// recovered by `resolve_closure_value` at call sites, not by
  /// a provenance value): leaving it out (rather than poisoning
  /// it with `None`) is what lets a block-local closure binding
  /// (`let h = (x) => x; h`) resolve at the tail. An extended
  /// assignment poisons the provenance and drops the type.
  fn apply_block_stmt(&self, ctx: &mut ProvCtx<'_>, statement: &Statement, depth: usize) {
    match statement {
      Statement::Let { pattern, init, .. } => {
        if self
          .resolve_closure_value(ctx, *init, depth, &mut BTreeSet::new())
          .is_some()
        {
          for name in pattern_names(body_of(ctx, &self.body), *pattern) {
            ctx.locals.remove(&name);
            ctx.type_subs.remove(&name);
          }
        } else {
          for (name, prov, ty) in self.pattern_facts(ctx, *init, *pattern, depth) {
            ctx.locals.insert(name.clone(), prov);
            match ty {
              Some(ty) => {
                ctx.type_subs.insert(name, ty);
              },
              None => {
                ctx.type_subs.remove(&name);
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
        if let Some(Expr::Name(name)) = body_of(ctx, &self.body).exprs.get(target.index()).cloned()
        {
          if operator.is_some() {
            ctx.locals.insert(name.clone(), None);
            ctx.type_subs.remove(&name);
          } else if self
            .resolve_closure_value(ctx, *value, depth, &mut BTreeSet::new())
            .is_some()
          {
            ctx.locals.remove(&name);
            ctx.type_subs.remove(&name);
          } else {
            let (prov, ty) = self.value_provenance(ctx, *value, depth);
            ctx.locals.insert(name.clone(), prov);
            match ty {
              Some(ty) => {
                ctx.type_subs.insert(name, ty);
              },
              None => {
                ctx.type_subs.remove(&name);
              },
            }
          }
        },
      Statement::LocalFn { name, .. } => {
        ctx.locals.remove(name);
        ctx.type_subs.remove(name);
      },
      _ => {},
    }
  }

  /// The exits of a block under `ctx`: every `return` reachable
  /// from its statements without crossing a closure boundary —
  /// direct returns at their statement points and returns
  /// nested in blocks, branches, matches and loops (`syn`
  /// semantics, chosen once) — each with the substitution state
  /// in effect at that point, plus the final state for what
  /// follows the block.
  fn block_exits<'x>(
    &self,
    ctx: &ProvCtx<'x>,
    statements: &[Statement],
    depth: usize,
  ) -> (Vec<(Option<ExprId>, ProvCtx<'x>)>, ProvCtx<'x>) {
    let mut current = ctx.clone();
    let mut exits = Vec::new();
    for statement in statements {
      self.collect_stmt_exits(&current, statement, depth + 1, &mut exits);
      self.apply_block_stmt(&mut current, statement, depth + 1);
    }
    (exits, current)
  }

  /// Collects the exits nested in one statement under `ctx`
  /// (before its own transfer applies).
  fn collect_stmt_exits<'x>(
    &self,
    ctx: &ProvCtx<'x>,
    statement: &Statement,
    depth: usize,
    exits: &mut Vec<(Option<ExprId>, ProvCtx<'x>)>,
  ) {
    if depth > 64 {
      return;
    }
    match statement {
      Statement::Let {
        init, else_block, ..
      } => {
        self.collect_expr_exits(ctx, *init, depth, exits);
        if let Some(else_id) = else_block {
          self.collect_expr_exits(ctx, *else_id, depth, exits);
        }
      },
      Statement::Assign { target, value, .. } => {
        self.collect_expr_exits(ctx, *target, depth, exits);
        self.collect_expr_exits(ctx, *value, depth, exits);
      },
      Statement::Expr(id) => self.collect_expr_exits(ctx, *id, depth, exits),
      Statement::Return(value) => exits.push((*value, ctx.clone())),
      Statement::For {
        pattern,
        iterable,
        body: loop_body,
      } => {
        match iterable {
          togi_hir::ForIterable::Expr(id) => {
            self.collect_expr_exits(ctx, *id, depth, exits);
          },
          togi_hir::ForIterable::Range { start, end, .. } => {
            self.collect_expr_exits(ctx, *start, depth, exits);
            self.collect_expr_exits(ctx, *end, depth, exits);
          },
        }
        let mut inner = ctx.clone();
        for name in pattern_names(body_of(ctx, &self.body), *pattern) {
          inner.locals.insert(name.clone(), None);
          inner.type_subs.remove(&name);
        }
        self.collect_expr_exits(&inner, *loop_body, depth + 1, exits);
      },
      Statement::While {
        condition,
        body: loop_body,
      } => {
        let mut inner = ctx.clone();
        match condition {
          IfCondition::Expr(id) => self.collect_expr_exits(ctx, *id, depth, exits),
          IfCondition::Let { pattern, value } => {
            self.collect_expr_exits(ctx, *value, depth, exits);
            inner = self.pattern_ctx(ctx, *value, *pattern, depth);
          },
        }
        self.collect_expr_exits(&inner, *loop_body, depth + 1, exits);
      },
      Statement::LocalFn { .. }
      | Statement::Break
      | Statement::Continue
      | Statement::Unsupported { .. } => {},
    }
  }

  /// Collects the exits nested in one expression under `ctx`:
  /// blocks replay their statements, branches/match arms carry
  /// their pattern state, a `return` expression is its own exit;
  /// closure bodies are their own (never collected here).
  fn collect_expr_exits<'x>(
    &self,
    ctx: &ProvCtx<'x>,
    id: ExprId,
    depth: usize,
    exits: &mut Vec<(Option<ExprId>, ProvCtx<'x>)>,
  ) {
    if depth > 64 {
      return;
    }
    let body = body_of(ctx, &self.body);
    match body.exprs.get(id.index()).cloned() {
      Some(Expr::Block { statements, tail }) => {
        let (nested, final_ctx) = self.block_exits(ctx, &statements, depth + 1);
        exits.extend(nested);
        if let Some(tail) = tail {
          self.collect_expr_exits(&final_ctx, tail, depth + 1, exits);
        }
      },
      Some(Expr::If {
        condition,
        then_branch,
        else_branch,
      }) => {
        let then_ctx = match condition {
          IfCondition::Expr(_) => ctx.clone(),
          IfCondition::Let { pattern, value } => self.pattern_ctx(ctx, value, pattern, depth + 1),
        };
        self.collect_expr_exits(&then_ctx, then_branch, depth + 1, exits);
        if let Some(else_id) = else_branch {
          self.collect_expr_exits(ctx, else_id, depth + 1, exits);
        }
      },
      Some(Expr::Match { subject, arms }) =>
        for arm in &arms {
          let arm_ctx = self.pattern_ctx(ctx, subject, arm.pattern, depth + 1);
          self.collect_expr_exits(&arm_ctx, arm.body, depth + 1, exits);
        },
      Some(Expr::Return(value)) => exits.push((value, ctx.clone())),
      Some(Expr::Unsafe(inner)) => self.collect_expr_exits(ctx, inner, depth + 1, exits),
      _ => {},
    }
  }

  /// The closure value(s) expression `expr` evaluates to under
  /// `ctx`, through closure literals, binding alias chains, block
  /// exits, branches and factory calls (a call whose callee
  /// resolves to closures whose bodies resolve to closures).
  /// `None` when any step is unknown or a binding is not wholly
  /// closure-valued; `visited` bounds alias cycles and the
  /// recursion depth is capped. A foreign fold also follows
  /// module-level `let` bindings whose writes live in other
  /// bodies; a traced fold does not (its call path decides
  /// module bindings separately).
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the resolution walk"
  )]
  fn resolve_closure_value(
    &self,
    ctx: &ProvCtx<'_>,
    expr: ExprId,
    depth: usize,
    visited: &mut BTreeSet<String>,
  ) -> Option<Vec<ResolvedClosure>> {
    if depth > 32 {
      return None;
    }
    let body = body_of(ctx, &self.body);
    match body.exprs.get(expr.index())?.clone() {
      Expr::Closure {
        params,
        body: inner,
        ..
      } => {
        let mut locals = ctx.locals.clone();
        let mut type_subs = ctx.type_subs.clone();
        for param in &params {
          locals.remove(&param.name);
          type_subs.remove(&param.name);
          if let Some(pattern) = param.pattern {
            for bound in pattern_names(body, pattern) {
              locals.remove(&bound);
              type_subs.remove(&bound);
            }
          }
        }
        Some(vec![ResolvedClosure {
          body: ctx.foreign.cloned(),
          params,
          inner,
          locals,
          type_subs,
          resolve: ctx.resolve,
          memo: ctx.memo.clone(),
          body_key: ctx.body_key,
        }])
      },
      Expr::Name(name) => {
        if ctx.locals.contains_key(&name) || ctx.type_subs.contains_key(&name) {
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
            let mut resolved = self.resolve_closure_value(ctx, *init, depth + 1, &mut branch)?;
            out.append(&mut resolved);
          }
          return Some(out);
        }
        if ctx.resolve == ProvResolve::Traced || !self.module_let_binds(&name) {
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
            let mut def_ctx = ProvCtx::foreign(&def_body);
            def_ctx.memo = ctx.memo.clone();
            let mut resolved =
              self.resolve_closure_value(&def_ctx, init, depth + 1, &mut branch)?;
            out.append(&mut resolved);
          }
        }
        seen.then_some(out)
      },
      Expr::Call { callee, args, .. } => {
        let arg_provs = self.eval_call_args(ctx, &args, depth + 1);
        self.resolve_call_result(ctx, callee, &arg_provs, depth + 1, visited)
      },
      Expr::Pipe { left, right } => {
        let (left_prov, left_ty) = self.value_provenance(ctx, left, depth + 1);
        let left_arg = ArgProv {
          named: None,
          prov: left_prov,
          ty: left_ty,
          spread: false,
        };
        match body.exprs.get(right.index()).cloned() {
          Some(Expr::Call { callee, args, .. }) => {
            let mut arg_provs = vec![left_arg];
            arg_provs.extend(self.eval_call_args(ctx, &args, depth + 1));
            self.resolve_call_result(ctx, callee, &arg_provs, depth + 1, visited)
          },
          _ => self.resolve_call_result(ctx, right, &[left_arg], depth + 1, visited),
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch: Some(else_branch),
      } => {
        let then_ctx = match condition {
          IfCondition::Expr(_) => ctx.clone(),
          IfCondition::Let { pattern, value } => self.pattern_ctx(ctx, value, pattern, depth + 1),
        };
        let mut out = Vec::new();
        for (branch_ctx, branch) in [(&then_ctx, then_branch), (ctx, else_branch)] {
          let mut fresh = visited.clone();
          let mut resolved =
            self.resolve_closure_value(branch_ctx, branch, depth + 1, &mut fresh)?;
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
          let arm_ctx = self.pattern_ctx(ctx, subject, arm.pattern, depth + 1);
          let mut fresh = visited.clone();
          let mut resolved =
            self.resolve_closure_value(&arm_ctx, arm.body, depth + 1, &mut fresh)?;
          out.append(&mut resolved);
        }
        Some(out)
      },
      Expr::Block { statements, tail } => {
        let (mut exits, final_ctx) = self.block_exits(ctx, &statements, depth + 1);
        if let Some(tail) = tail {
          self.collect_expr_exits(&final_ctx, tail, depth + 1, &mut exits);
        }
        if exits.is_empty() && tail.is_none() {
          return None;
        }
        let mut out = Vec::new();
        for (value, exit_ctx) in &exits {
          let value = (*value)?;
          let mut branch = visited.clone();
          let mut resolved = self.resolve_closure_value(exit_ctx, value, depth + 1, &mut branch)?;
          out.append(&mut resolved);
        }
        if let Some(tail) = tail {
          let mut resolved = self.resolve_closure_value(&final_ctx, tail, depth + 1, visited)?;
          out.append(&mut resolved);
        }
        Some(out)
      },
      Expr::Unsafe(inner) => self.resolve_closure_value(ctx, inner, depth + 1, visited),
      Expr::Return(Some(value)) => self.resolve_closure_value(ctx, value, depth + 1, visited),
      _ => None,
    }
  }

  /// The closure value(s) of calling the closures `callee`
  /// resolves to under `ctx` with `args` (already evaluated
  /// there): each factory body's value resolved under its
  /// seeded substitutions, so a callback captured by a returned
  /// closure keeps the outer call site's argument state at any
  /// factory depth.
  fn resolve_call_result(
    &self,
    ctx: &ProvCtx<'_>,
    callee: ExprId,
    args: &[ArgProv],
    depth: usize,
    visited: &mut BTreeSet<String>,
  ) -> Option<Vec<ResolvedClosure>> {
    let factories = self.resolve_closure_value(ctx, callee, depth + 1, visited)?;
    let mut out = Vec::new();
    for factory in &factories {
      let seeded = self.seed_params(&factory.ctx(), &factory.params, args);
      let mut fresh = visited.clone();
      let mut resolved =
        self.resolve_closure_value(&seeded, factory.inner, depth + 1, &mut fresh)?;
      out.append(&mut resolved);
    }
    Some(out)
  }

  /// The evaluated provenances of one spread argument's source
  /// under `ctx` (U5 (b)): an array/tuple literal source expands
  /// to one entry per element (each element's own provenance and
  /// type, so positional mapping is exact); any other source
  /// stays a single flagged entry carrying the collection's
  /// whole provenance (must-agree over its elements, so the
  /// element at the spread's own slot soundly carries it) and no
  /// type (the collection type is not an element type). An
  /// unknown source carries neither, as before.
  fn spread_arg_provs(&self, ctx: &ProvCtx<'_>, source: ExprId, depth: usize) -> Vec<ArgProv> {
    if depth > 64 {
      return vec![ArgProv {
        named: None,
        prov: None,
        ty: None,
        spread: true,
      }];
    }
    let body = body_of(ctx, &self.body);
    match body.exprs.get(source.index()).cloned() {
      Some(Expr::Array(elems) | Expr::Tuple(elems)) => {
        let mut out = Vec::new();
        for elem in &elems {
          if let Some(Expr::Spread(inner)) = body.exprs.get(elem.index()).cloned() {
            out.extend(self.spread_arg_provs(ctx, inner, depth + 1));
          } else {
            let (prov, ty) = self.value_provenance(ctx, *elem, depth + 1);
            out.push(ArgProv {
              named: None,
              prov,
              ty,
              spread: false,
            });
          }
        }
        out
      },
      _ => vec![ArgProv {
        named: None,
        prov: self.value_provenance(ctx, source, depth + 1).0,
        ty: None,
        spread: true,
      }],
    }
  }

  /// The evaluated provenances and types of one call's `args`
  /// under `ctx`; a spread argument expands or carries its whole
  /// provenance as in [`Self::spread_arg_provs`].
  fn eval_call_args(&self, ctx: &ProvCtx<'_>, args: &[CallArg], depth: usize) -> Vec<ArgProv> {
    let mut out = Vec::new();
    for arg in args {
      match arg {
        CallArg::Positional(id) | CallArg::Named { value: id, .. } => {
          let named = match arg {
            CallArg::Named { key, .. } => Some(key.clone()),
            _ => None,
          };
          let (prov, ty) = self.value_provenance(ctx, *id, depth);
          out.push(ArgProv {
            named,
            prov,
            ty,
            spread: false,
          });
        },
        CallArg::Spread(id) => out.extend(self.spread_arg_provs(ctx, *id, depth)),
      }
    }
    out
  }

  /// The traced call provenance of resolved `closures` called
  /// with `args`: `Traced` when they all agree (an undecidable
  /// body leaves the call untraced).
  fn trace_closures(
    &self,
    closures: &[ResolvedClosure],
    args: &[ArgProv],
    depth: usize,
  ) -> TracedCall {
    let mut result: Option<ExternProvenance> = None;
    for (index, closure) in closures.iter().enumerate() {
      let seeded = self.seed_params(&closure.ctx(), &closure.params, args);
      let Some(prov) = self.value_provenance(&seeded, closure.inner, depth + 1).0 else {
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

  /// The return-position type of calling the closures `callee`
  /// resolves to under `ctx` with `args` (already evaluated
  /// there): each closure body's type under its seeded
  /// substitutions, only when every resolved closure agrees.
  /// `None` when the callee does not resolve to closures.
  fn call_return_type(
    &self,
    ctx: &ProvCtx<'_>,
    callee: ExprId,
    args: &[ArgProv],
    depth: usize,
  ) -> Option<Type> {
    if depth > 32 {
      return None;
    }
    let closures = self.resolve_closure_value(ctx, callee, depth + 1, &mut BTreeSet::new())?;
    let candidates: Vec<Option<Type>> = closures
      .iter()
      .map(|closure| {
        let seeded = self.seed_params(&closure.ctx(), &closure.params, args);
        self.value_provenance(&seeded, closure.inner, depth + 1).1
      })
      .collect();
    agree_type(candidates)
  }

  /// The provenance of calling the value at `callee` under
  /// `ctx` with arguments `args` (already evaluated there): a
  /// closure callee traces its body seeded by `args`; a plain
  /// name traces a local closure binding's bodies, a same-module
  /// `fn`'s returns, or a module-level closure binding's bodies;
  /// anything else resolves its closures or keeps the declared
  /// return-type provenance of the callee's own provenance. A
  /// traced fold that decides nothing delegates once to the
  /// foreign fold over the same body, which resolves bindings
  /// the traced fold cannot (a local factory result whose
  /// factory is a module-level closure, and kin); only a
  /// positive provenance is taken from the delegation.
  fn call_provenance(
    &self,
    ctx: &ProvCtx<'_>,
    callee: ExprId,
    args: &[ArgProv],
    depth: usize,
  ) -> Option<ExternProvenance> {
    let body = body_of(ctx, &self.body);
    match body.exprs.get(callee.index()).cloned() {
      Some(Expr::Closure {
        params,
        body: inner,
        ..
      }) => {
        let seeded = self.seed_params(ctx, &params, args);
        self.value_provenance(&seeded, inner, depth + 1).0
      },
      Some(Expr::Name(name)) => {
        if !ctx.locals.contains_key(&name) {
          if let TracedCall::Traced(traced) = self.local_closure_call(ctx, &name, args, depth) {
            return traced;
          }
          if !self.module_let_binds(&name)
            && (ctx.resolve == ProvResolve::Foreign || !self.name_locally_live(&name))
            && let Some(item) = self.module_fn_item(&name)
          {
            return self.fn_return_provenance(item, args, depth, &ctx.memo);
          }
          if self.module_let_binds(&name)
            && let TracedCall::Traced(traced) = self.module_closure_call(ctx, &name, args, depth)
          {
            return traced;
          }
        }
        if ctx.resolve == ProvResolve::Traced && depth <= 32 {
          let mut foreign_ctx = ctx.clone();
          foreign_ctx.resolve = ProvResolve::Foreign;
          if let Some(prov) = self.call_provenance(&foreign_ctx, callee, args, depth + 1) {
            return Some(prov);
          }
        }
        let callee_prov = self.value_provenance(ctx, callee, depth + 1).0?;
        self.call_result_provenance(&callee_prov)
      },
      _ => {
        if let Some(closures) =
          self.resolve_closure_value(ctx, callee, depth + 1, &mut BTreeSet::new())
          && let TracedCall::Traced(traced) = self.trace_closures(&closures, args, depth + 1)
        {
          return traced;
        }
        if ctx.resolve == ProvResolve::Traced && depth <= 32 {
          let mut foreign_ctx = ctx.clone();
          foreign_ctx.resolve = ProvResolve::Foreign;
          if let Some(prov) = self.call_provenance(&foreign_ctx, callee, args, depth + 1) {
            return Some(prov);
          }
        }
        let callee_prov = self.value_provenance(ctx, callee, depth + 1).0?;
        self.call_result_provenance(&callee_prov)
      },
    }
  }

  /// The traced call provenance of the local binding `name`
  /// under `ctx` when every write to it in the folded body
  /// resolves to closure value(s) (directly, through alias
  /// chains, or as a factory call result): their bodies'
  /// provenances, only when they all agree. `Untraced` means
  /// the binding is no closure binding here.
  fn local_closure_call(
    &self,
    ctx: &ProvCtx<'_>,
    name: &str,
    args: &[ArgProv],
    depth: usize,
  ) -> TracedCall {
    if ctx.locals.contains_key(name) {
      return TracedCall::Untraced;
    }
    let inits = closure_binding_inits(body_of(ctx, &self.body), name);
    if inits.is_empty() {
      return TracedCall::Untraced;
    }
    let mut closures: Vec<ResolvedClosure> = Vec::new();
    for init in &inits {
      let mut visited: BTreeSet<String> = BTreeSet::new();
      visited.insert(name.to_owned());
      let Some(mut resolved) = self.resolve_closure_value(ctx, *init, depth + 1, &mut visited)
      else {
        return TracedCall::Untraced;
      };
      closures.append(&mut resolved);
    }
    self.trace_closures(&closures, args, depth + 1)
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
    let empty = ProvCtx::traced();
    let mut arg_provs: Vec<ArgProv> = Vec::new();
    for arg in args {
      if arg.spread {
        arg_provs.extend(self.spread_arg_provs(&empty, arg.expr, 0));
      } else {
        let (prov, ty) = self.value_provenance(&empty, arg.expr, 0);
        arg_provs.push(ArgProv {
          named: arg.named.clone(),
          prov,
          ty,
          spread: false,
        });
      }
    }
    let Some(closures) = self.resolve_closure_value(&empty, callee, 0, &mut BTreeSet::new()) else {
      return;
    };
    for closure in &closures {
      let seeded = self.seed_params(&closure.ctx(), &closure.params, &arg_provs);
      self.scan_traced_body_expr(closure.inner, &seeded, 0);
    }
  }

  /// The type a scanned expression carries under a traced
  /// call's substitution (`shadowed`/`subs`/`type_subs` map onto
  /// the fold context's `locals`/`type_subs`): the type half of
  /// the one fold (`value_provenance`), whose recorded-type
  /// fallback and depth-32 cutoff are its own.
  #[allow(clippy::too_many_arguments, reason = "one tracing context")]
  pub(super) fn substituted_type_of(
    &self,
    expr: ExprId,
    depth: usize,
    shadowed: &BTreeSet<String>,
    subs: &BTreeMap<String, Option<ExternProvenance>>,
    type_subs: &TypeSubs,
  ) -> Option<Type> {
    let mut ctx = ProvCtx::traced();
    ctx.locals = subs.clone();
    for name in shadowed {
      ctx.locals.entry(name.clone()).or_insert(None);
    }
    ctx.type_subs = type_subs.clone();
    self.value_provenance(&ctx, expr, depth).1
  }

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
  /// argument's type is read under the fold substitution: a
  /// forwarded parameter carries its caller's argument type (and
  /// effect row), never its definition-time fresh variable.
  fn scanned_escape_check(
    &mut self,
    arg: ExprId,
    ctx: &ProvCtx<'_>,
    depth: usize,
    promise_ok: Option<bool>,
  ) {
    let Some(arg_ty) = self.value_provenance(ctx, arg, depth).1 else {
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

  /// Whether an operation clause named `op_name` resolves to a
  /// `ctl` operation in this module's scope.
  fn clause_is_ctl(&self, op_name: &str) -> bool {
    self
      .effects_for_operation(op_name)
      .first()
      .is_some_and(|(decl, _, _)| {
        decl
          .operations
          .iter()
          .any(|op| op.name == op_name && op.ctl)
      })
  }

  /// The `Promise` verdict for one parameter of a scanned `new`
  /// callee carrying `prov`: tries the function/member verdict
  /// first and falls back to `class <name> { constructor(…) }`
  /// when `prov` names a top-level class object.
  fn scanned_ctor_verdict(&self, prov: &ExternProvenance, arg_index: usize) -> Option<bool> {
    if let Some(verdict) = self.scanned_param_verdict(prov, &[], None, arg_index) {
      return Some(verdict);
    }
    let ExternProvenance::Object {
      source,
      object_name,
      chain,
    } = prov
    else {
      return None;
    };
    if !chain.is_empty() {
      return None;
    }
    let text = self.read_extern_dts_text(source)?;
    dts_ctor_verdict(&text, object_name, arg_index)
  }

  /// The escape checks of one scanned `new callee(args)` inside a
  /// traced closure body: mirrors `infer_new` under the fold
  /// substitution, excluding native `Map`/`Set` globals.
  fn scan_new_escapes(&mut self, callee: ExprId, args: &[ExprId], ctx: &ProvCtx<'_>, depth: usize) {
    let prov = self.value_provenance(ctx, callee, depth).0;
    let is_global_collection = matches!(
      self.body.exprs.get(callee.index()),
      Some(Expr::Name(name)) if name == "Map" || name == "Set"
    ) && prov.is_none();
    if is_global_collection {
      return;
    }
    if prov.is_none() && !self.callee_is_genuine_extern(callee) {
      return;
    }
    let mut positional = 0_usize;
    let mut after_unknown_spread = false;
    for arg in args {
      if let Some(Expr::Spread(inner)) = self.body.exprs.get(arg.index()).cloned() {
        match self.body.exprs.get(inner.index()).cloned() {
          Some(Expr::Array(elems) | Expr::Tuple(elems))
            if elems
              .iter()
              .all(|elem| !matches!(self.body.exprs.get(elem.index()), Some(Expr::Spread(_)))) =>
            for elem in elems {
              let verdict = if after_unknown_spread {
                None
              } else {
                prov
                  .as_ref()
                  .and_then(|prov| self.scanned_ctor_verdict(prov, positional))
              };
              self.scanned_escape_check(elem, ctx, depth, verdict);
              positional += 1;
            },
          _ => {
            self.scanned_escape_check(*arg, ctx, depth, None);
            after_unknown_spread = true;
          },
        }
      } else {
        let verdict = if after_unknown_spread {
          None
        } else {
          prov
            .as_ref()
            .and_then(|prov| self.scanned_ctor_verdict(prov, positional))
        };
        self.scanned_escape_check(*arg, ctx, depth, verdict);
        positional += 1;
      }
    }
  }

  /// The escape checks of one scanned call: `callee` with
  /// arguments `args` (plus a piped `prepend` value as argument
  /// 0 when present), its receiver/callee provenance resolved
  /// under the fold substitution.
  fn scan_call_escapes(
    &mut self,
    callee: ExprId,
    args: &[(ExprId, Option<String>, bool)],
    prepend: Option<ExprId>,
    ctx: &ProvCtx<'_>,
    depth: usize,
  ) {
    let mut checks: Vec<(ExprId, Option<String>, Option<usize>)> = Vec::new();
    let mut positional = 0_usize;
    let mut after_unknown_spread = false;
    if let Some(prepend) = prepend {
      checks.push((prepend, None, Some(0)));
      positional = 1;
    }
    for (expr, named, spread) in args {
      if *spread {
        match self.body.exprs.get(expr.index()).cloned() {
          Some(Expr::Array(elems) | Expr::Tuple(elems))
            if elems
              .iter()
              .all(|elem| !matches!(self.body.exprs.get(elem.index()), Some(Expr::Spread(_)))) =>
            for elem in elems {
              let idx = (!after_unknown_spread).then_some(positional);
              checks.push((elem, None, idx));
              positional += 1;
            },
          _ => {
            checks.push((*expr, None, None));
            after_unknown_spread = true;
          },
        }
      } else if named.is_some() {
        checks.push((*expr, named.clone(), Some(positional)));
      } else {
        let idx = (!after_unknown_spread).then_some(positional);
        checks.push((*expr, None, idx));
        positional += 1;
      }
    }
    let Some((base, chain)) = member_chain_base(&self.body, callee) else {
      return;
    };
    let (prov, rest): (Option<ExternProvenance>, Vec<String>) = if chain.is_empty() {
      (self.value_provenance(ctx, callee, depth).0, Vec::new())
    } else {
      (self.value_provenance(ctx, base, depth).0, chain)
    };
    let Some(prov) = prov else {
      return;
    };
    for (arg, named, index) in &checks {
      let verdict =
        index.and_then(|idx| self.scanned_param_verdict(&prov, &rest, named.as_deref(), idx));
      self.scanned_escape_check(*arg, ctx, depth, verdict);
    }
  }

  /// Scans the closures `callee` resolves to under `ctx`,
  /// called with `args`, for nested escapes.
  fn scan_nested_traced_call(
    &mut self,
    callee: ExprId,
    args: &[ArgProv],
    ctx: &ProvCtx<'_>,
    depth: usize,
  ) {
    let Some(closures) = self.resolve_closure_value(ctx, callee, depth + 1, &mut BTreeSet::new())
    else {
      return;
    };
    for closure in &closures {
      let seeded = self.seed_params(&closure.ctx(), &closure.params, args);
      self.scan_traced_body_expr(closure.inner, &seeded, depth + 1);
    }
  }

  /// One scanned statement of a traced body (see
  /// `scan_traced_call_escapes`): walks its expressions under the
  /// substitution in effect at the statement.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per statement kind in the tracing walk"
  )]
  fn scan_traced_body_stmt(&mut self, statement: &Statement, ctx: &ProvCtx<'_>, depth: usize) {
    match statement {
      Statement::Let {
        init, else_block, ..
      } => {
        self.scan_traced_body_expr(*init, ctx, depth);
        if let Some(else_id) = else_block {
          self.scan_traced_body_expr(*else_id, ctx, depth);
        }
      },
      Statement::Assign {
        target,
        operator,
        value,
      } => {
        self.scan_traced_body_expr(*target, ctx, depth);
        self.scan_traced_body_expr(*value, ctx, depth);
        if operator.is_none()
          && let Some((base, chain)) = member_chain_base(&self.body, *target)
          && !chain.is_empty()
          && let Some(prov) = self.value_provenance(ctx, base, depth).0
        {
          let verdict = self.provenance_member_verdict(&prov, &chain);
          self.scanned_escape_check(*value, ctx, depth, verdict);
        }
      },
      Statement::Expr(id) | Statement::Return(Some(id)) => {
        self.scan_traced_body_expr(*id, ctx, depth);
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
            self.scan_traced_body_expr(*id, ctx, depth);
          },
          togi_hir::ForIterable::Range { start, end, .. } => {
            self.scan_traced_body_expr(*start, ctx, depth);
            self.scan_traced_body_expr(*end, ctx, depth);
          },
        }
        let mut inner = ctx.clone();
        for name in pattern_names(&self.body, *pattern) {
          inner.locals.insert(name.clone(), None);
          inner.type_subs.remove(&name);
        }
        self.scan_traced_body_expr(*loop_body, &inner, depth + 1);
      },
      Statement::While {
        condition,
        body: loop_body,
      } => {
        let mut inner = ctx.clone();
        match condition {
          IfCondition::Expr(id) => {
            self.scan_traced_body_expr(*id, ctx, depth);
          },
          IfCondition::Let { pattern, value } => {
            self.scan_traced_body_expr(*value, ctx, depth);
            inner = self.pattern_ctx(ctx, *value, *pattern, depth);
          },
        }
        self.scan_traced_body_expr(*loop_body, &inner, depth + 1);
      },
    }
  }

  /// Scans one expression of a traced body for escapes decided
  /// by the seeded substitution: member calls and assignments,
  /// pipe captures, and nested traced calls, with block-local
  /// transfers replayed statement by statement. A closure
  /// literal's body is scanned only through a traced call.
  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the tracing walk"
  )]
  fn scan_traced_body_expr(&mut self, id: ExprId, ctx: &ProvCtx<'_>, depth: usize) {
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
        self.scan_call_escapes(callee, &scanned_args, None, ctx, depth);
        let arg_provs = self.eval_call_args(ctx, &args, depth + 1);
        self.scan_nested_traced_call(callee, &arg_provs, ctx, depth);
        if !matches!(
          self.body.exprs.get(callee.index()),
          Some(Expr::Closure { .. })
        ) {
          self.scan_traced_body_expr(callee, ctx, depth + 1);
        }
        for arg in &args {
          let arg_id = match arg {
            CallArg::Positional(arg_id)
            | CallArg::Named { value: arg_id, .. }
            | CallArg::Spread(arg_id) => *arg_id,
          };
          self.scan_traced_body_expr(arg_id, ctx, depth + 1);
        }
      },
      Expr::Pipe { left, right } => {
        let (left_prov, left_ty) = self.value_provenance(ctx, left, depth);
        let left_arg = ArgProv {
          named: None,
          prov: left_prov,
          ty: left_ty,
          spread: false,
        };
        self.scan_traced_body_expr(left, ctx, depth + 1);
        match self.body.exprs.get(right.index()).cloned() {
          Some(Expr::Closure { params, body, .. }) => {
            let seeded = self.seed_params(ctx, &params, std::slice::from_ref(&left_arg));
            self.scan_traced_body_expr(body, &seeded, depth + 1);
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
            self.scan_call_escapes(callee, &scanned_args, Some(left), ctx, depth);
            let mut arg_provs = vec![left_arg];
            arg_provs.extend(self.eval_call_args(ctx, &args, depth + 1));
            self.scan_nested_traced_call(callee, &arg_provs, ctx, depth);
            if !matches!(
              self.body.exprs.get(callee.index()),
              Some(Expr::Closure { .. })
            ) {
              self.scan_traced_body_expr(callee, ctx, depth + 1);
            }
            for arg in &args {
              let arg_id = match arg {
                CallArg::Positional(arg_id)
                | CallArg::Named { value: arg_id, .. }
                | CallArg::Spread(arg_id) => *arg_id,
              };
              self.scan_traced_body_expr(arg_id, ctx, depth + 1);
            }
          },
          _ => {
            self.scan_call_escapes(right, &[], Some(left), ctx, depth);
            self.scan_nested_traced_call(right, &[left_arg], ctx, depth);
            if !matches!(
              self.body.exprs.get(right.index()),
              Some(Expr::Closure { .. })
            ) {
              self.scan_traced_body_expr(right, ctx, depth + 1);
            }
          },
        }
      },
      Expr::Block { statements, tail } => {
        let mut current = ctx.clone();
        for statement in &statements {
          self.scan_traced_body_stmt(statement, &current, depth + 1);
          self.apply_block_stmt(&mut current, statement, depth + 1);
        }
        if let Some(tail) = tail {
          self.scan_traced_body_expr(tail, &current, depth + 1);
        }
      },
      Expr::New { callee, args } => {
        self.scan_new_escapes(callee, &args, ctx, depth);
        self.scan_traced_body_expr(callee, ctx, depth + 1);
        for arg in &args {
          self.scan_traced_body_expr(*arg, ctx, depth + 1);
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let then_ctx = match condition {
          IfCondition::Expr(cond) => {
            self.scan_traced_body_expr(cond, ctx, depth + 1);
            ctx.clone()
          },
          IfCondition::Let { pattern, value } => {
            self.scan_traced_body_expr(value, ctx, depth + 1);
            self.pattern_ctx(ctx, value, pattern, depth)
          },
        };
        self.scan_traced_body_expr(then_branch, &then_ctx, depth + 1);
        if let Some(else_id) = else_branch {
          self.scan_traced_body_expr(else_id, ctx, depth + 1);
        }
      },
      Expr::Match { subject, arms } => {
        self.scan_traced_body_expr(subject, ctx, depth + 1);
        for arm in &arms {
          let arm_ctx = self.pattern_ctx(ctx, subject, arm.pattern, depth);
          if let Some(guard) = arm.guard {
            self.scan_traced_body_expr(guard, &arm_ctx, depth + 1);
          }
          self.scan_traced_body_expr(arm.body, &arm_ctx, depth + 1);
        }
      },
      Expr::Closure { .. } => {},
      _ => {
        let children = expr_children(&self.body, &expr);
        for child in children {
          self.scan_traced_body_expr(child, ctx, depth + 1);
        }
      },
    }
  }

  /// The traced call provenance of the module-level `let` binding
  /// `name` when every write to it module-wide resolves to closure
  /// value(s), evaluated in their defining bodies under the
  /// foreign fold. `Untraced` means no closure binding decides it.
  fn module_closure_call(
    &self,
    caller: &ProvCtx<'_>,
    name: &str,
    args: &[ArgProv],
    depth: usize,
  ) -> TracedCall {
    // Shared module-wide through the salsa query when the argument
    // types carry no checker-local inference variables (a var's
    // identity is per-checker; var-free types are module-global
    // shapes, and the traced provenance depends only on them, the
    // argument provenances and the exact depth): one computation
    // per (name, args, depth) for the whole module instead of a
    // re-trace per checked body and per provenance/type pass.
    let var_free = args
      .iter()
      .all(|arg| arg.ty.as_ref().is_none_or(|ty| !type_contains_var(ty)));
    if var_free {
      return super::queries::module_closure_prov_q(
        self.db,
        self.package,
        self.file,
        name.to_owned(),
        args.to_vec(),
        u32::try_from(depth).unwrap_or(u32::MAX),
      )
      .map_or(TracedCall::Untraced, TracedCall::Traced);
    }
    self.module_closure_call_compute(name, args, depth, &caller.memo)
  }

  pub(super) fn module_closure_call_compute(
    &self,
    name: &str,
    args: &[ArgProv],
    depth: usize,
    memo: &ProvMemo,
  ) -> TracedCall {
    let mut closures: Vec<ResolvedClosure> = Vec::new();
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
        let mut ctx = ProvCtx::foreign(&body);
        ctx.memo = memo.clone();
        let Some(mut resolved) = self.resolve_closure_value(&ctx, init, depth + 1, &mut visited)
        else {
          return TracedCall::Untraced;
        };
        closures.append(&mut resolved);
      }
    }
    if !seen {
      return TracedCall::Untraced;
    }
    self.trace_closures(&closures, args, depth + 1)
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
    // Memoized module-wide by remaining depth budget through the
    // salsa query (provenance is monotone in budget), shared by
    // every checked body instead of recomputed per body checker.
    super::queries::module_binding_provenance_q(
      self.db,
      self.package,
      self.file,
      name.to_owned(),
      u32::try_from(16 - depth).unwrap_or(0),
    )
  }

  pub(super) fn compute_module_binding_provenance(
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
      let mut ctx = ProvCtx::foreign(&body);
      let mut bound: BTreeSet<String> = BTreeSet::new();
      for param in &body.params {
        ctx.locals.insert(param.name.clone(), None);
        bound.insert(param.name.clone());
        if let Some(pattern) = param.pattern {
          for bound_name in pattern_names(&body, pattern) {
            ctx.locals.insert(bound_name.clone(), None);
            bound.insert(bound_name);
          }
        }
      }
      self.collect_writes_stmts(
        &mut ctx,
        &mut bound,
        &body.statements,
        name,
        module_top,
        depth,
        &mut writes,
        0,
      );
      if let Some(tail) = body.tail {
        self.collect_writes_expr(&mut ctx, &mut bound, tail, name, depth, &mut writes, 0);
      }
    }
    if !writes.is_empty() && writes.iter().all(|write| write == &writes[0]) {
      writes[0].clone()
    } else {
      None
    }
  }

  /// Sequential statement walk gathering every write to
  /// `target` in a scanned foreign body under its sequential
  /// `ctx.locals` (a `let` at a module top level is a write;
  /// assignments to a name its body already bound are local
  /// transfers, not module writes). Branch-local end states
  /// merge back may-style (`merge_locals_back`).
  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one walk over a scanned body, one arm per statement kind"
  )]
  fn collect_writes_stmts(
    &self,
    ctx: &mut ProvCtx<'_>,
    bound: &mut BTreeSet<String>,
    statements: &[Statement],
    target: &str,
    module_top: bool,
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
          self.collect_writes_expr(ctx, bound, *init, target, depth, writes, expr_depth);
          let facts = self.pattern_facts(ctx, *init, *pattern, depth);
          let bound_names = pattern_names(body_of(ctx, &self.body), *pattern);
          if module_top && bound_names.iter().any(|bound_name| bound_name == target) {
            writes.push(
              facts
                .iter()
                .find(|(bound_name, _, _)| bound_name == target)
                .and_then(|(_, prov, _)| prov.clone()),
            );
          }
          for (bound_name, prov, _) in facts {
            ctx.locals.insert(bound_name.clone(), prov);
            if !module_top {
              bound.insert(bound_name);
            }
          }
          if let Some(else_id) = else_block {
            self.collect_writes_expr(ctx, bound, *else_id, target, depth, writes, expr_depth);
          }
        },
        Statement::Assign {
          target: assign_target,
          operator,
          value,
        } => {
          self.collect_writes_expr(ctx, bound, *value, target, depth, writes, expr_depth);
          self.collect_writes_expr(
            ctx,
            bound,
            *assign_target,
            target,
            depth,
            writes,
            expr_depth,
          );
          let prov = if operator.is_some() {
            None
          } else {
            self.value_provenance(ctx, *value, depth).0
          };
          let body = body_of(ctx, &self.body);
          if let Some(Expr::Name(written)) = body.exprs.get(assign_target.index()).cloned() {
            if written == target && !bound.contains(&written) {
              writes.push(prov);
            } else {
              ctx.locals.insert(written, prov);
            }
          }
        },
        Statement::Expr(id) | Statement::Return(Some(id)) => {
          self.collect_writes_expr(ctx, bound, *id, target, depth, writes, expr_depth);
        },
        Statement::LocalFn {
          name: fn_name,
          definition,
        } => {
          self.collect_writes_expr(ctx, bound, *definition, target, depth, writes, expr_depth);
          ctx.locals.insert(fn_name.clone(), None);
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
              self.collect_writes_expr(ctx, bound, *start, target, depth, writes, expr_depth);
              self.collect_writes_expr(ctx, bound, *end, target, depth, writes, expr_depth);
            },
            togi_hir::ForIterable::Expr(id) => {
              self.collect_writes_expr(ctx, bound, *id, target, depth, writes, expr_depth);
            },
          }
          let mut inner = ctx.clone();
          let mut inner_bound = bound.clone();
          for bound_name in pattern_names(body_of(ctx, &self.body), *pattern) {
            inner.locals.insert(bound_name.clone(), None);
            inner_bound.insert(bound_name);
          }
          self.collect_writes_expr(
            &mut inner,
            &mut inner_bound,
            *loop_body,
            target,
            depth,
            writes,
            expr_depth,
          );
          merge_locals_back(&mut ctx.locals, &inner.locals);
        },
        Statement::While {
          condition,
          body: loop_body,
        } => {
          let mut inner = ctx.clone();
          let mut inner_bound = bound.clone();
          match condition {
            IfCondition::Expr(id) => {
              self.collect_writes_expr(
                &mut inner,
                &mut inner_bound,
                *id,
                target,
                depth,
                writes,
                expr_depth,
              );
            },
            IfCondition::Let { pattern, value } => {
              self.collect_writes_expr(
                &mut inner,
                &mut inner_bound,
                *value,
                target,
                depth,
                writes,
                expr_depth,
              );
              for (bound_name, prov, _) in self.pattern_facts(ctx, *value, *pattern, depth) {
                inner.locals.insert(bound_name.clone(), prov);
                inner_bound.insert(bound_name);
              }
            },
          }
          self.collect_writes_expr(
            &mut inner,
            &mut inner_bound,
            *loop_body,
            target,
            depth,
            writes,
            expr_depth,
          );
          merge_locals_back(&mut ctx.locals, &inner.locals);
        },
        Statement::Return(None)
        | Statement::Break
        | Statement::Continue
        | Statement::Unsupported { .. } => {},
      }
    }
  }

  /// Expression walk for `collect_writes_stmts`: blocks,
  /// branches, matches, closures and handlers carry their own
  /// local state; every other shape recurses into its child
  /// expressions under the current state.
  #[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one walk over a scanned body, one arm per expression kind"
  )]
  fn collect_writes_expr(
    &self,
    ctx: &mut ProvCtx<'_>,
    bound: &mut BTreeSet<String>,
    id: ExprId,
    target: &str,
    depth: usize,
    writes: &mut Vec<Option<ExternProvenance>>,
    expr_depth: usize,
  ) {
    if expr_depth > 256 {
      return;
    }
    let body = body_of(ctx, &self.body);
    let Some(expr) = body.exprs.get(id.index()).cloned() else {
      return;
    };
    match expr {
      Expr::Block { statements, tail } => {
        let mut inner = ctx.clone();
        let mut inner_bound = bound.clone();
        self.collect_writes_stmts(
          &mut inner,
          &mut inner_bound,
          &statements,
          target,
          false,
          depth,
          writes,
          expr_depth + 1,
        );
        if let Some(tail) = tail {
          self.collect_writes_expr(
            &mut inner,
            &mut inner_bound,
            tail,
            target,
            depth,
            writes,
            expr_depth + 1,
          );
        }
        merge_locals_back(&mut ctx.locals, &inner.locals);
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let mut cond_ctx = ctx.clone();
        let mut cond_bound = bound.clone();
        let mut pat_facts: Vec<(String, Option<ExternProvenance>, Option<Type>)> = Vec::new();
        match condition {
          IfCondition::Expr(cond) => {
            self.collect_writes_expr(
              &mut cond_ctx,
              &mut cond_bound,
              cond,
              target,
              depth,
              writes,
              expr_depth + 1,
            );
          },
          IfCondition::Let { pattern, value } => {
            self.collect_writes_expr(
              &mut cond_ctx,
              &mut cond_bound,
              value,
              target,
              depth,
              writes,
              expr_depth + 1,
            );
            pat_facts = self.pattern_facts(&cond_ctx, value, pattern, depth);
          },
        }
        merge_locals_back(&mut ctx.locals, &cond_ctx.locals);
        let mut then_ctx = cond_ctx.clone();
        let mut then_bound = cond_bound.clone();
        let mut shadowed_by_pattern = BTreeSet::new();
        for (bound_name, prov, _) in pat_facts {
          shadowed_by_pattern.insert(bound_name.clone());
          then_ctx.locals.insert(bound_name.clone(), prov);
          then_bound.insert(bound_name);
        }
        self.collect_writes_expr(
          &mut then_ctx,
          &mut then_bound,
          then_branch,
          target,
          depth,
          writes,
          expr_depth + 1,
        );
        for name in &shadowed_by_pattern {
          then_ctx.locals.remove(name);
        }
        merge_locals_back(&mut ctx.locals, &then_ctx.locals);
        if let Some(else_id) = else_branch {
          let mut else_ctx = cond_ctx;
          let mut else_bound = cond_bound;
          self.collect_writes_expr(
            &mut else_ctx,
            &mut else_bound,
            else_id,
            target,
            depth,
            writes,
            expr_depth + 1,
          );
          merge_locals_back(&mut ctx.locals, &else_ctx.locals);
        }
      },
      Expr::Match { subject, arms } => {
        self.collect_writes_expr(ctx, bound, subject, target, depth, writes, expr_depth + 1);
        for arm in &arms {
          let mut inner = ctx.clone();
          let mut inner_bound = bound.clone();
          for (bound_name, prov, _) in self.pattern_facts(ctx, subject, arm.pattern, depth) {
            inner.locals.insert(bound_name.clone(), prov);
            inner_bound.insert(bound_name);
          }
          if let Some(guard) = arm.guard {
            self.collect_writes_expr(
              &mut inner,
              &mut inner_bound,
              guard,
              target,
              depth,
              writes,
              expr_depth + 1,
            );
          }
          self.collect_writes_expr(
            &mut inner,
            &mut inner_bound,
            arm.body,
            target,
            depth,
            writes,
            expr_depth + 1,
          );
          merge_locals_back(&mut ctx.locals, &inner.locals);
        }
      },
      Expr::Closure {
        params,
        body: inner_body,
        ..
      } => {
        let mut inner = ctx.clone();
        let mut inner_bound = bound.clone();
        for param in &params {
          inner.locals.insert(param.name.clone(), None);
          inner_bound.insert(param.name.clone());
          if let Some(pattern) = param.pattern {
            for bound_name in pattern_names(body, pattern) {
              inner.locals.insert(bound_name.clone(), None);
              inner_bound.insert(bound_name);
            }
          }
        }
        self.collect_writes_expr(
          &mut inner,
          &mut inner_bound,
          inner_body,
          target,
          depth,
          writes,
          expr_depth + 1,
        );
      },
      Expr::Handle { expr, clauses } => {
        self.collect_writes_expr(ctx, bound, expr, target, depth, writes, expr_depth + 1);
        for clause in &clauses {
          let (params, clause_body) = match clause {
            togi_hir::HandlerClause::Operation { params, body, .. }
            | togi_hir::HandlerClause::Return { params, body } => (params, *body),
          };
          let mut inner = ctx.clone();
          let mut inner_bound = bound.clone();
          for param in params {
            inner.locals.insert(param.name.clone(), None);
            inner_bound.insert(param.name.clone());
            if let Some(pattern) = param.pattern {
              for bound_name in pattern_names(body, pattern) {
                inner.locals.insert(bound_name.clone(), None);
                inner_bound.insert(bound_name);
              }
            }
          }
          self.collect_writes_expr(
            &mut inner,
            &mut inner_bound,
            clause_body,
            target,
            depth,
            writes,
            expr_depth + 1,
          );
        }
      },
      _ =>
        for child in expr_children(body, &expr) {
          self.collect_writes_expr(ctx, bound, child, target, depth, writes, expr_depth + 1);
        },
    }
  }

  /// The dep provenance every exit of the same-module `fn`
  /// `item` returns when called with arguments `args` (tail
  /// plus every return, nested ones collected, must-agree):
  /// the foreign fold over its body seeded with the parameters
  /// substituted by `args`.
  fn fn_return_provenance(
    &self,
    item: ItemId,
    args: &[ArgProv],
    depth: usize,
    memo: &ProvMemo,
  ) -> Option<ExternProvenance> {
    if depth > 32 {
      return None;
    }
    let body = togi_hir::function_body(self.db, self.file, item);
    let mut base = ProvCtx::foreign(&body);
    base.memo = memo.clone();
    let seeded = self.seed_params(&base, &body.params, args);
    let (mut exits, final_ctx) = self.block_exits(&seeded, &body.statements, depth);
    if let Some(tail) = body.tail {
      self.collect_expr_exits(&final_ctx, tail, depth, &mut exits);
    }
    let mut candidates: Vec<Option<ExternProvenance>> = exits
      .iter()
      .map(|(value, exit_ctx)| {
        value.and_then(|value| self.value_provenance(exit_ctx, value, depth + 1).0)
      })
      .collect();
    if let Some(tail) = body.tail {
      candidates.push(self.value_provenance(&final_ctx, tail, depth + 1).0);
    }
    agree_prov(candidates)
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

/// Unwraps one outer `Promise<…>` layer of an `Inline`
/// provenance's inner type text (the `Await` fold arm): the
/// verdict consumers read member chains at the top level of the
/// inner text, where a `Promise<…>` wrapper would hide the object
/// type. Non-`Promise` and non-`Inline` provenances pass through
/// unchanged.
fn unwrap_promise_inner(prov: ExternProvenance) -> ExternProvenance {
  let ExternProvenance::Inline {
    source,
    inner,
    chain,
  } = &prov
  else {
    return prov;
  };
  let Some(rest) = inner.trim().strip_prefix("Promise<") else {
    return prov;
  };
  let synthetic = format!("<{rest}");
  let Some(close) = dts_matching(&synthetic, 0, '<', '>') else {
    return prov;
  };
  if !synthetic[close + 1 ..].trim().is_empty() {
    return prov;
  }
  let unwrapped = synthetic[1 .. close].trim();
  // The verdict consumers read the brace-less object inner text
  // (as `call_return_inner` derives it), so a `{…}` element type
  // loses its braces; a named element type has no text to derive
  // here and stays as written (its verdicts stay undecided).
  let unwrapped = if unwrapped.starts_with('{') {
    dts_matching(unwrapped, 0, '{', '}')
      .map_or(unwrapped, |brace_close| unwrapped[1 .. brace_close].trim())
  } else {
    unwrapped
  };
  ExternProvenance::Inline {
    source: source.clone(),
    inner: unwrapped.to_owned(),
    chain: chain.clone(),
  }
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
/// root); an index step carries no provenance.
impl SelectorValue<TaintSlot> for ExternProvenance {
  const FIRST_STEP_ONLY: bool = false;

  fn selector_step(self, step: &TaintSlot) -> Option<Self> {
    let TaintSlot::Field(field) = step else {
      return None;
    };
    Some(provenance_append(self, field))
  }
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
fn merge_locals_back(
  outer: &mut BTreeMap<String, Option<ExternProvenance>>,
  inner: &BTreeMap<String, Option<ExternProvenance>>,
) {
  for (name, prov) in inner {
    if outer.contains_key(name) && prov.is_some() {
      outer.insert(name.clone(), prov.clone());
    }
  }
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

/// The `Promise` verdict for one parameter of the constructor(s)
/// of class `name` in `text`: any overload accepting a `Promise`
/// allows, an undecidable overload keeps the answer undecided,
/// and `Some(false)` needs every found constructor to concretely
/// return a non-`Promise` type (mirroring
/// `param_accepts_promise_in_text` for function declarations).
fn dts_ctor_verdict(text: &str, name: &str, arg_index: usize) -> Option<bool> {
  let params_texts = dts_class_ctor_params_texts(text, name);
  if params_texts.is_empty() {
    return None;
  }
  let mut undecided = false;
  for params in &params_texts {
    match dts_param_verdict(params, None, arg_index) {
      Some(true) => return Some(true),
      Some(false) => {},
      None => undecided = true,
    }
  }
  if undecided { None } else { Some(false) }
}

/// The parameter-list texts of every top-level `constructor(…)`
/// of class `name` in `text` (depth-0 members of the class body).
fn dts_class_ctor_params_texts(text: &str, name: &str) -> Vec<String> {
  let Some(after) = dts_decl_after_name(text, &["class"], name) else {
    return Vec::new();
  };
  let Some(open_rel) = text[after ..].find('{') else {
    return Vec::new();
  };
  let open = after + open_rel;
  let Some(close) = dts_matching(text, open, '{', '}') else {
    return Vec::new();
  };
  let body = &text[open + 1 .. close];
  let mut out = Vec::new();
  let mut depth: i32 = 0;
  let mut index = 0;
  while index < body.len() {
    let ch = body[index ..].chars().next().unwrap_or('\0');
    match ch {
      '{' => depth += 1,
      '}' => depth -= 1,
      _ if depth == 0 && body[index ..].starts_with("constructor") => {
        let after_word = index + "constructor".len();
        let tail = body[after_word ..].trim_start();
        if tail.starts_with('(')
          && body[.. index]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$'))
        {
          let paren_open = body.len() - tail.len();
          if let Some(paren_close) = dts_matching(body, paren_open, '(', ')') {
            out.push(body[paren_open + 1 .. paren_close].to_owned());
            index = paren_close + 1;
            continue;
          }
        }
      },
      _ => {},
    }
    index += ch.len_utf8();
  }
  out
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

#[cfg(test)]
mod promise_verdict_characterization_tests {
  use super::{dts_member_param_accepts_promise, dts_member_value_accepts_promise, dts_param_verdict, dts_ret_verdict};

  // Characterization of the lookup path's union semantics before
  // unification (A9 slice 2): any `Promise` member allows; otherwise
  // `Some(false)` only when EVERY member's leading token is in the
  // concrete void family.
  #[test]
  fn return_union_semantics_characterization() {
    assert_eq!(dts_ret_verdict("number | Custom"), None);
    assert_eq!(dts_ret_verdict("Custom | number"), None);
    assert_eq!(dts_ret_verdict("void | Custom"), None);
    assert_eq!(dts_ret_verdict("number | string"), Some(false));
    assert_eq!(dts_ret_verdict("void | undefined"), Some(false));
    assert_eq!(dts_ret_verdict("number[]"), Some(false));
    assert_eq!(dts_ret_verdict("Custom"), None);
    assert_eq!(dts_ret_verdict("number | Promise<void>"), Some(true));
    assert_eq!(dts_ret_verdict("Promise<void> | Custom"), Some(true));
    // Pre-unification pin of the bare-prefix bug: `PromiseFoo`
    // currently counts as `Promise` on this path (fixed by the
    // boundary unification in a later commit).
    assert_eq!(dts_ret_verdict("PromiseFoo<void>"), Some(true));
    assert_eq!(dts_ret_verdict("PromiseLike<void>"), Some(true));
  }

  #[test]
  fn param_and_member_paths_characterization() {
    assert_eq!(dts_param_verdict("h: () => void | Custom", None, 0), None);
    assert_eq!(dts_param_verdict("h: () => number | string", None, 0), Some(false));
    assert_eq!(dts_param_verdict("h: () => Promise<void>", None, 0), Some(true));
    let text = "export declare const api: { register(cb: () => number | Custom): void; \
      onclick: () => number | string };\n";
    assert_eq!(
      dts_member_param_accepts_promise(text, "api", &["register".to_owned()], None, 0, 0),
      None
    );
    assert_eq!(
      dts_member_value_accepts_promise(text, "api", &["onclick".to_owned()], 0),
      Some(false)
    );
  }
}
