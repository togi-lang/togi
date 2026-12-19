//! Codemods and migrations for `.tg` / `.tgx` sources (sumu).
//!
//! A lossless-CST structural codemod engine over `togi_syntax`: every
//! migration parses the source, collects text edits anchored to CST
//! token/node ranges (trivia, comments and string contents are never
//! touched unless a migration explicitly rewrites that token), and
//! splices the edits back into the original source. Text outside an
//! edit range is preserved byte for byte.

pub use grit::{
  GritClause,
  GritConstraint,
  GritConstraintOp,
  GritRule,
  apply_grit_rule,
  parse_grit_rule,
};
/// Re-exported for migration callers.
pub use togi_syntax::FileKind as MigrationFileKind;
use togi_syntax::FileKind;

/// GritQL rewrite rules (`sumu migrate <file>.grit`, ADR-0034).
pub mod grit;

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
/// boundary, for example). Returns the first syntax diagnostic of
/// `output`, rendered against `path`, when `output` has more syntax
/// diagnostics than `source` had; `None` when the migration is safe to
/// write. A source that already had diagnostics may keep them or lose
/// them (the quote migration removes one per string).
#[must_use]
pub fn syntax_regression(path: &str, source: &str, output: &str, kind: FileKind) -> Option<String> {
  let before = togi_syntax::parse(source, kind).diagnostics().len();
  let parsed = togi_syntax::parse(output, kind);
  let after = parsed.diagnostics();
  if after.len() <= before {
    return None;
  }
  after
    .first()
    .map(|diagnostic| diagnostic.render(path, output))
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
    description: "rewrite redundant forwarding closures `x => f(x)` to `f`",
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

mod edit;
mod transforms;

#[cfg(test)]
mod tests;

use edit::finish;
use transforms::{double_quotes_edits, redundant_closure_edits, rename_edits};
