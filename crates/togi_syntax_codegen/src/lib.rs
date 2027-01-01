//! Generates `togi_syntax`'s syntax kinds, typed AST nodes and node factories from
//! `crates/togi_syntax/togi.ungram`, using Biome's `biome_syntax_codegen`
//! (pinned by commit in the workspace `Cargo.toml`, ADR-0026).
//!
//! Biome's generator emits a few `unsafe` constructors; the workspace forbids
//! `unsafe`, so they are rewritten into safe functions here (the code they wrap
//! never relied on `unsafe` for soundness). Every generated file is formatted with
//! the workspace `rustfmt.toml`, so the output is the same on every machine.

use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};

use anyhow::{Context, Result, bail, ensure};
use biome_string_case::Case;
use biome_syntax_codegen::{GrammarOptions, LanguageSrc, generate_grammar};
use biome_ungrammar::{Grammar, Rule};

/// What to do with the generated files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
  /// Write the generated files into `togi_syntax`.
  Write,
  /// Fail if the committed files differ from what the grammar produces.
  Check,
}

/// Punctuation tokens: source text, syntax kind name, field name stem.
const PUNCT: &[(&str, &str, &str)] = &[
  ("(", "L_PAREN", "l_paren"),
  (")", "R_PAREN", "r_paren"),
  ("{", "L_CURLY", "l_curly"),
  ("}", "R_CURLY", "r_curly"),
  ("[", "L_BRACK", "l_brack"),
  ("]", "R_BRACK", "r_brack"),
  (",", "COMMA", "comma"),
  (";", "SEMICOLON", "semicolon"),
  (":", "COLON", "colon"),
  ("::", "COLON2", "colon2"),
  (".", "DOT", "dot"),
  ("..", "DOT2", "dot2"),
  ("=", "EQ", "eq"),
  ("==", "EQ2", "eq2"),
  ("===", "EQ3", "eq3"),
  ("!=", "NEQ", "neq"),
  ("!==", "NEQ2", "neq2"),
  ("<", "L_ANGLE", "l_angle"),
  (">", "R_ANGLE", "r_angle"),
  ("<=", "LTEQ", "lteq"),
  (">=", "GTEQ", "gteq"),
  ("+", "PLUS", "plus"),
  ("-", "MINUS", "minus"),
  ("*", "STAR", "star"),
  ("**", "STAR2", "star2"),
  ("/", "SLASH", "slash"),
  ("%", "PERCENT", "percent"),
  ("+=", "PLUS_EQ", "plus_eq"),
  ("-=", "MINUS_EQ", "minus_eq"),
  ("*=", "STAR_EQ", "star_eq"),
  ("/=", "SLASH_EQ", "slash_eq"),
  ("%=", "PERCENT_EQ", "percent_eq"),
  ("++", "PLUS2", "plus2"),
  ("--", "MINUS2", "minus2"),
  ("!", "BANG", "bang"),
  ("&&", "AMP2", "amp2"),
  ("|", "PIPE", "pipe"),
  ("||", "PIPE2", "pipe2"),
  ("|>", "PIPE_GT", "pipe_gt"),
  ("?", "QUESTION", "question"),
  ("=>", "FAT_ARROW", "fat_arrow"),
  ("->", "THIN_ARROW", "thin_arrow"),
  ("#", "HASH", "hash"),
  ("...", "DOT3", "dot3"),
  ("..=", "DOT2EQ", "dot2eq"),
  // `>>` composition (ADR-0008): never lexed as one token (see the
  // grammar); the parser remaps two adjacent `>` tokens to this kind in
  // expression position only, so nested generics keep their `>`s.
  (">>", "RANGLE2", "rangle2"),
];

/// Reserved words: the language's own (`where` for refinements, ADR-0029),
/// and words reserved only so that habits from other languages get a dedicated
/// diagnostic (ADR-0008, ADR-0018).
#[rustfmt::skip]
const KEYWORDS: &[&str] = &[
  "fn", "let", "mut", "if", "else", "match", "for", "while", "break", "continue", "in", "return",
  "struct", "enum", "type",
  "effect", "ctl", "handle", "with", "import", "from", "export", "default", "new", "unsafe",
  "self", "true", "false", "await", "try",
  "where",
  "pub", "class", "impl", "as",
];

const LITERALS: &[&str] = &[
  "DOC_COMMENT",
  "TOGI_NUMBER_LITERAL",
  "TOGI_STRING_LITERAL",
  "TOGI_STRING_HEAD",
  "TOGI_STRING_MIDDLE",
  "TOGI_STRING_TAIL",
  "JSX_TEXT_LITERAL",
  "JSX_STRING_LITERAL",
  "JSX_IDENT",
];

const TOKENS: &[&str] = &[
  "ERROR_TOKEN",
  "NEWLINE",
  "WHITESPACE",
  "IDENT",
  "COMMENT",
  "MULTILINE_COMMENT",
];

struct TogiSrc {
  punct: Vec<(&'static str, &'static str)>,
  nodes: Vec<&'static str>,
}

impl TogiSrc {
  fn new(grammar: &Grammar) -> Self {
    Self {
      punct: PUNCT.iter().map(|(text, kind, _)| (*text, *kind)).collect(),
      nodes: node_kinds(grammar)
        .into_iter()
        .map(|kind| &*Box::leak(kind.into_boxed_str()))
        .collect(),
    }
  }
}

impl LanguageSrc for TogiSrc {
  fn punct(&self) -> &[(&str, &str)] {
    &self.punct
  }

  fn keywords(&self) -> &[&str] {
    KEYWORDS
  }

  fn literals(&self) -> &[&str] {
    LITERALS
  }

  fn tokens(&self) -> &[&str] {
    TOKENS
  }

  fn nodes(&self) -> &[&str] {
    &self.nodes
  }

  fn prefixes(&self) -> &[&str] {
    &["togi"]
  }

  fn language_prefix(&self) -> &'static str {
    "togi"
  }

  fn to_method_name<'a>(&self, token_name: &'a str) -> &'a str {
    let text = token_name
      .strip_prefix('\'')
      .and_then(|it| it.strip_suffix('\''))
      .unwrap_or(token_name);
    PUNCT
      .iter()
      .find(|(punct, ..)| *punct == text)
      .map_or(token_name, |(.., method)| method)
  }
}

/// Syntax kinds of every node in the grammar: all rules except unions (`AnyTogi*`)
/// and the `SyntaxElement` placeholder.
fn node_kinds(grammar: &Grammar) -> Vec<String> {
  let mut kinds: Vec<String> = grammar
    .iter()
    .map(|node| &grammar[node])
    .filter(|data| data.name != "SyntaxElement")
    .filter(|data| !(data.name.starts_with("Any") && matches!(data.rule, Rule::Alt(_))))
    .map(|data| Case::Constant.convert(&data.name))
    .collect();
  kinds.sort();
  kinds.dedup();
  kinds
}

/// Root of the workspace.
///
/// # Panics
///
/// Never in practice: the crate always lives at `<root>/crates/<name>`.
#[must_use]
pub fn workspace_root() -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR"))
    .ancestors()
    .nth(2)
    .expect("crate lives in <root>/crates/<name>")
    .to_path_buf()
}

/// Runs the codegen in the given mode.
///
/// # Errors
///
/// Fails if the grammar is invalid, `rustfmt` cannot run, or (in [`Mode::Check`])
/// the committed files are out of date.
pub fn run(mode: Mode) -> Result<()> {
  let root = workspace_root();
  let grammar_path = root.join("crates/togi_syntax/togi.ungram");
  let target_dir = root.join("crates/togi_syntax/src/generated");
  let grammar: Grammar = fs::read_to_string(&grammar_path)
    .with_context(|| format!("reading {}", grammar_path.display()))?
    .parse()
    .map_err(|error| anyhow::anyhow!("{error}"))?;
  let src = TogiSrc::new(&grammar);

  // Inside the workspace so that rustfmt applies the workspace `rustfmt.toml`.
  let scratch = root
    .join("target/togi_syntax_codegen")
    .join(std::process::id().to_string());
  if scratch.exists() {
    fs::remove_dir_all(&scratch)?;
  }
  fs::create_dir_all(&scratch)?;
  let kind_table = kind_table(&src);
  generate_grammar(src, GrammarOptions {
    syntax_dir_path: scratch.clone(),
    factory_dir_path: scratch.clone(),
    syntax_crate_name: "crate".to_owned(),
    ungrammar_file_path: grammar_path,
    check_unions: true,
  })?;
  fs::write(scratch.join("kind_table.rs"), kind_table)?;

  let mut stale = Vec::new();
  let mut names: Vec<_> = fs::read_dir(&scratch)?
    .map(|entry| entry.map(|it| it.file_name()))
    .collect::<Result<_, _>>()?;
  names.sort();
  for name in names {
    let path = scratch.join(&name);
    let contents = make_safe(&fs::read_to_string(&path)?);
    fs::write(&path, contents)?;
    format(&root, &path)?;
    let contents = fs::read_to_string(&path)?;
    ensure!(
      !["unsafe fn", "unsafe {", "unsafe impl"]
        .iter()
        .any(|it| contents.contains(it)),
      "{} still contains `unsafe` after rewriting",
      name.to_string_lossy()
    );
    let target = target_dir.join(&name);
    match mode {
      Mode::Write => {
        fs::create_dir_all(&target_dir)?;
        fs::write(&target, contents)?;
      },
      Mode::Check =>
        if fs::read_to_string(&target).ok().as_deref() != Some(contents.as_str()) {
          stale.push(name.to_string_lossy().into_owned());
        },
    }
  }
  fs::remove_dir_all(&scratch)?;
  if !stale.is_empty() {
    bail!(
      "generated files are out of date: {}; run `just codegen`",
      stale.join(", ")
    );
  }
  Ok(())
}

/// `TogiSyntaxKind::from_raw` without `transmute`: a table in declaration order.
fn kind_table(src: &TogiSrc) -> String {
  let keywords = KEYWORDS
    .iter()
    .map(|kw| format!("{}_KW", Case::Constant.convert(kw)));
  let kinds: Vec<String> = ["TOMBSTONE", "EOF", "UNICODE_BOM"]
    .into_iter()
    .map(str::to_owned)
    .chain(PUNCT.iter().map(|(_, kind, _)| (*kind).to_owned()))
    .chain(keywords)
    .chain(LITERALS.iter().map(|it| (*it).to_owned()))
    .chain(TOKENS.iter().map(|it| (*it).to_owned()))
    .chain(src.nodes.iter().map(|it| (*it).to_owned()))
    .collect();
  let entries = kinds.iter().fold(String::new(), |mut out, kind| {
    out.push_str("  ");
    out.push_str(kind);
    out.push_str(",\n");
    out
  });
  format!(
    "//! Generated file, do not edit by hand, see `crates/togi_syntax_codegen`\n\nuse \
     crate::TogiSyntaxKind::{{self, *}};\n\n/// Every syntax kind except `__LAST`, in \
     declaration order, so that `KINDS[k as usize] == k`.\npub const KINDS: &[TogiSyntaxKind] = \
     &[\n{entries}];\n"
  )
}

/// Turns Biome's `unsafe` constructors into safe ones, and drops the absolute
/// import of the `T!` macro, which Rust rejects when the factory lives in the same
/// crate as the macro (`#[macro_use]` already makes it visible there).
fn make_safe(contents: &str) -> String {
  let contents = contents
    .replace("use crate::{T, ", "use crate::{")
    .replace(
      "pub const unsafe fn new_unchecked",
      "pub const fn new_unchecked",
    )
    .replace("pub unsafe fn new_unchecked", "pub fn new_unchecked");
  let mut out = String::with_capacity(contents.len());
  let mut rest = contents.as_str();
  // `unsafe { $crate::Node::new_unchecked(node) }` in `map_syntax_node!`
  while let Some(start) = rest.find("unsafe {") {
    out.push_str(&rest[.. start]);
    let after = &rest[start + "unsafe {".len() ..];
    let end = after.find('}').unwrap_or(after.len());
    out.push_str(after[.. end].trim());
    rest = after.get(end + 1 ..).unwrap_or_default();
  }
  out.push_str(rest);
  out
}

fn format(root: &Path, path: &Path) -> Result<()> {
  let status = Command::new("rustfmt")
    .arg("--edition=2024")
    .arg("--config-path")
    .arg(root.join("rustfmt.toml"))
    .arg(path)
    .status()
    .context("running rustfmt")?;
  ensure!(status.success(), "rustfmt failed on {}", path.display());
  Ok(())
}

#[cfg(test)]
mod tests {
  use std::{
    fs,
    path::{Path, PathBuf},
  };

  use super::{Mode, run, workspace_root};

  #[test]
  fn generated_code_is_fresh() {
    if let Err(error) = run(Mode::Check) {
      panic!("{error:#}");
    }
  }

  // Hand-written JSON value types are banned workspace-wide; parse JSON
  // with `serde_json` (`jsonc-parser` preprocessing only where tsconfig
  // leniency already needs it). This text scan is the enforcement, in
  // the same spirit as `generated_code_is_fresh` above: fast, no new
  // dependencies, and structural so that merely renaming a hand-rolled
  // value type does not evade it. It is a scan, not a proof: a tuple
  // struct wrapper around a renamed value type would still slip past.

  const CAT_NULL: u32 = 1 << 0;
  const CAT_BOOL: u32 = 1 << 1;
  const CAT_STRING: u32 = 1 << 2;
  const CAT_NUMBER: u32 = 1 << 3;
  const CAT_ARRAY: u32 = 1 << 4;
  const CAT_OBJECT: u32 = 1 << 5;

  /// Variant names grouped by the JSON shape they suggest.
  const JSON_VARIANT_CATEGORIES: &[(u32, &[&str])] = &[
    (CAT_NULL, &["Null"]),
    (CAT_BOOL, &["Bool", "Boolean"]),
    (CAT_STRING, &["Str", "String", "Text"]),
    (CAT_NUMBER, &[
      "Int", "Integer", "Float", "Number", "Uint", "UInt", "I64", "U64", "F64",
    ]),
    (CAT_ARRAY, &["Array", "Arr", "List", "Seq"]),
    (CAT_OBJECT, &["Object", "Obj", "Map", "Record", "Dict"]),
  ];

  /// Files exempt from the scan: workspace-relative path suffix
  /// (with `/` separators) to the reason a hand-written JSON-like
  /// definition there is legitimate. Empty today: the serde aliases
  /// (`pub use serde_json::Value as ..`, `type .. = serde_json::Value`)
  /// and the diagnostic DTO structs are not value types and need no
  /// entry. Add an entry only with a reason a reviewer accepts.
  const JSON_SCAN_ALLOWLIST: &[(&str, &str)] = &[];

  #[test]
  fn no_hand_written_json_value_types() {
    let root = workspace_root();
    let mut crate_dirs = Vec::new();
    for entry in fs::read_dir(root.join("crates")).expect("reading crates/") {
      let path = entry.expect("reading crates/ entry").path();
      if path.is_dir() {
        crate_dirs.push(path);
      }
    }
    crate_dirs.sort();
    let mut files = Vec::new();
    for dir in &crate_dirs {
      collect_rs_files(&dir.join("src"), &mut files);
    }
    files.sort();
    assert!(
      !files.is_empty(),
      "scan found no Rust sources under {}",
      root.join("crates").display()
    );
    let mut violations = Vec::new();
    for file in &files {
      let rel = file
        .strip_prefix(&root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/");
      if JSON_SCAN_ALLOWLIST
        .iter()
        .any(|(suffix, _reason)| rel.ends_with(suffix))
      {
        continue;
      }
      let text = fs::read_to_string(file)
        .unwrap_or_else(|error| panic!("reading {}: {error}", file.display()));
      violations.extend(scan_text_for_json_value_types(&rel, &text));
    }
    assert!(
      violations.is_empty(),
      "hand-written JSON value types are banned (use serde_json::Value; \
       see AGENTS.md). Offenders:\n{}",
      violations.join("\n")
    );
  }

  #[test]
  fn scan_pairs_window_stays_inside_container() {
    // A domain enum whose pairs payload is NOT self-referential must
    // not be flagged just because a later variant mentions Self.
    let domain =
      "enum ReceiverShape { Str, Array, Map, Record(Vec<(String, Type)>), Union(Vec<Self>) }";
    assert!(
      scan_text_for_json_value_types("x.rs", domain).is_empty(),
      "domain enum with non-self pairs payload must not be flagged"
    );
    // The real pairs shape is still caught.
    let json_like = "enum Val { Null, Bool, Str, Array(Vec<Self>), Object(Vec<(String, Self)>) }";
    assert_eq!(scan_text_for_json_value_types("x.rs", json_like).len(), 1);
  }

  fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
      return;
    };
    for entry in entries {
      let path = entry
        .unwrap_or_else(|error| panic!("reading {}: {error}", dir.display()))
        .path();
      if path.is_dir() {
        collect_rs_files(&path, out);
      } else if path.extension().is_some_and(|ext| ext == "rs") {
        out.push(path);
      }
    }
  }

  fn scan_text_for_json_value_types(rel: &str, text: &str) -> Vec<String> {
    let cleaned = clean_source(text);
    let bytes = cleaned.as_bytes();
    let mut violations = Vec::new();
    let mut pos = 0;
    while let Some(start) = find_keyword(bytes, b"enum", pos) {
      pos = start + 4;
      let Some((name, name_end)) = parse_ident(bytes, start + 4) else {
        continue;
      };
      let Some(open) = find_byte(bytes, b'{', name_end) else {
        break;
      };
      if find_byte(bytes, b';', name_end).is_some_and(|semi| semi < open) {
        continue;
      }
      let Some(close) = matching_brace(bytes, open) else {
        break;
      };
      pos = close + 1;
      let body = &cleaned[open + 1 .. close];
      let variants = variant_names(body);
      let cats = json_categories(&variants);
      let self_ref = body_has_token(body, name) || body_has_token(body, "Self");
      let named = name.contains("Json") && cats.count_ones() >= 2;
      let full_shape = self_ref
        && cats.count_ones() >= 5
        && cats & (CAT_NULL | CAT_ARRAY | CAT_OBJECT) == CAT_NULL | CAT_ARRAY | CAT_OBJECT;
      let pairs_shape = self_ref
        && cats & (CAT_STRING | CAT_ARRAY | CAT_OBJECT) == CAT_STRING | CAT_ARRAY | CAT_OBJECT
        && has_pairs_payload(body, name);
      if named || full_shape || pairs_shape {
        violations.push(format!(
          "{rel}:{}: hand-written JSON-like value type `{name}` (variants {variants:?}); \
           use serde_json::Value instead",
          line_of(bytes, start)
        ));
      }
    }
    let mut pos = 0;
    while let Some(start) = find_keyword(bytes, b"struct", pos) {
      pos = start + 6;
      let Some((name, name_end)) = parse_ident(bytes, start + 6) else {
        continue;
      };
      pos = name_end;
      if name.contains("JsonParser") || name.contains("JsonScan") {
        violations.push(format!(
          "{rel}:{}: hand-written JSON parser/scanner struct `{name}`; \
           use serde_json instead",
          line_of(bytes, start)
        ));
      }
    }
    violations
  }

  fn json_categories(variants: &[String]) -> u32 {
    let mut cats = 0;
    for &(bit, names) in JSON_VARIANT_CATEGORIES {
      if names.iter().any(|name| variants.iter().any(|v| v == name)) {
        cats |= bit;
      }
    }
    cats
  }

  /// Variant names of an enum body: split on top-level commas (commas
  /// inside payload parens/braces/brackets do not split), then take the
  /// first identifier of each chunk.
  fn variant_names(body: &str) -> Vec<String> {
    let bytes = body.as_bytes();
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut depth: i32 = 0;
    for (i, &byte) in bytes.iter().enumerate() {
      match byte {
        b'(' | b'[' | b'{' => depth += 1,
        b')' | b']' | b'}' => depth -= 1,
        b',' if depth == 0 => {
          chunks.push((start, i));
          start = i + 1;
        },
        _ => {},
      }
    }
    chunks.push((start, bytes.len()));
    let mut names = Vec::new();
    for (lo, hi) in chunks {
      let chunk = skip_attributes(&body[lo .. hi]);
      if let Some((name, _)) = parse_ident(chunk.as_bytes(), 0) {
        names.push(name.to_owned());
      }
    }
    names
  }

  fn skip_attributes(mut chunk: &str) -> &str {
    loop {
      let trimmed = chunk.trim_start();
      let Some(rest) = trimmed.strip_prefix("#[") else {
        return trimmed;
      };
      let Some(end) = rest.find(']') else {
        return trimmed;
      };
      chunk = &rest[end + 1 ..];
    }
  }

  fn body_has_token(body: &str, token: &str) -> bool {
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
      if is_ident_start(bytes[i]) {
        let start = i;
        while i < bytes.len() && is_ident_continue(bytes[i]) {
          i += 1;
        }
        if &body[start .. i] == token {
          return true;
        }
      } else {
        i += 1;
      }
    }
    false
  }

  /// The object-as-pairs signature: `Vec<(String, <self>)>`, a
  /// `Map<String, <self>>`, or similar, with whitespace removed.
  /// The payload window ends at the matching container close, so a
  /// following variant's `Self` (e.g. `Union(Vec<Self>)` after a
  /// `Record(Vec<(String, Type)>)`) cannot be mistaken for the
  /// pairs payload.
  fn has_pairs_payload(body: &str, name: &str) -> bool {
    let compact: String = body.chars().filter(|ch| !ch.is_whitespace()).collect();
    // (needle, container depth just after the needle)
    for (needle, depth) in [
      ("Vec<(String,", 2usize),
      ("Map<String,", 1),
      ("IndexMap<String,", 1),
    ] {
      let mut from = 0;
      while let Some(rel) = compact[from ..].find(needle) {
        let start = from + rel + needle.len();
        let mut end = compact.len();
        let mut d = depth;
        for (i, ch) in compact[start ..].char_indices() {
          match ch {
            '(' | '[' | '<' => d += 1,
            ')' | ']' | '>' => {
              d -= 1;
              if d == 0 {
                end = start + i;
                break;
              }
            },
            _ => {},
          }
        }
        let window = &compact[start .. end];
        if body_has_token(window, name) || body_has_token(window, "Self") {
          return true;
        }
        from = start;
      }
    }
    false
  }

  /// Blank out comments and string/char literal contents (newlines and
  /// length preserved), so keyword and brace matching below see code
  /// only and fixture text such as `"enum Json"` cannot false-positive.
  fn clean_source(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = chars.clone();
    let blank = |out: &mut [char], i: usize| {
      if out[i] != '\n' {
        out[i] = ' ';
      }
    };
    let mut state = CleanState::Code;
    let mut escaped = false;
    let mut i = 0;
    while i < chars.len() {
      match state {
        CleanState::Code =>
          if chars[i] == '/' && chars.get(i + 1) == Some(&'/') {
            blank(&mut out, i);
            blank(&mut out, i + 1);
            state = CleanState::LineComment;
            i += 2;
          } else if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            blank(&mut out, i);
            blank(&mut out, i + 1);
            state = CleanState::BlockComment(1);
            i += 2;
          } else if let Some((next_state, next_i)) = open_literal(&chars, &mut out, i) {
            state = next_state;
            escaped = false;
            i = next_i;
          } else {
            i += 1;
          },
        CleanState::Str | CleanState::CharLiteral => {
          let closer = if state == CleanState::Str { '"' } else { '\'' };
          blank(&mut out, i);
          let was_escaped = escaped;
          escaped = !was_escaped && chars[i] == '\\';
          if !was_escaped && chars[i] == closer {
            state = CleanState::Code;
          }
          if chars[i] == '\n' {
            state = CleanState::Code;
          }
          i += 1;
        },
        CleanState::Raw(hashes) => {
          blank(&mut out, i);
          if chars[i] == '"' && (0 .. hashes).all(|k| chars.get(i + 1 + k) == Some(&'#')) {
            for slot in &mut out[i + 1 ..= i + hashes] {
              *slot = ' ';
            }
            state = CleanState::Code;
            i += hashes + 1;
          } else {
            i += 1;
          }
        },
        CleanState::LineComment => {
          if chars[i] == '\n' {
            state = CleanState::Code;
          } else {
            blank(&mut out, i);
          }
          i += 1;
        },
        CleanState::BlockComment(depth) => {
          blank(&mut out, i);
          if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            blank(&mut out, i + 1);
            state = CleanState::BlockComment(depth + 1);
            i += 2;
          } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
            blank(&mut out, i + 1);
            state = if depth <= 1 {
              CleanState::Code
            } else {
              CleanState::BlockComment(depth - 1)
            };
            i += 2;
          } else {
            i += 1;
          }
        },
      }
    }
    out.into_iter().collect()
  }

  /// Lexer states for [`clean_source`].
  #[derive(Clone, Copy, PartialEq, Eq)]
  enum CleanState {
    Code,
    Str,
    Raw(usize),
    LineComment,
    BlockComment(usize),
    CharLiteral,
  }

  /// If a string/char literal opens at `i`, blank its opener in `out`
  /// and return the state to enter plus the next index to scan.
  fn open_literal(chars: &[char], out: &mut [char], i: usize) -> Option<(CleanState, usize)> {
    let prev_is_ident = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
    if let Some(hashes) = raw_string_hashes(chars, i) {
      let quote = i + usize::from(chars[i] == 'b') + 1 + hashes;
      for slot in &mut out[i ..= quote] {
        if *slot != '\n' {
          *slot = ' ';
        }
      }
      return Some((CleanState::Raw(hashes), quote + 1));
    }
    if chars[i] == '"' || (chars[i] == 'b' && chars.get(i + 1) == Some(&'"') && !prev_is_ident) {
      let quote = if chars[i] == 'b' {
        out[i] = ' ';
        i + 1
      } else {
        i
      };
      out[quote] = ' ';
      return Some((CleanState::Str, quote + 1));
    }
    if chars[i] == '\'' && is_char_literal(chars, i) {
      out[i] = ' ';
      return Some((CleanState::CharLiteral, i + 1));
    }
    None
  }

  fn raw_string_hashes(chars: &[char], i: usize) -> Option<usize> {
    let is_ident = |ch: char| ch.is_alphanumeric() || ch == '_';
    if i > 0 && is_ident(chars[i - 1]) {
      return None;
    }
    let mut j = i;
    if chars[j] == 'b' {
      j += 1;
    }
    if chars.get(j) != Some(&'r') {
      return None;
    }
    j += 1;
    let mut hashes = 0;
    while chars.get(j) == Some(&'#') {
      hashes += 1;
      j += 1;
    }
    if chars.get(j) == Some(&'"') {
      Some(hashes)
    } else {
      None
    }
  }

  /// A `'` starts a char literal when it is `'\…'` (an escape, closed
  /// within a few chars) or `'x'`; lifetimes (`'a`, `'static`) are not.
  fn is_char_literal(chars: &[char], i: usize) -> bool {
    if chars.get(i + 1) == Some(&'\\') {
      let mut j = i + 2;
      while j < chars.len() && j < i + 10 && chars[j] != '\'' && chars[j] != '\n' {
        j += 1;
      }
      chars.get(j) == Some(&'\'')
    } else {
      chars.get(i + 2) == Some(&'\'') && chars.get(i + 1).is_some_and(|ch| *ch != '\'')
    }
  }

  fn find_byte(bytes: &[u8], needle: u8, from: usize) -> Option<usize> {
    bytes[from ..]
      .iter()
      .position(|b| *b == needle)
      .map(|p| p + from)
  }

  fn find_subslice(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len().saturating_sub(from) {
      return None;
    }
    haystack[from ..]
      .windows(needle.len())
      .position(|window| window == needle)
      .map(|p| p + from)
  }

  fn find_keyword(bytes: &[u8], keyword: &[u8], from: usize) -> Option<usize> {
    let mut pos = from;
    while let Some(start) = find_subslice(bytes, keyword, pos) {
      let before_ok = start == 0 || !is_ident_continue(bytes[start - 1]);
      let end = start + keyword.len();
      let after_ok = end >= bytes.len() || !is_ident_continue(bytes[end]);
      if before_ok && after_ok {
        return Some(start);
      }
      pos = start + 1;
    }
    None
  }

  fn parse_ident(bytes: &[u8], from: usize) -> Option<(&str, usize)> {
    let mut i = from;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
      i += 1;
    }
    if i >= bytes.len() || !is_ident_start(bytes[i]) {
      return None;
    }
    let start = i;
    while i < bytes.len() && is_ident_continue(bytes[i]) {
      i += 1;
    }
    std::str::from_utf8(&bytes[start .. i])
      .ok()
      .map(|name| (name, i))
  }

  fn matching_brace(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth: i32 = 0;
    for (i, &byte) in bytes.iter().enumerate().skip(open) {
      match byte {
        b'{' => depth += 1,
        b'}' => {
          depth -= 1;
          if depth == 0 {
            return Some(i);
          }
        },
        _ => {},
      }
    }
    None
  }

  fn line_of(bytes: &[u8], index: usize) -> usize {
    let mut line = 1;
    for &byte in &bytes[.. index.min(bytes.len())] {
      if byte == b'\n' {
        line += 1;
      }
    }
    line
  }

  fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
  }

  fn is_ident_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
  }
}
