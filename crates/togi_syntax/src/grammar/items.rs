use biome_parser::{
  CompletedMarker,
  Marker,
  Parser,
  TokenSet,
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
  token_set,
};
use biome_rowan::TextRange;

use super::{
  attributes::parse_attributes,
  declarations::parse_fn_declaration,
  imports::{
    parse_export_all_declaration,
    parse_export_default_declaration,
    parse_export_named_declaration,
    parse_import_declaration,
  },
  parse_name,
  statements::{parse_statement, parse_while_statement},
};
#[allow(
  clippy::enum_glob_use,
  reason = "syntax kinds read like grammar terminals"
)]
use crate::{
  TogiSyntaxKind::{self, *},
  diagnostics::{Fix, FixSafety, TextEdit},
  parser::TogiParser,
};
/// Item keywords that can start the line after a broken foreign declaration
/// (`impl`/`class` without a body brace): recovery stops there instead of
/// swallowing the next item.
pub(super) const FOREIGN_HEAD_STOP: TokenSet<TogiSyntaxKind> = token_set![
  T![fn],
  T![struct],
  T![enum],
  T![type],
  T![effect],
  T![import],
  T![export],
  T![#],
];
/// Parses an `impl` block or a `class` declaration (ADR-0005, ADR-0008) into
/// a bogus item/expression: the keyword, its head (`Type`, `Name extends …`),
/// and the balanced `{ … }` body are kept flat inside the bogus node, so
/// recovery stays local and the items after it still parse as items. The
/// diagnostic says what to write instead; there is no mechanical fix.
use super::declarations::{
  parse_effect_declaration,
  parse_enum_declaration,
  parse_struct_declaration,
  parse_type_alias_declaration,
};
pub(super) fn parse_foreign_form(
  p: &mut TogiParser,
  m: Marker,
  bogus_kind: TogiSyntaxKind,
) -> CompletedMarker {
  let is_impl = p.at(T![impl]);
  p.bump_any();
  while !p.at(T!['{']) && !p.at(EOF) {
    if p.has_preceding_line_break() && p.at_ts(FOREIGN_HEAD_STOP) {
      break;
    }
    p.bump_any();
  }
  if p.at(T!['{']) {
    let mut depth = 0_usize;
    loop {
      if p.at(EOF) {
        break;
      }
      if p.at(T!['{']) {
        depth += 1;
      } else if p.at(T!['}']) {
        depth -= 1;
      }
      p.bump_any();
      if depth == 0 {
        break;
      }
    }
  }
  let completed = m.complete(p, bogus_kind);
  let range = completed.range(p);
  if is_impl {
    p.error(
      p.err_builder("togi has no `impl` blocks", range)
        .with_hint("declare the method directly: `fn Type::method(self, …) { … }` (ADR-0005)"),
    );
  } else {
    p.error(
      p.err_builder("togi has no `class` declarations", range)
        .with_hint(
          "declare a `struct` and its methods as `fn Type::method(self, …) { … }`; \
       construct extern classes with `new` (ADR-0005)",
        ),
    );
  }
  completed
}
/// `@test` or `@[test]`: the attribute habit. The `@` (and any brackets)
/// and the name stay flat in a bogus item; the fix rewrites `@test` to
/// `#[test]`.
pub(super) fn parse_at_attribute(p: &mut TogiParser) -> CompletedMarker {
  let m = p.start();
  let at_range = p.cur_range();
  p.bump_any();
  let bracketed = p.at(T!['[']);
  if bracketed {
    p.bump(T!['[']);
  }
  let name_end = match parse_name(p) {
    Present(name) => name.range(p).end(),
    Absent => at_range.end(),
  };
  if bracketed && p.at(T![']']) {
    p.bump(T![']']);
  }
  let completed = m.complete(p, TOGI_BOGUS_ITEM);
  let _ = completed;
  p.error(
    p.err_builder("`@` is not togi syntax", at_range)
      .with_hint("attributes use `#[…]`: write `#[test]`"),
  );
  let mut edits = vec![TextEdit {
    range: at_range,
    replacement: if bracketed {
      "#".to_owned()
    } else {
      "#[".to_owned()
    },
  }];
  if !bracketed {
    edits.push(TextEdit {
      range: TextRange::empty(name_end),
      replacement: "]".to_owned(),
    });
  }
  p.add_fix(at_range, Fix {
    safety: FixSafety::Exact,
    message: "rewrite `@test` as `#[test]`".to_owned(),
    edits,
  });
  completed
}
/// `interface Bar { x: Number }`: the TypeScript habit, kept flat in a
/// bogus item like `impl`/`class` so recovery stays local. No fix: the
/// declaration must be rewritten as a structural type.
pub(super) fn parse_interface_declaration(p: &mut TogiParser, m: Marker) -> CompletedMarker {
  p.bump(IDENT);
  while !p.at(T!['{']) && !p.at(EOF) {
    if p.has_preceding_line_break() && p.at_ts(FOREIGN_HEAD_STOP) {
      break;
    }
    p.bump_any();
  }
  if p.at(T!['{']) {
    let mut depth = 0_usize;
    loop {
      if p.at(EOF) {
        break;
      }
      if p.at(T!['{']) {
        depth += 1;
      } else if p.at(T!['}']) {
        depth -= 1;
      }
      p.bump_any();
      if depth == 0 {
        break;
      }
    }
  }
  let completed = m.complete(p, TOGI_BOGUS_ITEM);
  let range = completed.range(p);
  p.error(
    p.err_builder("`interface` is not togi syntax", range)
      .with_hint("declare a structural type: `type Bar = { x: Number }`"),
  );
  completed
}
pub(super) fn parse_item(p: &mut TogiParser) -> ParsedSyntax {
  // `@test` is the attribute habit (ADR-0008): kept in a bogus item, with a
  // fix to `#[test]`. The lexer stays silent on `@` so this is the only
  // diagnostic.
  if p.at(ERROR_TOKEN) && p.cur_text() == "@" {
    return Present(parse_at_attribute(p));
  }
  // `async fn`: a function is async when it awaits (ADR-0007), so drop the
  // keyword as skipped trivia and parse the declaration normally.
  if p.at(IDENT) && p.cur_text() == "async" && p.lookahead(1) == T![fn] {
    let range = p.cur_range();
    p.parse_as_skipped_trivia_tokens(|p| p.bump(IDENT));
    p.error(
      p.err_builder("`async` is not togi syntax", range)
        .with_hint(
          "a function is async when it awaits: drop `async`, write `fn name() { … }`, \
         and use `.await` inside",
        ),
    );
    p.add_fix(range, Fix {
      safety: FixSafety::Exact,
      message: "drop `async`".to_owned(),
      edits: vec![TextEdit {
        range,
        replacement: String::new(),
      }],
    });
  }
  if p.at(T![import]) && p.lookahead(1) != T![.] {
    return Present(parse_import_declaration(p));
  }
  let m = p.start();
  let has_attributes = parse_attributes(p).is_present();
  // `pub` is the Rust spelling of `export` (ADR-0018): it is remapped to the
  // export token so the declaration parses normally, and the diagnostic's
  // fix rewrites it.
  let has_export = if p.at(T![pub]) {
    diagnose_pub(p);
    true
  } else if p.at(T![export]) {
    p.bump(T![export]);
    true
  } else {
    false
  };
  if has_export {
    // `export type * …` / `export type { … }` is not togi syntax (ADR-0018);
    // `export type Name = …` further down is, and is left alone.
    if p.at(T![type]) && (p.lookahead(1) == T![*] || p.lookahead(1) == T!['{']) {
      let range = p.cur_range();
      // Skipped trivia, as for semicolons: the declaration that follows has
      // no slot for a stray `type` token.
      p.parse_as_skipped_trivia_tokens(|p| p.bump(T![type]));
      p.error(
        p.err_builder("`export type` is not togi syntax", range)
          .with_hint(
            "drop `type`: write `export * from '…'` or `export { … } from '…'`; \
           the compiler erases type-only re-exports itself (ADR-0018)",
          ),
      );
      p.add_fix(range, Fix {
        safety: FixSafety::Exact,
        message: "drop `type`".to_owned(),
        edits: vec![TextEdit {
          range,
          replacement: String::new(),
        }],
      });
    }
    match p.cur() {
      T!['{'] => return Present(parse_export_named_declaration(p, m)),
      T![*] => return Present(parse_export_all_declaration(p, m)),
      T![default] => return Present(parse_export_default_declaration(p, m)),
      _ => {},
    }
  }
  // `interface Name { … }` is the TypeScript habit: a structural `type`.
  if p.at(IDENT) && p.cur_text() == "interface" {
    return Present(parse_interface_declaration(p, m));
  }
  match p.cur() {
    T![fn] => Present(parse_fn_declaration(p, m)),
    T![struct] => Present(parse_struct_declaration(p, m)),
    T![enum] => Present(parse_enum_declaration(p, m)),
    T![type] => Present(parse_type_alias_declaration(p, m)),
    T![effect] => Present(parse_effect_declaration(p, m)),
    // A top-level attributed loop (`#[invariant(…)]` before `while`,
    // ADR-0029): the attributes parsed above belong to the statement.
    T![while] if has_attributes => Present(parse_while_statement(p, m)),
    T![impl] | T![class] => Present(parse_foreign_form(p, m, TOGI_BOGUS_ITEM)),
    _ =>
      if has_attributes || has_export {
        p.error(p.err_builder(
          "expected a declaration after the attribute or `export`",
          p.cur_range(),
        ));
        m.abandon(p);
        Absent
      } else {
        m.abandon(p);
        parse_top_level_statement(p)
      },
  }
}
/// `pub` or `pub(crate)` before a declaration: the Rust habit (ADR-0018).
/// The token is remapped to `export` (and any `(…)` restriction is swallowed
/// with it) so the declaration parses as an exported one; the fix rewrites
/// the whole `pub(…)` to `export`.
pub(super) fn diagnose_pub(p: &mut TogiParser) {
  let start = p.cur_range();
  p.bump_remap(T![export]);
  let mut end = start.end();
  if p.at(T!['(']) {
    // The `(…)` restriction has no slot in the declaration either, so it is
    // skipped as trivia along with the `pub` it followed.
    p.parse_as_skipped_trivia_tokens(|p| {
      let mut depth = 0_usize;
      loop {
        if p.at(EOF) {
          break;
        }
        if p.at(T!['(']) {
          depth += 1;
        } else if p.at(T![')']) {
          depth -= 1;
        }
        end = p.cur_range().end();
        p.bump_any();
        if depth == 0 {
          break;
        }
      }
    });
  }
  let range = TextRange::new(start.start(), end);
  p.error(
    p.err_builder("`pub` is not togi syntax", range)
      .with_hint("togi marks exports with `export`, as in JavaScript (ADR-0018)"),
  );
  p.add_fix(range, Fix {
    safety: FixSafety::Exact,
    message: "replace `pub` with `export`".to_owned(),
    edits: vec![TextEdit {
      range,
      replacement: "export".to_owned(),
    }],
  });
}
/// A top-level statement: module-level code runs as in JavaScript
/// (`app.get(...)`, ADR-0018), reusing the block statement nodes — `let`,
/// `for`/`while`, assignment and expression statements, and (so the
/// semantic stage can reject them with a diagnostic rather than a parse
/// error) `return`, `break` and `continue`.
pub(super) fn parse_top_level_statement(p: &mut TogiParser) -> ParsedSyntax {
  parse_statement(p)
}
