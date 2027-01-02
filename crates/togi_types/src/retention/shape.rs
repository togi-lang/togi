//! What a type says about sharing: which values cannot be shared at
//! all, and where a path walks back into a type it came from.

use togi_db::{Db, Package};

use super::path::{PathStep, ValuePath};
use crate::{
  signatures::{DeclKind, enum_variants, local_decl, struct_fields, substitute_type_params},
  ty::{DeclKey, Type, TypeData},
};

/// How many wrappers (`Option`, `Promise`, newtype structs) are looked
/// through at one place.
const MAX_WRAPPERS: usize = 16;

/// The fields of a declared type: `(variant, runtime key, type)`.
struct Decl {
  is_enum: bool,
  /// One entry per struct (exactly one) or enum variant.
  variants: Vec<Vec<(String, Type)>>,
  /// The payload of a one-field struct, whose runtime value it is.
  newtype: Option<Type>,
}

fn declaration(db: &dyn Db, package: Package, key: &DeclKey, args: &[Type]) -> Option<Decl> {
  let file = togi_db::package_file(db, package, key.module.clone())?;
  let tree = togi_hir::module_item_tree(db, file);
  let origin = local_decl(tree, file, &key.name)?;
  let keyed = |fields: &[crate::signatures::FieldSig], generics: &[String], single: &str| {
    let bare = fields.len() == 1 && fields[0].name.is_none();
    fields
      .iter()
      .enumerate()
      .map(|(index, field)| {
        let key = field.name.clone().unwrap_or_else(|| {
          if bare {
            single.to_owned()
          } else {
            index.to_string()
          }
        });
        (key, substitute_type_params(&field.ty, generics, args, 0))
      })
      .collect::<Vec<_>>()
  };
  match origin.kind {
    DeclKind::Struct => {
      let decl = struct_fields(db, package, file, origin.item);
      let fields = keyed(&decl.fields, &decl.generic_params, "value");
      let newtype =
        (decl.fields.len() == 1 && decl.fields[0].name.is_none()).then(|| fields[0].1.clone());
      Some(Decl {
        is_enum: false,
        variants: vec![fields],
        newtype,
      })
    },
    DeclKind::Enum => {
      let decl = enum_variants(db, package, file, origin.item);
      Some(Decl {
        is_enum: true,
        variants: decl
          .variants
          .iter()
          .map(|variant| keyed(&variant.fields, &decl.generic_params, "value"))
          .collect(),
        newtype: None,
      })
    },
    _ => None,
  }
}

/// `ty` without the wrappers that have no runtime value of their own,
/// one entry per union member. Declared types met on the way are added
/// to `decls`.
fn unwrap(db: &dyn Db, package: Package, ty: &Type, decls: &mut Vec<DeclKey>) -> Vec<Type> {
  let mut out = Vec::new();
  let mut pending = vec![(ty.clone(), 0_usize)];
  while let Some((ty, depth)) = pending.pop() {
    if depth > MAX_WRAPPERS {
      out.push(Type::unknown());
      continue;
    }
    if let Some(inner) = ty.option_inner() {
      pending.push((inner, depth + 1));
      continue;
    }
    match ty.data() {
      TypeData::Promise(inner) => pending.push(((**inner).clone(), depth + 1)),
      TypeData::Union(members) =>
        pending.extend(members.iter().map(|member| (member.clone(), depth + 1))),
      TypeData::Nominal { decl, args, .. } if decl.module != "core" => {
        decls.push(decl.clone());
        match declaration(db, package, decl, args).and_then(|decl| decl.newtype) {
          Some(payload) => pending.push((payload, depth + 1)),
          None => out.push(ty),
        }
      },
      _ => out.push(ty),
    }
  }
  out
}

/// Whether `ty` is a one-field unnamed newtype struct: its runtime
/// value is its payload, so `.0` on it is a transparent (zero-step)
/// projection, never an element step.
pub(super) fn is_newtype_struct(db: &dyn Db, package: Package, ty: &Type) -> bool {
  match ty.data() {
    TypeData::Nominal { decl, args, .. } if decl.module != "core" =>
      declaration(db, package, decl, args)
        .is_some_and(|decl| !decl.is_enum && decl.newtype.is_some()),
    _ => false,
  }
}

/// Whether a value of this type is an immutable JavaScript primitive,
/// which nobody can write through and which therefore is never shared.
pub(super) fn is_primitive(db: &dyn Db, package: Package, ty: &Type) -> bool {
  unwrap(db, package, ty, &mut Vec::new())
    .iter()
    .all(|ty| match ty.data() {
      TypeData::Never
      | TypeData::Unit
      | TypeData::Bool
      | TypeData::Number
      | TypeData::Int
      | TypeData::BigInt
      | TypeData::Str
      | TypeData::Literal(_) => true,
      // An enum without data is a string.
      TypeData::Nominal { decl, args, .. } if decl.module != "core" =>
        declaration(db, package, decl, args)
          .is_some_and(|decl| decl.is_enum && decl.variants.iter().all(Vec::is_empty)),
      _ => false,
    })
}

/// Whether others may write the fields and elements of a value of this
/// type: a value read out of it may be anything they stored.
pub(super) fn is_reference(db: &dyn Db, package: Package, ty: &Type) -> bool {
  unwrap(db, package, ty, &mut Vec::new())
    .iter()
    .any(|ty| match ty.data() {
      TypeData::Extern | TypeData::Unknown | TypeData::Var(_) | TypeData::Param { .. } => true,
      TypeData::Nominal { decl, args, .. } =>
        if decl.module == "core" {
          decl.name != "Result"
        } else {
          declaration(db, package, decl, args).is_none()
        },
      _ => false,
    })
}

/// The types one step below `ty` may have; empty when not known.
fn step_types(db: &dyn Db, package: Package, ty: &Type, step: &PathStep) -> Vec<Type> {
  let wanted = |key: &str| match step {
    PathStep::Element => true,
    PathStep::Field(name) => name == key,
  };
  match ty.data() {
    TypeData::Array(elem) | TypeData::Set(elem) => vec![(**elem).clone()],
    TypeData::Map(key, value) => vec![(**key).clone(), (**value).clone()],
    TypeData::Tuple(elems) => elems.clone(),
    TypeData::Record { fields, .. } => fields
      .iter()
      .filter(|(key, _)| wanted(key))
      .map(|(_, ty)| ty.clone())
      .collect(),
    TypeData::Nominal { decl, args, .. } if decl.module == "core" => ty.result_args().map_or_else(
      || args.clone(),
      |(value, error)| {
        [("value", value), ("error", error)]
          .into_iter()
          .filter(|(key, _)| wanted(key))
          .map(|(_, ty)| ty)
          .collect()
      },
    ),
    TypeData::Nominal { decl, args, .. } =>
      declaration(db, package, decl, args).map_or_else(Vec::new, |decl| {
        decl
          .variants
          .into_iter()
          .flatten()
          .filter(|(key, _)| wanted(key))
          .map(|(_, ty)| ty)
          .collect()
      }),
    _ => Vec::new(),
  }
}

/// The fields of a record or struct value that can be shared, when it is
/// known to have no others; `None` when its fields are not known.
pub(super) fn field_names(db: &dyn Db, package: Package, ty: &Type) -> Option<Vec<String>> {
  let shareable = |fields: &mut dyn Iterator<Item = &(String, Type)>| {
    fields
      .filter(|(_, ty)| !is_primitive(db, package, ty))
      .map(|(name, _)| name.clone())
      .collect()
  };
  match ty.data() {
    TypeData::Record {
      fields,
      tail: crate::ty::RowTail::Closed,
    } => Some(shareable(&mut fields.iter())),
    TypeData::Nominal { decl, args, .. } if decl.module != "core" => {
      let decl = declaration(db, package, decl, args)?;
      (!decl.is_enum && decl.newtype.is_none())
        .then(|| shareable(&mut decl.variants.iter().flatten()))
    },
    _ => None,
  }
}

/// `path` in a value of type `ty`, cut to "everything below here" at
/// the first place whose type already occurred above it. A recursive
/// type has endlessly many paths; this keeps the ones up to its first
/// repetition.
pub(super) fn cut_recursion(
  db: &dyn Db,
  package: Package,
  ty: &Type,
  path: &ValuePath,
) -> ValuePath {
  let mut seen = Vec::new();
  let mut here = unwrap(db, package, ty, &mut seen);
  for (index, step) in path.steps.iter().enumerate() {
    let mut decls = Vec::new();
    here = here
      .iter()
      .flat_map(|ty| step_types(db, package, ty, step))
      .flat_map(|ty| unwrap(db, package, &ty, &mut decls))
      .collect();
    if index + 1 < path.steps.len() && decls.iter().any(|decl| seen.contains(decl)) {
      return ValuePath {
        steps: path.steps[..= index].to_vec(),
        below: true,
      };
    }
    seen.append(&mut decls);
  }
  path.clone()
}
