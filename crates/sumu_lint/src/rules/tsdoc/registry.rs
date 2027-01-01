use std::collections::{BTreeMap, BTreeSet};

use sumu_migrate::shadow_bindings::is_nested_fn;
use togi_syntax::{
  AnyTogiImportSpecifiers,
  AstNode as _,
  TogiEffectAliasDeclaration,
  TogiEffectDeclaration,
  TogiEnumDeclaration,
  TogiExportNamedDeclaration,
  TogiFnDeclaration,
  TogiImportDeclaration,
  TogiStructDeclaration,
  TogiSyntaxKind,
  TogiSyntaxNode,
  TogiTypeAliasDeclaration,
};

use super::{
  DeprecatedEntry,
  ImportedDeprecated,
  checks::replacement_from,
  parse::parse_doc_facts,
};
use crate::{decode_string_token, rules::helpers::name_info};

/// The package-wide `@deprecated` registry resolved per importing
/// file: package-relative path -> local import binding -> the
/// declaring module's entry. Computed once per lint batch from every
/// file in `package` (like the workspace rules): a relative import
/// specifier resolves lexically against the package paths (with the
/// usual extension/index candidates), a named import looks its
/// exported name up in the declaring module's exported `@deprecated`
/// free functions, and a default import looks up the module's
/// `export default` function. An import binding that a same-file
/// top-level `fn` declaration rebinds never resolves here (the local
/// declaration shadows the import file-wide); the first binding for a
/// local name wins when imports collide. Bare specifiers and modules
/// outside the package never resolve.
#[must_use]
pub fn package_imported_deprecated(
  db: &togi_db::Database,
  package: togi_db::Package,
) -> BTreeMap<String, ImportedDeprecated> {
  let files: BTreeMap<String, togi_db::SourceFile> = package
    .files(db)
    .iter()
    .map(|file| (file.path(db).to_owned(), *file))
    .collect();
  let paths: BTreeSet<String> = files.keys().cloned().collect();
  let mut registry: BTreeMap<String, BTreeMap<String, DeprecatedEntry>> = BTreeMap::new();
  for (path, file) in &files {
    let root = togi_db::parse(db, *file).syntax();
    registry.insert(path.clone(), declaring_entries(&root));
  }
  let mut out: BTreeMap<String, ImportedDeprecated> = BTreeMap::new();
  for (path, file) in &files {
    let root = togi_db::parse(db, *file).syntax();
    let resolved = resolve_imported(&root, path, &registry, &paths);
    if !resolved.is_empty() {
      out.insert(path.clone(), resolved);
    }
  }
  out
}

/// The exported `@deprecated` free functions of one module: exported
/// name -> entry, with the replacement resolved against this file's
/// known names exactly as the same-file registry resolves it. Only
/// top-level free functions enter (a method's tag or a block-local
/// `fn`'s tag can never be imported by name); the exported name is
/// the declaration's own name for `export fn`, the specifier's alias
/// (or name) for `export { … }` of a local binding, and `default` for
/// an `export default fn`.
fn declaring_entries(root: &TogiSyntaxNode) -> BTreeMap<String, DeprecatedEntry> {
  let known = collect_known_names(root);
  // Local free-function name -> `@deprecated` tag text.
  let mut tags: BTreeMap<String, String> = BTreeMap::new();
  // Exported name -> local free-function name.
  let mut exports: BTreeMap<String, String> = BTreeMap::new();
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_FN_DECLARATION => {
        let Some(decl) = TogiFnDeclaration::cast(node.clone()) else {
          continue;
        };
        if decl.receiver().is_some() || is_nested_fn(&node) {
          continue;
        }
        let Ok(name) = decl.name() else {
          continue;
        };
        let fn_name = name_info(&name).0;
        if fn_name.is_empty() {
          continue;
        }
        if let Some(text) = parse_doc_facts(&decl).deprecated {
          tags.insert(fn_name.clone(), text.trim().to_owned());
        }
        if decl.export_token().is_some() {
          exports.insert(fn_name.clone(), fn_name);
        } else if is_default_export(&node) {
          exports.insert("default".to_owned(), fn_name);
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION => {
        let Some(decl) = TogiExportNamedDeclaration::cast(node) else {
          continue;
        };
        // `export { … } from '…'`: the binding lives in the target
        // module, not here; re-export chains are out of scope.
        if decl.source_clause().is_some() {
          continue;
        }
        for spec in &decl.specifiers() {
          let Ok(spec) = spec else {
            continue;
          };
          let Ok(name_node) = spec.name() else {
            continue;
          };
          let local = name_info(&name_node).0;
          let exported = spec
            .alias()
            .map_or_else(|| local.clone(), |alias| name_info(&alias).0);
          if !exported.is_empty() && !local.is_empty() {
            exports.insert(exported, local);
          }
        }
      },
      _ => {},
    }
  }
  let mut entries: BTreeMap<String, DeprecatedEntry> = BTreeMap::new();
  for (exported, local) in &exports {
    if let Some(text) = tags.get(local) {
      entries.insert(
        exported.clone(),
        (replacement_from(text, &known), text.clone()),
      );
    }
  }
  entries
}

/// Whether `node` sits directly inside an `export default` declaration.
fn is_default_export(node: &TogiSyntaxNode) -> bool {
  node
    .parent()
    .is_some_and(|parent| parent.kind() == TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION)
}

/// The `@deprecated` entries `root`'s import bindings resolve to in
/// the declaring modules of `registry`.
fn resolve_imported(
  root: &TogiSyntaxNode,
  from_path: &str,
  registry: &BTreeMap<String, BTreeMap<String, DeprecatedEntry>>,
  paths: &BTreeSet<String>,
) -> ImportedDeprecated {
  // A same-file top-level `fn` rebinds the name file-wide, so an
  // import of the same name is shadowed and must never resolve.
  let local_decls = top_level_fn_names(root);
  let mut resolved: ImportedDeprecated = BTreeMap::new();
  let insert = |local: String, entry: &DeprecatedEntry, resolved: &mut ImportedDeprecated| {
    if !local.is_empty() && !local_decls.contains(&local) && !resolved.contains_key(&local) {
      resolved.insert(local, entry.clone());
    }
  };
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_IMPORT_DECLARATION {
      continue;
    }
    let Some(import) = TogiImportDeclaration::cast(node) else {
      continue;
    };
    let Some(specifier) = module_specifier(import.source_clause()) else {
      continue;
    };
    let Some(target) = resolve_relative(from_path, &specifier, paths) else {
      continue;
    };
    let Some(entries) = registry.get(&target) else {
      continue;
    };
    if let Some(default) = import.default_specifier()
      && let Ok(name) = default.name()
      && let Some(entry) = entries.get("default")
    {
      insert(name_info(&name).0, entry, &mut resolved);
    }
    if let Some(specifiers) = import.specifiers()
      && let AnyTogiImportSpecifiers::TogiNamedImports(named) = specifiers
    {
      for specifier in &named.specifiers() {
        let Ok(specifier) = specifier else {
          continue;
        };
        let Ok(exported_node) = specifier.name() else {
          continue;
        };
        let Some(entry) = entries.get(&name_info(&exported_node).0) else {
          continue;
        };
        let local = specifier
          .alias()
          .map_or_else(|| name_info(&exported_node).0, |alias| name_info(&alias).0);
        insert(local, entry, &mut resolved);
      }
    }
  }
  resolved
}

/// The names of the top-level free `fn` declarations of `root`
/// (methods excluded: they bind no bare name).
fn top_level_fn_names(root: &TogiSyntaxNode) -> BTreeSet<String> {
  let mut names: BTreeSet<String> = BTreeSet::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_FN_DECLARATION {
      continue;
    }
    let Some(decl) = TogiFnDeclaration::cast(node.clone()) else {
      continue;
    };
    if decl.receiver().is_none()
      && !is_nested_fn(&node)
      && let Ok(name) = decl.name()
    {
      names.insert(name_info(&name).0);
    }
  }
  names
}

/// The decoded module specifier of a `from '…'` clause, if any.
fn module_specifier(clause: Option<togi_syntax::TogiModuleSourceClause>) -> Option<String> {
  let token = clause?.source().ok()?.value_token().ok()?;
  Some(decode_string_token(token.text_trimmed()))
}

/// The package path a relative `specifier` written in the file at
/// `from_path` names: the lexical join, then the extension and index
/// candidates. `None` for bare specifiers and misses alike.
fn resolve_relative(from_path: &str, specifier: &str, paths: &BTreeSet<String>) -> Option<String> {
  if !specifier.starts_with("./") && !specifier.starts_with("../") {
    return None;
  }
  let mut segments: Vec<&str> = from_path
    .rsplit_once('/')
    .map_or_else(Vec::new, |(dir, _)| dir.split('/').collect());
  for segment in specifier.split('/') {
    match segment {
      "" | "." => {},
      ".." =>
        if matches!(segments.last().copied(), Some("..") | None) {
          segments.push("..");
        } else {
          segments.pop();
        },
      other => segments.push(other),
    }
  }
  let joined = segments.join("/");
  entry_candidates(&joined)
    .into_iter()
    .find(|candidate| paths.contains(candidate))
}

/// The package-relative paths `rel` may name: itself, with a togi
/// extension, or as a directory with an index module.
fn entry_candidates(rel: &str) -> Vec<String> {
  let mut out = vec![rel.to_owned()];
  if !rel.rsplit('/').next().unwrap_or(rel).contains('.') {
    out.push(format!("{rel}.tg"));
    out.push(format!("{rel}.tgx"));
    out.push(format!("{rel}/index.tg"));
    out.push(format!("{rel}/index.tgx"));
  }
  out
}

/// Every name a `@deprecated` replacement may resolve to in this file:
/// declared functions (methods included — a qualified replacement may
/// name one), type/effect declarations, and imported local names.
pub(super) fn collect_known_names(root: &TogiSyntaxNode) -> BTreeSet<String> {
  let mut known: BTreeSet<String> = BTreeSet::new();
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_FN_DECLARATION => {
        if let Some(decl) = TogiFnDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          known.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_STRUCT_DECLARATION => {
        if let Some(decl) = TogiStructDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          known.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_ENUM_DECLARATION => {
        if let Some(decl) = TogiEnumDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          known.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION => {
        if let Some(decl) = TogiTypeAliasDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          known.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_EFFECT_DECLARATION => {
        if let Some(decl) = TogiEffectDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          known.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION => {
        if let Some(decl) = TogiEffectAliasDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          known.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_IMPORT_DECLARATION => collect_import_names(&node, &mut known),
      _ => {},
    }
  }
  known
}

/// The local names bound by one import declaration.
fn collect_import_names(node: &TogiSyntaxNode, known: &mut BTreeSet<String>) {
  let Some(import) = TogiImportDeclaration::cast(node.clone()) else {
    return;
  };
  if let Some(default) = import.default_specifier()
    && let Ok(name) = default.name()
  {
    known.insert(name_info(&name).0);
  }
  if let Some(specifiers) = import.specifiers() {
    match specifiers {
      AnyTogiImportSpecifiers::TogiNamedImports(named) =>
        for specifier in &named.specifiers() {
          let Ok(specifier) = specifier else {
            continue;
          };
          if let Some(name) = specifier.alias().or_else(|| specifier.name().ok()) {
            known.insert(name_info(&name).0);
          }
        },
      AnyTogiImportSpecifiers::TogiNamespaceSpecifier(namespace) => {
        if let Ok(name) = namespace.name() {
          known.insert(name_info(&name).0);
        }
      },
    }
  }
}
