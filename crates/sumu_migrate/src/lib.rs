//! Codemods and migrations for `.tg` / `.tgx` sources (sumu).
//!
//! A lossless-CST structural codemod engine over `togi_syntax`: every
//! migration parses the source, collects text edits anchored to CST
//! token/node ranges (trivia, comments and string contents are never
//! touched unless a migration explicitly rewrites that token), and
//! splices the edits back into the original source. Text outside an
//! edit range is preserved byte for byte.

pub use astgrep_rule::{AstGrepRule, parse_astgrep_rule};
/// Re-exported for migration callers.
pub use togi_syntax::FileKind as MigrationFileKind;
use togi_syntax::{FileKind, TextRange};

/// ast-grep adapter over togi's rowan CST (`ast-grep-core` rules).
pub mod astgrep;
/// ast-grep YAML rewrite rules (`sumu migrate <file>.yaml`, ADR-0040).
pub mod astgrep_rule;
pub mod shadow_bindings;

/// One diagnostic registered by an ast-grep rule match: the
/// interpolated message and the matched source range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleDiagnostic {
  /// The message with `$name` captures substituted.
  pub message: String,
  /// The source range the pattern matched.
  pub range: TextRange,
}

/// The built-in migration applying `@deprecated` replacements; also
/// what bare `sumu migrate <file-or-dir>...` discovers and applies.
pub const DEPRECATED_REPLACEMENTS_NAME: &str = "deprecated-replacements";

/// Crate name.
pub const NAME: &str = "sumu_migrate";

/// Returns the crate name.
#[must_use]
pub const fn name() -> &'static str {
  NAME
}

/// Returns the name of the `togi_syntax` dependency.
#[must_use]
pub const fn togi_syntax_name() -> &'static str {
  togi_syntax::name()
}

/// Returns the name of the `togi_db` dependency.
#[must_use]
pub const fn togi_db_name() -> &'static str {
  togi_db::name()
}

/// Options for migrations that take parameters (rename).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrationOptions {
  /// For `rename-ident`: the identifier to rename.
  pub from: Option<String>,
  /// For `rename-ident`: the replacement identifier.
  pub to: Option<String>,
}

/// The outcome of applying a migration to one source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationResult {
  /// Whether the output differs from the input.
  pub changed: bool,
  /// The migrated source (equal to the input when nothing changed).
  pub output: String,
  /// The number of text edits applied.
  pub edits: usize,
}

/// Checks that a migration did not break the syntax of `source`.
///
/// Rewrites work on text and tokens, so a rule can produce code that no
/// longer parses (a metavariable that captured across a statement
/// boundary, for example). Returns the first *new* syntax diagnostic
/// of `output`, rendered against `path`; `None` when the migration is
/// safe to write. "New" is by diagnostic multiset (stable code +
/// message, position ignored): every diagnostic in `output` must be
/// matched by one of the same kind in `source`. Comparing counts
/// would let a migration that removes N diagnostics (the quote
/// migration removes one per string) silently introduce up to N new
/// ones — the `#76` case of two quote diagnostics becoming one
/// invalid-unicode-escape diagnostic. A source that already had
/// diagnostics may keep or lose them, but never gain different ones.
#[must_use]
pub fn syntax_regression(path: &str, source: &str, output: &str, kind: FileKind) -> Option<String> {
  use std::collections::BTreeMap;
  let mut remaining: BTreeMap<(String, String), usize> = BTreeMap::new();
  for diagnostic in togi_syntax::parse(source, kind).diagnostics() {
    *remaining
      .entry((
        diagnostic.code().to_owned(),
        diagnostic.message().to_owned(),
      ))
      .or_default() += 1;
  }
  for diagnostic in togi_syntax::parse(output, kind).diagnostics() {
    let key = (
      diagnostic.code().to_owned(),
      diagnostic.message().to_owned(),
    );
    match remaining.get_mut(&key) {
      Some(count) if *count > 0 => *count -= 1,
      _ => return Some(diagnostic.render(path, output)),
    }
  }
  None
}

/// A built-in migration descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
  /// The migration name (`sumu migrate <name>`).
  pub name: &'static str,
  /// One-line description for `sumu migrate --list` / `--help`.
  pub description: &'static str,
}

impl Migration {
  /// Applies this migration with default options.
  #[must_use]
  pub fn apply(&self, source: &str, kind: FileKind) -> MigrationResult {
    self.apply_with_options(source, kind, &MigrationOptions::default())
  }

  /// Applies this migration with explicit options.
  #[must_use]
  pub fn apply_with_options(
    &self,
    source: &str,
    kind: FileKind,
    options: &MigrationOptions,
  ) -> MigrationResult {
    let edits = match self.name {
      "double-quotes-to-single" => double_quotes_edits(source, kind),
      "rename-ident" => rename_edits(source, kind, options),
      "remove-redundant-closure" => redundant_closure_edits(source, kind),
      DEPRECATED_REPLACEMENTS_NAME => deprecated::deprecated_replacements_edits(source, kind),
      _ => Vec::new(),
    };
    finish(source, edits)
  }
}

/// The built-in migrations, in `--list` order.
pub const MIGRATIONS: &[Migration] = &[
  Migration {
    name: "double-quotes-to-single",
    description: "rewrite double-quoted string literals to single-quoted togi strings",
  },
  Migration {
    name: "rename-ident",
    description: "rename an identifier (requires --from <old> --to <new>; alias: rename)",
  },
  Migration {
    name: "remove-redundant-closure",
    description: "rewrite redundant forwarding closures `x => f(x)` to a proven one-parameter \
                  togi `f` (other callees are refused)",
  },
  Migration {
    name: DEPRECATED_REPLACEMENTS_NAME,
    description: "rewrite calls to `@deprecated` functions to the replacement named in their \
                  TSDoc; bare `sumu migrate <file-or-dir>...` applies this",
  },
];

/// The available built-in migrations.
#[must_use]
pub fn available_migrations() -> Vec<Migration> {
  MIGRATIONS.to_vec()
}

/// Finds a built-in migration by name (`rename` aliases `rename-ident`).
#[must_use]
pub fn migration_by_name(name: &str) -> Option<Migration> {
  let canonical = if name == "rename" {
    "rename-ident"
  } else {
    name
  };
  MIGRATIONS.iter().copied().find(|m| m.name == canonical)
}

/// Applies the named migration with default options; `None` if unknown.
#[must_use]
pub fn apply_migration(name: &str, source: &str, kind: FileKind) -> Option<MigrationResult> {
  migration_by_name(name).map(|m| m.apply(source, kind))
}

/// Applies the `deprecated-replacements` migration to a whole
/// same-package source set at once.
///
/// `sources` are (path, text, kind) triples whose paths are the
/// package-relative paths relative import specifiers resolve
/// against, and the results align with them. Besides each file's
/// own same-file rewrites, a name imported from another module in
/// the set whose declaration is `@deprecated` with an exported
/// plain replacement rewrites its import specifier and call sites
/// in the importing file. Modules outside the set (other packages,
/// bare specifiers) never resolve.
#[must_use]
pub fn apply_deprecated_replacements_package(
  sources: &[(String, String, FileKind)],
) -> Vec<MigrationResult> {
  deprecated::deprecated_replacements_edits_package(sources)
    .into_iter()
    .zip(sources)
    .map(|(edits, (_, source, _))| finish(source, edits))
    .collect()
}

/// Applies the named migration with explicit options; `None` if unknown.
#[must_use]
pub fn apply_migration_with_options(
  name: &str,
  source: &str,
  kind: FileKind,
  options: &MigrationOptions,
) -> Option<MigrationResult> {
  migration_by_name(name).map(|m| m.apply_with_options(source, kind, options))
}

// Edit plumbing

mod deprecated;
mod edit;
mod transforms;

#[cfg(test)]
mod tests;

use edit::finish;
use transforms::{double_quotes_edits, redundant_closure_edits, rename_edits};
