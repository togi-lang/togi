//! Rename for `sumu_lsp`.

use std::collections::BTreeMap;

use togi_syntax::TextRange;

use super::{
  server::{Document, Server},
  util::{collect_identifier_tokens, is_valid_new_name, lsp_range, word_at_offset},
};
use crate::json::{Json, object};

impl Server {
  /// `textDocument/rename`: a `WorkspaceEdit` replacing every
  /// occurrence of the symbol under the cursor (comments and strings
  /// untouched). A top-level togi symbol renames across files: its
  /// definition, re-export specifiers, and every importer's
  /// imported-name token — but an aliased importer's local alias
  /// and uses keep their name (`import {foo as bar}` renamed at
  /// `foo` becomes `import {<new> as bar}`). Renaming at the local
  /// alias or an unshadowed use of it renames only that alias and
  /// its local uses in the file. Shadowed same-named locals are
  /// never rewritten.
  ///
  /// # Errors
  ///
  /// Returns an error message when `newName` is missing or is not a
  /// valid non-keyword togi identifier.
  pub fn rename(&self, params: &Json) -> Result<Json, String> {
    let new_name = params
      .get("newName")
      .and_then(Json::as_str)
      .ok_or_else(|| "missing `newName`".to_owned())?;
    if !is_valid_new_name(new_name) {
      return Err(format!(
        "invalid new name `{new_name}`: not a valid non-keyword identifier"
      ));
    }
    let Some((doc, offset)) = self.cursor_doc(params) else {
      return Ok(Json::Null);
    };
    let tokens = self.identifier_tokens(doc);
    let Some(word) = word_at_offset(&tokens, offset) else {
      return Ok(Json::Null);
    };
    // A local binding renames scope-aware; when the scope data
    // cannot resolve it confidently (or the new name would be
    // captured), refuse with no edits instead of guessing by text.
    let locations = match self.scoped_symbol_locations(doc, word, offset, true, Some(new_name)) {
      Ok(Some(locations)) => locations,
      // Import bindings and canonical symbols rename through
      // `rename_locations`, which keeps an aliased importer's
      // local name untouched by a canonical rename (and vice
      // versa) and skips shadowed same-named locals.
      Ok(None) => match self.rename_locations(doc, word, offset, new_name) {
        Ok(Some(locations)) => locations,
        Ok(None) => self.symbol_locations(doc, word, offset, true),
        Err(reason) => {
          eprintln!("[sumu-lsp] rename refused for `{word}`: {reason}");
          return Ok(object(vec![("changes", object(Vec::new()))]));
        },
      },
      Err(reason) => {
        eprintln!("[sumu-lsp] rename refused for `{word}`: {reason}");
        return Ok(object(vec![("changes", object(Vec::new()))]));
      },
    };
    let mut changes: BTreeMap<String, Vec<Json>> = BTreeMap::new();
    for location in &locations {
      changes
        .entry(location.uri.clone())
        .or_default()
        .push(object(vec![
          ("range", lsp_range(&location.text, location.range)),
          ("newText", Json::String(new_name.to_owned())),
        ]));
    }
    let changes: Vec<(&str, Json)> = changes
      .iter()
      .map(|(uri, edits)| (uri.as_str(), Json::Array(edits.clone())))
      .collect();
    Ok(object(vec![("changes", object(changes))]))
  }

  /// All `IDENT`/`JSX_IDENT` tokens of the document's CST, in source
  /// order, with their trimmed text and range.
  pub fn identifier_tokens(&self, doc: &Document) -> Vec<(String, TextRange)> {
    let parsed = togi_db::parse(&self.db, doc.file);
    let mut tokens = Vec::new();
    collect_identifier_tokens(&parsed.syntax(), &mut tokens);
    tokens
  }
}
