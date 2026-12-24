use std::collections::{BTreeMap, BTreeSet};

use sumu_migrate::shadow_bindings::is_shadowed;
use togi_syntax::{
  AstNode as _,
  TextRange,
  TogiCallExpression,
  TogiFnDeclaration,
  TogiMemberExpression,
  TogiPathExpression,
  TogiSyntaxKind,
  TogiSyntaxNode,
};

use super::{DocFacts, ImportedDeprecated, parse::declared_params};
use crate::{
  DEPRECATED_CODE,
  LintDiagnostic,
  Severity,
  TSDOC_PARAM_CODE,
  TSDOC_THROWS_CODE,
  allow::State,
  rules::{helpers::name_info, naming::ignored_name},
};

/// Diagnoses `@param` tags against the declaration's parameters.
pub(super) fn check_param_tags(
  decl: &TogiFnDeclaration,
  fn_name: &str,
  facts: &DocFacts,
  state: &mut State,
) {
  if !facts.has_doc {
    return;
  }
  let (simple_params, known) = declared_params(decl);

  let mut seen: BTreeSet<String> = BTreeSet::new();
  for tag in &facts.params {
    if let Some(ty) = &tag.ty {
      let shown_name = tag.name.as_deref().unwrap_or("?");
      state.push(
        LintDiagnostic::new(
          TSDOC_PARAM_CODE,
          Severity::Warning,
          format!(
            "`@param {{{ty}}} {shown_name}` carries a type in the TSDoc of `{fn_name}`; `@param` tags carry no types in togi (ADR-0010)"
          ),
          tag.range,
        )
        .with_hint("remove the `{...}` type: the parameter's type is declared in the signature"),
      );
    }
    let Some(name) = &tag.name else {
      state.push(
        LintDiagnostic::new(
          TSDOC_PARAM_CODE,
          Severity::Warning,
          format!("`@param` tag in the TSDoc of `{fn_name}` gives no parameter name"),
          tag.range,
        )
        .with_hint("add the parameter name after `@param`, e.g. `@param x what x stands for`"),
      );
      continue;
    };
    if !seen.insert(name.clone()) {
      state.push(
        LintDiagnostic::new(
          TSDOC_PARAM_CODE,
          Severity::Warning,
          format!("duplicate `@param {name}` tag in the TSDoc of `{fn_name}`"),
          tag.range,
        )
        .with_hint(format!("remove the duplicate `@param {name}` tag")),
      );
      continue;
    }
    if !known.contains(name) {
      state.push(
        LintDiagnostic::new(
          TSDOC_PARAM_CODE,
          Severity::Warning,
          format!("`@param {name}` does not match any parameter of `{fn_name}`"),
          tag.range,
        )
        .with_hint(format!(
          "rename it to a declared parameter of `{fn_name}`, or remove it"
        )),
      );
    }
  }

  for (name, range) in &simple_params {
    if ignored_name(name) || seen.contains(name) {
      continue;
    }
    state.push(
      LintDiagnostic::new(
        TSDOC_PARAM_CODE,
        Severity::Warning,
        format!(
          // No enclosing-function name: the range points at the
          // parameter itself, which identifies it.
          "parameter `{name}` is missing a matching `@param` tag in its TSDoc"
        ),
        *range,
      )
      .with_hint(format!(
        "add `@param {name} what {name} stands for` to the TSDoc"
      )),
    );
  }
}

/// Warns at call sites of `@deprecated` free functions declared in
/// this file or imported from a same-package module (`imported`,
/// keyed by local binding) and of `@throws` free functions declared
/// here. Only a plain unqualified callee name that no enclosing
/// parameter/local binding shadows counts: member calls, qualified
/// (`a::f`) calls, and shadowed names never fire, so a hit resolves
/// to the declaration carrying the tag. A same-file declaration
/// wins over an imported entry of the same name.
pub(super) fn check_tagged_calls(
  root: &TogiSyntaxNode,
  deprecated: &BTreeMap<String, (Option<String>, String)>,
  throws: &BTreeMap<String, Option<String>>,
  imported: &ImportedDeprecated,
  bindings: &BTreeMap<String, Vec<TextRange>>,
  state: &mut State,
) {
  if deprecated.is_empty() && throws.is_empty() && imported.is_empty() {
    return;
  }
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_CALL_EXPRESSION {
      continue;
    }
    let Some(call) = TogiCallExpression::cast(node.clone()) else {
      continue;
    };
    let Ok(callee) = call.callee() else {
      continue;
    };
    if callee.syntax().kind() != TogiSyntaxKind::TOGI_PATH_EXPRESSION {
      continue;
    }
    let Some(path) = TogiPathExpression::cast(callee.syntax().clone()) else {
      continue;
    };
    let segments = path.segments();
    let mut iter = (&segments).into_iter();
    let Some(Ok(first)) = iter.next() else {
      continue;
    };
    // A qualified callee (`other::oldFn`) is not this file's bare name.
    if iter.next().is_some() {
      continue;
    }
    let Some(name_node) = first.as_togi_name() else {
      continue;
    };
    let callee_name = name_info(name_node).0;
    if callee_name.is_empty() {
      continue;
    }
    let range = callee.syntax().text_trimmed_range();
    if is_shadowed(&callee_name, range, bindings) {
      continue;
    }
    if let Some((replacement, text)) = deprecated
      .get(&callee_name)
      .or_else(|| imported.get(&callee_name))
    {
      let (message, hint) = match replacement {
        Some(new_name) => (
          format!("`{callee_name}` is deprecated; use `{new_name}` instead"),
          format!("replace calls to `{callee_name}` with `{new_name}`"),
        ),
        None if !text.is_empty() => {
          let shown: String = text.chars().take(120).collect();
          (
            format!("`{callee_name}` is deprecated: {shown}"),
            "stop calling it, or migrate it with `sumu migrate`".to_owned(),
          )
        },
        None => (
          format!("`{callee_name}` is deprecated"),
          "stop calling it, or migrate it with `sumu migrate`".to_owned(),
        ),
      };
      state.push(
        LintDiagnostic::new(DEPRECATED_CODE, Severity::Warning, message, range).with_hint(hint),
      );
    }
    if let Some(when) = throws.get(&callee_name)
      && !call_is_handled(&node)
    {
      let message = when.as_ref().map_or_else(
        || {
          format!(
            "bare call to `{callee_name}`, documented `@throws`; handle the failure with `.try` or `?` instead of using the result unchecked"
          )
        },
        |when| {
          format!(
            "bare call to `{callee_name}`, documented `@throws {when}`; handle the failure with `.try` or `?` instead of using the result unchecked"
          )
        },
      );
      state.push(
        LintDiagnostic::new(TSDOC_THROWS_CODE, Severity::Warning, message, range)
          .with_hint("append `.try` (or propagate with `?`) to handle the thrown failure"),
      );
    }
  }
}

/// Whether the call's result is handled on its postfix spine: a `.try`
/// or `?` postfix applied to the call (through parentheses, `.await`,
/// member/call spines whose receiver/callee it is), as opposed to a
/// `.try` applied to an enclosing call that merely takes it as an
/// argument (`foo(mayFail(x)).try` still leaves `mayFail` bare).
fn call_is_handled(node: &TogiSyntaxNode) -> bool {
  let mut current = node.clone();
  loop {
    let Some(parent) = current.parent() else {
      return false;
    };
    match parent.kind() {
      TogiSyntaxKind::TOGI_TRY_EXPRESSION | TogiSyntaxKind::TOGI_PROPAGATE_EXPRESSION => {
        return true;
      },
      TogiSyntaxKind::TOGI_PARENTHESIZED_EXPRESSION | TogiSyntaxKind::TOGI_AWAIT_EXPRESSION => {
        current = parent;
      },
      TogiSyntaxKind::TOGI_MEMBER_EXPRESSION => {
        let Some(member) = TogiMemberExpression::cast(parent.clone()) else {
          return false;
        };
        let Ok(object) = member.object() else {
          return false;
        };
        if object.syntax().text_trimmed_range() != current.text_trimmed_range() {
          return false;
        }
        current = parent;
      },
      TogiSyntaxKind::TOGI_CALL_EXPRESSION => {
        let Some(outer) = TogiCallExpression::cast(parent.clone()) else {
          return false;
        };
        let Ok(callee) = outer.callee() else {
          return false;
        };
        if callee.syntax().text_trimmed_range() != current.text_trimmed_range() {
          return false;
        }
        current = parent;
      },
      _ => return false,
    }
  }
}

/// Extracts the replacement name from `@deprecated` text: `use X`,
/// `replaced by X`, `replace with X`, or `in favor of X`. The token
/// after the trigger only counts as a replacement when it is a
/// non-keyword identifier (or a qualified/dotted chain ending in one)
/// that resolves to a declaration in this file (`known`); prose like
/// `use with care` names no replacement and falls back to quoting
/// the tag text. A candidate whose phrase is negated in its clause
/// (`No longer use oldFn; use newFn`, `Do not replace with oldFn;
/// use newFn`) is skipped in favor of the first surviving resolved
/// candidate.
pub(super) fn replacement_from(text: &str, known: &BTreeSet<String>) -> Option<String> {
  let (tokens, clause_starts, comma_starts) = deprecated_tokens(text);
  for (index, token) in tokens.iter().enumerate() {
    let lower = token.to_ascii_lowercase();
    let (skip, well_formed) = match lower.as_str() {
      "use" => (1, true),
      "replaced" | "replace" => (
        2,
        tokens
          .get(index + 1)
          .is_some_and(|next| matches!(next.to_ascii_lowercase().as_str(), "by" | "with")),
      ),
      "favor" | "favour" => (2, tokens.get(index + 1).is_some_and(|next| next == "of")),
      _ => (0, false),
    };
    if well_formed
      && !replacement_is_negated(&tokens, &clause_starts, &comma_starts, index)
      && let Some(candidate) = tokens.get(index + skip)
    {
      let candidate = candidate.trim_matches('.');
      if resolves_to_declaration(candidate, known) {
        return Some(candidate.to_owned());
      }
    }
  }
  None
}

/// The cleaned tokens of `@deprecated` text, with the clause-start
/// token index for each: a new clause starts after a raw token
/// ending in `;` or sentence-final `.`/`!`/`?`, so a negation in an
/// earlier clause never governs a later replacement phrase. Also
/// returns the token index beginning each post-comma segment (the
/// first cleaned token after a raw token ending in `,`), so
/// `replacement_is_negated` can stop a negation at a comma when the
/// segment after it begins with a positive trigger.
fn deprecated_tokens(text: &str) -> (Vec<String>, Vec<usize>, Vec<usize>) {
  let mut tokens: Vec<String> = Vec::new();
  let mut clause_starts: Vec<usize> = Vec::new();
  let mut comma_starts: Vec<usize> = Vec::new();
  let mut clause_start = 0_usize;
  let mut at_clause_start = false;
  let mut after_comma = false;
  for raw in text.split_whitespace() {
    if let Some(cleaned) = clean_token(raw) {
      if at_clause_start {
        clause_start = tokens.len();
      }
      if after_comma {
        comma_starts.push(tokens.len());
        after_comma = false;
      }
      clause_starts.push(clause_start);
      tokens.push(cleaned);
      at_clause_start = false;
    }
    let unquoted = raw.trim_end_matches(['`', '"', '\'']);
    if unquoted.ends_with([';', '.', '!', '?']) {
      at_clause_start = true;
    }
    if unquoted.ends_with(',') {
      after_comma = true;
    }
  }
  (tokens, clause_starts, comma_starts)
}

/// Whether the replacement phrase triggered at `index` is negated:
/// a negation word (`not`, an `n't` contraction, `never`, `cannot`,
/// or `no` in `no longer`) appears earlier in the same clause,
/// before any earlier replacement trigger (a negation governing an
/// earlier phrase does not govern this one: `Do not use oldFn,
/// use newFn`). A negation also stops at a comma when the
/// post-comma segment begins with a positive trigger, so
/// `No longer supported, use newFn` names `newFn` rather than
/// letting the opening `No longer` govern the `use` across the
/// comma; a trigger before any such comma stays negated.
fn replacement_is_negated(
  tokens: &[String],
  clause_starts: &[usize],
  comma_starts: &[usize],
  index: usize,
) -> bool {
  let mut start = clause_starts.get(index).copied().unwrap_or(0);
  // The nearest post-comma segment beginning at or before this
  // trigger, when that segment begins with a positive trigger (the
  // trigger itself, or `in` before `favor`/`favour`), resets the
  // clause start to the trigger so an earlier negation cannot leak
  // across the comma.
  for &segment in comma_starts.iter().rev() {
    if segment > start && segment <= index {
      let begins_with_trigger = tokens.get(segment).is_some_and(|token| {
        (segment == index && is_replacement_trigger(token))
          || (segment + 1 == index
            && token.eq_ignore_ascii_case("in")
            && tokens
              .get(index)
              .is_some_and(|trigger| matches!(lower_token(trigger).as_str(), "favor" | "favour")))
      });
      if begins_with_trigger {
        start = index;
      }
      break;
    }
  }
  for at in (start .. index).rev() {
    let Some(token) = tokens.get(at) else {
      continue;
    };
    let lower = token
      .trim_end_matches('.')
      .replace('\u{2019}', "'")
      .to_ascii_lowercase();
    if matches!(
      lower.as_str(),
      "use" | "replace" | "replaced" | "favor" | "favour"
    ) {
      break;
    }
    if is_negation_word(&lower) {
      return true;
    }
    if lower == "no"
      && tokens
        .get(at + 1)
        .is_some_and(|next| next.trim_end_matches('.').eq_ignore_ascii_case("longer"))
    {
      return true;
    }
  }
  false
}

/// Lowercases a token for trigger/negation comparisons, ignoring a
/// trailing sentence stop.
fn lower_token(token: &str) -> String {
  token.trim_end_matches('.').to_ascii_lowercase()
}

/// Whether `token` begins a positive replacement trigger phrase
/// (`use`, `replace`, `replaced`, `favor`, `favour`).
fn is_replacement_trigger(token: &str) -> bool {
  matches!(
    lower_token(token).as_str(),
    "use" | "replace" | "replaced" | "favor" | "favour"
  )
}

/// A standalone negation word (the `no` of `no longer` is handled by
/// the caller, which can see the following `longer`).
fn is_negation_word(lower: &str) -> bool {
  matches!(lower, "not" | "never" | "cannot" | "cant" | "dont" | "wont") || lower.ends_with("n't")
}

/// Whether `candidate` is a non-keyword identifier chain whose last
/// segment is a declaration known in this file.
fn resolves_to_declaration(candidate: &str, known: &BTreeSet<String>) -> bool {
  if candidate.is_empty() || TogiSyntaxKind::from_keyword(candidate).is_some() {
    return false;
  }
  let mut last = "";
  for segment in candidate.split("::").flat_map(|part| part.split('.')) {
    if !is_plain_ident(segment) || TogiSyntaxKind::from_keyword(segment).is_some() {
      return false;
    }
    last = segment;
  }
  known.contains(last)
}

/// A strict identifier: an alphabetic/`_`/`$` head and identifier
/// characters throughout.
fn is_plain_ident(segment: &str) -> bool {
  let mut chars = segment.chars();
  let Some(first) = chars.next() else {
    return false;
  };
  (first.is_alphabetic() || first == '_' || first == '$')
    && chars.all(|character| character.is_alphanumeric() || character == '_' || character == '$')
}

/// Trims punctuation/backticks off one whitespace token, keeping a
/// (possibly dotted) identifier.
fn clean_token(token: &str) -> Option<String> {
  let cleaned = token.trim_matches(|character: char| {
    !(character.is_alphanumeric() || character == '_' || character == '$' || character == '.')
  });
  if cleaned.is_empty() {
    None
  } else {
    Some(cleaned.to_owned())
  }
}
