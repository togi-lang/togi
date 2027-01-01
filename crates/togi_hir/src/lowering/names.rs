use super::{AnyTogiExpression, AnyTogiJsxTagName, AnyTogiStatement, AstNode, TextRange, TogiName};

/// A name's range without its leading trivia: a node's range is its token
/// plus the trivia before it, which would underline the newline above the
/// name (and once leaked into diagnostic messages) — diagnostics point at
/// the trimmed token only.
pub(super) fn name_range(name: &TogiName) -> TextRange {
  name
    .value_token()
    .ok()
    .map_or_else(|| name.range(), |token| token.text_trimmed_range())
}

pub(super) fn name_text(name: &TogiName) -> String {
  name
    .value_token()
    .ok()
    .map_or_else(String::new, |token| token.text_trimmed().to_owned())
}

pub(super) fn jsx_name_text(name: &togi_syntax::TogiJsxName) -> String {
  name
    .value_token()
    .ok()
    .map_or_else(String::new, |token| token.text_trimmed().to_owned())
}

/// A JSX tag or attribute name flattened to text (`UI.Card`, `svg:path`,
/// `data-id`).
pub(super) fn jsx_tag_name_text(name: &AnyTogiJsxTagName) -> String {
  match name {
    AnyTogiJsxTagName::TogiJsxName(jsx_name) => jsx_name_text(jsx_name),
    AnyTogiJsxTagName::TogiJsxMemberName(member) => {
      let object = member
        .object()
        .ok()
        .map_or_else(String::new, |object| jsx_tag_name_text(&object));
      let member_name = member
        .member()
        .ok()
        .map_or_else(String::new, |member| jsx_name_text(&member));
      format!("{object}.{member_name}")
    },
    AnyTogiJsxTagName::TogiJsxNamespaceName(namespace) => {
      let ns = namespace
        .namespace()
        .ok()
        .map_or_else(String::new, |ns| jsx_name_text(&ns));
      let local = namespace
        .name()
        .ok()
        .map_or_else(String::new, |local| jsx_name_text(&local));
      format!("{ns}:{local}")
    },
  }
}

/// A JSX attribute string literal (`"…"`, may span lines): the quotes come
/// off, HTML entities decode, and backslashes stay literal (JSX habit).
pub(super) fn decode_jsx_string(raw: &str) -> String {
  let inner = raw
    .strip_prefix(['"', '\''])
    .and_then(|text| text.strip_suffix(['"', '\'']))
    .unwrap_or(raw);
  decode_jsx_entities(inner)
}

/// JSX text whitespace (the standard React/Babel rule): split into lines,
/// trim the leading whitespace of every line but the first and the
/// trailing whitespace of every line but the last (tabs count as spaces),
/// drop empty lines, and join the survivors with a single space.
pub(super) fn clean_jsx_text(raw: &str) -> String {
  // Fold `\r\n` / `\r` into `\n` so lines split plainly.
  let mut normalized = String::with_capacity(raw.len());
  let mut chars = raw.chars().peekable();
  while let Some(ch) = chars.next() {
    if ch == '\r' {
      if chars.peek() == Some(&'\n') {
        chars.next();
      }
      normalized.push('\n');
    } else {
      normalized.push(ch);
    }
  }
  let lines: Vec<&str> = normalized.split('\n').collect();
  let mut result = String::new();
  let mut survivors: Vec<String> = Vec::new();
  for (index, line) in lines.iter().enumerate() {
    let replaced = line.replace('\t', " ");
    let mut text: &str = &replaced;
    if index > 0 {
      text = text.trim_start();
    }
    if index + 1 < lines.len() {
      text = text.trim_end();
    }
    if !text.is_empty() {
      survivors.push(text.to_owned());
    }
  }
  for (index, survivor) in survivors.iter().enumerate() {
    if index > 0 {
      result.push(' ');
    }
    result.push_str(survivor);
  }
  result
}

/// HTML entities in JSX text and attribute strings (`&amp;`, `&lt;`,
/// `&#65;`, `&#x41;`); unknown or malformed entities stay literal.
pub(super) fn decode_jsx_entities(raw: &str) -> String {
  if !raw.contains('&') {
    return raw.to_owned();
  }
  let mut out = String::with_capacity(raw.len());
  let mut rest = raw;
  while let Some(at) = rest.find('&') {
    out.push_str(&rest[.. at]);
    let after = &rest[at ..];
    let decoded = decode_jsx_entity(after);
    if let Some((text, consumed)) = decoded {
      out.push_str(&text);
      rest = &after[consumed ..];
    } else {
      out.push('&');
      rest = &after[1 ..];
    }
  }
  out.push_str(rest);
  out
}

pub(super) fn decode_jsx_entity(text: &str) -> Option<(String, usize)> {
  let semi = text.find(';')?;
  // The longest HTML5 entity name is 31 characters; a semicolon further
  // away cannot terminate an entity that starts here.
  if semi == 0 || semi > 32 {
    return None;
  }
  let body = &text[1 .. semi];
  if let Some(named) = super::entities::named_entity(body) {
    return Some((named.to_owned(), semi + 1));
  }
  let code = if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
    u32::from_str_radix(hex, 16).ok()?
  } else {
    let dec = body.strip_prefix('#')?;
    dec.parse::<u32>().ok()?
  };
  let ch = char::from_u32(code)?;
  Some((ch.to_string(), semi + 1))
}

pub(super) const fn statement_label(stmt: &AnyTogiStatement) -> &'static str {
  match stmt {
    AnyTogiStatement::TogiBogusStatement(_)
    | AnyTogiStatement::TogiFnDeclaration(_)
    | AnyTogiStatement::TogiAssignmentStatement(_)
    | AnyTogiStatement::TogiBreakStatement(_)
    | AnyTogiStatement::TogiContinueStatement(_)
    | AnyTogiStatement::TogiExpressionStatement(_)
    | AnyTogiStatement::TogiForStatement(_)
    | AnyTogiStatement::TogiLetStatement(_)
    | AnyTogiStatement::TogiReturnStatement(_)
    | AnyTogiStatement::TogiWhileStatement(_) => "bogus statements",
  }
}

pub(super) const fn expr_label(expr: &AnyTogiExpression) -> &'static str {
  match expr {
    AnyTogiExpression::TogiAwaitExpression(_) => "await expressions (.await)",
    AnyTogiExpression::TogiHandleExpression(_) => "handle expressions",
    AnyTogiExpression::TogiJsxElementExpression(_)
    | AnyTogiExpression::TogiJsxFragmentExpression(_)
    | AnyTogiExpression::TogiJsxSelfClosingElementExpression(_) => "JSX expressions",
    AnyTogiExpression::TogiMatchExpression(_) => "match expressions",
    AnyTogiExpression::TogiFnClosureExpression(_) => "fn closures",
    AnyTogiExpression::TogiPipeClosureExpression(_) => "pipe closures",
    AnyTogiExpression::TogiPropagateExpression(_) => "propagate expressions (?)",
    AnyTogiExpression::TogiTryExpression(_) => "try expressions (.try)",
    AnyTogiExpression::TogiArrayExpression(_)
    | AnyTogiExpression::TogiBinaryExpression(_)
    | AnyTogiExpression::TogiBooleanLiteralExpression(_)
    | AnyTogiExpression::TogiBogusExpression(_)
    | AnyTogiExpression::TogiCallExpression(_)
    | AnyTogiExpression::TogiClosureExpression(_)
    | AnyTogiExpression::TogiIfExpression(_)
    | AnyTogiExpression::TogiIndexExpression(_)
    | AnyTogiExpression::TogiMemberExpression(_)
    | AnyTogiExpression::TogiNewExpression(_)
    | AnyTogiExpression::TogiNumberLiteralExpression(_)
    | AnyTogiExpression::TogiParenthesizedExpression(_)
    | AnyTogiExpression::TogiPathExpression(_)
    | AnyTogiExpression::TogiImportMetaExpression(_)
    | AnyTogiExpression::TogiPipeExpression(_)
    | AnyTogiExpression::TogiRangeExpression(_)
    | AnyTogiExpression::TogiRecordExpression(_)
    | AnyTogiExpression::TogiStringLiteralExpression(_)
    | AnyTogiExpression::TogiTemplateExpression(_)
    | AnyTogiExpression::TogiTaggedTemplateExpression(_)
    | AnyTogiExpression::TogiTupleExpression(_)
    | AnyTogiExpression::TogiCastExpression(_)
    | AnyTogiExpression::TogiComposeExpression(_)
    | AnyTogiExpression::TogiSpreadExpression(_)
    | AnyTogiExpression::TogiUnaryExpression(_)
    | AnyTogiExpression::TogiBreakExpression(_)
    | AnyTogiExpression::TogiContinueExpression(_)
    | AnyTogiExpression::TogiReturnExpression(_)
    | AnyTogiExpression::TogiUnsafeExpression(_) => "bogus expressions",
  }
}
