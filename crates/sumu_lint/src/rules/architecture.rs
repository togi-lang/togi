//! The `sumu/architecture` rule and `package.json` rule loading.
//!
//! Fail-closed seams (S15/#77): a `package.json` that cannot be read
//! as architecture configuration yields diagnostics, never silence;
//! every module edge (`import`, `export … from`) is checked with the
//! specifier resolved against the importing file; written effect
//! rows are expanded through effect aliases (local and imported),
//! and each function's inferred effect row is checked as well, so
//! effects performed without a written row are still named.

use std::{
  collections::{BTreeMap, BTreeSet},
  path::{Path, PathBuf},
};

use globset::GlobBuilder;
use togi_syntax::{
  AstNode as _,
  TextRange,
  TogiEffect,
  TogiEffectAliasDeclaration,
  TogiFnDeclaration,
  TogiImportDeclaration,
  TogiModuleSourceClause,
  TogiSyntaxKind,
  TogiSyntaxNode,
};

use super::helpers::name_info;
use crate::{
  ARCHITECTURE_CODE,
  ArchitectureRule,
  LintDiagnostic,
  Severity,
  allow::State,
  decode_string_token,
  json::{Json, parse_json_strict},
};

/// The nearest `package.json` at or above `path` (a file path, or a
/// directory), walking up parent directories: its directory and text.
pub(super) fn nearest_package_json(path: &Path) -> Option<(PathBuf, String)> {
  let start = if path.is_dir() {
    path.to_path_buf()
  } else {
    path
      .parent()
      .map_or_else(|| Path::new(".").to_path_buf(), Path::to_path_buf)
  };
  for dir in start.ancestors() {
    let candidate = dir.join("package.json");
    if let Ok(text) = std::fs::read_to_string(&candidate) {
      return Some((dir.to_path_buf(), text));
    }
  }
  None
}

/// Architecture rules plus the configuration problems found while
/// loading them. A non-empty `errors` means the configuration could
/// not be fully honoured; callers surface each entry as a diagnostic.
#[derive(Debug, Clone, Default)]
pub struct ArchitectureConfigLoad {
  /// The rules that parsed.
  pub rules: Vec<ArchitectureRule>,
  /// One message per configuration problem (invalid JSON, malformed
  /// rule shape, invalid glob, …), naming the source file.
  pub errors: Vec<String>,
}

/// Reads architecture rules from the nearest `package.json` at or above
/// `path`, with configuration errors collected instead of dropped.
pub fn architecture_config_for_path(path: &Path) -> ArchitectureConfigLoad {
  match nearest_package_json(path) {
    Some((dir, text)) => {
      let source = dir.join("package.json");
      architecture_config_from_package_json(&text, &source.display().to_string())
    },
    None => ArchitectureConfigLoad::default(),
  }
}

/// Reads architecture rules from the nearest `package.json` at or above
/// `path` (a file path, or a directory), walking up parent directories.
/// Returns an empty list when no such file has `togi.rules`.
///
/// Configuration problems are not reported through this legacy
/// entry point; the lint path uses
/// [`architecture_config_for_db_file`] so they surface as diagnostics.
#[must_use]
pub fn architecture_rules_for_path(path: &Path) -> Vec<ArchitectureRule> {
  architecture_config_for_path(path).rules
}

pub fn architecture_config_for_db_file(root: &str, file_path: &str) -> ArchitectureConfigLoad {
  if root.is_empty() {
    return architecture_config_for_path(Path::new(file_path));
  }
  architecture_config_for_path(&Path::new(root).join(file_path))
}

/// Parses architecture rules out of `package.json` text, collecting a
/// diagnostic message for every malformed part instead of silently
/// dropping it. `source` names the file in those messages.
#[must_use]
pub fn architecture_config_from_package_json(text: &str, source: &str) -> ArchitectureConfigLoad {
  let mut load = ArchitectureConfigLoad::default();
  let parsed = match parse_json_strict(text) {
    Ok(parsed) => parsed,
    Err(error) => {
      load
        .errors
        .push(format!("invalid architecture config in {source}: {error}"));
      return load;
    },
  };
  let Some(root) = parsed.as_object() else {
    load.errors.push(format!(
      "invalid architecture config in {source}: package.json root must be an object"
    ));
    return load;
  };
  // Only a present rules section is validated: an ordinary
  // package.json (no `togi.rules`, no top-level `rules`, no rule
  // fields under `togi`) carries no architecture configuration and
  // must not be read as a rule missing its `files` glob. The
  // root-as-a-rule fallback is gone for the same reason: npm
  // manifests legitimately carry a top-level `files` list.
  let mut saw_rules = false;
  if let Some(togi) = root.get("togi") {
    match togi {
      Json::Object(fields) =>
        if let Some(rules_value) = fields.get("rules") {
          saw_rules = true;
          load
            .rules
            .extend(rules_from_value(rules_value, source, &mut load.errors));
        } else if has_rule_fields(fields) {
          // `togi` itself written as a single rule object.
          saw_rules = true;
          load
            .rules
            .extend(rule_from_object(fields, source, &mut load.errors));
        },
      Json::Array(_) => {
        saw_rules = true;
        load
          .rules
          .extend(rules_from_value(togi, source, &mut load.errors));
      },
      _ => load.errors.push(format!(
        "invalid architecture config in {source}: `togi` must be an object or an array of rules"
      )),
    }
  }
  if !saw_rules
    && load.errors.is_empty()
    && let Some(rules_value) = root.get("rules")
  {
    load
      .rules
      .extend(rules_from_value(rules_value, source, &mut load.errors));
  }
  load
}

/// Parses architecture rules out of `package.json` text.
///
/// Accepts the ADR-0031 shape and `snake_case` field spellings; a single
/// rule object instead of a list also works. Malformed configuration
/// yields no rules here; the lint path reports it through
/// [`architecture_config_from_package_json`] instead.
#[must_use]
pub fn architecture_rules_from_package_json(text: &str) -> Vec<ArchitectureRule> {
  architecture_config_from_package_json(text, "package.json").rules
}

/// Whether an object's fields carry any rule key, i.e. the object
/// was written as a (single) rule rather than as unrelated config
/// that happens to share the `togi` namespace.
fn has_rule_fields(fields: &serde_json::Map<String, Json>) -> bool {
  [
    "files",
    "denyImports",
    "deny_imports",
    "denyEffects",
    "deny_effects",
  ]
  .iter()
  .any(|key| fields.contains_key(*key))
}

fn rules_from_value(value: &Json, source: &str, errors: &mut Vec<String>) -> Vec<ArchitectureRule> {
  match value {
    Json::Array(items) => {
      let mut rules = Vec::new();
      for (index, item) in items.iter().enumerate() {
        match item.as_object() {
          Some(fields) => rules.extend(rule_from_object(fields, source, errors)),
          None => errors.push(format!(
            "invalid architecture config in {source}: `togi.rules[{index}]` must be an object"
          )),
        }
      }
      rules
    },
    Json::Object(fields) => rule_from_object(fields, source, errors),
    _ => {
      errors.push(format!(
        "invalid architecture config in {source}: `togi.rules` must be an array or an object"
      ));
      Vec::new()
    },
  }
}

fn rule_from_object(
  fields: &serde_json::Map<String, Json>,
  source: &str,
  errors: &mut Vec<String>,
) -> Vec<ArchitectureRule> {
  let Some(files_values) = json_string_list(fields, &["files"], "files", source, errors, true)
  else {
    return Vec::new();
  };
  if files_values.contains(&String::new()) {
    errors.push(format!(
      "invalid architecture config in {source}: a rule `files` glob must not be empty"
    ));
    return Vec::new();
  }
  let deny_imports = json_string_list(
    fields,
    &["denyImports", "deny_imports"],
    "denyImports",
    source,
    errors,
    false,
  )
  .unwrap_or_default();
  let deny_effects = json_string_list(
    fields,
    &["denyEffects", "deny_effects"],
    "denyEffects",
    source,
    errors,
    false,
  )
  .unwrap_or_default();
  for pattern in files_values
    .iter()
    .chain(deny_imports.iter())
    .filter_map(|pattern| invalid_glob(pattern))
  {
    errors.push(format!(
      "invalid architecture config in {source}: invalid glob `{pattern}`"
    ));
  }
  files_values
    .into_iter()
    .map(|files| ArchitectureRule {
      files,
      deny_imports: deny_imports.clone(),
      deny_effects: deny_effects.clone(),
    })
    .collect()
}

/// The string list at the first present key among `keys`, or `None`
/// (with an error recorded) when the required/absent shape is wrong.
/// A single string is a one-element list.
fn json_string_list(
  fields: &serde_json::Map<String, Json>,
  keys: &[&str],
  label: &str,
  source: &str,
  errors: &mut Vec<String>,
  required: bool,
) -> Option<Vec<String>> {
  for key in keys {
    match fields.get(*key) {
      Some(Json::String(text)) => return Some(vec![text.clone()]),
      Some(Json::Array(items)) => {
        let mut values = Vec::new();
        let mut valid = true;
        for item in items {
          if let Some(text) = item.as_str() {
            values.push(text.to_owned());
          } else {
            valid = false;
            errors.push(format!(
              "invalid architecture config in {source}: `{label}` entries must be strings"
            ));
          }
        }
        return valid.then_some(values);
      },
      Some(_) => {
        errors.push(format!(
          "invalid architecture config in {source}: `{label}` must be a string or an array of strings"
        ));
        return None;
      },
      None => {},
    }
  }
  if required {
    errors.push(format!(
      "invalid architecture config in {source}: a rule is missing its `files` glob"
    ));
    None
  } else {
    Some(Vec::new())
  }
}

/// Whether `pattern` (as the matcher will use it) is not a valid glob.
fn invalid_glob(pattern: &str) -> Option<String> {
  let effective = if pattern.contains('/') {
    normalize_pattern(pattern)
  } else {
    pattern.to_owned()
  };
  match GlobBuilder::new(&effective)
    .literal_separator(true)
    .backslash_escape(false)
    .build()
  {
    Ok(_) => None,
    Err(_) => Some(pattern.to_owned()),
  }
}

/// Configuration errors in rules supplied programmatically (typed, so
/// only glob validity can be wrong).
pub fn architecture_rule_glob_errors(rules: &[ArchitectureRule]) -> Vec<String> {
  let mut errors = Vec::new();
  for rule in rules {
    if let Some(pattern) = invalid_glob(&rule.files) {
      errors.push(format!(
        "invalid architecture config in package.json: invalid glob `{pattern}`"
      ));
    }
    for pattern in &rule.deny_imports {
      if let Some(pattern) = invalid_glob(pattern) {
        errors.push(format!(
          "invalid architecture config in package.json: invalid glob `{pattern}`"
        ));
      }
    }
  }
  errors
}

pub(super) fn json_get<'a>(
  fields: &'a serde_json::Map<String, Json>,
  key: &str,
) -> Option<&'a Json> {
  fields.get(key)
}

/// One module edge subject to `denyImports`.
struct ModuleEdge {
  specifier: String,
  range: TextRange,
  reexport: bool,
}

/// Every `import … from` and `export … from` edge in the file, via its
/// module source clause (the carrier of the specifier token).
fn module_edges(root: &TogiSyntaxNode) -> Vec<ModuleEdge> {
  let mut edges = Vec::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_MODULE_SOURCE_CLAUSE {
      continue;
    }
    let Some(clause) = TogiModuleSourceClause::cast(node.clone()) else {
      continue;
    };
    let Ok(source) = clause.source() else {
      continue;
    };
    let Ok(token) = source.value_token() else {
      continue;
    };
    let reexport = node.parent().is_some_and(|parent| {
      matches!(
        parent.kind(),
        TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION | TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION
      )
    });
    let is_import = node
      .parent()
      .is_some_and(|parent| parent.kind() == TogiSyntaxKind::TOGI_IMPORT_DECLARATION);
    if !reexport && !is_import {
      continue;
    }
    edges.push(ModuleEdge {
      specifier: decode_string_token(token.text_trimmed()),
      range: token.text_trimmed_range(),
      reexport,
    });
  }
  edges
}

/// Effect alias expansion: alias name → the term names it stands for,
/// for aliases declared in this file and aliases imported into it
/// (resolved through the package, following re-exports).
fn effect_alias_map(
  db: &togi_db::Database,
  package: togi_db::Package,
  root: &TogiSyntaxNode,
  file_path: &str,
) -> BTreeMap<String, Vec<String>> {
  let mut aliases = BTreeMap::new();
  collect_alias_decls(root, &mut aliases);
  // Imported aliases: `import { App } from '…'`, optionally renamed.
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_IMPORT_DECLARATION {
      continue;
    }
    let Some(import) = TogiImportDeclaration::cast(node) else {
      continue;
    };
    let Some(clause) = import.source_clause() else {
      continue;
    };
    let Ok(source) = clause.source() else {
      continue;
    };
    let Ok(token) = source.value_token() else {
      continue;
    };
    let specifier = decode_string_token(token.text_trimmed());
    let Some(target) = target_package_file(db, package, file_path, &specifier) else {
      continue;
    };
    let Some(named) = import.specifiers() else {
      continue;
    };
    let togi_syntax::AnyTogiImportSpecifiers::TogiNamedImports(named) = named else {
      continue;
    };
    for spec in &named.specifiers() {
      let Ok(spec) = spec else { continue };
      let Ok(imported_node) = spec.name() else {
        continue;
      };
      let imported = name_info(&imported_node).0;
      let local = spec
        .alias()
        .map_or_else(|| imported.clone(), |alias| name_info(&alias).0);
      if let Some(terms) = alias_terms_in(db, package, target, &imported, &mut BTreeSet::new()) {
        aliases.insert(local, terms);
      }
    }
  }
  aliases
}

fn collect_alias_decls(root: &TogiSyntaxNode, aliases: &mut BTreeMap<String, Vec<String>>) {
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION {
      continue;
    }
    let Some(decl) = TogiEffectAliasDeclaration::cast(node) else {
      continue;
    };
    let Ok(name_node) = decl.name() else { continue };
    let name = name_info(&name_node).0;
    let Ok(effects) = decl.effects() else {
      continue;
    };
    aliases.insert(name, effect_term_names(effects.syntax()));
  }
}

/// The alias term names written in an effect-row subtree.
fn effect_term_names(row: &TogiSyntaxNode) -> Vec<String> {
  let mut names = Vec::new();
  for node in row.descendants() {
    if node.kind() == TogiSyntaxKind::TOGI_EFFECT
      && let Some(effect) = TogiEffect::cast(node)
      && let Ok(name_node) = effect.name()
    {
      names.push(name_info(&name_node).0);
    }
  }
  names
}

/// The terms of alias `name` declared (or re-exported) in `file`:
/// the alias declaration's own row, following `export { … } from`
/// and `export * from` back to the declaring file.
fn alias_terms_in(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  name: &str,
  visited: &mut BTreeSet<(String, String)>,
) -> Option<Vec<String>> {
  let path = file.path(db).to_owned();
  if !visited.insert((path.clone(), name.to_owned())) {
    return None;
  }
  let root = togi_db::parse(db, file).syntax();
  let mut local = BTreeMap::new();
  collect_alias_decls(&root, &mut local);
  if let Some(terms) = local.get(name) {
    return Some(terms.clone());
  }
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION => {
        let Some(decl) = togi_syntax::TogiExportNamedDeclaration::cast(node) else {
          continue;
        };
        let Some(specifier) = module_specifier_of(decl.source_clause()) else {
          continue;
        };
        for spec in &decl.specifiers() {
          let Ok(spec) = spec else { continue };
          let Ok(name_node) = spec.name() else { continue };
          let exported = spec
            .alias()
            .map_or_else(|| name_info(&name_node).0, |alias| name_info(&alias).0);
          if exported != name {
            continue;
          }
          let imported = name_info(&name_node).0;
          if let Some(target) = target_package_file(db, package, &path, &specifier)
            && let Some(terms) = alias_terms_in(db, package, target, &imported, visited)
          {
            return Some(terms);
          }
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_ALL_DECLARATION => {
        let Some(decl) = togi_syntax::TogiExportAllDeclaration::cast(node) else {
          continue;
        };
        if decl.name().is_some() {
          continue;
        }
        let Some(specifier) = module_specifier_of(decl.source_clause()) else {
          continue;
        };
        if let Some(target) = target_package_file(db, package, &path, &specifier)
          && let Some(terms) = alias_terms_in(db, package, target, name, visited)
        {
          return Some(terms);
        }
      },
      _ => {},
    }
  }
  None
}

fn module_specifier_of(clause: Option<TogiModuleSourceClause>) -> Option<String> {
  let token = clause?.source().ok()?.value_token().ok()?;
  Some(decode_string_token(token.text_trimmed()))
}

/// The package file a relative `specifier` written in the file at
/// `from_path` names (lexical join, then extension/index candidates).
fn target_package_file(
  db: &togi_db::Database,
  package: togi_db::Package,
  from_path: &str,
  specifier: &str,
) -> Option<togi_db::SourceFile> {
  if !specifier.starts_with("./") && !specifier.starts_with("../") {
    return None;
  }
  let joined = resolve_relative(from_path, specifier);
  for candidate in [
    joined.clone(),
    format!("{joined}.tg"),
    format!("{joined}.tgx"),
    format!("{joined}/index.tg"),
    format!("{joined}/index.tgx"),
  ] {
    if let Some(file) = togi_db::package_file(db, package, candidate) {
      return Some(file);
    }
  }
  None
}

/// Expands an effect name through the alias map (the name itself plus
/// everything its alias stands for, transitively).
fn expand_effect(name: &str, aliases: &BTreeMap<String, Vec<String>>) -> BTreeSet<String> {
  let mut expanded = BTreeSet::new();
  let mut queue = vec![name.to_owned()];
  expanded.insert(name.to_owned());
  while let Some(current) = queue.pop() {
    if let Some(terms) = aliases.get(&current) {
      for term in terms {
        if expanded.insert(term.clone()) {
          queue.push(term.clone());
        }
      }
    }
  }
  expanded
}

pub fn check_architecture(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  root: &TogiSyntaxNode,
  file_path: &str,
  rules: &[ArchitectureRule],
  state: &mut State,
) {
  if rules.is_empty() {
    return;
  }
  let applicable: Vec<&ArchitectureRule> = rules
    .iter()
    .filter(|rule| glob_matches(&rule.files, file_path))
    .collect();
  if applicable.is_empty() {
    return;
  }
  // Module edges: imports and re-exports alike, matched against the
  // specifier as written and resolved into the package.
  for edge in module_edges(root) {
    for rule in &applicable {
      if let Some(pattern) = rule
        .deny_imports
        .iter()
        .find(|pattern| import_matches(pattern, &edge.specifier, file_path, &rule.files))
      {
        let kind = if edge.reexport { "re-export" } else { "import" };
        state.push(
          LintDiagnostic::new(
            ARCHITECTURE_CODE,
            Severity::Error,
            format!(
              "{kind} `{}` is forbidden in `{}` by architecture rule (denyImports: `{pattern}`)",
              edge.specifier, rule.files
            ),
            edge.range,
          )
          .with_hint("remove the import, or move this file out of the rule's `files` glob"),
        );
        break;
      }
    }
  }
  // Written effect rows, expanded through effect aliases: a row
  // naming `App` where `App = Js + Async` performs both.
  let aliases = effect_alias_map(db, package, root, file_path);
  let effects = state.effects.clone();
  for (effect_name, range) in &effects {
    let expanded = expand_effect(effect_name, &aliases);
    for rule in &applicable {
      let mut emitted = false;
      for denied in &rule.deny_effects {
        if !expanded.contains(denied) {
          continue;
        }
        emitted = true;
        let message = if *denied == *effect_name {
          format!(
            "effect `{effect_name}` is forbidden in `{}` by architecture rule (denyEffects)",
            rule.files
          )
        } else {
          format!(
            "effect `{denied}` (via `{effect_name}`) is forbidden in `{}` by architecture rule (denyEffects)",
            rule.files
          )
        };
        state.push(
          LintDiagnostic::new(ARCHITECTURE_CODE, Severity::Error, message, *range).with_hint(
            "handle the effect locally or move this code out of the rule's `files` glob",
          ),
        );
      }
      if emitted {
        break;
      }
    }
  }
  // Inferred rows: each function's performed effects (the type
  // checker's row — declared rows lowered, undeclared rows inferred)
  // are checked too, so an effect performed with no written row is
  // named at the function's name.
  if applicable.iter().any(|rule| !rule.deny_effects.is_empty()) {
    check_inferred_effects(db, package, file, root, &applicable, &aliases, state);
  }
}

/// Checks the inferred effect row of every function item in `file`.
/// The queries are salsa-cached per database and run only for files
/// an architecture rule with `denyEffects` applies to.
fn check_inferred_effects(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  root: &TogiSyntaxNode,
  applicable: &[&ArchitectureRule],
  aliases: &BTreeMap<String, Vec<String>>,
  state: &mut State,
) {
  // CST functions by name, in source order: (decl range, name range).
  let mut cst_fns: BTreeMap<String, Vec<(TextRange, TextRange)>> = BTreeMap::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_FN_DECLARATION {
      continue;
    }
    let Some(decl) = TogiFnDeclaration::cast(node.clone()) else {
      continue;
    };
    let Ok(name_node) = decl.name() else { continue };
    let (name, name_range) = name_info(&name_node);
    cst_fns
      .entry(name)
      .or_default()
      .push((node.text_range_with_trivia(), name_range));
  }
  if cst_fns.is_empty() {
    return;
  }
  let written = state.effects.clone();
  let tree = togi_hir::module_item_tree(db, file);
  let mut used: BTreeMap<String, usize> = BTreeMap::new();
  for item in &tree.items {
    let togi_hir::Item::Function(fn_item) = item else {
      continue;
    };
    let Some(candidates) = cst_fns.get(&fn_item.name) else {
      continue;
    };
    let ordinal = used.entry(fn_item.name.clone()).or_default();
    let Some(&(decl_range, name_range)) = candidates.get(*ordinal) else {
      continue;
    };
    *ordinal += 1;
    let row = togi_types::fn_effect_row(db, package, file, fn_item.id);
    for app in row.sorted_effects() {
      let Some(rule) = applicable
        .iter()
        .find(|rule| rule.deny_effects.contains(&app.name))
      else {
        continue;
      };
      // Covered when a written token inside this declaration already
      // expands to the denied effect (the written pass named it).
      let covered = written.iter().any(|(written_name, written_range)| {
        written_range.start() >= decl_range.start()
          && written_range.end() <= decl_range.end()
          && expand_effect(written_name, aliases).contains(&app.name)
      });
      if covered {
        continue;
      }
      state.push(
        LintDiagnostic::new(
          ARCHITECTURE_CODE,
          Severity::Error,
          format!(
            "effect `{}` is performed by `{}` but forbidden in `{}` by architecture rule (denyEffects)",
            app.name, fn_item.name, rule.files
          ),
          name_range,
        )
        .with_hint("handle the effect locally or move this code out of the rule's `files` glob"),
      );
    }
  }
}

/// Segments of a path/pattern with `.` and empty segments dropped
/// (`..` kept): the normal form comparisons below work in.
fn path_segments(path: &str) -> Vec<String> {
  path
    .split('/')
    .filter(|segment| !matches!(*segment, "" | "."))
    .map(ToOwned::to_owned)
    .collect()
}

fn import_matches(pattern: &str, specifier: &str, file_path: &str, rule_files: &str) -> bool {
  let specifier_segments = path_segments(specifier);
  let specifier_norm = specifier_segments.join("/");
  let resolved = resolve_relative(file_path, specifier);
  let pattern_segments = path_segments(pattern);
  let pattern_norm = pattern_segments.join("/");
  // 1. Legacy: pattern as written against the specifier as written
  //    and against its file-relative resolution.
  for candidate in [&specifier_norm, &resolved] {
    if candidate_matches(&pattern_norm, candidate) {
      return true;
    }
  }
  // 2. Pattern resolved against the rule's `files` base directory
  //    (`src/domain/**` + `../ui/**` → `src/ui/**`) against the
  //    specifier resolved against the importing file.
  if pattern_segments
    .first()
    .is_some_and(|segment| segment == "..")
  {
    let mut base: Vec<String> = Vec::new();
    for segment in rule_files.split('/') {
      if segment.is_empty()
        || segment.contains('*')
        || segment.contains('?')
        || segment.contains('[')
      {
        break;
      }
      base.push(segment.to_owned());
    }
    let mut pat: Vec<String> = base;
    for segment in &pattern_segments {
      if segment == ".." {
        if matches!(pat.last().map(String::as_str), Some("..") | None) {
          pat.push("..".to_owned());
        } else {
          pat.pop();
        }
      } else {
        pat.push(segment.clone());
      }
    }
    if candidate_matches(&pat.join("/"), &resolved) {
      return true;
    }
  }
  // 3. A `../`-relative pattern stripped of its leading `..` segments
  //    against every suffix of the resolved target, for specifiers
  //    that themselves escape with `..` (`../../ui/x.tg` reaches the
  //    same `ui/` tree `../ui/**` names from the domain directory).
  if specifier_segments.iter().any(|segment| segment == "..") {
    let skip = pattern_segments
      .iter()
      .position(|segment| segment != ".." && segment != ".")
      .unwrap_or(pattern_segments.len());
    let stripped = &pattern_segments[skip ..];
    if stripped.len() > 1 || stripped.iter().any(|s| s.contains('*') || s.contains('?')) {
      let stripped_pattern = stripped.join("/");
      let resolved_segments: Vec<&str> = resolved.split('/').collect();
      for start in 0 .. resolved_segments.len() {
        if candidate_matches(&stripped_pattern, &resolved_segments[start ..].join("/")) {
          return true;
        }
      }
    }
  }
  false
}

fn candidate_matches(pattern: &str, candidate: &str) -> bool {
  let candidate = candidate.strip_prefix("./").unwrap_or(candidate);
  let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
  if pattern.contains('*') || pattern.contains('?') || pattern.contains('[') {
    glob_matches(pattern, candidate)
  } else {
    candidate == pattern
      || candidate
        .strip_prefix(pattern)
        .is_some_and(|rest| rest.starts_with('/'))
  }
}

fn resolve_relative(file_path: &str, specifier: &str) -> String {
  let mut parts: Vec<&str> = file_path
    .rsplit_once('/')
    .map_or_else(Vec::new, |(dir, _)| dir.split('/').collect());
  for segment in specifier.split('/') {
    match segment {
      "" | "." => {},
      ".." => {
        parts.pop();
      },
      other => parts.push(other),
    }
  }
  parts.join("/")
}

/// Glob match with `**` (any number of whole segments), `*` (any run
/// inside a segment) and `?` (one character). A pattern without `/`
/// matches against the file's basename.
fn glob_matches(pattern: &str, path: &str) -> bool {
  let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
  let path = path.strip_prefix("./").unwrap_or(path);
  if !pattern.contains('/') {
    // With `literal_separator`, a slash-less pattern cannot match a path
    // containing `/` (and `*`/`?` never cross it), so matching the basename
    // alone preserves the old basename-or-full-path behaviour.
    let basename = path.rsplit('/').next().unwrap_or(path);
    return globset_matches(pattern, basename);
  }
  let pattern = normalize_pattern(pattern);
  let path = path
    .split('/')
    .filter(|segment| !segment.is_empty())
    .collect::<Vec<_>>()
    .join("/");
  if globset_matches(&pattern, &path) {
    return true;
  }
  // The old matcher treated a trailing `**` as zero or more segments, so
  // `src/domain/**` also matched `src/domain`; globset requires the
  // separator, so retry with trailing `**` segments stripped.
  let mut stripped = pattern.as_str();
  while let Some(prefix) = stripped.strip_suffix("/**") {
    if globset_matches(prefix, &path) {
      return true;
    }
    stripped = prefix;
  }
  false
}

/// Rewrites a slash-containing pattern for globset, preserving the old
/// matcher's segment handling: empty segments are dropped, and a segment
/// starting with `**` (e.g. `**.tg`) becomes `**` plus a single-segment
/// wildcard (`**/*.tg`), so it still matches at any depth.
fn normalize_pattern(pattern: &str) -> String {
  let mut segments: Vec<String> = Vec::new();
  for segment in pattern.split('/').filter(|segment| !segment.is_empty()) {
    if segment.len() > 2 && segment.starts_with("**") {
      let rest = segment.trim_start_matches('*');
      segments.push("**".to_owned());
      segments.push(format!("*{rest}"));
    } else {
      segments.push(segment.to_owned());
    }
  }
  segments.join("/")
}

fn globset_matches(pattern: &str, path: &str) -> bool {
  // `literal_separator` keeps `*` (and `?`) inside a single segment, as the
  // old segment matcher did; `backslash_escape` stays off because the old
  // matcher had no escape mechanism and treated `\` literally. Invalid
  // patterns (unclosed character class, ...) simply do not match (the
  // configuration loader reports them as diagnostics).
  let Ok(glob) = GlobBuilder::new(pattern)
    .literal_separator(true)
    .backslash_escape(false)
    .build()
  else {
    return false;
  };
  glob.compile_matcher().is_match(path)
}
