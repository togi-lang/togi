use biome_parser::{
  CompletedMarker,
  Marker,
  Parser,
  diagnostic::expected_node,
  parse_lists::{ParseNodeList, ParseSeparatedList},
  parse_recovery::{ParseRecoveryTokenSet, RecoveryResult},
  parsed_syntax::ParsedSyntax::{self, Absent, Present},
  token_set,
};

use super::{
  attributes::parse_attributes,
  eat_semicolons,
  expect_closing_brace,
  expect_line_break,
  expression::parse_member_name,
  list::Delimited,
  parse_name,
  parse_parameters,
  shared::parse_function_body,
  types::{
    parse_effect_row,
    parse_effect_sum,
    parse_field,
    parse_method_receiver_type,
    parse_return_type,
    parse_type,
    parse_type_parameters,
  },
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
/// `fn name(params) -> Type with e = expr`, or a
/// method `fn Type::name(self, ...)`.
pub(super) fn parse_fn_declaration(p: &mut TogiParser, m: Marker) -> CompletedMarker {
  p.bump(T![fn]);
  if at_method_receiver(p) {
    parse_method_receiver(p).ok();
    // Like `Type::name` in expressions, a method name may be a keyword
    // (`fn Map::new()`, `fn Int::from(n)`).
    parse_member_name(p);
  } else {
    parse_name(p).or_add_diagnostic(p, |p, range| expected_node("function name", range, p));
  }
  parse_type_parameters(p).ok();
  parse_parameters(p);
  parse_return_type(p).ok();
  parse_effect_row(p).ok();
  parse_function_body(p);
  m.complete(p, TOGI_FN_DECLARATION)
}
/// Whether the tokens at the cursor are a method receiver: a type name,
/// dotted or with arguments, followed by `::` (`Type::`, `Map<K, V>::`).
/// A plain `name<T>(...)` is a generic function, not a method, so the angle
/// brackets are skipped as a balanced run.
pub(super) fn at_method_receiver(p: &mut TogiParser) -> bool {
  if !p.at(IDENT) {
    return false;
  }
  let mut index = 1;
  while p.lookahead(index) == T![.] && p.lookahead(index + 1) == IDENT {
    index += 2;
  }
  if p.lookahead(index) == T![<] {
    let mut depth = 0_usize;
    loop {
      match p.lookahead(index) {
        T![<] => depth += 1,
        T![>] => {
          depth -= 1;
          if depth == 0 {
            index += 1;
            break;
          }
        },
        EOF => return false,
        _ => {},
      }
      index += 1;
    }
  }
  p.lookahead(index) == T![::]
}
/// `Type::`, the receiver of a method declaration (`Bag<T: Eq>::`).
pub(super) fn parse_method_receiver(p: &mut TogiParser) -> ParsedSyntax {
  let m = p.start();
  parse_method_receiver_type(p);
  p.expect(T![::]);
  Present(m.complete(p, TOGI_METHOD_RECEIVER))
}
/// What a lookahead scan of one delimited run (`( … )` or `{ … }`) found
/// at its own depth: a named first element (`name: …`), how many elements
/// it holds, and whether an element is a bare `..` rest.
pub struct DelimitedScan {
  pub(super) has_named: bool,
  pub(super) elements: usize,
  pub(super) has_rest: bool,
}
/// Scans the delimited run at the cursor without consuming it, at the
/// run's own depth only (nested brackets and `<…>` hide their contents).
/// The parser uses this to tell named-field braces from a single unnamed
/// field before the fields themselves are parsed.
pub fn scan_delimited(p: &mut TogiParser) -> DelimitedScan {
  let mut scan = DelimitedScan {
    has_named: false,
    elements: 0,
    has_rest: false,
  };
  let mut depth: i32 = 0;
  let mut at_element_start = false;
  for index in 0 .. 512usize {
    let kind = p.lookahead(index);
    match kind {
      EOF => break,
      T!['('] | T!['['] | T!['{'] | T![<] => {
        if depth == 1 && at_element_start {
          scan.elements += 1;
          at_element_start = false;
        }
        depth += 1;
        if index == 0 {
          at_element_start = true;
        }
      },
      T![')'] | T![']'] | T!['}'] | T![>] => {
        depth -= 1;
        if depth <= 0 {
          break;
        }
      },
      T![,] if depth == 1 => {
        at_element_start = true;
      },
      T![..] if depth == 1 && at_element_start => {
        scan.has_rest = true;
        scan.elements += 1;
        at_element_start = false;
      },
      _ if depth == 1 && at_element_start => {
        scan.elements += 1;
        if (kind == IDENT || kind.is_keyword()) && p.lookahead(index + 1) == T![:] {
          scan.has_named = true;
        }
        at_element_start = false;
      },
      _ => {},
    }
  }
  scan
}
/// The `{ … }` or `( … )` fields of a struct or variant declaration
/// (ADR-0021): named fields use braces, a single unnamed field uses
/// parentheses. The wrong delimiter for the field shape is a habit
/// diagnostic whose fix swaps the delimiters.
pub(super) fn parse_declaration_fields(
  p: &mut TogiParser,
  fields_kind: TogiSyntaxKind,
  brace_example: &str,
  paren_example: &str,
) {
  let brace = p.at(T!['{']);
  let open_range = p.cur_range();
  let scan = scan_delimited(p);
  let close = if brace { T!['}'] } else { T![')'] };
  let fields = p.start();
  p.bump_any();
  p.with_newlines(false, |p| {
    Delimited {
      list_kind: TOGI_FIELD_LIST,
      close,
      element_name: "field",
      bogus_kind: TOGI_BOGUS,
      parse_element: parse_field,
    }
    .parse_list(p);
  });
  let close_range = p.cur_range();
  if brace {
    expect_closing_brace(p, open_range);
  } else {
    p.expect(T![')']);
  }
  fields.complete(p, fields_kind);
  if !brace && scan.has_named {
    p.error(
      p.err_builder("fields use `{ … }`, not `( … )`", open_range)
        .with_hint(format!("declare the fields in braces: `{brace_example}`")),
    );
    p.add_fix(open_range, Fix {
      safety: FixSafety::Exact,
      message: "replace `( … )` with `{ … }`".to_owned(),
      edits: vec![
        TextEdit {
          range: open_range,
          replacement: "{".to_owned(),
        },
        TextEdit {
          range: close_range,
          replacement: "}".to_owned(),
        },
      ],
    });
  } else if brace && !scan.has_named && scan.elements == 1 {
    p.error(
      p.err_builder("fields use `( … )`, not `{ … }`", open_range)
        .with_hint(format!(
          "a single unnamed field uses parentheses: `{paren_example}`"
        )),
    );
    p.add_fix(open_range, Fix {
      safety: FixSafety::Exact,
      message: "replace `{ … }` with `( … )`".to_owned(),
      edits: vec![
        TextEdit {
          range: open_range,
          replacement: "(".to_owned(),
        },
        TextEdit {
          range: close_range,
          replacement: ")".to_owned(),
        },
      ],
    });
  }
}
/// `struct Order { items: Array<Item> }` or the newtype `struct UserId(String)`.
pub(super) fn parse_struct_declaration(p: &mut TogiParser, m: Marker) -> CompletedMarker {
  p.bump(T![struct]);
  parse_name(p).or_add_diagnostic(p, |p, range| expected_node("struct name", range, p));
  parse_type_parameters(p).ok();
  if p.at(T!['{']) || p.at(T!['(']) {
    parse_declaration_fields(
      p,
      TOGI_STRUCT_FIELDS,
      "struct Point { x: Number, y: Number }",
      "struct UserId(String)",
    );
  }
  m.complete(p, TOGI_STRUCT_DECLARATION)
}
/// `enum Shape { Circle(Number), Rect { width: Number }, Empty }` (ADR-0020).
pub(super) fn parse_enum_declaration(p: &mut TogiParser, m: Marker) -> CompletedMarker {
  p.bump(T![enum]);
  parse_name(p).or_add_diagnostic(p, |p, range| expected_node("enum name", range, p));
  parse_type_parameters(p).ok();
  let open_range = p.cur_range();
  p.expect(T!['{']);
  p.with_newlines(false, |p| {
    Delimited {
      list_kind: TOGI_VARIANT_LIST,
      close: T!['}'],
      element_name: "variant",
      bogus_kind: TOGI_BOGUS,
      parse_element: parse_enum_variant,
    }
    .parse_list(p);
  });
  expect_closing_brace(p, open_range);
  m.complete(p, TOGI_ENUM_DECLARATION)
}
pub(super) fn parse_enum_variant(p: &mut TogiParser) -> ParsedSyntax {
  if !p.at(IDENT) && !p.at(T![#]) {
    return Absent;
  }
  let m = p.start();
  parse_attributes(p).ok();
  parse_name(p).or_add_diagnostic(p, |p, range| expected_node("variant name", range, p));
  if p.at(T!['{']) || p.at(T!['(']) {
    parse_declaration_fields(
      p,
      TOGI_VARIANT_FIELDS,
      "Rect { width: Number, height: Number }",
      "Circle(Number)",
    );
  }
  Present(m.complete(p, TOGI_ENUM_VARIANT))
}
/// `type User = { name: String }`: `type` only ever names a structural type.
pub(super) fn parse_type_alias_declaration(p: &mut TogiParser, m: Marker) -> CompletedMarker {
  p.bump(T![type]);
  parse_name(p).or_add_diagnostic(p, |p, range| expected_node("type name", range, p));
  parse_type_parameters(p).ok();
  if p.at(T![=]) {
    let eq_range = p.cur_range();
    p.bump(T![=]);
    if parse_type(p).is_absent() {
      p.error(
        p.err_builder("expected a type after `=`", eq_range)
          .with_hint("add the type on the same line as the `=`"),
      );
    }
  } else {
    p.expect(T![=]);
  }
  m.complete(p, TOGI_TYPE_ALIAS_DECLARATION)
}
/// `effect Log { fn log(message: String) -> () }` (ADR-0016) or the alias
/// `effect App = Async + Js + Log` (ADR-0007). The two shapes share the
/// `effect name` prefix and complete as different node kinds.
pub(super) fn parse_effect_declaration(p: &mut TogiParser, m: Marker) -> CompletedMarker {
  p.bump(T![effect]);
  parse_name(p).or_add_diagnostic(p, |p, range| expected_node("effect name", range, p));
  // A generic effect: `effect State<S> { … }` (ADR-0016).
  parse_type_parameters(p).ok();
  if p.at(T![=]) {
    p.bump(T![=]);
    parse_effect_sum(p).or_add_diagnostic(p, |p, range| expected_node("effect name", range, p));
    return m.complete(p, TOGI_EFFECT_ALIAS_DECLARATION);
  }
  if p.at(T!['{']) {
    let open_range = p.cur_range();
    p.bump(T!['{']);
    p.with_newlines(true, |p| EffectOperationList.parse_list(p));
    expect_closing_brace(p, open_range);
  } else {
    p.error(p.err_builder(
      "expected `{` with the effect operations or `=` with an effect alias",
      p.cur_range(),
    ));
  }
  m.complete(p, TOGI_EFFECT_DECLARATION)
}
pub(super) struct EffectOperationList;
impl ParseNodeList for EffectOperationList {
  type Kind = TogiSyntaxKind;
  type Parser<'source> = TogiParser<'source>;

  const LIST_KIND: Self::Kind = TOGI_EFFECT_OPERATION_LIST;

  fn parse_element(&mut self, p: &mut Self::Parser<'_>) -> ParsedSyntax {
    let operation = parse_effect_operation(p);
    if operation.is_present() && !eat_semicolons(p, T!['}']) {
      expect_line_break(p, "effect operation", T!['}']);
    }
    operation
  }

  fn is_at_list_end(&self, p: &mut Self::Parser<'_>) -> bool {
    p.at(T!['}'])
  }

  fn recover(&mut self, p: &mut Self::Parser<'_>, parsed: ParsedSyntax) -> RecoveryResult {
    parsed.or_recover_with_token_set(
      p,
      &ParseRecoveryTokenSet::new(TOGI_BOGUS, token_set![T!['}']]).enable_recovery_on_line_break(),
      |p, range| expected_node("effect operation", range, p),
    )
  }
}
/// `fn log(message: String) -> ()` or `ctl abort(reason: String) -> Never`.
/// An operation is a signature only: typed parameters and an optional return
/// type (an omitted `-> ()` reads the same as on functions, ADR-0008), plus
/// an optional native-effect row `with Async` / `with Js` (ADR-0016).
pub(super) fn parse_effect_operation(p: &mut TogiParser) -> ParsedSyntax {
  let kind = match p.cur() {
    T![fn] => TOGI_EFFECT_FN_OPERATION,
    T![ctl] => TOGI_EFFECT_CTL_OPERATION,
    _ => return Absent,
  };
  let m = p.start();
  p.bump_any();
  parse_name(p).or_add_diagnostic(p, |p, range| expected_node("operation name", range, p));
  parse_parameters(p);
  parse_return_type(p).ok();
  parse_effect_row(p).ok();
  Present(m.complete(p, kind))
}
