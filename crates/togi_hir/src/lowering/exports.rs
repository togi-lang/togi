use super::{
  AnyTogiImportSpecifiers,
  AstNode,
  BTreeSet,
  Db,
  Diagnostic,
  ExportAllItem,
  ExportDefaultItem,
  ExportNamedItem,
  ExportSpecifierItem,
  ImportBinding,
  ImportBindingKind,
  ImportItem,
  Item,
  ItemId,
  ItemSourceMap,
  ModuleExports,
  ModuleItemTree,
  Package,
  SourceFile,
  decode_string_literal,
  local_export_kind,
  module_item_tree,
  name_range,
  name_text,
  order_root_exports,
  reexport_target_exports,
  report_unsupported_attributes,
};

/// Which namespace(s) an exported name carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExportKind {
  Value,
  Type,
}

impl ExportKind {
  pub(super) fn add_to(self, exports: &mut ModuleExports, name: &str) {
    if !exports.names.iter().any(|existing| existing == name) {
      exports.names.push(name.to_owned());
    }
    let list = match self {
      Self::Value => &mut exports.value_names,
      Self::Type => &mut exports.type_names,
    };
    if !list.iter().any(|existing| existing == name) {
      list.push(name.to_owned());
    }
  }

  pub(super) fn of(exports: &ModuleExports, name: &str) -> Option<Self> {
    // A name cannot be both here: `value_names` and `type_names` are
    // disjoint by construction (type declarations export no JS value).
    if exports.value_names.iter().any(|n| n == name) {
      Some(Self::Value)
    } else if exports.type_names.iter().any(|n| n == name) {
      Some(Self::Type)
    } else {
      None
    }
  }
}

/// Every module reachable from `file` through re-export edges, in
/// breadth-first (source) order, `file` first.
pub(super) fn reexport_reachable(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
) -> Vec<SourceFile> {
  let mut modules: Vec<SourceFile> = vec![file];
  let mut seen: BTreeSet<String> = BTreeSet::from([file.path(db).to_owned()]);
  let mut index = 0;
  while index < modules.len() {
    let current = modules[index];
    index += 1;
    let tree = module_item_tree(db, current);
    let from_path = current.path(db);
    for item in &tree.items {
      let source = match item {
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
      if seen.insert(target_path.clone())
        && let Some(target) = togi_db::package_file(db, package, target_path)
      {
        modules.push(target);
      }
    }
  }
  modules
}

/// The names a module exports, expanded through its re-exports.
///
/// Expansion is an iterative fixpoint over the modules reachable through
/// re-export edges (never a recursive `module_exports` call, so an import
/// cycle cannot become a salsa query cycle; cycles are diagnosed by
/// module resolution instead). It reads only position-free item trees, so
/// editing a function body in an exporter — or in this module — leaves
/// the result equal and salsa backdates every importer.
#[salsa::tracked(returns(ref))]
pub fn module_exports(db: &dyn Db, package: Package, file: SourceFile) -> ModuleExports {
  let modules = reexport_reachable(db, package, file);
  let trees: Vec<&ModuleItemTree> = modules.iter().map(|m| module_item_tree(db, *m)).collect();
  let tables = expansion_tables(db, package, &modules, &trees);
  let mut root = tables.into_iter().next().unwrap_or_default();
  order_root_exports(db, &modules, &trees, &mut root);
  root
}

/// The per-module expansion tables of `module_exports`, built by
/// fixpoint: a re-export may name a module later in the list, and
/// `export *` chains may be long.
#[allow(
  clippy::too_many_lines,
  reason = "one arm per item kind, each adding its exported names in both namespaces"
)]
pub(super) fn expansion_tables(
  db: &dyn Db,
  package: Package,
  modules: &[SourceFile],
  trees: &[&ModuleItemTree],
) -> Vec<ModuleExports> {
  let mut tables: Vec<ModuleExports> = modules.iter().map(|_| ModuleExports::default()).collect();
  let mut changed = true;
  while changed {
    changed = false;
    for (position, tree) in trees.iter().enumerate() {
      let from_path = modules[position].path(db);
      let mut next = tables[position].clone();
      let add = |exports: &mut ModuleExports, kind: ExportKind, name: &str, changed: &mut bool| {
        let before = exports.names.len() + exports.value_names.len() + exports.type_names.len();
        kind.add_to(exports, name);
        let after = exports.names.len() + exports.value_names.len() + exports.type_names.len();
        *changed |= before != after;
      };
      for item in &tree.items {
        match item {
          Item::Function(item) if item.is_exported_value(tree) =>
            add(&mut next, ExportKind::Value, &item.js_name(), &mut changed),
          Item::Struct(item) if item.exported =>
            add(&mut next, ExportKind::Type, &item.name, &mut changed),
          Item::Enum(item) if item.exported =>
            add(&mut next, ExportKind::Type, &item.name, &mut changed),
          Item::TypeAlias(item) if item.exported => {
            add(&mut next, ExportKind::Type, &item.name, &mut changed);
          },
          Item::Effect(item) if item.exported => {
            add(&mut next, ExportKind::Type, &item.name, &mut changed);
            for operation in &item.operations {
              add(&mut next, ExportKind::Value, &operation.name, &mut changed);
            }
          },
          Item::EffectAlias(item) if item.exported => {
            add(&mut next, ExportKind::Type, &item.name, &mut changed);
          },
          Item::ExportDefault(_) => add(&mut next, ExportKind::Value, "default", &mut changed),
          Item::ExportNamed(item) => match &item.source {
            None =>
              for specifier in &item.specifiers {
                let kind = local_export_kind(tree, &specifier.name);
                add(&mut next, kind, specifier.exported(), &mut changed);
              },
            Some(source) => {
              let target_exports =
                reexport_target_exports(db, package, modules, &tables, from_path, source);
              for specifier in &item.specifiers {
                // Delayed until the target's kind for this name is
                // known: guessing `Value` on an early pass (when the
                // target's table is still empty) would stick, since
                // the fixpoint only ever adds. An external or
                // unknown-star target keeps the `Value` guess.
                match &target_exports {
                  None => add(
                    &mut next,
                    ExportKind::Value,
                    specifier.exported(),
                    &mut changed,
                  ),
                  Some(exports) =>
                    if let Some(kind) = ExportKind::of(exports, &specifier.name) {
                      add(&mut next, kind, specifier.exported(), &mut changed);
                    } else if exports.has_unknown_star {
                      add(
                        &mut next,
                        ExportKind::Value,
                        specifier.exported(),
                        &mut changed,
                      );
                    },
                }
              }
              if target_exports.is_none_or(|exports| exports.has_unknown_star) {
                next.has_unknown_star = true;
              }
            },
          },
          Item::ExportAll(item) => {
            if let Some(name) = &item.name {
              add(&mut next, ExportKind::Value, name, &mut changed);
              continue;
            }
            let Some(source) = &item.source else {
              next.has_unknown_star = true;
              continue;
            };
            match reexport_target_exports(db, package, modules, &tables, from_path, source) {
              Some(exports) => {
                for name in &exports.names {
                  // `export *` never re-exports the default (JS rule).
                  if name == "default" {
                    continue;
                  }
                  if let Some(kind) = ExportKind::of(&exports, name) {
                    add(&mut next, kind, name, &mut changed);
                  }
                }
                if exports.has_unknown_star {
                  next.has_unknown_star = true;
                }
              },
              None => {
                // A bare/`node:` target, or a `.tg` file missing from
                // the package: its names cannot be listed here.
                next.has_unknown_star = true;
              },
            }
          },
          _ => {},
        }
      }
      if next != tables[position] {
        changed = true;
        tables[position] = next;
      }
    }
    // One pass may only have learned its targets' tables; loop until a
    // full pass adds nothing (bounded by the finite name set).
  }
  tables
}

/// The decoded source of a module source clause, recording the string
/// token's range in `map` for linking diagnostics.
pub(super) fn module_source(
  clause: Option<togi_syntax::TogiModuleSourceClause>,
  map: &mut ItemSourceMap,
) -> Option<String> {
  let literal = clause?.source().ok()?;
  let token = literal.value_token().ok()?;
  map.source = Some(literal.range());
  Some(decode_string_literal(token.text_trimmed()))
}

pub(super) fn lower_import(
  decl: &togi_syntax::TogiImportDeclaration,
  id: ItemId,
  _diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Item {
  let mut bindings = Vec::new();
  let mut ranges = Vec::new();
  if let Some(default) = decl.default_specifier()
    && let Ok(name) = default.name()
  {
    ranges.push(name_range(&name));
    bindings.push(ImportBinding {
      imported: "default".to_owned(),
      local: name_text(&name),
      kind: ImportBindingKind::Default,
    });
  }
  match decl.specifiers() {
    Some(AnyTogiImportSpecifiers::TogiNamespaceSpecifier(namespace)) => {
      if let Ok(name) = namespace.name() {
        ranges.push(name_range(&name));
        bindings.push(ImportBinding {
          imported: "*".to_owned(),
          local: name_text(&name),
          kind: ImportBindingKind::Namespace,
        });
      }
    },
    Some(AnyTogiImportSpecifiers::TogiNamedImports(named)) => {
      let list = named.specifiers();
      for specifier in &list {
        let Ok(specifier) = specifier else {
          continue;
        };
        let Ok(imported) = specifier.name() else {
          continue;
        };
        let local = specifier.alias().unwrap_or_else(|| imported.clone());
        ranges.push(local.range());
        bindings.push(ImportBinding {
          imported: name_text(&imported),
          local: name_text(&local),
          kind: ImportBindingKind::Named,
        });
      }
    },
    None => {},
  }
  map.imports = ranges;
  let source = module_source(decl.source_clause(), map);
  Item::Import(ImportItem {
    id,
    bindings,
    source,
  })
}

pub(super) fn lower_export_named(
  decl: &togi_syntax::TogiExportNamedDeclaration,
  id: ItemId,
  diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Item {
  if let Some(attributes) = decl.attributes() {
    report_unsupported_attributes(&attributes, diagnostics);
  }
  let mut specifiers = Vec::new();
  let mut ranges = Vec::new();
  let list = decl.specifiers();
  for specifier in &list {
    let Ok(specifier) = specifier else {
      continue;
    };
    let Ok(name) = specifier.name() else {
      continue;
    };
    ranges.push(name_range(&name));
    specifiers.push(ExportSpecifierItem {
      name: name_text(&name),
      alias: specifier.alias().map(|alias| name_text(&alias)),
    });
  }
  map.specifiers = ranges;
  let source = module_source(decl.source_clause(), map);
  Item::ExportNamed(ExportNamedItem {
    id,
    specifiers,
    source,
  })
}

pub(super) fn lower_export_all(
  decl: &togi_syntax::TogiExportAllDeclaration,
  id: ItemId,
  diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Item {
  if let Some(attributes) = decl.attributes() {
    report_unsupported_attributes(&attributes, diagnostics);
  }
  let name = decl.name().map(|name| name_text(&name));
  let source = module_source(decl.source_clause(), map);
  Item::ExportAll(ExportAllItem { id, name, source })
}

pub(super) fn lower_export_default(
  decl: &togi_syntax::TogiExportDefaultDeclaration,
  id: ItemId,
  diagnostics: &mut Vec<Diagnostic>,
  _map: &mut ItemSourceMap,
) -> Item {
  if let Some(attributes) = decl.attributes() {
    report_unsupported_attributes(&attributes, diagnostics);
  }
  Item::ExportDefault(ExportDefaultItem { id })
}
