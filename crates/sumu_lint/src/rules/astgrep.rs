//! Project ast-grep lint rules: `.yaml` / `.yml` rule files listed in
//! `togi.lint.rules` in the nearest `package.json`.

use std::path::Path;

use crate::{
  AstGrepRuleConfig,
  LintDiagnostic,
  Severity,
  allow::State,
  json::{Json, parse_json_strict},
  rules::architecture::{json_get, nearest_package_json},
};

/// Project ast-grep rules plus the problems found while loading them.
///
/// A non-empty `errors` means a listed rule file could not be
/// honoured; the lint path surfaces each entry as an error
/// diagnostic instead of silently dropping the rule.
#[derive(Debug, Clone, Default)]
pub struct AstGrepRuleSet {
  /// The rules that parsed.
  pub rules: Vec<AstGrepRuleConfig>,
  /// One message per loading problem (unreadable or unparseable
  /// rule file, malformed entry, …), naming the rule file.
  pub errors: Vec<String>,
}

/// Reads project ast-grep rules from the nearest `package.json` at or above
/// `path` (a file path, or a directory), walking up parent directories,
/// collecting loading problems instead of dropping them.
pub fn ast_grep_rule_set_for_path(path: &Path) -> AstGrepRuleSet {
  nearest_package_json(path).map_or_else(AstGrepRuleSet::default, |(dir, text)| {
    ast_grep_rule_set_from_package_json(&text, &dir)
  })
}

/// Reads project ast-grep rules under `root` for the db-relative
/// `file_path`, collecting loading problems.
pub fn ast_grep_rule_set_for_db_file(root: &str, file_path: &str) -> AstGrepRuleSet {
  if root.is_empty() {
    ast_grep_rule_set_for_path(Path::new(file_path))
  } else {
    ast_grep_rule_set_for_path(&Path::new(root).join(file_path))
  }
}

/// Reads project ast-grep rules from the nearest `package.json` at or above
/// `path` (a file path, or a directory), walking up parent directories.
///
/// Loading problems are not reported through this legacy entry
/// point; the lint path uses [`ast_grep_rule_set_for_db_file`] so
/// they surface as diagnostics.
#[must_use]
pub fn ast_grep_rules_for_path(path: &Path) -> Vec<AstGrepRuleConfig> {
  ast_grep_rule_set_for_path(path).rules
}

fn default_code(relative: &str) -> String {
  let stem = Path::new(relative)
    .file_stem()
    .and_then(|stem| stem.to_str())
    .unwrap_or("rule");
  format!("custom/{stem}")
}

/// Parses project ast-grep rules out of `package.json` text.
///
/// Each listed `.yaml` / `.yml` file loads relative to `dir` (the
/// package.json directory); a message is collected for every rule
/// file that cannot be honoured.
///
/// `togi.lint.rules` is a list of entries: a path string
/// (`"./rules/no-panic.yaml"`, code `custom/no-panic`, error severity)
/// or an object `{file, code?, severity?}` (`severity` is `"warning"`
/// or `"error"`, defaulting to error; any other value is an error
/// here, not coerced). A package.json without a
/// `togi.lint.rules` section carries no ast-grep configuration and
/// yields no rules and no errors.
#[must_use]
pub fn ast_grep_rule_set_from_package_json(text: &str, dir: &Path) -> AstGrepRuleSet {
  let mut set = AstGrepRuleSet::default();
  let package_json = dir.join("package.json");
  let source = package_json.display().to_string();
  let parsed = match parse_json_strict(text) {
    Ok(parsed) => parsed,
    Err(error) => {
      set
        .errors
        .push(format!("invalid ast-grep config in {source}: {error}"));
      return set;
    },
  };
  let Some(togi) = parsed
    .as_object()
    .and_then(|root| json_get(root, "togi"))
    .and_then(Json::as_object)
  else {
    return set;
  };
  let Some(lint) = json_get(togi, "lint").and_then(Json::as_object) else {
    return set;
  };
  let Some(items) = json_get(lint, "rules").and_then(Json::as_array) else {
    return set;
  };
  for (index, item) in items.iter().enumerate() {
    let (relative, code, severity) = match item {
      Json::String(relative) => (relative.clone(), default_code(relative), Severity::Error),
      Json::Object(fields) => {
        let Some(Json::String(relative)) =
          json_get(fields, "file").or_else(|| json_get(fields, "path"))
        else {
          set.errors.push(format!(
            "invalid ast-grep rule entry `togi.lint.rules[{index}]` in {source}: \
             object entries need a string `file`"
          ));
          continue;
        };
        let code = match json_get(fields, "code") {
          Some(Json::String(code)) => code.clone(),
          _ => default_code(relative),
        };
        let severity = match json_get(fields, "severity") {
          None => Severity::Error,
          Some(Json::String(text)) if text == "warning" => Severity::Warning,
          Some(Json::String(text)) if text == "error" => Severity::Error,
          Some(value) => {
            set.errors.push(format!(
              "invalid ast-grep rule entry `togi.lint.rules[{index}]` in {source}: \
               unknown severity `{value}` (expected \"warning\" or \"error\")"
            ));
            continue;
          },
        };
        (relative.clone(), code, severity)
      },
      _ => {
        set.errors.push(format!(
          "invalid ast-grep rule entry `togi.lint.rules[{index}]` in {source}: \
           entries must be a path string or an object with `file`"
        ));
        continue;
      },
    };
    let rule_text = match std::fs::read_to_string(dir.join(&relative)) {
      Ok(rule_text) => rule_text,
      Err(error) => {
        set.errors.push(format!(
          "cannot read ast-grep rule {relative} listed in {source}: {error}"
        ));
        continue;
      },
    };
    match sumu_migrate::parse_astgrep_rule(&rule_text) {
      Ok(rule) => set.rules.push(AstGrepRuleConfig {
        code,
        severity,
        rule,
      }),
      Err(error) => {
        set.errors.push(format!(
          "invalid ast-grep rule {relative} listed in {source}: {error}"
        ));
      },
    }
  }
  set
}

/// Parses project ast-grep rules out of `package.json` text, loading each
/// listed `.yaml` / `.yml` file relative to `dir` (the package.json directory).
///
/// Unreadable or unparseable rule files are skipped here; the lint
/// path reports them through [`ast_grep_rule_set_from_package_json`].
#[must_use]
pub fn ast_grep_rules_from_package_json(text: &str, dir: &Path) -> Vec<AstGrepRuleConfig> {
  ast_grep_rule_set_from_package_json(text, dir).rules
}

pub fn check_ast_grep_rules(
  db: &togi_db::Database,
  file: togi_db::SourceFile,
  rules: &[AstGrepRuleConfig],
  state: &mut State,
) {
  if rules.is_empty() {
    return;
  }
  let source = file.text(db);
  let kind = file.kind(db);
  for config in rules {
    // A rule that does not compile for this file's kind (e.g. a JSX
    // pattern on a `.tg` file) is an error on the file, not a silent
    // "no matches": fail closed like a broken configuration.
    if let Some(error) = config.rule.compile_error(kind) {
      let ext = match kind {
        togi_syntax::FileKind::Tg => ".tg",
        togi_syntax::FileKind::Tgx => ".tgx",
      };
      state.diagnostics.push(
        LintDiagnostic::new(
          config.code.clone(),
          Severity::Error,
          format!(
            "ast-grep rule `{}` does not compile for {ext} files: {error}",
            config.rule.id()
          ),
          togi_syntax::TextRange::new(
            togi_syntax::TextSize::from(0),
            togi_syntax::TextSize::from(0),
          ),
        )
        .with_hint("fix the pattern in the ast-grep rule file listed in package.json"),
      );
      continue;
    }
    for found in config.rule.diagnose(source, kind) {
      state.push(LintDiagnostic::new(
        config.code.clone(),
        config.severity,
        found.message,
        found.range,
      ));
    }
  }
}
