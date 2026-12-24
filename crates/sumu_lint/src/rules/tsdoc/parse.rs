use std::collections::BTreeSet;

use togi_syntax::{
  AstNode as _,
  TextRange,
  TogiFnDeclaration,
  TogiIdentifierPattern,
  TogiSyntaxKind,
};

use super::{DocFacts, ParamTag};
use crate::rules::helpers::name_info;

pub(super) fn nonempty(text: &str) -> Option<String> {
  let trimmed = text.trim();
  if trimmed.is_empty() {
    None
  } else {
    Some(trimmed.to_owned())
  }
}

/// Parses every doc-comment piece of `decl` into `TSDoc` facts.
pub(super) fn parse_doc_facts(decl: &TogiFnDeclaration) -> DocFacts {
  let mut facts = DocFacts::default();
  for piece in decl.doc_comments() {
    facts.has_doc = true;
    let range = piece.text_range();
    parse_doc_block(piece.text(), range, &mut facts);
  }
  facts
}

/// Parses one `/** ... */` block line by line. A tag line starts with
/// `@name` (after the optional leading `*`); following lines continue
/// the current tag's text until the next tag.
fn parse_doc_block(text: &str, range: TextRange, facts: &mut DocFacts) {
  let inner = text
    .strip_prefix("/**")
    .and_then(|rest| rest.strip_suffix("*/"))
    .unwrap_or(text);
  // The current tag's name across continuation lines; empty before
  // the first tag.
  let mut current_tag = String::new();
  for raw_line in inner.lines() {
    let without_star = raw_line.trim_start().strip_prefix('*').map_or_else(
      || raw_line.trim_start().to_owned(),
      |rest| rest.strip_prefix(' ').unwrap_or(rest).to_owned(),
    );
    let line = without_star.trim_end();
    let tag = parse_tag_head(line);
    if let Some((name, rest)) = tag {
      current_tag.clone_from(&name);
      match name.as_str() {
        "param" => {
          let (param_name, ty) = parse_param_rest(rest);
          facts.params.push(ParamTag {
            name: param_name,
            ty,
            range,
          });
        },
        "deprecated" => facts.deprecated = Some(rest.trim().to_owned()),
        "throws" => facts.throws = Some(rest.trim().to_owned()),
        _ => {},
      }
      continue;
    }
    if current_tag.is_empty() || line.trim().is_empty() {
      continue;
    }
    match current_tag.as_str() {
      "deprecated" => append_text(&mut facts.deprecated, line),
      "throws" => append_text(&mut facts.throws, line),
      _ => {},
    }
  }
}

fn append_text(slot: &mut Option<String>, line: &str) {
  if let Some(text) = slot {
    text.push(' ');
    text.push_str(line.trim());
  }
}

/// If `line` starts a tag (`@param ...`), returns the tag name and the
/// rest of the line after it.
fn parse_tag_head(line: &str) -> Option<(String, &str)> {
  let rest = line.trim_start().strip_prefix('@')?;
  let name_len = rest
    .bytes()
    .take_while(|byte| byte.is_ascii_alphabetic() || *byte == b'-')
    .count();
  if name_len == 0 {
    return None;
  }
  Some((rest[.. name_len].to_owned(), &rest[name_len ..]))
}

/// Parses the rest of an `@param` line: an optional `{type}` (which
/// `TSDoc` forbids here — ADR-0010) followed by the parameter name.
fn parse_param_rest(rest: &str) -> (Option<String>, Option<String>) {
  let rest = rest.trim_start();
  if let Some(typed) = rest.strip_prefix('{') {
    if let Some(close) = balanced_close(typed) {
      let ty = typed[.. close].trim().to_owned();
      return (parse_param_name(&typed[close + 1 ..]), Some(ty));
    }
    return (None, Some(typed.trim().to_owned()));
  }
  (parse_param_name(rest), None)
}

/// Locates the `}` closing a `{` type, honoring nested braces.
fn balanced_close(text: &str) -> Option<usize> {
  let mut depth = 1_usize;
  for (index, character) in text.char_indices() {
    match character {
      '{' => depth += 1,
      '}' => {
        depth -= 1;
        if depth == 0 {
          return Some(index);
        }
      },
      _ => {},
    }
  }
  None
}

/// Reads the parameter name off an `@param` rest: a bare identifier,
/// or an optional `[name]` / `[name=default]`, up to a `:` separator.
fn parse_param_name(rest: &str) -> Option<String> {
  let rest = rest.trim_start();
  if let Some(bracketed) = rest.strip_prefix('[') {
    let close = bracketed.find(']')?;
    let name = bracketed[.. close].split('=').next()?.trim();
    return valid_ident(name);
  }
  let token: String = rest
    .chars()
    .take_while(|character| character.is_alphanumeric() || *character == '_' || *character == '$')
    .collect();
  valid_ident(&token)
}

fn valid_ident(token: &str) -> Option<String> {
  let first = token.chars().next()?;
  if !(first.is_alphabetic() || first == '_' || first == '$') {
    return None;
  }
  Some(token.to_owned())
}

/// The declaration's parameters: (name, range) of each simple
/// identifier parameter, plus every identifier bound by any parameter
/// pattern (destructuring names a `@param` may refer to without
/// itself being required), and `self` for a method receiver.
pub(super) fn declared_params(
  decl: &TogiFnDeclaration,
) -> (Vec<(String, TextRange)>, BTreeSet<String>) {
  let mut simple_params: Vec<(String, TextRange)> = Vec::new();
  let mut known: BTreeSet<String> = BTreeSet::new();
  if decl.receiver().is_some() {
    known.insert("self".to_owned());
  }
  if let Ok(parameters) = decl.parameters() {
    for parameter in &parameters.items() {
      let Ok(parameter) = parameter else {
        continue;
      };
      let Ok(pattern) = parameter.pattern() else {
        continue;
      };
      let pattern_node = pattern.syntax().clone();
      let mut bound: Vec<(String, TextRange)> = Vec::new();
      for descendant in pattern_node.descendants() {
        if descendant.kind() != TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN {
          continue;
        }
        if let Some(identifier) = TogiIdentifierPattern::cast(descendant)
          && let Ok(name_node) = identifier.name()
        {
          bound.push(name_info(&name_node));
        }
      }
      for (name, _) in &bound {
        known.insert(name.clone());
      }
      if pattern_node.kind() == TogiSyntaxKind::TOGI_IDENTIFIER_PATTERN && bound.len() == 1 {
        simple_params.push(bound.into_iter().next().expect("checked len == 1"));
      }
    }
  }
  (simple_params, known)
}
