//! Workspace rules (ADR-0031): `sumu/dead-code` and
//! `sumu/barrel-reexport`.
//!
//! Both rules are package-level, so they are computed once per lint
//! batch from the whole package (every file in `package.files`) and
//! handed back per file by `lint_files_with_configs` instead of
//! being re-derived per file like the syntax-local rules.
//!
//! Dead code: package roots are the entry modules named by
//! `package.json` `exports` and `bin`, plus tests (ADR-0031:
//! "`exports`, `bin` and tests as roots"): every file under a
//! package `test/` directory and every file containing a `#[test]`
//! item. Reachability follows
//! intra-package imports and re-exports (`import … from`,
//! side-effect imports, `export { … } from`, `export * … from`).
//! Every export of a module unreachable from the roots is reported
//! at its declaration; exports of root modules are the package's
//! public surface and stay clean. A declared entry (`exports`,
//! `bin` or `main`) that resolves to no package source file and
//! looks like built CODE output (`dist/index.js`, a `.js`/`.mjs`
//! wrapper, …; see `is_built_code_entry`) in a mixed map whose
//! other entries resolve is stood in for by the conventional
//! source entries, unioned with the resolved roots and the test
//! roots. Asset entries (a `./package.json` export, a `.json`
//! target, …) never trigger that fallback, so unreachable
//! conventional entries still warn beside them;
//! built-output entries never leave tests as the sole roots. The
//! rule stays silent when declared entries produce no root and no
//! conventional source entry stands in for them, when no root
//! (entry, conventional or test) resolves inside the linted
//! package, or when a relative togi edge points outside the
//! linted files — a partial graph cannot prove unreachability.
//!
//! Barrel: a plain `export * from '…'` re-export whose target is
//! also imported directly (with bindings) by another module is
//! reported at the re-export: consumers bypass the barrel, so it
//! only costs a hop. Namespace re-exports (`export * as ns from`)
//! are a deliberate named surface and never count.

use std::{
  collections::{BTreeMap, BTreeSet},
  path::Path,
};

use togi_syntax::{
  AstNode as _,
  TextRange,
  TogiEffectAliasDeclaration,
  TogiEffectDeclaration,
  TogiEnumDeclaration,
  TogiExportAllDeclaration,
  TogiExportDefaultDeclaration,
  TogiExportNamedDeclaration,
  TogiFnDeclaration,
  TogiImportDeclaration,
  TogiModuleSourceClause,
  TogiStructDeclaration,
  TogiSyntaxKind,
  TogiSyntaxNode,
  TogiTypeAliasDeclaration,
};

use super::helpers::{is_test_fn, name_info};
use crate::{
  BARREL_REEXPORT_CODE,
  DEAD_CODE_CODE,
  LintDiagnostic,
  Severity,
  decode_string_token,
  json,
};

/// One inter-module edge kind found while scanning a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeKind {
  /// `import … from '…'` (bindings or side-effect only).
  Import,
  /// `export { … } from '…'` / `export * … from '…'`.
  ReExport,
}

/// What the workspace scan learned about one package file.
struct FileScan {
  /// Resolved intra-package targets of its imports/re-exports.
  edges: BTreeSet<String>,
  /// `import` edges written with bindings (the barrel-bypass test).
  direct_imports: BTreeSet<String>,
  /// Whether a relative togi edge named a file outside the package.
  has_unresolved_edge: bool,
  /// Plain `export * from '…'` re-exports: (specifier as written,
  /// resolved target path, decl range).
  barrels: Vec<(String, String, TextRange)>,
  /// Exported names with their declaration ranges.
  exports: Vec<(String, TextRange)>,
  /// Whether the file contains a `#[test]` item (a root, ADR-0031).
  has_test_item: bool,
}

/// Computes the per-file workspace diagnostics for `package`:
/// dead-code findings on unreachable modules' exports and barrel
/// findings on bypassed `export *` re-exports. Empty when no
/// root (entry or test) resolves, or the package graph is
/// incomplete (see the module docs).
#[must_use]
pub fn workspace_diagnostics(
  db: &togi_db::Database,
  package: togi_db::Package,
) -> BTreeMap<String, Vec<LintDiagnostic>> {
  let mut out: BTreeMap<String, Vec<LintDiagnostic>> = BTreeMap::new();
  let files: BTreeMap<String, togi_db::SourceFile> = package
    .files(db)
    .iter()
    .map(|file| (file.path(db).to_owned(), *file))
    .collect();
  let mut scans: BTreeMap<String, FileScan> = BTreeMap::new();
  for (path, file) in &files {
    let root = togi_db::parse(db, *file).syntax();
    scans.insert(path.clone(), scan_file(path, &root, &files));
  }
  if scans.values().any(|scan| scan.has_unresolved_edge) {
    return out;
  }
  // Roots (ADR-0031): the `exports`/`bin`/`main` entry modules,
  // plus tests — files under a package `test/` directory and files
  // containing a `#[test]` item. Silent only when neither kind
  // of root resolves inside the package. When a declared entry
  // names built output (no package source file resolves for it),
  // the conventional source entries stand in for that entry and
  // union with the resolved entry roots and the test roots —
  // mixed maps root every entry. When declared entries produce
  // no root at all and no conventional source entry stands in
  // either, the rule stays silent rather than letting test files
  // become the sole roots and condemning the entry module's
  // exports as dead.
  let entry_roots = package_roots(db, package);
  if entry_roots.declared && entry_roots.roots.is_empty() {
    return out;
  }
  let mut roots = entry_roots.roots;
  for (path, scan) in &scans {
    if (scan.has_test_item || is_test_dir_path(path)) && !roots.contains(path) {
      roots.push(path.clone());
    }
  }
  if roots.is_empty() {
    return out;
  }
  // Reachable modules: breadth-first from the roots over edges.
  let mut reachable: BTreeSet<String> = BTreeSet::new();
  let mut frontier: Vec<String> = roots;
  while let Some(path) = frontier.pop() {
    if !reachable.insert(path.clone()) {
      continue;
    }
    if let Some(scan) = scans.get(&path) {
      frontier.extend(scan.edges.iter().cloned());
    }
  }
  let targets_directly_imported: BTreeMap<String, BTreeSet<String>> = {
    // target path -> set of importing file paths (with bindings).
    // Test files never count as direct importers: a white-box test
    // reaching past the barrel says nothing about production
    // consumers bypassing it (same test classification as the
    // dead-code roots above).
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (path, scan) in &scans {
      if scan.has_test_item || is_test_dir_path(path) {
        continue;
      }
      for target in &scan.direct_imports {
        map.entry(target.clone()).or_default().insert(path.clone());
      }
    }
    map
  };
  for (path, scan) in &scans {
    let mut diags = Vec::new();
    if !reachable.contains(path) {
      for (name, range) in &scan.exports {
        diags.push(
          LintDiagnostic::new(
            DEAD_CODE_CODE,
            Severity::Warning,
            format!("exported `{name}` is unreachable from the package entry points (dead code)"),
            *range,
          )
          .with_hint(
            "reach it from an `exports`/`bin` entry module or a test, or remove the export",
          ),
        );
      }
    }
    for (specifier, target, range) in &scan.barrels {
      let bypassed = targets_directly_imported
        .get(target)
        .is_some_and(|importers| importers.iter().any(|other| other != path));
      if bypassed {
        diags.push(
          LintDiagnostic::new(
            BARREL_REEXPORT_CODE,
            Severity::Warning,
            format!(
              "barrel re-export `export * from '{specifier}'` is bypassed: \
               its target is also imported directly"
            ),
            *range,
          )
          .with_hint(
            "import through the barrel, or drop the re-export and import the target directly",
          ),
        );
      }
    }
    if !diags.is_empty() {
      out.insert(path.clone(), diags);
    }
  }
  out
}

/// The entry roots `package_roots` resolved for a package:
/// whether `exports`/`bin`/`main` were declared at all, and the
/// package-relative paths they (or their conventional source
/// stand-ins) resolved to.
struct EntryRoots {
  declared: bool,
  roots: Vec<String>,
}

/// The package-relative root modules named by the `exports`,
/// `bin` and `main` fields of the `package.json` at the package
/// root, resolved against the linted files. A declared entry that
/// names built CODE output (`dist/index.js` and friends — no
/// package source file resolves for it; see
/// [`is_built_code_entry`]) is stood in for by the
/// conventional source entry candidates (see
/// [`conventional_entry_candidates`]), unioned with the roots the
/// entries that do resolve produced; `declared` stays true with
/// no roots when even those miss, so the caller can stay silent
/// instead of rooting on tests alone. With no readable
/// `package.json`, `declared` is false and test roots may still
/// carry the rule; with a readable one declaring nothing, the
/// conventional source entries are the only entry roots.
fn package_roots(db: &togi_db::Database, package: togi_db::Package) -> EntryRoots {
  let empty = EntryRoots {
    declared: false,
    roots: Vec::new(),
  };
  let root = package.root(db);
  if root.is_empty() {
    return empty;
  }
  let Some(text) = std::fs::read_to_string(Path::new(root).join("package.json")).ok() else {
    return empty;
  };
  let Some(parsed) = json::parse_json(&text) else {
    return empty;
  };
  let mut names: Vec<String> = Vec::new();
  if let Some(exports) = parsed.get("exports") {
    collect_strings(exports, &mut names);
  }
  if let Some(bin) = parsed.get("bin") {
    collect_strings(bin, &mut names);
  }
  let main_name = parsed
    .get("main")
    .and_then(|value| match value {
      json::Json::String(text) => Some(text.clone()),
      _ => None,
    })
    .unwrap_or_default();
  // `main` is a declared entry like `exports`/`bin`: a `main`-only
  // package whose `main` names built output must fall back to the
  // conventional source entry instead of flagging it dead.
  let mut entry_names = names;
  if !main_name.is_empty() {
    entry_names.push(main_name.clone());
  }
  let declared = !entry_names.is_empty();
  let paths: BTreeSet<String> = package
    .files(db)
    .iter()
    .map(|file| file.path(db).to_owned())
    .collect();
  let mut roots: Vec<String> = Vec::new();
  let mut unresolved: Vec<String> = Vec::new();
  for name in &entry_names {
    let rel = name.strip_prefix("./").unwrap_or(name).to_owned();
    if rel.contains('*') {
      // A pattern root (`./src/*.tg`): every bundled match is a root.
      let (pre, suf) = rel.split_once('*').unwrap_or((rel.as_str(), ""));
      let mut matched = false;
      for path in &paths {
        if path.len() >= pre.len() + suf.len() && path.starts_with(pre) && path.ends_with(suf) {
          matched = true;
          if !roots.contains(path) {
            roots.push(path.clone());
          }
        }
      }
      if !matched {
        unresolved.push(name.clone());
      }
      continue;
    }
    let mut resolved = false;
    for candidate in entry_candidates(&rel) {
      if paths.contains(&candidate) {
        if !roots.contains(&candidate) {
          roots.push(candidate);
        }
        resolved = true;
        break;
      }
    }
    if !resolved {
      unresolved.push(name.clone());
    }
  }
  // Only an unresolved entry that looks like built CODE output
  // (`is_built_code_entry`) is stood in for by the conventional
  // source entries (and the `main` field's source equivalent when
  // `main` itself is built code), unioned with the resolved roots
  // rather than only when none resolved: built output in a mixed
  // map whose other entries resolve, or a `main`-only built entry.
  // Asset entries (a `./package.json` export, a `.json` target, …)
  // never trigger the fallback,
  // so they cannot silently root `src/index.tg`/`src/main.tg` and
  // suppress real dead-code warnings beside a resolved entry. A
  // readable `package.json` declaring nothing roots on the
  // conventional entries alone. With no readable `package.json`
  // this function has already returned, so that case stays silent.
  let built_unresolved: Vec<String> = unresolved
    .iter()
    .filter(|name| is_built_code_entry(name, &paths))
    .cloned()
    .collect();
  if !built_unresolved.is_empty() || !declared {
    let main_for_fallback = if is_built_code_entry(&main_name, &paths) {
      main_name.as_str()
    } else {
      ""
    };
    for candidate in conventional_entry_candidates(&built_unresolved, main_for_fallback) {
      if paths.contains(&candidate) && !roots.contains(&candidate) {
        roots.push(candidate);
      }
    }
  }
  EntryRoots { declared, roots }
}

/// Whether unresolved declared entry `name` looks like built CODE
/// output, the only kind that triggers the conventional-entry
/// fallback. A code extension (`.js`/`.mjs`/`.cjs`/`.ts`/`.tsx`/
/// `.mts`/`.cts`) decides first — so an asset under an output
/// directory (`./dist/data.json`, a `./package.json` export)
/// never triggers, and a code wrapper outside one (`./bin/cli.mjs`,
/// pinned by test: `.mjs` is built code, same class as `.js`)
/// always does. Extensionless entries trigger on a `dist/` segment
/// or when their stem maps (output directory swapped for `src`,
/// or stem under `src`) to a source file in `paths`.
fn is_built_code_entry(name: &str, paths: &BTreeSet<String>) -> bool {
  if name.is_empty() {
    return false;
  }
  let rel = name.strip_prefix("./").unwrap_or(name);
  let last = rel.rsplit('/').next().unwrap_or(rel);
  if let Some((_, ext)) = last.rsplit_once('.') {
    return matches!(
      ext.trim_end_matches('*').to_ascii_lowercase().as_str(),
      "js" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts"
    );
  }
  rel.split('/').any(|segment| segment == "dist")
    || source_equivalents(name)
      .iter()
      .any(|candidate| paths.contains(candidate))
}

/// The conventional source entry paths that stand in for declared
/// entries (`exports`/`bin`/`main`) naming built output, in
/// preference order: `src/index.tg`, then `src/main.tg`, then the
/// source equivalent of each unresolved string and of `main` — the
/// same path with a togi extension, its output directory (`dist`,
/// `lib`, `build`, `out`) swapped for `src`, or its stem under
/// `src` (`./dist/index.js` → `src/index.tg`). With no strings at
/// all only the `src/index`/`src/main` defaults remain.
fn conventional_entry_candidates(names: &[String], main_name: &str) -> Vec<String> {
  let mut out: Vec<String> = Vec::new();
  let mut push = |candidate: String| {
    if !out.contains(&candidate) {
      out.push(candidate);
    }
  };
  for base in ["src/index", "src/main"] {
    push(format!("{base}.tg"));
    push(format!("{base}.tgx"));
  }
  let mut declared: Vec<&str> = names.iter().map(String::as_str).collect();
  if !main_name.is_empty() {
    declared.push(main_name);
  }
  for name in declared {
    for candidate in source_equivalents(name) {
      push(candidate);
    }
  }
  out
}

/// The package-relative togi source paths a built-output entry
/// string may correspond to: the path restemmed to `.tg`/`.tgx`
/// (with its output directory swapped for `src`), and its stem
/// under `src`.
fn source_equivalents(name: &str) -> Vec<String> {
  let rel = name.strip_prefix("./").unwrap_or(name);
  let stem = match rel.rsplit_once('.') {
    Some((stem, ext))
      if matches!(
        ext.to_ascii_lowercase().as_str(),
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts"
      ) =>
      stem,
    _ => rel,
  }
  .trim_end_matches(".d");
  let mut out = Vec::new();
  let mut push = |candidate: String| {
    if !out.contains(&candidate) {
      out.push(candidate);
    }
  };
  let swapped = match stem.split_once('/') {
    Some(("dist" | "lib" | "build" | "out", rest)) => Some(format!("src/{rest}")),
    _ => None,
  };
  for base in [swapped.as_deref(), Some(stem)] {
    let Some(base) = base else { continue };
    push(format!("{base}.tg"));
    push(format!("{base}.tgx"));
  }
  if let Some(file) = stem.rsplit('/').next()
    && !file.is_empty()
  {
    push(format!("src/{file}.tg"));
    push(format!("src/{file}.tgx"));
  }
  out
}

/// Every string leaf of a `package.json` value (exports conditions,
/// bin maps), in written order.
fn collect_strings(value: &json::Json, out: &mut Vec<String>) {
  match value {
    json::Json::String(text) => out.push(text.clone()),
    json::Json::Array(items) =>
      for item in items {
        collect_strings(item, out);
      },
    json::Json::Object(fields) =>
      for (_, item) in fields {
        collect_strings(item, out);
      },
    _ => {},
  }
}

/// The package-relative paths entry string `rel` may name: itself,
/// with a togi extension, or as a directory with an index module.
fn entry_candidates(rel: &str) -> Vec<String> {
  let mut out = vec![rel.to_owned()];
  if Path::new(rel).extension().is_none() {
    out.push(format!("{rel}.tg"));
    out.push(format!("{rel}.tgx"));
    out.push(format!("{rel}/index.tg"));
    out.push(format!("{rel}/index.tgx"));
  }
  out
}

/// Scans one file's CST for module edges, barrel re-exports and
/// exports.
fn scan_file(
  path: &str,
  root: &TogiSyntaxNode,
  files: &BTreeMap<String, togi_db::SourceFile>,
) -> FileScan {
  let mut scan = FileScan {
    edges: BTreeSet::new(),
    direct_imports: BTreeSet::new(),
    has_unresolved_edge: false,
    barrels: Vec::new(),
    exports: Vec::new(),
    has_test_item: false,
  };
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_IMPORT_DECLARATION => {
        let Some(import) = TogiImportDeclaration::cast(node) else {
          continue;
        };
        record_edge(
          path,
          module_specifier(import.source_clause()),
          import.specifiers().is_some(),
          EdgeKind::Import,
          files,
          &mut scan,
        );
      },
      TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION => {
        let Some(decl) = TogiExportNamedDeclaration::cast(node) else {
          continue;
        };
        record_edge(
          path,
          module_specifier(decl.source_clause()),
          false,
          EdgeKind::ReExport,
          files,
          &mut scan,
        );
        for spec in &decl.specifiers() {
          let Ok(spec) = spec else {
            continue;
          };
          let Ok(name_node) = spec.name() else {
            continue;
          };
          let exported = spec
            .alias()
            .map_or_else(|| name_info(&name_node), |alias| name_info(&alias));
          scan.exports.push(exported);
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION => {
        let Some(decl) = TogiExportAllDeclaration::cast(node.clone()) else {
          continue;
        };
        let specifier = module_specifier(decl.source_clause());
        record_edge(
          path,
          specifier.clone(),
          false,
          EdgeKind::ReExport,
          files,
          &mut scan,
        );
        match decl.name() {
          // `export * as ns from …`: a named export of this module.
          Some(name_node) => scan.exports.push(name_info(&name_node)),
          // Plain `export *`: a barrel candidate (its names are the
          // target's exports, reported there when unreachable).
          None => {
            if let (Some(spec), Some(target)) = (
              specifier.as_deref(),
              specifier
                .as_deref()
                .and_then(|spec| resolve_relative(path, spec, files)),
            ) {
              scan
                .barrels
                .push((spec.to_owned(), target, node.text_trimmed_range()));
            }
          },
        }
      },
      _ => {
        if node.kind() == TogiSyntaxKind::TOGI_FN_DECLARATION
          && TogiFnDeclaration::cast(node.clone()).is_some_and(|decl| is_test_fn(&decl))
        {
          scan.has_test_item = true;
        }
        scan_declared_export(node, &mut scan);
      },
    }
  }
  scan
}

/// Whether the package-relative `path` lives under a `test/`
/// directory (ADR-0032's integration-test location).
fn is_test_dir_path(path: &str) -> bool {
  let mut segments = path.split('/').peekable();
  while let Some(segment) = segments.next() {
    if segments.peek().is_some() && segment == "test" {
      return true;
    }
  }
  false
}

/// Records the export of one declaration node whose kind carries an
/// optional `export` token (`export fn`/`struct`/`enum`/`type`/
/// `effect`), plus `export default …`. Methods (`fn Type::name`)
/// export no module-level name and stay out.
fn scan_declared_export(node: TogiSyntaxNode, scan: &mut FileScan) {
  match node.kind() {
    TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION => {
      if TogiExportDefaultDeclaration::cast(node.clone()).is_some() {
        scan
          .exports
          .push(("default".to_owned(), node.text_trimmed_range()));
      }
    },
    TogiSyntaxKind::TOGI_FN_DECLARATION => {
      if let Some(decl) = TogiFnDeclaration::cast(node)
        && decl.export_token().is_some()
        && decl.receiver().is_none()
        && let Ok(name_node) = decl.name()
      {
        scan.exports.push(name_info(&name_node));
      }
    },
    TogiSyntaxKind::TOGI_STRUCT_DECLARATION => {
      if let Some(decl) = TogiStructDeclaration::cast(node)
        && decl.export_token().is_some()
        && let Ok(name_node) = decl.name()
      {
        scan.exports.push(name_info(&name_node));
      }
    },
    TogiSyntaxKind::TOGI_ENUM_DECLARATION => {
      if let Some(decl) = TogiEnumDeclaration::cast(node)
        && decl.export_token().is_some()
        && let Ok(name_node) = decl.name()
      {
        scan.exports.push(name_info(&name_node));
      }
    },
    TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION => {
      if let Some(decl) = TogiTypeAliasDeclaration::cast(node)
        && decl.export_token().is_some()
        && let Ok(name_node) = decl.name()
      {
        scan.exports.push(name_info(&name_node));
      }
    },
    TogiSyntaxKind::TOGI_EFFECT_DECLARATION => {
      if let Some(decl) = TogiEffectDeclaration::cast(node)
        && decl.export_token().is_some()
        && let Ok(name_node) = decl.name()
      {
        scan.exports.push(name_info(&name_node));
      }
    },
    TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION => {
      if let Some(decl) = TogiEffectAliasDeclaration::cast(node)
        && decl.export_token().is_some()
        && let Ok(name_node) = decl.name()
      {
        scan.exports.push(name_info(&name_node));
      }
    },
    _ => {},
  }
}

/// Records one import/re-export edge from `path`: resolved relative
/// togi targets join `edges` (and `direct_imports` for bound
/// imports); a relative togi-looking specifier that resolves
/// nowhere marks the graph incomplete.
fn record_edge(
  path: &str,
  specifier: Option<String>,
  has_bindings: bool,
  kind: EdgeKind,
  files: &BTreeMap<String, togi_db::SourceFile>,
  scan: &mut FileScan,
) {
  let Some(specifier) = specifier else {
    return;
  };
  if let Some(target) = resolve_relative(path, &specifier, files) {
    scan.edges.insert(target.clone());
    if kind == EdgeKind::Import && has_bindings {
      scan.direct_imports.insert(target);
    }
  } else if is_relative_togi_specifier(&specifier) {
    scan.has_unresolved_edge = true;
  }
}

/// The package file a relative togi `specifier` written in the file
/// at `from_path` names: the lexical join, then the extension and
/// index candidates. `None` for bare specifiers and misses alike.
fn resolve_relative(
  from_path: &str,
  specifier: &str,
  files: &BTreeMap<String, togi_db::SourceFile>,
) -> Option<String> {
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
    .find(|candidate| files.contains_key(candidate))
}

/// Whether `specifier` looks like a relative togi module path (an
/// explicit `.tg`/`.tgx`, or extensionless): non-togi relatives
/// (stylesheets, assets) never mark the graph incomplete.
fn is_relative_togi_specifier(specifier: &str) -> bool {
  if !specifier.starts_with("./") && !specifier.starts_with("../") {
    return false;
  }
  Path::new(specifier)
    .extension()
    .is_none_or(|ext| ext.eq_ignore_ascii_case("tg") || ext.eq_ignore_ascii_case("tgx"))
}

/// The decoded module specifier of a `from '…'` clause, if any.
fn module_specifier(clause: Option<TogiModuleSourceClause>) -> Option<String> {
  let token = clause?.source().ok()?.value_token().ok()?;
  Some(decode_string_token(token.text_trimmed()))
}
