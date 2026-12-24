//! `#[allow(...)]` directives and shared analysis state.

use togi_syntax::{
  AnyTogiAttributeArgument,
  AstNode as _,
  TextRange,
  TogiAttribute,
  TogiSyntaxKind,
  TogiSyntaxNode,
};

use crate::{
  INVALID_ALLOW_CODE,
  LintDiagnostic,
  PLACEHOLDER_REASON_CODE,
  Severity,
  decode_string_token,
  rules::helpers::name_info,
};

pub struct AllowDirective {
  /// Normalized rule spelling (`naming`, or `all`), without the `sumu`
  /// prefix and with `-` separators.
  pub code: String,
  pub has_reason: bool,
  /// The decoded `reason:` text, when the attribute carries one.
  pub reason_text: Option<String>,
  /// Range of the `reason:` value (or of the attribute when absent).
  pub reason_range: TextRange,
  pub range: TextRange,
}

#[derive(Clone)]
pub struct ImportBinding {
  pub local_name: String,
  pub range: TextRange,
}

pub struct State {
  pub allows: Vec<AllowDirective>,
  pub references: Vec<(String, TextRange)>,
  pub assignments: Vec<(String, TextRange)>,
  pub mutating_calls: Vec<(String, TextRange)>,
  pub effects: Vec<(String, TextRange)>,
  pub imports: Vec<ImportBinding>,
  pub diagnostics: Vec<LintDiagnostic>,
}

impl State {
  pub fn push(&mut self, diagnostic: LintDiagnostic) {
    let short = diagnostic
      .code
      .strip_prefix("sumu/")
      .unwrap_or(&diagnostic.code);
    let matching: Vec<&AllowDirective> = self
      .allows
      .iter()
      .filter(|allow| {
        allow_matches(&allow.code, short)
          && diagnostic.range.start() >= allow.range.start()
          && diagnostic.range.end() <= allow.range.end()
      })
      .collect();
    if matching.iter().any(|allow| allow.has_reason) {
      return;
    }
    let mut diagnostic = diagnostic;
    if !matching.is_empty() {
      let note = format!(
        "add a reason to the `#[allow(...)]`: `#[allow({}, reason: '...')]`",
        diagnostic.code
      );
      diagnostic.hint = Some(match diagnostic.hint.take() {
        Some(hint) => format!("{hint}; {note}"),
        None => note,
      });
    }
    self.diagnostics.push(diagnostic);
  }
}

fn allow_matches(allow_code: &str, short: &str) -> bool {
  // A code-less `#[allow(...)]` (the empty sentinel kept by
  // `collect_allows` so it can be diagnosed) never suppresses:
  // suppressing everything requires the explicit `all` code.
  allow_code == "all"
    || allow_code == short
    || (allow_code == "unused" && short.starts_with("unused-"))
    || (allow_code == "dead-code" && short.starts_with("unused-"))
}

pub fn collect_allows(root: &TogiSyntaxNode) -> Vec<AllowDirective> {
  let mut allows = Vec::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_ATTRIBUTE {
      continue;
    }
    let Some(attribute) = TogiAttribute::cast(node.clone()) else {
      continue;
    };
    let Ok(name_node) = attribute.name() else {
      continue;
    };
    let (name, _) = name_info(&name_node);
    if name != "allow" {
      continue;
    }
    let Some(item) = node.ancestors().find(|ancestor| {
      !matches!(
        ancestor.kind(),
        TogiSyntaxKind::TOGI_ATTRIBUTE
          | TogiSyntaxKind::TOGI_ATTRIBUTE_LIST
          | TogiSyntaxKind::TOGI_ATTRIBUTES
      )
    }) else {
      continue;
    };
    let mut codes: Vec<String> = Vec::new();
    let mut has_reason = false;
    let mut reason_text: Option<String> = None;
    let mut reason_range = node.text_trimmed_range();
    if let Some(args) = attribute.arguments()
      && let Some(items) = Some(args.items())
    {
      for item_arg in &items {
        let Ok(item_arg) = item_arg else {
          continue;
        };
        match &item_arg {
          AnyTogiAttributeArgument::TogiAttributeAssignment(assignment) => {
            if let Ok(key) = assignment.name()
              && let Ok(value) = assignment.value()
            {
              let (key_text, _) = name_info(&key);
              if key_text == "reason" {
                let decoded = decode_string_token(&value.syntax().to_string());
                reason_range = value.syntax().text_trimmed_range();
                has_reason = !decoded.trim().is_empty() && !is_placeholder_reason(&decoded);
                reason_text = Some(decoded);
              }
            }
          },
          AnyTogiAttributeArgument::AnyTogiExpression(expr) => {
            let text: String = expr
              .syntax()
              .to_string()
              .chars()
              .filter(|c| !c.is_whitespace())
              .collect();
            codes.push(normalize_allow_code(&text));
          },
        }
      }
    }
    if codes.is_empty() {
      // Sentinel for a code-less allow: kept so
      // `check_placeholder_reasons` can diagnose it as
      // `sumu/invalid-allow`; it never matches in `allow_matches`.
      codes.push(String::new());
    }
    let range = item.text_range_with_trivia();
    for code in codes {
      allows.push(AllowDirective {
        code,
        has_reason,
        reason_text: reason_text.clone(),
        reason_range,
        range,
      });
    }
  }
  allows
}

/// Whether a decoded `reason:` text is a placeholder rather than a
/// concrete explanation (case-insensitive, trimmed).
fn is_placeholder_reason(text: &str) -> bool {
  matches!(
    text.trim().to_ascii_lowercase().as_str(),
    "todo" | "fixme" | "..." | "none" | "n/a"
  )
}

/// `sumu/placeholder-reason`: one diagnostic per placeholder `reason:`,
/// however many codes the attribute names (one directive per code
/// shares its `reason_range`, so dedupe on that range). Also
/// `sumu/invalid-allow`: one diagnostic per code-less `#[allow(...)]`,
/// which suppresses nothing. Pushed directly (not through
/// `State::push`) so neither diagnostic can be silenced by the
/// suppression it faults; `has_reason` is already false for
/// placeholders, so the suppressed rule still fires too.
pub fn check_placeholder_reasons(state: &mut State) {
  for allow in &state.allows {
    if allow.code.is_empty() {
      state.diagnostics.push(
        LintDiagnostic::new(
          INVALID_ALLOW_CODE,
          Severity::Warning,
          "`#[allow(...)]` names no rule code and suppresses nothing".to_owned(),
          allow.reason_range,
        )
        .with_hint("name explicit rule codes, or `all` to suppress every rule on the item"),
      );
    }
  }
  let mut seen_ranges: Vec<TextRange> = Vec::new();
  let placeholders: Vec<(String, TextRange)> = state
    .allows
    .iter()
    .filter_map(|allow| {
      allow
        .reason_text
        .as_ref()
        .filter(|text| is_placeholder_reason(text))
        .map(|text| (text.clone(), allow.reason_range))
    })
    .filter(|(_, range)| {
      let fresh = !seen_ranges.contains(range);
      if fresh {
        seen_ranges.push(*range);
      }
      fresh
    })
    .collect();
  for (reason, range) in placeholders {
    state.diagnostics.push(
      LintDiagnostic::new(
        PLACEHOLDER_REASON_CODE,
        Severity::Warning,
        format!(
          "placeholder `reason: '{reason}'` in `#[allow(...)]` does not explain this suppression"
        ),
        range,
      )
      .with_hint("replace the placeholder reason with a concrete explanation"),
    );
  }
}

fn normalize_allow_code(text: &str) -> String {
  let mut code = text
    .trim()
    .trim_matches(|c| c == '\'' || c == '"')
    .to_owned();
  for prefix in ["sumu/", "sumu::", "sumu_", "sumu-"] {
    if let Some(rest) = code.strip_prefix(prefix) {
      code = rest.to_owned();
      break;
    }
  }
  code.replace('_', "-")
}
