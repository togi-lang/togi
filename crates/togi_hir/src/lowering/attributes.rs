use super::{
  AnyTogiAttributeArgument,
  AnyTogiExpression,
  AstNode,
  Diagnostic,
  TextRange,
  TogiAttributes,
  decode_string_literal,
  name_text,
};

/// Reports `not supported yet: attributes` unless every attribute is
/// a `#[allow(...)]` suppression (ADR-0002): suppressions are for the
/// linter (`sumu_lint`) to consume, and must not stop compilation.
pub(super) fn report_unsupported_attributes(
  attributes: &TogiAttributes,
  diagnostics: &mut Vec<Diagnostic>,
) {
  let list = attributes.items();
  let has_other = (&list).into_iter().any(|attribute| {
    attribute
      .name()
      .ok()
      .map_or_else(String::new, |name| name_text(&name))
      != "allow"
  });
  if has_other {
    diagnostics.push(Diagnostic::unsupported(
      "not supported yet: attributes",
      attributes.range(),
    ));
  }
}

/// What attribute lowering recognized on one item.
pub(super) struct ParsedAttributes {
  pub(super) derives: crate::DeriveFlags,
  pub(super) is_test: bool,
  /// Whether `#[total]` was written (ADR-0029).
  pub(super) is_total: bool,
  /// The `#[decreases(...)]` argument text, as written (ADR-0029).
  pub(super) decreases: Option<String>,
  /// `#[invariant(...)]` argument texts, as written (ADR-0029).
  pub(super) invariants: Vec<String>,
  pub(super) tag: Option<(String, TextRange)>,
  /// Whether any attribute was present that this position does not
  /// recognize (those keep the `not supported yet: attributes`
  /// diagnostic).
  pub(super) others: bool,
}

/// Parses an item's attributes (ADR-0009, ADR-0020, ADR-0029,
/// ADR-0032), recognizing only what the flags allow:
/// `#[derive(Eq, Ord, Inspect, Decode, Encode, Default, Hash, Arbitrary)]` on
/// `struct`/`enum`, `#[tag('…')]` on `enum`, `#[test]` /
/// `#[requires(...)]` / `#[ensures(...)]` / `#[decreases(...)]` /
/// `#[total]` on `fn`, and `#[invariant(...)]` on `struct` (ADR-0029).
/// An unknown derive name is its own diagnostic; every other
/// unrecognized attribute reports through `others`. Contract
/// arguments are recorded as written text here; `fn` clauses are
/// lowered into the body arena separately.
#[derive(Clone, Copy)]
pub(super) enum AttributePosition {
  Function,
  Struct,
  Enum,
}

pub(super) fn parse_attributes(
  attributes: &TogiAttributes,
  position: AttributePosition,
  diagnostics: &mut Vec<Diagnostic>,
) -> ParsedAttributes {
  let allow_tag = matches!(position, AttributePosition::Enum);
  let allow_derive = matches!(
    position,
    AttributePosition::Enum | AttributePosition::Struct
  );
  let allow_test = matches!(position, AttributePosition::Function);
  let allow_contracts = allow_test;
  let allow_invariant = matches!(position, AttributePosition::Struct);
  let mut parsed = ParsedAttributes {
    derives: crate::DeriveFlags::default(),
    is_test: false,
    is_total: false,
    decreases: None,
    invariants: Vec::new(),
    tag: None,
    others: false,
  };
  let list = attributes.items();
  for attribute in &list {
    let name = attribute
      .name()
      .ok()
      .map_or_else(String::new, |name| name_text(&name));
    match name.as_str() {
      // `#[allow(...)]` suppressions (ADR-0002) are recognized on every
      // item `parse_attributes` runs on; they carry no HIR meaning.
      "allow" => {},
      "derive" if allow_derive =>
        if let Some(arguments) = attribute.arguments() {
          let items = arguments.items();
          for argument in (&items).into_iter().flatten() {
            let text = argument
              .syntax()
              .text_trimmed()
              .to_string()
              .trim()
              .to_owned();
            apply_derive_argument(
              &mut parsed.derives,
              &text,
              argument.syntax().text_trimmed_range(),
              diagnostics,
            );
          }
        } else {
          parsed.others = true;
        },
      "test" if allow_test && attribute.arguments().is_none() => {
        parsed.is_test = true;
      },
      // `#[requires(...)]` / `#[ensures(...)]` (ADR-0029) are
      // recognized on `fn` here so they do not report as unsupported;
      // their clauses are lowered (and validated) with the body.
      "requires" | "ensures" if allow_contracts => {},
      // `#[total]` (ADR-0029): a no-argument marker on `fn`.
      "total" if allow_contracts && attribute.arguments().is_none() => {
        parsed.is_total = true;
      },
      // `#[decreases(...)]` on `fn` and `#[invariant(...)]` on
      // `struct` (ADR-0029): recorded as written text on the item.
      "decreases" if allow_contracts =>
        if let Some(text) = first_argument_text(&attribute) {
          parsed.decreases = Some(text);
        } else {
          parsed.others = true;
        },
      "invariant" if allow_invariant =>
        if let Some(text) = first_argument_text(&attribute) {
          parsed.invariants.push(text);
        } else {
          parsed.others = true;
        },
      "tag" if allow_tag => {
        let mut found = false;
        if let Some(arguments) = attribute.arguments() {
          let items = arguments.items();
          for argument in &items {
            if let Ok(AnyTogiAttributeArgument::AnyTogiExpression(
              AnyTogiExpression::TogiStringLiteralExpression(literal),
            )) = argument
              && let Ok(token) = literal.value_token()
            {
              parsed.tag = Some((decode_string_literal(token.text_trimmed()), literal.range()));
              found = true;
              break;
            }
          }
        }
        if !found {
          parsed.others = true;
        }
      },
      _ => {
        parsed.others = true;
      },
    }
  }
  parsed
}

/// Records one `#[derive(…)]` argument: a known derive name sets its
/// flag; anything else is a `togi/unknown-derive` diagnostic.
fn apply_derive_argument(
  derives: &mut crate::DeriveFlags,
  text: &str,
  range: TextRange,
  diagnostics: &mut Vec<Diagnostic>,
) {
  match text {
    "Eq" => derives.eq = true,
    "Ord" => derives.ord = true,
    "Inspect" => derives.inspect = true,
    "Decode" => derives.decode = true,
    "Encode" => derives.encode = true,
    "Default" => derives.default = true,
    "Hash" => derives.hash = true,
    "Arbitrary" => derives.arbitrary = true,
    _ => diagnostics.push(
      Diagnostic::new(
        "togi/unknown-derive",
        format!(
          "unknown derive `{text}`: expected Eq, Ord, Inspect, Decode, Encode, Default, Hash or Arbitrary"
        ),
        range,
      ),
    ),
  }
}

/// The written text of an attribute's first argument, trimmed.
fn first_argument_text(attribute: &togi_syntax::TogiAttribute) -> Option<String> {
  let arguments = attribute.arguments()?;
  let items = arguments.items();
  (&items).into_iter().flatten().next().map(|argument| {
    argument
      .syntax()
      .text_trimmed()
      .to_string()
      .trim()
      .to_owned()
  })
}
