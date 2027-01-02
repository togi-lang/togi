//! Diagnostics publishing and quick fixes for `sumu_lsp`.

use std::io::{self, Write};

use super::{
  framing::{notification, write_message},
  position::position_to_offset,
  server::{Document, Server},
  util::{byte_range, position_u32, text_document_uri, uri_parent_path},
};
use crate::json::{Json, object};

/// `(message, file, start, end)` of a related location. Without a file it
/// is in the diagnostic's own document.
type Related = (String, Option<String>, u32, u32);

/// `(start, end, severity, code, message, related)` so sorting/dedup is
/// by value. Every source maps through the shared `togi_db::Diagnostic`
/// (`related` becomes LSP `relatedInformation`, an explicit hint rides
/// in the message).
type Found = (u32, u32, i64, String, String, Vec<Related>);

fn found_tuple(diagnostic: &togi_db::Diagnostic) -> Found {
  let (start, end) = diagnostic.range().map_or((0, 0), |range| {
    (u32::from(range.start()), u32::from(range.end()))
  });
  let message = diagnostic.hint().map_or_else(
    || diagnostic.message().to_owned(),
    |hint| format!("{}\n\n{hint}", diagnostic.message()),
  );
  let related = diagnostic
    .related()
    .iter()
    .map(|location| {
      (
        location.message().to_owned(),
        location.file().map(str::to_owned),
        u32::from(location.range().start()),
        u32::from(location.range().end()),
      )
    })
    .collect();
  (
    start,
    end,
    if diagnostic.is_warning() { 2 } else { 1 },
    diagnostic.code().to_owned(),
    message,
    related,
  )
}

/// The byte offsets an LSP `range` object denotes in `text`.
fn range_offsets(text: &str, range: &Json) -> Option<(usize, usize)> {
  let start = range.get("start")?;
  let end = range.get("end")?;
  Some((
    position_to_offset(
      text,
      position_u32(start, "line")?,
      position_u32(start, "character")?,
    ),
    position_to_offset(
      text,
      position_u32(end, "line")?,
      position_u32(end, "character")?,
    ),
  ))
}

impl Server {
  /// The effective document that a related location of a diagnostic of
  /// `doc` is in: the open overlay when the file is open, else its
  /// indexed workspace snapshot.
  fn related_document<'a>(&'a self, doc: &'a Document, file: Option<&str>) -> Option<&'a Document> {
    match file {
      Some(path) if path != doc.path => self.doc_for_path(path),
      _ => Some(doc),
    }
  }

  fn diagnostic_object(&self, doc: &Document, found: Found) -> Json {
    let (start, end, severity, code, message, related) = found;
    let mut fields = vec![
      ("range", byte_range(&doc.text, start, end)),
      ("severity", Json::Number(severity.into())),
      ("code", Json::String(code)),
      ("message", Json::String(message)),
      ("source", Json::String("togi/sumu".to_owned())),
    ];
    let related: Vec<Json> = related
      .into_iter()
      .filter_map(|(related_message, file, related_start, related_end)| {
        // LSP requires a `Location` with a URI and a range, so an entry
        // whose file has no document has none to send.
        let target = self.related_document(doc, file.as_deref())?;
        Some(object(vec![
          (
            "location",
            object(vec![
              ("uri", Json::String(target.uri.clone())),
              (
                "range",
                byte_range(&target.text, related_start, related_end),
              ),
            ]),
          ),
          ("message", Json::String(related_message)),
        ]))
      })
      .collect();
    if !related.is_empty() {
      fields.push(("relatedInformation", Json::Array(related)));
    }
    object(fields)
  }

  pub fn publish<W: Write>(&self, writer: &mut W, uri: &str) -> io::Result<()> {
    let diagnostics = self
      .docs
      .get(uri)
      .map_or_else(Vec::new, |doc| self.diagnostics(doc));
    write_message(
      writer,
      &notification(
        "textDocument/publishDiagnostics",
        object(vec![
          ("uri", Json::String(uri.to_owned())),
          ("diagnostics", Json::Array(diagnostics)),
        ]),
      ),
    )
  }

  /// Every diagnostic for `doc`: compiler diagnostics (the
  /// whole-compiler gate of `togi_types`), shadow-TypeScript extern
  /// diagnostics when the core gate is clean (ADR-0019 slice B), plus
  /// `sumu_lint` findings, each already in the shared diagnostic type.
  pub(crate) fn collect_diagnostics(&self, doc: &Document) -> Vec<togi_db::Diagnostic> {
    let mut all = Vec::new();
    let mut core_has_error = false;
    for diagnostic in togi_types::module_diagnostics(&self.db, self.package, doc.file) {
      core_has_error |= !diagnostic.is_warning();
      all.push(diagnostic);
    }
    if !core_has_error {
      let root = uri_parent_path(&doc.uri, &doc.path);
      all.extend(togi_dts::check_module_externs(
        &self.db,
        self.package,
        doc.file,
        &root,
      ));
    }
    // Batch entry: the verification receipt behind
    // `sumu/unproven-contract` is computed once for the batch
    // instead of once per file (and per edit).
    for (_, diagnostics) in sumu_lint::lint_files(
      &self.db,
      self.package,
      &[doc.file],
      &sumu_lint::LintConfig::default(),
    ) {
      for diagnostic in diagnostics {
        all.push(diagnostic.into_diagnostic());
      }
    }
    all
  }

  /// The collected diagnostics as LSP diagnostics, in source order.
  pub fn diagnostics(&self, doc: &Document) -> Vec<Json> {
    let mut found: Vec<Found> = self
      .collect_diagnostics(doc)
      .iter()
      .map(found_tuple)
      .collect();
    found.sort();
    found.dedup();
    found
      .into_iter()
      .map(|tuple| self.diagnostic_object(doc, tuple))
      .collect()
  }

  /// Quick fixes: one code action per machine-applicable fix of the
  /// diagnostics the client reports in `context.diagnostics` (matched
  /// by code and byte range, recomputed server-side), falling back to
  /// diagnostics overlapping the request range when no usable context
  /// diagnostics are supplied.
  pub fn code_action(&self, params: &Json) -> Json {
    let Some(uri) = text_document_uri(params) else {
      return Json::Null;
    };
    let Some(doc) = self.docs.get(&uri) else {
      return Json::Null;
    };
    let request_range = params
      .get("range")
      .and_then(|range| range_offsets(&doc.text, range));
    let mut context: Vec<(String, u32, u32)> = Vec::new();
    let context_items: &[Json] = match params
      .get("context")
      .and_then(|context| context.get("diagnostics"))
    {
      Some(Json::Array(items)) => items,
      _ => &[],
    };
    {
      for item in context_items {
        let (Some(code), Some(range)) =
          (item.get("code").and_then(Json::as_str), item.get("range"))
        else {
          continue;
        };
        if let Some((start, end)) = range_offsets(&doc.text, range) {
          context.push((
            code.to_owned(),
            u32::try_from(start).unwrap_or(u32::MAX),
            u32::try_from(end).unwrap_or(u32::MAX),
          ));
        }
      }
    }
    let mut actions = Vec::new();
    for diagnostic in self.collect_diagnostics(doc) {
      if diagnostic.fixes().is_empty() {
        continue;
      }
      let found = found_tuple(&diagnostic);
      let (start, end) = (found.0, found.1);
      let in_context =
        context.is_empty() || context.contains(&(diagnostic.code().to_owned(), start, end));
      let overlaps = request_range.is_none_or(|(range_start, range_end)| {
        usize::try_from(start).is_ok_and(|start| {
          start <= range_end && usize::try_from(end).is_ok_and(|end| range_start <= end)
        })
      });
      if !in_context || !overlaps {
        continue;
      }
      let published = self.diagnostic_object(doc, found);
      for fix in diagnostic.fixes() {
        let changes: Vec<Json> = fix
          .edits
          .iter()
          .map(|edit| {
            object(vec![
              (
                "range",
                byte_range(
                  &doc.text,
                  u32::from(edit.range.start()),
                  u32::from(edit.range.end()),
                ),
              ),
              ("newText", Json::String(edit.replacement.clone())),
            ])
          })
          .collect();
        actions.push(object(vec![
          ("title", Json::String(fix.message.clone())),
          ("kind", Json::String("quickfix".to_owned())),
          ("diagnostics", Json::Array(vec![published.clone()])),
          (
            "edit",
            object(vec![(
              "changes",
              object(vec![(&doc.uri, Json::Array(changes))]),
            )]),
          ),
        ]));
      }
    }
    Json::Array(actions)
  }
}

#[cfg(test)]
mod tests {
  use lsp_server::{Message, Notification};

  use super::{Server, found_tuple};
  use crate::{
    json::Json,
    util::uri_to_path,
    workspace::{path_to_uri, tests::fixture},
  };

  #[test]
  fn cross_file_related_location_follows_the_indexed_snapshot_and_the_overlay() {
    let root = fixture("related");
    let text = "// line 0\n  console.log(x)\n";
    std::fs::write(root.join("main.tg"), "fn main() {}\n").expect("write main");
    std::fs::write(root.join("format.tg"), text).expect("write target");
    let main_uri = path_to_uri(&root.join("main.tg"));
    let target_uri = path_to_uri(&root.join("format.tg"));
    let mut server = Server::new();
    server.set_workspace_roots(vec![root.clone()]);
    server.open_document(main_uri.clone(), "fn main() {}\n".to_owned());

    let diagnostic = togi_db::Diagnostic::new(
      "togi/missing-effects",
      "performs Js",
      togi_syntax::TextRange::new(0.into(), 2.into()),
    )
    .with_related_location(togi_db::RelatedLocation::with_file(
      "origin here",
      uri_to_path(&target_uri),
      togi_syntax::TextRange::new(12.into(), 26.into()),
    ));
    let location = |server: &Server| {
      let doc = server.docs.get(&main_uri).expect("main doc open");
      server.diagnostic_object(doc, found_tuple(&diagnostic))["relatedInformation"][0]["location"]
        .clone()
    };
    let at = |uri: &str, line: u32, start: u32| -> Json {
      serde_json::json!({
        "uri": uri,
        "range": {
          "start": {"line": line, "character": start},
          "end": {"line": line, "character": start + 14},
        },
      })
    };
    assert!(!server.docs.contains_key(&target_uri));
    assert_eq!(location(&server), at(&target_uri, 1, 2));

    // The client spells the URI differently and has shifted the lines, so
    // the same byte offsets fall on another line and column.
    let overlay_uri = target_uri.replace("format.tg", "%66ormat.tg");
    server.open_document(overlay_uri.clone(), format!("\n\n{text}"));
    assert_eq!(location(&server), at(&overlay_uri, 3, 0));

    let close = Notification::new(
      "textDocument/didClose".to_owned(),
      serde_json::json!({"textDocument": {"uri": overlay_uri}}),
    );
    server
      .handle(Message::Notification(close), &mut Vec::new())
      .expect("close the overlay");
    assert_eq!(location(&server), at(&target_uri, 1, 2));

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn cross_file_related_location_resolves_to_open_target_document() {
    let mut server = Server::new();
    let main_uri = "file:///tmp/sumu-lsp-unit/main.tg";
    let other_uri = "file:///tmp/sumu-lsp-unit/format.tg";
    server.open_document(
      other_uri.to_owned(),
      "// line 0\n// line 1\n// line 2\n  console.log(x)\n".to_owned(),
    );
    server.open_document(
      main_uri.to_owned(),
      "export fn price() -> () = formatMoney()\n".to_owned(),
    );
    let doc = server.docs.get(main_uri).expect("main doc open");
    let range = |start: u32, end: u32| {
      togi_syntax::TextRange::new(
        togi_syntax::TextSize::from(start),
        togi_syntax::TextSize::from(end),
      )
    };
    let diagnostic = togi_db::Diagnostic::new("togi/missing-effects", "performs Js", range(10, 15))
      .with_related_location(togi_db::RelatedLocation::with_file(
        "origin here",
        "tmp/sumu-lsp-unit/format.tg",
        range(32, 46),
      ))
      .with_related_location(togi_db::RelatedLocation::with_file(
        "unopened",
        "tmp/sumu-lsp-unit/missing.tg",
        range(0, 1),
      ));
    let rendered = server.diagnostic_object(doc, found_tuple(&diagnostic));
    let json = serde_json::to_string(&rendered).expect("serialize lsp diagnostic");
    assert!(
      json.contains(
        "\"relatedInformation\":[{\"location\":{\"uri\":\"file:///tmp/sumu-lsp-unit/format.tg\",\
         \"range\":{\"start\":{\"line\":3,\"character\":2},\"end\":{\"line\":3,\"character\":16}}},\
         \"message\":\"origin here\"}]"
      ),
      "{json}"
    );
  }
}
