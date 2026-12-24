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

use std::collections::BTreeMap;

use sumu_migrate::shadow_bindings::{ShadowBindingOptions, collect_shadow_bindings};
use togi_syntax::{AstNode as _, TextRange, TogiFnDeclaration, TogiSyntaxKind, TogiSyntaxNode};

use crate::{allow::State, rules::helpers::name_info};

mod checks;
mod parse;
mod registry;

use checks::{check_param_tags, check_tagged_calls, replacement_from};
use parse::{nonempty, parse_doc_facts};
use registry::collect_known_names;
pub use registry::package_imported_deprecated;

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
    skip_variant_refs: true,
  });
  check_tagged_calls(root, &deprecated, &throws, imported, &bindings, state);
}
