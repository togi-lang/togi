//! Hover, definition and references for `sumu_lsp`.

use std::{
  collections::{BTreeMap, BTreeSet},
  fmt::Write as _,
};

use togi_hir::{
  ArrayPatternElement,
  Body,
  CallArg,
  Expr,
  ExprId,
  ForIterable,
  HandlerClause,
  IfCondition,
  Item,
  JsxTag,
  Param,
  Pattern,
  PatternId,
  RecordField,
  Statement,
};
use togi_syntax::TextRange;

use super::{
  server::{Document, Server},
  util::{
    LocalDef,
    SymbolLocation,
    byte_range_usize,
    item_name,
    lsp_range,
    uri_parent_path,
    word_at_offset,
  },
};
use crate::{
  json::{Json, object},
  position::identifier_at,
};

/// A top-level togi symbol identified by its defining file
/// (package-relative path) and exported name there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalSymbol {
  pub path: String,
  pub name: String,
}

impl Server {
  pub fn hover(&self, params: &Json) -> Json {
    let Some((doc, offset)) = self.cursor_doc(params) else {
      return Json::Null;
    };
    let Some((word, start, end)) = identifier_at(&doc.text, offset) else {
      return Json::Null;
    };
    let Some(text) = self.hover_text(doc, &word, offset) else {
      return Json::Null;
    };
    let range = byte_range_usize(&doc.text, start, end);
    object(vec![
      (
        "contents",
        object(vec![
          ("kind", Json::String("markdown".to_owned())),
          ("value", Json::String(format!("```togi\n{text}\n```"))),
        ]),
      ),
      ("range", range),
    ])
  }

  pub fn definition(&self, params: &Json) -> Json {
    let Some((doc, offset)) = self.cursor_doc(params) else {
      return Json::Null;
    };
    let Some((word, _, _)) = identifier_at(&doc.text, offset) else {
      return Json::Null;
    };
    // Cross-file: an imported togi name (or a use of it) lands on
    // its declaration in the defining file, through re-exports.
    if self.local_at(doc, &word, offset).is_none()
      && let Some(canon) = self.canonical_symbol(doc, &word, offset)
      && let Some(target) = self.doc_for_path(&canon.path)
      && let Some((_, Some(name_range))) = self.top_level_item_named(target, &canon.name)
    {
      return object(vec![
        ("uri", Json::String(target.uri.clone())),
        ("range", lsp_range(&target.text, name_range)),
      ]);
    }
    let Some(range) = self.definition_range(doc, &word, offset) else {
      return Json::Null;
    };
    object(vec![
      ("uri", Json::String(doc.uri.clone())),
      ("range", lsp_range(&doc.text, range)),
    ])
  }

  /// `textDocument/references`: every occurrence of the symbol
  /// under the cursor — across indexed files for a top-level togi
  /// symbol (definition file plus every importer), within the one
  /// document otherwise. Comments and string literals are
  /// trivia/plain-string tokens in the CST, never `IDENT`, so they
  /// are skipped automatically.
  pub fn references(&self, params: &Json) -> Json {
    let Some((doc, offset)) = self.cursor_doc(params) else {
      return Json::Null;
    };
    let tokens = self.identifier_tokens(doc);
    let Some(word) = word_at_offset(&tokens, offset) else {
      return Json::Null;
    };
    let include_declaration = params
      .get("context")
      .and_then(|context| context.get("includeDeclaration"))
      .and_then(Json::as_bool)
      .unwrap_or(true);
    let locations = self.symbol_locations(doc, word, offset, include_declaration);
    if locations.is_empty() {
      return Json::Null;
    }
    Json::Array(
      locations
        .iter()
        .map(|location| {
          object(vec![
            ("uri", Json::String(location.uri.clone())),
            ("range", lsp_range(&location.text, location.range)),
          ])
        })
        .collect(),
    )
  }

  /// The hover text for `word` at `offset`: a local binding/parameter
  /// in scope, else a top-level item signature, else the inferred
  /// type of the name expression under the cursor.
  pub fn hover_text(&self, doc: &Document, word: &str, offset: usize) -> Option<String> {
    if let Some(local) = self.local_at(doc, word, offset) {
      return Some(local.hover);
    }
    // A local binder with no usable local hover (a handler-clause
    // parameter, a block-local `fn`, a synthetic contract binder):
    // only the expression type at the cursor may speak — never a
    // same-named top-level item or import.
    if self.local_resolution(doc, word, offset, None).is_local() {
      return self.expr_hover(doc, word, offset);
    }
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      if item_name(item) == Some(word) {
        return self.top_level_hover(doc, item);
      }
    }
    // An imported togi name shows its declaration's signature from
    // the defining file.
    if let Some(canon) = self.canonical_symbol(doc, word, offset)
      && canon.path != doc.path
      && let Some(target) = self.doc_for_path(&canon.path)
      && let Some((item, _)) = self.top_level_item_named(target, &canon.name)
      && let Some(text) = self.top_level_hover(target, &item)
    {
      return Some(text);
    }
    // An imported JavaScript name carries its `.d.ts` JSDoc when
    // it has one (ADR-0010 row 10.3), above the inferred type the
    // cursor name expression resolves to (`Extern` when the
    // cursor is on the import binding itself). The JSDoc attaches
    // only to the import binding itself or to a name expression
    // that actually resolves to it (`name_expr_resolves_to_import`:
    // scope-aware, so a closure parameter or block-local `fn`
    // shadowing the import name does not qualify): a same-named
    // field, member selector or object key is neither, and locals
    // and top-level items returned above, so none of them ever
    // carry the import's JSDoc.
    let expr = self.expr_hover(doc, word, offset);
    let jsdoc = if self.on_import_binding(doc, word, offset)
      || self.name_expr_resolves_to_import(doc, word, offset)
    {
      self.imported_jsdoc(doc, word)
    } else {
      None
    };
    match (expr, jsdoc) {
      (Some(base), Some(jsdoc)) => Some(format!("{jsdoc}\n\n{base}")),
      (None, Some(jsdoc)) => Some(format!("{jsdoc}\n\n{word}: Extern")),
      (base, None) => base,
    }
  }

  /// Whether `offset` is on the local-name token of an import
  /// binding for `word` (its `imports` source range): the import
  /// binding itself, as opposed to a same-named field, member
  /// selector or object key elsewhere in the document.
  pub fn on_import_binding(&self, doc: &Document, word: &str, offset: usize) -> bool {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for (item, item_map) in with.tree.items.iter().zip(&with.source_map.items) {
      let Item::Import(import) = item else {
        continue;
      };
      for (index, binding) in import.bindings.iter().enumerate() {
        if binding.local == word
          && let Some(range) = item_map.imports.get(index)
          && (u32::from(range.start()) as usize) <= offset
          && offset <= u32::from(range.end()) as usize
        {
          return true;
        }
      }
    }
    false
  }

  /// The `.d.ts` `JSDoc` of `word` when it is a named/default import
  /// from a JavaScript (non-togi) module, resolved through the
  /// shadow checker from the document's directory.
  pub fn imported_jsdoc(&self, doc: &Document, word: &str) -> Option<String> {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      let Item::Import(import) = item else {
        continue;
      };
      let Some(source) = import.source.as_deref() else {
        continue;
      };
      if togi_hir::is_togi_specifier(source) {
        continue;
      }
      for binding in &import.bindings {
        if binding.local == word
          && matches!(
            binding.kind,
            togi_hir::ImportBindingKind::Named | togi_hir::ImportBindingKind::Default
          )
        {
          let root = uri_parent_path(&doc.uri, &doc.path);
          return self.cached_imported_jsdoc(&root, source, &binding.imported);
        }
      }
    }
    None
  }

  /// The `.d.ts` `JSDoc` for one imported name, through the session
  /// cache: a fresh cached lookup (keyed by importing directory,
  /// specifier and exported name, `None` results included) is
  /// returned without rebuilding the tsrs program; a stale or
  /// missing entry is rebuilt and re-stamped. Freshness is the
  /// stamped files' length/mtime check in `JsdocLookup::is_fresh`.
  pub fn cached_imported_jsdoc(
    &self,
    root: &std::path::Path,
    specifier: &str,
    export_name: &str,
  ) -> Option<String> {
    let key = (
      root.to_path_buf(),
      specifier.to_owned(),
      export_name.to_owned(),
    );
    {
      let cache = self.jsdoc_cache.borrow();
      if let Some(hit) = cache.get(&key)
        && hit.is_fresh()
      {
        return hit.text.clone();
      }
    }
    #[cfg(test)]
    self.jsdoc_builds.set(self.jsdoc_builds.get() + 1);
    let lookup = togi_dts::shadow::export_jsdoc_lookup(root, specifier, export_name);
    let text = lookup.text.clone();
    self.jsdoc_cache.borrow_mut().insert(key, lookup);
    text
  }

  pub fn definition_range(&self, doc: &Document, word: &str, offset: usize) -> Option<TextRange> {
    if let Some(local) = self.local_at(doc, word, offset) {
      return Some(local.range);
    }
    // A local binder without a declaration range (handler-clause
    // parameter, block-local `fn`, synthetic contract binder) or an
    // ambiguous local: never fall through to a same-named top-level
    // item or import binding.
    if self.local_resolution(doc, word, offset, None).is_local() {
      return None;
    }
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for (item, item_map) in with.tree.items.iter().zip(&with.source_map.items) {
      if item_name(item) == Some(word) {
        return item_map.name;
      }
      if let Item::Import(import) = item {
        for (index, binding) in import.bindings.iter().enumerate() {
          if binding.local == word {
            return item_map.imports.get(index).copied();
          }
        }
      }
    }
    None
  }

  /// The top-level item named `name` in `doc` and its name-token
  /// range, if it has one.
  pub fn top_level_item_named(
    &self,
    doc: &Document,
    name: &str,
  ) -> Option<(Item, Option<TextRange>)> {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for (item, item_map) in with.tree.items.iter().zip(&with.source_map.items) {
      if item_name(item) == Some(name) {
        return Some((item.clone(), item_map.name));
      }
    }
    None
  }

  /// The canonical top-level togi symbol `word` at `offset` in
  /// `doc` resolves to: its own top-level declaration, or the
  /// declaration an imported binding fetches (through re-exports).
  /// `None` for locals, JS imports and unresolved names.
  pub fn canonical_symbol(
    &self,
    doc: &Document,
    word: &str,
    offset: usize,
  ) -> Option<CanonicalSymbol> {
    if self.local_resolution(doc, word, offset, None).is_local() {
      return None;
    }
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      if item_name(item) == Some(word) {
        return Some(CanonicalSymbol {
          path: doc.path.clone(),
          name: word.to_owned(),
        });
      }
      if let Item::Import(import) = item {
        for binding in &import.bindings {
          if binding.local == word
            && let Some(canon) = self.import_canonical(doc, import, binding)
          {
            return Some(canon);
          }
        }
      }
    }
    None
  }

  /// The canonical symbol one import binding fetches, when its
  /// specifier is a togi path present in the package.
  pub fn import_canonical(
    &self,
    from_doc: &Document,
    import: &togi_hir::ImportItem,
    binding: &togi_hir::ImportBinding,
  ) -> Option<CanonicalSymbol> {
    let source = import.source.as_deref()?;
    let target = togi_hir::resolve_togi_specifier(&from_doc.path, source)?;
    self.chase_export(&target, &binding.imported, 0)
  }

  /// Follows `exported` from the file at `path` to its defining
  /// file: a top-level declaration, an `export { … } from '…'`
  /// forward, an `export { local }` of an imported binding, or an
  /// `export * from '…'`. Depth-capped; cycles resolve to `None`.
  pub fn chase_export(&self, path: &str, exported: &str, depth: usize) -> Option<CanonicalSymbol> {
    if depth > 16 {
      return None;
    }
    let doc = self.doc_for_path(path)?;
    if self.top_level_item_named(doc, exported).is_some() {
      return Some(CanonicalSymbol {
        path: doc.path.clone(),
        name: exported.to_owned(),
      });
    }
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      match item {
        Item::ExportNamed(forward) => {
          for spec in &forward.specifiers {
            if spec.exported() != exported {
              continue;
            }
            if let Some(source) = forward.source.as_deref()
              && let Some(target) = togi_hir::resolve_togi_specifier(&doc.path, source)
            {
              return self.chase_export(&target, &spec.name, depth + 1);
            }
            // `export { local }` where `local` is itself imported.
            for other in &with.tree.items {
              if let Item::Import(import) = other {
                for binding in &import.bindings {
                  if binding.local == spec.name {
                    return self.import_canonical(doc, import, binding);
                  }
                }
              }
            }
          }
        },
        Item::ExportAll(star) if star.name.is_none() => {
          if let Some(source) = star.source.as_deref()
            && let Some(target) = togi_hir::resolve_togi_specifier(&doc.path, source)
            && let Some(canon) = self.chase_export(&target, exported, depth + 1)
          {
            return Some(canon);
          }
        },
        _ => {},
      }
    }
    None
  }

  /// Every occurrence of the symbol `word` at `offset` names, as
  /// [`SymbolLocation`]s. A canonical top-level togi symbol spans
  /// its defining file and every importer/re-exporter in the
  /// effective documents; a JS import spans same-specifier
  /// importers; anything else stays inside `doc` (the historical
  /// token match). `include_declaration` drops the defining name
  /// token in the canonical case.
  #[allow(
    clippy::too_many_lines,
    reason = "one branch per symbol kind (canonical togi, JS import, local fallback)"
  )]
  pub fn symbol_locations(
    &self,
    doc: &Document,
    word: &str,
    offset: usize,
    include_declaration: bool,
  ) -> Vec<SymbolLocation> {
    // A local binding resolves scope-aware first; an ambiguous or
    // range-less local yields no locations (references answer null)
    // rather than a textual guess.
    match self.scoped_symbol_locations(doc, word, offset, include_declaration, None) {
      Ok(Some(locations)) => return locations,
      Ok(None) => {},
      Err(_) => return Vec::new(),
    }
    if let Some(canon) = self.canonical_symbol(doc, word, offset) {
      let mut locations: Vec<SymbolLocation> = Vec::new();
      let mut seen: BTreeSet<(String, u32, u32)> = BTreeSet::new();
      let push = |locations: &mut Vec<SymbolLocation>,
                  seen: &mut BTreeSet<(String, u32, u32)>,
                  other: &Document,
                  range: TextRange| {
        let key = (
          other.uri.clone(),
          u32::from(range.start()),
          u32::from(range.end()),
        );
        if seen.insert(key) {
          locations.push(SymbolLocation {
            uri: other.uri.clone(),
            text: other.text.clone(),
            range,
          });
        }
      };
      if let Some(def_doc) = self.doc_for_path(&canon.path) {
        let def_name_range = self
          .top_level_item_named(def_doc, &canon.name)
          .and_then(|(_, range)| range);
        for (text, range) in self.identifier_tokens(def_doc) {
          // A same-named local binder in the defining file shadows
          // the top-level name in its scope; those tokens are not
          // occurrences of the canonical symbol.
          if text == canon.name
            && !self.token_resolves_to_local(def_doc, &canon.name, range)
            && (include_declaration || Some(range) != def_name_range)
          {
            push(&mut locations, &mut seen, def_doc, range);
          }
        }
      }
      for other in self.effective_documents() {
        if other.path == canon.path {
          continue;
        }
        let with = togi_hir::module_item_tree_with_source_map(&self.db, other.file);
        let tokens = self.identifier_tokens(other);
        for (item, item_map) in with.tree.items.iter().zip(&with.source_map.items) {
          match item {
            Item::Import(import) => {
              for (index, binding) in import.bindings.iter().enumerate() {
                if self.import_canonical(other, import, binding).as_ref() != Some(&canon) {
                  continue;
                }
                for (text, range) in &tokens {
                  // Shadowed same-named locals (parameters,
                  // `let`s, …) are not uses of this import.
                  if text == &binding.local
                    && !self.token_resolves_to_local(other, &binding.local, *range)
                  {
                    push(&mut locations, &mut seen, other, *range);
                  }
                }
                // Aliased import: the imported-name token (inside
                // the import item, not the local-name range) is
                // renamed/referenced alongside the local uses.
                if binding.imported != binding.local {
                  let local_range = item_map.imports.get(index).copied();
                  for (text, range) in &tokens {
                    let inside = (u32::from(item_map.range.start()) as usize)
                      <= u32::from(range.start()) as usize
                      && (u32::from(range.end()) as usize)
                        <= (u32::from(item_map.range.end()) as usize);
                    if text == &binding.imported && inside && Some(*range) != local_range {
                      push(&mut locations, &mut seen, other, *range);
                    }
                  }
                }
              }
            },
            Item::ExportNamed(forward) => {
              let Some(source) = forward.source.as_deref() else {
                continue;
              };
              let Some(target) = togi_hir::resolve_togi_specifier(&other.path, source) else {
                continue;
              };
              for (index, spec) in forward.specifiers.iter().enumerate() {
                if self.chase_export(&target, &spec.name, 0).as_ref() != Some(&canon) {
                  continue;
                }
                if let Some(range) = item_map.specifiers.get(index).copied() {
                  push(&mut locations, &mut seen, other, range);
                }
                if let Some(alias) = &spec.alias {
                  for (text, range) in &tokens {
                    let inside = (u32::from(item_map.range.start()) as usize)
                      <= u32::from(range.start()) as usize
                      && (u32::from(range.end()) as usize)
                        <= (u32::from(item_map.range.end()) as usize);
                    if text == alias && inside {
                      push(&mut locations, &mut seen, other, *range);
                    }
                  }
                }
              }
            },
            _ => {},
          }
        }
      }
      locations.sort_by(|a, b| {
        a.uri
          .cmp(&b.uri)
          .then_with(|| a.range.start().cmp(&b.range.start()))
      });
      return locations;
    }
    // A JS import: same specifier + imported name in other files.
    let js_import = {
      let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
      with.tree.items.iter().find_map(|item| {
        let Item::Import(import) = item else {
          return None;
        };
        let source = import.source.as_deref()?;
        if togi_hir::is_togi_specifier(source) {
          return None;
        }
        import
          .bindings
          .iter()
          .find(|binding| binding.local == word)
          .map(|binding| (source.to_owned(), binding.imported.clone()))
      })
    };
    if let Some((source, imported)) = js_import {
      let mut locations = Vec::new();
      for other in self.effective_documents() {
        let with = togi_hir::module_item_tree_with_source_map(&self.db, other.file);
        let locals: Vec<String> = with
          .tree
          .items
          .iter()
          .filter_map(|item| {
            let Item::Import(import) = item else {
              return None;
            };
            (import.source.as_deref() == Some(source.as_str())).then(|| import.bindings.clone())
          })
          .flatten()
          .filter(|binding| binding.imported == imported)
          .map(|binding| binding.local)
          .collect();
        if locals.is_empty() {
          continue;
        }
        for (text, range) in self.identifier_tokens(other) {
          if locals.contains(&text) && !self.token_resolves_to_local(other, &text, range) {
            locations.push(SymbolLocation {
              uri: other.uri.clone(),
              text: other.text.clone(),
              range,
            });
          }
        }
      }
      return locations;
    }
    self
      .identifier_tokens(doc)
      .into_iter()
      .filter(|(text, _)| text == word)
      .map(|(_, range)| SymbolLocation {
        uri: doc.uri.clone(),
        text: doc.text.clone(),
        range,
      })
      .collect()
  }

  /// Whether the identifier token at `range` in `doc` resolves to
  /// a local binder (or cannot be resolved confidently) rather
  /// than to a top-level or imported name: a same-named parameter
  /// or `let` shadows the outer name in its scope, so such tokens
  /// must not be rewritten as occurrences of the outer symbol.
  pub fn token_resolves_to_local(&self, doc: &Document, word: &str, range: TextRange) -> bool {
    !matches!(
      self.local_resolution(doc, word, u32::from(range.start()) as usize, None),
      LocalOutcome::NotLocal
    )
  }

  /// The locations a rename of `word` at `offset` to `new_name`
  /// should rewrite, when the cursor is on an import binding or a
  /// canonical top-level togi symbol, applying one `new_name` to
  /// each returned range. `Ok(None)` leaves the caller to fall
  /// back to [`Self::symbol_locations`]; `Err` refuses the rename
  /// (a collision) with no edits.
  #[allow(
    clippy::too_many_lines,
    reason = "one classification branch per cursor position (specifier, alias, use, re-export)"
  )]
  pub fn rename_locations(
    &self,
    doc: &Document,
    word: &str,
    offset: usize,
    new_name: &str,
  ) -> Result<Option<Vec<SymbolLocation>>, String> {
    let tokens = self.identifier_tokens(doc);
    let Some(cursor_range) = tokens.iter().find_map(|(text, range)| {
      ((u32::from(range.start()) as usize) <= offset
        && offset <= u32::from(range.end()) as usize
        && text == word)
        .then_some(*range)
    }) else {
      return Ok(None);
    };
    let cursor_start = u32::from(cursor_range.start()) as usize;
    let cursor_end = u32::from(cursor_range.end()) as usize;
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for (item, item_map) in with.tree.items.iter().zip(&with.source_map.items) {
      match item {
        Item::Import(import) => {
          for (index, binding) in import.bindings.iter().enumerate() {
            let local_range = item_map.imports.get(index).copied();
            let inside_item = (u32::from(item_map.range.start()) as usize) <= cursor_start
              && cursor_end <= (u32::from(item_map.range.end()) as usize);
            let on_imported = binding.imported != binding.local
              && inside_item
              && word == binding.imported
              && Some(cursor_range) != local_range;
            let on_local_decl = Some(cursor_range) == local_range;
            let on_local_use = word == binding.local
              && !on_local_decl
              && !self.token_resolves_to_local(doc, &binding.local, cursor_range);
            if on_imported {
              return self
                .import_canonical(doc, import, binding)
                .map_or(Ok(None), |canon| {
                  self.canonical_rename_locations(&canon, new_name).map(Some)
                });
            }
            if on_local_decl || on_local_use {
              if binding.imported == binding.local {
                return self
                  .import_canonical(doc, import, binding)
                  .map_or(Ok(None), |canon| {
                    self.canonical_rename_locations(&canon, new_name).map(Some)
                  });
              }
              // Renaming the local alias only: the imported-name
              // token and the defining file keep their names, so
              // `import {foo as bar}` renamed at `bar` becomes
              // `import {foo as <new>}` with the local uses renamed.
              let locations: Vec<SymbolLocation> = tokens
                .iter()
                .filter(|(text, range)| {
                  text == &binding.local
                    && !self.token_resolves_to_local(doc, &binding.local, *range)
                })
                .map(|(_, range)| SymbolLocation {
                  uri: doc.uri.clone(),
                  text: doc.text.clone(),
                  range: *range,
                })
                .collect();
              if self.import_alias_rename_collides(doc, &binding.local, new_name, &locations) {
                return Err(format!(
                  "renaming import alias `{}` to `{new_name}` would collide with another binding in scope",
                  binding.local
                ));
              }
              return Ok(Some(locations));
            }
          }
        },
        Item::ExportNamed(forward) =>
          for (index, spec) in forward.specifiers.iter().enumerate() {
            if item_map.specifiers.get(index).copied() == Some(cursor_range) && word == spec.name {
              let canon = if let Some(source) = forward.source.as_deref() {
                togi_hir::resolve_togi_specifier(&doc.path, source)
                  .and_then(|target| self.chase_export(&target, &spec.name, 0))
              } else if self.top_level_item_named(doc, &spec.name).is_some() {
                Some(CanonicalSymbol {
                  path: doc.path.clone(),
                  name: spec.name.clone(),
                })
              } else {
                with.tree.items.iter().find_map(|other| {
                  let Item::Import(other_import) = other else {
                    return None;
                  };
                  other_import
                    .bindings
                    .iter()
                    .find(|binding| binding.local == spec.name)
                    .and_then(|binding| self.import_canonical(doc, other_import, binding))
                })
              };
              return canon.map_or(Ok(None), |canon| {
                self.canonical_rename_locations(&canon, new_name).map(Some)
              });
            }
          },
        _ => {},
      }
    }
    if let Some(canon) = self.canonical_symbol(doc, word, offset) {
      return self.canonical_rename_locations(&canon, new_name).map(Some);
    }
    Ok(None)
  }

  /// Whether a local binder named `new_name` is in scope at
  /// `offset` in `doc` (the binder stack of the scope walk of the
  /// containing item at the name expression covering `offset`).
  /// Renaming an import use at such a site to `new_name` would
  /// be captured by that binder.
  fn local_binder_in_scope_at(&self, doc: &Document, new_name: &str, offset: usize) -> bool {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    let Some((item_id, item_range)) = with
      .source_map
      .items
      .iter()
      .zip(&with.tree.items)
      .filter(|(item_map, _)| {
        (u32::from(item_map.range.start()) as usize) <= offset
          && offset <= u32::from(item_map.range.end()) as usize
      })
      .map(|(item_map, item)| (item.id(), item_map.range))
      .next()
    else {
      return false;
    };
    let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
    let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
    let tokens = self.identifier_tokens(doc);
    let bound_patterns: BTreeSet<PatternId> = inferred
      .bindings
      .iter()
      .map(|binding| binding.pattern)
      .collect();
    let walk = run_local_walk(
      &body_with,
      &inferred,
      &bound_patterns,
      &tokens,
      "",
      offset,
      item_range,
      None,
      None,
    );
    walk.cursor_stack.iter().any(|binder| binder == new_name)
  }

  /// Whether renaming the import alias `local` in `doc` to
  /// `new_name` would collide: with a top-level item or another
  /// import binding of that name in the file, or by capture at a
  /// use site (a local binder named `new_name` already in scope
  /// where the alias is used).
  fn import_alias_rename_collides(
    &self,
    doc: &Document,
    local: &str,
    new_name: &str,
    locations: &[SymbolLocation],
  ) -> bool {
    if new_name == local {
      return false;
    }
    if self.top_level_item_named(doc, new_name).is_some() {
      return true;
    }
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    let import_collides = with.tree.items.iter().any(|item| {
      matches!(item, Item::Import(import) if import.bindings.iter().any(|binding| binding.local == new_name))
    });
    import_collides
      || locations.iter().any(|location| {
        self.local_binder_in_scope_at(doc, new_name, u32::from(location.range.start()) as usize)
      })
  }

  /// Locations a canonical rename rewrites: the defining token
  /// and unshadowed uses in the defining file, each importer's
  /// imported-name token when the renaming propagates to the name
  /// it imports, and (only for an unaliased import, whose local
  /// name is that imported name) its local uses. An aliased
  /// importer's local alias and uses keep their names:
  /// `import {foo as bar}` renamed at `foo` becomes
  /// `import {<new> as bar}`.
  #[allow(
    clippy::too_many_lines,
    reason = "one branch per file position (definition, importer, re-exporter)"
  )]
  fn canonical_rename_locations(
    &self,
    canon: &CanonicalSymbol,
    new_name: &str,
  ) -> Result<Vec<SymbolLocation>, String> {
    let mut locations: Vec<SymbolLocation> = Vec::new();
    let mut seen: BTreeSet<(String, u32, u32)> = BTreeSet::new();
    let push = |locations: &mut Vec<SymbolLocation>,
                seen: &mut BTreeSet<(String, u32, u32)>,
                other: &Document,
                range: TextRange| {
      let key = (
        other.uri.clone(),
        u32::from(range.start()),
        u32::from(range.end()),
      );
      if seen.insert(key) {
        locations.push(SymbolLocation {
          uri: other.uri.clone(),
          text: other.text.clone(),
          range,
        });
      }
    };
    let Some(def_doc) = self.doc_for_path(&canon.path) else {
      return Ok(locations);
    };
    if new_name != canon.name && self.top_level_item_named(def_doc, new_name).is_some() {
      return Err(format!(
        "renaming `{}` to `{new_name}` would collide with a top-level item in {}",
        canon.name, def_doc.path
      ));
    }
    for (text, range) in self.identifier_tokens(def_doc) {
      if text == canon.name && !self.token_resolves_to_local(def_doc, &canon.name, range) {
        push(&mut locations, &mut seen, def_doc, range);
      }
    }
    for other in self.effective_documents() {
      if other.path == canon.path {
        continue;
      }
      let with = togi_hir::module_item_tree_with_source_map(&self.db, other.file);
      let tokens = self.identifier_tokens(other);
      for (item, item_map) in with.tree.items.iter().zip(&with.source_map.items) {
        match item {
          Item::Import(import) => {
            for (index, binding) in import.bindings.iter().enumerate() {
              if self.import_canonical(other, import, binding).as_ref() != Some(canon) {
                continue;
              }
              let Some(source) = import.source.as_deref() else {
                continue;
              };
              let Some(target) = togi_hir::resolve_togi_specifier(&other.path, source) else {
                continue;
              };
              // The specifier token renames only when the name
              // this binding imports is the canonical name itself
              // (no alias hop in between changed the exported
              // name); an aliased local then keeps its alias.
              if self.exported_name_for_canon(&target, canon, 0).as_deref()
                != Some(canon.name.as_str())
              {
                continue;
              }
              if binding.imported == binding.local {
                for (text, range) in &tokens {
                  if text == &binding.local
                    && !self.token_resolves_to_local(other, &binding.local, *range)
                  {
                    push(&mut locations, &mut seen, other, *range);
                  }
                }
              } else {
                let local_range = item_map.imports.get(index).copied();
                for (text, range) in &tokens {
                  let inside = (u32::from(item_map.range.start()) as usize)
                    <= u32::from(range.start()) as usize
                    && (u32::from(range.end()) as usize)
                      <= (u32::from(item_map.range.end()) as usize);
                  if text == &binding.imported && inside && Some(*range) != local_range {
                    push(&mut locations, &mut seen, other, *range);
                  }
                }
              }
            }
          },
          Item::ExportNamed(forward) => {
            for (index, spec) in forward.specifiers.iter().enumerate() {
              let renames = if let Some(source) = forward.source.as_deref() {
                let Some(target) = togi_hir::resolve_togi_specifier(&other.path, source) else {
                  continue;
                };
                self.chase_export(&target, &spec.name, 0).as_ref() == Some(canon)
                  && self.exported_name_for_canon(&target, canon, 0).as_deref()
                    == Some(canon.name.as_str())
              } else {
                // `export {local}`: the specifier token renames
                // only when the local name itself renames, which
                // for an imported local means an unaliased import
                // of the canonical name.
                with.tree.items.iter().any(|candidate| {
                  let Item::Import(candidate_import) = candidate else {
                    return false;
                  };
                  candidate_import
                    .bindings
                    .iter()
                    .find(|binding| binding.local == spec.name)
                    .is_some_and(|binding| {
                      binding.local == binding.imported
                        && self
                          .import_canonical(other, candidate_import, binding)
                          .as_ref()
                          == Some(canon)
                    })
                })
              };
              // The exported alias (if any) never renames here.
              if renames && let Some(range) = item_map.specifiers.get(index).copied() {
                push(&mut locations, &mut seen, other, range);
              }
            }
          },
          _ => {},
        }
      }
    }
    locations.sort_by(|a, b| {
      a.uri
        .cmp(&b.uri)
        .then_with(|| a.range.start().cmp(&b.range.start()))
    });
    Ok(locations)
  }

  /// The name under which `canon` is exported from the file at
  /// `path`, following re-export forwards and `export *` (whose
  /// exported name is the target's). `None` when the file does
  /// not export `canon`. Depth-capped; cycles resolve to `None`.
  fn exported_name_for_canon(
    &self,
    path: &str,
    canon: &CanonicalSymbol,
    depth: usize,
  ) -> Option<String> {
    if depth > 16 {
      return None;
    }
    let doc = self.doc_for_path(path)?;
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      match item {
        Item::ExportNamed(forward) =>
          for spec in &forward.specifiers {
            if let Some(source) = forward.source.as_deref() {
              if let Some(target) = togi_hir::resolve_togi_specifier(&doc.path, source)
                && self.chase_export(&target, &spec.name, 0).as_ref() == Some(canon)
              {
                return Some(spec.exported().to_owned());
              }
            } else if doc.path == canon.path && spec.name == canon.name {
              return Some(spec.exported().to_owned());
            } else {
              let imported = with.tree.items.iter().any(|candidate| {
                let Item::Import(candidate_import) = candidate else {
                  return false;
                };
                candidate_import.bindings.iter().any(|binding| {
                  binding.local == spec.name
                    && self
                      .import_canonical(doc, candidate_import, binding)
                      .as_ref()
                      == Some(canon)
                })
              });
              if imported {
                return Some(spec.exported().to_owned());
              }
            }
          },
        Item::ExportAll(star) if star.name.is_none() => {
          if let Some(source) = star.source.as_deref()
            && let Some(target) = togi_hir::resolve_togi_specifier(&doc.path, source)
            && let Some(name) = self.exported_name_for_canon(&target, canon, depth + 1)
          {
            return Some(name);
          }
        },
        _ => {},
      }
    }
    if doc.path == canon.path && self.top_level_item_named(doc, &canon.name).is_some() {
      return Some(canon.name.clone());
    }
    None
  }

  /// The scope-aware local definition `word` at `offset` resolves
  /// to, if it has a declaration range and a hover. A use after a
  /// sibling `let`'s scope has ended, or before it began, does not
  /// resolve to that `let`.
  pub fn local_at(&self, doc: &Document, word: &str, offset: usize) -> Option<LocalDef> {
    match self.local_resolution(doc, word, offset, None) {
      LocalOutcome::Resolved(info) => Some(LocalDef {
        range: info.decl_range?,
        hover: info.hover?,
      }),
      LocalOutcome::NotLocal | LocalOutcome::Ambiguous(_) => None,
    }
  }

  /// Locations for a local `word` at `offset`, resolved through the
  /// HIR scope walk of the containing item: `Ok(None)` when the
  /// occurrence is not a local binding (callers fall through to the
  /// top-level/JS-import handling), `Err(reason)` when it is a
  /// local occurrence the scope data cannot resolve confidently —
  /// a handler-clause parameter or block-local `fn` without a
  /// declaration range, an unsupported construct in the body, or
  /// (when `new_name` is given) a rename that an enclosing local
  /// binding would capture. Callers must refuse on `Err` rather
  /// than guess by name text.
  pub fn scoped_symbol_locations(
    &self,
    doc: &Document,
    word: &str,
    offset: usize,
    include_declaration: bool,
    new_name: Option<&str>,
  ) -> Result<Option<Vec<SymbolLocation>>, String> {
    match self.local_resolution(doc, word, offset, new_name) {
      LocalOutcome::NotLocal => Ok(None),
      LocalOutcome::Ambiguous(reason) => Err(reason),
      LocalOutcome::Resolved(info) => {
        let Some(decl) = info.decl_range else {
          return Err(format!(
            "local binding `{word}` has no declaration range in the scope data; refusing to guess by name match"
          ));
        };
        if info.collision {
          return Err(format!(
            "renaming `{word}` to `{}` would be captured by another local binding in scope",
            new_name.unwrap_or_default()
          ));
        }
        let mut ranges: Vec<TextRange> = Vec::new();
        if include_declaration {
          ranges.push(decl);
        }
        ranges.extend(info.uses.iter().copied().filter(|range| *range != decl));
        ranges.sort_by_key(|range| (u32::from(range.start()), u32::from(range.end())));
        ranges.dedup();
        Ok(Some(
          ranges
            .into_iter()
            .map(|range| SymbolLocation {
              uri: doc.uri.clone(),
              text: doc.text.clone(),
              range,
            })
            .collect(),
        ))
      },
    }
  }

  /// Resolve `word` at `offset` against the local binders of the
  /// item containing it, walking the lowered body with a scope
  /// stack (parameters, pattern bindings, closure and handler
  /// parameters, hoisted block-local `fn`s, synthetic contract
  /// binders) mirroring `togi_types` binder semantics. `new_name`
  /// additionally reports whether renaming the resolved binding to
  /// it would be captured by (or capture) another local binding.
  #[allow(
    clippy::too_many_lines,
    reason = "one step per resolution stage (item, declaration token, use, region)"
  )]
  fn local_resolution(
    &self,
    doc: &Document,
    word: &str,
    offset: usize,
    new_name: Option<&str>,
  ) -> LocalOutcome {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    let Some((item_id, item_range)) = with
      .source_map
      .items
      .iter()
      .zip(&with.tree.items)
      .filter(|(item_map, _)| {
        (u32::from(item_map.range.start()) as usize) <= offset
          && offset <= u32::from(item_map.range.end()) as usize
      })
      .map(|(item_map, item)| (item.id(), item_map.range))
      .next()
    else {
      return LocalOutcome::NotLocal;
    };
    let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
    let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
    let tokens = self.identifier_tokens(doc);
    let bound_patterns: BTreeSet<PatternId> = inferred
      .bindings
      .iter()
      .map(|binding| binding.pattern)
      .collect();
    let walk = run_local_walk(
      &body_with,
      &inferred,
      &bound_patterns,
      &tokens,
      word,
      offset,
      item_range,
      None,
      None,
    );
    // The declaration token itself: a registered binding of this
    // name whose range contains the cursor (most specific wins;
    // a tie between distinct bindings is ambiguous).
    let mut decl_hits: Vec<(BindingKey, TextRange)> = walk
      .decls
      .iter()
      .filter(|(_, decl)| {
        decl.name == word
          && decl.range.is_some_and(|range| {
            (u32::from(range.start()) as usize) <= offset
              && offset <= u32::from(range.end()) as usize
          })
      })
      .filter_map(|(key, decl)| decl.range.map(|range| (*key, range)))
      .collect();
    decl_hits.sort_by_key(|(_, range)| {
      (
        u32::from(range.end()) - u32::from(range.start()),
        std::cmp::Reverse(u32::from(range.start())),
      )
    });
    let target = if let Some((key, range)) = decl_hits.first().copied() {
      if decl_hits
        .iter()
        .any(|(other, other_range)| *other != key && *other_range == range)
      {
        return LocalOutcome::Ambiguous(format!(
          "multiple local bindings of `{word}` cover the cursor"
        ));
      }
      Some(key)
    } else {
      walk.cursor_binding
    };
    let Some(key) = target else {
      // Not a recorded use or declaration of a local: refuse only
      // when the token sits inside the region of a binder the
      // scope data cannot range (a handler-clause parameter or a
      // block-local `fn` declaration token).
      let on_token = tokens.iter().any(|(text, range)| {
        text == word
          && (u32::from(range.start()) as usize) <= offset
          && offset <= u32::from(range.end()) as usize
          && walk.regions.iter().any(|region| {
            u32::from(region.start()) <= u32::from(range.start())
              && u32::from(range.end()) <= u32::from(region.end())
          })
      });
      return if on_token {
        LocalOutcome::Ambiguous(format!(
          "local binding `{word}` at the cursor has no declaration range in the scope data"
        ))
      } else {
        LocalOutcome::NotLocal
      };
    };
    if walk.incomplete {
      return LocalOutcome::Ambiguous(format!(
        "the body containing `{word}` has unsupported constructs; its scope cannot be resolved confidently"
      ));
    }
    let decl = walk.decls.get(&key);
    let name = decl.map_or_else(|| word.to_owned(), |decl| decl.name.clone());
    let mut seen: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut uses: Vec<TextRange> = Vec::new();
    for (use_key, range) in &walk.uses {
      if *use_key == key && seen.insert((u32::from(range.start()), u32::from(range.end()))) {
        uses.push(*range);
      }
    }
    uses.sort_by_key(|range| (u32::from(range.start()), u32::from(range.end())));
    let collision = new_name.is_some_and(|rename_to| {
      rename_to != word
        && run_local_walk(
          &body_with,
          &inferred,
          &bound_patterns,
          &tokens,
          word,
          offset,
          item_range,
          Some(key),
          Some(rename_to),
        )
        .collision
    });
    let hover = local_hover(key, &name, &inferred, walk.cursor_use_ty.as_deref());
    LocalOutcome::Resolved(ResolvedLocal {
      decl_range: decl.and_then(|decl| decl.range),
      uses,
      hover,
      collision,
    })
  }

  pub fn expr_hover(&self, doc: &Document, word: &str, offset: usize) -> Option<String> {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    for item in &with.tree.items {
      let item_id = item.id();
      let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
      let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
      for (expr_id, ty) in &inferred.expr_types {
        let range = body_with.source_map.expr_range(*expr_id);
        if (u32::from(range.start()) as usize) <= offset
          && offset <= u32::from(range.end()) as usize
          && matches!(body_with.body.expr(*expr_id), Expr::Name(name) if name == word)
        {
          return Some(format!("{word}: {ty}"));
        }
      }
    }
    None
  }

  /// Whether the name expression for `word` at `offset` actually
  /// resolves to the import binding of the same name: a name
  /// expression sits at the cursor (as in `expr_hover`) and no
  /// enclosing binder — a function or closure parameter, a
  /// `let`/`for`/match/if-let pattern binding, a handler-clause
  /// parameter, a hoisted block-local `fn`, a visible module-level
  /// `let`, or the synthetic `result` binder of an `ensures` clause
  /// — shadows `word` there. Merely having a name expression at
  /// the cursor is not proof of resolving to the import.
  pub fn name_expr_resolves_to_import(&self, doc: &Document, word: &str, offset: usize) -> bool {
    let with = togi_hir::module_item_tree_with_source_map(&self.db, doc.file);
    let has_import = with.tree.items.iter().any(|item| {
      matches!(item, Item::Import(import) if import.bindings.iter().any(|binding| binding.local == word))
    });
    if !has_import {
      return false;
    }
    for item in &with.tree.items {
      let item_id = item.id();
      let body_with = togi_hir::function_body_with_source_map(&self.db, doc.file, item_id);
      let inferred = togi_types::infer_body(&self.db, self.package, doc.file, item_id);
      let targets: BTreeSet<ExprId> = inferred
        .expr_types
        .iter()
        .filter_map(|(expr_id, _ty)| {
          let range = body_with.source_map.expr_range(*expr_id);
          ((u32::from(range.start()) as usize) <= offset
            && offset <= u32::from(range.end()) as usize
            && matches!(body_with.body.expr(*expr_id), Expr::Name(name) if name == word))
          .then_some(*expr_id)
        })
        .collect();
      if targets.is_empty() {
        continue;
      }
      let bound_patterns: BTreeSet<PatternId> = inferred
        .bindings
        .iter()
        .filter(|binding| binding.name == word)
        .map(|binding| binding.pattern)
        .collect();
      let module_shadowed = self.module_let_binds_word(doc, &with.tree.items, item, word);
      let mut search = ShadowSearch {
        word,
        targets: &targets,
        bound_patterns: &bound_patterns,
        module_shadowed,
        found_unshadowed: false,
      };
      search.search_body(&body_with.body);
      if search.found_unshadowed {
        return true;
      }
    }
    false
  }

  /// Whether a module-level `let` binding visible from `item`
  /// binds `word` (and so shadows a same-named import there),
  /// mirroring `togi_hir` resolution: a `fn` body sees every
  /// top-level `let` in the module, while a top-level statement
  /// body sees only the `let`s of earlier top-level items.
  fn module_let_binds_word(&self, doc: &Document, items: &[Item], item: &Item, word: &str) -> bool {
    let top_level = matches!(item, Item::TopLevel(_));
    for candidate in items {
      if top_level && candidate.id().index() >= item.id().index() {
        break;
      }
      if !matches!(candidate, Item::TopLevel(_)) {
        continue;
      }
      let top_with = togi_hir::function_body_with_source_map(&self.db, doc.file, candidate.id());
      let top_inferred = togi_types::infer_body(&self.db, self.package, doc.file, candidate.id());
      let bound_patterns: BTreeSet<PatternId> = top_inferred
        .bindings
        .iter()
        .filter(|binding| binding.name == word)
        .map(|binding| binding.pattern)
        .collect();
      for statement in &top_with.body.statements {
        if let Statement::Let { pattern, .. } = statement
          && pattern_binds_word(&top_with.body, &bound_patterns, word, *pattern, 0)
        {
          return true;
        }
      }
    }
    false
  }

  pub fn top_level_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    match item {
      Item::Function(_) => self.function_hover(doc, item),
      Item::Struct(_) => self.struct_hover(doc, item),
      Item::Enum(_) => self.enum_hover(doc, item),
      Item::TypeAlias(_) => self.type_alias_hover(doc, item),
      Item::Effect(_) => self.effect_hover(doc, item),
      Item::EffectAlias(_) => Self::effect_alias_hover(doc, item),
      _ => None,
    }
  }

  fn function_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::Function(fn_item) = item else {
      return None;
    };
    let sig = togi_types::item_signature(&self.db, self.package, doc.file, fn_item.id);
    let inferred = togi_types::infer_body(&self.db, self.package, doc.file, fn_item.id);
    let params: Vec<String> = sig
      .params
      .iter()
      .enumerate()
      .map(|(index, param)| {
        let display = param.pattern_text.as_deref().unwrap_or(&param.name);
        let ty = param
          .ty
          .clone()
          .or_else(|| inferred.param_types.get(index).cloned());
        ty.map_or_else(|| display.to_owned(), |ty| format!("{display}: {ty}"))
      })
      .collect();
    let ret = sig
      .return_type
      .clone()
      .or_else(|| inferred.return_type.clone())
      .unwrap_or_else(togi_types::Type::unknown);
    let generics = if sig.generic_params.is_empty() {
      String::new()
    } else {
      format!("<{}>", sig.generic_params.join(", "))
    };
    let display = sig.receiver_type_name.as_ref().map_or_else(
      || fn_item.name.clone(),
      |receiver| format!("{receiver}::{}", fn_item.name),
    );
    let row = sig
      .effects
      .or_else(|| inferred.effect_row.clone())
      .unwrap_or_default();
    let row_text = if row.is_empty() {
      String::new()
    } else {
      format!(" with {}", row.display())
    };
    Some(format!(
      "fn {display}{generics}({}) -> {ret}{row_text}",
      params.join(", ")
    ))
  }

  fn struct_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::Struct(struct_item) = item else {
      return None;
    };
    let fields = togi_types::struct_fields(&self.db, self.package, doc.file, struct_item.id);
    let parts: Vec<String> = fields
      .fields
      .iter()
      .map(|field| {
        field.name.as_ref().map_or_else(
          || format!("{}", field.ty),
          |name| format!("{name}: {}", field.ty),
        )
      })
      .collect();
    Some(format!("struct {}({})", struct_item.name, parts.join(", ")))
  }

  fn enum_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::Enum(enum_item) = item else {
      return None;
    };
    let variants = togi_types::enum_variants(&self.db, self.package, doc.file, enum_item.id);
    let mut out = format!("enum {} {{", enum_item.name);
    for variant in &variants.variants {
      out.push('\n');
      if variant.fields.is_empty() {
        let _ = write!(out, "  {},", variant.name);
      } else {
        let parts: Vec<String> = variant
          .fields
          .iter()
          .map(|field| {
            field.name.as_ref().map_or_else(
              || format!("{}", field.ty),
              |name| format!("{name}: {}", field.ty),
            )
          })
          .collect();
        let _ = write!(out, "  {}({}),", variant.name, parts.join(", "));
      }
    }
    out.push_str("\n}");
    Some(out)
  }

  fn type_alias_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::TypeAlias(alias_item) = item else {
      return None;
    };
    let target = togi_types::type_alias_target(&self.db, self.package, doc.file, alias_item.id);
    let ty = target.ty.unwrap_or_else(togi_types::Type::unknown);
    Some(format!("type {} = {ty}", alias_item.name))
  }

  fn effect_hover(&self, doc: &Document, item: &Item) -> Option<String> {
    let Item::Effect(effect_item) = item else {
      return None;
    };
    let decl = togi_types::effect_decl(&self.db, self.package, doc.file, effect_item.id);
    let mut out = format!("effect {} {{", effect_item.name);
    for operation in &decl.operations {
      let kind = if operation.ctl { "ctl" } else { "fn" };
      let params: Vec<String> = operation.params.iter().map(ToString::to_string).collect();
      let _ = write!(
        out,
        "\n  {kind} {}({}) -> {}",
        operation.name,
        params.join(", "),
        operation.ret
      );
    }
    out.push_str("\n}");
    Some(out)
  }

  fn effect_alias_hover(_doc: &Document, item: &Item) -> Option<String> {
    let Item::EffectAlias(alias_item) = item else {
      return None;
    };
    let text = alias_item
      .effects
      .iter()
      .map(|term| term.name.clone())
      .collect::<Vec<_>>()
      .join(" + ");
    Some(format!("effect {} = {text}", alias_item.name))
  }
}

/// Whether pattern `id` in `body` binds `word`: `bound` holds the
/// leaf patterns inference recorded as binding `word` (a bare
/// identifier pattern may be a variant instead of a binding), and
/// a mutable identifier pattern always binds.
fn pattern_binds_word(
  body: &Body,
  bound: &BTreeSet<PatternId>,
  word: &str,
  id: PatternId,
  depth: usize,
) -> bool {
  if depth > 256 {
    return false;
  }
  let Some(pattern) = body.patterns.get(id.index()) else {
    return false;
  };
  match pattern {
    Pattern::Bind { name, .. } => name == word,
    Pattern::Identifier { name, mutable } => name == word && (*mutable || bound.contains(&id)),
    Pattern::Tuple(subs) | Pattern::Or(subs) => subs
      .iter()
      .any(|sub| pattern_binds_word(body, bound, word, *sub, depth + 1)),
    Pattern::Array(elems) => elems.iter().any(|elem| match elem {
      ArrayPatternElement::Pattern(sub) | ArrayPatternElement::Rest(Some(sub)) =>
        pattern_binds_word(body, bound, word, *sub, depth + 1),
      ArrayPatternElement::Rest(None) => false,
    }),
    Pattern::Record { fields, .. } => fields
      .iter()
      .any(|field| pattern_binds_word(body, bound, word, field.pattern, depth + 1)),
    Pattern::PathVariant { fields, .. } => fields
      .iter()
      .any(|field| pattern_binds_word(body, bound, word, field.pattern, depth + 1)),
    Pattern::Range { start, end, .. } =>
      pattern_binds_word(body, bound, word, *start, depth + 1)
        || pattern_binds_word(body, bound, word, *end, depth + 1),
    Pattern::Wildcard | Pattern::Rest | Pattern::Literal(_) | Pattern::Unsupported { .. } => false,
  }
}

/// A scope-aware walk of one body (mirroring the binder semantics of
/// `togi_types`' reference walk) recording whether any target name
/// expression is reached unshadowed by `word`. Only `word` shadowing
/// matters here, so the scope state is a single boolean.
struct ShadowSearch<'a> {
  word: &'a str,
  targets: &'a BTreeSet<ExprId>,
  /// Leaf patterns inference recorded as binding `word` (a bare
  /// identifier pattern may be a variant instead of a binding).
  bound_patterns: &'a BTreeSet<PatternId>,
  /// A visible module-level `let` binds `word` underneath this
  /// body, shadowing the import in the whole body (contracts
  /// included) before any body-local binder is considered.
  module_shadowed: bool,
  found_unshadowed: bool,
}

impl ShadowSearch<'_> {
  fn search_body(&mut self, body: &Body) {
    let param_shadowed = body
      .params
      .iter()
      .any(|param| self.param_binds_word(body, param));
    // The module scope sits underneath the parameter scope.
    let contract_shadowed = param_shadowed || self.module_shadowed;
    let mut shadowed = contract_shadowed;
    self.walk_statements(body, &body.statements, &mut shadowed, 0);
    if let Some(tail) = body.tail {
      self.walk_expr(body, tail, shadowed, 0);
    }
    // Contracts and refinements resolve in the parameter scope.
    for clause in &body.requires {
      self.walk_expr(body, clause.expr, contract_shadowed, 0);
    }
    // `ensures` clauses additionally bind the synthetic return
    // value `result`, shadowing any same-named import (or
    // parameter) there — but nowhere else in the body.
    let ensures_shadowed = contract_shadowed || self.word == "result";
    for clause in &body.ensures {
      self.walk_expr(body, clause.expr, ensures_shadowed, 0);
    }
    for refinement in &body.refinements {
      self.walk_expr(body, refinement.expr, contract_shadowed, 0);
    }
    for invariant in &body.loop_invariants {
      match invariant.condition {
        IfCondition::Expr(id) => self.walk_expr(body, id, contract_shadowed, 0),
        IfCondition::Let { value, .. } => self.walk_expr(body, value, contract_shadowed, 0),
      }
      self.walk_expr(body, invariant.expr, contract_shadowed, 0);
      self.walk_expr(body, invariant.body, contract_shadowed, 0);
    }
  }

  fn param_binds_word(&self, body: &Body, param: &Param) -> bool {
    (param.name == self.word && !param.name.starts_with('$'))
      || param
        .pattern
        .is_some_and(|pattern| self.pattern_binds_word(body, pattern, 0))
  }

  fn pattern_binds_word(&self, body: &Body, id: PatternId, depth: usize) -> bool {
    pattern_binds_word(body, self.bound_patterns, self.word, id, depth)
  }

  fn walk_statements(
    &mut self,
    body: &Body,
    statements: &[Statement],
    shadowed: &mut bool,
    depth: usize,
  ) {
    if depth > 256 {
      return;
    }
    // Local `fn` names are hoisted over the whole statement list.
    for statement in statements {
      if let Statement::LocalFn { name, .. } = statement
        && name == self.word
      {
        *shadowed = true;
      }
    }
    for statement in statements {
      match statement {
        Statement::LocalFn { definition, .. } => {
          self.walk_expr(body, *definition, *shadowed, depth + 1);
        },
        Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          self.walk_expr(body, *init, *shadowed, depth + 1);
          if let Some(else_id) = else_block {
            // The `else` block does not see the pattern's bindings.
            self.walk_expr(body, *else_id, *shadowed, depth + 1);
          }
          if self.pattern_binds_word(body, *pattern, 0) {
            *shadowed = true;
          }
        },
        Statement::Assign { target, value, .. } => {
          self.walk_expr(body, *target, *shadowed, depth + 1);
          self.walk_expr(body, *value, *shadowed, depth + 1);
        },
        Statement::Expr(id) => self.walk_expr(body, *id, *shadowed, depth + 1),
        Statement::Return(value) =>
          if let Some(id) = value {
            self.walk_expr(body, *id, *shadowed, depth + 1);
          },
        Statement::For {
          pattern,
          iterable,
          body: loop_body,
        } => {
          match iterable {
            ForIterable::Range { start, end, .. } => {
              self.walk_expr(body, *start, *shadowed, depth + 1);
              self.walk_expr(body, *end, *shadowed, depth + 1);
            },
            ForIterable::Expr(id) => self.walk_expr(body, *id, *shadowed, depth + 1),
          }
          let inner = *shadowed || self.pattern_binds_word(body, *pattern, 0);
          self.walk_expr(body, *loop_body, inner, depth + 1);
        },
        Statement::While {
          condition,
          body: loop_body,
        } => {
          let inner = match condition {
            IfCondition::Expr(id) => {
              self.walk_expr(body, *id, *shadowed, depth + 1);
              *shadowed
            },
            IfCondition::Let { pattern, value } => {
              self.walk_expr(body, *value, *shadowed, depth + 1);
              *shadowed || self.pattern_binds_word(body, *pattern, 0)
            },
          };
          self.walk_expr(body, *loop_body, inner, depth + 1);
        },
        Statement::Break | Statement::Continue | Statement::Unsupported { .. } => {},
      }
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the shadow walk"
  )]
  fn walk_expr(&mut self, body: &Body, id: ExprId, shadowed: bool, depth: usize) {
    if depth > 256 {
      return;
    }
    if self.targets.contains(&id) {
      if !shadowed {
        self.found_unshadowed = true;
      }
      return;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return;
    };
    match expr {
      Expr::Closure {
        params,
        body: inner,
        ..
      } => {
        let inner_shadowed = shadowed
          || params
            .iter()
            .any(|param| self.param_binds_word(body, param));
        self.walk_expr(body, *inner, inner_shadowed, depth + 1);
      },
      Expr::Block { statements, tail } => {
        let mut inner_shadowed = shadowed;
        self.walk_statements(body, statements, &mut inner_shadowed, depth + 1);
        if let Some(tail_id) = tail {
          self.walk_expr(body, *tail_id, inner_shadowed, depth + 1);
        }
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let then_shadowed = match condition {
          IfCondition::Expr(cond) => {
            self.walk_expr(body, *cond, shadowed, depth + 1);
            shadowed
          },
          IfCondition::Let { pattern, value } => {
            self.walk_expr(body, *value, shadowed, depth + 1);
            shadowed || self.pattern_binds_word(body, *pattern, 0)
          },
        };
        self.walk_expr(body, *then_branch, then_shadowed, depth + 1);
        if let Some(else_id) = else_branch {
          self.walk_expr(body, *else_id, shadowed, depth + 1);
        }
      },
      Expr::Match { subject, arms } => {
        self.walk_expr(body, *subject, shadowed, depth + 1);
        for arm in arms {
          let arm_shadowed = shadowed || self.pattern_binds_word(body, arm.pattern, 0);
          if let Some(guard) = arm.guard {
            self.walk_expr(body, guard, arm_shadowed, depth + 1);
          }
          self.walk_expr(body, arm.body, arm_shadowed, depth + 1);
        }
      },
      Expr::Handle { expr, clauses } => {
        self.walk_expr(body, *expr, shadowed, depth + 1);
        for clause in clauses {
          let (params, clause_body) = match clause {
            HandlerClause::Operation { params, body, .. }
            | HandlerClause::Return { params, body } => (params, *body),
          };
          let inner_shadowed = shadowed
            || params
              .iter()
              .any(|param| self.param_binds_word(body, param));
          self.walk_expr(body, clause_body, inner_shadowed, depth + 1);
        }
      },
      Expr::Member { object, .. } => self.walk_expr(body, *object, shadowed, depth + 1),
      Expr::Call { callee, args, .. } => {
        self.walk_expr(body, *callee, shadowed, depth + 1);
        for arg in args {
          match arg {
            CallArg::Positional(arg_id)
            | CallArg::Spread(arg_id)
            | CallArg::Named { value: arg_id, .. } => {
              self.walk_expr(body, *arg_id, shadowed, depth + 1);
            },
          }
        }
      },
      Expr::Record { fields } =>
        for field in fields {
          match field {
            RecordField::Field { value, .. } => {
              self.walk_expr(body, *value, shadowed, depth + 1);
            },
            RecordField::Spread(spread) => {
              self.walk_expr(body, *spread, shadowed, depth + 1);
            },
          }
        },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let JsxTag::Component(tag_expr) = tag {
          self.walk_expr(body, *tag_expr, shadowed, depth + 1);
        }
        for attribute in attributes {
          self.walk_expr(body, attribute.value(), shadowed, depth + 1);
        }
        for child in children {
          self.walk_expr(body, *child, shadowed, depth + 1);
        }
      },
      Expr::Array(elems) | Expr::Tuple(elems) | Expr::Template { exprs: elems, .. } => {
        for elem in elems {
          self.walk_expr(body, *elem, shadowed, depth + 1);
        }
      },
      Expr::Unary { arg, .. } => self.walk_expr(body, *arg, shadowed, depth + 1),
      Expr::Binary {
        left: a, right: b, ..
      }
      | Expr::Range {
        start: a, end: b, ..
      }
      | Expr::Index {
        object: a,
        index: b,
      }
      | Expr::Pipe { left: a, right: b } => {
        self.walk_expr(body, *a, shadowed, depth + 1);
        self.walk_expr(body, *b, shadowed, depth + 1);
      },
      Expr::New { callee, args } => {
        self.walk_expr(body, *callee, shadowed, depth + 1);
        for arg in args {
          self.walk_expr(body, *arg, shadowed, depth + 1);
        }
      },
      Expr::Propagate(inner)
      | Expr::Try(inner)
      | Expr::Await(inner)
      | Expr::Unsafe(inner)
      | Expr::Spread(inner) => self.walk_expr(body, *inner, shadowed, depth + 1),
      Expr::Return(value) =>
        if let Some(inner) = value {
          self.walk_expr(body, *inner, shadowed, depth + 1);
        },
      Expr::Name(_)
      | Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue
      | Expr::Unsupported { .. } => {},
    }
  }
}

/// Identity of one local binder in a body, for the scope walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BindingKey {
  FnParam(usize),
  Pattern(PatternId),
  ClosureParam(ExprId, usize),
  HandlerParam(usize),
  LocalFn(ExprId),
  Synthetic,
}

/// One registered local declaration.
struct DeclInfo {
  name: String,
  range: Option<TextRange>,
}

/// A resolved local occurrence: its declaration range (when the
/// scope data has one), the use ranges resolving to it, a hover,
/// and whether a rename to the requested new name would collide.
struct ResolvedLocal {
  decl_range: Option<TextRange>,
  uses: Vec<TextRange>,
  hover: Option<String>,
  collision: bool,
}

/// How `word` at an offset resolves against the item's local
/// binders.
enum LocalOutcome {
  /// Not a local occurrence: fall through to top-level handling.
  NotLocal,
  /// A local occurrence the scope data cannot resolve confidently.
  Ambiguous(String),
  /// Resolves to one specific local binding.
  Resolved(ResolvedLocal),
}

impl LocalOutcome {
  const fn is_local(&self) -> bool {
    !matches!(self, Self::NotLocal)
  }
}

/// The hover for a resolved binding, mirroring the historical
/// `local_at` formats (`name: T` for parameters, `let name: T`
/// for pattern bindings).
fn local_hover(
  key: BindingKey,
  name: &str,
  inferred: &togi_types::BodyTypes,
  cursor_use_ty: Option<&str>,
) -> Option<String> {
  match key {
    BindingKey::FnParam(index) => Some(format!(
      "{name}: {}",
      inferred
        .param_types
        .get(index)
        .map_or_else(|| "Unknown".to_owned(), ToString::to_string)
    )),
    BindingKey::Pattern(pattern) => {
      let ty = inferred
        .bindings
        .iter()
        .find(|binding| binding.pattern == pattern && binding.name == name)
        .map(|binding| binding.ty.to_string())
        .or_else(|| inferred.pattern_type(pattern).map(ToString::to_string))
        .unwrap_or_else(|| "Unknown".to_owned());
      Some(format!("let {name}: {ty}"))
    },
    BindingKey::ClosureParam(..) => Some(format!("{name}: {}", cursor_use_ty.unwrap_or("Unknown"))),
    BindingKey::HandlerParam(_) => cursor_use_ty.map(|ty| format!("{name}: {ty}")),
    BindingKey::LocalFn(_) | BindingKey::Synthetic => None,
  }
}

/// The identifier token for `name` inside `range` (smallest such
/// token), or `range` itself when none is inside it. Pattern and
/// name-expression ranges are usually the token already; this
/// keeps a wider recorded range from editing neighbouring text.
fn refine_range(tokens: &[(String, TextRange)], range: TextRange, name: &str) -> TextRange {
  tokens
    .iter()
    .filter(|(text, token)| {
      text == name
        && u32::from(range.start()) <= u32::from(token.start())
        && u32::from(token.end()) <= u32::from(range.end())
    })
    .min_by_key(|(_, token)| {
      (
        u32::from(token.end()) - u32::from(token.start()),
        u32::from(token.start()),
      )
    })
    .map_or(range, |(_, token)| *token)
}

/// Which parameter list a binder comes from.
#[derive(Clone, Copy)]
enum ParamKind {
  Fn,
  Closure(ExprId),
  Handler,
}

/// Run one scope walk over a body and return what it recorded.
#[allow(
  clippy::too_many_arguments,
  reason = "the walk borrows the body's maps, tokens and rename context"
)]
fn run_local_walk<'a>(
  body_with: &'a togi_hir::BodyWithSourceMap,
  inferred: &'a togi_types::BodyTypes,
  bound_patterns: &'a BTreeSet<PatternId>,
  tokens: &'a [(String, TextRange)],
  word: &'a str,
  offset: usize,
  item_range: TextRange,
  target: Option<BindingKey>,
  new_name: Option<&'a str>,
) -> LocalWalk<'a> {
  let mut walk = LocalWalk {
    source_map: &body_with.source_map,
    inferred,
    bound_patterns,
    tokens,
    word,
    offset,
    target,
    new_name,
    stack: Vec::new(),
    decls: BTreeMap::new(),
    uses: Vec::new(),
    cursor_binding: None,
    cursor_name: false,
    cursor_stack: Vec::new(),
    cursor_use_ty: None,
    incomplete: false,
    collision: false,
    regions: Vec::new(),
    handler_counter: 0,
  };
  walk.walk_body(&body_with.body, item_range);
  walk
}

/// A scope-aware walk of one body (mirroring `ShadowSearch`'s
/// binder semantics) recording every local binding, every name
/// expression and the binding it resolves to, and — for a rename
/// target — whether the new name would be captured.
struct LocalWalk<'a> {
  source_map: &'a togi_hir::BodySourceMap,
  inferred: &'a togi_types::BodyTypes,
  bound_patterns: &'a BTreeSet<PatternId>,
  tokens: &'a [(String, TextRange)],
  word: &'a str,
  offset: usize,
  target: Option<BindingKey>,
  new_name: Option<&'a str>,
  stack: Vec<(String, BindingKey)>,
  decls: BTreeMap<BindingKey, DeclInfo>,
  uses: Vec<(BindingKey, TextRange)>,
  cursor_binding: Option<BindingKey>,
  cursor_name: bool,
  /// Binder names in scope at the cursor name expression (the
  /// stack when the walk reaches it), for capture checks against
  /// a name other than the walked word.
  cursor_stack: Vec<String>,
  cursor_use_ty: Option<String>,
  /// An unsupported construct was met: recorded uses may be
  /// incomplete, so a resolved local must be refused.
  incomplete: bool,
  collision: bool,
  /// Ranges of binders without declaration ranges (handler-clause
  /// parameters, block-local `fn` names) for the declaration-token
  /// fallback in `local_resolution`.
  regions: Vec<TextRange>,
  handler_counter: usize,
}

impl LocalWalk<'_> {
  fn expr_range(&self, id: ExprId) -> Option<TextRange> {
    self.source_map.expr_ranges.get(id.index()).copied()
  }

  fn register(&mut self, key: BindingKey, name: &str, range: Option<TextRange>) {
    self.decls.entry(key).or_insert_with(|| DeclInfo {
      name: name.to_owned(),
      range,
    });
  }

  /// Push `(name, key, range)` binders and register their
  /// declarations; returns how many were pushed.
  fn push_bindings(&mut self, bindings: Vec<(String, BindingKey, Option<TextRange>)>) -> usize {
    let count = bindings.len();
    for (name, key, range) in bindings {
      self.register(key, &name, range);
      self.stack.push((name, key));
    }
    count
  }

  /// Every leaf of pattern `id` that actually binds, as
  /// `(name, key, declaration range)`.
  fn collect_pattern_bindings(
    &mut self,
    body: &Body,
    id: PatternId,
    out: &mut Vec<(String, BindingKey, Option<TextRange>)>,
    depth: usize,
  ) {
    if depth > 256 {
      return;
    }
    let Some(pattern) = body.patterns.get(id.index()) else {
      return;
    };
    match pattern {
      Pattern::Bind { name, .. } => out.push((
        name.clone(),
        BindingKey::Pattern(id),
        self.pattern_decl_range(id, name),
      )),
      Pattern::Identifier { name, mutable } =>
        if *mutable || self.bound_patterns.contains(&id) {
          out.push((
            name.clone(),
            BindingKey::Pattern(id),
            self.pattern_decl_range(id, name),
          ));
        },
      Pattern::Tuple(subs) | Pattern::Or(subs) => {
        let subs = subs.clone();
        for sub in subs {
          self.collect_pattern_bindings(body, sub, out, depth + 1);
        }
      },
      Pattern::Array(elems) => {
        let elems = elems.clone();
        for elem in elems {
          match elem {
            ArrayPatternElement::Pattern(sub) | ArrayPatternElement::Rest(Some(sub)) => {
              self.collect_pattern_bindings(body, sub, out, depth + 1);
            },
            ArrayPatternElement::Rest(None) => {},
          }
        }
      },
      Pattern::Record { fields, .. } => {
        let fields = fields.clone();
        for field in fields {
          self.collect_pattern_bindings(body, field.pattern, out, depth + 1);
        }
      },
      Pattern::PathVariant { fields, .. } => {
        let fields = fields.clone();
        for field in fields {
          self.collect_pattern_bindings(body, field.pattern, out, depth + 1);
        }
      },
      Pattern::Range { start, end, .. } => {
        let (start, end) = (*start, *end);
        self.collect_pattern_bindings(body, start, out, depth + 1);
        self.collect_pattern_bindings(body, end, out, depth + 1);
      },
      Pattern::Unsupported { .. } => {
        self.incomplete = true;
      },
      Pattern::Wildcard | Pattern::Rest | Pattern::Literal(_) => {},
    }
  }

  fn pattern_decl_range(&self, id: PatternId, name: &str) -> Option<TextRange> {
    let range = self.source_map.pattern_ranges.get(id.index()).copied()?;
    Some(refine_range(self.tokens, range, name))
  }

  fn push_pattern_bindings(&mut self, body: &Body, id: PatternId) -> usize {
    let mut bindings = Vec::new();
    self.collect_pattern_bindings(body, id, &mut bindings, 0);
    self.push_bindings(bindings)
  }

  /// Push the binders of one parameter list; returns how many
  /// were pushed.
  fn push_param_bindings(
    &mut self,
    body: &Body,
    params: &[Param],
    kind: ParamKind,
    region: Option<TextRange>,
  ) -> usize {
    let mut bindings: Vec<(String, BindingKey, Option<TextRange>)> = Vec::new();
    for (index, param) in params.iter().enumerate() {
      if let Some(pattern) = param.pattern {
        self.collect_pattern_bindings(body, pattern, &mut bindings, 0);
        continue;
      }
      if param.name.starts_with('$') || param.name.is_empty() {
        continue;
      }
      let (key, range) = match kind {
        ParamKind::Fn => (
          BindingKey::FnParam(index),
          self.source_map.param_ranges.get(index).copied(),
        ),
        ParamKind::Closure(expr) => {
          let range = self
            .source_map
            .closure_param_ranges
            .get(expr.index())
            .and_then(|ranges| ranges.get(index))
            .copied();
          (BindingKey::ClosureParam(expr, index), range)
        },
        ParamKind::Handler => {
          self.handler_counter += 1;
          (BindingKey::HandlerParam(self.handler_counter), None)
        },
      };
      if range.is_none()
        && param.name == self.word
        && let Some(region) = region
      {
        self.regions.push(region);
      }
      bindings.push((param.name.clone(), key, range));
    }
    self.push_bindings(bindings)
  }

  fn note_collision(&mut self, name: &str, resolved: Option<BindingKey>) {
    let (Some(target), Some(new_name)) = (self.target, self.new_name) else {
      return;
    };
    let Some(target_pos) = self.stack.iter().rposition(|(_, key)| *key == target) else {
      return;
    };
    // A target use captured by a `new_name` binder declared inside
    // the target's scope (stack entries after the target).
    if resolved == Some(target)
      && self.stack[target_pos + 1 ..]
        .iter()
        .any(|(binder, _)| binder == new_name)
    {
      self.collision = true;
    }
    // A `new_name` use that currently resolves outside the target
    // (outer binder or none) would resolve to the renamed target.
    if name == new_name {
      let resolved_pos =
        resolved.and_then(|key| self.stack.iter().rposition(|(_, binder)| *binder == key));
      if resolved_pos.is_none_or(|pos| target_pos > pos) {
        self.collision = true;
      }
    }
  }

  fn walk_body(&mut self, body: &Body, item_range: TextRange) {
    let params = body.params.clone();
    self.push_param_bindings(body, &params, ParamKind::Fn, None);
    let param_len = self.stack.len();
    let statements = body.statements.clone();
    self.walk_statements(body, &statements, Some(item_range), 0);
    if let Some(tail) = body.tail {
      self.walk_expr(body, tail, 0);
    }
    // Contracts and refinements resolve in the parameter scope.
    self.stack.truncate(param_len);
    for clause in &body.requires {
      self.walk_expr(body, clause.expr, 0);
    }
    self
      .stack
      .push(("result".to_owned(), BindingKey::Synthetic));
    for clause in &body.ensures {
      self.walk_expr(body, clause.expr, 0);
    }
    self.stack.pop();
    self.stack.push(("self".to_owned(), BindingKey::Synthetic));
    for refinement in &body.refinements {
      self.walk_expr(body, refinement.expr, 0);
    }
    self.stack.pop();
    for invariant in &body.loop_invariants {
      match invariant.condition {
        IfCondition::Expr(id) => self.walk_expr(body, id, 0),
        IfCondition::Let { value, .. } => self.walk_expr(body, value, 0),
      }
      self.walk_expr(body, invariant.expr, 0);
      self.walk_expr(body, invariant.body, 0);
    }
  }

  fn walk_statements(
    &mut self,
    body: &Body,
    statements: &[Statement],
    block_range: Option<TextRange>,
    depth: usize,
  ) {
    if depth > 256 {
      return;
    }
    // Local `fn` names are hoisted over the whole statement list.
    let mut hoisted: Vec<(String, BindingKey, Option<TextRange>)> = Vec::new();
    for statement in statements {
      if let Statement::LocalFn { name, definition } = statement {
        hoisted.push((name.clone(), BindingKey::LocalFn(*definition), None));
      }
    }
    if let Some(range) = block_range
      && hoisted.iter().any(|(name, _, _)| name == self.word)
    {
      self.regions.push(range);
    }
    self.push_bindings(hoisted);
    for statement in statements {
      match statement {
        Statement::LocalFn { definition, .. } => {
          self.walk_expr(body, *definition, depth + 1);
        },
        Statement::Let {
          pattern,
          init,
          else_block,
          ..
        } => {
          self.walk_expr(body, *init, depth + 1);
          if let Some(else_id) = else_block {
            // The `else` block does not see the pattern's bindings.
            self.walk_expr(body, *else_id, depth + 1);
          }
          self.push_pattern_bindings(body, *pattern);
        },
        Statement::Assign { target, value, .. } => {
          self.walk_expr(body, *target, depth + 1);
          self.walk_expr(body, *value, depth + 1);
        },
        Statement::Expr(id) => self.walk_expr(body, *id, depth + 1),
        Statement::Return(value) =>
          if let Some(id) = value {
            self.walk_expr(body, *id, depth + 1);
          },
        Statement::For {
          pattern,
          iterable,
          body: loop_body,
        } => {
          match iterable {
            ForIterable::Range { start, end, .. } => {
              self.walk_expr(body, *start, depth + 1);
              self.walk_expr(body, *end, depth + 1);
            },
            ForIterable::Expr(id) => self.walk_expr(body, *id, depth + 1),
          }
          let saved = self.stack.len();
          self.push_pattern_bindings(body, *pattern);
          self.walk_expr(body, *loop_body, depth + 1);
          self.stack.truncate(saved);
        },
        Statement::While {
          condition,
          body: loop_body,
        } => {
          let saved = self.stack.len();
          match condition {
            IfCondition::Expr(id) => self.walk_expr(body, *id, depth + 1),
            IfCondition::Let { pattern, value } => {
              self.walk_expr(body, *value, depth + 1);
              self.push_pattern_bindings(body, *pattern);
            },
          }
          self.walk_expr(body, *loop_body, depth + 1);
          self.stack.truncate(saved);
        },
        Statement::Break | Statement::Continue => {},
        Statement::Unsupported { .. } => {
          self.incomplete = true;
        },
      }
    }
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind in the local scope walk"
  )]
  fn walk_expr(&mut self, body: &Body, id: ExprId, depth: usize) {
    if depth > 256 {
      return;
    }
    let Some(expr) = body.exprs.get(id.index()) else {
      return;
    };
    match expr {
      Expr::Name(name) => {
        let Some(range) = self.expr_range(id) else {
          self.incomplete = true;
          return;
        };
        let resolved = self
          .stack
          .iter()
          .rev()
          .find(|(binder, _)| binder == name)
          .map(|(_, key)| *key);
        if (u32::from(range.start()) as usize) <= self.offset
          && self.offset <= u32::from(range.end()) as usize
        {
          self.cursor_stack = self
            .stack
            .iter()
            .map(|(binder, _)| binder.clone())
            .collect();
        }
        if name == self.word
          && (u32::from(range.start()) as usize) <= self.offset
          && self.offset <= u32::from(range.end()) as usize
        {
          self.cursor_name = true;
          self.cursor_binding = resolved;
          if resolved.is_some() {
            self.cursor_use_ty = self.inferred.expr_type(id).map(ToString::to_string);
          }
        }
        if let Some(key) = resolved {
          self
            .uses
            .push((key, refine_range(self.tokens, range, name)));
        }
        self.note_collision(name, resolved);
      },
      Expr::Closure {
        params,
        body: inner,
        ..
      } => {
        let saved = self.stack.len();
        let params = params.clone();
        self.push_param_bindings(body, &params, ParamKind::Closure(id), self.expr_range(id));
        self.walk_expr(body, *inner, depth + 1);
        self.stack.truncate(saved);
      },
      Expr::Block { statements, tail } => {
        let saved = self.stack.len();
        let statements = statements.clone();
        self.walk_statements(body, &statements, self.expr_range(id), depth + 1);
        if let Some(tail_id) = tail {
          self.walk_expr(body, *tail_id, depth + 1);
        }
        self.stack.truncate(saved);
      },
      Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let saved = self.stack.len();
        match condition {
          IfCondition::Expr(cond) => self.walk_expr(body, *cond, depth + 1),
          IfCondition::Let { pattern, value } => {
            self.walk_expr(body, *value, depth + 1);
            self.push_pattern_bindings(body, *pattern);
          },
        }
        self.walk_expr(body, *then_branch, depth + 1);
        self.stack.truncate(saved);
        if let Some(else_id) = else_branch {
          self.walk_expr(body, *else_id, depth + 1);
        }
      },
      Expr::Match { subject, arms } => {
        self.walk_expr(body, *subject, depth + 1);
        let arms = arms.clone();
        for arm in arms {
          let saved = self.stack.len();
          self.push_pattern_bindings(body, arm.pattern);
          if let Some(guard) = arm.guard {
            self.walk_expr(body, guard, depth + 1);
          }
          self.walk_expr(body, arm.body, depth + 1);
          self.stack.truncate(saved);
        }
      },
      Expr::Handle { expr, clauses } => {
        self.walk_expr(body, *expr, depth + 1);
        let clauses = clauses.clone();
        let region = self.expr_range(id);
        for clause in clauses {
          let (params, clause_body) = match &clause {
            HandlerClause::Operation { params, body, .. }
            | HandlerClause::Return { params, body } => (params.clone(), *body),
          };
          let saved = self.stack.len();
          self.push_param_bindings(body, &params, ParamKind::Handler, region);
          self.walk_expr(body, clause_body, depth + 1);
          self.stack.truncate(saved);
        }
      },
      Expr::Member { object, .. } => self.walk_expr(body, *object, depth + 1),
      Expr::Call { callee, args, .. } => {
        self.walk_expr(body, *callee, depth + 1);
        for arg in args {
          match arg {
            CallArg::Positional(arg_id)
            | CallArg::Spread(arg_id)
            | CallArg::Named { value: arg_id, .. } => {
              self.walk_expr(body, *arg_id, depth + 1);
            },
          }
        }
      },
      Expr::Record { fields } =>
        for field in fields {
          match field {
            RecordField::Field { value, .. } => {
              self.walk_expr(body, *value, depth + 1);
            },
            RecordField::Spread(spread) => {
              self.walk_expr(body, *spread, depth + 1);
            },
          }
        },
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        if let JsxTag::Component(tag_expr) = tag {
          self.walk_expr(body, *tag_expr, depth + 1);
        }
        for attribute in attributes {
          self.walk_expr(body, attribute.value(), depth + 1);
        }
        for child in children {
          self.walk_expr(body, *child, depth + 1);
        }
      },
      Expr::Array(elems) | Expr::Tuple(elems) | Expr::Template { exprs: elems, .. } => {
        let elems = elems.clone();
        for elem in elems {
          self.walk_expr(body, elem, depth + 1);
        }
      },
      Expr::Unary { arg, .. } => self.walk_expr(body, *arg, depth + 1),
      Expr::Binary {
        left: a, right: b, ..
      }
      | Expr::Range {
        start: a, end: b, ..
      }
      | Expr::Index {
        object: a,
        index: b,
      }
      | Expr::Pipe { left: a, right: b } => {
        self.walk_expr(body, *a, depth + 1);
        self.walk_expr(body, *b, depth + 1);
      },
      Expr::New { callee, args } => {
        self.walk_expr(body, *callee, depth + 1);
        for arg in args {
          self.walk_expr(body, *arg, depth + 1);
        }
      },
      Expr::Propagate(inner)
      | Expr::Try(inner)
      | Expr::Await(inner)
      | Expr::Unsafe(inner)
      | Expr::Spread(inner) => self.walk_expr(body, *inner, depth + 1),
      Expr::Return(value) =>
        if let Some(inner) = value {
          self.walk_expr(body, *inner, depth + 1);
        },
      Expr::Unsupported { .. } => {
        self.incomplete = true;
      },
      Expr::Path(_)
      | Expr::StringLiteral(_)
      | Expr::NumberLiteral(_)
      | Expr::BooleanLiteral(_)
      | Expr::Break
      | Expr::Continue => {},
    }
  }
}

#[cfg(test)]
mod tests {
  use crate::server::Server;

  #[test]
  fn repeated_hover_on_an_import_reuses_the_cached_jsdoc_lookup() {
    // Regression: every hover rebuilt a full tsrs program for the
    // imported name's JSDoc. The second hover on the same import
    // must come from the session cache (counted via the
    // `jsdoc_builds` test seam, not wall-clock), `None` results
    // cache too, and editing the `.d.ts` (length changes) must
    // invalidate and rebuild.
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-jsdoc-cache-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, text: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, text).expect("write fixture");
    };
    write(
      "node_modules/libpkg/package.json",
      "{\"name\":\"libpkg\",\"type\":\"module\",\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}",
    );
    write(
      "node_modules/libpkg/index.d.ts",
      "/** Adds two numbers. */\nexport declare function add(a: number, b: number): number;\n\
       export declare function undocumented(x: number): number;\n",
    );
    write(
      "node_modules/libpkg/index.js",
      "export function add(a, b) { return a + b }\n",
    );
    let source = "import { add, undocumented } from 'libpkg'\n\
                  export fn f() -> Int with Js {\n  add(1, 2)\n}\n";
    let uri = format!("file://{}/src/m.tg", root.display());

    let mut server = Server::new();
    server.open_document(uri, source.to_owned());
    let doc = server.docs.values().next().expect("open document");

    let first = server.imported_jsdoc(doc, "add").expect("JSDoc resolves");
    assert!(first.contains("Adds two numbers"), "{first}");
    assert_eq!(server.jsdoc_builds.get(), 1, "first hover builds once");
    let second = server.imported_jsdoc(doc, "add").expect("JSDoc resolves");
    assert_eq!(second, first);
    assert_eq!(server.jsdoc_builds.get(), 1, "second hover hits the cache");

    // A `None` (no JSDoc on the export) is a result and caches too.
    assert_eq!(server.imported_jsdoc(doc, "undocumented"), None);
    assert_eq!(server.jsdoc_builds.get(), 2);
    assert_eq!(server.imported_jsdoc(doc, "undocumented"), None);
    assert_eq!(
      server.jsdoc_builds.get(),
      2,
      "the None must come from cache"
    );

    // Editing the declaration file changes its length stamp: the
    // next hover rebuilds and sees the new comment.
    let dts = root.join("node_modules/libpkg/index.d.ts");
    let edited = std::fs::read_to_string(&dts)
      .expect("fixture readable")
      .replace("Adds two numbers.", "Adds two numbers, edited edition.");
    std::fs::write(&dts, edited).expect("rewrite fixture");
    let third = server.imported_jsdoc(doc, "add").expect("JSDoc resolves");
    assert!(third.contains("edited edition"), "{third}");
    assert_eq!(server.jsdoc_builds.get(), 3, "a changed .d.ts rebuilds");

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn jsdoc_attaches_only_to_the_import_binding_and_its_uses() {
    // Regression: JSDoc attached to any same-named identifier —
    // hovering a struct field, member selector or object key
    // named like a JS import returned that import's `.d.ts` JSDoc
    // plus a fabricated `add: Extern`. Only the import binding
    // itself and name expressions resolving to it may carry the
    // JSDoc; locals never do.
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-jsdoc-binding-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, text: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, text).expect("write fixture");
    };
    write(
      "node_modules/libpkg/package.json",
      "{\"name\":\"libpkg\",\"type\":\"module\",\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}",
    );
    write(
      "node_modules/libpkg/index.d.ts",
      "/** Adds two numbers. */\nexport declare function add(a: number, b: number): number;\n",
    );
    write(
      "node_modules/libpkg/index.js",
      "export function add(a, b) { return a + b }\n",
    );
    let source = "import { add } from 'libpkg'\n\
                  struct S { add: Int }\n\
                  fn paramUser(add: Int) -> Int = add\n\
                  fn letUser() -> Int {\n  \
                    let add = 3\n  \
                    add\n\
                  }\n\
                  export fn f(p: S) -> Int with Js {\n  \
                    let rec = { add: 1 }\n  \
                    p.add + rec.add + add(1, 2)\n\
                  }\n";
    let uri = format!("file://{}/src/m.tg", root.display());

    let mut server = Server::new();
    server.open_document(uri, source.to_owned());
    let doc = server.docs.values().next().expect("open document");
    let at = |needle: &str, delta: usize| source.find(needle).expect("fixture needle") + delta;
    let hover = |offset: usize| server.hover_text(doc, "add", offset);

    // The import binding itself and a call-site use carry the JSDoc.
    for (label, offset) in [
      ("import binding", at("{ add }", 2)),
      ("call site", at("add(1, 2)", 1)),
    ] {
      let got = hover(offset).unwrap_or_else(|| panic!("{label} hover missing"));
      assert!(got.contains("Adds two numbers"), "{label}: {got}");
      assert!(got.contains("add: Extern"), "{label}: {got}");
    }

    // A struct field, an object key and member selectors named
    // `add` are unrelated identifiers: no hover at all, and never
    // the import's JSDoc.
    for (label, offset) in [
      ("struct field", at("{ add: Int }", 2)),
      ("object key", at("{ add: 1 }", 2)),
      ("member selector", at("p.add", 3)),
      ("record member selector", at("rec.add", 5)),
    ] {
      let got = hover(offset);
      assert!(got.is_none(), "{label} must stay clean, got {got:?}");
    }

    // Locals named `add` (parameter and `let`, at declaration and
    // use) show their own type and never the import's JSDoc.
    for (label, offset, expected) in [
      ("parameter declaration", at("paramUser(add", 10), "add: Int"),
      ("parameter use", at("= add\n", 3), "add: Int"),
      ("let declaration", at("let add = 3", 5), "let add: Int"),
      ("let use", at("add\n}", 1), "let add: Int"),
    ] {
      let got = hover(offset).unwrap_or_else(|| panic!("{label} hover missing"));
      assert!(got.contains(expected), "{label}: {got}");
      assert!(!got.contains("Adds two numbers"), "{label}: {got}");
    }

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn jsdoc_skips_closure_param_and_local_fn_shadows_of_an_import() {
    // Regression: `expr.is_some()` proved only that *some* name
    // expression sat at the cursor, not that it resolved to the
    // import. A closure parameter or a block-local `fn` shadowing
    // the import name still carried the import's `.d.ts` JSDoc.
    // JSDoc may attach only when the name expression actually
    // resolves to the import binding (scope-aware lookup).
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-jsdoc-shadow-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, text: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, text).expect("write fixture");
    };
    write(
      "node_modules/libpkg/package.json",
      "{\"name\":\"libpkg\",\"type\":\"module\",\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}",
    );
    write(
      "node_modules/libpkg/index.d.ts",
      "/** Adds two numbers. */\nexport declare function add(a: number, b: number): number;\n",
    );
    write(
      "node_modules/libpkg/index.js",
      "export function add(a, b) { return a + b }\n",
    );
    let source = "import { add } from 'libpkg'\n\
                  export fn f() -> Int {\n  \
                    let g = (add: Int) => add + 1\n  \
                    g(2)\n\
                  }\n\
                  export fn h() -> Int {\n  \
                    fn add(x: Int) -> Int = x + 1\n  \
                    add(2)\n\
                  }\n\
                  export fn genuine() -> Int with Js {\n  \
                    add(1, 2)\n\
                  }\n";
    let uri = format!("file://{}/src/m.tg", root.display());

    let mut server = Server::new();
    server.open_document(uri, source.to_owned());
    let doc = server.docs.values().next().expect("open document");
    let at = |needle: &str, delta: usize| source.find(needle).expect("fixture needle") + delta;
    let hover = |offset: usize| server.hover_text(doc, "add", offset);

    // The closure-parameter shadow shows its own type, never the
    // import's JSDoc.
    let shadowed = hover(at("add + 1", 1)).expect("closure shadow hover");
    assert!(shadowed.contains("add: Int"), "closure shadow: {shadowed}");
    assert!(
      !shadowed.contains("Adds two numbers"),
      "closure shadow: {shadowed}"
    );

    // The block-local `fn add` call likewise stays clean.
    let local = hover(at("add(2)", 1));
    assert!(
      local
        .as_deref()
        .is_none_or(|got| !got.contains("Adds two numbers")),
      "local-fn shadow must stay clean, got {local:?}"
    );

    // A genuine use of the import still carries the JSDoc.
    let genuine = hover(at("add(1, 2)", 1)).expect("genuine import hover");
    assert!(genuine.contains("Adds two numbers"), "genuine: {genuine}");

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn jsdoc_skips_module_let_and_ensures_result_shadows_of_an_import() {
    // Regression: the shadow walk seeded only the body it was
    // searching. A module-level `let add = 3` shadows the imported
    // `add` in every `fn` body (a function body sees all top-level
    // `let`s, wherever the `let` sits), and the synthetic `result`
    // binder shadows an imported `result` inside `#[ensures(...)]`
    // — yet uses in those scopes still carried the import's JSDoc.
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-jsdoc-module-shadow-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str, text: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, text).expect("write fixture");
    };
    write(
      "node_modules/libpkg/package.json",
      "{\"name\":\"libpkg\",\"type\":\"module\",\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}",
    );
    write(
      "node_modules/libpkg/index.d.ts",
      "/** Adds two numbers. */\nexport declare function add(a: number, b: number): number;\n\
       /** The imported result value. */\nexport declare const result: number;\n",
    );
    write(
      "node_modules/libpkg/index.js",
      "export function add(a, b) { return a + b }\nexport const result = 0\n",
    );
    // `user` precedes the module-level `let add` on purpose: a `fn`
    // body sees every top-level `let` regardless of order.
    let source = "import { add, result } from 'libpkg'\n\
                  export fn user() -> Int {\n  \
                    add + 1\n\
                  }\n\
                  let add = 3\n\
                  let doubled = add + add\n\
                  #[ensures(result > 0)]\n\
                  export fn positive(x: Int) -> Int = x + 1\n\
                  export fn genuine() -> Int with Js = result\n";
    let uri = format!("file://{}/src/m.tg", root.display());

    let mut server = Server::new();
    server.open_document(uri, source.to_owned());
    let doc = server.docs.values().next().expect("open document");
    let at = |needle: &str, delta: usize| source.find(needle).expect("fixture needle") + delta;

    // Inside `user`, `add` resolves to the module-level `let`, not
    // the import: its own type shows, never the import's JSDoc.
    let module_let = server.hover_text(doc, "add", at("add + 1", 1));
    assert!(
      module_let
        .as_deref()
        .is_some_and(|got| got.contains("add: Int") && !got.contains("Adds two numbers")),
      "module-let shadow must stay clean, got {module_let:?}"
    );

    // A later top-level statement also sees the earlier `let add`.
    let later_top = server.hover_text(doc, "add", at("let doubled = add", 15));
    assert!(
      later_top
        .as_deref()
        .is_none_or(|got| !got.contains("Adds two numbers")),
      "later top-level use must stay clean, got {later_top:?}"
    );

    // `result` in `#[ensures(...)]` is the synthetic return-value
    // binder, not the imported `result`.
    let ensures = server.hover_text(doc, "result", at("ensures(result", 9));
    assert!(
      ensures
        .as_deref()
        .is_none_or(|got| !got.contains("The imported result value")),
      "ensures result must stay clean, got {ensures:?}"
    );

    // A genuine use of the imported `result` in a body still
    // carries its JSDoc.
    let genuine = server
      .hover_text(doc, "result", at("= result\n", 3))
      .expect("genuine import hover");
    assert!(
      genuine.contains("The imported result value"),
      "genuine: {genuine}"
    );

    let _ = std::fs::remove_dir_all(&root);
  }
}
