//! `TSDoc` checks (ADR-0010, ADR-0013 row 13.6).
//!
//! Doc comments (`/** ... */`) are trivia in the CST; they are read
//! through the typed `TogiFnDeclaration::doc_comments()` accessor from
//! `togi_syntax` (the leading-trivia pieces of the declaration's first
//! token), never by re-lexing the source text.
//!
//! - `sumu/tsdoc-param`: a typed `@param {type}` tag (tags carry no
//!   types, ADR-0010), an `@param` naming no parameter, a duplicate
//!   `@param`, or a documented parameter with no matching `@param`
//!   when the function carries a doc comment.
//! - `sumu/tsdoc-deprecated`: a call to a free function documented
//!   `@deprecated`, naming the replacement parsed from the tag text
//!   (`use X instead`) when `X` resolves to a declaration in this file.
//! - `sumu/tsdoc-throws`: a bare call to a free function documented
//!   `@throws`; a call whose result is handled with `.try` (or `?`
//!   propagation) on its postfix spine is clean.
//!
//! The deprecated/throws registries are built from the free function
//! declarations of the same file (lint is syntax-based per file, like
//! the other rules here), plus one package-wide registry for
//! `@deprecated`: an imported binding whose relative specifier
//! resolves to another module of the same package looks that module's
//! exported `@deprecated` entries up by the imported name, so a call
//! through the import warns like a same-file call. `.d.ts` `JSDoc`
//! and re-export chains through barrels are not read. A call only
//! counts when its callee is a plain unqualified name that no
//! enclosing parameter or local binding shadows (and, for an imported
//! name, that no same-file top-level `fn` declaration rebinds), so
//! member calls (`s.oldFn(1)`), qualified calls (`other::oldFn(1)`),
//! and free calls to a deprecated method's name never fire. Method
//! `@deprecated` / `@throws` handling is out of scope here.

use std::collections::{BTreeMap, BTreeSet};

use sumu_migrate::shadow_bindings::{
  ShadowBindingOptions,
  collect_shadow_bindings,
  is_nested_fn,
  is_shadowed,
};
use togi_syntax::{
  AnyTogiImportSpecifiers,
  AstNode as _,
  TextRange,
  TogiCallExpression,
  TogiEffectAliasDeclaration,
  TogiEffectDeclaration,
  TogiEnumDeclaration,
  TogiExportNamedDeclaration,
  TogiFnDeclaration,
  TogiIdentifierPattern,
  TogiImportDeclaration,
  TogiMemberExpression,
  TogiPathExpression,
  TogiStructDeclaration,
  TogiSyntaxKind,
  TogiSyntaxNode,
  TogiTypeAliasDeclaration,
};

use super::naming::ignored_name;
use crate::{
  DEPRECATED_CODE,
  LintDiagnostic,
  Severity,
  TSDOC_PARAM_CODE,
  TSDOC_THROWS_CODE,
  allow::State,
  decode_string_token,
  rules::helpers::name_info,
};

/// One parsed `@param` tag.
struct ParamTag {
  name: Option<String>,
  ty: Option<String>,
  range: TextRange,
}

/// The `TSDoc` facts parsed from one declaration's doc comments.
#[derive(Default)]
struct DocFacts {
  has_doc: bool,
  params: Vec<ParamTag>,
  deprecated: Option<String>,
  throws: Option<String>,
}

/// One `@deprecated` registry entry: the resolved replacement name
/// (when the tag names one that resolves in the declaring file) and
/// the trimmed tag text.
pub type DeprecatedEntry = (Option<String>, String);

/// Per-file view of the package `@deprecated` registry: local import
/// binding name -> the declaring module's entry for that import.
pub type ImportedDeprecated = BTreeMap<String, DeprecatedEntry>;

/// Checks the `TSDoc` rules over one file. `imported` holds the
/// `@deprecated` entries this file's import bindings resolve to in
/// other modules of the same package (see
/// [`package_imported_deprecated`]); same-file declarations in
/// `root` take precedence over it.
pub fn check_tsdoc(root: &TogiSyntaxNode, imported: &ImportedDeprecated, state: &mut State) {
  let known_names = collect_known_names(root);
  let mut deprecated: BTreeMap<String, (Option<String>, String)> = BTreeMap::new();
  let mut throws: BTreeMap<String, Option<String>> = BTreeMap::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_FN_DECLARATION {
      continue;
    }
    let Some(decl) = TogiFnDeclaration::cast(node.clone()) else {
      continue;
    };
    let (fn_name, _) = decl.name().map_or_else(
      |_| (String::new(), node.text_trimmed_range()),
      |name| name_info(&name),
    );
    let facts = parse_doc_facts(&decl);
    check_param_tags(&decl, &fn_name, &facts, state);
    // Only free functions enter the registries: a method's tag must not
    // fire on a bare-name call (`fn S::oldMeth` vs `oldMeth(1)`).
    if !fn_name.is_empty() && decl.receiver().is_none() {
      if let Some(text) = &facts.deprecated {
        deprecated.insert(
          fn_name.clone(),
          (replacement_from(text, &known_names), text.trim().to_owned()),
        );
      }
      if let Some(text) = &facts.throws {
        throws.insert(fn_name.clone(), nonempty(text.as_str()));
      }
    }
  }
  let bindings = collect_shadow_bindings(root, ShadowBindingOptions {
    include_bogus_owner: false,
    skip_variant_refs: false,
  });
  check_tagged_calls(root, &deprecated, &throws, imported, &bindings, state);
}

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
  let token = clause?.source().ok()?.value().ok()?;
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
fn collect_known_names(root: &TogiSyntaxNode) -> BTreeSet<String> {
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

fn nonempty(text: &str) -> Option<String> {
  let trimmed = text.trim();
  if trimmed.is_empty() {
    None
  } else {
    Some(trimmed.to_owned())
  }
}

/// Parses every doc-comment piece of `decl` into `TSDoc` facts.
fn parse_doc_facts(decl: &TogiFnDeclaration) -> DocFacts {
  let mut facts = DocFacts::default();
  for piece in decl.doc_comments() {
    facts.has_doc = true;
    let range = piece.text_range();
    parse_doc_block(piece.text(), range, &mut facts);
  }
  facts
}

/// Parses one `/** ... */` block line by line. A tag line starts with
/// `@name` (after the optional leading `*`); following lines continue
/// the current tag's text until the next tag.
fn parse_doc_block(text: &str, range: TextRange, facts: &mut DocFacts) {
  let inner = text
    .strip_prefix("/**")
    .and_then(|rest| rest.strip_suffix("*/"))
    .unwrap_or(text);
  // The current tag's name across continuation lines; empty before
  // the first tag.
  let mut current_tag = String::new();
  for raw_line in inner.lines() {
    let without_star = raw_line.trim_start().strip_prefix('*').map_or_else(
      || raw_line.trim_start().to_owned(),
      |rest| rest.strip_prefix(' ').unwrap_or(rest).to_owned(),
    );
    let line = without_star.trim_end();
    let tag = parse_tag_head(line);
    if let Some((name, rest)) = tag {
      current_tag.clone_from(&name);
      match name.as_str() {
        "param" => {
          let (param_name, ty) = parse_param_rest(rest);
          facts.params.push(ParamTag {
            name: param_name,
            ty,
            range,
          });
        },
        "deprecated" => facts.deprecated = Some(rest.trim().to_owned()),
        "throws" => facts.throws = Some(rest.trim().to_owned()),
        _ => {},
      }
      continue;
    }
    if current_tag.is_empty() || line.trim().is_empty() {
      continue;
    }
    match current_tag.as_str() {
      "deprecated" => append_text(&mut facts.deprecated, line),
      "throws" => append_text(&mut facts.throws, line),
      _ => {},
    }
  }
}

fn append_text(slot: &mut Option<String>, line: &str) {
  if let Some(text) = slot {
    text.push(' ');
    text.push_str(line.trim());
  }
}

/// If `line` starts a tag (`@param ...`), returns the tag name and the
/// rest of the line after it.
fn parse_tag_head(line: &str) -> Option<(String, &str)> {
  let rest = line.trim_start().strip_prefix('@')?;
  let name_len = rest
    .bytes()
    .take_while(|byte| byte.is_ascii_alphabetic() || *byte == b'-')
    .count();
  if name_len == 0 {
    return None;
  }
  Some((rest[.. name_len].to_owned(), &rest[name_len ..]))
}

/// Parses the rest of an `@param` line: an optional `{type}` (which
/// `TSDoc` forbids here — ADR-0010) followed by the parameter name.
fn parse_param_rest(rest: &str) -> (Option<String>, Option<String>) {
  let rest = rest.trim_start();
  if let Some(typed) = rest.strip_prefix('{') {
    if let Some(close) = balanced_close(typed) {
      let ty = typed[.. close].trim().to_owned();
      return (parse_param_name(&typed[close + 1 ..]), Some(ty));
    }
    return (None, Some(typed.trim().to_owned()));
  }
  (parse_param_name(rest), None)
}

/// Locates the `}` closing a `{` type, honoring nested braces.
fn balanced_close(text: &str) -> Option<usize> {
  let mut depth = 1_usize;
  for (index, character) in text.char_indices() {
    match character {
      '{' => depth += 1,
      '}' => {
        depth -= 1;
        if depth == 0 {
          return Some(index);
        }
      },
      _ => {},
    }
  }
  None
}

/// Reads the parameter name off an `@param` rest: a bare identifier,
/// or an optional `[name]` / `[name=default]`, up to a `:` separator.
fn parse_param_name(rest: &str) -> Option<String> {
  let rest = rest.trim_start();
  if let Some(bracketed) = rest.strip_prefix('[') {
    let close = bracketed.find(']')?;
    let name = bracketed[.. close].split('=').next()?.trim();
    return valid_ident(name);
  }
  let token: String = rest
    .chars()
    .take_while(|character| character.is_alphanumeric() || *character == '_' || *character == '$')
    .collect();
  valid_ident(&token)
}

fn valid_ident(token: &str) -> Option<String> {
  let first = token.chars().next()?;
  if !(first.is_alphabetic() || first == '_' || first == '$') {
    return None;
  }
  Some(token.to_owned())
}

/// The declaration's parameters: (name, range) of each simple
/// identifier parameter, plus every identifier bound by any parameter
/// pattern (destructuring names a `@param` may refer to without
/// itself being required), and `self` for a method receiver.
fn declared_params(decl: &TogiFnDeclaration) -> (Vec<(String, TextRange)>, BTreeSet<String>) {
  let mut simple_params: Vec<(String, TextRange)> = Vec::new();
  let mut known: BTreeSet<String> = BTreeSet::new();
  if decl.receiver().is_some() {
    known.insert("self".to_owned());
  }
  if let Ok(parameters) = decl.parameters() {
    for parameter in &parameters.items() {
      let Ok(parameter) = parameter else {
        continue;
      };
      let Ok(pattern) = parameter.pattern() else {
        continue;
      };
      let pattern_node = pattern.syntax().clone();
      let mut bound: Vec<(String, TextRange)> = Vec::new();
      for descendant in pattern_node.descendants() {
        if descendant.kind() != TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN {
          continue;
        }
        if let Some(identifier) = TogiIdentifierPattern::cast(descendant)
          && let Ok(name_node) = identifier.name()
        {
          bound.push(name_info(&name_node));
        }
      }
      for (name, _) in &bound {
        known.insert(name.clone());
      }
      if pattern_node.kind() == TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN && bound.len() == 1 {
        simple_params.push(bound.into_iter().next().expect("checked len == 1"));
      }
    }
  }
  (simple_params, known)
}

/// Diagnoses `@param` tags against the declaration's parameters.
fn check_param_tags(decl: &TogiFnDeclaration, fn_name: &str, facts: &DocFacts, state: &mut State) {
  if !facts.has_doc {
    return;
  }
  let (simple_params, known) = declared_params(decl);

  let mut seen: BTreeSet<String> = BTreeSet::new();
  for tag in &facts.params {
    if let Some(ty) = &tag.ty {
      let shown_name = tag.name.as_deref().unwrap_or("?");
      state.push(
        LintDiagnostic::new(
          TSDOC_PARAM_CODE,
          Severity::Warning,
          format!(
            "`@param {{{ty}}} {shown_name}` carries a type in the TSDoc of `{fn_name}`; `@param` tags carry no types in togi (ADR-0010)"
          ),
          tag.range,
        )
        .with_hint("remove the `{...}` type: the parameter's type is declared in the signature"),
      );
    }
    let Some(name) = &tag.name else {
      state.push(
        LintDiagnostic::new(
          TSDOC_PARAM_CODE,
          Severity::Warning,
          format!("`@param` tag in the TSDoc of `{fn_name}` gives no parameter name"),
          tag.range,
        )
        .with_hint("add the parameter name after `@param`, e.g. `@param x what x stands for`"),
      );
      continue;
    };
    if !seen.insert(name.clone()) {
      state.push(
        LintDiagnostic::new(
          TSDOC_PARAM_CODE,
          Severity::Warning,
          format!("duplicate `@param {name}` tag in the TSDoc of `{fn_name}`"),
          tag.range,
        )
        .with_hint(format!("remove the duplicate `@param {name}` tag")),
      );
      continue;
    }
    if !known.contains(name) {
      state.push(
        LintDiagnostic::new(
          TSDOC_PARAM_CODE,
          Severity::Warning,
          format!("`@param {name}` does not match any parameter of `{fn_name}`"),
          tag.range,
        )
        .with_hint(format!(
          "rename it to a declared parameter of `{fn_name}`, or remove it"
        )),
      );
    }
  }

  for (name, range) in &simple_params {
    if ignored_name(name) || seen.contains(name) {
      continue;
    }
    state.push(
      LintDiagnostic::new(
        TSDOC_PARAM_CODE,
        Severity::Warning,
        format!(
          // No enclosing-function name: the range points at the
          // parameter itself, which identifies it.
          "parameter `{name}` is missing a matching `@param` tag in its TSDoc"
        ),
        *range,
      )
      .with_hint(format!(
        "add `@param {name} what {name} stands for` to the TSDoc"
      )),
    );
  }
}

/// Warns at call sites of `@deprecated` free functions declared in
/// this file or imported from a same-package module (`imported`,
/// keyed by local binding) and of `@throws` free functions declared
/// here. Only a plain unqualified callee name that no enclosing
/// parameter/local binding shadows counts: member calls, qualified
/// (`a::f`) calls, and shadowed names never fire, so a hit resolves
/// to the declaration carrying the tag. A same-file declaration
/// wins over an imported entry of the same name.
fn check_tagged_calls(
  root: &TogiSyntaxNode,
  deprecated: &BTreeMap<String, (Option<String>, String)>,
  throws: &BTreeMap<String, Option<String>>,
  imported: &ImportedDeprecated,
  bindings: &BTreeMap<String, Vec<TextRange>>,
  state: &mut State,
) {
  if deprecated.is_empty() && throws.is_empty() && imported.is_empty() {
    return;
  }
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_CALL_EXPRESSION {
      continue;
    }
    let Some(call) = TogiCallExpression::cast(node.clone()) else {
      continue;
    };
    let Ok(callee) = call.callee() else {
      continue;
    };
    if callee.syntax().kind() != TogiSyntaxKind::TOGI_PATH_EXPRESSION {
      continue;
    }
    let Some(path) = TogiPathExpression::cast(callee.syntax().clone()) else {
      continue;
    };
    let segments = path.segments();
    let mut iter = (&segments).into_iter();
    let Some(Ok(first)) = iter.next() else {
      continue;
    };
    // A qualified callee (`other::oldFn`) is not this file's bare name.
    if iter.next().is_some() {
      continue;
    }
    let Some(name_node) = first.as_togi_name() else {
      continue;
    };
    let callee_name = name_info(name_node).0;
    if callee_name.is_empty() {
      continue;
    }
    let range = callee.syntax().text_trimmed_range();
    if is_shadowed(&callee_name, range, bindings) {
      continue;
    }
    if let Some((replacement, text)) = deprecated
      .get(&callee_name)
      .or_else(|| imported.get(&callee_name))
    {
      let (message, hint) = match replacement {
        Some(new_name) => (
          format!("`{callee_name}` is deprecated; use `{new_name}` instead"),
          format!("replace calls to `{callee_name}` with `{new_name}`"),
        ),
        None if !text.is_empty() => {
          let shown: String = text.chars().take(120).collect();
          (
            format!("`{callee_name}` is deprecated: {shown}"),
            "stop calling it, or migrate it with `sumu migrate`".to_owned(),
          )
        },
        None => (
          format!("`{callee_name}` is deprecated"),
          "stop calling it, or migrate it with `sumu migrate`".to_owned(),
        ),
      };
      state.push(
        LintDiagnostic::new(DEPRECATED_CODE, Severity::Warning, message, range).with_hint(hint),
      );
    }
    if let Some(when) = throws.get(&callee_name)
      && !call_is_handled(&node)
    {
      let message = when.as_ref().map_or_else(
        || {
          format!(
            "bare call to `{callee_name}`, documented `@throws`; handle the failure with `.try` or `?` instead of using the result unchecked"
          )
        },
        |when| {
          format!(
            "bare call to `{callee_name}`, documented `@throws {when}`; handle the failure with `.try` or `?` instead of using the result unchecked"
          )
        },
      );
      state.push(
        LintDiagnostic::new(TSDOC_THROWS_CODE, Severity::Warning, message, range)
          .with_hint("append `.try` (or propagate with `?`) to handle the thrown failure"),
      );
    }
  }
}

/// Whether the call's result is handled on its postfix spine: a `.try`
/// or `?` postfix applied to the call (through parentheses, `.await`,
/// member/call spines whose receiver/callee it is), as opposed to a
/// `.try` applied to an enclosing call that merely takes it as an
/// argument (`foo(mayFail(x)).try` still leaves `mayFail` bare).
fn call_is_handled(node: &TogiSyntaxNode) -> bool {
  let mut current = node.clone();
  loop {
    let Some(parent) = current.parent() else {
      return false;
    };
    match parent.kind() {
      TogiSyntaxKind::TOGI_TRY_EXPRESSION | TogiSyntaxKind::TOGI_PROPAGATE_EXPRESSION => {
        return true;
      },
      TogiSyntaxKind::TOGI_PARENTHESIZED_EXPRESSION | TogiSyntaxKind::TOGI_AWAIT_EXPRESSION => {
        current = parent;
      },
      TogiSyntaxKind::TOGI_MEMBER_EXPRESSION => {
        let Some(member) = TogiMemberExpression::cast(parent.clone()) else {
          return false;
        };
        let Ok(object) = member.object() else {
          return false;
        };
        if object.syntax().text_trimmed_range() != current.text_trimmed_range() {
          return false;
        }
        current = parent;
      },
      TogiSyntaxKind::TOGI_CALL_EXPRESSION => {
        let Some(outer) = TogiCallExpression::cast(parent.clone()) else {
          return false;
        };
        let Ok(callee) = outer.callee() else {
          return false;
        };
        if callee.syntax().text_trimmed_range() != current.text_trimmed_range() {
          return false;
        }
        current = parent;
      },
      _ => return false,
    }
  }
}

/// Extracts the replacement name from `@deprecated` text: `use X`,
/// `replaced by X`, `replace with X`, or `in favor of X`. The token
/// after the trigger only counts as a replacement when it is a
/// non-keyword identifier (or a qualified/dotted chain ending in one)
/// that resolves to a declaration in this file (`known`); prose like
/// `use with care` names no replacement and falls back to quoting
/// the tag text. A candidate whose phrase is negated in its clause
/// (`No longer use oldFn; use newFn`, `Do not replace with oldFn;
/// use newFn`) is skipped in favor of the first surviving resolved
/// candidate.
fn replacement_from(text: &str, known: &BTreeSet<String>) -> Option<String> {
  let (tokens, clause_starts, comma_starts) = deprecated_tokens(text);
  for (index, token) in tokens.iter().enumerate() {
    let lower = token.to_ascii_lowercase();
    let (skip, well_formed) = match lower.as_str() {
      "use" => (1, true),
      "replaced" | "replace" => (
        2,
        tokens
          .get(index + 1)
          .is_some_and(|next| matches!(next.to_ascii_lowercase().as_str(), "by" | "with")),
      ),
      "favor" | "favour" => (2, tokens.get(index + 1).is_some_and(|next| next == "of")),
      _ => (0, false),
    };
    if well_formed
      && !replacement_is_negated(&tokens, &clause_starts, &comma_starts, index)
      && let Some(candidate) = tokens.get(index + skip)
    {
      let candidate = candidate.trim_matches('.');
      if resolves_to_declaration(candidate, known) {
        return Some(candidate.to_owned());
      }
    }
  }
  None
}

/// The cleaned tokens of `@deprecated` text, with the clause-start
/// token index for each: a new clause starts after a raw token
/// ending in `;` or sentence-final `.`/`!`/`?`, so a negation in an
/// earlier clause never governs a later replacement phrase. Also
/// returns the token index beginning each post-comma segment (the
/// first cleaned token after a raw token ending in `,`), so
/// `replacement_is_negated` can stop a negation at a comma when the
/// segment after it begins with a positive trigger.
fn deprecated_tokens(text: &str) -> (Vec<String>, Vec<usize>, Vec<usize>) {
  let mut tokens: Vec<String> = Vec::new();
  let mut clause_starts: Vec<usize> = Vec::new();
  let mut comma_starts: Vec<usize> = Vec::new();
  let mut clause_start = 0_usize;
  let mut at_clause_start = false;
  let mut after_comma = false;
  for raw in text.split_whitespace() {
    if let Some(cleaned) = clean_token(raw) {
      if at_clause_start {
        clause_start = tokens.len();
      }
      if after_comma {
        comma_starts.push(tokens.len());
        after_comma = false;
      }
      clause_starts.push(clause_start);
      tokens.push(cleaned);
      at_clause_start = false;
    }
    let unquoted = raw.trim_end_matches(['`', '"', '\'']);
    if unquoted.ends_with([';', '.', '!', '?']) {
      at_clause_start = true;
    }
    if unquoted.ends_with(',') {
      after_comma = true;
    }
  }
  (tokens, clause_starts, comma_starts)
}

/// Whether the replacement phrase triggered at `index` is negated:
/// a negation word (`not`, an `n't` contraction, `never`, `cannot`,
/// or `no` in `no longer`) appears earlier in the same clause,
/// before any earlier replacement trigger (a negation governing an
/// earlier phrase does not govern this one: `Do not use oldFn,
/// use newFn`). A negation also stops at a comma when the
/// post-comma segment begins with a positive trigger, so
/// `No longer supported, use newFn` names `newFn` rather than
/// letting the opening `No longer` govern the `use` across the
/// comma; a trigger before any such comma stays negated.
fn replacement_is_negated(
  tokens: &[String],
  clause_starts: &[usize],
  comma_starts: &[usize],
  index: usize,
) -> bool {
  let mut start = clause_starts.get(index).copied().unwrap_or(0);
  // The nearest post-comma segment beginning at or before this
  // trigger, when that segment begins with a positive trigger (the
  // trigger itself, or `in` before `favor`/`favour`), resets the
  // clause start to the trigger so an earlier negation cannot leak
  // across the comma.
  for &segment in comma_starts.iter().rev() {
    if segment > start && segment <= index {
      let begins_with_trigger = tokens.get(segment).is_some_and(|token| {
        (segment == index && is_replacement_trigger(token))
          || (segment + 1 == index
            && token.eq_ignore_ascii_case("in")
            && tokens
              .get(index)
              .is_some_and(|trigger| matches!(lower_token(trigger).as_str(), "favor" | "favour")))
      });
      if begins_with_trigger {
        start = index;
      }
      break;
    }
  }
  for at in (start .. index).rev() {
    let Some(token) = tokens.get(at) else {
      continue;
    };
    let lower = token
      .trim_end_matches('.')
      .replace('\u{2019}', "'")
      .to_ascii_lowercase();
    if matches!(
      lower.as_str(),
      "use" | "replace" | "replaced" | "favor" | "favour"
    ) {
      break;
    }
    if is_negation_word(&lower) {
      return true;
    }
    if lower == "no"
      && tokens
        .get(at + 1)
        .is_some_and(|next| next.trim_end_matches('.').eq_ignore_ascii_case("longer"))
    {
      return true;
    }
  }
  false
}

/// Lowercases a token for trigger/negation comparisons, ignoring a
/// trailing sentence stop.
fn lower_token(token: &str) -> String {
  token.trim_end_matches('.').to_ascii_lowercase()
}

/// Whether `token` begins a positive replacement trigger phrase
/// (`use`, `replace`, `replaced`, `favor`, `favour`).
fn is_replacement_trigger(token: &str) -> bool {
  matches!(
    lower_token(token).as_str(),
    "use" | "replace" | "replaced" | "favor" | "favour"
  )
}

/// A standalone negation word (the `no` of `no longer` is handled by
/// the caller, which can see the following `longer`).
fn is_negation_word(lower: &str) -> bool {
  matches!(lower, "not" | "never" | "cannot" | "cant" | "dont" | "wont") || lower.ends_with("n't")
}

/// Whether `candidate` is a non-keyword identifier chain whose last
/// segment is a declaration known in this file.
fn resolves_to_declaration(candidate: &str, known: &BTreeSet<String>) -> bool {
  if candidate.is_empty() || TogiSyntaxKind::from_keyword(candidate).is_some() {
    return false;
  }
  let mut last = "";
  for segment in candidate.split("::").flat_map(|part| part.split('.')) {
    if !is_plain_ident(segment) || TogiSyntaxKind::from_keyword(segment).is_some() {
      return false;
    }
    last = segment;
  }
  known.contains(last)
}

/// A strict identifier: an alphabetic/`_`/`$` head and identifier
/// characters throughout.
fn is_plain_ident(segment: &str) -> bool {
  let mut chars = segment.chars();
  let Some(first) = chars.next() else {
    return false;
  };
  (first.is_alphabetic() || first == '_' || first == '$')
    && chars.all(|character| character.is_alphanumeric() || character == '_' || character == '$')
}

/// Trims punctuation/backticks off one whitespace token, keeping a
/// (possibly dotted) identifier.
fn clean_token(token: &str) -> Option<String> {
  let cleaned = token.trim_matches(|character: char| {
    !(character.is_alphanumeric() || character == '_' || character == '$' || character == '.')
  });
  if cleaned.is_empty() {
    None
  } else {
    Some(cleaned.to_owned())
  }
}
