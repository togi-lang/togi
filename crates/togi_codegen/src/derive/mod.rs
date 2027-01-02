use std::collections::{BTreeMap, BTreeSet};

use togi_db::{Db, Package};
use togi_hir::{self, Item};
pub mod bounds;
pub mod decode;
pub mod default_hash;
pub mod derived;
pub mod encode;
pub mod eq;
pub mod eq_expr;
pub mod eq_helper;
pub mod inspect;
pub mod ord_helper;

use crate::{derive::eq::EqShape, emitter::is_valid_ident};

/// Every nominal declaration `ty` mentions, transitively (depth-capped
/// against cyclic shapes).
pub fn collect_nominals(ty: &togi_types::Type, out: &mut Vec<togi_types::DeclKey>, depth: usize) {
  if depth > 64 {
    return;
  }
  match ty.data() {
    togi_types::TypeData::Nominal { decl, args, .. } => {
      out.push(decl.clone());
      for arg in args {
        collect_nominals(arg, out, depth + 1);
      }
    },
    togi_types::TypeData::Array(elem)
    | togi_types::TypeData::Set(elem)
    | togi_types::TypeData::Promise(elem) => collect_nominals(elem, out, depth + 1),
    togi_types::TypeData::Map(key, value) => {
      collect_nominals(key, out, depth + 1);
      collect_nominals(value, out, depth + 1);
    },
    togi_types::TypeData::Tuple(elems) =>
      for elem in elems {
        collect_nominals(elem, out, depth + 1);
      },
    togi_types::TypeData::Function { params, ret, .. } => {
      for param in params {
        collect_nominals(param, out, depth + 1);
      }
      collect_nominals(ret, out, depth + 1);
    },
    togi_types::TypeData::Record { fields, .. } =>
      for (_, field_ty) in fields {
        collect_nominals(field_ty, out, depth + 1);
      },
    togi_types::TypeData::Union(members) =>
      for member in members {
        collect_nominals(member, out, depth + 1);
      },
    _ => {},
  }
}

/// The `#[derive(...)]` flags of the declaration `decl`, if it is a
/// `struct`/`enum` in the package.
pub fn decl_derives(
  db: &dyn Db,
  package: Package,
  decl: &togi_types::DeclKey,
) -> Option<togi_hir::DeriveFlags> {
  // A bare-package nominal (`node_modules/<pkg>`): its derives ride
  // on the `@togi` tag, and its helpers are imported from `<pkg>`.
  if let Some(specifier) = decl.module.strip_prefix("node_modules/")
    && let Some(decl_tag) = togi_types::bare_pkg_type_decl(db, package, specifier, &decl.name)
  {
    return Some(match decl_tag {
      togi_types::BarePkgTypeDecl::Struct { derives, .. }
      | togi_types::BarePkgTypeDecl::Enum { derives, .. } => derives,
    });
  }
  let file = togi_db::package_file(db, package, decl.module.clone())?;
  let tree = togi_hir::module_item_tree(db, file);
  tree.items.iter().find_map(|item| match item {
    Item::Struct(item) if item.name == decl.name => Some(item.derives),
    Item::Enum(item) if item.name == decl.name => Some(item.derives),
    _ => None,
  })
}

/// `ty` with each generic parameter of a declaration replaced by the
/// corresponding type argument (matched by parameter name, falling
/// back to position), recursively. Used to instantiate
/// `#[derive(Eq)]` field types at a use site.
pub fn substitute_type_params(
  ty: &togi_types::Type,
  params: &[String],
  args: &[togi_types::Type],
  depth: usize,
) -> togi_types::Type {
  use togi_types::TypeData;
  if depth > 64 {
    return ty.clone();
  }
  let inner = |t: &togi_types::Type| substitute_type_params(t, params, args, depth + 1);
  match ty.data() {
    TypeData::Param { index, name, .. } => {
      let by_name = params.iter().position(|param| param == name);
      let by_index = usize::try_from(*index).ok().filter(|i| *i < params.len());
      by_name
        .or(by_index)
        .and_then(|position| args.get(position))
        .cloned()
        .unwrap_or_else(|| ty.clone())
    },
    TypeData::Array(elem) => togi_types::Type::array(inner(elem)),
    TypeData::Set(elem) => togi_types::Type::set(inner(elem)),
    TypeData::Promise(elem) => togi_types::Type::promise(inner(elem)),
    TypeData::Map(key, value) => togi_types::Type::map(inner(key), inner(value)),
    TypeData::Tuple(elems) => togi_types::Type::tuple(elems.iter().map(inner).collect()),
    TypeData::Nominal {
      decl,
      args: nominal_args,
      ..
    } => togi_types::Type::nominal(decl.clone(), nominal_args.iter().map(inner).collect()),
    TypeData::Record { fields, tail } => togi_types::Type::new(TypeData::Record {
      fields: fields
        .iter()
        .map(|(name, field_ty)| (name.clone(), inner(field_ty)))
        .collect(),
      tail: *tail,
    }),
    TypeData::Union(members) =>
      togi_types::Type::new(TypeData::Union(members.iter().map(inner).collect())),
    TypeData::Function {
      params: fn_params,
      ret,
      effects,
    } => togi_types::Type::new(TypeData::Function {
      params: fn_params.iter().map(inner).collect(),
      ret: Box::new(inner(ret)),
      effects: effects.clone(),
    }),
    _ => ty.clone(),
  }
}

/// The [`EqShape`] of `decl` when it derives `Eq` (ADR-0009).
pub fn eq_shape_of(db: &dyn Db, package: Package, decl: &togi_types::DeclKey) -> Option<EqShape> {
  shape_of(db, package, decl, false)
}

/// The [`EqShape`] of `decl` when it derives `Ord` (built-in bounds).
pub fn ord_shape_of(db: &dyn Db, package: Package, decl: &togi_types::DeclKey) -> Option<EqShape> {
  shape_of(db, package, decl, true)
}

fn shape_of(
  db: &dyn Db,
  package: Package,
  decl: &togi_types::DeclKey,
  ord: bool,
) -> Option<EqShape> {
  let has = |flags: togi_hir::DeriveFlags| if ord { flags.ord } else { flags.eq };
  // A bare-package nominal: rebuild the shape from its `@togi` tag
  // so evidence/`==` call the producer's `Type$eq`/`Type$cmp`
  // helpers (imported from the bare specifier) instead of falling
  // back to `===`/`<`.
  if let Some(specifier) = decl.module.strip_prefix("node_modules/")
    && let Some(decl_tag) = togi_types::bare_pkg_type_decl(db, package, specifier, &decl.name)
  {
    return match decl_tag {
      togi_types::BarePkgTypeDecl::Struct {
        generics,
        derives,
        fields,
        ..
      } if has(derives) => Some(EqShape::Struct {
        generic_params: generics,
        fields: fields
          .into_iter()
          .map(|(name, ty)| (name.unwrap_or_default(), ty))
          .collect(),
      }),
      togi_types::BarePkgTypeDecl::Enum {
        tag,
        generics,
        derives,
        variants,
        ..
      } if has(derives) => Some(EqShape::Enum {
        generic_params: generics,
        tag,
        variants: variants
          .into_iter()
          .map(|(name, fields)| {
            (
              name,
              fields
                .into_iter()
                .map(|(field, ty)| (field.unwrap_or_else(|| "value".to_owned()), ty))
                .collect(),
            )
          })
          .collect(),
      }),
      _ => None,
    };
  }
  let file = togi_db::package_file(db, package, decl.module.clone())?;
  let tree = togi_hir::module_item_tree(db, file);
  for item in &tree.items {
    match item {
      Item::Struct(item) if item.name == decl.name && has(item.derives) => {
        let fields = togi_types::struct_fields(db, package, file, item.id);
        let shape_fields = fields
          .fields
          .iter()
          .map(|field| (field.name.clone().unwrap_or_default(), field.ty.clone()))
          .collect();
        return Some(EqShape::Struct {
          generic_params: item.generic_params.clone(),
          fields: shape_fields,
        });
      },
      Item::Enum(item) if item.name == decl.name && has(item.derives) => {
        let variants = togi_types::enum_variants(db, package, file, item.id);
        let shape_variants = variants
          .variants
          .iter()
          .map(|variant| {
            (
              variant.name.clone(),
              variant
                .fields
                .iter()
                .map(|field| {
                  (
                    field.name.clone().unwrap_or_else(|| "value".to_owned()),
                    field.ty.clone(),
                  )
                })
                .collect(),
            )
          })
          .collect();
        return Some(EqShape::Enum {
          generic_params: item.generic_params.clone(),
          tag: variants.tag,
          variants: shape_variants,
        });
      },
      _ => {},
    }
  }
  None
}

/// A single-quoted JavaScript string literal for `text`.
pub fn js_sq(text: &str) -> String {
  let mut out = String::from("'");
  for ch in text.chars() {
    match ch {
      '\\' => out.push_str("\\\\"),
      '\'' => out.push_str("\\'"),
      '\n' => out.push_str("\\n"),
      '\r' => out.push_str("\\r"),
      '\t' => out.push_str("\\t"),
      other => out.push(other),
    }
  }
  out.push('\'');
  out
}

/// The object-literal key spelling for `name`: bare when it is a valid
/// identifier, a string literal otherwise. `__proto__` is always a
/// computed key: as a bare (or plain string) object-literal key it
/// would set the prototype instead of creating the field.
pub fn js_key(name: &str) -> String {
  if name == "__proto__" {
    "['__proto__']".to_owned()
  } else if is_valid_ident(name) {
    name.to_owned()
  } else {
    js_sq(name)
  }
}

/// `{expr}.{name}` for a valid identifier, else
/// `{expr}[{js_sq(name)}]` for a quoted key such as `'content-type'`.
pub fn js_prop(expr: &str, name: &str) -> String {
  if is_valid_ident(name) {
    format!("{expr}.{name}")
  } else {
    format!("{expr}[{}]", js_sq(name))
  }
}

/// Cross-module helper imports for one emitted module, allocating
/// the local binding each `(module, exported)` pair is referenced
/// by. Two modules may declare same-named types (`a.tg` and `b.tg`
/// both deriving `Eq` on `Point`), so the first import of a name
/// keeps it plain (`Point$eq`) and each later distinct import that
/// would collide gets a deterministic suffix (`Point$eq_2`, …) in
/// encounter order. One registry is shared by the AST emitter and
/// the string-generated derived helpers so both agree on the alias
/// for a pair, and [`Self::reserve`] pre-claims names this module
/// declares itself (its own derived helpers) so an import never
/// shadows them.
#[derive(Default)]
pub struct HelperImports {
  /// `(declaring module, exported name)` → local binding.
  aliases: BTreeMap<(String, String), String>,
  /// Local names already bound in this module (reserved locals and
  /// allocated aliases).
  taken: BTreeSet<String>,
}

impl HelperImports {
  /// Marks `local` bound in this module without importing it, so a
  /// later import alias skips it.
  pub fn reserve(&mut self, local: &str) {
    self.taken.insert(local.to_owned());
  }

  /// The local binding for `exported` imported from `module`,
  /// allocating the plain name or the next free `<name>_<n>` suffix
  /// on first use and returning the same binding thereafter.
  pub fn import_name(&mut self, module: &str, exported: &str) -> String {
    let key = (module.to_owned(), exported.to_owned());
    if let Some(local) = self.aliases.get(&key) {
      return local.clone();
    }
    let mut local = exported.to_owned();
    if self.taken.contains(&local) {
      let mut suffix = 2_usize;
      loop {
        let candidate = format!("{exported}_{suffix}");
        if !self.taken.contains(&candidate) {
          local = candidate;
          break;
        }
        suffix += 1;
      }
    }
    self.taken.insert(local.clone());
    self.aliases.insert(key, local.clone());
    local
  }

  /// Imports grouped by declaring module as `(exported, local)`
  /// pairs, in module-then-exported order.
  pub fn by_module(&self) -> BTreeMap<String, Vec<(String, String)>> {
    let mut grouped: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for ((module, exported), local) in &self.aliases {
      grouped
        .entry(module.clone())
        .or_default()
        .push((exported.clone(), local.clone()));
    }
    grouped
  }
}

/// Registers (when cross-module) and returns the local JavaScript
/// name of a derived function `kind` on `decl` (`Type$encode`, …):
/// the plain name for a same-module declaration, otherwise the
/// binding `imports` allocates for the import (see
/// [`HelperImports`]).
pub fn derived_js_name(
  decl: &togi_types::DeclKey,
  kind: &str,
  current: &str,
  imports: &mut HelperImports,
) -> String {
  let js_name = format!("{}${kind}", decl.name);
  if decl.module == current {
    js_name
  } else {
    imports.import_name(&decl.module, &js_name)
  }
}

/// Whether `decl` derives the trait `kind` (`encode`/`decode`/`inspect`).
pub fn decl_derives_kind(
  db: &dyn Db,
  package: Package,
  decl: &togi_types::DeclKey,
  kind: &str,
) -> bool {
  decl_derives(db, package, decl).is_some_and(|flags| match kind {
    "encode" => flags.encode,
    "decode" => flags.decode,
    "inspect" => flags.inspect,
    "default" => flags.default,
    "hash" => flags.hash,
    "cmp" | "ord" => flags.ord,
    _ => false,
  })
}

#[cfg(test)]
mod tests {
  use super::{HelperImports, js_key, js_prop};

  #[test]
  fn helper_imports_alias_later_same_named_imports() {
    let mut imports = HelperImports::default();
    // A locally declared helper claims the plain name first.
    imports.reserve("Point$eq");
    assert_eq!(imports.import_name("a.tg", "Point$eq"), "Point$eq_2");
    // The same pair keeps its binding; a later module suffixes again,
    // skipping names already taken (including a real `Point$eq_3`).
    assert_eq!(imports.import_name("a.tg", "Point$eq"), "Point$eq_2");
    assert_eq!(imports.import_name("b.tg", "Point$eq"), "Point$eq_3");
    assert_eq!(imports.import_name("c.tg", "Point$eq_3"), "Point$eq_3_2");
    assert_eq!(imports.import_name("b.tg", "Point$hash"), "Point$hash");
  }

  #[test]
  fn js_prop_spells_dot_and_computed_access() {
    assert_eq!(js_prop("value", "name"), "value.name");
    assert_eq!(js_prop("raw", "content-type"), "raw['content-type']");
    assert_eq!(
      js_prop("value.headers", "x-count"),
      "value.headers['x-count']"
    );
  }

  #[test]
  fn js_key_computes_proto() {
    assert_eq!(js_key("name"), "name");
    assert_eq!(js_key("__proto__"), "['__proto__']");
  }
}
