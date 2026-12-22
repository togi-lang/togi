use togi_syntax::TextRange;

/// A second location a diagnostic points at, e.g. "first defined here" for a
/// duplicate item.
///
/// A location without a file is in the diagnostic's own file and renders as
/// a labelled span in the main code frame. A location with a file (a
/// package-relative path, the same string as `SourceFile::path`) may point
/// into another file; [`Diagnostic::render_with_sources`] renders it as a
/// nested code frame for that file.
///
/// [`Diagnostic::render_with_sources`]: super::Diagnostic::render_with_sources
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RelatedLocation {
  pub(super) message: String,
  pub(super) file: Option<String>,
  pub(super) range: TextRange,
}

impl RelatedLocation {
  /// A related location in the diagnostic's own file, with a short label
  /// such as `first defined here`.
  #[must_use]
  pub fn new(message: impl Into<String>, range: TextRange) -> Self {
    Self {
      message: message.into(),
      file: None,
      range,
    }
  }

  /// A related location in `file`, a package-relative path such as
  /// `format.tg`. `range` is a byte range in that file's text.
  #[must_use]
  pub fn with_file(message: impl Into<String>, file: impl Into<String>, range: TextRange) -> Self {
    Self {
      message: message.into(),
      file: Some(file.into()),
      range,
    }
  }

  /// The label shown for the related location.
  #[must_use]
  pub fn message(&self) -> &str {
    &self.message
  }

  /// The package-relative path of the file the location is in, or `None`
  /// when it is in the diagnostic's own file.
  #[must_use]
  pub fn file(&self) -> Option<&str> {
    self.file.as_deref()
  }

  /// Where the related location is, as a byte range in its file.
  #[must_use]
  pub const fn range(&self) -> TextRange {
    self.range
  }

  /// Whether the location is in the file at `path` (the diagnostic's own
  /// file when it has no file of its own).
  #[must_use]
  pub(crate) fn is_in(&self, path: &str) -> bool {
    self.file.as_deref().is_none_or(|file| file == path)
  }
}
