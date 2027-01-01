use std::sync::Arc;

/// Lines longer than this many bytes are windowed by the syntax renderer
/// (see `togi_syntax::WindowedSource`), so a plain source here requires
/// every line to fit.
const WINDOW_LINE_BYTES: usize = 4096;

/// A source prepared once per file for rendering many diagnostics.
///
/// Plain sources (no terminal controls, no overlong lines) share one
/// indexed source; any other source falls back to per-diagnostic
/// preparation so escaping and long-line windowing stay unchanged.
#[derive(Debug, Clone)]
pub struct PreparedSource {
  pub(super) indexed: Option<Arc<IndexedSource>>,
}

impl PreparedSource {
  /// Prepare `source` (the file at `path`) for diagnostic rendering.
  #[must_use]
  pub fn new(path: &str, source: &str) -> Self {
    let name = togi_syntax::escape_terminal_controls(path);
    Self {
      indexed: IndexedSource::plain(name, source).map(Arc::new),
    }
  }
}

/// A named source with precomputed line starts.
///
/// Rendering many diagnostics against the same source used to scan the
/// whole text once per diagnostic (miette's `SourceCode` implementation
/// walks from byte 0 to the span). This implementation finds the span's
/// line by binary search and slices only the context lines around it, so
/// rendering a diagnostic costs its own snippet rather than the file.
#[derive(Debug, Clone)]
pub(super) struct IndexedSource {
  name: String,
  text: String,
  /// Byte offset of the start of each line; `line_starts[0] == 0`.
  line_starts: Vec<usize>,
}

impl IndexedSource {
  fn new(name: String, text: String) -> Self {
    let mut line_starts = vec![0];
    for (at, byte) in text.bytes().enumerate() {
      if byte == b'\n' {
        line_starts.push(at + 1);
      }
    }
    Self {
      name,
      text,
      line_starts,
    }
  }

  fn plain(name: String, source: &str) -> Option<Self> {
    if source
      .chars()
      .any(|character| character.is_control() && character != '\t' && character != '\n')
      || source
        .split_inclusive('\n')
        .any(|line| line.len() > WINDOW_LINE_BYTES)
    {
      return None;
    }
    Some(Self::new(name, source.to_owned()))
  }
}

impl miette::SourceCode for IndexedSource {
  fn read_span<'a>(
    &'a self,
    span: &miette::SourceSpan,
    context_lines_before: usize,
    context_lines_after: usize,
  ) -> Result<Box<dyn miette::SpanContents<'a> + 'a>, miette::MietteError> {
    let bytes = self.text.as_bytes();
    let offset = span.offset();
    let length = span.len();
    let end_threshold = offset.saturating_add(length).saturating_sub(1);
    let line = self
      .line_starts
      .partition_point(|&start| start <= offset)
      .saturating_sub(1);
    let line_start = self.line_starts.get(line).copied().unwrap_or(0);
    let starting_offset = if context_lines_before == 0 {
      offset
    } else {
      self
        .line_starts
        .get(line.saturating_sub(context_lines_before))
        .copied()
        .unwrap_or(0)
    };
    let start_line = line.saturating_sub(context_lines_before);
    let mut start_column = if context_lines_before == 0 {
      offset.saturating_sub(line_start)
    } else {
      0
    };
    // Newlines before `starting_offset` have already been counted.
    let mut line_count = self
      .line_starts
      .partition_point(|&start| start <= starting_offset)
      .saturating_sub(1);
    let mut post_span = false;
    let mut post_span_got_newline = false;
    let mut end_lines = 0_usize;
    let mut cursor = starting_offset;
    let mut finished = false;
    // A zero-length span with no bytes before it in the snippet had the
    // byte before the span already processed by the linear walk; replay
    // that byte's post-span state here.
    if length == 0 && starting_offset == offset && offset > 0 {
      post_span = true;
      if context_lines_after == 0 {
        finished = true;
      }
    }
    while !finished && let Some(&byte) = bytes.get(cursor) {
      if byte == b'\n' {
        line_count += 1;
        if cursor < offset {
          start_column = 0;
        } else if cursor >= offset.saturating_add(length.saturating_sub(1)) && post_span {
          start_column = 0;
          if post_span_got_newline {
            end_lines += 1;
          } else {
            post_span_got_newline = true;
          }
          if end_lines >= context_lines_after {
            cursor += 1;
            break;
          }
        }
      } else if cursor < offset {
        start_column += 1;
      }
      if cursor >= end_threshold {
        post_span = true;
        if end_lines >= context_lines_after {
          cursor += 1;
          break;
        }
      }
      cursor += 1;
    }
    if cursor >= end_threshold && starting_offset <= cursor && cursor <= bytes.len() {
      let data = &bytes[starting_offset .. cursor];
      let contents = miette::MietteSpanContents::new_named(
        self.name.clone(),
        data,
        (starting_offset, cursor - starting_offset).into(),
        start_line,
        if context_lines_before == 0 {
          start_column
        } else {
          0
        },
        line_count,
      );
      Ok(Box::new(contents))
    } else {
      Err(miette::MietteError::OutOfBounds)
    }
  }
}

/// Renders a report for terminal output against a shared indexed source.
pub(super) fn render_terminal_report_with_source(
  report: miette::Report,
  source: Arc<IndexedSource>,
) -> String {
  togi_syntax::install_terminal_hook();
  let report = report.with_source_code(source);
  let mut out = format!("{report:?}");
  if !out.ends_with('\n') {
    out.push('\n');
  }
  out
}

#[cfg(test)]
mod tests {
  use super::IndexedSource;

  #[test]
  fn indexed_source_read_span_matches_str_source_code() {
    let sources = [
      "",
      "a",
      "a\n",
      "one\ntwo\nthree\n",
      "fn f0() -> Int = missing0\nfn f1() -> Int = missing1\n",
      "without newline at end",
      "é\n\nabc",
    ];
    for source in sources {
      let indexed = IndexedSource::new("<test>".to_owned(), source.to_owned());
      for offset in 0 ..= source.len() {
        for len in [0, 1, 2, 5, 20] {
          if offset + len > source.len() + 2 {
            continue;
          }
          for before in [0, 1, 2] {
            for after in [0, 1, 2] {
              let span = miette::SourceSpan::from((offset, len));
              let expected = miette::SourceCode::read_span(source, &span, before, after);
              let actual = miette::SourceCode::read_span(&indexed, &span, before, after);
              match (expected, actual) {
                (Ok(expected), Ok(actual)) => {
                  assert_eq!(
                    actual.data(),
                    expected.data(),
                    "{source:?} {span:?} {before} {after}"
                  );
                  assert_eq!(
                    actual.span(),
                    expected.span(),
                    "{source:?} {span:?} {before} {after}"
                  );
                  assert_eq!(
                    actual.line(),
                    expected.line(),
                    "{source:?} {span:?} {before} {after}"
                  );
                  assert_eq!(
                    actual.column(),
                    expected.column(),
                    "{source:?} {span:?} {before} {after}"
                  );
                  assert_eq!(
                    actual.line_count(),
                    expected.line_count(),
                    "{source:?} {span:?} {before} {after}"
                  );
                },
                (Err(_), Err(_)) => {},
                (Ok(_), Err(error)) =>
                  panic!("{source:?} {span:?} {before} {after}: expected Ok, got Err({error:?})"),
                (Err(_), Ok(_)) =>
                  panic!("{source:?} {span:?} {before} {after}: expected Err, got Ok"),
              }
            }
          }
        }
      }
    }
  }
}
