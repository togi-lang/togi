//! The built-in migrations: double-quotes-to-single, rename-ident and
//! remove-redundant-closure.

use std::collections::{BTreeMap, BTreeSet};

use togi_syntax::{
  AnyTogiImportSpecifiers,
  AstNode as _,
  FileKind,
  TogiFnDeclaration,
  TogiImportDeclaration,
  TogiName,
  TogiPathExpression,
  TogiSyntaxKind,
  TogiSyntaxNode,
};

use super::{
  MigrationOptions,
  edit::{Edit, all_tokens, token_edit},
};

pub fn double_quotes_edits(source: &str, kind: FileKind) -> Vec<Edit> {
  let parsed = togi_syntax::parse(source, kind);
  let mut edits = Vec::new();
  for token in all_tokens(&parsed.syntax()) {
    if token.kind() != TogiSyntaxKind::TOGI_STRING_LITERAL {
      continue;
    }
    let text = token.text_trimmed();
    if text.len() >= 2
      && text.starts_with('"')
      && text.ends_with('"')
      && let Some(converted) = double_to_single(text)
    {
      edits.push(token_edit(&token, converted));
    }
  }
  edits
}

/// Converts one double-quoted literal (quotes included) to the single-quoted
/// togi form, escaping `'` and `{` (an interpolation opener there) and
/// unescaping `\"`. A `\u{…}` escape is copied verbatim: escaping its
/// `{` would produce the invalid `\u\{…}`.
fn double_to_single(text: &str) -> Option<String> {
  let inner = text.strip_prefix('"')?.strip_suffix('"')?;
  let mut out = String::with_capacity(text.len() + 2);
  out.push('\'');
  let chars: Vec<char> = inner.chars().collect();
  let mut i = 0usize;
  while i < chars.len() {
    match chars[i] {
      '\\' => {
        if let Some(next) = chars.get(i + 1) {
          if *next == '"' {
            out.push('"');
          } else {
            out.push('\\');
            out.push(*next);
          }
          i += 2;
          // Carry a `\u{…}` escape through untouched.
          if *next == 'u' && chars.get(i) == Some(&'{') {
            while i < chars.len() {
              let ch = chars[i];
              out.push(ch);
              i += 1;
              if ch == '}' {
                break;
              }
            }
          }
        } else {
          out.push('\\');
          i += 1;
        }
      },
      '\'' => {
        out.push_str("\\'");
        i += 1;
      },
      '{' => {
        out.push_str("\\{");
        i += 1;
      },
      other => {
        out.push(other);
        i += 1;
      },
    }
  }
  out.push('\'');
  Some(out)
}

// rename-ident

pub fn rename_edits(source: &str, kind: FileKind, options: &MigrationOptions) -> Vec<Edit> {
  let (Some(from), Some(to)) = (&options.from, &options.to) else {
    return Vec::new();
  };
  if from.is_empty() || to.is_empty() || from == to {
    return Vec::new();
  }
  let parsed = togi_syntax::parse(source, kind);
  let mut edits = Vec::new();
  for token in all_tokens(&parsed.syntax()) {
    if matches!(
      token.kind(),
      TogiSyntaxKind::IDENT | TogiSyntaxKind::JSX_IDENT
    ) && token.text_trimmed() == from.as_str()
    {
      edits.push(token_edit(&token, to.clone()));
    }
  }
  edits
}

// remove-redundant-closure

/// Rewrites `x => f(x)` to `f` only where that cannot change meaning:
/// `f` must be a plain single-segment name proven to be a togi
/// function of exactly one parameter (declared `fn` in this file) or
/// imported by name from a relative `.tg`/`.tgx` module. Anything
/// else is refused, because dropping the closure changes the callee
/// expression's evaluation count (`mk()(x)` runs `mk` per element),
/// leaks the host callback's extra arguments into a JS/extern callee
/// (`Number.parseInt` reads the index as its radix and yields `NaN`),
/// and any spliced callee text that is not a bare name risks touching
/// string literals inside it. Files with parse errors are left alone.
pub fn redundant_closure_edits(source: &str, kind: FileKind) -> Vec<Edit> {
  let parsed = togi_syntax::parse(source, kind);
  if parsed.has_errors() {
    return Vec::new();
  }
  let root = parsed.syntax();
  let arities = fn_decl_arities(&root);
  let imported = imported_togi_names(&root);
  let mut edits = Vec::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_CLOSURE_EXPRESSION {
      continue;
    }
    if let Some((range, callee_text)) =
      redundant_closure_replacement(&node, source, &arities, &imported)
    {
      edits.push(Edit {
        start: u32::from(range.start()) as usize,
        end: u32::from(range.end()) as usize,
        replacement: callee_text,
      });
    }
  }
  edits
}

/// Declared free `fn` names mapped to their parameter count (`None`
/// when two declarations disagree, so the name proves nothing).
/// Methods are excluded: a plain call never resolves to them.
fn fn_decl_arities(root: &TogiSyntaxNode) -> BTreeMap<String, Option<usize>> {
  let mut arities: BTreeMap<String, Option<usize>> = BTreeMap::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_FN_DECLARATION {
      continue;
    }
    let Some(decl) = TogiFnDeclaration::cast(node) else {
      continue;
    };
    if decl.receiver().is_some() {
      continue;
    }
    let Ok(name) = decl.name() else {
      continue;
    };
    let name = name_text(&name);
    if name.is_empty() {
      continue;
    }
    let count = decl.parameters().map_or(usize::MAX, |params| {
      (&params.items()).into_iter().flatten().count()
    });
    match arities.entry(name) {
      std::collections::btree_map::Entry::Vacant(entry) => {
        entry.insert(Some(count));
      },
      std::collections::btree_map::Entry::Occupied(mut entry) =>
        if *entry.get() != Some(count) {
          entry.insert(None);
        },
    }
  }
  arities
}

/// Local names imported by name (or as a default) from a relative
/// `.tg`/`.tgx` specifier: togi functions, unlike bare/JS specifiers.
fn imported_togi_names(root: &TogiSyntaxNode) -> BTreeSet<String> {
  let mut names = BTreeSet::new();
  for node in root.descendants() {
    if node.kind() != TogiSyntaxKind::TOGI_IMPORT_DECLARATION {
      continue;
    }
    let Some(decl) = TogiImportDeclaration::cast(node) else {
      continue;
    };
    let Some(specifier) = decl
      .source_clause()
      .and_then(|clause| clause.source().ok())
      .and_then(|source| source.value_token().ok())
      .map(|token| token.text_trimmed().to_owned())
    else {
      continue;
    };
    let inner = specifier
      .strip_suffix('\'')
      .and_then(|text| text.strip_prefix('\''))
      .or_else(|| {
        specifier
          .strip_suffix('"')
          .and_then(|text| text.strip_prefix('"'))
      });
    let Some(inner) = inner else {
      continue;
    };
    let is_togi_module = std::path::Path::new(inner)
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case("tg") || ext.eq_ignore_ascii_case("tgx"));
    if !(inner.starts_with("./") || inner.starts_with("../")) || !is_togi_module {
      continue;
    }
    if let Some(default) = decl.default_specifier()
      && let Ok(name) = default.name()
    {
      names.insert(name_text(&name));
    }
    if let Some(AnyTogiImportSpecifiers::TogiNamedImports(named)) = decl.specifiers() {
      for specifier in &named.specifiers() {
        let Ok(specifier) = specifier else {
          continue;
        };
        let local = specifier.alias().or_else(|| specifier.name().ok());
        if let Some(local) = local {
          names.insert(name_text(&local));
        }
      }
    }
  }
  names.remove("");
  names
}

fn name_text(name: &TogiName) -> String {
  name.value_token().map_or_else(
    |_| name.syntax().to_string().trim().to_owned(),
    |token| token.text_trimmed().to_owned(),
  )
}

/// The bare name of a plain single-segment path callee with no type
/// arguments (`f` in `f(x)`), or `None` for member/qualified/call
/// callees and anything carrying generic arguments.
fn plain_callee_name(node: &TogiSyntaxNode) -> Option<String> {
  let path = TogiPathExpression::cast(node.clone())?;
  if path.type_arguments().is_some() {
    return None;
  }
  let segments = path.segments();
  let mut iter = (&segments).into_iter();
  let first = iter.next()?;
  if iter.next().is_some() {
    return None;
  }
  let segment = first.ok()?;
  let name = segment.as_togi_name()?;
  let text = name_text(name);
  if text.is_empty() || node.to_string().trim() != text {
    return None;
  }
  Some(text)
}

/// Whether `name` is proven a one-parameter togi function at a
/// `x => name(x)` site: declared here with one parameter, or imported
/// from a relative togi module (see [`redundant_closure_edits`]).
fn proven_one_param(
  name: &str,
  arities: &BTreeMap<String, Option<usize>>,
  imported: &BTreeSet<String>,
) -> bool {
  match arities.get(name) {
    Some(Some(1)) => true,
    Some(_) => false,
    None => imported.contains(name),
  }
}

/// If `node` is a closure `x => f(x)` (single identifier parameter used
/// exactly once as the sole call argument, callee not mentioning `x`,
/// and `f` a proven one-parameter togi function), returns the
/// closure's trimmed range and the callee's original source slice.
fn redundant_closure_replacement(
  node: &TogiSyntaxNode,
  source: &str,
  arities: &BTreeMap<String, Option<usize>>,
  imported: &BTreeSet<String>,
) -> Option<(togi_syntax::TextRange, String)> {
  let closure = togi_syntax::TogiClosureExpression::cast(node.clone())?;
  let parameters = closure.parameters().ok()?;
  let parameter_pattern = match &parameters {
    togi_syntax::AnyTogiClosureParameters::TogiParameter(param) => param.pattern().ok(),
    togi_syntax::AnyTogiClosureParameters::TogiParameters(params) => {
      let mut items = (&params.items()).into_iter().filter_map(Result::ok);
      let (first, second) = (items.next(), items.next());
      match (first, second) {
        (Some(param), None) => param.pattern().ok(),
        _ => None,
      }
    },
  };
  let Some(togi_syntax::AnyTogiPattern::TogiIdentifierPattern(identifier)) = parameter_pattern
  else {
    return None;
  };
  let Ok(name_node) = identifier.name() else {
    return None;
  };
  let parameter = name_node.value_token().map_or_else(
    |_| name_node.syntax().to_string().trim().to_owned(),
    |token| token.text_trimmed().to_owned(),
  );
  if parameter == "_" || parameter.is_empty() {
    return None;
  }
  let Ok(togi_syntax::AnyTogiArmBody::AnyTogiExpression(body)) = closure.body() else {
    return None;
  };
  let body_node = unwrap_parenthesized(body.syntax());
  let call = togi_syntax::TogiCallExpression::cast(body_node)?;
  let callee = call.callee().ok()?;
  // The callee must not reference the parameter (e.g. `x => x.f(x)`).
  if all_tokens(callee.syntax())
    .iter()
    .any(|t| t.kind() == TogiSyntaxKind::IDENT && t.text_trimmed() == parameter.as_str())
  {
    return None;
  }
  let arguments = call.arguments().ok()?;
  let mut items = (&arguments.items()).into_iter().filter_map(Result::ok);
  let (first, second) = (items.next(), items.next());
  let (Some(first), None) = (first, second) else {
    return None;
  };
  let argument = first.as_any_togi_expression()?;
  let argument_node = unwrap_parenthesized(argument.syntax());
  if argument_node.kind() != TogiSyntaxKind::TOGI_PATH_EXPRESSION
    || compact_text(&argument_node) != parameter
  {
    return None;
  }
  // Only a plain name proven a one-parameter togi function may be
  // spliced in; every other callee shape (call, member, qualified,
  // JS/extern, undeclared) is refused above. The replacement is the
  // callee's original source slice, never re-rendered text, so no
  // string literal or comment inside it can be normalised away.
  let callee_name = plain_callee_name(callee.syntax())?;
  if !proven_one_param(&callee_name, arities, imported) {
    return None;
  }
  let callee_range = callee.syntax().text_trimmed_range();
  let callee_text = source
    .get(u32::from(callee_range.start()) as usize .. u32::from(callee_range.end()) as usize)?
    .to_owned();
  if callee_text.is_empty() || callee_text.contains("//") || callee_text.contains("/*") {
    return None;
  }
  Some((node.text_trimmed_range(), callee_text))
}

fn compact_text(node: &TogiSyntaxNode) -> String {
  node
    .to_string()
    .chars()
    .filter(|c| !c.is_whitespace())
    .collect()
}

fn unwrap_parenthesized(node: &TogiSyntaxNode) -> TogiSyntaxNode {
  let mut current = node.clone();
  while current.kind() == TogiSyntaxKind::TOGI_PARENTHESIZED_EXPRESSION {
    let Some(inner) = current.children().next() else {
      break;
    };
    current = inner;
  }
  current
}
