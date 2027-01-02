//! The shared salsa database every compiler stage after parsing runs on
//! (ADR-0035): the inputs, the database itself, the `parse` query and the one
//! diagnostic type all stages share.
//!
//! Later stages define their queries against [`Db`]: `togi_hir` owns lowering
//! and name resolution, `togi_codegen` owns JavaScript emission. The CLI runs
//! the same queries once; the LSP will keep one database alive between edits.

pub mod diagnostic;
pub mod dts_surface;
pub mod dts_tags;
pub mod external;
pub mod manifest;

use togi_syntax::AstNode as _;

pub use crate::{
  diagnostic::{
    AMBIGUOUS_OPERATION_CODE,
    AMBIGUOUS_VARIANT_CODE,
    ARRAY_PATTERN_ON_TUPLE_CODE,
    ASSIGN_TO_IMMUTABLE_CODE,
    CONSTRUCTOR_SPREAD_CODE,
    CYCLIC_ALIAS_CODE,
    DEPTH_EXCEEDED_CODE,
    DUPLICATE_ITEM_CODE,
    Diagnostic,
    EFFECT_MISMATCH_CODE,
    EFFECT_NAME_CLASH_CODE,
    EXCESS_FIELD_CODE,
    EXPORT_STAR_CLASH_CODE,
    HABIT_AS_CAST_CODE,
    HABIT_NEW_COLLECTION_CODE,
    IMPORT_CYCLE_CODE,
    INT_EXPECTED_CODE,
    INVALID_METHOD_RECEIVER_CODE,
    MISSING_ANNOTATION_CODE,
    MISSING_AWAIT_CODE,
    MISSING_EFFECTS_CODE,
    MISSING_EXPORT_CODE,
    MISSING_EXTENSION_CODE,
    MISSING_HANDLER_CLAUSE_CODE,
    MISSING_RETURN_TYPE_CODE,
    MULTILINE_INDENT_CODE,
    MULTIPLE_CAPTURES_CODE,
    MUTABLE_CAPTURE_CODE,
    NEEDLESS_AWAIT_CODE,
    NEEDS_TYPE_ANNOTATION_CODE,
    NEVER_CALL_CODE,
    NEW_CONSTRUCTOR_CODE,
    NO_FIELD_CODE,
    NO_METHOD_CODE,
    NON_EXHAUSTIVE_MATCH_CODE,
    NOT_CALLABLE_CODE,
    OR_PATTERN_CODE,
    PATTERN_FIELD_CODE,
    POSITIONAL_AFTER_NAMED_CODE,
    RECURSIVE_INFERENCE_CODE,
    REFERENCE_KEY_CODE,
    REFUTABLE_PARAMETER_CODE,
    RETURN_EFFECT_VAR_CODE,
    RelatedLocation,
    TAG_FIELD_CLASH_CODE,
    TERMINATION_CODE,
    TUPLE_INDEX_CODE,
    TYPE_MISMATCH_CODE,
    UNHANDLED_EFFECT_CODE,
    UNKNOWN_VARIANT_CODE,
    UNNAMED_CONSTRUCTION_CODE,
    UNNAMED_FIELD_CODE,
    UNREACHABLE_ARM_CODE,
    UNRESOLVED_MODULE_CODE,
    UNRESOLVED_NAME_CODE,
    UNRESOLVED_TYPE_CODE,
    UNSUPPORTED_CODE,
  },
  external::{external_is_file, external_text},
};

/// The salsa database trait every query takes. Stages add queries against
/// `&dyn Db`; only [`Database`] (and future embedding types) implement it.
#[salsa::db]
pub trait Db: salsa::Database {}

/// The concrete database: salsa storage and nothing else.
#[salsa::db]
#[derive(Clone, Default)]
pub struct Database {
  storage: salsa::Storage<Self>,
}

#[salsa::db]
impl Db for Database {}

#[salsa::db]
impl salsa::Database for Database {}

/// The salsa input types.
// Salsa-generated constructors/setters have no docs; field docs document them.
#[allow(missing_docs)]
pub mod inputs;

pub use crate::inputs::{Package, SourceFile};

/// The result of parsing one file: the lossless tree root plus its syntax
/// diagnostics, already wrapped in the shared [`Diagnostic`] type.
///
/// A raw [`togi_syntax::Parse`] cannot cross salsa's thread boundary (its
/// rowan node is an `Rc`-like handle), so the tree is stored as a
/// [`biome_rowan::SendNode`] and rebuilt on each access. Rebuilding is cheap:
/// the green tree is shared, only cursor handles are recreated.
#[derive(Debug, Clone)]
pub struct ParsedFile {
  root: biome_rowan::SendNode,
  diagnostics: Vec<Diagnostic>,
}

impl ParsedFile {
  /// The syntax tree root, rebuilt from the stored sendable handle.
  ///
  /// # Panics
  ///
  /// Never in practice: the handle is only built from a togi root node, and
  /// this downcasts it back to the same language.
  #[must_use]
  pub fn syntax(&self) -> togi_syntax::TogiSyntaxNode {
    self
      .root
      .clone()
      .into_node()
      .expect("the parser only produces a togi root node")
  }

  /// The typed root of the tree, if the root cast to a module.
  ///
  /// The parser wraps input whose root holds slots the module node cannot
  /// (a leading byte-order mark today) in a bogus root; callers must treat
  /// `None` as an empty module rather than panic. The `parse` query
  /// sanitizes the known case, so this is belt and braces.
  #[must_use]
  pub fn module(&self) -> Option<togi_syntax::TogiModule> {
    togi_syntax::TogiModule::cast(self.syntax())
  }

  /// Problems found while parsing, as shared diagnostics, in source order.
  #[must_use]
  pub fn diagnostics(&self) -> &[Diagnostic] {
    &self.diagnostics
  }

  /// Whether any problem was found.
  #[must_use]
  pub const fn has_errors(&self) -> bool {
    !self.diagnostics.is_empty()
  }
}

/// Parses a source file into the lossless CST. Never fails: broken input
/// yields bogus nodes and syntax diagnostics on the returned [`ParsedFile`].
///
/// `no_eq` because a CST is compared by identity, not value; a re-parse after
/// a text change always counts as changed, which is what downstream queries
/// want anyway.
#[salsa::tracked(returns(clone), no_eq)]
pub fn parse(db: &dyn Db, file: SourceFile) -> ParsedFile {
  let parsed = togi_syntax::parse(file.text(db), file.kind(db));
  let root = parsed
    .syntax()
    .as_send()
    .expect("the parser only produces a root node");
  let diagnostics = parsed
    .diagnostics()
    .iter()
    .map(Diagnostic::from_syntax)
    .collect();
  ParsedFile { root, diagnostics }
}

/// The file of `package` whose package-relative path equals `path`, if
/// the package has one. Module resolution looks every relative `.tg`
/// specifier up through this query, so an edit to one file never re-runs
/// the lookup for another: the package input itself is unchanged by a
/// text edit.
#[salsa::tracked(returns(clone))]
#[allow(
  clippy::needless_pass_by_value,
  reason = "salsa tracked queries take owned arguments"
)]
pub fn package_file(db: &dyn Db, package: Package, path: String) -> Option<SourceFile> {
  package
    .files(db)
    .iter()
    .find(|file| file.path(db) == path.as_str())
    .copied()
}

/// Crate name.
pub const NAME: &str = "togi_db";

/// Returns the crate name.
#[must_use]
pub const fn name() -> &'static str {
  NAME
}

#[cfg(test)]
mod tests {
  use togi_syntax::FileKind;

  use super::{Database, Diagnostic, SourceFile, parse};

  #[test]
  fn name_is_stable() {
    assert_eq!(super::name(), "togi_db");
  }

  #[test]
  fn parse_query_parses_the_input() {
    let db = Database::default();
    let file = SourceFile::new(
      &db,
      "hello.tg".to_owned(),
      "fn greet(name) = name\n".to_owned(),
      FileKind::Tg,
    );
    let parsed = parse(&db, file);
    assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
    assert_eq!(parsed.syntax().to_string(), "fn greet(name) = name\n");
  }

  #[test]
  fn unsupported_diagnostic_renders_its_code_and_range() {
    let source = "fn f(x) = x + 1\n";
    let range = togi_syntax::TextRange::new(
      togi_syntax::TextSize::from(10),
      togi_syntax::TextSize::from(15),
    );
    let diagnostic = Diagnostic::unsupported("not supported yet: binary expressions", range);
    let rendered = diagnostic.render("f.tg", source);
    assert_eq!(diagnostic.code(), "togi/unsupported");
    assert!(rendered.contains("togi/unsupported"), "{rendered}");
    assert!(
      rendered.contains("not supported yet: binary expressions"),
      "{rendered}"
    );
    assert!(rendered.contains("f.tg:1:"), "{rendered}");
  }

  #[test]
  fn related_location_renders_in_the_same_snippet() {
    let source = "fn a() = 1\nfn a() = 2\n";
    let second = togi_syntax::TextRange::new(
      togi_syntax::TextSize::from(14),
      togi_syntax::TextSize::from(15),
    );
    let first = togi_syntax::TextRange::new(
      togi_syntax::TextSize::from(3),
      togi_syntax::TextSize::from(4),
    );
    let diagnostic = Diagnostic::new("togi/duplicate-item", "duplicate item name `a`", second)
      .with_related("first defined here", first);
    let rendered = diagnostic.render("f.tg", source);
    assert!(
      rendered.contains("first defined here"),
      "related label missing:\n{rendered}"
    );
    assert!(rendered.matches("fn a()").count() >= 2, "{rendered}");
    assert_eq!(diagnostic.related().len(), 1);
    assert_eq!(diagnostic.related()[0].range(), first);
  }

  #[test]
  fn hint_renders_as_advice_and_round_trips() {
    let source = "fn f(x) = x\n";
    let range = togi_syntax::TextRange::new(
      togi_syntax::TextSize::from(5),
      togi_syntax::TextSize::from(6),
    );
    let diagnostic =
      Diagnostic::new("togi/unsupported", "bad x", range).with_hint("rename `x` to `y`");
    assert_eq!(diagnostic.hint(), Some("rename `x` to `y`"));
    let rendered = diagnostic.render("f.tg", source);
    assert!(rendered.contains("rename `x` to `y`"), "{rendered}");
  }

  #[test]
  fn parse_query_handles_a_leading_bom() {
    let db = Database::default();
    let file = SourceFile::new(
      &db,
      "bom.tg".to_owned(),
      "\u{feff}fn bom() = 1\n".to_owned(),
      FileKind::Tg,
    );
    let parsed = parse(&db, file);
    assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
    assert!(parsed.module().is_some());
  }

  #[test]
  fn syntax_diagnostic_renders_like_togi_parse() {
    let source = "fn broken(\n";
    let parsed = togi_syntax::parse(source, FileKind::Tg);
    assert!(parsed.has_errors());
    let syntax = &parsed.diagnostics()[0];
    let shared = Diagnostic::from_syntax(syntax);
    assert_eq!(shared.render("b.tg", source), syntax.render("b.tg", source));
  }

  #[test]
  fn render_escapes_terminal_controls_in_source_message_and_labels() {
    // ESC/BEL bytes on the diagnosed line, plus ESC in the message,
    // hint, and a related label: none may reach the terminal raw.
    let source = "let x = '\u{1b}]0;pwned\u{7}'\n";
    let range = togi_syntax::TextRange::new(9_u32.into(), 10_u32.into());
    let diagnostic = Diagnostic::new("togi/unsupported", "bad \u{1b}]8;;evil\u{1b}\\ here", range)
      .with_hint("try \u{7} instead")
      .with_related("first \u{1b} here", range);
    let rendered = diagnostic.render("f\u{1b}.tg", source);
    assert!(
      !rendered.as_bytes().contains(&0x1b),
      "raw ESC in rendered diagnostic:\n{rendered}"
    );
    assert!(
      !rendered.as_bytes().contains(&0x07),
      "raw BEL in rendered diagnostic:\n{rendered}"
    );
    assert!(
      rendered.contains("\\u{1b}]0;pwned\\u{7}"),
      "source frame must show the payload escaped:\n{rendered}"
    );
    assert!(
      rendered.contains("bad \\u{1b}]8;;evil\\u{1b}\\ here"),
      "message must be escaped:\n{rendered}"
    );
    assert!(
      rendered.contains("try \\u{7} instead") && rendered.contains("first \\u{1b} here"),
      "hint and related label must be escaped:\n{rendered}"
    );
    assert!(
      rendered.contains("f\\u{1b}.tg"),
      "path must be escaped:\n{rendered}"
    );
    // The stored diagnostic keeps its raw fields (JSON encodes them).
    assert_eq!(diagnostic.message(), "bad \u{1b}]8;;evil\u{1b}\\ here");
    assert_eq!(diagnostic.hint(), Some("try \u{7} instead"));
  }
}
