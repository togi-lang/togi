use std::{
  collections::BTreeMap,
  fmt,
  hash::{Hash, Hasher},
};

use togi_syntax::{Fix, SyntaxDiagnostic, TextRange};

use super::{
  codes::UNSUPPORTED_CODE,
  related::RelatedLocation,
  render::SourcedDiagnostic,
  source::{PreparedSource, render_terminal_report_with_source},
};

/// A problem found by any compiler stage.
///
/// Syntax diagnostics enter as plain fields through
/// [`Diagnostic::from_syntax`]; all stages render through
/// [`Diagnostic::render`], so errors from every stage look the same.
#[derive(Debug, Clone)]
pub struct Diagnostic {
  pub(super) code: String,
  pub(super) message: String,
  pub(super) range: Option<TextRange>,
  pub(super) fixes: Vec<Fix>,
  pub(super) hint: Option<String>,
  pub(super) related: Vec<RelatedLocation>,
  pub(super) warning: bool,
}

impl Diagnostic {
  /// Converts a syntax diagnostic into the shared type: its copied fields
  /// plus the parser's hint and detail locations as related locations.
  #[must_use]
  pub fn from_syntax(diagnostic: &SyntaxDiagnostic) -> Self {
    let mut converted = Self {
      code: diagnostic.code().to_owned(),
      message: diagnostic.message().to_owned(),
      range: diagnostic.range(),
      fixes: diagnostic.fixes().to_vec(),
      hint: diagnostic.hint().map(ToOwned::to_owned),
      related: Vec::new(),
      warning: false,
    };
    for (message, span) in diagnostic.detail_advices() {
      if let Some(span) = span {
        converted
          .related
          .push(RelatedLocation::new(message.clone(), *span));
      }
    }
    converted
  }

  /// A semantic diagnostic with a stable code such as `togi/unsupported`.
  #[must_use]
  pub fn new(code: impl Into<String>, message: impl Into<String>, range: TextRange) -> Self {
    Self {
      code: code.into(),
      message: message.into(),
      range: Some(range),
      fixes: Vec::new(),
      hint: None,
      related: Vec::new(),
      warning: false,
    }
  }

  /// A warning diagnostic: printed like an error but it does not stop
  /// emission or make `togi check`/`build` fail (for example an
  /// unreachable `match` arm).
  #[must_use]
  pub fn warning(code: impl Into<String>, message: impl Into<String>, range: TextRange) -> Self {
    let mut diagnostic = Self::new(code, message, range);
    diagnostic.warning = true;
    diagnostic
  }

  /// Whether this diagnostic is a warning rather than an error.
  #[must_use]
  pub const fn is_warning(&self) -> bool {
    self.warning
  }

  /// Adds a related location (see [`RelatedLocation`]), e.g. the first
  /// definition of a duplicated item.
  #[must_use]
  pub fn with_related(mut self, message: impl Into<String>, range: TextRange) -> Self {
    self.related.push(RelatedLocation::new(message, range));
    self
  }

  /// Adds a related location built elsewhere, such as one in another file
  /// ([`RelatedLocation::with_file`]).
  #[must_use]
  pub fn with_related_location(mut self, location: RelatedLocation) -> Self {
    self.related.push(location);
    self
  }

  /// Adds free-text advice: what to do instead, without a machine edit.
  /// Distinct from a [`Fix`], which carries edits a tool can apply.
  #[must_use]
  pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
    self.hint = Some(hint.into());
    self
  }

  /// The free-text advice, if any.
  #[must_use]
  pub fn hint(&self) -> Option<&str> {
    self.hint.as_deref()
  }

  /// Adds a machine-applicable fix (see [`Fix`]), e.g. qualifying an
  /// ambiguous bare variant or inserting a `#[tag(…)]` attribute.
  #[must_use]
  pub fn with_fix(mut self, fix: Fix) -> Self {
    self.fixes.push(fix);
    self
  }

  /// Related locations, in the order they were added.
  #[must_use]
  pub fn related(&self) -> &[RelatedLocation] {
    &self.related
  }

  /// A `togi/unsupported` diagnostic: the construct at `range` is outside the
  /// supported subset. `message` reads `not supported yet: …`.
  #[must_use]
  pub fn unsupported(message: impl Into<String>, range: TextRange) -> Self {
    Self::new(UNSUPPORTED_CODE, message, range)
  }

  /// The stable code: `togi/syntax` (or a `togi/habit-…` code) for syntax
  /// errors, `togi/…` for later stages.
  #[must_use]
  pub fn code(&self) -> &str {
    &self.code
  }

  /// The message, without location or code.
  #[must_use]
  pub fn message(&self) -> &str {
    &self.message
  }

  /// Where the problem is.
  #[must_use]
  pub const fn range(&self) -> Option<TextRange> {
    self.range
  }

  /// Machine-applicable fixes that resolve the problem, if any.
  #[must_use]
  pub fn fixes(&self) -> &[Fix] {
    &self.fixes
  }

  /// Renders the diagnostic with a code frame, exactly as `togi parse`
  /// renders syntax diagnostics.
  ///
  /// A related location that names another file has no source text here,
  /// so it renders as an advice line that names the file; use
  /// [`Self::render_with_sources`] to draw its code frame.
  #[must_use]
  pub fn render(&self, path: &str, source: &str) -> String {
    self.render_with_sources(path, source, &BTreeMap::new())
  }

  /// Like [`Self::render`], but terminal-aware (colors and clickable
  /// codes on an interactive terminal).
  #[must_use]
  pub fn render_terminal(&self, path: &str, source: &str) -> String {
    self.render_terminal_with_sources(path, source, &BTreeMap::new())
  }

  /// Renders the diagnostic for the file at `path` (text `source`), with
  /// `sources` mapping other package-relative paths to their text.
  ///
  /// Related locations without a file render as labelled spans in the main
  /// code frame. Each related location with a file renders after that
  /// frame, in the order it was added, as a nested advice with its own code
  /// frame. It is an advice line that names the file when the file's text
  /// is not known or the range ends beyond that text. The text of `path` is
  /// `source`, unless `sources` has its own entry for `path`.
  #[must_use]
  pub fn render_with_sources(
    &self,
    path: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
  ) -> String {
    let (diagnostic, text) = self.for_terminal_render(source);
    let report = SourcedDiagnostic::new(&diagnostic, path, source, sources);
    togi_syntax::render_report(
      miette::Report::new(report),
      &togi_syntax::escape_terminal_controls(path),
      &text,
    )
  }

  /// Like [`Self::render_with_sources`], but terminal-aware (colors and
  /// clickable codes on an interactive terminal).
  #[must_use]
  pub fn render_terminal_with_sources(
    &self,
    path: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
  ) -> String {
    let (diagnostic, text) = self.for_terminal_render(source);
    let report = SourcedDiagnostic::new(&diagnostic, path, source, sources);
    togi_syntax::render_terminal_report(
      miette::Report::new(report),
      &togi_syntax::escape_terminal_controls(path),
      &text,
    )
  }

  /// Like [`Self::render_terminal_with_sources`], reusing a source
  /// prepared once for this file and an indexed source for its spans.
  #[must_use]
  pub fn render_terminal_with_prepared(
    &self,
    path: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
    prepared: &PreparedSource,
  ) -> String {
    let Some(indexed) = prepared.indexed.as_ref() else {
      return self.render_terminal_with_sources(path, source, sources);
    };
    let diagnostic = self.for_terminal_render_plain(source);
    let report = SourcedDiagnostic::new_plain(&diagnostic, path, source, sources, indexed);
    render_terminal_report_with_source(miette::Report::new(report), indexed.clone())
  }

  /// The escaped-text clone [`Self::for_terminal_render`] makes, for a
  /// plain source whose offsets and lines are unchanged by rendering.
  ///
  /// Primary and file-less related ranges are clamped to `source.len()`,
  /// matching `WindowedSource::remap_range`'s clamping in
  /// [`Self::for_terminal_render`], so an out-of-bounds span renders
  /// against the indexed source instead of failing its `read_span`.
  /// Ranges with a file stay untouched for [`SourcedDiagnostic`] to
  /// handle against their own file's text.
  fn for_terminal_render_plain(&self, source: &str) -> Self {
    let mut diagnostic = self.clone();
    diagnostic.code = togi_syntax::escape_terminal_controls(&diagnostic.code);
    diagnostic.message = togi_syntax::escape_terminal_controls(&diagnostic.message);
    diagnostic.hint = diagnostic
      .hint
      .as_deref()
      .map(togi_syntax::escape_terminal_controls);
    for fix in &mut diagnostic.fixes {
      fix.message = togi_syntax::escape_terminal_controls(&fix.message);
    }
    let len = u32::try_from(source.len()).unwrap_or(u32::MAX);
    let clamp =
      |range: TextRange| TextRange::new(range.start().min(len.into()), range.end().min(len.into()));
    if let Some(range) = &mut diagnostic.range {
      *range = clamp(*range);
    }
    for related in &mut diagnostic.related {
      related.message = togi_syntax::escape_terminal_controls(&related.message);
      if related.file().is_none() {
        related.range = clamp(related.range);
      }
    }
    diagnostic
  }

  /// A clone ready for text rendering against `source`: visible text
  /// (code, message, hint, fix and related labels) has terminal
  /// control characters escaped, and the primary range and the related
  /// ranges without a file are remapped into the escaped source returned
  /// alongside. Related ranges with a file stay untouched here so
  /// [`SourcedDiagnostic`] can remap each one against its own escaped
  /// source. The receiver is unchanged (JSON output reads the original
  /// fields, and JSON encoding already escapes controls).
  fn for_terminal_render(&self, source: &str) -> (Self, String) {
    let escaped = togi_syntax::EscapedSource::new(source);
    let mut diagnostic = self.clone();
    diagnostic.code = togi_syntax::escape_terminal_controls(&diagnostic.code);
    diagnostic.message = togi_syntax::escape_terminal_controls(&diagnostic.message);
    diagnostic.hint = diagnostic
      .hint
      .as_deref()
      .map(togi_syntax::escape_terminal_controls);
    for fix in &mut diagnostic.fixes {
      fix.message = togi_syntax::escape_terminal_controls(&fix.message);
    }
    if let Some(range) = &mut diagnostic.range {
      *range = escaped.remap_range(*range);
    }
    for related in &mut diagnostic.related {
      related.message = togi_syntax::escape_terminal_controls(&related.message);
      if related.file().is_none() {
        related.range = escaped.remap_range(related.range);
      }
    }
    // Window long lines around the main-frame spans (see
    // `WindowedSource`): the graphical handler panics padding an
    // underline to a far-right column on a very long line.
    let mut spans: Vec<TextRange> = diagnostic.range.into_iter().collect();
    spans.extend(
      diagnostic
        .related
        .iter()
        .filter(|related| related.file().is_none())
        .map(RelatedLocation::range),
    );
    let windowed = togi_syntax::WindowedSource::new(escaped.text(), &spans);
    if let Some(range) = &mut diagnostic.range {
      *range = windowed.remap_range(*range);
    }
    for related in &mut diagnostic.related {
      if related.file().is_none() {
        related.range = windowed.remap_range(related.range);
      }
    }
    (diagnostic, windowed.text().to_owned())
  }
}

impl PartialEq for Diagnostic {
  fn eq(&self, other: &Self) -> bool {
    self.code == other.code
      && self.message == other.message
      && self.range == other.range
      && self.fixes == other.fixes
      && self.hint == other.hint
      && self.related == other.related
      && self.warning == other.warning
  }
}

impl Eq for Diagnostic {}

impl Hash for Diagnostic {
  fn hash<H: Hasher>(&self, state: &mut H) {
    // Fixes are compared by `Eq` but not hashed (they have no `Hash` impl):
    // equal diagnostics still hash equally, unequal ones may collide.
    self.code.hash(state);
    self.message.hash(state);
    self.range.hash(state);
    self.hint.hash(state);
    self.related.hash(state);
    self.warning.hash(state);
  }
}

impl fmt::Display for Diagnostic {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.message)
  }
}

impl std::error::Error for Diagnostic {}
