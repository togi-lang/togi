use std::{collections::BTreeMap, fmt};

use super::{core::Diagnostic, related::RelatedLocation};

// The shared diagnostic as a miette diagnostic: the stable code, severity
// from the warning flag, the primary span unlabeled (the message is the
// title), related locations as labelled spans in the same snippet, and
// the hint plus fixes as help text. `togi_syntax::SyntaxDiagnostic` maps
// its fields the same way, so `togi parse` and later stages render
// identically through `togi_syntax::render_report`.
//
// Only related locations without a file become labels here: a location
// with a file may be in another file, and its range must never be read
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
    Some(Box::new(
      labels(self, |related| related.file().is_none()).into_iter(),
    ))
  }
}

const fn severity(diagnostic: &Diagnostic) -> miette::Severity {
  if diagnostic.warning {
    miette::Severity::Warning
  } else {
    miette::Severity::Error
  }
}

/// The primary span plus a labelled span for each related location that
/// `in_frame` keeps in the main code frame. The primary span takes the
/// label of the first related location with the same range, because miette
/// draws a stray connector for two marks on one span. It has no label
/// otherwise.
fn labels(
  diagnostic: &Diagnostic,
  in_frame: impl Fn(&RelatedLocation) -> bool,
) -> Vec<miette::LabeledSpan> {
  let mut related: Vec<&RelatedLocation> = diagnostic
    .related
    .iter()
    .filter(|related| in_frame(related))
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

/// A diagnostic reported for the file at `path`, rendered with the source
/// text of the other package files its related locations point into.
///
/// Related locations in `path` stay labelled spans in the main code frame,
/// exactly as [`Diagnostic::render`] draws them. Each related location in
/// another file becomes a nested advice with its own code frame, headed by
/// that file's path, when `sources` has the file's text and the range ends
/// inside it; otherwise it becomes an advice line that names the file, with
/// no frame.
#[derive(Debug)]
pub(super) struct SourcedDiagnostic {
  inner: Diagnostic,
  path: String,
  others: Vec<OtherFileLocation>,
}

impl SourcedDiagnostic {
  pub(super) fn new(inner: &Diagnostic, path: &str, sources: &BTreeMap<&str, &str>) -> Self {
    let others = inner
      .related
      .iter()
      .filter(|related| !related.is_in(path))
      .filter_map(|related| {
        let file = related.file()?;
        let escaped_file = togi_syntax::escape_terminal_controls(file);
        // miette panics or drops the file name for a span past the end.
        let text = sources
          .get(file)
          .filter(|text| usize::from(related.range().end()) <= text.len());
        let (span, source) = text.map_or_else(
          || (togi_syntax::source_span(related.range()), None),
          |text| {
            let escaped = togi_syntax::EscapedSource::new(text);
            let remapped = escaped.remap_range(related.range());
            (
              togi_syntax::source_span(remapped),
              Some(miette::NamedSource::new(
                &escaped_file,
                escaped.text().to_owned(),
              )),
            )
          },
        );
        Some(OtherFileLocation {
          message: related.message().to_owned(),
          file: escaped_file,
          span,
          source,
        })
      })
      .collect();
    Self {
      inner: inner.clone(),
      path: path.to_owned(),
      others,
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
    Some(Box::new(
      labels(&self.inner, |related| related.is_in(&self.path)).into_iter(),
    ))
  }

  fn related<'a>(&'a self) -> Option<Box<dyn Iterator<Item = &'a dyn miette::Diagnostic> + 'a>> {
    if self.others.is_empty() {
      return None;
    }
    Some(Box::new(
      self
        .others
        .iter()
        .map(|other| other as &dyn miette::Diagnostic),
    ))
  }
}

/// A related location in another file, rendered as a nested advice.
#[derive(Debug)]
struct OtherFileLocation {
  message: String,
  file: String,
  span: miette::SourceSpan,
  /// That file's text, named by its path; `None` when it is not loaded or
  /// the range ends beyond it.
  source: Option<miette::NamedSource<String>>,
}

impl fmt::Display for OtherFileLocation {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if self.source.is_some() {
      // The code frame header names the file and its line and column.
      f.write_str(&self.message)
    } else {
      write!(f, "{} (in {})", self.message, self.file)
    }
  }
}

impl std::error::Error for OtherFileLocation {}

impl miette::Diagnostic for OtherFileLocation {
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

  use super::super::{Diagnostic, RelatedLocation};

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

  #[test]
  fn related_location_with_the_own_path_renders_like_one_without_a_file() {
    let without_file = missing_effects().with_related("calls `formatMoney` here", range(83, 94));
    let with_own_path = missing_effects().with_related_location(RelatedLocation::with_file(
      "calls `formatMoney` here",
      "pricing.tg",
      range(83, 94),
    ));
    let sources = BTreeMap::from([("format.tg", OTHER)]);
    let expected = without_file.render("pricing.tg", MAIN);
    assert_eq!(
      with_own_path.render_with_sources("pricing.tg", MAIN, &sources),
      expected
    );
    assert_eq!(
      without_file.render_with_sources("pricing.tg", MAIN, &sources),
      expected
    );
    assert_eq!(with_own_path.render("pricing.tg", MAIN), expected);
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
  fn terminal_render_draws_the_code_frame_of_another_file() {
    let diagnostic = missing_effects().with_related_location(other_file_origin());
    let sources = BTreeMap::from([("format.tg", OTHER)]);
    let rendered = diagnostic.render_terminal_with_sources("pricing.tg", MAIN, &sources);
    assert!(rendered.contains("fn debugLog(msg: String)"), "{rendered}");
  }
}
