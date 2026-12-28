use super::{
  BTreeMap,
  BTreeSet,
  BUILTIN_TYPES,
  Db,
  Diagnostic,
  Item,
  JS_GLOBAL_TYPES,
  LinkTarget,
  MISSING_EXPORT_CODE,
  ModuleItemTree,
  ModuleResolution,
  Package,
  SourceFile,
  TypeWalk,
  cycle_diagnostic,
  declared_type_names,
  duplicate_diagnostics,
  explicit_export_names,
  export_all_diagnostics,
  link_target,
  local_type_generic_params,
  missing_export,
  missing_extension_diagnostic,
  module_item_tree_with_source_map,
  tag_clash_diagnostics,
  unnamed_field_diagnostics,
  unresolved_module,
  walk_effect_terms,
  walk_type,
};

fn check_fn_item(
  item: &crate::FnItem,
  tree: &ModuleItemTree,
  map: &crate::ModuleItemTreeSourceMap,
  scope: &mut BTreeSet<String>,
  diagnostics: &mut Vec<Diagnostic>,
) {
  scope.extend(item.generic_params.iter().cloned());
  if let Some(receiver) = &item.receiver {
    // A method's receiver type is checked like any signature
    // type, and the receiver type's own generic parameters are
    // in scope for the whole declaration (ADR-0021).
    scope.extend(local_type_generic_params(tree, receiver.base_name()));
    walk_type(
      &tree.types,
      &map.type_ranges,
      receiver.ty,
      scope,
      diagnostics,
      0,
    );
  }
  for param in &item.params {
    if let Some(ty) = param.ty {
      walk_type(&tree.types, &map.type_ranges, ty, scope, diagnostics, 0);
    }
  }
  if let Some(ty) = item.return_type {
    walk_type(&tree.types, &map.type_ranges, ty, scope, diagnostics, 0);
  }
  if let Some(effects) = &item.effects {
    let item_map = map.item(item.id);
    let row_range = item_map.effects.or(item_map.name).unwrap_or(item_map.range);
    walk_effect_terms(
      TypeWalk {
        types: &tree.types,
        ranges: &map.type_ranges,
        scope,
        diagnostics,
        depth: 0,
      },
      effects,
      row_range,
    );
  }
}

fn check_effect_item(
  item: &crate::EffectItem,
  tree: &ModuleItemTree,
  map: &crate::ModuleItemTreeSourceMap,
  scope: &mut BTreeSet<String>,
  diagnostics: &mut Vec<Diagnostic>,
) {
  scope.extend(item.generic_params.iter().cloned());
  for operation in &item.operations {
    for param in &operation.params {
      if let Some(ty) = param.ty {
        walk_type(&tree.types, &map.type_ranges, ty, scope, diagnostics, 0);
      }
    }
    if let Some(ty) = operation.return_type {
      walk_type(&tree.types, &map.type_ranges, ty, scope, diagnostics, 0);
    }
  }
}

fn check_effect_alias_item(
  item: &crate::EffectAliasItem,
  tree: &ModuleItemTree,
  map: &crate::ModuleItemTreeSourceMap,
  scope: &mut BTreeSet<String>,
  diagnostics: &mut Vec<Diagnostic>,
) {
  scope.extend(item.generic_params.iter().cloned());
  let item_map = map.item(item.id);
  let row_range = item_map.name.unwrap_or(item_map.range);
  walk_effect_terms(
    TypeWalk {
      types: &tree.types,
      ranges: &map.type_ranges,
      scope,
      diagnostics,
      depth: 0,
    },
    &item.effects,
    row_range,
  );
}

fn check_struct_item(
  item: &crate::StructItem,
  tree: &ModuleItemTree,
  map: &crate::ModuleItemTreeSourceMap,
  scope: &mut BTreeSet<String>,
  diagnostics: &mut Vec<Diagnostic>,
) {
  scope.extend(item.generic_params.iter().cloned());
  for field in &item.fields {
    walk_type(
      &tree.types,
      &map.type_ranges,
      field.ty,
      scope,
      diagnostics,
      0,
    );
  }
  diagnostics.extend(unnamed_field_diagnostics(
    &item.name,
    &item.fields,
    map.item(item.id).field_ranges.first(),
  ));
}

fn check_enum_item(
  item: &crate::EnumItem,
  tree: &ModuleItemTree,
  map: &crate::ModuleItemTreeSourceMap,
  scope: &mut BTreeSet<String>,
  diagnostics: &mut Vec<Diagnostic>,
) {
  scope.extend(item.generic_params.iter().cloned());
  for variant in &item.variants {
    for field in &variant.fields {
      walk_type(
        &tree.types,
        &map.type_ranges,
        field.ty,
        scope,
        diagnostics,
        0,
      );
    }
  }
  diagnostics.extend(tag_clash_diagnostics(item, map.item(item.id)));
  for (index, variant) in item.variants.iter().enumerate() {
    let display = format!("{}::{}", item.name, variant.name);
    diagnostics.extend(unnamed_field_diagnostics(
      &display,
      &variant.fields,
      map.item(item.id).field_ranges.get(index),
    ));
  }
}

fn check_type_alias_item(
  item: &crate::TypeAliasItem,
  tree: &ModuleItemTree,
  map: &crate::ModuleItemTreeSourceMap,
  scope: &mut BTreeSet<String>,
  diagnostics: &mut Vec<Diagnostic>,
) {
  scope.extend(item.generic_params.iter().cloned());
  walk_type(
    &tree.types,
    &map.type_ranges,
    item.ty,
    scope,
    diagnostics,
    0,
  );
}

/// Resolves a whole module: duplicate items (per namespace), unresolved
/// type names in signatures and type declarations, and the module links
/// (missing exports, `export *` clashes, import cycles, ADR-0031/0018).
#[salsa::tracked(returns(ref))]
pub fn resolve_module(db: &dyn Db, package: Package, file: SourceFile) -> ModuleResolution {
  let with = module_item_tree_with_source_map(db, file);
  let tree = &with.tree;
  let map = &with.source_map;
  let mut diagnostics = duplicate_diagnostics(tree, map);
  let declared_types = declared_type_names(tree);
  for item in &tree.items {
    let mut scope = declared_types.clone();
    scope.extend(BUILTIN_TYPES.iter().map(|name| (*name).to_owned()));
    scope.extend(JS_GLOBAL_TYPES.iter().map(|name| (*name).to_owned()));
    scope.insert("Async".to_owned());
    scope.insert("Js".to_owned());
    // The `std` prelude effects (ADR-0016/0030) are always in scope.
    for (name, _) in super::STD_EFFECTS {
      scope.insert((*name).to_owned());
    }
    match item {
      Item::Function(item) => check_fn_item(item, tree, map, &mut scope, &mut diagnostics),
      Item::Effect(item) => check_effect_item(item, tree, map, &mut scope, &mut diagnostics),
      Item::EffectAlias(item) =>
        check_effect_alias_item(item, tree, map, &mut scope, &mut diagnostics),
      Item::Struct(item) => check_struct_item(item, tree, map, &mut scope, &mut diagnostics),
      Item::Enum(item) => check_enum_item(item, tree, map, &mut scope, &mut diagnostics),
      Item::TypeAlias(item) => check_type_alias_item(item, tree, map, &mut scope, &mut diagnostics),
      Item::TopLevel(_)
      | Item::Import(_)
      | Item::ExportNamed(_)
      | Item::ExportAll(_)
      | Item::ExportDefault(_)
      | Item::Unsupported(_) => {},
    }
  }
  diagnostics.extend(link_diagnostics(db, package, file, tree, map));
  ModuleResolution { diagnostics }
}

/// Cross-module checks for one module (ADR-0031, ADR-0018): every
/// relative `.tg` import/re-export target must be in the package and
/// export what is taken from it, no two `export *` may bring in the same
/// name, and no import cycle may pass through this module.
pub(super) fn link_diagnostics(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &ModuleItemTree,
  map: &crate::ModuleItemTreeSourceMap,
) -> Vec<Diagnostic> {
  let mut diagnostics = Vec::new();
  let from_path = file.path(db);
  let explicit = explicit_export_names(tree, map, &mut diagnostics);
  // (name, origin declaration key, source as written) of the first star.
  // Two stars clash only when the same name comes from different origin
  // declarations (ADR-0018): two barrels re-exporting one origin do not
  // clash merely because their target files differ.
  let mut star_names: BTreeMap<String, (String, String)> = BTreeMap::new();
  for item in &tree.items {
    let item_map = map.item(item.id());
    let source_range = item_map.source.unwrap_or(item_map.range);
    // An extensionless relative specifier errors before any link check
    // (and instead of them): there is no module to link against yet.
    let item_source = match item {
      Item::Import(item) => item.source.as_deref(),
      Item::ExportNamed(item) => item.source.as_deref(),
      Item::ExportAll(item) => item.source.as_deref(),
      _ => None,
    };
    if let Some(source) = item_source
      && let Some(diagnostic) =
        missing_extension_diagnostic(db, package, from_path, source, source_range)
    {
      diagnostics.push(diagnostic);
      continue;
    }
    match item {
      Item::Import(item) => {
        let Some(source) = &item.source else {
          continue;
        };
        match link_target(db, package, from_path, source) {
          LinkTarget::External => {},
          LinkTarget::Missing => diagnostics.push(unresolved_module(source, source_range)),
          LinkTarget::Found(exports) => {
            for (binding, range) in item.bindings.iter().zip(&item_map.imports) {
              if binding.imported == "*" {
                continue;
              }
              if !exports.exports(&binding.imported) {
                let message = if binding.imported == "default" {
                  format!("module `{source}` does not export a default value")
                } else {
                  missing_export(source, &binding.imported, exports, *range)
                    .message()
                    .to_owned()
                };
                diagnostics.push(Diagnostic::new(MISSING_EXPORT_CODE, message, *range));
              }
            }
          },
        }
      },
      Item::ExportNamed(item) => {
        let Some(source) = &item.source else {
          continue;
        };
        match link_target(db, package, from_path, source) {
          LinkTarget::External => {},
          LinkTarget::Missing => diagnostics.push(unresolved_module(source, source_range)),
          LinkTarget::Found(exports) => {
            for (specifier, range) in item.specifiers.iter().zip(&item_map.specifiers) {
              if !exports.exports(&specifier.name) {
                diagnostics.push(missing_export(source, &specifier.name, exports, *range));
              }
            }
          },
        }
      },
      Item::ExportAll(item) => {
        diagnostics.extend(export_all_diagnostics(
          db,
          package,
          from_path,
          item,
          source_range,
          &explicit,
          &mut star_names,
        ));
      },
      _ => {},
    }
  }
  if let Some(diagnostic) = cycle_diagnostic(db, package, file, map) {
    diagnostics.push(diagnostic);
  }
  diagnostics
}
