use togi_db::{Db, SourceFile};
use togi_syntax::AstNode;
use togi_types::{Type, TypeData};

/// Whether `ty` needs parentheses before an intersection (`& brand`).
pub(super) fn needs_parens(ty: &Type) -> bool {
  match ty.data() {
    TypeData::Union(_) | TypeData::Function { .. } => true,
    TypeData::Nominal { decl, .. } => decl.module == "core" && decl.name == "Option",
    _ => false,
  }
}

/// Whether `name` is a plain TypeScript identifier.
pub(super) fn is_ident(name: &str) -> bool {
  let mut chars = name.chars();
  chars.next().is_some_and(|first| {
    (first.is_alphabetic() || first == '_' || first == '$')
      && chars.all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '$')
  })
}

/// A record/interface field key: bare when an identifier, quoted
/// otherwise.
pub(super) fn key(name: &str) -> String {
  if is_ident(name) {
    name.to_owned()
  } else {
    json_quote(name)
  }
}

/// A double-quoted, escaped string literal.
pub(super) fn json_quote(text: &str) -> String {
  let mut out = String::from("\"");
  for ch in text.chars() {
    match ch {
      '"' => out.push_str("\\\""),
      '\\' => out.push_str("\\\\"),
      '\n' => out.push_str("\\n"),
      '\r' => out.push_str("\\r"),
      '\t' => out.push_str("\\t"),
      ch if ch.is_control() => {
        use std::fmt::Write as _;
        let _ = write!(out, "\\u{:04x}", u32::from(ch));
      },
      ch => out.push(ch),
    }
  }
  out.push('"');
  out
}

/// `#[derive(Eq, Inspect)] ` for the derived traits, empty when none.
pub(super) fn derives_prefix(derives: togi_hir::DeriveFlags) -> String {
  let mut traits: Vec<&str> = Vec::new();
  if derives.eq {
    traits.push("Eq");
  }
  if derives.ord {
    traits.push("Ord");
  }
  if derives.inspect {
    traits.push("Inspect");
  }
  if derives.decode {
    traits.push("Decode");
  }
  if derives.encode {
    traits.push("Encode");
  }
  if derives.default {
    traits.push("Default");
  }
  if derives.hash {
    traits.push("Hash");
  }
  if derives.arbitrary {
    traits.push("Arbitrary");
  }
  if traits.is_empty() {
    String::new()
  } else {
    format!("#[derive({})] ", traits.join(", "))
  }
}

/// The `TSDoc` block for a declaration (ADR-0028): the existing doc
/// text (when any) followed by an `@togi <tag>` line, in one valid
/// `/** … */` block. A single existing block is re-emitted in
/// canonical multiline form; anything else keeps its text and gains
/// a second tag block.
pub(super) fn togi_doc_block(doc: &str, tag: &str) -> String {
  let tag = format!(
    "@togi {}",
    tag.replace("*/", "* /").replace('\n', " ").trim()
  );
  if doc.is_empty() {
    return format!("/** {tag} */");
  }
  let trimmed = doc.trim();
  let single =
    trimmed.starts_with("/**") && trimmed.ends_with("*/") && trimmed.matches("/**").count() == 1;
  if !single {
    return format!("{doc}\n/** {tag} */");
  }
  let inner = trimmed[3 .. trimmed.len() - 2].trim();
  if inner.is_empty() {
    return format!("/** {tag} */");
  }
  let mut out = String::from("/**");
  for line in inner.lines() {
    let text = line.trim_start();
    let text = text
      .strip_prefix('*')
      .map_or(text, |rest| rest.strip_prefix(' ').unwrap_or(rest));
    let text = text.trim_end();
    if text.is_empty() {
      out.push_str("\n *");
    } else {
      out.push_str("\n * ");
      out.push_str(text);
    }
  }
  out.push_str("\n * ");
  out.push_str(&tag);
  out.push_str("\n */");
  out
}

/// `doc` with every `@togi` escaped (`\@togi`, the `TSDoc` escape), so
/// that only the compiler writes interface tags (ADR-0028).
pub(super) fn escape_togi_tags(doc: &str) -> String {
  doc.replace("@togi", "\\@togi")
}

/// `<T, U>` for generic parameter names, empty when there are none.
pub(super) fn generics_str(names: &[String]) -> String {
  if names.is_empty() {
    String::new()
  } else {
    format!("<{}>", names.join(", "))
  }
}

/// `<T: Eq + Ord, U>` for generic parameter names with the built-in
/// bounds declared on each (parallel to `names`), empty when none.
pub(super) fn bounded_generics_str(
  names: &[String],
  bounds: &[Vec<togi_hir::BuiltinBound>],
) -> String {
  if names.is_empty() {
    return String::new();
  }
  let parts: Vec<String> = names
    .iter()
    .enumerate()
    .map(|(index, name)| {
      let declared = bounds.get(index).cloned().unwrap_or_default();
      if declared.is_empty() {
        name.clone()
      } else {
        let list: Vec<&str> = declared.iter().map(|bound| bound.as_str()).collect();
        format!("{name}: {}", list.join(" + "))
      }
    })
    .collect();
  format!("<{}>", parts.join(", "))
}

/// A parameter's TypeScript name: the written name, or `arg<index>`
/// for pattern placeholders (`$param<index>`, unwritable in source).
pub(super) fn param_name(name: &str, index: usize) -> String {
  if name.starts_with('$') || !is_ident(name) {
    format!("arg{index}")
  } else {
    name.to_owned()
  }
}

/// The relative `.js` specifier naming module `to` from a module at
/// `from` (both package-relative `.tg` paths).
pub(super) fn relative_js_specifier(from: &str, to: &str) -> String {
  let to_js = togi_hir::rewrite_specifier(to);
  let from_dir: Vec<&str> = from
    .rsplit_once('/')
    .map_or_else(Vec::new, |(dir, _)| dir.split('/').collect());
  let to_parts: Vec<&str> = to_js.split('/').collect();
  let mut common = 0_usize;
  while common < from_dir.len() && common < to_parts.len() && from_dir[common] == to_parts[common] {
    common += 1;
  }
  let mut specifier = String::new();
  for _ in common .. from_dir.len() {
    specifier.push_str("../");
  }
  specifier.push_str(&to_parts[common ..].join("/"));
  if specifier.starts_with('.') {
    specifier
  } else {
    format!("./{specifier}")
  }
}

/// The doc comments of every item of `file`, in item order (the
/// `/** … */` trivia pieces leading each item's first token, ADR-0010).
pub(super) fn doc_comments(db: &dyn Db, file: SourceFile) -> Vec<String> {
  let parsed = togi_db::parse(db, file);
  let Some(module) = parsed.module() else {
    return Vec::new();
  };
  let list = module.items();
  let mut docs: Vec<String> = Vec::new();
  for item in &list {
    let node = item.syntax();
    let Some(first) = node.first_token() else {
      docs.push(String::new());
      continue;
    };
    let comments: Vec<String> = first
      .leading_trivia()
      .pieces()
      .filter(|piece| piece.kind().is_comment() && piece.text().starts_with("/**"))
      .map(|piece| piece.text().to_owned())
      .collect();
    docs.push(comments.join("\n"));
  }
  docs
}
