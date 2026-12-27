use std::collections::BTreeSet;

use super::{
  AliasTarget,
  Db,
  DeclKey,
  EnumVariants,
  FieldSig,
  IssueAt,
  Item,
  ItemId,
  LowerCtx,
  Package,
  SourceFile,
  StructFields,
  Type,
  TypeData,
  TypeIssue,
  VariantSig,
  dedup_issues,
  generic_map,
  lower_decl_fields,
  owner_key,
  togi_hir,
};

/// Lowers the fields of the `struct` item `item` in `file`.
#[salsa::tracked(returns(clone))]
pub fn struct_fields(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> StructFields {
  let tree = togi_hir::module_item_tree(db, file);
  let Some(Item::Struct(struct_item)) = item.get(&tree) else {
    return StructFields::default();
  };
  let struct_item = struct_item.clone();
  let mut result = lower_decl_fields(db, package, file, &tree, &struct_item);
  if struct_item.derives.default {
    let decl = DeclKey::new(file.path(db).to_owned(), struct_item.name.clone());
    let field_tys: Vec<Type> = result.fields.iter().map(|field| field.ty.clone()).collect();
    result.issues.extend(default_derive_issues(
      db,
      package,
      &struct_item.name,
      &decl,
      &field_tys,
    ));
    dedup_issues(&mut result.issues);
  }
  result
}

/// Lowers the variants of the `enum` item `item` in `file`.
#[salsa::tracked(returns(clone))]
pub fn enum_variants(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> EnumVariants {
  let tree = togi_hir::module_item_tree(db, file);
  let Some(Item::Enum(enum_item)) = item.get(&tree) else {
    return EnumVariants::default();
  };
  let enum_item = enum_item.clone();
  let path = file.path(db).to_owned();
  let owner = owner_key(&path, &enum_item.name);
  let mut ctx = LowerCtx::new(
    db,
    package,
    file,
    &tree,
    generic_map(&owner, &enum_item.generic_params),
  );
  let mut variants = Vec::new();
  for variant in &enum_item.variants {
    let mut fields = Vec::new();
    for field in &variant.fields {
      fields.push(FieldSig {
        name: field.name.clone(),
        ty: ctx.lower(&tree, file, field.ty, false),
      });
    }
    variants.push(VariantSig {
      name: variant.name.clone(),
      fields,
    });
  }
  let mut issues = ctx.issues.clone();
  dedup_issues(&mut issues);
  let mut result = EnumVariants {
    name: enum_item.name.clone(),
    tag: enum_item.tag.clone(),
    generic_params: enum_item.generic_params.clone(),
    owner,
    variants,
    issues,
  };
  if enum_item.derives.default {
    // The derived enum default constructs the first variant, so only
    // its fields need a sound default.
    let field_tys: Vec<Type> = result.variants.first().map_or_else(Vec::new, |variant| {
      variant
        .fields
        .iter()
        .map(|field| field.ty.clone())
        .collect()
    });
    let decl = DeclKey::new(path, enum_item.name.clone());
    result.issues.extend(default_derive_issues(
      db,
      package,
      &enum_item.name,
      &decl,
      &field_tys,
    ));
    dedup_issues(&mut result.issues);
  }
  result
}

/// Lowers (expands) the `type` alias `item` in `file`.
#[salsa::tracked(returns(clone))]
pub fn type_alias_target(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> AliasTarget {
  let tree = togi_hir::module_item_tree(db, file);
  let Some(Item::TypeAlias(alias_item)) = item.get(&tree) else {
    return AliasTarget::default();
  };
  let alias_item = alias_item.clone();
  let path = file.path(db).to_owned();
  let owner = owner_key(&path, &alias_item.name);
  let mut ctx = LowerCtx::new(
    db,
    package,
    file,
    &tree,
    generic_map(&owner, &alias_item.generic_params),
  );
  // The alias itself is on the visited stack, so `type A = A` (and
  // longer cycles back to it) is caught here.
  ctx
    .visited
    .push(DeclKey::new(path, alias_item.name.clone()));
  let ty = ctx.lower(&tree, file, alias_item.ty, false);
  let mut issues = ctx.issues.clone();
  dedup_issues(&mut issues);
  AliasTarget {
    name: alias_item.name.clone(),
    generic_params: alias_item.generic_params,
    owner,
    ty: Some(ty),
    issues,
  }
}

/// The signature of a `#[derive(Default)]` function (ADR-0009):
/// `fn() -> Type`, pure.
#[must_use]
pub fn derived_default_type(nominal: Type) -> Type {
  Type::function(Vec::new(), nominal)
}

/// The signature of a `#[derive(Hash)]` function (ADR-0009):
/// `fn(Type) -> Int`, pure.
#[must_use]
pub fn derived_hash_type(nominal: Type) -> Type {
  Type::function(vec![nominal], Type::int())
}

/// Compile-time validation of `#[derive(Default)]` field types
/// (ADR-0009): the generated default must be a sound value of the
/// declared field type, never an emitted `undefined` for a
/// non-`Option` field. Diagnostics ride the `struct_fields` /
/// `enum_variants` issues, like the codec validation in
/// `infer::contracts`.
fn default_derive_issues(
  db: &dyn Db,
  package: Package,
  owner: &str,
  decl: &DeclKey,
  field_tys: &[Type],
) -> Vec<TypeIssue> {
  let mut messages = Vec::new();
  let mut visited = BTreeSet::from([decl.clone()]);
  for ty in field_tys {
    validate_default_ty(db, package, ty, owner, &mut visited, 0, &mut messages);
  }
  messages.sort();
  messages.dedup();
  messages
    .into_iter()
    .map(|message| TypeIssue::new("togi/unsupported-derive", message, IssueAt::Item))
    .collect()
}

#[allow(
  clippy::too_many_arguments,
  reason = "the validation context threaded through the recursion"
)]
fn validate_default_ty(
  db: &dyn Db,
  package: Package,
  ty: &Type,
  owner: &str,
  visited: &mut BTreeSet<DeclKey>,
  depth: usize,
  out: &mut Vec<String>,
) {
  if depth > 64 {
    return;
  }
  let unsupported = |what: String, out: &mut Vec<String>| {
    out.push(format!(
      "`{owner}` derives `Default` but its field type includes {what}, which has no sound default value"
    ));
  };
  match ty.data() {
    // Empty collections are sound defaults regardless of element type.
    TypeData::Unit
    | TypeData::Bool
    | TypeData::Number
    | TypeData::Int
    | TypeData::BigInt
    | TypeData::Str
    | TypeData::Literal(_)
    | TypeData::Array(_)
    | TypeData::Set(_)
    | TypeData::Map(..) => {},
    TypeData::Tuple(elems) =>
      for elem in elems {
        validate_default_ty(db, package, elem, owner, visited, depth + 1, out);
      },
    TypeData::Record { fields, .. } =>
      for (_, field_ty) in fields {
        validate_default_ty(db, package, field_ty, owner, visited, depth + 1, out);
      },
    TypeData::Union(members) =>
      if let Some(first) = members.first() {
        validate_default_ty(db, package, first, owner, visited, depth + 1, out);
      } else {
        unsupported("an empty union".to_owned(), out);
      },
    TypeData::Param { name, .. } => {
      out.push(format!(
        "`{owner}` derives `Default` but its field type includes the uninstantiated generic parameter `{name}`, which has no sound default value"
      ));
    },
    TypeData::Function { .. } => unsupported("a function type".to_owned(), out),
    TypeData::Nominal { decl, args, .. } => {
      if decl.module == "core" && decl.name == "Option" {
        // `None` (`undefined`) is a sound `Option<T>` default.
      } else if decl.module == "core" {
        unsupported(format!("`{ty}`"), out);
      } else if visited.contains(decl) {
        out.push(format!(
          "`{owner}` derives `Default` but its field type `{ty}` is recursive through `Default`, so its default value would not terminate"
        ));
      } else if !decl_derives_default(db, package, decl) {
        out.push(format!(
          "`{owner}` derives `Default` but its field type `{ty}` does not derive `Default`"
        ));
      } else if let Some(field_tys) = default_field_types_of(db, package, decl, args) {
        visited.insert(decl.clone());
        for field_ty in &field_tys {
          validate_default_ty(db, package, field_ty, owner, visited, depth + 1, out);
        }
        visited.remove(decl);
      }
    },
    TypeData::Never
    | TypeData::Unknown
    | TypeData::Extern
    | TypeData::Promise(_)
    | TypeData::Var(_) => unsupported(format!("`{ty}`"), out),
  }
}

/// Whether the declaration `decl` derives `Default`.
fn decl_derives_default(db: &dyn Db, package: Package, decl: &DeclKey) -> bool {
  let Some(file) = togi_db::package_file(db, package, decl.module.clone()) else {
    return false;
  };
  let tree = togi_hir::module_item_tree(db, file);
  tree.items.iter().any(|item| match item {
    Item::Struct(item) => item.name == decl.name && item.derives.default,
    Item::Enum(item) => item.name == decl.name && item.derives.default,
    _ => false,
  })
}

/// The field types a derived `Default` for `decl` constructs: a
/// struct's fields, or an enum's first variant's fields, with generic
/// arguments substituted. Lowered directly (not through the
/// `struct_fields`/`enum_variants` queries) so validating a recursive
/// chain cannot re-enter a query already being computed.
fn default_field_types_of(
  db: &dyn Db,
  package: Package,
  decl: &DeclKey,
  args: &[Type],
) -> Option<Vec<Type>> {
  let file = togi_db::package_file(db, package, decl.module.clone())?;
  let tree = togi_hir::module_item_tree(db, file);
  for item in &tree.items {
    match item {
      Item::Struct(item) if item.name == decl.name => {
        let fields = lower_decl_fields(db, package, file, &tree, item);
        return Some(
          fields
            .fields
            .iter()
            .map(|field| substitute_type_params(&field.ty, &item.generic_params, args, 0))
            .collect(),
        );
      },
      Item::Enum(item) if item.name == decl.name => {
        let variant = item.variants.first()?;
        let owner = owner_key(&decl.module, &item.name);
        let mut ctx = LowerCtx::new(
          db,
          package,
          file,
          &tree,
          generic_map(&owner, &item.generic_params),
        );
        return Some(
          variant
            .fields
            .iter()
            .map(|field| {
              let ty = ctx.lower(&tree, file, field.ty, false);
              substitute_type_params(&ty, &item.generic_params, args, 0)
            })
            .collect(),
        );
      },
      _ => {},
    }
  }
  None
}

/// `ty` with each generic parameter in `params` replaced by the
/// matching entry of `args` (by name, falling back to position).
pub fn substitute_type_params(ty: &Type, params: &[String], args: &[Type], depth: usize) -> Type {
  if depth > 64 {
    return ty.clone();
  }
  let inner = |t: &Type| substitute_type_params(t, params, args, depth + 1);
  match ty.data() {
    TypeData::Param { index, name, .. } => params
      .iter()
      .position(|param| param == name)
      .or_else(|| usize::try_from(*index).ok().filter(|i| *i < params.len()))
      .and_then(|position| args.get(position))
      .cloned()
      .unwrap_or_else(|| ty.clone()),
    TypeData::Array(elem) => Type::array(inner(elem)),
    TypeData::Set(elem) => Type::set(inner(elem)),
    TypeData::Promise(elem) => Type::new(TypeData::Promise(Box::new(inner(elem)))),
    TypeData::Map(key, value) => Type::map(inner(key), inner(value)),
    TypeData::Tuple(elems) => Type::tuple(elems.iter().map(inner).collect()),
    TypeData::Nominal {
      decl,
      args: nominal_args,
      ..
    } => Type::nominal(decl.clone(), nominal_args.iter().map(inner).collect()),
    TypeData::Record { fields, tail } => Type::new(TypeData::Record {
      fields: fields
        .iter()
        .map(|(name, field_ty)| (name.clone(), inner(field_ty)))
        .collect(),
      tail: *tail,
    }),
    TypeData::Union(members) => Type::new(TypeData::Union(members.iter().map(inner).collect())),
    TypeData::Function {
      params: fn_params,
      ret,
      effects,
    } => Type::new(TypeData::Function {
      params: fn_params.iter().map(inner).collect(),
      ret: Box::new(inner(ret)),
      effects: effects.clone(),
    }),
    _ => ty.clone(),
  }
}
