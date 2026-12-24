//! Linter for `.tg` / `.tgx` sources (sumu).
//!
//! Rules (ADR-0002, ADR-0022, ADR-0031):
//!
//! - `sumu/naming`: `camelCase` for value/function/parameter/local bindings,
//!   `PascalCase` for types, enum variants and JSX components. Names starting
//!   with `_` and `self` are ignored.
//! - `sumu/unused-binding`: an unused local `let` binding not prefixed
//!   with `_`.
//! - `sumu/unused-import`: an imported name never referenced in the module.
//! - `sumu/unnecessary-mut`: a `let mut` binding that is neither
//!   reassigned nor mutated in place via a mutating collection method
//!   (`push`, `pop`, `sort`, `set`, ... — ADR-0006/0024 requires `mut` for
//!   those, e.g. `let mut arr = []; arr.push(1)` is legitimate).
//! - `sumu/pedantic-copy`: an aliasing copy of a collection/record
//!   binding (`let ys = xs`) whose source is still used afterwards
//!   (ADR-0006/0024); a copy whose source is dead afterwards is
//!   silent.
//! - `sumu/architecture`: violations of `togi.rules` from the nearest
//!   `package.json` (`denyImports` / `denyEffects`), reported as errors.
//! - `sumu/no-unwrap`: `.unwrap()`, `.expect(...)` or `panic(...)` outside
//!   `#[test]` functions.
//! - `sumu/swallowed-error`: `<expr>.try.unwrapOr(...)`, or an `Err(_)`
//!   arm (or an `Err(name)` arm that never uses `name`).
//! - `sumu/wildcard-match`: a bare `_` arm in a match whose sibling arms
//!   are variant patterns (literal/range matches are skipped).
//! - `sumu/empty-test`: a `#[test]` function with no `inspect`, `assert`,
//!   `assertEq` or `panic` call (parameterized property tests are exempt).
//! - `sumu/suspicious-op`: a binary operator whose two operands are the
//!   same identifier/member/index expression (`a.x == a.x`).
//! - `sumu/redundant-closure`: a single-parameter closure `x => f(x)` that
//!   only forwards its parameter to `f`.
//! - `sumu/unused-must-use`: a discarded `.try` / `Ok(...)` / `Err(...)` /
//!   `Some(...)` expression statement (not a block's tail expression).
//! - `sumu/placeholder-reason`: an `#[allow(...)]` whose `reason:` is a
//!   placeholder (`TODO`, `FIXME`, `...`, ...) instead of a concrete reason.
//! - `sumu/invalid-allow`: an `#[allow(...)]` naming no rule code;
//!   name explicit codes, or `all` to suppress everything.
//! - `sumu/unproven-contract`: a `#[requires]` / `#[ensures]` /
//!   `#[invariant]` clause the verification receipt (ADR-0029) does
//!   not report as proven; it stays runtime-guarded.
//! - `sumu/tsdoc-param`: a typed `@param {type}` tag, an `@param`
//!   naming no parameter (or duplicated), or a documented parameter
//!   with no matching `@param` tag (ADR-0010).
//! - `sumu/tsdoc-deprecated`: a call to an `@deprecated`-documented
//!   function, naming the replacement when the tag gives one.
//! - `sumu/tsdoc-throws`: a bare call to an `@throws`-documented
//!   function (ADR-0013); `.try` / `?` handling is clean.
//! - `sumu/dead-code`: an export of a module unreachable from the
//!   package roots (`package.json` `exports` + `bin`) over
//!   intra-package imports/re-exports (ADR-0031).
//! - `sumu/barrel-reexport`: a pedantic warning at a plain
//!   `export * from '…'` barrel whose target another module also
//!   imports directly (ADR-0031).
//! - Project ast-grep rules: `.yaml` / `.yml` files listed in
//!   `togi.lint.rules` of the nearest `package.json`, whose matches
//!   report under their configured code (default
//!   `custom/<file stem>`, error severity).
//!
//! A diagnostic can be suppressed with
//! `#[allow(<rule>, reason: '...')]` on the enclosing item; a non-empty
//! `reason:` is required (ADR-0002), in particular for error rules.
//!
//! Analysis is syntax-based on the lossless CST from `togi_syntax` via
//! the shared `togi_db` database; name uses are approximated by path and
//! type-name references in the same file, which is enough for these rules.
//! The one exception is `sumu/unproven-contract`, which reads the
//! `togi_verify` receipt (computed once per lint batch, and only
//! when a file in the batch carries contract clauses) so its
//! verdict is the solver's, not a syntax guess.

use togi_syntax::{AstNode as _, TextRange};

/// Crate name.
pub const NAME: &str = "sumu_lint";

/// The `sumu/naming` rule code (ADR-0022).
pub const NAMING_CODE: &str = "sumu/naming";
/// The `sumu/unused-binding` rule code.
pub const UNUSED_BINDING_CODE: &str = "sumu/unused-binding";
/// The `sumu/unused-import` rule code.
pub const UNUSED_IMPORT_CODE: &str = "sumu/unused-import";
/// The `sumu/unnecessary-mut` rule code.
pub const UNNECESSARY_MUT_CODE: &str = "sumu/unnecessary-mut";
/// The `sumu/pedantic-copy` rule code (ADR-0006/0024).
pub const PEDANTIC_COPY_CODE: &str = "sumu/pedantic-copy";
/// The `sumu/architecture` rule code (ADR-0031).
pub const ARCHITECTURE_CODE: &str = "sumu/architecture";
/// The `sumu/no-unwrap` rule code.
pub const NO_UNWRAP_CODE: &str = "sumu/no-unwrap";
/// The `sumu/swallowed-error` rule code.
pub const SWALLOWED_ERROR_CODE: &str = "sumu/swallowed-error";
/// The `sumu/wildcard-match` rule code.
pub const WILDCARD_MATCH_CODE: &str = "sumu/wildcard-match";
/// The `sumu/empty-test` rule code.
pub const EMPTY_TEST_CODE: &str = "sumu/empty-test";
/// The `sumu/suspicious-op` rule code.
pub const SUSPICIOUS_OP_CODE: &str = "sumu/suspicious-op";
/// The `sumu/redundant-closure` rule code.
pub const REDUNDANT_CLOSURE_CODE: &str = "sumu/redundant-closure";
/// The `sumu/unused-must-use` rule code.
pub const UNUSED_MUST_USE_CODE: &str = "sumu/unused-must-use";
/// The `sumu/placeholder-reason` rule code (ADR-0002 reason hygiene).
pub const PLACEHOLDER_REASON_CODE: &str = "sumu/placeholder-reason";
/// The `sumu/invalid-allow` rule code: an `#[allow(...)]` naming no
/// rule code (and not the explicit `all`).
pub const INVALID_ALLOW_CODE: &str = "sumu/invalid-allow";
/// The `sumu/unproven-contract` rule code (ADR-0029 pedantic lint).
pub const UNPROVEN_CONTRACT_CODE: &str = "sumu/unproven-contract";
/// The `sumu/tsdoc-param` rule code (ADR-0010).
pub const TSDOC_PARAM_CODE: &str = "sumu/tsdoc-param";
/// The `sumu/tsdoc-deprecated` rule code (ADR-0010).
pub const DEPRECATED_CODE: &str = "sumu/tsdoc-deprecated";
/// The `sumu/tsdoc-throws` rule code (ADR-0013).
pub const TSDOC_THROWS_CODE: &str = "sumu/tsdoc-throws";
/// The `sumu/dead-code` rule code (ADR-0031): exports unreachable
/// from the package roots.
pub const DEAD_CODE_CODE: &str = "sumu/dead-code";
/// The `sumu/barrel-reexport` rule code (ADR-0031): a pedantic
/// barrel `export *` bypassed by direct imports of its target.
pub const BARREL_REEXPORT_CODE: &str = "sumu/barrel-reexport";
/// The `sumu/ast-grep-rule` code: a project ast-grep rule file
/// listed in `package.json` could not be read or parsed. Reported
/// as an error on every linted file rather than silently dropped.
pub const AST_GREP_RULE_CODE: &str = "sumu/ast-grep-rule";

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

/// How serious a lint diagnostic is. Architecture violations are errors;
/// every other rule is a warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
  /// A warning: reported, but `sumu lint` only fails on it with
  /// `--deny-warnings`.
  Warning,
  /// An error: `sumu lint` fails, and suppressing it needs a reason.
  Error,
}

impl Severity {
  /// The lowercase spelling used in `--json` output and human output.
  #[must_use]
  pub const fn as_str(self) -> &'static str {
    match self {
      Self::Warning => "warning",
      Self::Error => "error",
    }
  }
}

impl std::fmt::Display for Severity {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.as_str())
  }
}

/// One lint finding.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LintDiagnostic {
  /// The rule code, e.g. `sumu/naming` or a project ast-grep rule's
  /// `custom/<stem>` (or its declared `code`).
  pub code: String,
  /// Whether this is a warning or an error.
  pub severity: Severity,
  /// What is wrong, without location or code.
  pub message: String,
  /// Where in the file the problem is.
  pub range: TextRange,
  /// An optional hint, e.g. the suggested spelling or shape.
  pub hint: Option<String>,
}

impl LintDiagnostic {
  /// Builds a diagnostic.
  #[must_use]
  pub fn new(
    code: impl Into<String>,
    severity: Severity,
    message: impl Into<String>,
    range: TextRange,
  ) -> Self {
    Self {
      code: code.into(),
      severity,
      message: message.into(),
      range,
      hint: None,
    }
  }

  /// Adds a hint, for example a suggested new name.
  #[must_use]
  pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
    self.hint = Some(hint.into());
    self
  }

  /// The rule code, e.g. `sumu/naming`.
  #[must_use]
  pub fn code(&self) -> &str {
    &self.code
  }

  /// Whether this is a warning or an error.
  #[must_use]
  pub const fn severity(&self) -> Severity {
    self.severity
  }

  /// What is wrong, without location or code.
  #[must_use]
  pub fn message(&self) -> &str {
    &self.message
  }

  /// Where in the file the problem is.
  #[must_use]
  pub const fn range(&self) -> TextRange {
    self.range
  }

  /// The optional hint.
  #[must_use]
  pub fn hint(&self) -> Option<&str> {
    self.hint.as_deref()
  }

  /// The shared compiler diagnostic for this finding, so lint results
  /// render, serialize (JSON `related`/`fixes`) and publish (LSP
  /// `relatedInformation`) exactly like compiler diagnostics.
  #[must_use]
  pub fn into_diagnostic(self) -> togi_db::Diagnostic {
    let diagnostic = match self.severity {
      Severity::Warning => togi_db::Diagnostic::warning(self.code, self.message, self.range),
      Severity::Error => togi_db::Diagnostic::new(self.code, self.message, self.range),
    };
    match self.hint {
      Some(hint) => diagnostic.with_hint(hint),
      None => diagnostic,
    }
  }
}

/// One architecture rule from `togi.rules` in `package.json` (ADR-0031):
/// files matching `files` may not import `deny_imports` or use
/// `deny_effects`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ArchitectureRule {
  /// Glob for the files the rule applies to, e.g. `src/domain/**`.
  pub files: String,
  /// Forbidden import specifiers or globs, e.g. `react` or `src/ui/**`.
  pub deny_imports: Vec<String>,
  /// Forbidden effect names, e.g. `Js` or `Async`.
  pub deny_effects: Vec<String>,
}

impl ArchitectureRule {
  /// Builds a rule from its three parts.
  #[must_use]
  pub fn new(
    files: impl Into<String>,
    deny_imports: Vec<String>,
    deny_effects: Vec<String>,
  ) -> Self {
    Self {
      files: files.into(),
      deny_imports,
      deny_effects,
    }
  }
}

/// Linter settings.
#[derive(Debug, Clone, Default)]
pub struct LintConfig {
  /// Architecture rules; when empty, the nearest `package.json` above the
  /// file (when it is on disk under `package.root`) is consulted.
  pub architecture_rules: Vec<ArchitectureRule>,
  /// Project ast-grep rules; when empty, `togi.lint.rules` of the nearest
  /// `package.json` above the file is consulted the same way.
  pub ast_grep_rules: Vec<AstGrepRuleConfig>,
}

/// One project ast-grep lint rule: a `.yaml` / `.yml` file whose
/// matches become diagnostics under `code`.
#[derive(Debug, Clone)]
pub struct AstGrepRuleConfig {
  /// The diagnostic code, e.g. `custom/no-panic`.
  pub code: String,
  /// The severity findings are reported at (errors by default).
  pub severity: Severity,
  /// The parsed rule.
  pub rule: sumu_migrate::AstGrepRule,
}

/// Lints one file against every rule.
///
/// `package` and `file` are the salsa inputs in `db`; the returned
/// diagnostics are in source order. This is [`lint_files`] over a
/// single file: the verification receipt behind
/// `sumu/unproven-contract` is computed once per call, so batch
/// callers should prefer [`lint_files`] to share one receipt (and
/// one solver run) across every file instead of re-verifying the
/// package per file.
#[must_use]
pub fn lint_file(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  config: &LintConfig,
) -> Vec<LintDiagnostic> {
  lint_files(db, package, &[file], config)
    .into_iter()
    .next()
    .map_or_else(Vec::new, |(_, diagnostics)| diagnostics)
}

/// Lints `files` against every rule, in input order, sharing one
/// verification receipt across the batch.
///
/// The receipt (`togi_verify::verify_package`, which spawns the SMT
/// solver and re-runs package diagnostics) is computed at most once
/// — and only when at least one file in the batch carries a contract
/// clause — instead of once per contract file, which made linting
/// `N` contract files cost `N` full verifications. Each file's
/// diagnostics are exactly what [`lint_file`] would return for it.
#[must_use]
pub fn lint_files(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[togi_db::SourceFile],
  config: &LintConfig,
) -> Vec<(togi_db::SourceFile, Vec<LintDiagnostic>)> {
  let pairs: Vec<(togi_db::SourceFile, LintConfig)> =
    files.iter().map(|&file| (file, config.clone())).collect();
  lint_files_with_configs(db, package, &pairs)
}

/// Like [`lint_files`], but per file.
///
/// Each file carries its own [`LintConfig`] (architecture/ast-grep
/// rules are resolved per file path by some callers). The
/// verification receipt is still shared across the batch. Results
/// are in input order.
#[must_use]
pub fn lint_files_with_configs(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[(togi_db::SourceFile, LintConfig)],
) -> Vec<(togi_db::SourceFile, Vec<LintDiagnostic>)> {
  let receipt = files
    .iter()
    .any(|&(file, _)| has_contract_attributes(db, file));
  let receipt = receipt.then(|| togi_verify::verify_package(db, package, None));
  // The workspace rules (`sumu/dead-code`, `sumu/barrel-reexport`)
  // are computed once from the whole package, like the receipt.
  let mut workspace = rules::workspace::workspace_diagnostics(db, package);
  // The cross-file `@deprecated` registry (`sumu/tsdoc-deprecated`
  // through an import binding) is likewise computed once.
  let mut imported_deprecated = rules::tsdoc::package_imported_deprecated(db, package);
  files
    .iter()
    .map(|(file, config)| {
      let file_workspace = workspace.remove(file.path(db)).unwrap_or_default();
      let file_imported = imported_deprecated
        .remove(file.path(db))
        .unwrap_or_default();
      (
        *file,
        lint_file_with_receipt(
          db,
          package,
          *file,
          config,
          receipt.as_ref(),
          file_workspace,
          &file_imported,
        ),
      )
    })
    .collect()
}

fn lint_file_with_receipt(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  config: &LintConfig,
  receipt: Option<&togi_verify::VerificationReceipt>,
  workspace: Vec<LintDiagnostic>,
  imported_deprecated: &rules::tsdoc::ImportedDeprecated,
) -> Vec<LintDiagnostic> {
  let parsed = togi_db::parse(db, file);
  let Some(module) = parsed.module() else {
    return Vec::new();
  };
  let root = module.syntax().clone();
  let file_path = file.path(db).to_owned();
  let (rules, config_errors) = if config.architecture_rules.is_empty() {
    let load = architecture_config_for_db_file(package.root(db), &file_path);
    (load.rules, load.errors)
  } else {
    (
      config.architecture_rules.clone(),
      rules::architecture::architecture_rule_glob_errors(&config.architecture_rules),
    )
  };
  let (ast_grep_rules, ast_grep_rule_errors) = if config.ast_grep_rules.is_empty() {
    let load = ast_grep_rule_set_for_db_file(package.root(db), &file_path);
    (load.rules, load.errors)
  } else {
    (config.ast_grep_rules.clone(), Vec::new())
  };
  let mut state = State {
    allows: collect_allows(&root),
    references: Vec::new(),
    assignments: Vec::new(),
    mutating_calls: Vec::new(),
    effects: Vec::new(),
    imports: Vec::new(),
    diagnostics: Vec::new(),
  };
  collect_usages(&root, &mut state);
  check_placeholder_reasons(&mut state);
  check_unused_must_use(&root, &mut state);
  check_naming(&root, &mut state);
  check_unused_bindings(&root, &mut state);
  check_pedantic_copies(db, package, &root, &mut state);
  check_unused_imports(&root, &mut state);
  // Configuration problems fail closed: a package.json that could
  // not be honoured is named on every linted file rather than
  // silently disabling the architecture rules. Reported directly
  // (not through `#[allow]`): a broken config cannot be suppressed.
  for error in &config_errors {
    state.diagnostics.push(
      LintDiagnostic::new(
        ARCHITECTURE_CODE,
        Severity::Error,
        error.clone(),
        togi_syntax::TextRange::new(
          togi_syntax::TextSize::from(0),
          togi_syntax::TextSize::from(0),
        ),
      )
      .with_hint("fix the architecture configuration in package.json"),
    );
  }
  // Same fail-closed treatment for project ast-grep rule files
  // that could not be read or parsed.
  for error in &ast_grep_rule_errors {
    state.diagnostics.push(
      LintDiagnostic::new(
        AST_GREP_RULE_CODE,
        Severity::Error,
        error.clone(),
        togi_syntax::TextRange::new(
          togi_syntax::TextSize::from(0),
          togi_syntax::TextSize::from(0),
        ),
      )
      .with_hint("fix the ast-grep rule file listed in package.json"),
    );
  }
  check_architecture(db, package, file, &root, &file_path, &rules, &mut state);
  check_unproven_contracts(db, receipt, file, &root, &mut state);
  check_tsdoc(&root, imported_deprecated, &mut state);
  for diagnostic in workspace {
    state.push(diagnostic);
  }
  check_anti_slop(&root, &mut state);
  check_ast_grep_rules(db, file, &ast_grep_rules, &mut state);
  state.diagnostics.sort_by(|a, b| {
    (u32::from(a.range.start()), &a.code, &a.message).cmp(&(
      u32::from(b.range.start()),
      &b.code,
      &b.message,
    ))
  });
  state.diagnostics.dedup();
  state.diagnostics
}

mod allow;
mod json;
mod rules;

use allow::{State, check_placeholder_reasons, collect_allows};
use rules::{
  anti_slop::{check_anti_slop, check_unused_must_use},
  architecture::{architecture_config_for_db_file, check_architecture},
  astgrep::{ast_grep_rule_set_for_db_file, check_ast_grep_rules},
  contracts::{check_unproven_contracts, has_contract_attributes},
  naming::check_naming,
  pedantic_copy::check_pedantic_copies,
  tsdoc::check_tsdoc,
  unused::{check_unused_bindings, check_unused_imports, collect_usages},
};
pub use rules::{
  architecture::{architecture_rules_for_path, architecture_rules_from_package_json},
  astgrep::{
    AstGrepRuleSet,
    ast_grep_rule_set_for_path,
    ast_grep_rule_set_from_package_json,
    ast_grep_rules_for_path,
    ast_grep_rules_from_package_json,
  },
};

/// Decodes a togi / JSON-ish string token (`'...'`, `"..."`, raw forms)
/// to its contents, enough for import specifiers and `reason:` strings.
#[must_use]
pub fn decode_string_token(token: &str) -> String {
  let token = token.trim();
  if let Some(inner) = token.strip_prefix("r'''") {
    return inner.strip_suffix("'''").unwrap_or(inner).to_owned();
  }
  if let Some(rest) = token.strip_prefix('r') {
    let hashes = rest.bytes().take_while(|byte| *byte == b'#').count();
    let after_hashes = &rest[hashes ..];
    if after_hashes.starts_with('\'') && !after_hashes.starts_with("'''") {
      let prefix_len = 1 + hashes + 1;
      let suffix = format!("'{}", "#".repeat(hashes));
      let body = if token.len() >= prefix_len + suffix.len() && token.ends_with(&suffix) {
        &token[prefix_len .. token.len() - suffix.len()]
      } else if token.len() >= prefix_len {
        &token[prefix_len ..]
      } else {
        token
      };
      return body.to_owned();
    }
  }
  let (prefix, suffix) = if token.starts_with("'''") {
    ("'''", "'''")
  } else if token.starts_with('\'') {
    ("'", "'")
  } else if token.starts_with('"') {
    ("\"", "\"")
  } else {
    ("", "")
  };
  let inner = token.strip_prefix(prefix).unwrap_or(token);
  let inner = inner.strip_suffix(suffix).unwrap_or(inner);
  decode_escapes(inner)
}

/// Decodes escapes in a single left-to-right pass, so `\\n` is a backslash
/// followed by `n`, never a newline. An unknown escape keeps its character.
fn decode_escapes(inner: &str) -> String {
  let mut decoded = String::with_capacity(inner.len());
  let mut chars = inner.chars().peekable();
  while let Some(character) = chars.next() {
    if character != '\\' {
      decoded.push(character);
      continue;
    }
    match chars.next() {
      None => decoded.push('\\'),
      Some(escaped) => decoded.push(decode_escape(escaped, &mut chars)),
    }
  }
  decoded
}

fn decode_escape(escaped: char, chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> char {
  match escaped {
    'n' => '\n',
    'r' => '\r',
    't' => '\t',
    '0' => '\0',
    'b' => '\u{8}',
    'f' => '\u{c}',
    'v' => '\u{b}',
    'u' => decode_unicode_escape(chars),
    'x' => decode_hex_escape(chars, 2),
    other => other,
  }
}

fn decode_unicode_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> char {
  if chars.peek() == Some(&'{') {
    chars.next();
    let mut hex = String::new();
    for character in chars.by_ref() {
      if character == '}' {
        break;
      }
      hex.push(character);
    }
    u32::from_str_radix(&hex, 16)
      .ok()
      .and_then(char::from_u32)
      .unwrap_or('\u{fffd}')
  } else {
    decode_hex_escape(chars, 4)
  }
}

fn decode_hex_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, digits: usize) -> char {
  let mut hex = String::new();
  while hex.len() < digits {
    match chars.peek() {
      Some(character) if character.is_ascii_hexdigit() => {
        hex.push(chars.next().expect("peeked a character"));
      },
      _ => break,
    }
  }
  u32::from_str_radix(&hex, 16)
    .ok()
    .and_then(char::from_u32)
    .unwrap_or('\u{fffd}')
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_anti_slop;

#[cfg(test)]
mod tests_tsdoc;

#[cfg(test)]
mod tests_workspace;
