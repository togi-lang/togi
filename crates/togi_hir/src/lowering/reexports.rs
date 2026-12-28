use super::{
  BTreeSet,
  Db,
  ExportKind,
  Item,
  ItemId,
  ModuleExports,
  ModuleItemTree,
  Package,
  SourceFile,
  module_item_tree,
};

/// Reorders the root module's export lists into source order. The
/// fixpoint above adds names in the pass they become known (a name
/// re-exported from a later module arrives a pass after a local
/// declaration below it), which scrambles the documented order; the
/// ordered walk below is the order names are brought in.
/// The names `tree` exports explicitly (never through `export *`).
pub(super) fn explicit_names_of(tree: &ModuleItemTree) -> BTreeSet<String> {
  let mut explicit = BTreeSet::new();
  for item in &tree.items {
    match item {
      Item::Function(item) if item.is_exported_value(tree) => {
        explicit.insert(item.js_name());
      },
      Item::Struct(item) if item.exported => {
        explicit.insert(item.name.clone());
      },
      Item::Enum(item) if item.exported => {
        explicit.insert(item.name.clone());
      },
      Item::TypeAlias(item) if item.exported => {
        explicit.insert(item.name.clone());
      },
      Item::Effect(item) if item.exported => {
        explicit.insert(item.name.clone());
        for operation in &item.operations {
          explicit.insert(operation.name.clone());
        }
      },
      Item::EffectAlias(item) if item.exported => {
        explicit.insert(item.name.clone());
      },
      Item::ExportDefault(_) => {
        explicit.insert("default".to_owned());
      },
      Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          explicit.insert(specifier.exported().to_owned());
        },
      Item::ExportAll(item) =>
        if let Some(name) = &item.name {
          explicit.insert(name.clone());
        },
      _ => {},
    }
  }
  explicit
}

/// Appends `position`'s exported names to `out` in source order,
/// expanding stars through the modules being expanded.
pub(super) fn ordered_export_names(
  db: &dyn Db,
  modules: &[SourceFile],
  trees: &[&ModuleItemTree],
  position: usize,
  visiting: &mut BTreeSet<usize>,
  out: &mut Vec<String>,
) {
  if !visiting.insert(position) {
    return;
  }
  let Some(tree) = trees.get(position) else {
    return;
  };
  let explicit = explicit_names_of(tree);
  let from_path = modules[position].path(db).to_owned();
  let push = |name: &str, out: &mut Vec<String>| {
    if !out.iter().any(|existing| existing == name) {
      out.push(name.to_owned());
    }
  };
  for item in &tree.items {
    match item {
      Item::Function(item) if item.is_exported_value(tree) => push(&item.js_name(), out),
      Item::Struct(item) if item.exported => push(&item.name, out),
      Item::Enum(item) if item.exported => push(&item.name, out),
      Item::TypeAlias(item) if item.exported => push(&item.name, out),
      Item::Effect(item) if item.exported => {
        push(&item.name, out);
        for operation in &item.operations {
          push(&operation.name, out);
        }
      },
      Item::EffectAlias(item) if item.exported => push(&item.name, out),
      Item::ExportDefault(_) => push("default", out),
      Item::ExportNamed(item) =>
        for specifier in &item.specifiers {
          push(specifier.exported(), out);
        },
      Item::ExportAll(item) => {
        if let Some(name) = &item.name {
          push(name, out);
          continue;
        }
        let Some(source) = &item.source else {
          continue;
        };
        let Some(target_path) = crate::resolve_togi_specifier(&from_path, source) else {
          continue;
        };
        let Some(target) = modules
          .iter()
          .position(|module| module.path(db) == target_path)
        else {
          continue;
        };
        let mut target_names = Vec::new();
        ordered_export_names(db, modules, trees, target, visiting, &mut target_names);
        for name in target_names {
          if name != "default" && !explicit.contains(&name) {
            push(&name, out);
          }
        }
      },
      _ => {},
    }
  }
}

pub(super) fn order_root_exports(
  db: &dyn Db,
  modules: &[SourceFile],
  trees: &[&ModuleItemTree],
  root: &mut ModuleExports,
) {
  let mut want = Vec::new();
  ordered_export_names(db, modules, trees, 0, &mut BTreeSet::new(), &mut want);
  let names = std::mem::take(&mut root.names);
  root.names = want
    .iter()
    .filter(|name| names.contains(name))
    .cloned()
    .chain(names.iter().filter(|name| !want.contains(name)).cloned())
    .collect();
  let value_names = std::mem::take(&mut root.value_names);
  root.value_names = root
    .names
    .iter()
    .filter(|name| value_names.contains(name))
    .cloned()
    .collect();
  let type_names = std::mem::take(&mut root.type_names);
  root.type_names = root
    .names
    .iter()
    .filter(|name| type_names.contains(name))
    .cloned()
    .collect();
}

/// The expansion table of the module a re-export in the module at
/// `from_path` names: the fixpoint table when the target is a package
/// module already being expanded, `None` for a non-togi specifier or a
/// `.tg` file the package does not contain.
pub(super) fn reexport_target_exports(
  db: &dyn Db,
  package: Package,
  modules: &[SourceFile],
  tables: &[ModuleExports],
  from_path: &str,
  source: &str,
) -> Option<ModuleExports> {
  let target_path = crate::resolve_togi_specifier(from_path, source)?;
  let position = modules
    .iter()
    .position(|module| module.path(db) == target_path.as_str())?;
  let _ = package;
  Some(tables[position].clone())
}

/// The kind of a locally exported name: declarations decide (a `fn` or a
/// top-level `let` is a value, a type declaration a type); anything else
/// (an imported name re-exported locally, or an unknown name, which
/// resolution reports elsewhere) is treated as a value.
pub(super) fn local_export_kind(tree: &ModuleItemTree, name: &str) -> ExportKind {
  for item in &tree.items {
    let is_type_decl = match item {
      Item::Struct(item) => item.name == name,
      Item::Enum(item) => item.name == name,
      Item::TypeAlias(item) => item.name == name,
      Item::Effect(item) => {
        if item
          .operations
          .iter()
          .any(|operation| operation.name == name)
        {
          return ExportKind::Value;
        }
        item.name == name
      },
      Item::EffectAlias(item) => item.name == name,
      Item::Function(item) if item.name == name => return ExportKind::Value,
      _ => false,
    };
    if is_type_decl {
      return ExportKind::Type;
    }
  }
  ExportKind::Value
}

/// The links a module declares to other modules, for cycle detection:
/// every relative `.tg` target named by an import or a re-export, with
/// the item that names it (for the diagnostic range).
pub fn module_links(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
) -> Vec<(String, SourceFile, ItemId)> {
  let tree = module_item_tree(db, file);
  let from_path = file.path(db);
  let mut links = Vec::new();
  for item in &tree.items {
    let source = match item {
      Item::Import(item) => item.source.as_deref(),
      Item::ExportNamed(item) => item.source.as_deref(),
      Item::ExportAll(item) => item.source.as_deref(),
      _ => None,
    };
    let Some(source) = source else {
      continue;
    };
    let Some(target_path) = crate::resolve_togi_specifier(from_path, source) else {
      continue;
    };
    if let Some(target) = togi_db::package_file(db, package, target_path.clone()) {
      links.push((target_path, target, item.id()));
    }
  }
  links
}
