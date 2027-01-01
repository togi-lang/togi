//! The `deprecated-replacements` migration: rewrite call sites of a
//! free function documented `@deprecated use X instead` (also
//! `replaced by X`, `replace with X`, `in favor of X`) to `X`.
//!
//! The `@deprecated` parsing (tag text, replacement triggers,
//! negation handling, constraining the replacement to a name declared
//! or imported in the same file) and the call-site resolution
//! discipline (plain unqualified callee name, no enclosing
//! parameter/local binding shadowing it — member and qualified calls
//! never count, and a method's tag never fires on a free call) mirror
//! `sumu/tsdoc-deprecated` in `sumu_lint`'s `rules/tsdoc.rs` exactly,
//! so lint and migrate always agree on what a replacement is and
//! which calls it applies to. The parsing lives in both crates
//! because `sumu_lint` depends on `sumu_migrate`, not the other way
//! round; the shared shadow-binding collection now lives in
//! `crate::shadow_bindings`, consumed by both.
//!
//! Only call sites are rewritten: the deprecated declaration itself
//! (and any non-call reference to its name) is left untouched.
//!
//! The package entry point additionally rewrites, for a name
//! imported from a same-package module whose declaration carries the
//! tag, the import specifier and every call site through that
//! binding (see `deprecated_replacements_edits_package`); the
//! declaring module itself is never edited by a cross-file rewrite.
//!
//! The migrate writer is stricter than the lint warning in three
//! ways, because a rewrite must never change which binding a call
//! resolves to: only top-level `fn` declarations enter the map (a
//! block-local `@deprecated fn` never rewrites sibling calls), the
//! replacement name (or, for a qualified replacement, its head) must
//! be unshadowed at the call site, and replacement chains are
//! resolved transitively to a fixed point within one run — a chain
//! that cycles yields no rewrites for its members.

use std::collections::{BTreeMap, BTreeSet};

use togi_syntax::{
  AnyTogiImportSpecifiers,
  AstNode as _,
  FileKind,
  TextRange,
  TogiCallExpression,
  TogiEffectAliasDeclaration,
  TogiEffectDeclaration,
  TogiEnumDeclaration,
  TogiExportNamedDeclaration,
  TogiFnDeclaration,
  TogiImportDeclaration,
  TogiPathExpression,
  TogiStructDeclaration,
  TogiSyntaxKind,
  TogiSyntaxNode,
  TogiTypeAliasDeclaration,
};

use super::{
  edit::Edit,
  shadow_bindings::{
    ShadowBindingOptions,
    collect_shadow_bindings,
    is_nested_fn,
    is_shadowed,
    name_info,
    parent_ancestors,
  },
};

/// Edits rewriting each unshadowed plain-name call to a `@deprecated`
/// free function declared (with a resolvable replacement) in this file.
///
/// A call lexically inside any function on the callee's replacement
/// chain (the deprecated name through each intermediate to the final
/// replacement) is never rewritten: inside the replacement's own body
/// the rewrite would make it call itself (`newFn` forwarding to
/// `oldFn` becoming `newFn = newFn(x)`), and inside an intermediate
/// chain member it would rebind that member's implementation.
pub fn deprecated_replacements_edits(source: &str, kind: FileKind) -> Vec<Edit> {
  let parsed = togi_syntax::parse(source, kind);
  let root = parsed.syntax();
  let (replacements, chains) = collect_replacements_with_chains(&root);
  if replacements.is_empty() {
    return Vec::new();
  }
  let bindings = collect_shadow_bindings(&root, ShadowBindingOptions {
    include_bogus_owner: true,
    skip_variant_refs: true,
  });
  let mut edits = Vec::new();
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
    let (callee_name, range) = name_info(name_node);
    if callee_name.is_empty() || is_shadowed(&callee_name, range, &bindings) {
      continue;
    }
    let Some(replacement) = replacements.get(&callee_name) else {
      continue;
    };
    // The name the rewrite would bind at this site — the replacement
    // itself, or the head of a qualified replacement (`ns.newFn`
    // binds through `ns`) — must not be shadowed here either;
    // otherwise the rewritten call would silently rebind to the
    // shadowing local instead of the intended replacement.
    let binding_name = replacement
      .split("::")
      .next()
      .and_then(|head| head.split('.').next())
      .unwrap_or("");
    if binding_name.is_empty() || is_shadowed(binding_name, range, &bindings) {
      continue;
    }
    // Inside any fn on this callee's replacement chain the rewrite
    // would self-apply or rebind the chain member's own body.
    if chains
      .get(&callee_name)
      .is_some_and(|chain| enclosing_fn_names(&node).iter().any(|n| chain.contains(n)))
    {
      continue;
    }
    edits.push(Edit {
      start: u32::from(range.start()) as usize,
      end: u32::from(range.end()) as usize,
      replacement: replacement.clone(),
    });
  }
  edits
}

/// Edits for a whole same-package source set: each source's own
/// same-file edits (see [`deprecated_replacements_edits`]) plus, for
/// an imported name whose declaring module (resolved lexically from
/// the relative specifier against `sources`' paths) exports a
/// `@deprecated` free function with a plain replacement that is
/// itself exported there, a rewrite of the import specifier and
/// every unshadowed call site through that binding to the
/// replacement. The import rewrite is all-or-nothing per binding: it
/// is skipped when the binding is aliased or default, when a
/// same-file top-level declaration or another binding already claims
/// the replacement name, when the same local name is imported more
/// than once, or when any unshadowed reference to the local name is
/// not a rewritten call site (a value reference, a shadowed-site
/// replacement, or a parenthesized callee would be left pointing at
/// the renamed-away import). Results align with `sources`.
#[must_use]
pub fn deprecated_replacements_edits_package(
  sources: &[(String, String, FileKind)],
) -> Vec<Vec<Edit>> {
  let paths: BTreeSet<String> = sources.iter().map(|(path, _, _)| path.clone()).collect();
  let mut registry: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
  for (path, source, kind) in sources {
    let parsed = togi_syntax::parse(source, *kind);
    let root = parsed.syntax();
    registry.insert(path.clone(), declaring_replacements(&root));
  }
  sources
    .iter()
    .map(|(path, source, kind)| {
      let mut edits = deprecated_replacements_edits(source, *kind);
      let parsed = togi_syntax::parse(source, *kind);
      let root = parsed.syntax();
      edits.extend(cross_file_edits(&root, path, &registry, &paths));
      edits
    })
    .collect()
}

/// The exported `@deprecated` free functions of one module mapped by
/// exported name to their replacement, for cross-file rewrites: only
/// a plain (unqualified) replacement that is itself exported from
/// this module can be imported by the caller, so qualified and
/// unexported replacements never enter. Chains are already resolved
/// by `collect_replacements`.
fn declaring_replacements(root: &TogiSyntaxNode) -> BTreeMap<String, String> {
  let replacements = collect_replacements(root);
  let exports = exported_names(root);
  let mut out: BTreeMap<String, String> = BTreeMap::new();
  for (exported, local) in &exports {
    if let Some(replacement) = replacements.get(local)
      && is_plain_ident(replacement)
      && exports.contains_key(replacement)
    {
      out.insert(exported.clone(), replacement.clone());
    }
  }
  out
}

/// Exported name -> local function name for one module: `export fn`
/// under its own name, `export default fn` under `default`, and
/// `export { local as exported }` (no `from`) under its alias/name.
/// Re-exports (`export … from '…'`) are out of scope.
fn exported_names(root: &TogiSyntaxNode) -> BTreeMap<String, String> {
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
        if decl.export_token().is_some() {
          exports.insert(fn_name.clone(), fn_name);
        } else if node
          .parent()
          .is_some_and(|parent| parent.kind() == TogiSyntaxKind::TOGI_EXPORT_DEFAULT_DECLARATION)
        {
          exports.insert("default".to_owned(), fn_name);
        }
      },
      TogiSyntaxKind::TOGI_EXPORT_NAMED_DECLARATION => {
        let Some(decl) = TogiExportNamedDeclaration::cast(node) else {
          continue;
        };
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
  exports
}

/// One import binding of a caller file being considered for a
/// cross-file rewrite.
struct ImportBinding {
  local: String,
  exported: String,
  /// Range of the imported name token in the specifier; `None` when
  /// rewriting it cannot express the change (alias or default).
  spec_range: Option<TextRange>,
  target: String,
}

/// Cross-file edits for one caller source: import-specifier and
/// call-site rewrites for bindings whose declaring module is in
/// `registry` (see [`deprecated_replacements_edits_package`]).
fn cross_file_edits(
  root: &TogiSyntaxNode,
  from_path: &str,
  registry: &BTreeMap<String, BTreeMap<String, String>>,
  paths: &BTreeSet<String>,
) -> Vec<Edit> {
  let bindings = collect_shadow_bindings(root, ShadowBindingOptions {
    include_bogus_owner: true,
    skip_variant_refs: true,
  });
  let local_decls = top_level_fn_names(root);
  let bound_names = bound_names(root);
  let imports = import_bindings(root, from_path, paths);
  let mut edits = Vec::new();
  for binding in &imports {
    let Some(spec_range) = binding.spec_range else {
      continue;
    };
    if imports
      .iter()
      .filter(|other| other.local == binding.local)
      .count()
      > 1
    {
      continue;
    }
    if local_decls.contains(&binding.local) {
      continue;
    }
    let Some(replacement) = registry
      .get(&binding.target)
      .and_then(|entries| entries.get(&binding.exported))
    else {
      continue;
    };
    if replacement == &binding.local || bound_names.contains(replacement) {
      continue;
    }
    let Some(calls) = call_sites(root, &binding.local, replacement, &bindings) else {
      continue;
    };
    if calls.is_empty() {
      continue;
    }
    edits.push(Edit {
      start: u32::from(spec_range.start()) as usize,
      end: u32::from(spec_range.end()) as usize,
      replacement: replacement.clone(),
    });
    for range in calls {
      edits.push(Edit {
        start: u32::from(range.start()) as usize,
        end: u32::from(range.end()) as usize,
        replacement: replacement.clone(),
      });
    }
  }
  edits
}

/// The import bindings of `root` whose relative specifier resolves
/// to a module path in `paths` (default and named imports;
/// namespace imports bind no callable name here).
fn import_bindings(
  root: &TogiSyntaxNode,
  from_path: &str,
  paths: &BTreeSet<String>,
) -> Vec<ImportBinding> {
  let mut imports: Vec<ImportBinding> = Vec::new();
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
    if let Some(default) = import.default_specifier()
      && let Ok(name) = default.name()
    {
      imports.push(ImportBinding {
        local: name_info(&name).0,
        exported: "default".to_owned(),
        spec_range: None,
        target: target.clone(),
      });
    }
    if let Some(specifiers) = import.specifiers()
      && let AnyTogiImportSpecifiers::TogiNamedImports(named) = specifiers
    {
      for spec in &named.specifiers() {
        let Ok(spec) = spec else {
          continue;
        };
        let Ok(exported_node) = spec.name() else {
          continue;
        };
        let (local, spec_range) = spec.alias().map_or_else(
          || {
            let (name, range) = name_info(&exported_node);
            (name, Some(range))
          },
          |alias| (name_info(&alias).0, None),
        );
        imports.push(ImportBinding {
          local,
          exported: name_info(&exported_node).0,
          spec_range,
          target: target.clone(),
        });
      }
    }
  }
  imports
}

/// The ranges of every unshadowed call site of `local` in `root`,
/// or `None` when rewriting the import would strand a reference:
/// every unshadowed reference to the local name must be a plain call
/// callee whose site also leaves `replacement` unshadowed.
fn call_sites(
  root: &TogiSyntaxNode,
  local: &str,
  replacement: &str,
  bindings: &BTreeMap<String, Vec<TextRange>>,
) -> Option<Vec<TextRange>> {
  let mut calls: Vec<TextRange> = Vec::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_PATH_EXPRESSION {
      continue;
    }
    let Some(path_node) = TogiPathExpression::cast(node.clone()) else {
      continue;
    };
    let segments = path_node.segments();
    let mut iter = (&segments).into_iter();
    let Some(Ok(first)) = iter.next() else {
      continue;
    };
    if iter.next().is_some() {
      continue;
    }
    let Some(name_node) = first.as_togi_name() else {
      continue;
    };
    let (name, range) = name_info(name_node);
    if name != local || is_shadowed(&name, range, bindings) {
      continue;
    }
    if !is_call_callee(&node) || is_shadowed(replacement, range, bindings) {
      return None;
    }
    calls.push(range);
  }
  Some(calls)
}

/// Whether `node` (a path expression) is the callee of its parent
/// call expression.
fn is_call_callee(node: &TogiSyntaxNode) -> bool {
  let Some(parent) = node.parent() else {
    return false;
  };
  if parent.kind() != TogiSyntaxKind::TOGI_CALL_EXPRESSION {
    return false;
  }
  let Some(call) = TogiCallExpression::cast(parent) else {
    return false;
  };
  call
    .callee()
    .is_ok_and(|callee| callee.syntax().text_trimmed_range() == node.text_trimmed_range())
}

/// The names of the top-level free `fn` declarations of `root`.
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

/// Every name bound at the top level of `root`: declared functions
/// (free functions only), types/effects, and imported local names.
/// A cross-file replacement already in this set would collide.
fn bound_names(root: &TogiSyntaxNode) -> BTreeSet<String> {
  let mut bound = top_level_fn_names(root);
  for node in root.descendants() {
    let name_node = match node.kind() {
      TogiSyntaxKind::TOGI_STRUCT_DECLARATION =>
        TogiStructDeclaration::cast(node.clone()).and_then(|decl| decl.name().ok()),
      TogiSyntaxKind::TOGI_ENUM_DECLARATION =>
        TogiEnumDeclaration::cast(node.clone()).and_then(|decl| decl.name().ok()),
      TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION =>
        TogiTypeAliasDeclaration::cast(node.clone()).and_then(|decl| decl.name().ok()),
      TogiSyntaxKind::TOGI_EFFECT_DECLARATION =>
        TogiEffectDeclaration::cast(node.clone()).and_then(|decl| decl.name().ok()),
      TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION =>
        TogiEffectAliasDeclaration::cast(node.clone()).and_then(|decl| decl.name().ok()),
      TogiSyntaxKind::TOGI_IMPORT_DECLARATION => {
        collect_import_names(&node, &mut bound);
        None
      },
      _ => None,
    };
    if let Some(name) = name_node {
      bound.insert(name_info(&name).0);
    }
  }
  bound
}

/// The decoded module specifier of a `from '…'` clause, if any.
fn module_specifier(clause: Option<togi_syntax::TogiModuleSourceClause>) -> Option<String> {
  let token = clause?.source().ok()?.value_token().ok()?;
  decode_string_token(token.text_trimmed())
}

/// Decodes a quoted import-specifier token to its contents, enough
/// for the relative specifiers cross-file resolution reads.
fn decode_string_token(token: &str) -> Option<String> {
  let token = token.trim();
  let (prefix, suffix) = if token.starts_with('\'') {
    ("'", "'")
  } else if token.starts_with('"') {
    ("\"", "\"")
  } else if token.starts_with('`') {
    ("`", "`")
  } else {
    return None;
  };
  let inner = token.strip_prefix(prefix)?.strip_suffix(suffix)?;
  let mut decoded = String::with_capacity(inner.len());
  let mut chars = inner.chars();
  while let Some(character) = chars.next() {
    if character == '\\' {
      match chars.next() {
        Some(escaped @ ('\\' | '\'' | '"' | '`')) => decoded.push(escaped),
        Some(other) => {
          decoded.push('\\');
          decoded.push(other);
        },
        None => decoded.push('\\'),
      }
    } else {
      decoded.push(character);
    }
  }
  Some(decoded)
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

/// The deprecated free functions of this file mapped to the
/// replacement named in their `@deprecated` tag, when the tag gives
/// one that resolves to a declaration or import in this file (the
/// same constraint `sumu/tsdoc-deprecated` applies before naming a
/// replacement). A method's tag never enters the map, and neither
/// does a nested (block-local) `fn`'s: its scope is its enclosing
/// block, so using its tag file-globally would rewrite sibling calls
/// to a same-named import or top-level declaration. Chains are
/// resolved transitively (see `resolve_chains_with_paths`).
fn collect_replacements(root: &TogiSyntaxNode) -> BTreeMap<String, String> {
  collect_replacements_with_chains(root).0
}

/// [`collect_replacements`] plus, per deprecated name, its full
/// replacement chain (`oldFn`, each intermediate, final replacement)
/// for the self-application guard in
/// [`deprecated_replacements_edits`].
fn collect_replacements_with_chains(
  root: &TogiSyntaxNode,
) -> (BTreeMap<String, String>, BTreeMap<String, Vec<String>>) {
  let known_names = collect_known_names(root);
  let qualified_heads = collect_qualified_heads(root);
  let mut replacements: BTreeMap<String, String> = BTreeMap::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_FN_DECLARATION {
      continue;
    }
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
    let Some(text) = deprecated_text(&decl) else {
      continue;
    };
    if let Some(replacement) = replacement_from(&text, &known_names, &qualified_heads)
      && replacement != fn_name
    {
      replacements.insert(fn_name, replacement);
    }
  }
  resolve_chains_with_paths(&replacements)
}

/// Follows replacement chains to their fixed point within one run:
/// `A -> B -> C` rewrites `A` calls directly to `C`, so a second run
/// changes nothing. Only an exact (unqualified) replacement name can
/// continue a chain — a qualified replacement names another module's
/// binding, not this file's deprecated function. A chain that cycles
/// (`A -> B -> A`) has no fixed point: every name whose resolution
/// enters the cycle is dropped, so cycle members never rewrite (and
/// the walk always terminates).
fn resolve_chains_with_paths(
  replacements: &BTreeMap<String, String>,
) -> (BTreeMap<String, String>, BTreeMap<String, Vec<String>>) {
  let mut resolved: BTreeMap<String, String> = BTreeMap::new();
  let mut chains: BTreeMap<String, Vec<String>> = BTreeMap::new();
  for name in replacements.keys() {
    let mut path: Vec<&String> = Vec::new();
    let mut current: &String = name;
    let fixed_point = loop {
      if path.contains(&current) {
        break None;
      }
      path.push(current);
      match replacements.get(current) {
        Some(next) => current = next,
        None => break Some(current.clone()),
      }
    };
    if let Some(target) = fixed_point
      && target != *name
    {
      resolved.insert(name.clone(), target);
      chains.insert(
        name.clone(),
        path.iter().map(|part| (*part).clone()).collect(),
      );
    }
  }
  (resolved, chains)
}

/// The text of `decl`'s `@deprecated` tag (last one wins, with
/// continuation lines appended), mirroring `parse_doc_facts` in
/// `sumu_lint`'s `rules/tsdoc.rs`.
fn deprecated_text(decl: &TogiFnDeclaration) -> Option<String> {
  let mut deprecated: Option<String> = None;
  for piece in decl.doc_comments() {
    parse_doc_block(piece.text(), &mut deprecated);
  }
  deprecated
}

/// Parses one `/** ... */` block line by line, keeping only the
/// `@deprecated` tag's text. A tag line starts with `@name` (after
/// the optional leading `*`); following lines continue the current
/// tag's text until the next tag.
fn parse_doc_block(text: &str, deprecated: &mut Option<String>) {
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
      let is_deprecated = name == "deprecated";
      current_tag.clone_from(&name);
      if is_deprecated {
        *deprecated = Some(rest.trim().to_owned());
      }
      continue;
    }
    if current_tag.is_empty() || line.trim().is_empty() {
      continue;
    }
    if current_tag == "deprecated" {
      append_text(deprecated, line);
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

/// Extracts the replacement name from `@deprecated` text: `use X`,
/// `replaced by X`, `replace with X`, or `in favor of X`. The token
/// after the trigger only counts as a replacement when it is a
/// non-keyword identifier (or a qualified/dotted chain ending in one)
/// that resolves to a declaration in this file (`known`); prose like
/// `use with care` names no replacement. A candidate whose phrase is
/// negated in its clause (`No longer use oldFn; use newFn`, `Do not
/// replace with oldFn; use newFn`) is skipped in favor of the first
/// surviving resolved candidate. Mirrors `replacement_from` in
/// `sumu_lint`'s `rules/tsdoc.rs`.
fn replacement_from(
  text: &str,
  known: &BTreeSet<String>,
  qualified_heads: &BTreeSet<String>,
) -> Option<String> {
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
      if resolves_to_declaration(candidate, known, qualified_heads) {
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
/// segment is a declaration known in this file. A qualified candidate
/// (`missingNs.newFn`) additionally requires its head to resolve to
/// an imported namespace/module or a declared type in this file
/// (`qualified_heads`): the last segment being a local declaration
/// does not make `missingNs.newFn` name anything.
fn resolves_to_declaration(
  candidate: &str,
  known: &BTreeSet<String>,
  qualified_heads: &BTreeSet<String>,
) -> bool {
  if candidate.is_empty() || TogiSyntaxKind::from_keyword(candidate).is_some() {
    return false;
  }
  let mut segments = candidate.split("::").flat_map(|part| part.split('.'));
  let Some(head) = segments.next() else {
    return false;
  };
  let mut last = head;
  if !is_plain_ident(head) || TogiSyntaxKind::from_keyword(head).is_some() {
    return false;
  }
  let mut qualified = false;
  for segment in segments {
    if !is_plain_ident(segment) || TogiSyntaxKind::from_keyword(segment).is_some() {
      return false;
    }
    qualified = true;
    last = segment;
  }
  (!qualified || qualified_heads.contains(head)) && known.contains(last)
}

/// The heads of qualified replacements that resolve in this file:
/// every imported local name (a namespace import, a default import,
/// or a named import used as a module object) and every declared
/// type/effect name.
fn collect_qualified_heads(root: &TogiSyntaxNode) -> BTreeSet<String> {
  let mut heads: BTreeSet<String> = BTreeSet::new();
  for node in root.descendants() {
    match node.kind() {
      TogiSyntaxKind::TOGI_STRUCT_DECLARATION => {
        if let Some(decl) = TogiStructDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          heads.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_ENUM_DECLARATION => {
        if let Some(decl) = TogiEnumDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          heads.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_TYPE_ALIAS_DECLARATION => {
        if let Some(decl) = TogiTypeAliasDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          heads.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_EFFECT_DECLARATION => {
        if let Some(decl) = TogiEffectDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          heads.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_EFFECT_ALIAS_DECLARATION => {
        if let Some(decl) = TogiEffectAliasDeclaration::cast(node.clone())
          && let Ok(name) = decl.name()
        {
          heads.insert(name_info(&name).0);
        }
      },
      TogiSyntaxKind::TOGI_IMPORT_DECLARATION => collect_import_names(&node, &mut heads),
      _ => {},
    }
  }
  heads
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

/// Every name a `@deprecated` replacement may resolve to in this file:
/// declared functions (methods included — a qualified replacement may
/// name one), type/effect declarations, and imported local names.
/// Mirrors `collect_known_names` in `sumu_lint`'s `rules/tsdoc.rs`.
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

/// The names of every `fn` declaration enclosing `node` (outermost
/// last), following parent ancestors past nested closures/blocks.
fn enclosing_fn_names(node: &TogiSyntaxNode) -> Vec<String> {
  let mut names = Vec::new();
  for ancestor in parent_ancestors(node) {
    if ancestor.kind() == TogiSyntaxKind::TOGI_FN_DECLARATION
      && let Some(decl) = TogiFnDeclaration::cast(ancestor)
      && let Ok(name) = decl.name()
    {
      names.push(name_info(&name).0);
    }
  }
  names
}
