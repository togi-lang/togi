//! In-memory Twoslash analysis for documentation code blocks: runs
//! the same hover and diagnostic queries as `sumu lsp` on a single
//! `.tg` / `.tgx` snippet and returns UTF-16-indexed annotations for
//! `@togi-lang/twoslash` and Shiki.

use line_index::{LineIndex, TextSize, WideEncoding};
use serde::Serialize;
use togi_db::{Diagnostic, SourceFile};
use togi_syntax::{FileKind, TogiSyntaxKind, parse};

use crate::{
  position::floor_char_boundary,
  server::{Document, Server},
};

/// One hover annotation for an identifier token in a Twoslash snippet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TwoslashHover {
  /// The identifier text under the cursor.
  pub target: String,
  /// The formatted togi signature or inferred type.
  pub text: String,
  /// UTF-16 code-unit offset from the start of the source.
  pub start: usize,
  /// UTF-16 code-unit length of the target token.
  pub length: usize,
  /// Zero-based line number.
  pub line: u32,
  /// Zero-based UTF-16 column on `line`.
  pub character: u32,
}

/// One compiler diagnostic for a Twoslash snippet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TwoslashDiagnostic {
  /// Diagnostic code, e.g. `togi/type-mismatch`.
  pub code: String,
  /// Severity level (`"error"`, `"warning"`, or `"message"`).
  pub level: &'static str,
  /// Human-readable message text.
  pub text: String,
  /// UTF-16 code-unit offset from the start of the source.
  pub start: usize,
  /// UTF-16 code-unit length of the underlined span.
  pub length: usize,
  /// Zero-based line number.
  pub line: u32,
  /// Zero-based UTF-16 column on `line`.
  pub character: u32,
}

/// Combined Twoslash analysis payload returned by [`analyze_snippet`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TwoslashOutput {
  /// Hover annotations in source order.
  pub hovers: Vec<TwoslashHover>,
  /// Compiler diagnostics in source order.
  pub errors: Vec<TwoslashDiagnostic>,
}

/// Analyzes a single in-memory `.tg` or `.tgx` snippet and returns
/// UTF-16-indexed hover annotations for every resolved identifier plus
/// all compiler diagnostics.
#[must_use]
pub fn analyze_snippet(source: &str, kind: FileKind) -> TwoslashOutput {
  let path = match kind {
    FileKind::Tg => "main.tg",
    FileKind::Tgx => "main.tgx",
  };
  let dir = std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir());
  let uri = format!("file://{}/{path}", dir.display());

  let mut server = Server::new();
  let file = SourceFile::new(&server.db, path.to_owned(), source.to_owned(), kind);
  server.docs.insert(uri.clone(), Document {
    uri: uri.clone(),
    path: path.to_owned(),
    text: source.to_owned(),
    file,
  });
  server.rebuild_package();

  let doc = &server.docs[&uri];
  let index = LineIndex::new(source);
  let utf16_prefix = utf16_prefix_table(source);

  let parsed = parse(source, kind);
  let mut hovers = Vec::new();
  let mut next_token = parsed.syntax().first_token();
  while let Some(token) = next_token {
    next_token = token.next_token();
    if token.kind() != TogiSyntaxKind::IDENT {
      continue;
    }
    let range = token.text_trimmed_range();
    let start_byte = usize::from(range.start());
    let end_byte = usize::from(range.end());
    let word = token.text_trimmed();
    if word.is_empty() {
      continue;
    }
    let Some(text) = server.hover_text(doc, word, start_byte) else {
      continue;
    };
    let (line, character) = wide_pos(&index, source, start_byte);
    let start = utf16_prefix[start_byte];
    let length = utf16_prefix[end_byte].saturating_sub(start);
    hovers.push(TwoslashHover {
      target: word.to_owned(),
      text,
      start,
      length,
      line,
      character,
    });
  }

  let mut raw_diags = server.collect_diagnostics(doc);
  raw_diags.sort_by_key(|d| {
    let (start, end) = d
      .range()
      .map_or((0, 0), |r| (u32::from(r.start()), u32::from(r.end())));
    (start, end, d.code().to_owned())
  });
  let errors = raw_diags
    .into_iter()
    .map(|diag| diagnostic_to_twoslash(&diag, source, &index, &utf16_prefix))
    .collect();

  TwoslashOutput { hovers, errors }
}

fn diagnostic_to_twoslash(
  diag: &Diagnostic,
  source: &str,
  index: &LineIndex,
  utf16_prefix: &[usize],
) -> TwoslashDiagnostic {
  let (raw_start, raw_end) = diag
    .range()
    .map_or((0, 0), |r| (usize::from(r.start()), usize::from(r.end())));
  let start_byte = floor_char_boundary(source, raw_start.min(source.len()));
  let end_byte = floor_char_boundary(source, raw_end.min(source.len()));
  let (line, character) = wide_pos(index, source, start_byte);
  let start = utf16_prefix[start_byte];
  let length = utf16_prefix[end_byte].saturating_sub(start).max(1);
  let level = if diag.is_warning() {
    "warning"
  } else {
    "error"
  };
  TwoslashDiagnostic {
    code: diag.code().to_owned(),
    level,
    text: diag.message().to_owned(),
    start,
    length,
    line,
    character,
  }
}

fn wide_pos(index: &LineIndex, source: &str, byte_offset: usize) -> (u32, u32) {
  let clamped = floor_char_boundary(source, byte_offset.min(source.len()));
  let clamped = u32::try_from(clamped).unwrap_or(u32::MAX);
  let wide = index
    .try_line_col(TextSize::from(clamped))
    .and_then(|line_col| index.to_wide(WideEncoding::Utf16, line_col))
    .expect("clamped offset inside source");
  (wide.line, wide.col)
}

fn utf16_prefix_table(source: &str) -> Vec<usize> {
  let mut table = vec![0_usize; source.len() + 1];
  let mut units = 0_usize;
  for (byte_idx, ch) in source.char_indices() {
    let ch_len = ch.len_utf8();
    let ch_u16 = ch.len_utf16();
    for slot in &mut table[byte_idx .. byte_idx + ch_len] {
      *slot = units;
    }
    units += ch_u16;
  }
  table[source.len()] = units;
  table
}

#[cfg(test)]
mod tests {
  use togi_syntax::FileKind;

  use super::analyze_snippet;

  #[test]
  fn collects_hovers_for_functions_and_locals() {
    let src = "fn double(n: Int) -> Int = n * 2\nlet answer = double(21)\n";
    let out = analyze_snippet(src, FileKind::Tg);
    assert!(
      out.errors.iter().all(|e| e.level != "error"),
      "{:?}",
      out.errors
    );
    assert!(
      out
        .hovers
        .iter()
        .any(|h| h.target == "answer" && h.text.contains("Int")),
      "expected hover for `answer`: {:?}",
      out.hovers
    );
    assert!(
      out
        .hovers
        .iter()
        .any(|h| h.target == "double" && h.text.contains("fn double")),
      "expected hover for `double`: {:?}",
      out.hovers
    );
  }

  #[test]
  fn reports_type_errors_with_codes_and_positions() {
    let src = "let x: Int = 'nope'\n";
    let out = analyze_snippet(src, FileKind::Tg);
    assert!(
      out
        .errors
        .iter()
        .any(|e| e.code == "togi/type-mismatch" && e.level == "error"),
      "expected type-mismatch error: {:?}",
      out.errors
    );
  }

  #[test]
  fn handles_js_globals_without_shadow_ts_error() {
    let src = "let x = 42\nconsole.log(x)\n";
    let out = analyze_snippet(src, FileKind::Tg);
    assert!(
      out.errors.iter().all(|e| e.level != "error"),
      "{:?}",
      out.errors
    );
  }
}
