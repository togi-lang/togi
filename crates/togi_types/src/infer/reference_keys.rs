//! `togi/reference-key` (ADR-0025): `Map` and `Set` keys, and the elements
//! `Array`'s search methods look for, must be values that JavaScript compares
//! the way togi's `==` does.
//!
//! A `Map<K, _>` or `Set<K>` is checked where the program writes the type,
//! where an expression produces the collection, and where a key-taking method
//! is used. All three read finished types: an `Unknown` key is a type that
//! inference did not determine (or an error already reported), so it is
//! never reported here.

use std::collections::BTreeSet;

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
  struct_fields,
};

/// How deep a key type is followed through newtypes, unions and `Option`s.
const MAX_KEY_DEPTH: usize = 64;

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
      "`{key}` cannot be a `{collection}` key: {reason}; use a string that identifies the value as the key, such as `'{{p.x}},{{p.y}}'`"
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
