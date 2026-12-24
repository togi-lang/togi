//! `ast-grep-core` adapter over togi's lossless rowan CST.
//!
//! `TogiLang`/`TogiDoc` let ast-grep pattern matching and rewriting run
//! directly on the trees `togi_syntax::parse` produces — no tree-sitter
//! grammar involved. Patterns parse as the [`TogiLang`]'s file kind
//! (`.tgx` patterns may spell JSX); target documents keep the
//! [`FileKind`] they were created with, including across `do_edit`
//! reparses.

use std::{
  borrow::Cow,
  collections::BTreeMap,
  hash::{Hash, Hasher},
  marker::PhantomData,
  ops::Range,
  rc::Rc,
  sync::{
    Arc,
    OnceLock,
    atomic::{AtomicU32, Ordering},
  },
};

use ast_grep_core::{
  Position,
  language::Language,
  matcher::{Pattern, PatternBuilder, PatternError},
  source::{Doc, Edit, SgNode},
};
use togi_syntax::{
  AstNode as _,
  FileKind,
  TogiBinaryExpression,
  TogiCallExpression,
  TogiFnDeclaration,
  TogiForStatement,
  TogiIfExpression,
  TogiIndexExpression,
  TogiLetStatement,
  TogiMatchArm,
  TogiMemberExpression,
  TogiParameter,
  TogiSyntaxElement,
  TogiSyntaxKind,
  TogiSyntaxNode,
  TogiSyntaxToken,
};

/// The togi language for ast-grep: kinds come from [`TogiSyntaxKind`],
/// metavariables use the `λ` expando because the togi lexer is happiest
/// with it in identifier position after `$` is rewritten away.
#[derive(Debug, Clone)]
pub struct TogiLang {
  kind: FileKind,
  /// Chosen metavariable expando for the pattern currently being
  /// built. `pre_process_pattern` picks a collision-free candidate
  /// (see `choose_expando`) and `build_pattern` reads the same value
  /// through clones sharing this cell, because ast-grep identifies
  /// metavars in the pattern doc via `expando_char`. Pattern nodes
  /// store the extracted variable names, so overwriting the cell for
  /// the next pattern cannot affect already-built patterns.
  expando: Arc<AtomicU32>,
}

impl Default for TogiLang {
  fn default() -> Self {
    Self::new(FileKind::Tg)
  }
}

/// Equality and hashing cover the file kind only: the expando cell is
/// per-pattern scratch shared between `pre_process_pattern` and
/// `build_pattern`, not language identity, and hashing it would
/// change while a cloned lang lives in a collection.
impl PartialEq for TogiLang {
  fn eq(&self, other: &Self) -> bool {
    self.kind == other.kind
  }
}

impl Eq for TogiLang {}

impl Hash for TogiLang {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.kind.hash(state);
  }
}

impl TogiLang {
  /// The language whose patterns parse as `kind` sources (`.tg`
  /// patterns cannot spell JSX; `.tgx` patterns can).
  #[must_use]
  pub fn new(kind: FileKind) -> Self {
    Self {
      kind,
      expando: Arc::new(AtomicU32::new(u32::from(EXPANDO))),
    }
  }

  /// The file kind patterns for this language parse as.
  #[must_use]
  pub const fn file_kind(&self) -> FileKind {
    self.kind
  }

  fn expando_char_value(&self) -> char {
    char::from_u32(self.expando.load(Ordering::Relaxed)).unwrap_or(EXPANDO)
  }

  fn set_expando(&self, expando: char) {
    self.expando.store(u32::from(expando), Ordering::Relaxed);
  }
}

/// Any `language:` value deserializes to [`TogiLang`]: togi is the
/// only language this adapter serves, so the ast-grep rule format's
/// language tag carries no information here (rule parsing also
/// injects it when absent — see `crate::astgrep_rule`).
impl<'de> serde::Deserialize<'de> for TogiLang {
  fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
  where
    D: serde::Deserializer<'de>,
  {
    struct AnyLanguage;
    impl serde::de::Visitor<'_> for AnyLanguage {
      type Value = TogiLang;

      fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a language name")
      }

      fn visit_str<E>(self, _value: &str) -> Result<TogiLang, E> {
        Ok(TogiLang::default())
      }

      fn visit_string<E>(self, _value: String) -> Result<TogiLang, E> {
        Ok(TogiLang::default())
      }
    }
    deserializer.deserialize_any(AnyLanguage)
  }
}

/// An ast-grep document over one togi parse tree.
#[derive(Debug, Clone)]
pub struct TogiDoc {
  src: String,
  text: Rc<str>,
  kind: FileKind,
  lang: TogiLang,
  root: TogiSyntaxNode,
}

impl TogiDoc {
  /// Parses `src` as the given file kind (`.tg` or `.tgx`).
  #[must_use]
  pub fn new(src: String, kind: FileKind) -> Self {
    Self::with_lang(src, TogiLang::new(kind))
  }

  /// A document carrying `lang` (instead of a fresh one), so a
  /// pattern doc shares the expando cell `pre_process_pattern` set
  /// on the language the pattern was compiled with.
  fn with_lang(src: String, lang: TogiLang) -> Self {
    let kind = lang.file_kind();
    let root = togi_syntax::parse(&src, kind).syntax();
    Self {
      text: Rc::from(src.as_str()),
      src,
      kind,
      lang,
      root,
    }
  }

  /// The current source text (updated by `do_edit`).
  #[must_use]
  pub fn source(&self) -> &str {
    &self.src
  }

  /// The file kind this document parses as.
  #[must_use]
  pub const fn file_kind(&self) -> FileKind {
    self.kind
  }
}

/// Metavariable expando: `$X` in a pattern becomes `λX` before parsing.
const EXPANDO: char = '\u{3bb}';

/// Expando candidates in preference order. Every candidate is a
/// Unicode `ID_Start` character (so the togi lexer accepts it in
/// identifier position, like `λ`); `choose_expando` picks the first
/// candidate absent from the pattern so a literal `λ` in user code
/// is never mistaken for a metavariable.
const EXPANDO_CANDIDATES: &[char] = &[
  '\u{3bb}', // λ
  '\u{b5}',  // µ
  '\u{3a9}', // Ω
  '\u{3c0}', // π
  '\u{3b8}', // θ
  '\u{3c6}', // φ
  '\u{3c8}', // ψ
  '\u{3c9}', // ω
  '\u{39b}', // Λ
  '\u{394}', // Δ
];

/// The first expando candidate not occurring anywhere in `query`
/// (conservatively including inside strings and comments), or
/// `None` when the pattern uses every candidate.
fn choose_expando(query: &str) -> Option<char> {
  EXPANDO_CANDIDATES
    .iter()
    .copied()
    .find(|candidate| !query.contains(*candidate))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StrKind {
  /// `'...'`: escapes and `{...}` interpolations are code again.
  Single,
  /// `"..."`: no interpolation.
  Double,
  /// `` `...` ``: escapes and `${...}` interpolations are code again.
  Backtick,
  /// `'''...'''`: like `Single`, but line breaks are content.
  Triple,
  /// `r'...'` / `r'''...'''` with `hashes` `#`s after the opening
  /// quote: no escapes, no interpolation.
  Raw { hashes: usize, triple: bool },
}

#[derive(Debug, Clone, Copy)]
enum Frame {
  /// Ordinary code. An interpolation frame ends at its matching `}`.
  Code {
    interp: bool,
    depth: usize,
  },
  Str(StrKind),
}

/// Rewrites every `$` in code position to `expando`, leaving `$`
/// inside string literals and comments untouched (a pattern for the
/// literal text `'$5'` must match that text, not a capture).
/// String interpolations (`{...}` in `'...'`/`'''...'''`, `${...}`
/// in `` `...` ``) switch back to code, matching the togi lexer.
/// Returns the rewritten text and whether any code `$` was found.
/// This is a simple scan, not the togi lexer: JSX text and other
/// context-sensitive shapes are treated as code.
#[allow(
  clippy::too_many_lines,
  reason = "one scan loop over code/string/comment contexts; splitting it would thread the frame stack through every helper"
)]
fn rewrite_metavar_dollars(query: &str, expando: char) -> (String, bool) {
  let chars: Vec<char> = query.chars().collect();
  let starts_with = |at: usize, pat: &str| {
    pat
      .chars()
      .enumerate()
      .all(|(offset, c)| chars.get(at + offset) == Some(&c))
  };
  let mut out = String::with_capacity(query.len());
  let mut has_code_dollar = false;
  let mut stack: Vec<Frame> = vec![Frame::Code {
    interp: false,
    depth: 0,
  }];
  let mut i = 0_usize;
  while i < chars.len() {
    let Some(frame) = stack.last().copied() else {
      break;
    };
    let c = chars[i];
    match frame {
      Frame::Code { interp, depth } =>
        if starts_with(i, "//") {
          while i < chars.len() && chars[i] != '\n' {
            out.push(chars[i]);
            i += 1;
          }
        } else if starts_with(i, "/*") {
          out.push_str("/*");
          i += 2;
          while i < chars.len() && !starts_with(i, "*/") {
            out.push(chars[i]);
            i += 1;
          }
          if i < chars.len() {
            out.push_str("*/");
            i += 2;
          }
        } else if c == '$' {
          out.push(expando);
          has_code_dollar = true;
          i += 1;
        } else if c == '\'' && starts_with(i, "'''") {
          out.push_str("'''");
          i += 3;
          stack.push(Frame::Str(StrKind::Triple));
        } else if c == '\'' {
          out.push(c);
          i += 1;
          stack.push(Frame::Str(StrKind::Single));
        } else if c == '"' {
          out.push(c);
          i += 1;
          stack.push(Frame::Str(StrKind::Double));
        } else if c == '`' {
          out.push(c);
          i += 1;
          stack.push(Frame::Str(StrKind::Backtick));
        } else if c == 'r'
          && !out
            .chars()
            .next_back()
            .is_some_and(|prev| prev.is_alphanumeric() || prev == '_' || prev == '$')
          && let Some(raw) = raw_string_prefix(&chars, i)
        {
          let (prefix_len, kind) = raw;
          out.extend(&chars[i .. i + prefix_len]);
          i += prefix_len;
          stack.push(Frame::Str(kind));
        } else if c == '{' {
          out.push(c);
          i += 1;
          if interp && let Some(Frame::Code { depth: d, .. }) = stack.last_mut() {
            *d += 1;
          }
        } else if c == '}' && interp {
          out.push(c);
          i += 1;
          if depth == 0 {
            stack.pop();
          } else if let Some(Frame::Code { depth: d, .. }) = stack.last_mut() {
            *d -= 1;
          }
        } else {
          out.push(c);
          i += 1;
        },
      Frame::Str(StrKind::Raw { hashes, triple }) => {
        if triple && starts_with(i, "'''") {
          out.push_str("'''");
          i += 3;
          stack.pop();
        } else if !triple && c == '\'' && (0 .. hashes).all(|n| chars.get(i + 1 + n) == Some(&'#'))
        {
          // Closing quote followed by at least `hashes` `#`s;
          // consume exactly the delimiter the lexer would.
          out.push('\'');
          out.extend(std::iter::repeat_n('#', hashes));
          i += 1 + hashes;
          stack.pop();
        } else if !triple && c == '\n' {
          out.push(c);
          i += 1;
          stack.pop();
        } else {
          out.push(c);
          i += 1;
        }
      },
      Frame::Str(kind) => {
        if c == '\\' {
          out.push(c);
          i += 1;
          if i < chars.len() {
            let escaped = chars[i];
            out.push(escaped);
            i += 1;
            // `\u{...}` in a single-quoted string is an escape, not
            // an interpolation opener.
            if escaped == 'u' && chars.get(i) == Some(&'{') {
              while i < chars.len() {
                let inner = chars[i];
                out.push(inner);
                i += 1;
                if inner == '}' {
                  break;
                }
              }
            }
          }
        } else if kind == StrKind::Triple && starts_with(i, "'''") {
          out.push_str("'''");
          i += 3;
          stack.pop();
        } else if (kind == StrKind::Single && c == '\'')
          || (kind == StrKind::Double && c == '"')
          || (kind == StrKind::Backtick && c == '`')
        {
          out.push(c);
          i += 1;
          stack.pop();
        } else if matches!(kind, StrKind::Single | StrKind::Triple) && c == '{' {
          out.push(c);
          i += 1;
          stack.push(Frame::Code {
            interp: true,
            depth: 0,
          });
        } else if kind == StrKind::Backtick && c == '$' && chars.get(i + 1) == Some(&'{') {
          out.push_str("${");
          i += 2;
          stack.push(Frame::Code {
            interp: true,
            depth: 0,
          });
        } else if !matches!(kind, StrKind::Triple) && c == '\n' {
          // Unterminated single-line string: the lexer errors, but
          // resuming in code keeps the scan total.
          out.push(c);
          i += 1;
          stack.pop();
        } else {
          out.push(c);
          i += 1;
        }
      },
    }
  }
  out.extend(&chars[i ..]);
  (out, has_code_dollar)
}

/// If a raw-string prefix (`r'`, `r#'`, `r'''`, ...) starts at
/// `chars[i]` (which is `r`), its length in chars and string kind.
fn raw_string_prefix(chars: &[char], i: usize) -> Option<(usize, StrKind)> {
  let mut j = i + 1;
  while chars.get(j) == Some(&'#') {
    j += 1;
  }
  let hashes = j - (i + 1);
  if chars[j ..].starts_with(&['\'', '\'', '\'']) {
    Some((j + 3 - i, StrKind::Raw {
      hashes,
      triple: true,
    }))
  } else if chars.get(j) == Some(&'\'') {
    Some((j + 1 - i, StrKind::Raw {
      hashes,
      triple: false,
    }))
  } else {
    None
  }
}

/// Display name for a kind: the token text for punctuation/keywords,
/// otherwise the variant name (unique per kind).
fn kind_name(kind: TogiSyntaxKind) -> String {
  kind
    .to_string()
    .map_or_else(|| format!("{kind:?}"), str::to_owned)
}

fn kind_table() -> &'static BTreeMap<String, u16> {
  static TABLE: OnceLock<BTreeMap<String, u16>> = OnceLock::new();
  TABLE.get_or_init(|| {
    let mut map = BTreeMap::new();
    for raw in 0_u16 .. u16::from(TogiSyntaxKind::__LAST) {
      let kind = TogiSyntaxKind::from(raw);
      map.insert(kind_name(kind), raw);
    }
    map
  })
}

/// Field labels for the core kinds dispatched in
/// `TogiNode::child_by_field_label`. A label's index is its field id:
/// `field_to_id` and `child_by_field_id` are inverse over this table.
/// Labels are the generated accessor names on those kinds (token
/// accessors included, e.g. `operator`, `dot_token`).
const FIELD_LABELS: &[&str] = &[
  "callee",
  "arguments",
  "object",
  "dot_token",
  "member",
  "type_arguments",
  "l_brack_token",
  "index",
  "r_brack_token",
  "let_token",
  "pattern",
  "type_annotation",
  "eq_token",
  "initializer",
  "else_clause",
  "attributes",
  "export_token",
  "fn_token",
  "receiver",
  "name",
  "type_parameters",
  "parameters",
  "return_type",
  "effects",
  "body",
  "guard",
  "fat_arrow_token",
  "comma_token",
  "for_token",
  "in_token",
  "iterable",
  "if_token",
  "condition",
  "then_branch",
  "else_branch",
  "left",
  "operator",
  "right",
];

fn field_id_for_label(label: &str) -> Option<u16> {
  FIELD_LABELS
    .iter()
    .position(|&known| known == label)
    .map(|index| u16::try_from(index).unwrap_or(u16::MAX))
}

fn field_label(field_id: u16) -> Option<&'static str> {
  FIELD_LABELS.get(usize::from(field_id)).copied()
}

#[derive(Clone)]
enum El {
  Node(TogiSyntaxNode),
  Token(TogiSyntaxToken),
}

/// `SgNode` wrapper over a rowan element, used as `TogiDoc`'s node type.
/// Carries the document text so positions can be computed without
/// re-borrowing the owning `TogiDoc`.
#[derive(Clone)]
pub struct TogiNode<'r> {
  el: El,
  src: Rc<str>,
  _marker: PhantomData<&'r ()>,
}

impl TogiNode<'_> {
  fn node(node: TogiSyntaxNode, src: &Rc<str>) -> Self {
    Self {
      el: El::Node(node),
      src: src.clone(),
      _marker: PhantomData,
    }
  }

  fn elem(src: &Rc<str>, element: TogiSyntaxElement) -> Self {
    match element {
      TogiSyntaxElement::Node(node) => Self::node(node, src),
      TogiSyntaxElement::Token(token) => Self::token(token, src),
    }
  }

  fn token(token: TogiSyntaxToken, src: &Rc<str>) -> Self {
    Self {
      el: El::Token(token),
      src: src.clone(),
      _marker: PhantomData,
    }
  }

  fn wrap_node(&self, node: TogiSyntaxNode) -> Self {
    Self::node(node, &self.src)
  }

  fn wrap_token(&self, token: TogiSyntaxToken) -> Self {
    Self::token(token, &self.src)
  }

  /// The child for `label` on a core kind, via the generated node
  /// accessors. Ungram slot indices are not child indices (absent
  /// optionals are slot 255), so this dispatches by cast + accessor
  /// rather than by position. Unknown kind or label yields `None`;
  /// list fields (e.g. `arguments`, `parameters`) yield the list node.
  #[allow(
    clippy::too_many_lines,
    reason = "one match arm per core kind, one line per accessor"
  )]
  fn child_by_field_label(&self, label: &str) -> Option<Self> {
    let El::Node(node) = &self.el else {
      return None;
    };
    let node = node.clone();
    match node.kind() {
      TogiSyntaxKind::TOGI_CALL_EXPRESSION => {
        let call = TogiCallExpression::cast(node)?;
        match label {
          "callee" => call.callee().ok().map(|value| self.wrap_node(value.into())),
          "arguments" => call
            .arguments()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          _ => None,
        }
      },
      TogiSyntaxKind::TOGI_MEMBER_EXPRESSION => {
        let member = TogiMemberExpression::cast(node)?;
        match label {
          "object" => member
            .object()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "dot_token" => member.dot_token().ok().map(|value| self.wrap_token(value)),
          "member" => member
            .member()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "type_arguments" => member
            .type_arguments()
            .map(|value| self.wrap_node(value.into())),
          _ => None,
        }
      },
      TogiSyntaxKind::TOGI_INDEX_EXPRESSION => {
        let index = TogiIndexExpression::cast(node)?;
        match label {
          "object" => index
            .object()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "l_brack_token" => index
            .l_brack_token()
            .ok()
            .map(|value| self.wrap_token(value)),
          "index" => index.index().ok().map(|value| self.wrap_node(value.into())),
          "r_brack_token" => index
            .r_brack_token()
            .ok()
            .map(|value| self.wrap_token(value)),
          _ => None,
        }
      },
      TogiSyntaxKind::TOGI_LET_STATEMENT => {
        let stmt = TogiLetStatement::cast(node)?;
        match label {
          "let_token" => stmt.let_token().ok().map(|value| self.wrap_token(value)),
          "pattern" => stmt
            .pattern()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "type_annotation" => stmt
            .type_annotation()
            .map(|value| self.wrap_node(value.into())),
          "eq_token" => stmt.eq_token().ok().map(|value| self.wrap_token(value)),
          "initializer" => stmt
            .initializer()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "else_clause" => stmt.else_clause().map(|value| self.wrap_node(value.into())),
          _ => None,
        }
      },
      TogiSyntaxKind::TOGI_FN_DECLARATION => {
        let func = TogiFnDeclaration::cast(node)?;
        match label {
          "attributes" => func.attributes().map(|value| self.wrap_node(value.into())),
          "export_token" => func.export_token().map(|value| self.wrap_token(value)),
          "fn_token" => func.fn_token().ok().map(|value| self.wrap_token(value)),
          "receiver" => func.receiver().map(|value| self.wrap_node(value.into())),
          "name" => func.name().ok().map(|value| self.wrap_node(value.into())),
          "type_parameters" => func
            .type_parameters()
            .map(|value| self.wrap_node(value.into())),
          "parameters" => func
            .parameters()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "return_type" => func.return_type().map(|value| self.wrap_node(value.into())),
          "effects" => func.effects().map(|value| self.wrap_node(value.into())),
          "body" => func.body().ok().map(|value| self.wrap_node(value.into())),
          _ => None,
        }
      },
      TogiSyntaxKind::TOGI_PARAMETER => {
        let param = TogiParameter::cast(node)?;
        match label {
          "pattern" => param
            .pattern()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "type_annotation" => param
            .type_annotation()
            .map(|value| self.wrap_node(value.into())),
          _ => None,
        }
      },
      TogiSyntaxKind::TOGI_MATCH_ARM => {
        let arm = TogiMatchArm::cast(node)?;
        match label {
          "pattern" => arm.pattern().ok().map(|value| self.wrap_node(value.into())),
          "guard" => arm.guard().map(|value| self.wrap_node(value.into())),
          "fat_arrow_token" => arm
            .fat_arrow_token()
            .ok()
            .map(|value| self.wrap_token(value)),
          "body" => arm.body().ok().map(|value| self.wrap_node(value.into())),
          "comma_token" => arm.comma_token().map(|value| self.wrap_token(value)),
          _ => None,
        }
      },
      TogiSyntaxKind::TOGI_FOR_STATEMENT => {
        let stmt = TogiForStatement::cast(node)?;
        match label {
          "for_token" => stmt.for_token().ok().map(|value| self.wrap_token(value)),
          "pattern" => stmt
            .pattern()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "in_token" => stmt.in_token().ok().map(|value| self.wrap_token(value)),
          "iterable" => stmt
            .iterable()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "body" => stmt.body().ok().map(|value| self.wrap_node(value.into())),
          _ => None,
        }
      },
      TogiSyntaxKind::TOGI_IF_EXPRESSION => {
        let expr = TogiIfExpression::cast(node)?;
        match label {
          "if_token" => expr.if_token().ok().map(|value| self.wrap_token(value)),
          "condition" => expr
            .condition()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "then_branch" => expr
            .then_branch()
            .ok()
            .map(|value| self.wrap_node(value.into())),
          "else_branch" => expr.else_branch().map(|value| self.wrap_node(value.into())),
          _ => None,
        }
      },
      TogiSyntaxKind::TOGI_BINARY_EXPRESSION => {
        let expr = TogiBinaryExpression::cast(node)?;
        match label {
          "left" => expr.left().ok().map(|value| self.wrap_node(value.into())),
          "operator" => expr.operator().ok().map(|value| self.wrap_token(value)),
          "right" => expr.right().ok().map(|value| self.wrap_node(value.into())),
          _ => None,
        }
      },
      _ => None,
    }
  }

  fn kind(&self) -> TogiSyntaxKind {
    match &self.el {
      El::Node(node) => node.kind(),
      El::Token(token) => token.kind(),
    }
  }

  /// Trimmed range: leading/trailing trivia excluded. Untrimmed token
  /// text would include that trivia and break terminal comparison.
  fn offset_range(&self) -> Range<usize> {
    let range = match &self.el {
      El::Node(node) => node.text_trimmed_range(),
      El::Token(token) => token.text_trimmed_range(),
    };
    usize::try_from(u32::from(range.start())).unwrap_or(0)
      .. usize::try_from(u32::from(range.end())).unwrap_or(0)
  }

  fn pos(&self, offset: usize) -> Position {
    let offset = offset.min(self.src.len());
    let offset = floor_char_boundary(&self.src, offset);
    let upto = &self.src[.. offset];
    let line = upto.matches('\n').count();
    let line_start = upto.rfind('\n').map_or(0, |i| i + 1);
    Position::new(line, offset - line_start, offset)
  }
}

/// Largest char boundary at or below `offset` (offsets from the parser
/// are boundaries already; this only guards against slicing panics).
const fn floor_char_boundary(src: &str, mut offset: usize) -> usize {
  if offset >= src.len() {
    return src.len();
  }
  while offset > 0 && !src.is_char_boundary(offset) {
    offset -= 1;
  }
  offset
}

impl<'r> SgNode<'r> for TogiNode<'r> {
  fn parent(&self) -> Option<Self> {
    match &self.el {
      El::Node(node) => node.parent().map(|p| Self::node(p, &self.src)),
      El::Token(token) => token.parent().map(|p| Self::node(p, &self.src)),
    }
  }

  fn children(&self) -> impl ExactSizeIterator<Item = Self> {
    match &self.el {
      El::Node(node) => {
        // EOF filtered: PatternBuilder::single rejects a pattern root
        // with two children, and the EOF token is always present. The
        // Vec is needed for the ExactSizeIterator bound (Filter is not
        // ExactSizeIterator).
        #[allow(clippy::needless_collect, reason = "ExactSizeIterator bound")]
        let children: Vec<Self> = node
          .children_with_tokens()
          .map(|element| Self::elem(&self.src, element))
          .filter(|child| child.kind() != TogiSyntaxKind::EOF)
          .collect();
        children.into_iter()
      },
      El::Token(_) => Vec::new().into_iter(),
    }
  }

  fn kind(&self) -> Cow<'_, str> {
    Cow::Owned(kind_name(self.kind()))
  }

  fn kind_id(&self) -> u16 {
    u16::from(self.kind())
  }

  fn node_id(&self) -> usize {
    // biome_rowan exposes no green-node pointer, but its `Hash`/`Eq`
    // for nodes and tokens are defined on the identity key (green
    // pointer + offset), so hashing the element gives sound identity:
    // the same element reached twice hashes equal, distinct zero-width
    // siblings hash differently.
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    match &self.el {
      El::Node(node) => {
        false.hash(&mut hasher);
        node.hash(&mut hasher);
      },
      El::Token(token) => {
        true.hash(&mut hasher);
        token.hash(&mut hasher);
      },
    }
    usize::try_from(hasher.finish()).unwrap_or(usize::MAX)
  }

  fn range(&self) -> Range<usize> {
    self.offset_range()
  }

  fn start_pos(&self) -> Position {
    self.pos(self.offset_range().start)
  }

  fn end_pos(&self) -> Position {
    self.pos(self.offset_range().end)
  }

  fn is_named(&self) -> bool {
    let kind = self.kind();
    !kind.is_punct()
      && !kind.is_comment()
      && !matches!(
        kind,
        TogiSyntaxKind::NEWLINE | TogiSyntaxKind::WHITESPACE | TogiSyntaxKind::EOF
      )
  }

  fn is_error(&self) -> bool {
    matches!(
      self.kind(),
      TogiSyntaxKind::TOGI_BOGUS
        | TogiSyntaxKind::TOGI_BOGUS_EXPRESSION
        | TogiSyntaxKind::TOGI_BOGUS_ITEM
        | TogiSyntaxKind::TOGI_BOGUS_MATCH_ARM
        | TogiSyntaxKind::TOGI_BOGUS_PATTERN
        | TogiSyntaxKind::TOGI_BOGUS_STATEMENT
        | TogiSyntaxKind::TOGI_BOGUS_TYPE
    )
  }

  fn field(&self, name: &str) -> Option<Self> {
    self.child_by_field_label(name)
  }

  fn field_children(&self, field_id: Option<u16>) -> impl Iterator<Item = Self> {
    field_id
      .and_then(|id| self.child_by_field_id(id))
      .into_iter()
  }

  fn child_by_field_id(&self, field_id: u16) -> Option<Self> {
    self.child_by_field_label(field_label(field_id)?)
  }
}

impl Doc for TogiDoc {
  type Lang = TogiLang;
  type Node<'r> = TogiNode<'r>;
  type Source = String;

  fn get_lang(&self) -> &TogiLang {
    &self.lang
  }

  fn get_source(&self) -> &String {
    &self.src
  }

  fn do_edit(&mut self, edit: &Edit<String>) -> Result<(), String> {
    let end = edit
      .position
      .checked_add(edit.deleted_length)
      .filter(|end| {
        *end <= self.src.len()
          && self.src.is_char_boundary(edit.position)
          && self.src.is_char_boundary(*end)
      })
      .ok_or_else(|| {
        format!(
          "edit out of bounds: position {} deleted {} in {} bytes",
          edit.position,
          edit.deleted_length,
          self.src.len()
        )
      })?;
    let text = String::from_utf8_lossy(&edit.inserted_text).into_owned();
    self.src.replace_range(edit.position .. end, &text);
    self.text = Rc::from(self.src.as_str());
    // `parse` never fails: broken input yields bogus nodes, and the
    // tree always holds every byte. Diagnostics are not needed here.
    self.root = togi_syntax::parse(&self.src, self.kind).syntax();
    Ok(())
  }

  fn root_node(&self) -> TogiNode<'_> {
    TogiNode::node(self.root.clone(), &self.text)
  }

  fn get_node_text<'a>(&'a self, node: &TogiNode<'a>) -> Cow<'a, str> {
    self
      .src
      .get(node.range())
      .map_or(Cow::Borrowed(""), Cow::Borrowed)
  }
}

impl Language for TogiLang {
  fn kind_to_id(&self, kind: &str) -> u16 {
    kind_table().get(kind).copied().unwrap_or(u16::MAX)
  }

  fn field_to_id(&self, field: &str) -> Option<u16> {
    field_id_for_label(field)
  }

  fn build_pattern(&self, builder: &PatternBuilder) -> Result<Pattern, PatternError> {
    let expando = self.expando_char_value();
    builder.build(|src| {
      if expando == '\0' {
        return Err(
          "pattern uses every metavariable expando candidate, \
           so no collision-free expando exists"
            .to_owned(),
        );
      }
      // A pattern that does not parse in this kind is a rule error,
      // not a pattern that silently matches nothing: togi's parser
      // is error-recovering, so without this check bogus fragments
      // compile into useless patterns. Habit diagnostics
      // (`togi/habit-…`, JS-isms the grammar still trees) do not
      // invalidate the fragment's tree and are ignored.
      let parsed = togi_syntax::parse(src, self.kind);
      if let Some(diagnostic) = parsed
        .diagnostics()
        .iter()
        .find(|diagnostic| !diagnostic.code().starts_with("togi/habit-"))
      {
        let shown = src.replace(expando, "$");
        let ext = match self.kind {
          FileKind::Tg => ".tg",
          FileKind::Tgx => ".tgx",
        };
        return Err(format!(
          "pattern `{shown}` does not parse as {ext}: {}: {}",
          diagnostic.code(),
          diagnostic.message()
        ));
      }
      Ok(TogiDoc::with_lang(src.to_owned(), self.clone()))
    })
  }

  fn expando_char(&self) -> char {
    self.expando_char_value()
  }

  fn pre_process_pattern<'q>(&self, query: &'q str) -> Cow<'q, str> {
    // Pick a collision-free expando (one absent from the whole
    // pattern) and remember it on this language instance for
    // `build_pattern`: ast-grep re-reads `expando_char` from the
    // pattern doc's language when extracting metavariables. The
    // `'\0'` sentinel means every candidate occurs in the pattern;
    // `build_pattern` turns it into an error instead of silently
    // matching a literal candidate as a metavariable.
    let chosen = choose_expando(query);
    let (rewritten, has_code_dollar) = rewrite_metavar_dollars(query, chosen.unwrap_or(EXPANDO));
    self.set_expando(if has_code_dollar {
      chosen.unwrap_or('\0')
    } else {
      chosen.unwrap_or(EXPANDO)
    });
    if rewritten == query {
      Cow::Borrowed(query)
    } else {
      Cow::Owned(rewritten)
    }
  }
}

#[cfg(test)]
#[allow(
  clippy::disallowed_types,
  reason = "ast-grep's MetaVarEnv converts only into HashMap"
)]
mod tests {
  use std::collections::HashMap;

  use ast_grep_core::{AstGrep, matcher::MatcherExt, replacer::TemplateFix};

  use super::*;

  fn find_env(pattern_src: &str, target: &str, kind: FileKind) -> Option<HashMap<String, String>> {
    let pattern = Pattern::try_new(pattern_src, TogiLang::default()).ok()?;
    let doc = AstGrep::doc(TogiDoc::new(target.to_owned(), kind));
    let matched = pattern.find_node(doc.root())?;
    Some(matched.get_env().clone().into())
  }

  fn find_tg(pattern_src: &str, target: &str) -> Option<HashMap<String, String>> {
    find_env(pattern_src, target, FileKind::Tg)
  }

  #[test]
  fn literal_match_and_mismatch() {
    let target = "fn main() {\n  foo(42)\n}\n";
    assert!(find_tg("foo(42)", target).is_some());
    assert!(find_tg("foo(43)", target).is_none());
  }

  #[test]
  fn meta_var_capture() {
    let env = find_tg("foo($X)", "fn main() {\n  foo(42)\n}\n").expect("must match");
    assert_eq!(env.get("X"), Some(&"42".to_owned()));
  }

  #[test]
  fn nested_capture() {
    let env = find_tg("foo(bar($X))", "fn main() {\n  foo(bar('hi'))\n}\n").expect("must match");
    assert_eq!(env.get("X"), Some(&"'hi'".to_owned()));
  }

  #[test]
  fn s19_capture_does_not_cross_return() {
    let env = find_tg("$X.unwrap()", "fn f() {\n  return foo.unwrap()\n}\n").expect("must match");
    assert_eq!(env.get("X"), Some(&"foo".to_owned()));
  }

  #[test]
  fn multi_capture_matches_argument_list() {
    let env = find_tg("foo($$$ARGS)", "fn main() {\n  foo(1, 2, 3)\n}\n").expect("must match");
    assert_eq!(env.get("ARGS"), Some(&"[1, 2, 3]".to_owned()));
  }

  #[test]
  fn rewrite_bar_to_baz_through_do_edit() {
    let pattern = Pattern::try_new("bar($X)", TogiLang::default()).expect("valid pattern");
    let fix = TemplateFix::try_new("baz($X)", &TogiLang::default()).expect("valid template");
    let mut doc = AstGrep::doc(TogiDoc::new(
      "fn main() {\n  bar(42)\n}\n".to_owned(),
      FileKind::Tg,
    ));
    let replaced = doc.replace(pattern, fix).expect("replace must succeed");
    assert!(replaced);
    assert_eq!(doc.root().get_doc().source(), "fn main() {\n  baz(42)\n}\n");
  }

  #[test]
  fn invalid_pattern_fragment_errors_instead_of_matching_nothing() {
    // `if (( (` is not togi in either kind: pattern compilation must
    // fail (PatternError::Parse), not build a bogus pattern.
    for kind in [FileKind::Tg, FileKind::Tgx] {
      let lang = TogiLang::new(kind);
      let err = Pattern::try_new("if (((", lang).expect_err("invalid pattern must error");
      assert!(err.to_string().contains("does not parse"), "{err}");
    }
    assert!(Pattern::try_new("foo($X)", TogiLang::default()).is_ok());
  }

  #[test]
  fn invalid_pattern_source_errors() {
    // A bare multi-capture cannot be a whole pattern (ast-grep rejects
    // it as RootMultiMetaVar); the error must surface, not panic.
    assert!(Pattern::try_new("$$$ARGS", TogiLang::default()).is_err());
    assert!(Pattern::try_new("$$$", TogiLang::default()).is_err());
  }

  #[test]
  fn rewrite_leaves_dollars_in_strings_and_comments_alone() {
    // `$` is literal inside strings/comments; interpolations are
    // code again, so their `$` still becomes the expando.
    let (rewritten, has_code_dollar) =
      rewrite_metavar_dollars("'$A' \"$B\" `$C ${$D} '$E' /* $F */ // $G\n$H", EXPANDO);
    assert!(has_code_dollar);
    assert_eq!(
      rewritten,
      "'$A' \"$B\" `$C ${\u{3bb}D} '$E' /* $F */ // $G\n\u{3bb}H"
    );
    let (only_literal, has_code_dollar) = rewrite_metavar_dollars("foo('$5') // $X", EXPANDO);
    assert!(!has_code_dollar);
    assert_eq!(only_literal, "foo('$5') // $X");
    // A lone `'` inside a `'''...'''` string is content, not the end.
    let (triple, _) = rewrite_metavar_dollars("'''don't $A''' $B", EXPANDO);
    assert_eq!(triple, "'''don't $A''' \u{3bb}B");
  }

  #[test]
  fn literal_dollar_in_pattern_string_matches_literally() {
    let target = "fn main() {\n  foo('cost $5', 42)\n}\n";
    let env = find_tg("foo('cost $5', $X)", target).expect("literal $ must match");
    assert_eq!(env.get("X"), Some(&"42".to_owned()));
    assert!(find_tg("foo('cost $5', $X)", &target.replace("$5", "$6")).is_none());
  }

  #[test]
  fn literal_lambda_identifier_is_not_a_metavar() {
    // `λX` in the pattern is a literal identifier: a second
    // expando candidate must be chosen so `$Y` still captures.
    let target = "fn main() {\n  foo(λX, 42)\n}\n";
    let env = find_tg("foo(λX, $Y)", target).expect("must match");
    assert_eq!(env.get("Y"), Some(&"42".to_owned()));
    assert!(!env.contains_key("X"), "{env:?}");
    assert!(find_tg("foo(λX, $Y)", "fn main() {\n  foo(99, 42)\n}\n").is_none());
  }

  fn find_kind<'r>(node: &TogiNode<'r>, want: &str) -> Option<TogiNode<'r>> {
    if <TogiNode<'_> as SgNode<'_>>::kind(node).as_ref() == want {
      return Some(node.clone());
    }
    node.children().find_map(|child| find_kind(&child, want))
  }

  fn field_text(src: &str, parent_kind: &str, field: &str) -> Option<String> {
    let doc = TogiDoc::new(src.to_owned(), FileKind::Tg);
    let parent = find_kind(&doc.root_node(), parent_kind)?;
    let child = parent.field(field)?;
    Some(src[child.range()].to_owned())
  }

  #[test]
  #[allow(
    clippy::too_many_lines,
    reason = "table-driven dispatch cases over the core kinds"
  )]
  fn field_dispatch_core_kinds_round_trips_through_ids() {
    let lang = TogiLang::default();
    // (source, parent kind, field, expected trimmed text)
    let cases: &[(&str, &str, &str, &str)] = &[
      (
        "fn main() { foo(42) }\n",
        "TOGI_CALL_EXPRESSION",
        "callee",
        "foo",
      ),
      (
        "fn main() { foo(42, 43) }\n",
        "TOGI_CALL_EXPRESSION",
        "arguments",
        "(42, 43)",
      ),
      (
        "fn main() { let y = obj.member }\n",
        "TOGI_MEMBER_EXPRESSION",
        "object",
        "obj",
      ),
      (
        "fn main() { let y = obj.member }\n",
        "TOGI_MEMBER_EXPRESSION",
        "member",
        "member",
      ),
      (
        "fn main() { let y = obj.member }\n",
        "TOGI_MEMBER_EXPRESSION",
        "dot_token",
        ".",
      ),
      (
        "fn main() { let y = arr[idx] }\n",
        "TOGI_INDEX_EXPRESSION",
        "object",
        "arr",
      ),
      (
        "fn main() { let y = arr[idx] }\n",
        "TOGI_INDEX_EXPRESSION",
        "index",
        "idx",
      ),
      (
        "fn main() { let x = 1 }\n",
        "TOGI_LET_STATEMENT",
        "pattern",
        "x",
      ),
      (
        "fn main() { let x = 1 }\n",
        "TOGI_LET_STATEMENT",
        "initializer",
        "1",
      ),
      ("fn foo(a) { a }\n", "TOGI_FN_DECLARATION", "name", "foo"),
      (
        "fn foo(a) { a }\n",
        "TOGI_FN_DECLARATION",
        "parameters",
        "(a)",
      ),
      ("fn foo(a) { a }\n", "TOGI_FN_DECLARATION", "body", "{ a }"),
      ("fn foo(a) { a }\n", "TOGI_PARAMETER", "pattern", "a"),
      (
        "fn main() { let y = match v { Some(x) => x, _ => 0 } }\n",
        "TOGI_MATCH_ARM",
        "pattern",
        "Some(x)",
      ),
      (
        "fn main() { let y = match v { Some(x) => x, _ => 0 } }\n",
        "TOGI_MATCH_ARM",
        "body",
        "x",
      ),
      (
        "fn main() { for item in items { print(item) } }\n",
        "TOGI_FOR_STATEMENT",
        "pattern",
        "item",
      ),
      (
        "fn main() { for item in items { print(item) } }\n",
        "TOGI_FOR_STATEMENT",
        "iterable",
        "items",
      ),
      (
        "fn main() { for item in items { print(item) } }\n",
        "TOGI_FOR_STATEMENT",
        "body",
        "{ print(item) }",
      ),
      (
        "fn main() { let y = if cond { 1 } }\n",
        "TOGI_IF_EXPRESSION",
        "condition",
        "cond",
      ),
      (
        "fn main() { let y = if cond { 1 } }\n",
        "TOGI_IF_EXPRESSION",
        "then_branch",
        "{ 1 }",
      ),
      (
        "fn main() { let y = a + b }\n",
        "TOGI_BINARY_EXPRESSION",
        "left",
        "a",
      ),
      (
        "fn main() { let y = a + b }\n",
        "TOGI_BINARY_EXPRESSION",
        "operator",
        "+",
      ),
      (
        "fn main() { let y = a + b }\n",
        "TOGI_BINARY_EXPRESSION",
        "right",
        "b",
      ),
    ];
    for &(src, parent_kind, field, expected) in cases {
      assert_eq!(
        field_text(src, parent_kind, field).as_deref(),
        Some(expected),
        "{parent_kind}.{field} in {src:?}"
      );
      // field_to_id -> child_by_field_id round-trip agrees with field().
      let id = lang
        .field_to_id(field)
        .unwrap_or_else(|| panic!("known field {field}"));
      let doc = TogiDoc::new(src.to_owned(), FileKind::Tg);
      let parent = find_kind(&doc.root_node(), parent_kind).expect("parent kind present");
      let by_id = parent.child_by_field_id(id).expect("child by id");
      assert_eq!(&src[by_id.range()], expected, "{parent_kind}.{field} by id");
      let by_name = parent.field(field).expect("child by name");
      assert_eq!(by_id.kind(), by_name.kind());
      assert_eq!(by_id.range(), by_name.range());
      // field_children(Some(id)) yields the single child (list node once).
      let children: Vec<_> = parent.field_children(Some(id)).collect();
      assert_eq!(children.len(), 1, "{parent_kind}.{field} field_children");
      assert_eq!(children[0].range(), by_id.range());
    }
    assert!(lang.field_to_id("no_such_field").is_none());
  }

  #[test]
  fn field_optional_absence_and_unknowns_yield_none() {
    // Absent optionals: no type annotation / return type / turbofish.
    assert_eq!(
      field_text(
        "fn main() { let x = 1 }\n",
        "TOGI_LET_STATEMENT",
        "type_annotation"
      ),
      None
    );
    assert_eq!(
      field_text("fn foo() { 1 }\n", "TOGI_FN_DECLARATION", "return_type"),
      None
    );
    assert_eq!(
      field_text("fn foo() { 1 }\n", "TOGI_FN_DECLARATION", "effects"),
      None
    );
    assert_eq!(
      field_text(
        "fn main() { let y = obj.member }\n",
        "TOGI_MEMBER_EXPRESSION",
        "type_arguments"
      ),
      None
    );
    assert_eq!(
      field_text("fn foo(a) { a }\n", "TOGI_PARAMETER", "type_annotation"),
      None
    );
    assert_eq!(
      field_text(
        "fn main() { let y = match v { Some(x) => x, _ => 0 } }\n",
        "TOGI_MATCH_ARM",
        "guard"
      ),
      None
    );
    assert_eq!(
      field_text(
        "fn main() { let y = if cond { 1 } }\n",
        "TOGI_IF_EXPRESSION",
        "else_branch"
      ),
      None
    );
    // Unknown label / id and non-core kinds yield None / empty.
    let lang = TogiLang::default();
    let doc = TogiDoc::new("fn main() { foo(42) }\n".to_owned(), FileKind::Tg);
    let call = find_kind(&doc.root_node(), "TOGI_CALL_EXPRESSION").expect("call present");
    assert!(call.field("no_such_field").is_none());
    assert!(call.child_by_field_id(u16::MAX).is_none());
    assert_eq!(call.field_children(Some(u16::MAX)).count(), 0);
    assert_eq!(call.field_children(None).count(), 0);
    // A label that exists globally but not on this kind.
    let callee_id = lang.field_to_id("callee").expect("callee id");
    let binary_doc = TogiDoc::new("fn main() { let y = a + b }\n".to_owned(), FileKind::Tg);
    let binary = find_kind(&binary_doc.root_node(), "TOGI_BINARY_EXPRESSION").expect("binary");
    assert!(binary.child_by_field_id(callee_id).is_none());
    // Token nodes have no fields.
    let operator = binary.field("operator").expect("operator token");
    assert!(operator.field("left").is_none());
    assert!(operator.child_by_field_id(callee_id).is_none());
  }

  #[test]
  fn tgx_kind_smoke() {
    let target = "fn main() {\n  let el = <div>{foo(42)}</div>\n}\n";
    let env = find_env("foo($X)", target, FileKind::Tgx).expect("must match in tgx");
    assert_eq!(env.get("X"), Some(&"42".to_owned()));
    let doc = TogiDoc::new(target.to_owned(), FileKind::Tgx);
    assert_eq!(doc.file_kind(), FileKind::Tgx);
  }
}
