use std::{collections::BTreeMap, fmt, sync::Arc};

use super::{core::Diagnostic, related::RelatedLocation, source::IndexedSource};

// The shared diagnostic as a miette diagnostic: the stable code, severity
// from the warning flag, the primary span unlabeled (the message is the
// title), related locations as labelled spans in the same snippet, and
// the hint plus fixes as help text. `togi_syntax::SyntaxDiagnostic` maps
// its fields the same way, so `togi parse` and later stages render
// identically through `togi_syntax::render_report`.
//
// Only related locations without a file become labels here: a location
// with a file can be in another file, and its range must never be read
// against this diagnostic's source. `SourcedDiagnostic` renders those.
impl miette::Diagnostic for Diagnostic {
  fn code(&self) -> Option<Box<dyn fmt::Display + '_>> {
    Some(Box::new(self.code.as_str()))
  }

  fn severity(&self) -> Option<miette::Severity> {
    Some(severity(self))
  }

  fn url(&self) -> Option<Box<dyn fmt::Display + '_>> {
    Some(Box::new(togi_syntax::error_code_url(&self.code)))
  }

  fn help(&self) -> Option<Box<dyn fmt::Display + '_>> {
    togi_syntax::help_text(self.hint.as_deref(), &self.fixes)
  }

  fn labels(&self) -> Option<Box<dyn Iterator<Item = miette::LabeledSpan> + '_>> {
    Some(Box::new(labels(self).into_iter()))
  }
}

const fn severity(diagnostic: &Diagnostic) -> miette::Severity {
  if diagnostic.warning {
    miette::Severity::Warning
  } else {
    miette::Severity::Error
  }
}

/// The primary span plus a labelled span for each related location without
/// a file. The primary span takes the label of the first related location
/// with the same range, because miette draws a stray connector for two
/// marks on one span. It has no label otherwise.
fn labels(diagnostic: &Diagnostic) -> Vec<miette::LabeledSpan> {
  let mut related: Vec<&RelatedLocation> = diagnostic
    .related
    .iter()
    .filter(|related| related.file().is_none())
    .collect();
  let mut labels = Vec::new();
  if let Some(range) = diagnostic.range {
    let label = related
      .iter()
      .position(|related| related.range() == range)
      .map(|index| related.remove(index).message().to_owned());
    labels.push(miette::LabeledSpan::new_primary_with_span(
      label,
      togi_syntax::source_span(range),
    ));
  }
  for related in related {
    labels.push(miette::LabeledSpan::new_with_span(
      Some(related.message().to_owned()),
      togi_syntax::source_span(related.range()),
    ));
  }
  labels
}

/// A diagnostic reported for the file at `path` with the text `source`,
/// rendered with the source text of the package files its related locations
/// name.
///
/// Related locations without a file stay labelled spans in the main code
/// frame. Each related location with a file becomes a nested advice with its
/// own code frame, headed by that file's path, when the file's text is known
/// and the range ends inside it; otherwise it becomes an advice line that
/// names the file, with no frame. A location in `path` is nested too: the
/// main code frame shows its spans in source order, so a step above the
/// primary span would come before it.
#[derive(Debug)]
pub(super) struct SourcedDiagnostic {
  inner: Diagnostic,
  nested: Vec<NestedLocation>,
}

impl SourcedDiagnostic {
  pub(super) fn new(
    inner: &Diagnostic,
    path: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
  ) -> Self {
    let nested = inner
      .related
      .iter()
      .filter_map(|related| {
        let file = related.file()?;
        let escaped_file = togi_syntax::escape_terminal_controls(file);
        // miette panics or drops the file name for a span past the end.
        let text = sources
          .get(file)
          .copied()
          .or_else(|| (file == path).then_some(source))
          .filter(|text| usize::from(related.range().end()) <= text.len());
        let (span, source) = text.map_or_else(
          || (togi_syntax::source_span(related.range()), None),
          |text| {
            let escaped = togi_syntax::EscapedSource::new(text);
            let remapped = escaped.remap_range(related.range());
            // Window long lines around the span, as in the main frame.
            let windowed = togi_syntax::WindowedSource::new(escaped.text(), &[remapped]);
            let remapped = windowed.remap_range(remapped);
            (
              togi_syntax::source_span(remapped),
              Some(NestedSource::Text(miette::NamedSource::new(
                &escaped_file,
                windowed.text().to_owned(),
              ))),
            )
          },
        );
        Some(NestedLocation {
          message: related.message().to_owned(),
          file: escaped_file,
          span,
          source,
        })
      })
      .collect();
    Self {
      inner: inner.clone(),
      nested,
    }
  }

  pub(super) fn new_plain(
    inner: &Diagnostic,
    path: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
    main: &Arc<IndexedSource>,
  ) -> Self {
    let nested = inner
      .related
      .iter()
      .filter_map(|related| {
        let file = related.file()?;
        let escaped_file = togi_syntax::escape_terminal_controls(file);
        let text = sources
          .get(file)
          .copied()
          .or_else(|| (file == path).then_some(source))
          .filter(|text| usize::from(related.range().end()) <= text.len());
        let (span, nested_source) = match text {
          None => (togi_syntax::source_span(related.range()), None),
          Some(text) if file == path && std::ptr::eq(text, source) => (
            togi_syntax::source_span(related.range()),
            Some(NestedSource::Indexed(Arc::clone(main))),
          ),
          Some(text) => {
            let escaped = togi_syntax::EscapedSource::new(text);
            let remapped = escaped.remap_range(related.range());
            let windowed = togi_syntax::WindowedSource::new(escaped.text(), &[remapped]);
            let remapped = windowed.remap_range(remapped);
            (
              togi_syntax::source_span(remapped),
              Some(NestedSource::Text(miette::NamedSource::new(
                &escaped_file,
                windowed.text().to_owned(),
              ))),
            )
          },
        };
        Some(NestedLocation {
          message: related.message().to_owned(),
          file: escaped_file,
          span,
          source: nested_source,
        })
      })
      .collect();
    Self {
      inner: inner.clone(),
      nested,
    }
  }
}

impl fmt::Display for SourcedDiagnostic {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    fmt::Display::fmt(&self.inner, f)
  }
}

impl std::error::Error for SourcedDiagnostic {}

impl miette::Diagnostic for SourcedDiagnostic {
  fn code(&self) -> Option<Box<dyn fmt::Display + '_>> {
    miette::Diagnostic::code(&self.inner)
  }

  fn severity(&self) -> Option<miette::Severity> {
    miette::Diagnostic::severity(&self.inner)
  }

  fn url(&self) -> Option<Box<dyn fmt::Display + '_>> {
    miette::Diagnostic::url(&self.inner)
  }

  fn help(&self) -> Option<Box<dyn fmt::Display + '_>> {
    miette::Diagnostic::help(&self.inner)
  }

  fn labels(&self) -> Option<Box<dyn Iterator<Item = miette::LabeledSpan> + '_>> {
    miette::Diagnostic::labels(&self.inner)
  }

  fn related<'a>(&'a self) -> Option<Box<dyn Iterator<Item = &'a dyn miette::Diagnostic> + 'a>> {
    if self.nested.is_empty() {
      return None;
    }
    Some(Box::new(
      self
        .nested
        .iter()
        .map(|location| location as &dyn miette::Diagnostic),
    ))
  }
}

/// A related location's source: either the main file's shared indexed
/// source or a per-diagnostic prepared named source.
#[derive(Debug)]
enum NestedSource {
  Indexed(Arc<IndexedSource>),
  Text(miette::NamedSource<String>),
}

impl miette::SourceCode for NestedSource {
  fn read_span<'a>(
    &'a self,
    span: &miette::SourceSpan,
    context_lines_before: usize,
    context_lines_after: usize,
  ) -> Result<Box<dyn miette::SpanContents<'a> + 'a>, miette::MietteError> {
    match self {
      Self::Indexed(source) => source.read_span(span, context_lines_before, context_lines_after),
      Self::Text(source) => source.read_span(span, context_lines_before, context_lines_after),
    }
  }
}

/// A related location with a file, rendered as a nested advice.
#[derive(Debug)]
struct NestedLocation {
  message: String,
  file: String,
  span: miette::SourceSpan,
  /// That file's text, named by its path; `None` when it is not loaded or
  /// the range ends beyond it.
  source: Option<NestedSource>,
}

impl fmt::Display for NestedLocation {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if self.source.is_some() {
      // The code frame header names the file and its line and column.
      f.write_str(&self.message)
    } else {
      write!(f, "{} (in {})", self.message, self.file)
    }
  }
}

impl std::error::Error for NestedLocation {}

impl miette::Diagnostic for NestedLocation {
  fn severity(&self) -> Option<miette::Severity> {
    Some(miette::Severity::Advice)
  }

  fn source_code(&self) -> Option<&dyn miette::SourceCode> {
    self
      .source
      .as_ref()
      .map(|source| source as &dyn miette::SourceCode)
  }

  fn labels(&self) -> Option<Box<dyn Iterator<Item = miette::LabeledSpan> + '_>> {
    // Without its own source the span would be read against the parent
    // diagnostic's file, so a location with no loaded text has no frame.
    self.source.as_ref()?;
    Some(Box::new(std::iter::once(
      miette::LabeledSpan::new_primary_with_span(None, self.span),
    )))
  }
}

#[cfg(test)]
mod tests {
  use std::collections::BTreeMap;

  use togi_syntax::{TextRange, TextSize};

  use super::super::{Diagnostic, RelatedLocation, source::PreparedSource};

  const MAIN: &str = "import { formatMoney } from './format.tg'\n\n\
                      export fn price(cents: Int) -> String = formatMoney(cents)\n";
  const OTHER: &str = "fn debugLog(msg: String) -> () {\n  console.log(msg)\n}\n";

  fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::from(start), TextSize::from(end))
  }

  fn missing_effects() -> Diagnostic {
    Diagnostic::new(
      "togi/missing-effects",
      "exported function `price` performs effects Js",
      range(53, 58),
    )
  }

  fn other_file_origin() -> RelatedLocation {
    RelatedLocation::with_file(
      "`Js` originates from extern call `console.log` here",
      "format.tg",
      range(35, 51),
    )
  }

  /// A helper above the function that the diagnostic is about.
  const HELPER_ABOVE: &str = "fn log(n: Int) {\n  console.log(n)\n}\n\n\n\n\n\n\
                              export fn price(n: Int) -> () {\n  log(n)\n}\n";

  #[test]
  fn related_locations_with_the_own_path_follow_the_primary_frame_in_order() {
    let at = |text: &str| {
      let start = HELPER_ABOVE.find(text).expect("target");
      let end = start + text.len();
      range(
        u32::try_from(start).expect("offset"),
        u32::try_from(end).expect("offset"),
      )
    };
    let call = u32::try_from(HELPER_ABOVE.rfind("log(n)").expect("target")).expect("offset");
    let diagnostic = Diagnostic::new("togi/missing-effects", "performs Js", at("price"))
      .with_related_location(RelatedLocation::with_file(
        "calls `log`",
        "m.tg",
        range(call, call + 6),
      ))
      .with_related_location(RelatedLocation::with_file(
        "extern call `console.log`",
        "m.tg",
        at("console.log(n)"),
      ));
    let expected = [
      "togi/missing-effects",
      "",
      "  × performs Js",
      "    ╭─[m.tg:9:11]",
      "  8 │ ",
      "  9 │ export fn price(n: Int) -> () {",
      "    ·           ─────",
      " 10 │   log(n)",
      "    ╰────",
      "",
      "Advice: ",
      "  ☞ calls `log`",
      "    ╭─[m.tg:10:3]",
      "  9 │ export fn price(n: Int) -> () {",
      " 10 │   log(n)",
      "    ·   ──────",
      " 11 │ }",
      "    ╰────",
      "",
      "Advice: ",
      "  ☞ extern call `console.log`",
      "   ╭─[m.tg:2:3]",
      " 1 │ fn log(n: Int) {",
      " 2 │   console.log(n)",
      "   ·   ──────────────",
      " 3 │ }",
      "   ╰────",
      "",
    ]
    .join("\n");
    let rendered = diagnostic.render("m.tg", HELPER_ABOVE);
    assert_eq!(rendered, expected, "{rendered}");
    // The callers pass the text of every package file, this one included.
    let sources = BTreeMap::from([("m.tg", HELPER_ABOVE)]);
    assert_eq!(
      diagnostic.render_with_sources("m.tg", HELPER_ABOVE, &sources),
      expected
    );
  }

  #[test]
  fn related_location_without_a_file_stays_in_the_primary_frame() {
    let diagnostic = missing_effects().with_related("calls `formatMoney` here", range(83, 94));
    let rendered = diagnostic.render("pricing.tg", MAIN);
    assert_eq!(rendered.matches("╭─[").count(), 1, "{rendered}");
    assert!(!rendered.contains("Advice"), "{rendered}");
    assert!(
      rendered.contains("╰── calls `formatMoney` here"),
      "{rendered}"
    );
  }

  #[test]
  fn control_characters_do_not_move_a_span_without_a_file() {
    let diagnostic = Diagnostic::new("togi/duplicate-item", "duplicate", range(4, 5))
      .with_related("first", range(2, 3));
    let expected = [
      "togi/duplicate-item",
      "",
      "  × duplicate",
      "   ╭─[m.tg:1:15]",
      " 1 │ \\u{1b}\\u{1b}a b",
      "   ·             ┬ ─",
      "   ·             ╰── first",
      "   ╰────",
      "",
    ]
    .join("\n");
    let rendered = diagnostic.render("m.tg", "\u{1b}\u{1b}a b\n");
    assert_eq!(rendered, expected, "{rendered}");
  }

  #[test]
  fn control_characters_do_not_move_a_span_with_the_own_path() {
    let main = "\u{1b}\u{1b}price()\n";
    let diagnostic = Diagnostic::new("togi/unhandled-effect", "performs Js", range(2, 7))
      .with_related_location(RelatedLocation::with_file("origin", "m.tg", range(2, 9)));
    let expected = [
      "togi/unhandled-effect",
      "",
      "  × performs Js",
      "   ╭─[m.tg:1:13]",
      " 1 │ \\u{1b}\\u{1b}price()",
      "   ·             ─────",
      "   ╰────",
      "",
      "Advice: ",
      "  ☞ origin",
      "   ╭─[m.tg:1:13]",
      " 1 │ \\u{1b}\\u{1b}price()",
      "   ·             ───────",
      "   ╰────",
      "",
    ]
    .join("\n");
    let rendered = diagnostic.render("m.tg", main);
    assert_eq!(rendered, expected, "{rendered}");
  }

  #[test]
  fn related_location_on_the_primary_span_labels_it() {
    let diagnostic = Diagnostic::new("togi/unhandled-effect", "unhandled", range(0, 6))
      .with_related("`Log` originates here", range(0, 6));
    let rendered = diagnostic.render("main.tg", "both()\n");
    let expected = [
      "togi/unhandled-effect",
      "",
      "  × unhandled",
      "   ╭─[main.tg:1:1]",
      " 1 │ both()",
      "   · ───┬──",
      "   ·    ╰── `Log` originates here",
      "   ╰────",
      "",
    ]
    .join("\n");
    assert_eq!(rendered, expected, "{rendered}");
  }

  #[test]
  fn related_location_in_another_file_renders_its_own_code_frame() {
    let diagnostic = missing_effects()
      .with_related("calls `formatMoney` here", range(83, 94))
      .with_related_location(other_file_origin());
    let sources = BTreeMap::from([("format.tg", OTHER)]);
    let rendered = diagnostic.render_with_sources("pricing.tg", MAIN, &sources);
    let expected = [
      "togi/missing-effects",
      "",
      "  × exported function `price` performs effects Js",
      "   ╭─[pricing.tg:3:11]",
      " 2 │ ",
      " 3 │ export fn price(cents: Int) -> String = formatMoney(cents)",
      "   ·           ─────                         ─────┬─────",
      "   ·             │                                ╰── calls `formatMoney` here",
      "   ╰────",
      "",
      "Advice: ",
      "  ☞ `Js` originates from extern call `console.log` here",
      "   ╭─[format.tg:2:3]",
      " 1 │ fn debugLog(msg: String) -> () {",
      " 2 │   console.log(msg)",
      "   ·   ────────────────",
      " 3 │ }",
      "   ╰────",
      "",
    ]
    .join("\n");
    assert_eq!(rendered, expected, "{rendered}");
  }

  #[test]
  fn related_location_in_a_file_without_source_names_the_file_without_a_frame() {
    let diagnostic = missing_effects().with_related_location(other_file_origin());
    let rendered = diagnostic.render_with_sources("pricing.tg", MAIN, &BTreeMap::new());
    assert!(
      rendered.contains("☞ `Js` originates from extern call `console.log` here (in format.tg)"),
      "{rendered}"
    );
    // Only the main frame: the range must not be read against `MAIN`.
    assert_eq!(rendered.matches("╭─[").count(), 1, "{rendered}");
    assert!(!rendered.contains("format.tg:"), "{rendered}");
    assert_eq!(diagnostic.render("pricing.tg", MAIN), rendered);
  }

  /// Control characters with the form that text output shows them in.
  const CONTROLS: [(char, &str); 5] = [
    ('\u{1b}', "\\u{1b}"),
    ('\r', "\\u{d}"),
    ('\u{7}', "\\u{7}"),
    ('\0', "\\u{0}"),
    ('\u{9b}', "\\u{9b}"),
  ];

  fn assert_no_raw_controls(rendered: &str) {
    assert!(
      !rendered.chars().any(|c| c.is_control() && c != '\n'),
      "{rendered:?}"
    );
  }

  #[test]
  fn control_characters_in_another_file_are_escaped_under_the_right_text() {
    for (control, escaped) in CONTROLS {
      let file = format!("{control}f.tg");
      let text = format!("fn a() {{\n  {control}con{control}sole()\n}}\n");
      let start = u32::try_from(text.find("con").expect("target")).expect("offset");
      let end = u32::try_from(text.find("()\n}").expect("target") + 2).expect("offset");
      let diagnostic = missing_effects().with_related_location(RelatedLocation::with_file(
        format!("{control}origin"),
        file.clone(),
        range(start, end),
      ));
      let sources = BTreeMap::from([(file.as_str(), text.as_str())]);
      let rendered = diagnostic.render_with_sources("pricing.tg", MAIN, &sources);
      assert_no_raw_controls(&rendered);
      let column = 3 + escaped.len();
      let indent = " ".repeat(2 + escaped.len());
      let underline = "─".repeat("consolecon()".len() - "con".len() + escaped.len());
      let expected = [
        "Advice: ".to_owned(),
        format!("  ☞ {escaped}origin"),
        format!("   ╭─[{escaped}f.tg:2:{column}]"),
        " 1 │ fn a() {".to_owned(),
        format!(" 2 │   {escaped}con{escaped}sole()"),
        format!("   · {indent}{underline}"),
        " 3 │ }".to_owned(),
        "   ╰────".to_owned(),
        String::new(),
      ]
      .join("\n");
      assert!(rendered.ends_with(&expected), "{rendered}");
    }
  }

  #[test]
  fn control_characters_in_the_primary_file_do_not_move_another_files_span() {
    let main = "\u{1b}\u{1b}price()\n";
    let diagnostic = Diagnostic::new("togi/missing-effects", "performs Js", range(2, 7))
      .with_related_location(other_file_origin());
    let sources = BTreeMap::from([("format.tg", OTHER)]);
    let rendered = diagnostic.render_with_sources("pricing.tg", main, &sources);
    let expected = [
      "togi/missing-effects",
      "",
      "  × performs Js",
      "   ╭─[pricing.tg:1:13]",
      " 1 │ \\u{1b}\\u{1b}price()",
      "   ·             ─────",
      "   ╰────",
      "",
      "Advice: ",
      "  ☞ `Js` originates from extern call `console.log` here",
      "   ╭─[format.tg:2:3]",
      " 1 │ fn debugLog(msg: String) -> () {",
      " 2 │   console.log(msg)",
      "   ·   ────────────────",
      " 3 │ }",
      "   ╰────",
      "",
    ]
    .join("\n");
    assert_eq!(rendered, expected, "{rendered}");
  }

  #[test]
  fn control_characters_are_escaped_when_the_other_source_is_missing() {
    for (control, escaped) in CONTROLS {
      let diagnostic = missing_effects().with_related_location(RelatedLocation::with_file(
        format!("{control}origin"),
        format!("{control}f.tg"),
        range(0, 1),
      ));
      let rendered = diagnostic.render_with_sources("pricing.tg", MAIN, &BTreeMap::new());
      assert_no_raw_controls(&rendered);
      let expected = format!("  ☞ {escaped}origin (in {escaped}f.tg)\n");
      assert!(rendered.contains(&expected), "{rendered}");
    }
  }

  fn render_origin_at(start: u32, end: u32, text: &str) -> String {
    let diagnostic = missing_effects().with_related_location(RelatedLocation::with_file(
      "origin",
      "format.tg",
      range(start, end),
    ));
    let sources = BTreeMap::from([("format.tg", text)]);
    diagnostic.render_with_sources("pricing.tg", MAIN, &sources)
  }

  #[test]
  fn related_location_at_the_end_of_another_file_keeps_its_code_frame() {
    let end = u32::try_from(OTHER.len()).expect("length");
    let rendered = render_origin_at(end, end, OTHER);
    assert!(rendered.contains("╭─[format.tg:4:1]"), "{rendered}");
    assert!(!rendered.contains("Failed to read contents"), "{rendered}");
  }

  #[test]
  fn related_location_past_the_end_of_another_file_has_no_code_frame() {
    let end = u32::try_from(OTHER.len()).expect("length");
    for (start, stop, text) in [
      (end + 1, end + 1, OTHER),
      (end - 2, end + 1, OTHER),
      (500, 510, OTHER),
      (1, 1, ""),
    ] {
      let rendered = render_origin_at(start, stop, text);
      assert!(
        rendered.ends_with("  ☞ origin (in format.tg)\n"),
        "{rendered}"
      );
      assert!(!rendered.contains("Failed to read contents"), "{rendered}");
    }
  }

  #[test]
  fn far_right_column_on_a_long_line_does_not_panic() {
    // Past column 65535 the graphical handler's underline padding
    // format width overflows and panics; the line is windowed instead.
    let filler = "a".repeat(70_000);
    let source = format!("let x = {filler}price()\n");
    let start = u32::try_from(source.find("price()").expect("target")).expect("offset");
    let diagnostic = Diagnostic::new(
      "togi/missing-effects",
      "performs Js",
      range(start, start + 5),
    );
    let rendered = diagnostic.render("m.tg", &source);
    assert!(rendered.contains("performs Js"), "{rendered}");
    assert!(rendered.contains('…'), "long line is windowed:\n{rendered}");
    assert!(
      rendered.lines().all(|line| line.len() < 4096),
      "no rendered line keeps the full long line:\n{rendered}"
    );
  }

  #[test]
  fn terminal_render_draws_the_code_frame_of_another_file() {
    let diagnostic = missing_effects().with_related_location(other_file_origin());
    let sources = BTreeMap::from([("format.tg", OTHER)]);
    let rendered = diagnostic.render_terminal_with_sources("pricing.tg", MAIN, &sources);
    assert!(rendered.contains("fn debugLog(msg: String)"), "{rendered}");
  }

  fn assert_prepared_parity(
    diagnostic: &Diagnostic,
    path: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
  ) {
    let prepared = PreparedSource::new(path, source);
    assert_eq!(
      diagnostic.render_terminal_with_prepared(path, source, sources, &prepared),
      diagnostic.render_terminal_with_sources(path, source, sources),
      "prepared rendering differs for {path} range {:?}",
      diagnostic.range()
    );
  }

  #[test]
  fn prepared_rendering_matches_sources_rendering_for_plain_sources() {
    let diagnostic = missing_effects()
      .with_related("calls `formatMoney` here", range(83, 94))
      .with_related_location(RelatedLocation::with_file(
        "same file step",
        "pricing.tg",
        range(83, 94),
      ))
      .with_related_location(other_file_origin());
    let sources = BTreeMap::from([("pricing.tg", MAIN), ("format.tg", OTHER)]);
    assert_prepared_parity(&diagnostic, "pricing.tg", MAIN, &sources);
    // Same-file related locations resolving through `source` itself.
    assert_prepared_parity(
      &diagnostic,
      "pricing.tg",
      MAIN,
      &BTreeMap::from([("format.tg", OTHER)]),
    );
    // A related file with no loaded text.
    assert_prepared_parity(&diagnostic, "pricing.tg", MAIN, &BTreeMap::new());
  }

  #[test]
  fn prepared_rendering_matches_sources_rendering_at_eof_and_out_of_bounds() {
    let source = "price()\n";
    let at_eof = Diagnostic::new("togi/unhandled-effect", "performs Js", range(8, 8))
      .with_related("past the end", range(100, 120))
      .with_related_location(RelatedLocation::with_file(
        "same file past the end",
        "m.tg",
        range(3, 100),
      ));
    assert_prepared_parity(&at_eof, "m.tg", source, &BTreeMap::new());
    let out_of_bounds = Diagnostic::new("togi/unhandled-effect", "performs Js", range(500, 510))
      .with_related("first", range(0, 3));
    assert_prepared_parity(&out_of_bounds, "m.tg", source, &BTreeMap::new());
    // Empty file, in-bounds and out-of-bounds spans.
    let empty = Diagnostic::new("togi/unsupported", "empty", range(0, 0))
      .with_related("also empty", range(0, 0));
    assert_prepared_parity(&empty, "m.tg", "", &BTreeMap::new());
    let empty_oob = Diagnostic::new("togi/unsupported", "empty", range(5, 9))
      .with_related("also past", range(2, 3));
    assert_prepared_parity(&empty_oob, "m.tg", "", &BTreeMap::new());
  }

  #[test]
  fn prepared_rendering_matches_sources_rendering_for_multibyte_text() {
    let source = "éé()\nfn café() {}\n";
    let at = |needle: &str| {
      let start = u32::try_from(source.find(needle).expect("target")).expect("offset");
      range(start, start + u32::try_from(needle.len()).expect("length"))
    };
    let diagnostic = Diagnostic::new("togi/unhandled-effect", "performs Js", at("café"))
      .with_related("first call", at("éé()"))
      .with_related_location(RelatedLocation::with_file("same file", "m.tg", at("café")));
    assert_prepared_parity(&diagnostic, "m.tg", source, &BTreeMap::new());
  }

  #[test]
  fn prepared_rendering_matches_sources_rendering_for_controls_crlf_and_long_lines() {
    // Control characters and CRLF: the prepared source falls back.
    let controls = "\u{1b}\u{1b}price()\r\nsecond\r\n";
    let at = |needle: &str| {
      let start = u32::try_from(controls.find(needle).expect("target")).expect("offset");
      range(start, start + u32::try_from(needle.len()).expect("length"))
    };
    let diagnostic = Diagnostic::new("togi/unhandled-effect", "performs Js", at("price"))
      .with_related("next line", at("second"))
      .with_related_location(RelatedLocation::with_file("origin", "m.tg", at("price()")));
    assert_prepared_parity(&diagnostic, "m.tg", controls, &BTreeMap::new());
    // CRLF without other controls.
    let crlf = "fn a() {\r\n  price()\r\n}\r\n";
    let start = u32::try_from(crlf.find("price").expect("target")).expect("offset");
    let diagnostic = Diagnostic::new(
      "togi/unhandled-effect",
      "performs Js",
      range(start, start + 5),
    );
    assert_prepared_parity(&diagnostic, "m.tg", crlf, &BTreeMap::new());
    // A line over the windowing threshold: also falls back.
    let filler = "a".repeat(5_000);
    let long = format!("let x = {filler}price()\n");
    let start = u32::try_from(long.find("price()").expect("target")).expect("offset");
    let diagnostic = Diagnostic::new(
      "togi/missing-effects",
      "performs Js",
      range(start, start + 5),
    );
    assert_prepared_parity(&diagnostic, "m.tg", &long, &BTreeMap::new());
  }
}
