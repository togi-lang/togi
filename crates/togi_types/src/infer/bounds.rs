use togi_hir::BuiltinBound;

use super::{
  BTreeMap,
  Checker,
  DeclKey,
  DeferredCheck,
  ExprId,
  FxHashSet,
  IssueAt,
  Type,
  TypeData,
  TypeIssue,
  decl_derive_flags,
};

/// The diagnostic code for a type that does not satisfy a built-in
/// bound an operation or call requires (`togi/unsatisfied-bound`).
pub(super) const UNSATISFIED_BOUND_CODE: &str = "togi/unsatisfied-bound";

/// Marker requirement for a deferred `Set` element `Hash` check: the
/// requirement is rebuilt from the resolved element type when the
/// check runs, since a fresh variable does not yet name its parameter.
pub(super) const SET_ELEM_REQUIREMENT: &str = "\u{1}set-elem";

impl Checker<'_> {
  /// Whether `ty` satisfies the built-in `bound` (Slice 2 of the
  /// bounds proposal): a scalar always does; a collection does when
  /// its element/field types do; a `struct`/`enum` does when it
  /// derives the bound and its field types (with its type arguments
  /// in place) do; a generic parameter does when its declaration
  /// declares the bound. Functions, `Extern` and `Unknown` satisfy
  /// no bound. An unsolved inference variable is undetermined and
  /// passes (callers that need a solved answer defer instead, see
  /// [`DeferredCheck::Bounds`]).
  pub(super) fn satisfies_bound(&mut self, ty: &Type, bound: BuiltinBound) -> bool {
    self.satisfies_bound_seen(ty, bound, &mut FxHashSet::default(), 0)
  }

  fn satisfies_bound_seen(
    &mut self,
    ty: &Type,
    bound: BuiltinBound,
    seen: &mut FxHashSet<Type>,
    depth: usize,
  ) -> bool {
    if depth > 64 {
      return true;
    }
    let ty = self.resolve(ty);
    match ty.data().clone() {
      TypeData::Never
      | TypeData::Number
      | TypeData::Int
      | TypeData::BigInt
      | TypeData::Str
      | TypeData::Literal(_)
      // An inference variable is undetermined yet: never a bound
      // failure by itself (deferred checks wait for it instead).
      | TypeData::Var(_) => true,
      // `Bool` and `Unit` are `Eq`/`Hash`/`Inspect` but unordered
      // (`true > false` is not an ordering).
      TypeData::Unit | TypeData::Bool => bound != BuiltinBound::Ord,
      // A `Promise` is an async handle, not a value of its element
      // type: it satisfies no bound, like these.
      TypeData::Extern | TypeData::Unknown | TypeData::Function { .. } | TypeData::Promise(_) => {
        false
      },
      TypeData::Param { owner, index, .. } => self.param_declares_bound(&owner, index, bound),
      TypeData::Array(elem) => self.satisfies_bound_seen(&elem, bound, seen, depth + 1),
      TypeData::Set(elem) =>
        bound != BuiltinBound::Inspect && self.satisfies_bound_seen(&elem, bound, seen, depth + 1),
      TypeData::Map(key, value) =>
        bound != BuiltinBound::Inspect
          && self.satisfies_bound_seen(&key, bound, seen, depth + 1)
          && self.satisfies_bound_seen(&value, bound, seen, depth + 1),
      TypeData::Tuple(elems) => self.parts_satisfy(&elems, bound, seen, depth),
      TypeData::Union(elems) => match bound {
        BuiltinBound::Ord => self.union_satisfies_ord(&elems),
        BuiltinBound::Inspect => self.union_satisfies_inspect(&elems),
        BuiltinBound::Eq | BuiltinBound::Hash => self.parts_satisfy(&elems, bound, seen, depth),
      },
      TypeData::Record { fields, .. } => {
        // A record prints as `[object Object]`, so no field types
        // make it inspectable.
        let field_tys: Vec<Type> = fields.into_iter().map(|(_, field)| field).collect();
        bound != BuiltinBound::Inspect && self.parts_satisfy(&field_tys, bound, seen, depth)
      },
      TypeData::Nominal { decl, args, .. } =>
        if decl.module == "core" {
          self.core_satisfies(&decl, &args, bound, seen, depth)
        } else if self.nominal_derives_bound(&decl, bound) {
          if !seen.insert(ty.clone()) {
            return true;
          }
          let fields = self.nominal_field_types(&ty);
          let ok = self.parts_satisfy(&fields, bound, seen, depth);
          seen.remove(&ty);
          ok
        } else {
          false
        },
    }
  }

  /// Whether every part satisfies `bound`.
  fn parts_satisfy(
    &mut self,
    parts: &[Type],
    bound: BuiltinBound,
    seen: &mut FxHashSet<Type>,
    depth: usize,
  ) -> bool {
    parts
      .iter()
      .all(|part| self.satisfies_bound_seen(part, bound, seen, depth + 1))
  }

  /// A union satisfies `Ord` only when all resolved non-`Never`,
  /// non-`Var` members belong to one JS-orderable scalar family
  /// (`Number`, `BigInt`, or `String`): heterogeneous or nominal unions
  /// such as `P | Int` have no cross-variant total order.
  fn union_satisfies_ord(&self, members: &[Type]) -> bool {
    let mut class: Option<&'static str> = None;
    self.union_members_ord_class(members, &mut class)
  }

  fn union_members_ord_class(&self, members: &[Type], class: &mut Option<&'static str>) -> bool {
    for member in members {
      let resolved = self.resolve(member);
      match resolved.data() {
        TypeData::Never | TypeData::Var(_) => {},
        TypeData::Union(nested) => {
          if !self.union_members_ord_class(nested, class) {
            return false;
          }
        },
        _ => {
          let Some(member_class) = Self::ordering_class(&resolved) else {
            return false;
          };
          if let Some(prev) = *class
            && prev != member_class
          {
            return false;
          }
          *class = Some(member_class);
        },
      }
    }
    true
  }

  /// A union satisfies `Inspect` only when all resolved members are
  /// JS-printable scalars (`String(x)` renders them directly without
  /// runtime nominal `$inspect` dispatch, which untagged JS structs
  /// cannot distinguish).
  fn union_satisfies_inspect(&self, members: &[Type]) -> bool {
    members.iter().all(|member| {
      let resolved = self.resolve(member);
      match resolved.data() {
        TypeData::Never
        | TypeData::Number
        | TypeData::Int
        | TypeData::BigInt
        | TypeData::Str
        | TypeData::Bool
        | TypeData::Literal(_)
        | TypeData::Var(_) => true,
        TypeData::Union(nested) => self.union_satisfies_inspect(nested),
        _ => false,
      }
    })
  }

  /// Whether a core nominal (`Option`, `Result`, the live JS
  /// collections, `Ref`, …) satisfies `bound`: `Option`/`Result`
  /// follow their arguments; a live JS map/array, a `Ref` cell and
  /// `Jsx` are JavaScript objects satisfying no bound (they are
  /// inspected, compared and hashed by identity in JavaScript,
  /// never structurally).
  fn core_satisfies(
    &mut self,
    decl: &DeclKey,
    args: &[Type],
    bound: BuiltinBound,
    seen: &mut FxHashSet<Type>,
    depth: usize,
  ) -> bool {
    match decl.name.as_str() {
      "Option" | "Result" => args
        .iter()
        .all(|arg| self.satisfies_bound_seen(arg, bound, seen, depth + 1)),
      _ => false,
    }
  }

  /// Whether the declaration `decl` derives `bound`.
  pub(super) fn nominal_derives_bound(&self, decl: &DeclKey, bound: BuiltinBound) -> bool {
    let Some(derives) = decl_derive_flags(self.db, self.package, decl) else {
      return false;
    };
    match bound {
      BuiltinBound::Eq => derives.eq,
      BuiltinBound::Ord => derives.ord,
      BuiltinBound::Hash => derives.hash,
      BuiltinBound::Inspect => derives.inspect,
    }
  }

  /// Whether the generic parameter at `index` of the item owning
  /// `owner` (`module path#item name`, a method's own parameters
  /// owned by `module path#Type::method`) declares `bound`. The
  /// declaration is traced through the item trees, so parameters of
  /// the body being checked and of any declared type resolve alike.
  #[allow(
    clippy::too_many_lines,
    reason = "the exact fast path, fallback scan, and method-owner scan read alike"
  )]
  pub(super) fn param_declares_bound(&self, owner: &str, index: u32, bound: BuiltinBound) -> bool {
    fn declares(bounds: &[Vec<BuiltinBound>], index: usize, bound: BuiltinBound) -> bool {
      bounds
        .get(index)
        .is_some_and(|declared| declared.contains(&bound))
    }
    let Some((module, item_name)) = owner.rsplit_once('#') else {
      return false;
    };
    let index = usize::try_from(index).unwrap_or(usize::MAX);
    let Some(file) = togi_db::package_file(self.db, self.package, module.to_owned()) else {
      return false;
    };
    // Exact fast path: the parameter belongs to the item being
    // checked (or, for a method, to its receiver type).
    if file == self.file
      && let Some(item) = self.tree.items.get(self.item_id.index())
    {
      match item {
        togi_hir::Item::Function(item) => {
          let display = item.receiver.as_ref().map_or_else(
            || item.name.clone(),
            |receiver| format!("{}::{}", receiver.base_name(), item.name),
          );
          if display == item_name {
            return declares(&item.generic_bounds, index, bound);
          }
          if item
            .receiver
            .as_ref()
            .is_some_and(|receiver| receiver.base_name() == item_name)
          {
            // The type's own parameters as narrowed by this method:
            // bounds written on the receiver (`fn Bag<T: Eq>::…`)
            // merge with the declaration's, as in `receiver_info`.
            let receiver = item.receiver.as_ref().expect("checked above");
            for candidate in &self.tree.items {
              let decl = match candidate {
                togi_hir::Item::Struct(item) if item.name == item_name =>
                  Some((&item.generic_params, &item.generic_bounds)),
                togi_hir::Item::Enum(item) if item.name == item_name =>
                  Some((&item.generic_params, &item.generic_bounds)),
                _ => None,
              };
              if let Some((params, decl_bounds)) = decl {
                let merged = crate::signatures::merged_receiver_bounds(
                  self.tree,
                  receiver,
                  params,
                  decl_bounds,
                );
                return declares(&merged, index, bound);
              }
            }
            return false;
          }
        },
        togi_hir::Item::Struct(item) if item.name == item_name => {
          return declares(&item.generic_bounds, index, bound);
        },
        togi_hir::Item::Enum(item) if item.name == item_name => {
          return declares(&item.generic_bounds, index, bound);
        },
        togi_hir::Item::TypeAlias(item) if item.name == item_name => {
          return declares(&item.generic_bounds, index, bound);
        },
        togi_hir::Item::Effect(item) if item.name == item_name => {
          return declares(&item.generic_bounds, index, bound);
        },
        togi_hir::Item::EffectAlias(item) if item.name == item_name => {
          return declares(&item.generic_bounds, index, bound);
        },
        _ => {},
      }
    }
    // Fallback: an exact match in the owning module's item tree. A
    // method owner (`Type::method`) matches only that type's method,
    // never a same-named method on another type.
    let tree = togi_hir::module_item_tree(self.db, file);
    let mut segments = item_name.split("::");
    let first = segments.next().unwrap_or(item_name);
    if let Some(method) = segments.next() {
      for item in &tree.items {
        if let togi_hir::Item::Function(item) = item
          && item.name == method
          && item
            .receiver
            .as_ref()
            .is_some_and(|receiver| receiver.base_name() == first)
        {
          if declares(&item.generic_bounds, index, bound) {
            return true;
          }
          // Receiver bounds also count, by (exact) parameter name,
          // as in the fast path's receiver merge: a bound written on
          // the receiver (`fn Bag<T: Eq>::…`) merges with the type
          // declaration's for this method's parameters.
          if let Some(receiver) = &item.receiver {
            for candidate in &tree.items {
              let decl = match candidate {
                togi_hir::Item::Struct(item) if item.name == first =>
                  Some((&item.generic_params, &item.generic_bounds)),
                togi_hir::Item::Enum(item) if item.name == first =>
                  Some((&item.generic_params, &item.generic_bounds)),
                _ => None,
              };
              if let Some((params, decl_bounds)) = decl {
                let merged =
                  crate::signatures::merged_receiver_bounds(tree, receiver, params, decl_bounds);
                return item
                  .generic_params
                  .get(index)
                  .and_then(|name| params.iter().position(|param| param == name))
                  .is_some_and(|position| declares(&merged, position, bound));
              }
            }
          }
          return false;
        }
      }
      return false;
    }
    for item in &tree.items {
      let bounds = match item {
        togi_hir::Item::Function(item) if item.name == item_name && item.receiver.is_none() =>
          Some(&item.generic_bounds),
        togi_hir::Item::Struct(item) if item.name == item_name => Some(&item.generic_bounds),
        togi_hir::Item::Enum(item) if item.name == item_name => Some(&item.generic_bounds),
        togi_hir::Item::TypeAlias(item) if item.name == item_name => Some(&item.generic_bounds),
        togi_hir::Item::Effect(item) if item.name == item_name => Some(&item.generic_bounds),
        togi_hir::Item::EffectAlias(item) if item.name == item_name => Some(&item.generic_bounds),
        _ => None,
      };
      if let Some(bounds) = bounds {
        return declares(bounds, index, bound);
      }
    }
    false
  }

  /// Defers (or immediately runs) a bound-satisfaction check per
  /// `(type, bound, requirement)`: a type still containing an
  /// inference variable waits for the body's end (see
  /// [`Checker::run_bounds_check`]); one still undetermined then is
  /// reported as an unannotated escaping parameter (see
  /// `deferred.rs`).
  pub(super) fn check_bounds_deferred(
    &mut self,
    at: ExprId,
    checks: Vec<(Type, BuiltinBound, String)>,
  ) {
    if checks.is_empty() {
      return;
    }
    self.check_solved(DeferredCheck::Bounds { at, checks });
  }

  /// Reports each resolved entry of `checks` whose type does not
  /// satisfy its bound and drops it, keeping only entries whose
  /// type still contains an unsolved variable for a later run.
  /// Returns `true` once no entry is left pending.
  pub(super) fn run_bounds_check(
    &mut self,
    at: ExprId,
    checks: &mut Vec<(Type, BuiltinBound, String)>,
  ) -> bool {
    let mut pending: Vec<(Type, BuiltinBound, String)> = Vec::new();
    for (ty, bound, requirement) in checks.drain(..) {
      let resolved = self.resolve(&ty);
      if super::deferred::mentions_var(&resolved) {
        pending.push((ty, bound, requirement));
        continue;
      }
      // A deferred `Set` element check names its parameter only
      // once the variable settles; a concrete element keeps its
      // `togi/reference-key` verdict instead.
      let requirement = if requirement == SET_ELEM_REQUIREMENT {
        if !type_mentions_param(&resolved) {
          continue;
        }
        format!("{} of a `Set`", param_requirement(&resolved))
      } else {
        requirement
      };
      if !self.satisfies_bound(&resolved, bound) {
        self.report_unsatisfied_bound(at, &resolved, bound, &requirement);
      }
    }
    *checks = pending;
    checks.is_empty()
  }

  /// Reports one unsatisfied bound at `at`, naming the type, the
  /// bound and what required it.
  pub(super) fn report_unsatisfied_bound(
    &mut self,
    at: ExprId,
    ty: &Type,
    bound: BuiltinBound,
    requirement: &str,
  ) {
    self.issues.push(TypeIssue::new(
      UNSATISFIED_BOUND_CODE,
      format!(
        "`{}` does not satisfy bound `{}` required by {requirement}",
        ty.print_abbreviated(),
        bound.as_str(),
      ),
      IssueAt::Expr(at),
    ));
  }

  /// Checks the instantiated types of a callee signature's generic
  /// parameters against the bounds the signature declares on them.
  /// `instantiated` maps `(owner, index)` to the type each parameter
  /// took at this call.
  pub(super) fn check_call_bounds(
    &mut self,
    at: ExprId,
    sig: &crate::signatures::FnSignature,
    callee: &str,
    instantiated: &BTreeMap<(String, u32), Type>,
  ) {
    fn collect(
      checks: &mut Vec<(Type, BuiltinBound, String)>,
      names: &[String],
      all_bounds: &[Vec<BuiltinBound>],
      owner: &str,
      instantiated: &BTreeMap<(String, u32), Type>,
      callee: &str,
    ) {
      for (index, name) in names.iter().enumerate() {
        let Some(bounds) = all_bounds.get(index) else {
          continue;
        };
        let index_u32 = u32::try_from(index).unwrap_or(u32::MAX);
        let Some(ty) = instantiated.get(&(owner.to_owned(), index_u32)) else {
          continue;
        };
        for bound in bounds {
          checks.push((
            ty.clone(),
            *bound,
            format!("parameter `{name}` of `{callee}`"),
          ));
        }
      }
    }
    // Record the instantiation for the `togi/reference-key`
    // summary check at the body end (see `reference_keys.rs`).
    if !instantiated.is_empty() {
      self
        .key_instantiations
        .push((at, sig.owner.clone(), instantiated.clone()));
    }
    let mut checks = Vec::new();
    // Both the callee's own parameters and its receiver type's
    // parameters (a method on `Box<T: Eq>` called on a `Box<P>`
    // must check `P` against `Eq`).
    collect(
      &mut checks,
      &sig.generic_params,
      &sig.generic_bounds,
      &sig.owner,
      instantiated,
      callee,
    );
    collect(
      &mut checks,
      &sig.type_generic_params,
      &sig.type_generic_bounds,
      &sig.type_owner,
      instantiated,
      callee,
    );
    self.check_bounds_deferred(at, checks);
  }
}

/// Whether `ty` mentions a generic parameter anywhere inside it.
pub(super) fn type_mentions_param(ty: &Type) -> bool {
  match ty.data() {
    TypeData::Param { .. } => true,
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
      type_mentions_param(elem),
    TypeData::Map(key, value) => type_mentions_param(key) || type_mentions_param(value),
    TypeData::Tuple(elems) | TypeData::Union(elems) => elems.iter().any(type_mentions_param),
    TypeData::Record { fields, .. } => fields.iter().any(|(_, field)| type_mentions_param(field)),
    TypeData::Nominal { args, .. } => args.iter().any(type_mentions_param),
    TypeData::Function { params, ret, .. } =>
      params.iter().any(type_mentions_param) || type_mentions_param(ret),
    _ => false,
  }
}

/// What a bound requirement names for a type built on a generic
/// parameter: the parameter itself, or the whole type.
pub(super) fn param_requirement(ty: &Type) -> String {
  match ty.data() {
    TypeData::Param { name, .. } => format!("parameter `{name}`"),
    _ => format!("type `{}`", ty.print_abbreviated()),
  }
}
