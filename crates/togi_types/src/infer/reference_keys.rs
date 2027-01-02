//! `togi/reference-key` (ADR-0025): `Map` and `Set` keys, and the elements
//! `Array`'s search methods look for, must be values that JavaScript compares
//! the way togi's `==` does.
//!
//! A `Map<K, _>` or `Set<K>` is checked where the program writes the type,
//! where an expression produces the collection, and where a key-taking method
//! is used. All three read finished types: an `Unknown` key is a type that
//! inference did not determine (or an error already reported), so it is
//! never reported here.

use std::collections::{BTreeMap, BTreeSet};

use super::{
  Checker,
  CtorId,
  Db,
  Diagnostic,
  Expr,
  ExprId,
  HirTypeId,
  IssueAt,
  Item,
  ItemId,
  KeyedParam,
  LowerCtx,
  ModuleItemTree,
  Package,
  REFERENCE_KEY_CODE,
  SourceFile,
  TextRange,
  Type,
  TypeData,
  TypeIssue,
  body_generics,
  effect_decl,
  enum_variants,
  infer_body,
  item_signature,
  struct_fields,
};

/// How deep a key type is followed through newtypes, unions and `Option`s.
const MAX_KEY_DEPTH: usize = 64;

/// One instantiation: a declaring item's parameters by
/// `(owner, index)`, mapped to the types they were instantiated with.
type ParamInstantiation = BTreeMap<(String, u32), Type>;

/// Why a type is not an allowed key.
#[derive(Clone, Copy)]
enum Rejection {
  /// Its values are JavaScript objects or functions.
  ByReference,
  /// An `Option` whose payload may itself be empty (ADR-0015).
  NestedOption,
}

impl Rejection {
  const fn reason(self) -> &'static str {
    match self {
      Self::ByReference =>
        "JavaScript compares it by reference, so two values that are `==` do not match",
      Self::NestedOption => "the payload of the `Option` may itself be empty",
    }
  }
}

/// The collection kind and key type of a `Map` or `Set`.
fn keyed_collection(ty: &Type) -> Option<(&'static str, &Type)> {
  match ty.data() {
    TypeData::Map(key, _) => Some(("Map", key)),
    TypeData::Set(elem) => Some(("Set", elem)),
    _ => None,
  }
}

/// Whether `method` compares its argument with the collection's keys.
fn takes_key(collection: &str, method: &str) -> bool {
  match collection {
    "Map" => matches!(method, "get" | "set" | "has" | "delete"),
    _ => matches!(method, "add" | "has" | "delete"),
  }
}

/// The predicate method that replaces an `Array` search method.
fn predicate_method(method: &str) -> Option<&'static str> {
  match method {
    "includes" => Some("some"),
    "indexOf" => Some("findIndex"),
    "lastIndexOf" => Some("findLastIndex"),
    _ => None,
  }
}

impl Checker<'_> {
  /// Why `ty` is not an allowed key, or `None` when it is one.
  fn key_rejection(&mut self, ty: &Type, depth: usize) -> Option<Rejection> {
    if depth > MAX_KEY_DEPTH {
      return None;
    }
    match ty.data() {
      // JavaScript compares these by value.
      TypeData::Never
      | TypeData::Unit
      | TypeData::Bool
      | TypeData::Number
      | TypeData::Int
      | TypeData::BigInt
      | TypeData::Str
      | TypeData::Literal(_)
      // Reference identity is what JavaScript means by these.
      | TypeData::Extern
      // Checked where the generic function is instantiated.
      | TypeData::Param { .. }
      // Not determined by inference.
      | TypeData::Unknown
      | TypeData::Var(_) => None,
      TypeData::Array(_)
      | TypeData::Map(..)
      | TypeData::Set(_)
      | TypeData::Promise(_)
      | TypeData::Tuple(_)
      | TypeData::Function { .. }
      | TypeData::Record { .. } => Some(Rejection::ByReference),
      TypeData::Union(members) => members
        .iter()
        .find_map(|member| self.key_rejection(member, depth + 1)),
      TypeData::Nominal { decl, args, .. } if decl.module == "core" => match decl.name.as_str() {
        "Option" => {
          let payload = args.first()?;
          self.key_rejection(payload, depth + 1).or_else(|| {
            (payload.may_be_empty() && !payload.is_unknown()).then_some(Rejection::NestedOption)
          })
        },
        "Result" => Some(Rejection::ByReference),
        // `JsArray`, `JsMap`, `Ref` and `Jsx` are live JavaScript objects.
        _ => None,
      },
      TypeData::Nominal { .. } => {
        // An unresolved declaration has no constructors here and is
        // reported where its name is resolved.
        let ctors = self.domain_for(ty, &[], 0).ctors;
        match ctors.as_slice() {
          // `struct UserId(String)` is its payload at runtime (ADR-0021).
          // A struct with one *named* field is an object.
          [ctor]
            if matches!(ctor.id, CtorId::Struct(_)) && matches!(*ctor.arg_names, [None]) =>
            self.key_rejection(&ctor.arg_types[0], depth + 1),
          // A variant without data is its name as a string (ADR-0020).
          _ => ctors
            .iter()
            .any(|ctor| matches!(ctor.id, CtorId::Struct(_)) || !ctor.arg_types.is_empty())
            .then_some(Rejection::ByReference),
        }
      },
    }
  }

  /// The message for `ty` when it is a `Map` or `Set` with a key that is
  /// not allowed.
  fn collection_key_message(&mut self, ty: &Type) -> Option<String> {
    let (collection, key) = keyed_collection(ty)?;
    let reason = self.key_rejection(key, 0)?.reason();
    Some(format!(
      "`{key}` cannot be a `{collection}` key: {reason}; use a string that identifies the value as the key, such as `${{p.x}},${{p.y}}`"
    ))
  }

  /// The message for the first `Map` or `Set` anywhere in `ty` with a key
  /// that is not allowed.
  fn nested_key_message(&mut self, ty: &Type) -> Option<String> {
    if let Some(message) = self.collection_key_message(ty) {
      return Some(message);
    }
    let parts: Vec<&Type> = match ty.data() {
      TypeData::Array(inner) | TypeData::Set(inner) | TypeData::Promise(inner) => vec![inner],
      TypeData::Map(key, value) => vec![key, value],
      TypeData::Tuple(parts) | TypeData::Union(parts) => parts.iter().collect(),
      TypeData::Nominal { args, .. } => args.iter().collect(),
      TypeData::Record { fields, .. } => fields.iter().map(|(_, field)| field).collect(),
      TypeData::Function { params, ret, .. } =>
        params.iter().chain(std::iter::once(&**ret)).collect(),
      _ => Vec::new(),
    };
    parts
      .into_iter()
      .find_map(|part| self.nested_key_message(part))
  }

  /// The message for reading `method` of a receiver of type `receiver`.
  fn method_key_message(&mut self, receiver: &Type, method: &str) -> Option<String> {
    if let TypeData::Array(elem) = receiver.data() {
      let predicate = predicate_method(method)?;
      let reason = self.key_rejection(elem, 0)?.reason();
      return Some(format!(
        "`{method}` cannot search for `{elem}`: {reason}; write `xs.{predicate}(x => x == value)`"
      ));
    }
    let (collection, _) = keyed_collection(receiver)?;
    takes_key(collection, method)
      .then(|| self.collection_key_message(receiver))
      .flatten()
  }

  /// Reports the reference keys of this body: each key type once per kind
  /// of use, at the written type when there is one. `expr_types` are the
  /// finished types in arena order.
  pub(super) fn check_reference_keys(&mut self, expr_types: &[(ExprId, Type)]) {
    let mut reported = BTreeSet::new();
    self.check_annotated_keys(&mut reported);
    let exprs = self.body.exprs.clone();
    // A method call is reported at the call, not again at its callee.
    let callees: BTreeSet<ExprId> = exprs
      .iter()
      .filter_map(|expr| match expr {
        Expr::Call { callee, .. } => Some(*callee),
        _ => None,
      })
      .collect();
    for ((id, ty), expr) in expr_types.iter().zip(&exprs) {
      let method = match expr {
        Expr::Call { callee, .. } => exprs.get(callee.index()),
        Expr::Member { .. } if !callees.contains(id) => Some(expr),
        _ => None,
      };
      let mut message = if let Some(Expr::Member { object, name }) = method
        && let Some((_, receiver)) = expr_types.get(object.index())
      {
        self.method_key_message(receiver, name)
      } else {
        None
      };
      if message.is_none()
        && matches!(
          expr,
          Expr::Call { .. } | Expr::New { .. } | Expr::Pipe { .. }
        )
      {
        message = self.collection_key_message(ty);
      }
      if let Some(message) = message {
        self.report_key(message, IssueAt::Expr(*id), &mut reported);
      }
    }
    self.check_keyed_instantiations(expr_types, &mut reported);
  }

  /// Computes this body's keyed-parameter summary and checks every
  /// recorded instantiation of a generic callee against its summary:
  /// a parameter a callee uses as a `Map`/`Set` key (directly or
  /// transitively) must take a value-compared type here, where the
  /// instantiation is concrete. Substituted templates that still
  /// mention this body's own parameters join this body's summary,
  /// so wrappers propagate the requirement to their callers.
  fn check_keyed_instantiations(
    &mut self,
    expr_types: &[(ExprId, Type)],
    reported: &mut BTreeSet<String>,
  ) {
    let mut own: Vec<KeyedParam> = Vec::new();
    let mut templates: Vec<(&'static str, Type)> = Vec::new();
    for (_, ty) in expr_types {
      collect_key_templates(ty, &mut templates, 0);
    }
    if let Some(ret) = &self.signature.return_type {
      collect_key_templates(ret, &mut templates, 0);
    }
    for param in &self.signature.params {
      if let Some(ty) = &param.ty {
        collect_key_templates(ty, &mut templates, 0);
      }
    }
    // `Array<T>` search methods key on `T` just like a collection
    // key: record the element template under the method name.
    {
      let exprs = self.body.exprs.clone();
      for expr in &exprs {
        let Expr::Member { object, name } = expr else {
          continue;
        };
        let method = match name.as_str() {
          "includes" => "includes",
          "indexOf" => "indexOf",
          "lastIndexOf" => "lastIndexOf",
          _ => continue,
        };
        let Some((_, receiver)) = expr_types.get(object.index()).cloned() else {
          continue;
        };
        let receiver = self.prune(&receiver);
        if let TypeData::Array(elem) = receiver.data() {
          templates.push((method, (**elem).clone()));
        }
      }
    }
    for (collection, key) in &templates {
      let mut params = BTreeSet::new();
      collect_params(key, &mut params, 0);
      for (owner, index, name) in params {
        self.push_keyed(&mut own, KeyedParam {
          owner,
          index,
          name,
          collection,
          key: (*key).clone(),
        });
      }
    }
    let recorded = std::mem::take(&mut self.key_instantiations);
    let mut recorded_ats = BTreeSet::new();
    // Self-recursive instantiations are validated below against
    // `own` once it is assembled: asking for this body's finished
    // summary while it is still being computed would cycle.
    let mut self_recorded: Vec<(ExprId, ParamInstantiation)> = Vec::new();
    for (at, owner, instantiated) in &recorded {
      recorded_ats.insert(*at);
      let Some((file, item)) = self.item_for_owner(owner) else {
        continue;
      };
      if (file, item) == (self.file, self.item_id) {
        self_recorded.push((*at, instantiated.clone()));
        continue;
      }
      let callee_keyed = infer_body(self.db, self.package, file, item)
        .keyed_params
        .clone();
      if callee_keyed.is_empty() {
        continue;
      }
      let map: BTreeMap<(String, u32), Type> = instantiated
        .iter()
        .map(|(key, ty)| (key.clone(), self.prune(ty)))
        .collect();
      self.check_keyed_at(*at, &callee_keyed, &map, &mut own, reported);
    }
    let mut deferred_self_values: Vec<(ExprId, ParamInstantiation)> = Vec::new();
    self.check_keyed_function_values(
      expr_types,
      &recorded_ats,
      &mut own,
      reported,
      &mut deferred_self_values,
    );
    // Validate self-recursive instantiations against the summary
    // assembled from this body (templates and other callees above).
    let own_snapshot = own.clone();
    for (at, instantiated) in &self_recorded {
      let map: BTreeMap<(String, u32), Type> = instantiated
        .iter()
        .map(|(key, ty)| (key.clone(), self.prune(ty)))
        .collect();
      self.check_keyed_at(*at, &own_snapshot, &map, &mut own, reported);
    }
    for (at, map) in &deferred_self_values {
      self.check_keyed_at(*at, &own_snapshot, map, &mut own, reported);
    }
    self.keyed_params = own;
  }

  /// The generic function a value expression references, with the
  /// instantiation recovered by matching its signature against its
  /// instantiated function type.
  fn keyed_fn_value_map(
    &self,
    id: ExprId,
    instantiated_ty: &Type,
  ) -> Option<((SourceFile, ItemId), ParamInstantiation)> {
    let target = self.fn_alias_of_expr(id).map(|item| (self.file, item));
    let target = target.or_else(|| {
      self
        .method_values
        .get(&id)
        .filter(|value| value.receiver.is_none())
        .and_then(|value| {
          let (type_name, method) = value.js_name.split_once('$')?;
          let file = togi_db::package_file(self.db, self.package, value.module.clone())?;
          self
            .find_function(file, &format!("{type_name}::{method}"))
            .map(|item| (file, item))
        })
    });
    let target = target.or_else(|| {
      let Expr::Path(segments) = self.body.exprs.get(id.index())? else {
        return None;
      };
      let name = segments.last()?;
      if segments.len() > 1 {
        let module = segments[.. segments.len() - 1].join("::");
        if let Some(file) = togi_db::package_file(self.db, self.package, module)
          && let Some(item) = self.find_function(file, name)
        {
          return Some((file, item));
        }
      }
      self.module_fn_item(name).map(|item| (self.file, item))
    });
    let (file, item) = target?;
    let sig = item_signature(self.db, self.package, file, item).clone();
    let instantiated_ty = self.prune(instantiated_ty);
    let mut map: BTreeMap<(String, u32), Type> = BTreeMap::new();
    if let TypeData::Function { params, ret, .. } = instantiated_ty.data().clone() {
      for (param, actual) in sig.params.iter().zip(&params) {
        if let Some(ty) = &param.ty {
          match_params(ty, actual, &mut map, 0);
        }
      }
      if let Some(ret_ty) = &sig.return_type {
        match_params(ret_ty, &ret, &mut map, 0);
      }
    }
    Some(((file, item), map))
  }

  /// Instantiations with no bound check to record them (a generic
  /// function used as a value, then called, or passed to a
  /// higher-order wrapper): recover the arguments by matching the
  /// referenced function's signature against its instantiated
  /// function type. Self-references are deferred to the caller,
  /// which validates them against this body's assembled summary.
  fn check_keyed_function_values(
    &mut self,
    expr_types: &[(ExprId, Type)],
    recorded_ats: &BTreeSet<ExprId>,
    own: &mut Vec<KeyedParam>,
    reported: &mut BTreeSet<String>,
    deferred_self: &mut Vec<(ExprId, ParamInstantiation)>,
  ) {
    let exprs = self.body.exprs.clone();
    let callees: BTreeSet<ExprId> = exprs
      .iter()
      .filter_map(|expr| match expr {
        Expr::Call { callee, .. } => Some(*callee),
        _ => None,
      })
      .collect();
    // Direct callees with no recorded instantiation, plus every
    // other referenced generic function value (`put_two` passed to
    // `apply(put_two, ...)`), checked at the reference itself.
    let mut refs: Vec<ExprId> = Vec::new();
    for (index, expr) in exprs.iter().enumerate() {
      let at = ExprId(u32::try_from(index).unwrap_or(u32::MAX));
      match expr {
        Expr::Call { .. } =>
          if !recorded_ats.contains(&at) {
            refs.push(at);
          },
        Expr::Name(_) | Expr::Path(_) | Expr::Member { .. } | Expr::Index { .. }
          if !callees.contains(&at) =>
        {
          refs.push(at);
        },
        _ => {},
      }
    }
    for at in refs {
      // For a call, the reference to check is its callee; for a
      // value expression it is the expression itself.
      let reference = match exprs.get(at.index()) {
        Some(Expr::Call { callee, .. }) => *callee,
        _ => at,
      };
      let Some((_, ref_ty)) = expr_types.get(reference.index()).cloned() else {
        continue;
      };
      let Some(((file, item), map)) = self.keyed_fn_value_map(reference, &ref_ty) else {
        continue;
      };
      // Report a called function's instantiation at the call; a
      // value reference at the reference.
      let report_at = if matches!(exprs.get(at.index()), Some(Expr::Call { .. })) {
        at
      } else {
        reference
      };
      if (file, item) == (self.file, self.item_id) {
        if !map.is_empty() {
          deferred_self.push((report_at, map));
        }
        continue;
      }
      let callee_keyed = infer_body(self.db, self.package, file, item)
        .keyed_params
        .clone();
      if callee_keyed.is_empty() || map.is_empty() {
        continue;
      }
      self.check_keyed_at(report_at, &callee_keyed, &map, own, reported);
    }
  }

  /// Checks one instantiation against a callee's keyed summary:
  /// reports a rejected substituted key at `at`, and adds any
  /// still-generic substituted template to this body's summary.
  fn check_keyed_at(
    &mut self,
    at: ExprId,
    callee_keyed: &[KeyedParam],
    map: &BTreeMap<(String, u32), Type>,
    own: &mut Vec<KeyedParam>,
    reported: &mut BTreeSet<String>,
  ) {
    for entry in callee_keyed {
      if !map.contains_key(&(entry.owner.clone(), entry.index)) {
        continue;
      }
      let substituted = substitute_params(&entry.key, map, 0);
      let mut params = BTreeSet::new();
      collect_params(&substituted, &mut params, 0);
      for (owner, index, name) in params {
        self.push_keyed(own, KeyedParam {
          owner,
          index,
          name,
          collection: entry.collection,
          key: substituted.clone(),
        });
      }
      if let Some(reason) = self.key_rejection(&substituted, 0) {
        let message = predicate_method(entry.collection).map_or_else(
          || {
            format!(
              "`{substituted}` cannot be a `{}` key: {}; use a string that identifies the value as the key, such as `${{p.x}},${{p.y}}`",
              entry.collection,
              reason.reason()
            )
          },
          |predicate| {
            format!(
              "`{}` cannot search for `{substituted}`: {}; write `xs.{predicate}(x => x == value)`",
              entry.collection,
              reason.reason()
            )
          },
        );
        self.report_key(message, IssueAt::Expr(at), reported);
      }
    }
  }

  /// Adds `entry` to `own` unless this body's owners do not include
  /// its parameter or an equal entry is already present.
  fn push_keyed(&self, own: &mut Vec<KeyedParam>, entry: KeyedParam) {
    if entry.owner != self.signature.owner && entry.owner != self.signature.type_owner {
      return;
    }
    if !own.contains(&entry) {
      own.push(entry);
    }
  }

  /// The item a signature owner (`module path#item name`, a method's
  /// `module path#Type::method`) names in this package.
  fn item_for_owner(&self, owner: &str) -> Option<(SourceFile, ItemId)> {
    let (module, item_name) = owner.rsplit_once('#')?;
    if let Some(file) = togi_db::package_file(self.db, self.package, module.to_owned())
      && let Some(item) = self.find_function(file, item_name)
    {
      return Some((file, item));
    }
    self
      .find_function(self.file, item_name)
      .map(|item| (self.file, item))
  }

  /// The function item named `display` (`name`, or `Type::method`
  /// for a method) in `file`'s module tree.
  fn find_function(&self, file: SourceFile, display: &str) -> Option<ItemId> {
    let tree = togi_hir::module_item_tree(self.db, file);
    tree.items.iter().find_map(|item| {
      let Item::Function(fn_item) = item else {
        return None;
      };
      let name = fn_item.receiver.as_ref().map_or_else(
        || fn_item.name.clone(),
        |receiver| format!("{}::{}", receiver.base_name(), fn_item.name),
      );
      (name == display).then_some(fn_item.id)
    })
  }

  /// Reports the `Map` and `Set` types written in this body, its parameter
  /// and return annotations included.
  fn check_annotated_keys(&mut self, reported: &mut BTreeSet<String>) {
    if self.body.types.is_empty() {
      return;
    }
    let tree = ModuleItemTree {
      items: self.tree.items.clone(),
      types: self.body.types.clone(),
    };
    for (index, hir) in tree.types.iter().enumerate() {
      if !matches!(hir, togi_hir::Type::Reference { .. }) {
        continue;
      }
      let id = HirTypeId(u32::try_from(index).unwrap_or(u32::MAX));
      let at = IssueAt::BodyType(id);
      let generics = body_generics(&self.signature);
      // Inference reports this context's own issues.
      let ty = LowerCtx::for_body(self.db, self.package, self.file, generics, at)
        .lower(&tree, self.file, id, false);
      if let Some(message) = self.collection_key_message(&ty) {
        self.report_key(message, at, reported);
      }
    }
  }

  /// Reports `message` unless this body already has it: a declaration,
  /// its initialiser and every use of it are one mistake.
  fn report_key(&mut self, message: String, at: IssueAt, reported: &mut BTreeSet<String>) {
    if reported.insert(message.clone()) {
      self
        .issues
        .push(TypeIssue::new(REFERENCE_KEY_CODE, message, at));
    }
  }
}

/// Reports the `Map` and `Set` types written in a module's `struct`,
/// `enum`, `type` and `effect` declarations.
pub(super) fn declared_reference_keys(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
) -> Vec<Diagnostic> {
  let with = togi_hir::module_item_tree_with_source_map(db, file);
  let mut checker = Checker::module_scan(db, package, file);
  let mut diagnostics = Vec::new();
  for item in &with.tree.items {
    let Some(map) = with.source_map.items.get(item.id().index()) else {
      continue;
    };
    let name = map.name.unwrap_or(map.range);
    let field_range = |variant: usize, field: usize| {
      map
        .field_ranges
        .get(variant)
        .and_then(|ranges| ranges.get(field))
        .copied()
        .unwrap_or(name)
    };
    let written: Vec<(TextRange, Type)> = match item {
      Item::Struct(item) => struct_fields(db, package, file, item.id)
        .fields
        .into_iter()
        .enumerate()
        .map(|(index, field)| (field_range(0, index), field.ty))
        .collect(),
      Item::Enum(item) => enum_variants(db, package, file, item.id)
        .variants
        .into_iter()
        .enumerate()
        .flat_map(|(variant, sig)| {
          sig
            .fields
            .into_iter()
            .enumerate()
            .map(move |(index, field)| (field_range(variant, index), field.ty))
        })
        .collect(),
      Item::TypeAlias(item) => crate::signatures::type_alias_target(db, package, file, item.id)
        .ty
        .into_iter()
        .map(|ty| (name, ty))
        .collect(),
      Item::Effect(item) => effect_decl(db, package, file, item.id)
        .operations
        .into_iter()
        .flat_map(|operation| {
          operation
            .params
            .into_iter()
            .chain(std::iter::once(operation.ret))
        })
        .map(|ty| (name, ty))
        .collect(),
      _ => Vec::new(),
    };
    for (range, ty) in written {
      if let Some(message) = checker.nested_key_message(&ty) {
        diagnostics.push(Diagnostic::new(REFERENCE_KEY_CODE, message, range));
      }
    }
  }
  diagnostics
}

/// Collects every `Map`/`Set` in `ty` as `(collection, key template)`.
fn collect_key_templates(ty: &Type, out: &mut Vec<(&'static str, Type)>, depth: usize) {
  if depth > MAX_KEY_DEPTH {
    return;
  }
  match ty.data() {
    TypeData::Map(key, value) => {
      out.push(("Map", (**key).clone()));
      collect_key_templates(key, out, depth + 1);
      collect_key_templates(value, out, depth + 1);
    },
    TypeData::Set(elem) => {
      out.push(("Set", (**elem).clone()));
      collect_key_templates(elem, out, depth + 1);
    },
    TypeData::Array(elem) | TypeData::Promise(elem) => collect_key_templates(elem, out, depth + 1),
    TypeData::Tuple(parts) | TypeData::Union(parts) =>
      for part in parts {
        collect_key_templates(part, out, depth + 1);
      },
    TypeData::Nominal { args, .. } =>
      for arg in args {
        collect_key_templates(arg, out, depth + 1);
      },
    TypeData::Record { fields, .. } =>
      for (_, field) in fields {
        collect_key_templates(field, out, depth + 1);
      },
    TypeData::Function { params, ret, .. } => {
      for param in params {
        collect_key_templates(param, out, depth + 1);
      }
      collect_key_templates(ret, out, depth + 1);
    },
    _ => {},
  }
}

/// Collects the generic parameters mentioned anywhere in `ty`.
fn collect_params(ty: &Type, out: &mut BTreeSet<(String, u32, String)>, depth: usize) {
  if depth > MAX_KEY_DEPTH {
    return;
  }
  match ty.data() {
    TypeData::Param { owner, index, name } => {
      out.insert((owner.clone(), *index, name.clone()));
    },
    TypeData::Array(elem) | TypeData::Set(elem) | TypeData::Promise(elem) =>
      collect_params(elem, out, depth + 1),
    TypeData::Map(key, value) => {
      collect_params(key, out, depth + 1);
      collect_params(value, out, depth + 1);
    },
    TypeData::Tuple(parts) | TypeData::Union(parts) =>
      for part in parts {
        collect_params(part, out, depth + 1);
      },
    TypeData::Nominal { args, .. } =>
      for arg in args {
        collect_params(arg, out, depth + 1);
      },
    TypeData::Record { fields, .. } =>
      for (_, field) in fields {
        collect_params(field, out, depth + 1);
      },
    TypeData::Function { params, ret, .. } => {
      for param in params {
        collect_params(param, out, depth + 1);
      }
      collect_params(ret, out, depth + 1);
    },
    _ => {},
  }
}

/// Replaces the parameters in `map` throughout `ty`.
fn substitute_params(ty: &Type, map: &BTreeMap<(String, u32), Type>, depth: usize) -> Type {
  if depth > MAX_KEY_DEPTH {
    return ty.clone();
  }
  match ty.data().clone() {
    TypeData::Param { owner, index, .. } => map
      .get(&(owner, index))
      .cloned()
      .unwrap_or_else(|| ty.clone()),
    TypeData::Array(elem) => Type::array(substitute_params(&elem, map, depth + 1)),
    TypeData::Set(elem) => Type::set(substitute_params(&elem, map, depth + 1)),
    TypeData::Promise(elem) => Type::promise(substitute_params(&elem, map, depth + 1)),
    TypeData::Map(key, value) => Type::map(
      substitute_params(&key, map, depth + 1),
      substitute_params(&value, map, depth + 1),
    ),
    TypeData::Tuple(parts) => Type::tuple(
      parts
        .iter()
        .map(|p| substitute_params(p, map, depth + 1))
        .collect(),
    ),
    TypeData::Union(parts) => Type::new(TypeData::Union(
      parts
        .iter()
        .map(|p| substitute_params(p, map, depth + 1))
        .collect(),
    )),
    TypeData::Nominal { decl, name, args } => Type::new(TypeData::Nominal {
      decl,
      name,
      args: args
        .iter()
        .map(|a| substitute_params(a, map, depth + 1))
        .collect(),
    }),
    TypeData::Record { fields, tail } => Type::new(TypeData::Record {
      fields: fields
        .into_iter()
        .map(|(name, field)| (name, substitute_params(&field, map, depth + 1)))
        .collect(),
      tail,
    }),
    TypeData::Function {
      params,
      ret,
      effects,
    } => Type::function_with_effects(
      params
        .iter()
        .map(|p| substitute_params(p, map, depth + 1))
        .collect(),
      substitute_params(&ret, map, depth + 1),
      effects,
    ),
    other => Type::new(other),
  }
}

/// Records how `pattern`'s parameters were instantiated in
/// `actual`, walking both types in parallel.
fn match_params(
  pattern: &Type,
  actual: &Type,
  map: &mut BTreeMap<(String, u32), Type>,
  depth: usize,
) {
  if depth > MAX_KEY_DEPTH {
    return;
  }
  match (pattern.data(), actual.data()) {
    (TypeData::Param { owner, index, .. }, _) => {
      map
        .entry((owner.clone(), *index))
        .or_insert_with(|| actual.clone());
    },
    (TypeData::Array(a), TypeData::Array(b))
    | (TypeData::Set(a), TypeData::Set(b))
    | (TypeData::Promise(a), TypeData::Promise(b)) => {
      match_params(a, b, map, depth + 1);
    },
    (TypeData::Map(ak, av), TypeData::Map(bk, bv)) => {
      match_params(ak, bk, map, depth + 1);
      match_params(av, bv, map, depth + 1);
    },
    (TypeData::Tuple(a), TypeData::Tuple(b))
    | (TypeData::Union(a), TypeData::Union(b))
    | (TypeData::Nominal { args: a, .. }, TypeData::Nominal { args: b, .. }) => {
      for (x, y) in a.iter().zip(b) {
        match_params(x, y, map, depth + 1);
      }
    },
    (TypeData::Record { fields: a, .. }, TypeData::Record { fields: b, .. }) => {
      for ((_, x), (_, y)) in a.iter().zip(b) {
        match_params(x, y, map, depth + 1);
      }
    },
    (
      TypeData::Function {
        params: a, ret: ar, ..
      },
      TypeData::Function {
        params: b, ret: br, ..
      },
    ) => {
      for (x, y) in a.iter().zip(b) {
        match_params(x, y, map, depth + 1);
      }
      match_params(ar, br, map, depth + 1);
    },
    _ => {},
  }
}
