use std::collections::BTreeSet;

use togi_hir::Item;
use togi_syntax::TextRange;

use super::{CanonicalSymbol, local_scope::LocalOutcome};
use crate::{
  json::{Json, object},
  position::identifier_at,
  server::{Document, Server},
  util::{SymbolLocation, item_name, lsp_range, word_at_offset},
};

impl Server {
  pub fn definition(&self, params: &Json) -> Json {
    let Some((doc, offset)) = self.cursor_doc(params) else {
      return Json::Null;
    };
    let Some((word, _, _)) = identifier_at(&doc.text, offset) else {
      return Json::Null;
    };
    // A method member (`b.describe()`, `Bag::describe(b)`) or field
    // access lands on the method/field declaration, in the defining
    // module when the receiver type is imported.
    if self.local_at(doc, &word, offset).is_none()
      && let Some(target) = self.member_target(doc, &word, offset)
      && let Some(range) = target.range
    {
      return object(vec![
        ("uri", Json::String(target.uri.clone())),
        ("range", lsp_range(&target.text, range)),
      ]);
    }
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
    // A method member resolves through its receiver type: its
    // references are the declaration plus every member/path use
    // resolving to that same method, never a same-named field or
    // unrelated method.
    if let Some(target) = self.member_target(doc, word, offset)
      && target.is_method
      && let Some(def_range) = target.range
    {
      let word = word.to_owned();
      let mut locations: Vec<SymbolLocation> = Vec::new();
      let mut seen: BTreeSet<(String, u32, u32)> = BTreeSet::new();
      let mut push = |locations: &mut Vec<SymbolLocation>, other: &Document, range: TextRange| {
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
      if include_declaration
        && let Some(def_doc) = self
          .effective_documents()
          .into_iter()
          .find(|other| other.uri == target.uri)
      {
        push(&mut locations, def_doc, def_range);
      }
      for other in self.effective_documents() {
        for (text, range) in self.identifier_tokens(other) {
          if text != word {
            continue;
          }
          let is_def = other.uri == target.uri && range == def_range;
          let resolves = self
            .member_target(other, &word, u32::from(range.start()) as usize)
            .is_some_and(|found| {
              found.is_method && found.uri == target.uri && found.range == Some(def_range)
            });
          if resolves && (!is_def || include_declaration) {
            push(&mut locations, other, range);
          }
        }
      }
      locations.sort_by(|a, b| {
        a.uri
          .cmp(&b.uri)
          .then_with(|| a.range.start().cmp(&b.range.start()))
      });
      if locations.is_empty() {
        return Json::Null;
      }
      return Json::Array(
        locations
          .iter()
          .map(|location| {
            object(vec![
              ("uri", Json::String(location.uri.clone())),
              ("range", lsp_range(&location.text, location.range)),
            ])
          })
          .collect(),
      );
    }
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
    if let Some(target) = self.member_target(doc, word, offset) {
      return (target.uri == doc.uri).then_some(target.range).flatten();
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
              let canon = match forward.source.as_deref() {
                Some(source) => togi_hir::resolve_togi_specifier(&doc.path, source)
                  .and_then(|target| self.chase_export(&target, &spec.name, 0)),
                None if self.top_level_item_named(doc, &spec.name).is_some() =>
                  Some(CanonicalSymbol {
                    path: doc.path.clone(),
                    name: spec.name.clone(),
                  }),
                None => with.tree.items.iter().find_map(|other| {
                  let Item::Import(other_import) = other else {
                    return None;
                  };
                  other_import
                    .bindings
                    .iter()
                    .find(|binding| binding.local == spec.name)
                    .and_then(|binding| self.import_canonical(doc, other_import, binding))
                }),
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
}
