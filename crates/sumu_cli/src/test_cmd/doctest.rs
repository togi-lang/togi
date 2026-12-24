use togi_cli::workspace::DiskFile;

/// One `@example` doctest (ADR-0010 + ADR-0032): a code block from a
/// declaration's `TSDoc` comment, run as a generated `#[test]` function
/// appended to the same file, so it compiles and runs in the module
/// context the example was written against through the ordinary test
/// pipeline.
#[derive(Clone, Debug)]
pub struct Doctest {
  pub file_index: usize,
  /// The generated test function name (`sumu_doctest_<owner>_<n>`),
  /// unique within its file.
  pub test_name: String,
  /// The example source, lines dedented from the doc comment.
  pub body: String,
}

/// One `@example` spelling that looks like an attempted example but
/// is not run (S13): reported to the user as a named skip with the
/// reason, never silently dropped. The name shares the
/// `sumu_doctest_<owner>_<n>` scheme and index sequence with
/// [`Doctest`], so an owner mixing run and skipped examples keeps
/// one numbering in `@example` order.
#[derive(Clone, Debug)]
pub struct SkippedDoctest {
  pub test_name: String,
  pub reason: String,
}

/// The doc-comment text of one `/** … */` piece as plain lines: the
/// delimiters removed and each line's leading `*` (plus one following
/// space) stripped, so fenced example code keeps its own indentation.
fn doc_comment_lines(text: &str) -> Vec<String> {
  let inner = text.strip_prefix("/**").unwrap_or(text);
  let inner = inner.strip_suffix("*/").unwrap_or(inner);
  inner
    .lines()
    .map(|line| {
      let trimmed = line.trim_start();
      let trimmed = trimmed.strip_prefix('*').unwrap_or(trimmed);
      trimmed.strip_prefix(' ').unwrap_or(trimmed).to_owned()
    })
    .collect()
}

/// Joins example lines, dropping leading/trailing blank lines.
fn example_body(lines: &[String]) -> String {
  let mut slice = lines;
  while slice.first().is_some_and(|line| line.trim().is_empty()) {
    slice = &slice[1 ..];
  }
  while slice.last().is_some_and(|line| line.trim().is_empty()) {
    slice = &slice[.. slice.len() - 1];
  }
  slice.join("\n")
}

/// Collects the lines of a fenced block starting after `*index`
/// (just past the opening fence), consuming the closing fence when
/// present.
fn collect_fence(lines: &[String], index: &mut usize) -> Vec<String> {
  let mut body = Vec::new();
  while *index < lines.len() {
    let line = &lines[*index];
    *index += 1;
    if line.trim_start().starts_with("```") {
      break;
    }
    body.push(line.clone());
  }
  body
}

/// Whether an inline remainder after `@example` is code: it must
/// parse as togi statement(s) inside a function body AND its
/// top-level form must contain a call expression. A remainder
/// that does not parse (a caption such as `Usage: add two numbers`)
/// is prose — emitting it as a doctest would fail compilation and
/// break the whole `sumu test` run under it. A bare single token
/// (one identifier or path, no call or operator) is also prose:
/// `Usage` parses as a bare path expression, but as a doctest body
/// it is an unresolved name that breaks the whole run, and a
/// caption is followed by prose or a fence, never by nothing.
/// Multi-token prose that merely parses as a bare name/path chain
/// or a binary expression (`read-only` as `read - only`,
/// `Count - 1`) is prose for the same reason; only a top-level
/// member/call/index chain containing a call (`inspect(x)`,
/// `foo().bar`) counts as code, so legitimate `inspect(...)`
/// examples are unaffected.
fn inline_example_is_code(rest: &str) -> bool {
  if rest.trim().is_empty() || is_bare_single_token(rest) {
    return false;
  }
  let parsed = example_probe_parse(rest);
  !parsed.has_errors() && probe_top_level_contains_call(&parsed)
}

/// Parses `rest` as the body of a probe function, for the inline
/// `@example` checks above and the skip reasons below.
fn example_probe_parse(rest: &str) -> togi_syntax::Parse {
  let probe = format!("fn __sumu_example_probe() {{\n{rest}\n}}\n");
  togi_syntax::parse(&probe, togi_syntax::FileKind::Tg)
}

/// Why a non-code inline remainder is reported as a skipped
/// doctest (S13), when it looks like an attempted example rather
/// than a caption: its first token contains a call (`inspect(…`,
/// `add(1, 2) == 999`), so a reader meant code. A remainder whose
/// first token has no `(` (`Usage: add two numbers`, `add two
/// numbers together`) or that is one bare token is prose and
/// returns `None` — the caption handling above stays silent.
fn inline_example_skip_reason(rest: &str) -> Option<String> {
  if rest.trim().is_empty() || is_bare_single_token(rest) {
    return None;
  }
  let first = rest.split_whitespace().next()?;
  if !first.contains('(') {
    return None;
  }
  if example_probe_parse(rest).has_errors() {
    Some(
      "inline @example does not parse as togi code \
       (trailing prose after the code?); remove the trailing \
       text or use a fenced block"
        .to_owned(),
    )
  } else {
    Some(
      "inline @example is not a call statement; use inspect(...) \
       or a fenced block"
        .to_owned(),
    )
  }
}

/// Whether any top-level statement of the probe function body is
/// a call-rooted form: an expression statement whose expression
/// is a member/call/index chain containing a call, or a `let`,
/// assignment or `return` statement whose value expression is
/// such a chain.
fn probe_top_level_contains_call(parsed: &togi_syntax::Parse) -> bool {
  use togi_syntax::{AnyTogiItem, AnyTogiStatement};
  for item in parsed.tree().items() {
    let AnyTogiItem::TogiFnDeclaration(declaration) = item else {
      continue;
    };
    let Ok(body) = declaration.body() else {
      continue;
    };
    let Some(block) = body.as_togi_block_expression() else {
      continue;
    };
    let statements = block.statements();
    for statement in &statements {
      let contains_call = match &statement {
        AnyTogiStatement::TogiExpressionStatement(statement) => statement
          .expression()
          .is_ok_and(|expression| expression_chain_contains_call(&expression)),
        AnyTogiStatement::TogiLetStatement(statement) => statement
          .initializer()
          .is_ok_and(|expression| expression_chain_contains_call(&expression)),
        AnyTogiStatement::TogiAssignmentStatement(statement) => statement
          .value()
          .is_ok_and(|expression| expression_chain_contains_call(&expression)),
        AnyTogiStatement::TogiReturnStatement(statement) => statement
          .value()
          .is_some_and(|expression| expression_chain_contains_call(&expression)),
        _ => false,
      };
      if contains_call {
        return true;
      }
    }
  }
  false
}

/// Whether `expression` is a member/call/index chain containing
/// a call expression: descend through member and index objects
/// (and parenthesized/await wrappers) looking for a call, so
/// `inspect(x)`, `obj.method(x)` and `foo()[0].bar` count, while
/// a bare name/path (`some.path`), an index with no call
/// (`items[0]`) and a binary expression (`read - only`,
/// `Count - 1`, whatever its operands) do not.
fn expression_chain_contains_call(expression: &togi_syntax::AnyTogiExpression) -> bool {
  use togi_syntax::AnyTogiExpression;
  match expression {
    AnyTogiExpression::TogiCallExpression(_) => true,
    AnyTogiExpression::TogiMemberExpression(member) => member
      .object()
      .is_ok_and(|object| expression_chain_contains_call(&object)),
    AnyTogiExpression::TogiIndexExpression(index) => index
      .object()
      .is_ok_and(|object| expression_chain_contains_call(&object)),
    AnyTogiExpression::TogiParenthesizedExpression(parenthesized) => parenthesized
      .expression()
      .is_ok_and(|inner| expression_chain_contains_call(&inner)),
    AnyTogiExpression::TogiAwaitExpression(await_expression) => await_expression
      .argument()
      .is_ok_and(|argument| expression_chain_contains_call(&argument)),
    _ => false,
  }
}

/// Whether `rest` is one bare identifier/path token: no whitespace,
/// and only identifier characters plus `.`/`::` separators (a call
/// or operator token such as `inspect(x)` or `x+1` is not bare).
fn is_bare_single_token(rest: &str) -> bool {
  let mut tokens = rest.split_whitespace();
  let Some(token) = tokens.next() else {
    return false;
  };
  if tokens.next().is_some() {
    return false;
  }
  let mut chars = token.chars();
  let Some(first) = chars.next() else {
    return false;
  };
  (first.is_alphabetic() || first == '_' || first == '$')
    && chars.all(|character| {
      character.is_alphanumeric()
        || character == '_'
        || character == '$'
        || character == '.'
        || character == ':'
    })
}

/// The outcome of one `@example` tag in a doc comment: a body to
/// run as a doctest, or a code-like spelling that is not run and
/// must be reported as a named skip (S13) instead of vanishing.
enum ExampleOutcome {
  Run(String),
  Skip(String),
}

/// Every `@example` outcome in one doc comment's lines: fenced
/// blocks (the documented form), and code trailing the tag on its
/// own line, run as doctests; code-like spellings in unsupported
/// shapes, reported as skips. Lines following a bare `@example`
/// tag are prose, never code, unless they open a fenced block —
/// capturing prose as a doctest would make the generated test
/// fail to compile and break the whole `sumu test` run under it.
/// Prose between a bare tag (or a caption remainder) and a
/// following fence is skipped, not captured, and does not hide
/// the fence; the next `@tag` line (or the end of the comment)
/// ends the search for that tag's fence. Pure prose after a bare
/// tag with no fence produces no outcome at all (long-standing
/// design); a following line that is itself code-like calls the
/// tag an attempted example and yields a skip.
fn example_outcomes(lines: &[String]) -> Vec<ExampleOutcome> {
  let mut outcomes = Vec::new();
  let mut index = 0;
  while index < lines.len() {
    let line = lines[index].trim_start();
    let Some(rest) = line.strip_prefix("@example") else {
      index += 1;
      continue;
    };
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
      index += 1;
      continue;
    }
    let rest = rest.trim();
    index += 1;
    if rest.starts_with("```") {
      let body = example_body(&collect_fence(lines, &mut index));
      outcomes.push(if body.is_empty() {
        ExampleOutcome::Skip("empty fenced @example block".to_owned())
      } else {
        ExampleOutcome::Run(body)
      });
    } else if !rest.is_empty() && inline_example_is_code(rest) {
      outcomes.push(ExampleOutcome::Run(rest.to_owned()));
    } else {
      // Bare tag, or a caption remainder that is not code: skip
      // prose lines until a fenced block (still this tag's example)
      // or the next `@tag` line / end of comment (prose-only tag).
      // A following `@example` line is left for the outer loop.
      let mut next = index;
      let mut found_fence = false;
      while next < lines.len() {
        let trimmed = lines[next].trim_start();
        if trimmed.starts_with("```") {
          index = next + 1;
          found_fence = true;
          let body = example_body(&collect_fence(lines, &mut index));
          outcomes.push(if body.is_empty() {
            ExampleOutcome::Skip("empty fenced @example block".to_owned())
          } else {
            ExampleOutcome::Run(body)
          });
          break;
        }
        if trimmed.starts_with('@') {
          break;
        }
        next += 1;
      }
      if !found_fence {
        // No fence for this tag: a code-like remainder, or a
        // code-like line after the bare tag, is an attempted
        // example in an unsupported spelling — name it as a skip
        // (S13) rather than dropping it without trace.
        if let Some(reason) = inline_example_skip_reason(rest) {
          outcomes.push(ExampleOutcome::Skip(reason));
        } else if lines[index .. next]
          .iter()
          .any(|line| inline_example_is_code(line.trim()))
        {
          outcomes.push(ExampleOutcome::Skip(
            "unfenced @example code after a bare tag is not run; \
             use a fenced block or put the code on the @example line"
              .to_owned(),
          ));
        }
        index = next;
      }
    }
  }
  outcomes
}

/// Every runnable `@example` body in one doc comment's lines; see
/// [`example_outcomes`] for the spellings that are skipped instead.
#[cfg(test)]
pub(super) fn example_bodies(lines: &[String]) -> Vec<String> {
  example_outcomes(lines)
    .into_iter()
    .filter_map(|outcome| match outcome {
      ExampleOutcome::Run(body) => Some(body),
      ExampleOutcome::Skip(_) => None,
    })
    .collect()
}

/// The declared name of a named CST item (function, struct, enum or
/// type alias), for doctest naming.
fn declared_name(item: &togi_syntax::AnyTogiItem) -> Option<String> {
  use togi_syntax::AnyTogiItem;
  let name = match item {
    AnyTogiItem::TogiFnDeclaration(item) => item.name(),
    AnyTogiItem::TogiStructDeclaration(item) => item.name(),
    AnyTogiItem::TogiEnumDeclaration(item) => item.name(),
    AnyTogiItem::TogiTypeAliasDeclaration(item) => item.name(),
    _ => return None,
  };
  name
    .ok()?
    .value_token()
    .ok()
    .map(|token| token.text_trimmed().to_owned())
}

/// `owner` made safe as (part of) a generated identifier.
fn doctest_ident(owner: &str) -> String {
  let mut ident: String = owner
    .chars()
    .map(|ch| {
      if ch.is_ascii_alphanumeric() || ch == '_' {
        ch
      } else {
        '_'
      }
    })
    .collect();
  if ident.is_empty() || ident.starts_with(|ch: char| ch.is_ascii_digit()) {
    ident.insert(0, '_');
  }
  ident
}

/// Every `@example` doctest in the package (ADR-0010/0032), collected
/// through the CST: each item's leading `/** … */` trivia pieces (the
/// same source `togi_syntax`'s `doc_comments` accessors and the `.d.ts`
/// emitter read) are scanned for `@example` bodies. Only `.tg` files
/// contribute (a generated test cannot be appended inside a `.tgx`
/// component tree). A doctest is kept when its generated test name
/// matches the runner filter, exactly as the runner filters it.
pub fn collect_doctests(
  db: &togi_db::Database,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  filter: Option<&str>,
) -> Vec<Doctest> {
  collect_doctest_outcomes(db, files, file_ids, filter).0
}

/// Every skipped `@example` spelling in the package (S13), with the
/// same naming and filter as [`collect_doctests`], for reporting
/// as `skip <name>: <reason>` lines instead of dropping them.
pub fn collect_skipped_doctests(
  db: &togi_db::Database,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  filter: Option<&str>,
) -> Vec<SkippedDoctest> {
  collect_doctest_outcomes(db, files, file_ids, filter).1
}

/// Both doctest outcomes in the package, sharing one per-owner
/// index sequence in `@example` order (see [`SkippedDoctest`]).
fn collect_doctest_outcomes(
  db: &togi_db::Database,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  filter: Option<&str>,
) -> (Vec<Doctest>, Vec<SkippedDoctest>) {
  use togi_syntax::AstNode as _;
  let mut doctests = Vec::new();
  let mut skipped = Vec::new();
  for (file_index, file_id) in file_ids.iter().enumerate() {
    let Some(disk) = files.get(file_index) else {
      continue;
    };
    if disk.kind != togi_syntax::FileKind::Tg {
      continue;
    }
    let parsed = togi_db::parse(db, *file_id);
    let Some(module) = parsed.module() else {
      continue;
    };
    let items = module.items();
    // Names already taken in this file, so a generated test name can
    // never collide with a written declaration.
    let mut taken: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for item in &items {
      if let Some(name) = declared_name(&item) {
        taken.insert(name);
      }
    }
    for (index, item) in (&items).into_iter().enumerate() {
      let Some(first) = item.syntax().first_token() else {
        continue;
      };
      let mut lines: Vec<String> = Vec::new();
      for piece in first.leading_trivia().pieces() {
        if piece.kind().is_comment() && piece.text().starts_with("/**") {
          lines.extend(doc_comment_lines(piece.text()));
        }
      }
      if lines.is_empty() {
        continue;
      }
      // The item's position is only a fallback owner name; named
      // declarations carry theirs.
      let owner = declared_name(&item).unwrap_or_else(|| format!("item{index}"));
      for (example_index, outcome) in example_outcomes(&lines).into_iter().enumerate() {
        let stem = format!("sumu_doctest_{}_{}", doctest_ident(&owner), example_index);
        let mut test_name = stem.clone();
        let mut suffix = 1usize;
        while taken.contains(&test_name) {
          test_name = format!("{stem}_{suffix}");
          suffix += 1;
        }
        if filter.is_some_and(|pattern| !test_name.contains(pattern)) {
          continue;
        }
        taken.insert(test_name.clone());
        match outcome {
          ExampleOutcome::Run(body) => doctests.push(Doctest {
            file_index,
            test_name,
            body,
          }),
          ExampleOutcome::Skip(reason) => skipped.push(SkippedDoctest { test_name, reason }),
        }
      }
    }
  }
  (doctests, skipped)
}

/// The generated `#[test]` function running one doctest: the example
/// body verbatim, so an `inspect` mismatch surfaces as the ordinary
/// named test failure (`FAIL sumu_doctest_<owner>_<n>: …`).
pub(super) fn render_doctest(doctest: &Doctest) -> String {
  format!(
    "\n#[test]\nfn {}() {{\n{}\n}}\n",
    doctest.test_name,
    doctest.body.trim()
  )
}
