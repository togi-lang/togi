//! End-to-end LSP protocol tests: the server is driven over
//! in-memory framed streams through
//! `initialize -> didOpen -> publishDiagnostics (type error + lint
//! warning) -> didChange -> formatting -> hover -> definition ->
//! documentSymbol -> didClose -> shutdown -> exit`.

use std::io::Cursor;

const URI: &str = "file:///tmp/sumu-lsp-test/main.tg";

const BROKEN: &str = "struct Point { x: Int, y: Int }\n\
enum Shape { Circle(Int), Empty }\n\
type User = { name: String }\n\
effect Logger { fn log(message: String) }\n\
fn bad_name(x: Int) -> String = x\n\
fn   doubleValue( x:Int )->Int=x*2\n\
fn useIt() {\n  let total = doubleValue(2)\n  total\n}\n";

const FIXED: &str = "struct Point { x: Int, y: Int }\n\
enum Shape { Circle(Int), Empty }\n\
type User = { name: String }\n\
effect Logger { fn log(message: String) }\n\
fn badName(x: Int) -> Int = x\n\
fn   doubleValue( x:Int )->Int=x*2\n\
fn useIt() {\n  let total = doubleValue(2)\n  total\n}\n";

fn json_escape(text: &str) -> String {
  let mut out = String::with_capacity(text.len());
  for ch in text.chars() {
    match ch {
      '"' => out.push_str("\\\""),
      '\\' => out.push_str("\\\\"),
      '\n' => out.push_str("\\n"),
      '\r' => out.push_str("\\r"),
      '\t' => out.push_str("\\t"),
      ch => out.push(ch),
    }
  }
  out
}

fn frame(body: &str) -> String {
  format!("Content-Length: {}\r\n\r\n{body}", body.len())
}

fn request(id: u32, method: &str, params: &str) -> String {
  frame(&format!(
    "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"{method}\",\"params\":{params}}}"
  ))
}

fn notification(method: &str, params: &str) -> String {
  frame(&format!(
    "{{\"jsonrpc\":\"2.0\",\"method\":\"{method}\",\"params\":{params}}}"
  ))
}

/// Splits framed server output into message bodies.
fn frames(output: &[u8]) -> Vec<String> {
  let text = String::from_utf8_lossy(output).into_owned();
  let mut bodies = Vec::new();
  let mut rest = text.as_str();
  while let Some(header_end) = rest.find("\r\n\r\n") {
    let header = &rest[.. header_end];
    let length: usize = header
      .lines()
      .find_map(|line| {
        line
          .strip_prefix("Content-Length:")
          .and_then(|value| value.trim().parse().ok())
      })
      .expect("every frame carries Content-Length");
    let body = &rest[header_end + 4 ..];
    assert!(body.len() >= length, "truncated frame body");
    bodies.push(body[.. length].to_owned());
    rest = &body[length ..];
  }
  bodies
}

fn by_id(messages: &[String], id: u32) -> &str {
  let needle = format!("\"id\":{id}");
  messages
    .iter()
    .find(|body| body.contains(&needle))
    .map_or_else(
      || panic!("no response with {needle} in {messages:?}"),
      String::as_str,
    )
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one scripted session, asserted step by step"
)]
fn full_lsp_session_over_in_memory_streams() {
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification("initialized", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(BROKEN)
    ),
  ));
  input.push_str(&notification(
    "textDocument/didChange",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"version\":2}},\"contentChanges\":[{{\"text\":\"{}\"}}]}}",
      json_escape(FIXED)
    ),
  ));
  input.push_str(&request(
    2,
    "textDocument/formatting",
    &format!("{{\"textDocument\":{text_document},\"options\":{{}}}}"),
  ));
  // Hover on the `total` use (line 8, inside the word).
  input.push_str(&request(
    3,
    "textDocument/hover",
    &format!("{{\"textDocument\":{text_document},\"position\":{{\"line\":8,\"character\":3}}}}"),
  ));
  // Hover on the `doubleValue` call (line 7).
  input.push_str(&request(
    4,
    "textDocument/hover",
    &format!("{{\"textDocument\":{text_document},\"position\":{{\"line\":7,\"character\":16}}}}"),
  ));
  // Definition on the `total` use (line 8).
  input.push_str(&request(
    5,
    "textDocument/definition",
    &format!("{{\"textDocument\":{text_document},\"position\":{{\"line\":8,\"character\":3}}}}"),
  ));
  // Definition on the `doubleValue` call (line 7).
  input.push_str(&request(
    6,
    "textDocument/definition",
    &format!("{{\"textDocument\":{text_document},\"position\":{{\"line\":7,\"character\":16}}}}"),
  ));
  input.push_str(&request(
    7,
    "textDocument/documentSymbol",
    &format!("{{\"textDocument\":{text_document}}}"),
  ));
  input.push_str(&notification(
    "textDocument/didClose",
    &format!("{{\"textDocument\":{text_document}}}"),
  ));
  input.push_str(&request(8, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let mut output: Vec<u8> = Vec::new();
  let exit_code = sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output)
    .expect("serve the scripted session");
  assert_eq!(exit_code, 0, "shutdown then exit must exit 0");

  let messages = frames(&output);

  // initialize: the v2 (incremental) sync capability.
  let initialize = by_id(&messages, 1);
  assert!(
    initialize.contains("\"textDocumentSync\":2"),
    "{initialize}"
  );
  assert!(
    initialize.contains("\"documentFormattingProvider\":true"),
    "{initialize}"
  );
  assert!(
    initialize.contains("\"hoverProvider\":true"),
    "{initialize}"
  );
  assert!(
    initialize.contains("\"definitionProvider\":true"),
    "{initialize}"
  );
  assert!(
    initialize.contains("\"documentSymbolProvider\":true"),
    "{initialize}"
  );

  // didOpen diagnostics: the type error and the lint warning, both
  // with precise ranges (badName is on line 4 starting at column 3).
  let publishes: Vec<&String> = messages
    .iter()
    .filter(|body| body.contains("textDocument/publishDiagnostics"))
    .collect();
  assert!(
    publishes.len() >= 3,
    "open, change and close publishes: {publishes:?}"
  );
  let opened = publishes[0].as_str();
  assert!(
    opened.contains("\"code\":\"togi/type-mismatch\""),
    "{opened}"
  );
  assert!(opened.contains("\"code\":\"sumu/naming\""), "{opened}");
  assert!(opened.contains("\"severity\":1"), "{opened}");
  assert!(opened.contains("\"severity\":2"), "{opened}");
  assert!(
    opened.contains("\"start\":{\"line\":4,\"character\":3}"),
    "{opened}"
  );
  // didChange fixed both problems: the next publish is clean.
  let changed = publishes[1].as_str();
  assert!(!changed.contains("togi/type-mismatch"), "{changed}");
  assert!(!changed.contains("sumu/naming"), "{changed}");
  // didClose clears the diagnostics.
  let closed = publishes[2].as_str();
  assert!(closed.contains("\"diagnostics\":[]"), "{closed}");

  // formatting: one full-document edit with the canonical line.
  let formatting = by_id(&messages, 2);
  assert!(
    formatting.contains("\"start\":{\"line\":0,\"character\":0}"),
    "{formatting}"
  );
  assert!(
    formatting.contains("fn doubleValue(x: Int) -> Int = x * 2"),
    "{formatting}"
  );

  // hover: the binding type, then the function signature, both as
  // togi markdown code blocks.
  let hover_local = by_id(&messages, 3);
  assert!(
    hover_local.contains("```togi\\nlet total: Int\\n```"),
    "{hover_local}"
  );
  let hover_fn = by_id(&messages, 4);
  assert!(
    hover_fn.contains("fn doubleValue(x: Int) -> Int"),
    "{hover_fn}"
  );

  // definition: locals point at the `let` name token (line 7,
  // columns 6..11); functions point at their declaration on line 5.
  let definition_local = by_id(&messages, 5);
  assert!(
    definition_local
      .contains("\"start\":{\"line\":7,\"character\":6},\"end\":{\"line\":7,\"character\":11}"),
    "{definition_local}"
  );
  assert!(
    definition_local.contains(&format!("\"uri\":\"{URI}\"")),
    "{definition_local}"
  );
  let definition_fn = by_id(&messages, 6);
  assert!(definition_fn.contains("\"line\":5"), "{definition_fn}");

  // documentSymbol: every top-level kind, with ranges.
  let symbols = by_id(&messages, 7);
  for (name, kind) in [
    ("Point", 23),
    ("Shape", 10),
    ("User", 11),
    ("Logger", 5),
    ("badName", 12),
    ("doubleValue", 12),
    ("useIt", 12),
  ] {
    assert!(
      symbols.contains(&format!("\"name\":\"{name}\",\"kind\":{kind}")),
      "{symbols}"
    );
  }
  assert!(
    symbols.contains("\"start\":{\"line\":0,\"character\":0}"),
    "{symbols}"
  );

  // shutdown answered with null; exit then ends the loop (the
  // serve() return value asserted above).
  let shutdown = by_id(&messages, 8);
  assert!(shutdown.contains("\"result\":null"), "{shutdown}");
}

#[test]
fn completion_advertised_and_returns_real_items() {
  // Line 5 is after `point.` (struct fields + common methods), line 6
  // after `Shape::` (enum variants + associated helpers), line 7 at
  // the end of `total` (prefix-filtered locals/top-level items).
  let source = "struct Point { x: Int, y: Int }\n\
                enum Shape { Circle(Int), Empty }\n\
                fn doubleValue(x: Int) -> Int = x * 2\n\
                fn useIt(point: Point) {\n  \
                  let total = doubleValue(2)\n  \
                  point.\n  \
                  Shape::\n  \
                  total\n\
                }\n";
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(source)
    ),
  ));
  for (id, line, character) in [(2_u32, 5_u32, 8_u32), (3, 6, 9), (4, 7, 7)] {
    input.push_str(&request(
      id,
      "textDocument/completion",
      &format!(
        "{{\"textDocument\":{text_document},\"position\":{{\"line\":{line},\"character\":{character}}}}}"
      ),
    ));
  }
  input.push_str(&request(5, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let mut output: Vec<u8> = Vec::new();
  let code = sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output)
    .expect("serve completion session");
  assert_eq!(code, 0);
  let messages = frames(&output);

  let initialize = by_id(&messages, 1);
  assert!(
    initialize.contains("\"completionProvider\""),
    "{initialize}"
  );
  assert!(initialize.contains("\"triggerCharacters\""), "{initialize}");
  assert!(initialize.contains("\".\""), "{initialize}");
  assert!(initialize.contains("\":\""), "{initialize}");

  // After `point.`: Point fields only — the blanket collection /
  // Option methods do not apply to a struct receiver (G12).
  let member = by_id(&messages, 2);
  assert!(member.contains("\"label\":\"x\""), "{member}");
  assert!(member.contains("\"label\":\"y\""), "{member}");
  for absent in ["map", "isSome", "unwrapOr", "push", "keys", "toString"] {
    assert!(
      !member.contains(&format!("\"label\":\"{absent}\"")),
      "blanket {absent} must not complete on Point: {member}"
    );
  }

  // After `Shape::`: enum variants; `Shape` derives no helpers, so
  // the derived-associated names stay out (G12).
  let associated = by_id(&messages, 3);
  assert!(associated.contains("\"label\":\"Circle\""), "{associated}");
  assert!(associated.contains("\"label\":\"Empty\""), "{associated}");
  for absent in ["decode", "inspect", "encode", "new"] {
    assert!(
      !associated.contains(&format!("\"label\":\"{absent}\"")),
      "helper {absent} must not complete on non-deriving Shape: {associated}"
    );
  }

  // At `total`: the filtered result keeps the local (and drops the
  // unrelated top-level items and keywords).
  let general = by_id(&messages, 4);
  assert!(general.contains("\"label\":\"total\""), "{general}");
  assert!(!general.contains("\"label\":\"doubleValue\""), "{general}");
  assert!(!general.contains("\"label\":\"fn\""), "{general}");
}

#[test]
fn completion_at_empty_prefix_includes_locals_keywords_and_items() {
  // Cursor at the end of an empty line inside `useIt` (line 5):
  // locals (`total`, `point`), top-level items and keywords appear.
  let source = "struct Point { x: Int, y: Int }\n\
                fn doubleValue(x: Int) -> Int = x * 2\n\
                fn useIt(point: Point) {\n  \
                  let total = doubleValue(2)\n  \
                  \n\
                  total\n\
                }\n";
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"text\":\"{}\"}}}}",
      json_escape(source)
    ),
  ));
  input.push_str(&request(
    2,
    "textDocument/completion",
    &format!("{{\"textDocument\":{text_document},\"position\":{{\"line\":4,\"character\":2}}}}"),
  ));
  input.push_str(&request(3, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let mut output: Vec<u8> = Vec::new();
  let code =
    sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output).expect("serve completion");
  assert_eq!(code, 0);
  let messages = frames(&output);
  let general = by_id(&messages, 2);
  for label in [
    "total",
    "point",
    "doubleValue",
    "Point",
    "fn",
    "let",
    "match",
  ] {
    assert!(
      general.contains(&format!("\"label\":\"{label}\"")),
      "missing {label}: {general}"
    );
  }
}

#[test]
fn extern_type_errors_publish_as_diagnostics() {
  // ADR-0019 slice B: a clean core check still surfaces shadow
  // TypeScript errors on JS built-ins, at the togi argument range
  // (`'bad'` starts at column 31 of line 0).
  let source = "fn best() -> Number = Math.max('bad')\n";
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(source)
    ),
  ));
  input.push_str(&request(2, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));
  let _ = text_document;

  let mut output: Vec<u8> = Vec::new();
  let code =
    sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output).expect("serve extern session");
  assert_eq!(code, 0);
  let messages = frames(&output);
  let published = messages
    .iter()
    .find(|body| body.contains("textDocument/publishDiagnostics"))
    .expect("didOpen must publish diagnostics");
  assert!(
    published.contains("\"code\":\"togi/extern-type-error\""),
    "{published}"
  );
  assert!(published.contains("TS2345"), "{published}");
  assert!(
    published.contains("\"start\":{\"line\":0,\"character\":31}"),
    "'bad' range: {published}"
  );
}

#[test]
fn exit_without_shutdown_exits_one_and_eof_is_clean() {
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification("exit", "null"));
  let mut output: Vec<u8> = Vec::new();
  let code =
    sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output).expect("serve until exit");
  assert_eq!(code, 1);
  assert_eq!(frames(&output).len(), 1);

  // EOF without exit also terminates, with the shutdown-based code.
  let mut output: Vec<u8> = Vec::new();
  let code = sumu_lsp::serve(Cursor::new(Vec::new()), &mut output).expect("serve empty");
  assert_eq!(code, 1);
  assert_eq!(output.len(), 0);
}

#[test]
fn hover_and_definition_on_parameters_resolve_to_the_parameter() {
  // `x` is used in the body on line 0 at column 24; its definition is
  // the parameter name at column 6 (`fn id(x: Int)...`).
  let source = "fn id(x: Int) -> Int = x\n";
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"text\":\"{}\"}}}}",
      json_escape(source)
    ),
  ));
  input.push_str(&request(
    2,
    "textDocument/hover",
    &format!("{{\"textDocument\":{text_document},\"position\":{{\"line\":0,\"character\":24}}}}"),
  ));
  input.push_str(&request(
    3,
    "textDocument/definition",
    &format!("{{\"textDocument\":{text_document},\"position\":{{\"line\":0,\"character\":24}}}}"),
  ));
  input.push_str(&request(4, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let mut output: Vec<u8> = Vec::new();
  let code =
    sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output).expect("serve parameter session");
  assert_eq!(code, 0);
  let messages = frames(&output);
  let hover = by_id(&messages, 2);
  assert!(hover.contains("x: Int"), "{hover}");
  let definition = by_id(&messages, 3);
  assert!(
    definition
      .contains("\"start\":{\"line\":0,\"character\":6},\"end\":{\"line\":0,\"character\":7}"),
    "{definition}"
  );
}

#[test]
fn references_and_rename_skip_comments_and_strings() {
  // `total` appears in a comment (line 0) and a string (line 3) as
  // well as three real identifier tokens (lines 2 and 4).
  let source = "// total in a comment\n\
                fn useIt() {\n  \
                  let total = 1\n  \
                  let label = 'total in a string'\n  \
                  total + total\n\
                }\n";
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let position = "{\"line\":4,\"character\":3}";
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"text\":\"{}\"}}}}",
      json_escape(source)
    ),
  ));
  input.push_str(&request(
    2,
    "textDocument/references",
    &format!(
      "{{\"textDocument\":{text_document},\"position\":{position},\"context\":{{\"includeDeclaration\":true}}}}"
    ),
  ));
  input.push_str(&request(
    3,
    "textDocument/rename",
    &format!("{{\"textDocument\":{text_document},\"position\":{position},\"newName\":\"sum\"}}"),
  ));
  // Invalid new names: a keyword, then not an identifier at all.
  input.push_str(&request(
    4,
    "textDocument/rename",
    &format!("{{\"textDocument\":{text_document},\"position\":{position},\"newName\":\"fn\"}}"),
  ));
  input.push_str(&request(
    5,
    "textDocument/rename",
    &format!(
      "{{\"textDocument\":{text_document},\"position\":{position},\"newName\":\"bad-name\"}}"
    ),
  ));
  input.push_str(&request(6, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let mut output: Vec<u8> = Vec::new();
  let code = sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output)
    .expect("serve references/rename session");
  assert_eq!(code, 0);
  let messages = frames(&output);

  let initialize = by_id(&messages, 1);
  assert!(
    initialize.contains("\"referencesProvider\":true"),
    "{initialize}"
  );
  assert!(
    initialize.contains("\"renameProvider\":true"),
    "{initialize}"
  );

  // References: exactly the three identifier tokens, never the
  // comment on line 0 or the string on line 3.
  let references = by_id(&messages, 2);
  assert!(
    references.contains("\"start\":{\"line\":2,\"character\":6}"),
    "{references}"
  );
  assert!(
    references.contains("\"start\":{\"line\":4,\"character\":2}"),
    "{references}"
  );
  assert!(
    references.contains("\"start\":{\"line\":4,\"character\":10}"),
    "{references}"
  );
  assert!(!references.contains("\"line\":0"), "{references}");
  assert!(!references.contains("\"line\":3"), "{references}");
  assert_eq!(
    references.matches(&format!("\"uri\":\"{URI}\"")).count(),
    3,
    "{references}"
  );

  // Rename: a WorkspaceEdit over the same three tokens only.
  let rename = by_id(&messages, 3);
  assert!(
    rename.contains(&format!("\"changes\":{{\"{URI}\":[")),
    "{rename}"
  );
  assert_eq!(rename.matches("\"newText\":\"sum\"").count(), 3, "{rename}");
  assert!(!rename.contains("\"line\":0"), "{rename}");
  assert!(!rename.contains("\"line\":3"), "{rename}");

  // Invalid names are LSP errors, not edits.
  for id in [4, 5] {
    let invalid = by_id(&messages, id);
    assert!(invalid.contains("\"error\""), "{invalid}");
    assert!(invalid.contains("invalid new name"), "{invalid}");
  }
}

#[test]
fn local_rename_and_references_are_scope_aware() {
  // Regression: a local rename edited every same-name identifier
  // in the file. Here the `x` in the `if` branch shadows the outer
  // `x`; renaming either one must touch only its own scope, and
  // renaming a local to a name an enclosing sibling binding would
  // capture must refuse with no edits.
  let source = "fn outer(c: Bool) -> Int {\n\
                \x20 let x = 1\n\
                \x20 let a = if c {\n\
                \x20   let x = 2\n\
                \x20   x\n\
                \x20 } else {\n\
                \x20   x\n\
                \x20 }\n\
                \x20 x + a\n\
                }\n\
                fn colliding() -> Int {\n\
                \x20 let x = 1\n\
                \x20 let y = 2\n\
                \x20 x + y\n\
                }\n";
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"text\":\"{}\"}}}}",
      json_escape(source)
    ),
  ));
  // Rename the inner (branch) `x` declaration.
  input.push_str(&request(
    2,
    "textDocument/rename",
    &format!(
      "{{\"textDocument\":{text_document},\"position\":{{\"line\":3,\"character\":8}},\"newName\":\"inner\"}}"
    ),
  ));
  // Rename the outer `x` declaration.
  input.push_str(&request(
    3,
    "textDocument/rename",
    &format!(
      "{{\"textDocument\":{text_document},\"position\":{{\"line\":1,\"character\":6}},\"newName\":\"outer\"}}"
    ),
  ));
  // References of the inner `x` use.
  input.push_str(&request(
    4,
    "textDocument/references",
    &format!(
      "{{\"textDocument\":{text_document},\"position\":{{\"line\":4,\"character\":4}},\"context\":{{\"includeDeclaration\":true}}}}"
    ),
  ));
  // Renaming `x` to `y` where a sibling `let y` is in scope: refuse.
  input.push_str(&request(
    5,
    "textDocument/rename",
    &format!(
      "{{\"textDocument\":{text_document},\"position\":{{\"line\":11,\"character\":6}},\"newName\":\"y\"}}"
    ),
  ));
  input.push_str(&request(6, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let mut output: Vec<u8> = Vec::new();
  let code = sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output)
    .expect("serve scope-aware rename session");
  assert_eq!(code, 0);
  let messages = frames(&output);

  // Inner rename: exactly the branch declaration and use.
  let inner = by_id(&messages, 2);
  assert_eq!(inner.matches("\"newText\":\"inner\"").count(), 2, "{inner}");
  assert!(inner.contains("\"line\":3"), "{inner}");
  assert!(inner.contains("\"line\":4"), "{inner}");
  assert!(!inner.contains("\"line\":1"), "{inner}");
  assert!(!inner.contains("\"line\":6"), "{inner}");
  assert!(!inner.contains("\"line\":8"), "{inner}");

  // Outer rename: declaration, `else` use and final use only.
  let outer = by_id(&messages, 3);
  assert_eq!(outer.matches("\"newText\":\"outer\"").count(), 3, "{outer}");
  assert!(outer.contains("\"line\":1"), "{outer}");
  assert!(outer.contains("\"line\":6"), "{outer}");
  assert!(outer.contains("\"line\":8"), "{outer}");
  assert!(!outer.contains("\"line\":3"), "{outer}");
  assert!(!outer.contains("\"line\":4"), "{outer}");

  // Inner references: declaration and use only.
  let references = by_id(&messages, 4);
  assert_eq!(
    references.matches(&format!("\"uri\":\"{URI}\"")).count(),
    2,
    "{references}"
  );
  assert!(references.contains("\"line\":3"), "{references}");
  assert!(references.contains("\"line\":4"), "{references}");
  assert!(!references.contains("\"line\":6"), "{references}");

  // Collision: no edits at all.
  let refused = by_id(&messages, 5);
  assert!(!refused.contains("newText"), "{refused}");
  assert!(refused.contains("\"changes\":{}"), "{refused}");
}

#[test]
fn related_locations_publish_as_related_information() {
  // A duplicate item's first definition rides along as LSP
  // relatedInformation on the duplicate-item diagnostic.
  let source = "fn a() = 1\nfn a() = 2\n";
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(source)
    ),
  ));
  input.push_str(&request(2, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let mut output: Vec<u8> = Vec::new();
  let code =
    sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output).expect("serve related session");
  assert_eq!(code, 0);
  let messages = frames(&output);
  let published = messages
    .iter()
    .find(|body| body.contains("textDocument/publishDiagnostics"))
    .expect("didOpen must publish diagnostics");
  assert!(
    published.contains("\"code\":\"togi/duplicate-item\""),
    "{published}"
  );
  assert!(
    published.contains(
      "\"relatedInformation\":[{\"location\":{\"uri\":\"file:///tmp/sumu-lsp-test/main.tg\",\
       \"range\":{\"start\":{\"line\":0,\"character\":3},\"end\":{\"line\":0,\"character\":4}}},\
       \"message\":\"first defined here\"}]"
    ),
    "{published}"
  );
}

#[test]
fn a_related_location_in_another_document_has_its_uri_and_range() {
  // The comment lines put the origin on a line that the importing
  // document does not have.
  let format_uri = "file:///tmp/sumu-lsp-test/format.tg";
  let format = "// one\n// two\n// three\n// four\n\
                fn formatMoney(n: Int) {\n  console.log(n)\n}\n\
                export { formatMoney }\n";
  let main = "import { formatMoney } from './format.tg'\n\
              export fn price(n: Int) -> () {\n  formatMoney(n)\n}\n";
  let open = |uri: &str, text: &str| {
    notification(
      "textDocument/didOpen",
      &format!(
        "{{\"textDocument\":{{\"uri\":\"{uri}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
        json_escape(text)
      ),
    )
  };
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&open(format_uri, format));
  input.push_str(&open(URI, main));
  input.push_str(&request(2, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));
  let messages = serve_session(input);
  let published = publish_diagnostics(&messages)
    .into_iter()
    .find(|body| body.contains(&format!("\"uri\":\"{URI}\",\"diagnostics\"")))
    .expect("the importing document gets diagnostics");
  assert!(
    published.contains(&format!(
      "\"relatedInformation\":[{{\"location\":{{\"uri\":\"{URI}\",\
       \"range\":{{\"start\":{{\"line\":2,\"character\":2}},\"end\":{{\"line\":2,\"character\":16}}}}}},\
       \"message\":\"`Js` propagates here: calls `formatMoney`\"}},\
       {{\"location\":{{\"uri\":\"{format_uri}\",\
       \"range\":{{\"start\":{{\"line\":5,\"character\":2}},\"end\":{{\"line\":5,\"character\":16}}}}}},\
       \"message\":\"`Js` originates here: extern call `console.log`\"}}]"
    )),
    "{published}"
  );
}

#[test]
fn code_actions_offer_the_diagnostic_fix_as_quickfix() {
  // `const` carries a machine fix; the code action request naming that
  // diagnostic returns one quickfix edit replacing `const` with `let`.
  let source = "const x = 1\n";
  let range = "{\"start\":{\"line\":0,\"character\":0},\"end\":{\"line\":0,\"character\":5}}";
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(source)
    ),
  ));
  input.push_str(&request(
    2,
    "textDocument/codeAction",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\"}},\"range\":{range},\"context\":{{\"diagnostics\":[\
       {{\"range\":{range},\"severity\":1,\"code\":\"togi/habit-let-keyword\",\
       \"message\":\"`const` is not togi syntax\"}}]}}}}"
    ),
  ));
  input.push_str(&request(3, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let mut output: Vec<u8> = Vec::new();
  let code =
    sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output).expect("serve code action");
  assert_eq!(code, 0);
  let messages = frames(&output);
  let action = by_id(&messages, 2);
  assert!(
    action.contains("\"title\":\"replace `const` with `let`\""),
    "{action}"
  );
  assert!(action.contains("\"kind\":\"quickfix\""), "{action}");
  assert!(
    action.contains("\"newText\":\"let\"")
      && action.contains("\"code\":\"togi/habit-let-keyword\""),
    "{action}"
  );
}

/// Runs one scripted session to a clean shutdown and returns the
/// framed message bodies.
fn serve_session(input: String) -> Vec<String> {
  let mut output: Vec<u8> = Vec::new();
  let code =
    sumu_lsp::serve(Cursor::new(input.into_bytes()), &mut output).expect("serve scripted session");
  assert_eq!(code, 0, "shutdown then exit must exit 0");
  frames(&output)
}

fn publish_diagnostics(messages: &[String]) -> Vec<&String> {
  messages
    .iter()
    .filter(|body| body.contains("textDocument/publishDiagnostics"))
    .collect()
}

fn did_open(text: &str) -> String {
  notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(text)
    ),
  )
}

fn did_change(version: u32, content_changes: &str) -> String {
  notification(
    "textDocument/didChange",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{URI}\",\"version\":{version}}},\"contentChanges\":[{content_changes}]}}"
    ),
  )
}

#[test]
fn ranged_did_change_splices_at_utf16_positions_after_multibyte_text() {
  // The `x` after the emoji on line 3 sits at UTF-16 character 17
  // (the emoji is two UTF-16 units but four UTF-8 bytes) and at byte
  // 19 of the line; only the UTF-16 reading splices `x` alone.
  let source = "// \u{1f600} greeting\n\
                fn   doubleValue( x:Int )->Int=x*2\n\
                fn useIt() {\n  \
                  let label = '\u{1f600}x'\n  \
                  doubleValue(2)\n\
                }\n";
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification("initialized", "{}"));
  input.push_str(&did_open(source));
  input.push_str(&did_change(
    2,
    "{\"range\":{\"start\":{\"line\":3,\"character\":17},\"end\":{\"line\":3,\"character\":18}},\"text\":\"yz\"}",
  ));
  input.push_str(&request(
    2,
    "textDocument/formatting",
    &format!("{{\"textDocument\":{text_document},\"options\":{{}}}}"),
  ));
  input.push_str(&request(3, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let messages = serve_session(input);
  let initialize = by_id(&messages, 1);
  assert!(
    initialize.contains("\"textDocumentSync\":2"),
    "{initialize}"
  );

  // The formatting edit carries the spliced text: `x` became `yz`
  // and the emoji survived intact.
  let formatting = by_id(&messages, 2);
  assert!(
    formatting.contains("let label = '\u{1f600}yz'"),
    "{formatting}"
  );
  assert!(!formatting.contains("'\u{1f600}x'"), "{formatting}");
}

#[test]
fn sequential_ranged_changes_in_one_notification_compose() {
  // Per LSP semantics the second range is computed against the text
  // after the first edit: renaming `bad_name` (3..11) to the shorter
  // `good` shifts `String` from character 23 to 19, so the second
  // change targets 19..25 in the intermediate text.
  let source = "fn bad_name(x: Int) -> String = x\n";
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&did_open(source));
  input.push_str(&did_change(
    2,
    "{\"range\":{\"start\":{\"line\":0,\"character\":3},\"end\":{\"line\":0,\"character\":11}},\"text\":\"good\"},\
     {\"range\":{\"start\":{\"line\":0,\"character\":19},\"end\":{\"line\":0,\"character\":25}},\"text\":\"Int\"}",
  ));
  input.push_str(&request(
    2,
    "textDocument/documentSymbol",
    &format!("{{\"textDocument\":{text_document}}}"),
  ));
  input.push_str(&request(3, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let messages = serve_session(input);
  let publishes = publish_diagnostics(&messages);
  assert_eq!(publishes.len(), 2, "{publishes:?}");
  assert!(
    publishes[0].contains("\"code\":\"togi/type-mismatch\""),
    "{}",
    publishes[0]
  );
  assert!(
    publishes[0].contains("\"code\":\"sumu/naming\""),
    "{}",
    publishes[0]
  );
  // Both edits applied in order: the rename fixes naming and the
  // return-type splice fixes the mismatch.
  let changed = publishes[1].as_str();
  assert!(!changed.contains("togi/type-mismatch"), "{changed}");
  assert!(!changed.contains("sumu/naming"), "{changed}");

  let symbols = by_id(&messages, 2);
  assert!(symbols.contains("\"name\":\"good\""), "{symbols}");
}

#[test]
fn rangeless_did_change_still_full_replaces() {
  let source = "fn bad_name(x: Int) -> String = x\n";
  let fixed = "fn goodName(x: Int) -> Int = x\n";
  let text_document = format!("{{\"uri\":\"{URI}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&did_open(source));
  input.push_str(&did_change(
    2,
    &format!("{{\"text\":\"{}\"}}", json_escape(fixed)),
  ));
  input.push_str(&request(
    2,
    "textDocument/documentSymbol",
    &format!("{{\"textDocument\":{text_document}}}"),
  ));
  input.push_str(&request(3, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let messages = serve_session(input);
  let publishes = publish_diagnostics(&messages);
  assert_eq!(publishes.len(), 2, "{publishes:?}");
  let changed = publishes[1].as_str();
  assert!(!changed.contains("togi/type-mismatch"), "{changed}");
  assert!(!changed.contains("sumu/naming"), "{changed}");

  let symbols = by_id(&messages, 2);
  assert!(symbols.contains("\"name\":\"goodName\""), "{symbols}");
}

#[test]
fn hover_on_imported_js_name_carries_dts_jsdoc() {
  // ADR-0010 row 10.3: hover on a use of an imported JS function
  // includes the `.d.ts` JSDoc text, above the inferred type.
  static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "sumu-lsp-jsdoc-test-{}-{unique}",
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
    "/** Adds two numbers. @param a first */\nexport declare function add(a: number, b: number): number;\n",
  );
  write(
    "node_modules/libpkg/index.js",
    "export function add(a, b) { return a + b }\n",
  );
  let source = "import { add } from 'libpkg'\n\
                export fn f() -> Int with Js {\n  \
                  add(1, 2)\n\
                }\n";
  let uri = format!("file://{}/src/m.tg", root.display());
  let text_document = format!("{{\"uri\":\"{uri}\"}}");
  let mut input = String::new();
  input.push_str(&request(1, "initialize", "{}"));
  input.push_str(&notification("initialized", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{uri}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(source)
    ),
  ));
  // Hover on the `add` use site (line 2, inside the word).
  input.push_str(&request(
    2,
    "textDocument/hover",
    &format!("{{\"textDocument\":{text_document},\"position\":{{\"line\":2,\"character\":3}}}}"),
  ));
  input.push_str(&request(3, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let messages = serve_session(input);
  let hover = by_id(&messages, 2);
  assert!(hover.contains("Adds two numbers"), "{hover}");
  assert!(hover.contains("@param a"), "{hover}");
  assert!(hover.contains("add: Extern"), "{hover}");

  let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one scripted workspace session, asserted step by step"
)]
fn workspace_navigation_spans_unopened_files() {
  // G6: with a rootUri, only main.tg is opened; definition,
  // references and rename still span the on-disk lib.tg / other.tg,
  // and opening lib.tg overlays its snapshot.
  static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "sumu-lsp-workspace-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  std::fs::create_dir_all(&root).expect("create workspace fixture");
  let write = |name: &str, text: &str| {
    std::fs::write(root.join(name), text).expect("write fixture file");
  };
  let lib = "export fn helper(x: Int) -> Int = x + 1\n";
  let main = "import { helper } from './lib.tg'\n\nexport fn useIt(x: Int) -> Int = helper(x)\n";
  let other =
    "import { helper } from './lib.tg'\n\nexport fn useOther(x: Int) -> Int = helper(x)\n";
  write("lib.tg", lib);
  write("main.tg", main);
  write("other.tg", other);
  let root_uri = format!("file://{}", root.display());
  let lib_uri = format!("{root_uri}/lib.tg");
  let main_uri = format!("{root_uri}/main.tg");
  let other_uri = format!("{root_uri}/other.tg");
  let main_doc = format!("{{\"uri\":\"{main_uri}\"}}");
  let overlay_lib = "\n\nexport fn helper(x: Int) -> Int = x + 1\n";

  let mut input = String::new();
  input.push_str(&request(
    1,
    "initialize",
    &format!("{{\"rootUri\":\"{root_uri}\",\"capabilities\":{{}}}}"),
  ));
  input.push_str(&notification("initialized", "{}"));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{main_uri}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(main)
    ),
  ));
  let at_helper =
    format!("{{\"textDocument\":{main_doc},\"position\":{{\"line\":0,\"character\":11}}}}");
  input.push_str(&request(2, "textDocument/definition", &at_helper));
  input.push_str(&request(
    3,
    "textDocument/references",
    &format!(
      "{{\"textDocument\":{main_doc},\"position\":{{\"line\":0,\"character\":11}},\"context\":{{\"includeDeclaration\":true}}}}"
    ),
  ));
  input.push_str(&request(
    4,
    "textDocument/rename",
    &format!(
      "{{\"textDocument\":{main_doc},\"position\":{{\"line\":0,\"character\":11}},\"newName\":\"assist\"}}"
    ),
  ));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{lib_uri}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(overlay_lib)
    ),
  ));
  input.push_str(&request(5, "textDocument/definition", &at_helper));
  input.push_str(&request(6, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let messages = serve_session(input);

  // main's diagnostics: the on-disk sibling resolves.
  let publishes = publish_diagnostics(&messages);
  assert!(
    !publishes[0].contains("togi/unresolved-module"),
    "{}",
    publishes[0]
  );

  // Definition lands on helper's declaration in lib.tg (line 0,
  // characters 10..16), not on main's import binding.
  let definition = by_id(&messages, 2);
  assert!(
    definition.contains(&format!("\"uri\":\"{lib_uri}\"")),
    "{definition}"
  );
  assert!(
    definition
      .contains("\"start\":{\"line\":0,\"character\":10},\"end\":{\"line\":0,\"character\":16}"),
    "{definition}"
  );

  // References: definition + main's two + other.tg's two.
  let references = by_id(&messages, 3);
  assert_eq!(
    references
      .matches(&format!("\"uri\":\"{lib_uri}\""))
      .count(),
    1,
    "{references}"
  );
  assert_eq!(
    references
      .matches(&format!("\"uri\":\"{main_uri}\""))
      .count(),
    2,
    "{references}"
  );
  assert_eq!(
    references
      .matches(&format!("\"uri\":\"{other_uri}\""))
      .count(),
    2,
    "{references}"
  );

  // Rename edits all three files (5 edits total).
  let rename = by_id(&messages, 4);
  assert_eq!(
    rename.matches("\"newText\":\"assist\"").count(),
    5,
    "{rename}"
  );
  for uri in [&lib_uri, &main_uri, &other_uri] {
    assert!(rename.contains(&format!("\"{uri}\"")), "{rename}");
  }

  // Overlay: with lib open (helper on line 2), definition follows
  // the buffer, not the disk snapshot.
  let overlaid = by_id(&messages, 5);
  assert!(
    overlaid.contains(&format!("\"uri\":\"{lib_uri}\"")),
    "{overlaid}"
  );
  assert!(overlaid.contains("\"start\":{\"line\":2"), "{overlaid}");

  let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one scripted workspace session, asserted step by step"
)]
fn aliased_import_rename_separates_specifier_from_local_and_skips_shadows() {
  // Regression: renaming the canonical `helper` rewrote an aliased
  // importer's local alias and uses too (`{aid as aid}` + uses),
  // renaming at the alias rewrote the definition, and both sides
  // rewrote same-named shadowed parameters and their uses.
  static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "sumu-lsp-alias-rename-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  std::fs::create_dir_all(&root).expect("create workspace fixture");
  let lib = "export fn helper(x: Int) -> Int = x + 1\n";
  let main = "import { helper as assist } from './lib.tg'\n\
              \nexport fn useIt(x: Int) -> Int = assist(x)\n\
              \nexport fn shadowed(assist: Int) -> Int = assist + 1\n";
  let other = "import { helper } from './lib.tg'\n\
               \nexport fn useOther(x: Int) -> Int = helper(x)\n\
               \nexport fn shadowed(helper: Int) -> Int = helper + 1\n";
  for (name, text) in [("lib.tg", lib), ("main.tg", main), ("other.tg", other)] {
    std::fs::write(root.join(name), text).expect("write fixture file");
  }
  let root_uri = format!("file://{}", root.display());
  let lib_uri = format!("{root_uri}/lib.tg");
  let main_uri = format!("{root_uri}/main.tg");
  let other_uri = format!("{root_uri}/other.tg");
  let pos = |text: &str, needle: &str| {
    let at = text.find(needle).expect("fixture needle");
    let line = text[.. at].matches('\n').count();
    let col = at - text[.. at].rfind('\n').map_or(0, |index| index + 1);
    format!("{{\"line\":{line},\"character\":{col}}}")
  };
  let at_main = |needle: &str| {
    format!(
      "{{\"textDocument\":{{\"uri\":\"{main_uri}\"}},\"position\":{}",
      pos(main, needle)
    )
  };

  let mut input = String::new();
  input.push_str(&request(
    1,
    "initialize",
    &format!("{{\"rootUri\":\"{root_uri}\",\"capabilities\":{{}}}}"),
  ));
  input.push_str(&notification(
    "textDocument/didOpen",
    &format!(
      "{{\"textDocument\":{{\"uri\":\"{main_uri}\",\"languageId\":\"togi\",\"version\":1,\"text\":\"{}\"}}}}",
      json_escape(main)
    ),
  ));
  // References at the unshadowed `assist` use: the definition,
  // main's specifier + alias + use, other's specifier + use —
  // never the shadowed parameters/uses on line 4 of either file.
  input.push_str(&request(
    2,
    "textDocument/references",
    &format!(
      "{},\"context\":{{\"includeDeclaration\":true}}}}",
      at_main("assist(x)")
    ),
  ));
  // Canonical rename at main's imported-name token (`helper`):
  // definition + specifier tokens + other's unaliased uses.
  input.push_str(&request(
    3,
    "textDocument/rename",
    &format!("{},\"newName\":\"aid\"}}", at_main("helper as")),
  ));
  // Local alias rename at the unshadowed `assist` use: alias
  // token and uses in main only.
  input.push_str(&request(
    4,
    "textDocument/rename",
    &format!("{},\"newName\":\"support\"}}", at_main("assist(x)")),
  ));
  // Local alias rename at the alias token itself.
  input.push_str(&request(
    5,
    "textDocument/rename",
    &format!("{},\"newName\":\"backup\"}}", at_main("assist }")),
  ));
  // Renaming the alias to `x` would be captured by `useIt`'s
  // parameter at the use site: refuse with no edits.
  input.push_str(&request(
    6,
    "textDocument/rename",
    &format!("{},\"newName\":\"x\"}}", at_main("assist(x)")),
  ));
  input.push_str(&request(7, "shutdown", "null"));
  input.push_str(&notification("exit", "null"));

  let messages = serve_session(input);

  let references = by_id(&messages, 2);
  assert_eq!(
    references
      .matches(&format!("\"uri\":\"{lib_uri}\""))
      .count(),
    1,
    "{references}"
  );
  assert_eq!(
    references
      .matches(&format!("\"uri\":\"{main_uri}\""))
      .count(),
    3,
    "{references}"
  );
  assert_eq!(
    references
      .matches(&format!("\"uri\":\"{other_uri}\""))
      .count(),
    2,
    "{references}"
  );
  assert!(!references.contains("\"line\":4"), "{references}");

  // Canonical: lib definition (1) + main specifier (1) + other
  // specifier and unshadowed use (2); main's `assist` untouched.
  let canonical = by_id(&messages, 3);
  assert_eq!(
    canonical.matches("\"newText\":\"aid\"").count(),
    4,
    "{canonical}"
  );
  assert_eq!(
    canonical.matches(&format!("\"{main_uri}\":[")).count(),
    1,
    "{canonical}"
  );
  assert!(
    canonical.contains(&format!(
      "\"{main_uri}\":[{{{}",
      // the single main edit is on line 0 (the specifier)
      "\"range\":{\"start\":{\"line\":0"
    )),
    "{canonical}"
  );

  // Local alias (at the use and at the alias token): main's alias
  // token + unshadowed use only, no other file.
  for (id, new_name) in [(4, "support"), (5, "backup")] {
    let local = by_id(&messages, id);
    assert_eq!(
      local
        .matches(&format!("\"newText\":\"{new_name}\""))
        .count(),
      2,
      "{local}"
    );
    assert!(local.contains(&format!("\"{main_uri}\"")), "{local}");
    assert!(!local.contains(&lib_uri), "{local}");
    assert!(!local.contains(&other_uri), "{local}");
    assert!(!local.contains("\"line\":4"), "{local}");
  }

  let refused = by_id(&messages, 6);
  assert!(!refused.contains("newText"), "{refused}");
  assert!(refused.contains("\"changes\":{}"), "{refused}");

  let _ = std::fs::remove_dir_all(&root);
}
