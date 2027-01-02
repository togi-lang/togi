//! Which `@togi` tags of a `.d.ts` a reader may trust (ADR-0028).
//!
//! A tag counts only as the last line of the doc comment directly
//! before a top-level declaration, and only when the TypeScript its
//! signature projects to is the declaration it sits on. A tag quoted
//! in documentation text, or one that contradicts its declaration, is
//! ignored: the export keeps its plain TypeScript type, which the
//! shadow check verifies (ADR-0019).
//!
//! The projection mirrors `togi_dts::emit`. Both sides are read into
//! one small type tree, so formatting, quotes, `readonly` and the
//! order of union members make no difference.

use std::path::{Component, Path};

use crate::dts_surface::{starts_with_keyword, strip_attrs};

/// Nesting cap for both type readers. A deeper type is not compared,
/// so its tag is ignored.
const MAX_DEPTH: usize = 64;

/// A trusted `@togi` tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclaredTag {
  /// The name the TypeScript declaration has. It differs from the
  /// name in the signature for a method (`Shape$area` for `fn area`).
  pub name: String,
  /// The signature text after `@togi`.
  pub signature: String,
}

/// Every trusted `@togi <keyword> …` tag, in source order.
#[must_use]
pub fn declared_tags(dts: &str, keyword: &str) -> Vec<DeclaredTag> {
  tagged_declarations(dts)
    .into_iter()
    .filter_map(|(signature, declaration)| trusted(signature, declaration, keyword, None))
    .collect()
}

/// The signature of the trusted `@togi <keyword> …` tag on the
/// declaration named `name`, if any.
#[must_use]
pub fn declared_tag(dts: &str, keyword: &str, name: &str) -> Option<String> {
  tagged_declarations(dts)
    .into_iter()
    .find_map(|(signature, declaration)| trusted(signature, declaration, keyword, Some(name)))
    .map(|tag| tag.signature)
}

/// Whether `path` stays under `dir`.
///
/// The `types` and `exports` paths of a dependency's `package.json`
/// must not name a file of another package. Lexically the path must
/// stay under `dir`; when both canonicalize (the candidate exists),
/// the canonical candidate must also stay under the canonical `dir`,
/// so a symlink escaping the package root is rejected.
#[must_use]
pub fn stays_inside(dir: &Path, path: &Path) -> bool {
  if path.exists()
    && let (Ok(canon_dir), Ok(canon_path)) = (dir.canonicalize(), path.canonicalize())
    && !canon_path.starts_with(&canon_dir)
  {
    return false;
  }
  let Ok(relative) = path.strip_prefix(dir) else {
    return false;
  };
  let mut depth = 0_usize;
  for component in relative.components() {
    match component {
      Component::Normal(_) => depth += 1,
      Component::CurDir => {},
      Component::ParentDir if depth > 0 => depth -= 1,
      _ => return false,
    }
  }
  true
}

fn trusted(
  signature: &str,
  declaration: &str,
  keyword: &str,
  wanted: Option<&str>,
) -> Option<DeclaredTag> {
  if !starts_with_keyword(strip_attrs(signature), keyword) {
    return None;
  }
  let mut ts = Reader::new(declaration, 0);
  let (kind, name) = declaration_head(&mut ts)?;
  if wanted.is_some_and(|wanted| wanted != name) {
    return None;
  }
  projects_to(signature, &kind, &name, &mut ts)?.then(|| DeclaredTag {
    name,
    signature: signature.to_owned(),
  })
}

/// Every `(tag body, declaration text)` pair where the tag is the last
/// line of the doc comment directly before a top-level declaration.
/// The declaration text runs to the end of the file.
fn tagged_declarations(dts: &str) -> Vec<(&str, &str)> {
  let bytes = dts.as_bytes();
  let mut out = Vec::new();
  let mut doc: Option<&str> = None;
  let mut depth = 0_i32;
  let mut at = 0_usize;
  while at < bytes.len() {
    let rest = &bytes[at ..];
    if rest.starts_with(b"//") {
      at += rest
        .iter()
        .position(|byte| *byte == b'\n')
        .unwrap_or(rest.len());
      continue;
    }
    if rest.starts_with(b"/*") {
      let end = dts[at + 2 ..]
        .find("*/")
        .map_or(dts.len(), |end| at + 2 + end);
      if rest.starts_with(b"/**") && end > at + 2 {
        doc = Some(&dts[at + 3 .. end]);
      }
      at = (end + 2).min(dts.len());
      continue;
    }
    let byte = bytes[at];
    if byte.is_ascii_whitespace() {
      at += 1;
      continue;
    }
    if let Some(comment) = doc.take()
      && depth == 0
      && let Some(tag) = last_line_tag(comment)
    {
      out.push((tag, &dts[at ..]));
    }
    match byte {
      b'\'' | b'"' | b'`' => {
        at = string_end(bytes, at);
        continue;
      },
      b'{' => depth += 1,
      b'}' => depth -= 1,
      _ => {},
    }
    at += 1;
    while !dts.is_char_boundary(at) {
      at += 1;
    }
  }
  out
}

/// The byte index after the string literal that opens at `start`.
const fn string_end(bytes: &[u8], start: usize) -> usize {
  let quote = bytes[start];
  let mut at = start + 1;
  while at < bytes.len() {
    match bytes[at] {
      b'\\' => at += 2,
      byte if byte == quote => return at + 1,
      _ => at += 1,
    }
  }
  bytes.len()
}

/// The `@togi …` body when it is the last line of a doc comment.
fn last_line_tag(comment: &str) -> Option<&str> {
  let line = comment
    .lines()
    .map(|line| {
      let line = line.trim();
      line.strip_prefix('*').unwrap_or(line).trim()
    })
    .rfind(|line| !line.is_empty())?;
  let body = line.strip_prefix("@togi")?;
  body.starts_with(char::is_whitespace).then(|| body.trim())
}

/// A TypeScript type, or the TypeScript a togi type projects to.
/// `undefined` is read as `void`: togi's `()` is both.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Ty {
  Name(String, Vec<Self>),
  Literal(String),
  Tuple(Vec<Self>),
  Function {
    params: Vec<Self>,
    ret: Box<Self>,
    row: Row,
  },
  Object(Vec<(String, Self)>),
  Union(Vec<Self>),
  Intersection(Vec<Self>),
  /// The configured JSX element type: a named type, or `unknown`.
  Jsx,
}

/// What an effect row changes in the TypeScript signature. Always
/// default on the TypeScript side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Row {
  /// The result is a `Promise`.
  asynchronous: bool,
  /// A trailing `handlers` object is taken, and a `ctl` operation
  /// makes the function a generator.
  handled: bool,
}

impl Ty {
  fn name(name: &str) -> Self {
    Self::Name(name.to_owned(), Vec::new())
  }

  fn union(members: Vec<Self>) -> Self {
    let mut flat: Vec<Self> = Vec::new();
    for member in members {
      match member {
        Self::Union(inner) => flat.extend(inner),
        // The marker for a nested `None` (ADR-0015). It says
        // nothing about the payload.
        Self::Name(name, _) if name == "symbol" => {},
        other => flat.push(other),
      }
    }
    let mut unique: Vec<Self> = Vec::new();
    for member in flat {
      if !unique.contains(&member) {
        unique.push(member);
      }
    }
    if unique.len() == 1 {
      unique.remove(0)
    } else {
      Self::Union(unique)
    }
  }
}

/// Names with a fixed meaning in TypeScript. A togi declaration never
/// projects to one of them.
fn is_builtin(name: &str) -> bool {
  matches!(
    name,
    "string"
      | "number"
      | "boolean"
      | "bigint"
      | "symbol"
      | "void"
      | "null"
      | "never"
      | "unknown"
      | "any"
      | "object"
      | "Array"
      | "Map"
      | "Set"
      | "Promise"
  )
}

/// A declaration name without the module qualifier and the `$1`
/// suffix that declaration bundlers add.
fn plain_name(name: &str) -> &str {
  let name = name.rsplit('.').next().unwrap_or(name);
  match name.rsplit_once('$') {
    Some((base, suffix))
      if !base.is_empty() && !suffix.is_empty() && suffix.chars().all(|ch| ch.is_ascii_digit()) =>
      base,
    _ => name,
  }
}

/// Whether the TypeScript type `actual` is what `expected` projects to.
fn matches(expected: &Ty, actual: &Ty) -> bool {
  let all = |left: &[Ty], right: &[Ty]| {
    left.len() == right.len() && left.iter().zip(right).all(|(a, b)| matches(a, b))
  };
  match (expected, actual) {
    (Ty::Jsx, Ty::Name(name, _)) => name == "unknown" || !is_builtin(name),
    (Ty::Name(want, want_args), Ty::Name(have, have_args)) => {
      let same = want == have
        || (want == "unknown" && have == "any")
        || (!is_builtin(want) && !is_builtin(have) && plain_name(want) == plain_name(have));
      same && all(want_args, have_args)
    },
    (Ty::Literal(want), Ty::Literal(have)) => want == have,
    (Ty::Tuple(want), Ty::Tuple(have)) | (Ty::Intersection(want), Ty::Intersection(have)) =>
      all(want, have),
    (Ty::Object(want), Ty::Object(have)) =>
      want.len() == have.len()
        && want.iter().all(|(key, ty)| {
          have
            .iter()
            .any(|(have_key, have_ty)| key == have_key && matches(ty, have_ty))
        }),
    (Ty::Union(want), Ty::Union(have)) =>
      want.iter().all(|ty| have.iter().any(|it| matches(ty, it)))
        && have.iter().all(|it| want.iter().any(|ty| matches(ty, it))),
    (
      Ty::Function { params, ret, row },
      Ty::Function {
        params: have_params,
        ret: have_ret,
        ..
      },
    ) => {
      let have_params = if row.handled {
        let Some((last, rest)) = have_params.split_last() else {
          return false;
        };
        // An effect-polymorphic function's trailing `handlers`
        // parameter is optional (ADR-0007): `handlers?: {...}`
        // reads back as a union with `void`.
        let is_handlers = matches!(last, Ty::Object(_))
          || matches!(last, Ty::Union(members) if members.iter().any(|m| matches!(m, Ty::Object(_))));
        if !is_handlers {
          return false;
        }
        rest
      } else {
        have_params.as_slice()
      };
      all(params, have_params) && result_matches(ret, *row, have_ret)
    },
    _ => false,
  }
}

fn result_matches(ret: &Ty, row: Row, actual: &Ty) -> bool {
  if row.handled
    && let Ty::Name(name, args) = actual
    && let [_, result, _] = args.as_slice()
    && name
      == if row.asynchronous {
        "AsyncGenerator"
      } else {
        "Generator"
      }
  {
    return matches(ret, result);
  }
  let already_promise = matches!(ret, Ty::Name(name, _) if name == "Promise");
  if row.asynchronous && !already_promise {
    return matches!(
      actual,
      Ty::Name(name, args) if name == "Promise" && args.len() == 1 && matches(ret, &args[0])
    );
  }
  matches(ret, actual)
}

/// Whether `signature` projects to the declaration whose head was
/// already read from `ts`. `None` when either side is unreadable.
fn projects_to(signature: &str, kind: &str, name: &str, ts: &mut Reader<'_>) -> Option<bool> {
  let mut togi = Reader::new(strip_attrs(signature), 0);
  let keyword = togi.word()?;
  let tag_name = togi.word()?;
  let same_name = tag_name == name;
  togi.skip_generics()?;
  match keyword.as_str() {
    "fn" => {
      // A method is exported as `Type$name`.
      let method = name
        .rsplit_once('$')
        .is_some_and(|(owner, method)| !owner.is_empty() && method == tag_name);
      if !same_name && !method {
        return Some(false);
      }
      let expected = togi.togi_function(0)?;
      let actual = match kind {
        "function" => {
          ts.skip_generics()?;
          ts.ts_function(":", 0)?
        },
        "const" if ts.eat(":") => ts.ts_type(0)?,
        _ => return Some(false),
      };
      Some(matches(&expected, &actual))
    },
    "struct" => {
      ts.skip_generics()?;
      if togi.eat("(") {
        let inner = togi.togi_type(0)?;
        let brand = Ty::Object(vec![("__togi_brand".to_owned(), Ty::Literal(tag_name))]);
        let expected = Ty::Intersection(vec![inner, brand]);
        return Some(
          same_name && kind == "type" && ts.eat("=") && matches(&expected, &ts.ts_type(0)?),
        );
      }
      let fields = if togi.peek_is("{") {
        togi.togi_type(0)?
      } else {
        Ty::Object(Vec::new())
      };
      let readable = kind == "interface" || (kind == "type" && ts.eat("="));
      Some(same_name && readable && matches(&fields, &ts.ts_type(0)?))
    },
    "enum" => {
      ts.skip_generics()?;
      let expected = togi.togi_enum_body(&discriminant(signature))?;
      Some(same_name && kind == "type" && ts.eat("=") && matches(&expected, &ts.ts_type(0)?))
    },
    // Nothing reads the types of `type` and `effect` tags.
    _ => Some(same_name),
  }
}

/// The key of a `#[tag('…')]` attribute, or `type`.
fn discriminant(signature: &str) -> String {
  let attrs = &signature[.. signature.len() - strip_attrs(signature).len()];
  attrs
    .split_once("tag(")
    .and_then(|(_, rest)| match Reader::new(rest, 0).next_token() {
      Some(Token::Str(text)) => Some(text),
      _ => None,
    })
    .unwrap_or_else(|| "type".to_owned())
}

/// The keyword and name of a TypeScript declaration. `None` for a
/// default export, whose name is not the import name, and for anything
/// a togi declaration never projects to.
fn declaration_head(ts: &mut Reader<'_>) -> Option<(String, String)> {
  loop {
    let word = ts.word()?;
    match word.as_str() {
      "export" | "declare" => {},
      "function" => {
        ts.eat("*");
        return Some((word, ts.word()?));
      },
      "interface" | "type" | "const" => return Some((word, ts.word()?)),
      _ => return None,
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
  Word(String),
  Str(String),
  Punct(&'static str),
}

const PUNCTUATION: [&str; 23] = [
  "...", "=>", "->", "::", "(", ")", "[", "]", "{", "}", "<", ">", ",", ";", ":", "?", "|", "&",
  "=", "+", "*", ".", "#",
];

/// A lazy tokenizer and recursive reader over togi or TypeScript text.
struct Reader<'t> {
  text: &'t str,
  at: usize,
}

impl<'t> Reader<'t> {
  const fn new(text: &'t str, at: usize) -> Self {
    Self { text, at }
  }

  fn next_token(&mut self) -> Option<Token> {
    self.skip_trivia();
    let rest = &self.text[self.at ..];
    let first = rest.chars().next()?;
    if matches!(first, '\'' | '"') || rest.starts_with("r'") || rest.starts_with("r\"") {
      return self.string();
    }
    if is_word(first) || (first == '-' && rest[1 ..].starts_with(|ch: char| ch.is_ascii_digit())) {
      let number = first == '-' || first.is_ascii_digit();
      let end = rest
        .char_indices()
        .skip(1)
        .find(|(_, ch)| !(is_word(*ch) || (number && *ch == '.')))
        .map_or(rest.len(), |(index, _)| index);
      self.at += end;
      return Some(Token::Word(rest[.. end].to_owned()));
    }
    let punct = PUNCTUATION.iter().find(|punct| rest.starts_with(**punct))?;
    self.at += punct.len();
    Some(Token::Punct(punct))
  }

  fn skip_trivia(&mut self) {
    loop {
      let rest = &self.text[self.at ..];
      let trimmed = rest.trim_start();
      self.at += rest.len() - trimmed.len();
      let end = if trimmed.starts_with("/*") {
        trimmed.find("*/").map(|end| end + 2)
      } else if trimmed.starts_with("//") {
        trimmed.find('\n')
      } else {
        return;
      };
      self.at += end.unwrap_or(trimmed.len());
    }
  }

  /// A quoted literal as its value; `r'…'` and `'''…'''` are togi's.
  fn string(&mut self) -> Option<Token> {
    let rest = &self.text[self.at ..];
    let raw = rest.starts_with('r');
    let body = &rest[usize::from(raw) ..];
    let quote = body.chars().next()?;
    let triple = body.starts_with("'''");
    let open = if triple { 3 } else { 1 };
    let mut out = String::new();
    let mut chars = body[open ..].char_indices();
    while let Some((index, ch)) = chars.next() {
      let closes = if triple {
        body[open + index ..].starts_with("'''")
      } else {
        ch == quote
      };
      if closes {
        self.at += usize::from(raw) + open + index + open;
        return Some(Token::Str(out));
      }
      if ch != '\\' || raw {
        out.push(ch);
        continue;
      }
      match chars.next()?.1 {
        'n' => out.push('\n'),
        'r' => out.push('\r'),
        't' => out.push('\t'),
        // The code point escapes differ between the languages.
        'u' | 'x' => return None,
        other => out.push(other),
      }
    }
    None
  }

  fn peek(&mut self) -> Option<Token> {
    let at = self.at;
    let token = self.next_token();
    self.at = at;
    token
  }

  fn peek_is(&mut self, punct: &str) -> bool {
    matches!(self.peek(), Some(Token::Punct(found)) if found == punct)
  }

  fn eat(&mut self, punct: &str) -> bool {
    let at = self.at;
    if matches!(self.next_token(), Some(Token::Punct(found)) if found == punct) {
      return true;
    }
    self.at = at;
    false
  }

  fn eat_word(&mut self, word: &str) -> bool {
    let at = self.at;
    if matches!(self.next_token(), Some(Token::Word(found)) if found == word) {
      return true;
    }
    self.at = at;
    false
  }

  fn expect(&mut self, punct: &str) -> Option<()> {
    self.eat(punct).then_some(())
  }

  fn word(&mut self) -> Option<String> {
    match self.next_token()? {
      Token::Word(word) => Some(word),
      _ => None,
    }
  }

  /// Skips a `<…>` generic parameter list, if one is next.
  fn skip_generics(&mut self) -> Option<()> {
    if !self.peek_is("<") {
      return Some(());
    }
    let mut depth = 0_i32;
    loop {
      match self.next_token()? {
        Token::Punct("<") => depth += 1,
        Token::Punct(">") => {
          depth -= 1;
          if depth == 0 {
            return Some(());
          }
        },
        _ => {},
      }
    }
  }

  /// Items up to `close`, separated by commas or semicolons.
  fn list<T>(
    &mut self,
    close: &str,
    mut item: impl FnMut(&mut Self) -> Option<T>,
  ) -> Option<Vec<T>> {
    let mut items = Vec::new();
    while !self.eat(close) {
      items.push(item(self)?);
      if !self.eat(",") {
        self.eat(";");
      }
    }
    Some(items)
  }

  // ---------- TypeScript ----------

  fn ts_type(&mut self, depth: usize) -> Option<Ty> {
    if depth > MAX_DEPTH {
      return None;
    }
    self.eat("|");
    let mut members = vec![self.ts_intersection(depth)?];
    while self.eat("|") {
      members.push(self.ts_intersection(depth)?);
    }
    // A conditional type is not a togi projection.
    if matches!(self.peek(), Some(Token::Word(word)) if word == "extends") {
      return None;
    }
    Some(Ty::union(members))
  }

  fn ts_intersection(&mut self, depth: usize) -> Option<Ty> {
    let mut members = vec![self.ts_postfix(depth)?];
    while self.eat("&") {
      members.push(self.ts_postfix(depth)?);
    }
    Some(if members.len() == 1 {
      members.remove(0)
    } else {
      Ty::Intersection(members)
    })
  }

  fn ts_postfix(&mut self, depth: usize) -> Option<Ty> {
    let mut ty = self.ts_primary(depth)?;
    while self.eat("[") {
      self.expect("]")?;
      ty = Ty::Name("Array".to_owned(), vec![ty]);
    }
    Some(ty)
  }

  fn ts_primary(&mut self, depth: usize) -> Option<Ty> {
    let at = self.at;
    match self.next_token()? {
      Token::Str(text) => Some(Ty::Literal(text)),
      Token::Punct("(") => {
        let inside = self.at;
        let first = self.next_token();
        let second = self.next_token();
        let function = matches!(first, Some(Token::Punct(")" | "...")))
          || (matches!(first, Some(Token::Word(_)))
            && matches!(second, Some(Token::Punct(":" | "?"))));
        if function {
          self.at = at;
          return self.ts_function("=>", depth + 1);
        }
        self.at = inside;
        let ty = self.ts_type(depth + 1)?;
        self.expect(")")?;
        Some(ty)
      },
      Token::Punct("<") => {
        self.at = at;
        self.skip_generics()?;
        self.ts_function("=>", depth + 1)
      },
      Token::Punct("[") => self
        .list("]", |this| this.ts_type(depth + 1))
        .map(Ty::Tuple),
      Token::Punct("{") => self
        .list("}", |this| this.ts_member(depth + 1))
        .map(Ty::Object),
      Token::Punct(_) => None,
      Token::Word(word) => match word.as_str() {
        "readonly" => self.ts_postfix(depth + 1),
        "keyof" | "typeof" | "infer" | "unique" | "new" | "asserts" | "import" => None,
        "undefined" => Some(Ty::name("void")),
        "ReadonlyArray" => self.ts_named("Array".to_owned(), depth),
        "ReadonlyMap" => self.ts_named("Map".to_owned(), depth),
        "ReadonlySet" => self.ts_named("Set".to_owned(), depth),
        _ if is_scalar_literal(&word) => Some(Ty::Literal(word)),
        _ => self.ts_named(word, depth),
      },
    }
  }

  fn ts_named(&mut self, mut name: String, depth: usize) -> Option<Ty> {
    while self.eat(".") {
      name.push('.');
      name.push_str(&self.word()?);
    }
    let args = if self.eat("<") {
      self.list(">", |this| this.ts_type(depth + 1))?
    } else {
      Vec::new()
    };
    // `x is T`
    if matches!(self.peek(), Some(Token::Word(word)) if word == "is") {
      return None;
    }
    Some(Ty::Name(name, args))
  }

  /// `(params)<arrow> ret`.
  fn ts_function(&mut self, arrow: &str, depth: usize) -> Option<Ty> {
    if depth > MAX_DEPTH {
      return None;
    }
    self.expect("(")?;
    let params = self.list(")", |this| {
      this.word()?;
      this.ts_annotation(depth)
    })?;
    self.expect(arrow)?;
    Some(Ty::Function {
      params,
      ret: Box::new(self.ts_type(depth + 1)?),
      row: Row::default(),
    })
  }

  /// `: T`, or `?: T` as `T | undefined`.
  fn ts_annotation(&mut self, depth: usize) -> Option<Ty> {
    let optional = self.eat("?");
    self.expect(":")?;
    let ty = self.ts_type(depth + 1)?;
    Some(if optional {
      Ty::union(vec![ty, Ty::name("void")])
    } else {
      ty
    })
  }

  fn ts_member(&mut self, depth: usize) -> Option<(String, Ty)> {
    if self.eat("[") {
      self.word()?;
      self.expect(":")?;
      self.ts_type(depth + 1)?;
      self.expect("]")?;
      return Some(("[index]".to_owned(), self.ts_annotation(depth)?));
    }
    let mut key = self.key()?;
    if key == "readonly" && matches!(self.peek(), Some(Token::Word(_) | Token::Str(_))) {
      key = self.key()?;
    }
    if self.peek_is("<") || self.peek_is("(") {
      self.skip_generics()?;
      return Some((key, self.ts_function(":", depth + 1)?));
    }
    Some((key, self.ts_annotation(depth)?))
  }

  fn key(&mut self) -> Option<String> {
    match self.next_token()? {
      Token::Word(text) | Token::Str(text) => Some(text),
      Token::Punct(_) => None,
    }
  }

  // ---------- togi ----------

  fn togi_type(&mut self, depth: usize) -> Option<Ty> {
    if depth > MAX_DEPTH {
      return None;
    }
    let mut members = vec![self.togi_primary(depth)?];
    while self.eat("|") {
      members.push(self.togi_primary(depth)?);
    }
    Some(Ty::union(members))
  }

  fn togi_primary(&mut self, depth: usize) -> Option<Ty> {
    match self.next_token()? {
      Token::Str(text) => Some(Ty::Literal(text)),
      Token::Punct("(") => {
        let mut elems = Vec::new();
        let mut comma = false;
        while !self.eat(")") {
          elems.push(self.togi_type(depth + 1)?);
          comma |= self.eat(",");
        }
        Some(match elems.len() {
          0 => Ty::name("void"),
          1 if !comma => elems.remove(0),
          _ => Ty::Tuple(elems),
        })
      },
      Token::Punct("{") => self
        .list("}", |this| {
          let key = this.key()?;
          this.expect(":")?;
          Some((key, this.togi_type(depth + 1)?))
        })
        .map(Ty::Object),
      Token::Punct(_) => None,
      Token::Word(word) if word == "fn" => self.togi_function(depth + 1),
      Token::Word(word) if is_scalar_literal(&word) => Some(Ty::Literal(word)),
      Token::Word(word) => self.togi_named(word, depth),
    }
  }

  fn togi_named(&mut self, mut name: String, depth: usize) -> Option<Ty> {
    while self.eat(".") || self.eat("::") {
      name = self.word()?;
    }
    let mut args = if self.eat("<") {
      self.list(">", |this| this.togi_type(depth + 1))?
    } else {
      Vec::new()
    };
    let scalar = match name.as_str() {
      "Int" | "Number" => "number",
      "String" => "string",
      "Bool" => "boolean",
      "BigInt" => "bigint",
      "Never" => "never",
      "Unknown" | "Extern" => "unknown",
      "Jsx" => return Some(Ty::Jsx),
      "JsArray" => return Some(Ty::Name("Array".to_owned(), args)),
      "JsMap" => return Some(Ty::Name("Map".to_owned(), args)),
      "Option" if args.len() == 1 => {
        args.push(Ty::name("void"));
        return Some(Ty::union(args));
      },
      "Ref" if args.len() == 1 =>
        return Some(Ty::Object(vec![("value".to_owned(), args.remove(0))])),
      "Result" if args.len() == 2 => {
        let error = args.remove(1);
        let value = args.remove(0);
        let arm = |ok: &str, key: &str, ty: Ty| {
          Ty::Object(vec![
            ("ok".to_owned(), Ty::Literal(ok.to_owned())),
            (key.to_owned(), ty),
          ])
        };
        return Some(Ty::Union(vec![
          arm("true", "value", value),
          arm("false", "error", error),
        ]));
      },
      _ => return Some(Ty::Name(name, args)),
    };
    Some(Ty::name(scalar))
  }

  /// `(params) -> ret with row`. Text after the row is left unread.
  fn togi_function(&mut self, depth: usize) -> Option<Ty> {
    if depth > MAX_DEPTH {
      return None;
    }
    self.expect("(")?;
    let params = self.list(")", |this| {
      this.eat_word("mut");
      let at = this.at;
      let named = this.word().is_some() && this.eat(":");
      if !named {
        this.at = at;
      }
      this.togi_type(depth + 1)
    })?;
    self.expect("->")?;
    let ret = Box::new(self.togi_type(depth + 1)?);
    let mut row = Row::default();
    if self.eat_word("with") {
      loop {
        let mut name = self.word()?;
        while self.eat(".") || self.eat("::") {
          name = self.word()?;
        }
        self.skip_generics()?;
        match name.as_str() {
          "Async" => row.asynchronous = true,
          "Js" => {},
          _ => row.handled = true,
        }
        if !self.eat("+") {
          break;
        }
      }
    }
    Some(Ty::Function { params, ret, row })
  }

  /// `{ Circle(Number), Rect { width: Number }, Empty }` as a union.
  fn togi_enum_body(&mut self, tag: &str) -> Option<Ty> {
    self.expect("{")?;
    let mut variants = self.list("}", |this| {
      let name = this.word()?;
      let fields = if this.eat("(") {
        this
          .list(")", |this| this.togi_type(1))?
          .into_iter()
          .map(|ty| ("value".to_owned(), ty))
          .collect()
      } else if this.peek_is("{") {
        match this.togi_type(1)? {
          Ty::Object(fields) => fields,
          _ => return None,
        }
      } else {
        return Some(Ty::Literal(name));
      };
      let mut members = vec![(tag.to_owned(), Ty::Literal(name))];
      members.extend(fields);
      Some(Ty::Object(members))
    })?;
    Some(match variants.len() {
      0 => Ty::name("never"),
      1 => variants.remove(0),
      _ => Ty::Union(variants),
    })
  }
}

fn is_word(ch: char) -> bool {
  ch.is_alphanumeric() || ch == '_' || ch == '$'
}

/// `true`, `false` and number literals.
fn is_scalar_literal(word: &str) -> bool {
  matches!(word, "true" | "false")
    || word
      .strip_prefix('-')
      .unwrap_or(word)
      .starts_with(|ch: char| ch.is_ascii_digit())
}

#[cfg(test)]
mod tests {
  use std::path::Path;

  use super::{declared_tag, declared_tags, stays_inside};

  #[test]
  fn manifest_paths_stay_inside_the_package() {
    let dir = Path::new("/app/node_modules/pkg");
    assert!(stays_inside(dir, &dir.join("dist/../types/index.d.ts")));
    assert!(!stays_inside(dir, &dir.join("../other/index.d.ts")));
    assert!(!stays_inside(dir, &dir.join("dist/../../other/index.d.ts")));
    assert!(!stays_inside(dir, Path::new("/etc/index.d.ts")));
  }

  fn accepts(tag: &str, declaration: &str) -> bool {
    let keyword = crate::dts_surface::strip_attrs(tag)
      .split_whitespace()
      .next()
      .expect("tag keyword");
    declared_tags(&format!("/** @togi {tag} */\n{declaration}\n"), keyword).len() == 1
  }

  #[test]
  fn accepts_the_projection_of_each_shape() {
    for (tag, declaration) in [
      (
        "fn f(a: Int, b: BigInt, c: Bool, d: (), g: Unknown) -> Never",
        "export function f(a: number, b: bigint, c: boolean, d: void, g: unknown): never;",
      ),
      (
        "fn f(h: Option<Option<Int>>) -> Option<()>",
        "export function f(h: number | symbol | undefined): void | symbol | undefined;",
      ),
      (
        "fn f(i: Result<Int, String>, j: (Int, String)) -> Array<Map<String, Set<Int>>>",
        "export function f(i: { readonly ok: true; readonly value: number } | { readonly ok: false; readonly error: string }, j: [number, string]): Array<Map<string, Set<number>>>;",
      ),
      (
        "fn f(a: JsArray<Int>, m: JsMap<String, Int>, r: Ref<Int>) -> { x: Int } with Js",
        "export declare function f(a: readonly number[], m: Map<string, number>, r: { value: number }): {\n  x: number;\n};",
      ),
      (
        "fn load<T>(f: fn(T) -> Int with Async) -> T with Async",
        "export function load<T>(f: ((arg0: T) => Promise<number>)): Promise<T>;",
      ),
      (
        "fn greet(name: String) -> String with Log",
        "export function greet(name: string, handlers: { Log: Log }): string;",
      ),
      (
        // An effect-polymorphic function's trailing handlers
        // parameter is optional (ADR-0007).
        "fn apply<e>(f: fn(Int) -> Int with e, x: Int) -> Int with e",
        "export function apply<e>(f: (arg0: number, handlers: { [effect: string]: unknown }) => number, x: number, handlers?: { [effect: string]: unknown }): number;",
      ),
      (
        "fn run(x: Int) -> Int with Abort",
        "export function* run(x: number, handlers: { Abort: Abort }): Generator<unknown, number, unknown>;",
      ),
      (
        "fn double(x: Int) -> Int",
        "export declare const double: (x: number) => number;",
      ),
      (
        "fn area(self: Shape) -> Number",
        "/* @__NO_SIDE_EFFECTS__ */\nexport function Shape$area(self: Shape$1): number;",
      ),
      (
        "#[derive(Eq)] struct Point<T> { x: T, y: T }",
        "export interface Point<T> {\n  x: T;\n  y: T;\n}",
      ),
      ("struct Unit {}", "export interface Unit {}"),
      (
        "struct UserId(String)",
        "export type UserId = string & { readonly __togi_brand: \"UserId\" };",
      ),
      (
        "enum Shape { Circle(Number), Rect { width: Number }, Empty }",
        "export type Shape = { type: \"Circle\"; value: number } | { type: \"Rect\"; width: number } | \"Empty\";",
      ),
      (
        "#[tag('kind')] enum Asset { Image { src: String } }",
        "export type Asset = { kind: \"Image\"; src: string };",
      ),
      (
        "fn pick(a: 'left' | 'right') -> Jsx",
        "export function pick(a: \"left\" | \"right\"): _TogiJsx.Element;",
      ),
    ] {
      assert!(accepts(tag, declaration), "{tag}\n{declaration}");
    }
  }

  #[test]
  fn rejects_a_tag_that_contradicts_its_declaration() {
    for (tag, declaration) in [
      (
        "fn honest(s: String) -> Int",
        "export declare function honest(s: string): string;",
      ),
      (
        "fn f(s: String) -> Int",
        "export declare function f(s: number): number;",
      ),
      (
        "fn f() -> Int",
        "export declare function f(s: string): number;",
      ),
      (
        "fn f() -> String",
        "export declare function f(): string | null;",
      ),
      (
        "fn f() -> Int",
        "export declare function f(): Promise<number>;",
      ),
      ("fn f() -> Int", "export declare function f(): any;"),
      ("fn f() -> User", "export declare function f(): string;"),
      ("fn f() -> Int", "export declare function g(): number;"),
      ("fn f() -> Int", "export declare const f: number;"),
      ("struct P { x: Int }", "export interface P { x: string }"),
      ("enum E { A, B }", "export type E = \"A\" | \"C\";"),
    ] {
      assert!(!accepts(tag, declaration), "{tag}\n{declaration}");
    }
  }

  #[test]
  fn reads_only_the_last_line_of_the_comment_before_a_declaration() {
    let documented = "/**\n * Adds numbers. This was once:\n * @togi fn add(a: String, b: String) -> String\n * @togi fn add(a: Int, b: Int) -> Int\n */\nexport function add(a: number, b: number): number;\n";
    assert_eq!(
      declared_tag(documented, "fn", "add").as_deref(),
      Some("fn add(a: Int, b: Int) -> Int")
    );
    for text in [
      // An inline mention.
      "/** See `@togi fn f() -> Int` for the syntax. */\nexport function f(): number;\n",
      // Text after the tag.
      "/**\n * @togi fn f() -> Int\n * is how it is written.\n */\nexport function f(): number;\n",
      // Another doc comment between the tag and the declaration.
      "/** @togi fn f() -> Int */\n/** Docs. */\nexport function f(): number;\n",
      // No declaration follows.
      "export function f(): number;\n/** @togi fn f() -> Int */\n",
      // A string that looks like a comment.
      "export declare const note: \"/** @togi fn f() -> Int */\"; export function f(): number;\n",
      // A nested declaration.
      "declare namespace N {\n/** @togi fn f() -> Int */\nexport function f(): number;\n}\n",
    ] {
      assert_eq!(declared_tag(text, "fn", "f"), None, "{text}");
    }
  }

  #[test]
  fn a_method_does_not_stand_for_a_function_of_the_same_name() {
    let dts = "/** @togi fn area(self: Shape) -> Number */\nexport function Shape$area(self: Shape): number;\n/** @togi fn area(r: Int) -> Int */\nexport function area(r: number): number;\n";
    assert_eq!(
      declared_tag(dts, "fn", "area").as_deref(),
      Some("fn area(r: Int) -> Int")
    );
  }
}
