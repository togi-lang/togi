use super::{
  BTreeSet,
  Db,
  DeclKey,
  ImportBindingKind,
  Item,
  ItemId,
  ModuleItemTree,
  Package,
  SourceFile,
  togi_hir,
};

/// What kind of type declaration an origin lookup found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclKind {
  /// A `struct`.
  Struct,
  /// An `enum`.
  Enum,
  /// A `type` alias.
  Alias,
  /// An `effect` declaration.
  Effect,
  /// An effect alias (`effect App = …`).
  EffectAlias,
}

/// A type declaration traced to its origin: declaring file, item and kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclOrigin {
  /// The declaring module.
  pub file: SourceFile,
  /// The declaration item in that module.
  pub item: ItemId,
  /// What kind of declaration it is.
  pub kind: DeclKind,
}

/// The declaration key of an origin (declaring path + declared name).
#[must_use]
pub fn decl_key_of(db: &dyn Db, origin: DeclOrigin) -> DeclKey {
  let tree = togi_hir::module_item_tree(db, origin.file);
  let name = match origin.item.get(tree) {
    Some(Item::Struct(item)) => item.name.clone(),
    Some(Item::Enum(item)) => item.name.clone(),
    Some(Item::TypeAlias(item)) => item.name.clone(),
    Some(Item::Effect(item)) => item.name.clone(),
    Some(Item::EffectAlias(item)) => item.name.clone(),
    _ => String::new(),
  };
  DeclKey::new(origin.file.path(db).to_owned(), name)
}

/// Finds the type declaration named `name` in `file`'s own item tree.
#[must_use]
pub fn local_decl(tree: &ModuleItemTree, file: SourceFile, name: &str) -> Option<DeclOrigin> {
  for item in &tree.items {
    let origin = match item {
      Item::Struct(item) if item.name == name => Some(DeclOrigin {
        file,
        item: item.id,
        kind: DeclKind::Struct,
      }),
      Item::Enum(item) if item.name == name => Some(DeclOrigin {
        file,
        item: item.id,
        kind: DeclKind::Enum,
      }),
      Item::TypeAlias(item) if item.name == name => Some(DeclOrigin {
        file,
        item: item.id,
        kind: DeclKind::Alias,
      }),
      Item::Effect(item) if item.name == name => Some(DeclOrigin {
        file,
        item: item.id,
        kind: DeclKind::Effect,
      }),
      Item::EffectAlias(item) if item.name == name => Some(DeclOrigin {
        file,
        item: item.id,
        kind: DeclKind::EffectAlias,
      }),
      _ => None,
    };
    if origin.is_some() {
      return origin;
    }
  }
  None
}

/// The module a relative togi `specifier` written in `from_path` names.
#[must_use]
pub fn target_module(
  db: &dyn Db,
  package: Package,
  from_path: &str,
  specifier: &str,
) -> Option<SourceFile> {
  let rel = togi_hir::resolve_togi_specifier(from_path, specifier)?;
  togi_db::package_file(db, package, rel)
}

/// The origin declaration of a name `module` exports as `exported`,
/// traced through local exports, re-exports and `export *` chains.
/// Mirrors name resolution's trace (position-free trees only).
#[must_use]
pub fn export_origin(
  db: &dyn Db,
  package: Package,
  module: SourceFile,
  exported: &str,
  visited: &mut BTreeSet<(String, String)>,
) -> Option<(SourceFile, String)> {
  let path = module.path(db).to_owned();
  if !visited.insert((path.clone(), exported.to_owned())) {
    return Some((module, exported.to_owned()));
  }
  let tree = togi_hir::module_item_tree(db, module);
  for item in &tree.items {
    match item {
      Item::Function(item) if item.exported && !item.is_method() && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::Struct(item) if item.exported && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::Enum(item) if item.exported && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::TypeAlias(item) if item.exported && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::Effect(item)
        if item.exported
          && (item.name == exported || item.operations.iter().any(|op| op.name == exported)) =>
      {
        return Some((module, exported.to_owned()));
      },
      Item::EffectAlias(item) if item.exported && item.name == exported => {
        return Some((module, exported.to_owned()));
      },
      Item::ExportDefault(_) if exported == "default" => {
        return Some((module, exported.to_owned()));
      },
      Item::ExportAll(item) if item.name.as_deref() == Some(exported) => {
        return Some((module, exported.to_owned()));
      },
      Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          if specifier.exported() != exported {
            continue;
          }
          return match &item.source {
            None =>
              if let Some((import_item, binding)) = import_binding(tree, &specifier.name) {
                if binding.kind == ImportBindingKind::Namespace {
                  Some((module, specifier.name.clone()))
                } else {
                  target_module(db, package, &path, import_item.source.as_deref()?)
                    .and_then(|target| {
                      export_origin(db, package, target, &binding.imported, visited)
                    })
                    .or_else(|| Some((module, specifier.name.clone())))
                }
              } else {
                Some((module, specifier.name.clone()))
              },
            Some(source) => target_module(db, package, &path, source)
              .and_then(|target| export_origin(db, package, target, &specifier.name, visited))
              .or_else(|| Some((module, exported.to_owned()))),
          };
        },
      _ => {},
    }
  }
  for item in &tree.items {
    if let Item::ExportAll(item) = item
      && item.name.is_none()
      && let Some(source) = &item.source
      && let Some(target) = target_module(db, package, &path, source)
      && togi_hir::module_exports(db, package, target).exports(exported)
      && let Some(origin) = export_origin(db, package, target, exported, visited)
    {
      return Some(origin);
    }
  }
  None
}

/// The module a namespace export `exported` of `module` stands for.
#[must_use]
pub fn namespace_export_target(
  db: &dyn Db,
  package: Package,
  module: SourceFile,
  exported: &str,
  visited: &mut BTreeSet<(String, String)>,
) -> Option<SourceFile> {
  let path = module.path(db).to_owned();
  if !visited.insert((path.clone(), exported.to_owned())) {
    return None;
  }
  let tree = togi_hir::module_item_tree(db, module);
  for item in &tree.items {
    match item {
      Item::ExportAll(item) if item.name.as_deref() == Some(exported) => {
        return item
          .source
          .as_deref()
          .and_then(|source| target_module(db, package, &path, source));
      },
      Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          if specifier.exported() != exported {
            continue;
          }
          return match &item.source {
            None => {
              let (import_item, binding) = import_binding(tree, &specifier.name)?;
              let source = import_item.source.as_deref()?;
              let target = target_module(db, package, &path, source)?;
              if binding.kind == ImportBindingKind::Namespace {
                Some(target)
              } else {
                namespace_export_target(db, package, target, &binding.imported, visited)
              }
            },
            Some(source) => {
              let target = target_module(db, package, &path, source)?;
              namespace_export_target(db, package, target, &specifier.name, visited)
            },
          };
        },
      _ => {},
    }
  }
  for item in &tree.items {
    if let Item::ExportAll(item) = item
      && item.name.is_none()
      && let Some(source) = &item.source
      && let Some(target) = target_module(db, package, &path, source)
      && togi_hir::module_exports(db, package, target).exports(exported)
      && let Some(found) = namespace_export_target(db, package, target, exported, visited)
    {
      return Some(found);
    }
  }
  None
}

/// The import binding introducing local name `local`, with its item.
pub(super) fn import_binding<'a>(
  tree: &'a ModuleItemTree,
  local: &str,
) -> Option<(&'a togi_hir::ImportItem, &'a togi_hir::ImportBinding)> {
  for item in &tree.items {
    if let Item::Import(item) = item
      && let Some(binding) = item.bindings.iter().find(|binding| binding.local == local)
    {
      return Some((item, binding));
    }
  }
  None
}

/// Resolves what `module` exports as `exported` to a type declaration,
/// traced to its origin.
#[must_use]
pub fn resolve_exported_decl(
  db: &dyn Db,
  package: Package,
  module: SourceFile,
  exported: &str,
) -> Option<DeclOrigin> {
  let (origin_file, origin_name) =
    export_origin(db, package, module, exported, &mut BTreeSet::new())?;
  let tree = togi_hir::module_item_tree(db, origin_file);
  local_decl(tree, origin_file, &origin_name)
}

/// The module namespace import `local` in `tree` (in `file`) stands for.
#[must_use]
pub fn namespace_module(
  db: &dyn Db,
  package: Package,
  tree: &ModuleItemTree,
  file: SourceFile,
  local: &str,
) -> Option<SourceFile> {
  let (import_item, binding) = import_binding(tree, local)?;
  let path = file.path(db);
  let target = target_module(db, package, path, import_item.source.as_deref()?)?;
  if binding.kind == ImportBindingKind::Namespace {
    Some(target)
  } else {
    namespace_export_target(db, package, target, &binding.imported, &mut BTreeSet::new())
  }
}

/// Resolves a type name path (`["Shape"]`, `["shapes", "Shape"]`) used
/// in `file` to its declaration origin, if it is a togi declaration.
#[must_use]
pub fn resolve_type_path(
  db: &dyn Db,
  package: Package,
  tree: &ModuleItemTree,
  file: SourceFile,
  segments: &[String],
) -> Option<DeclOrigin> {
  match segments {
    [name] => {
      if let Some(origin) = local_decl(tree, file, name) {
        return Some(origin);
      }
      let (import_item, binding) = import_binding(tree, name)?;
      if binding.kind == ImportBindingKind::Namespace {
        return None;
      }
      let target = target_module(db, package, file.path(db), import_item.source.as_deref()?)?;
      resolve_exported_decl(db, package, target, &binding.imported)
    },
    [first, second, ..] => {
      let module = namespace_module(db, package, tree, file, first)?;
      resolve_exported_decl(db, package, module, second)
    },
    _ => None,
  }
}
