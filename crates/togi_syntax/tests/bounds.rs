//! Built-in type parameter bounds (`<T: Eq + Ord>`): typed accessors and
//! recovery from a bound missing after `:` or `+`.

use biome_rowan::{AstNodeList, AstSeparatedList};
use togi_syntax::{AnyTogiItem, FileKind, TogiGenericParameter, parse};

fn name_text(parameter: &TogiGenericParameter) -> String {
  parameter
    .name()
    .expect("the parameter name")
    .value_token()
    .expect("the name token")
    .text_trimmed()
    .to_owned()
}

fn bounds_text(parameter: &TogiGenericParameter) -> Vec<String> {
  let Some(bounds) = parameter.bounds() else {
    return Vec::new();
  };
  assert!(bounds.colon_token().is_ok(), "the `:` before the bounds");
  let list = bounds.bounds();
  list
    .iter()
    .map(|bound| {
      bound
        .expect("a bound")
        .value_token()
        .expect("the bound token")
        .text_trimmed()
        .to_owned()
    })
    .collect()
}

fn fn_parameters(source: &str) -> Vec<(String, Vec<String>)> {
  let parsed = parse(source, FileKind::Tg);
  assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
  let items: Vec<_> = parsed.tree().items().iter().collect();
  let [AnyTogiItem::TogiFnDeclaration(function)] = items.as_slice() else {
    panic!("expected one function, got {items:?}");
  };
  function
    .type_parameters()
    .expect("type parameters")
    .parameters()
    .iter()
    .map(|parameter| {
      let parameter = parameter.expect("a type parameter");
      (name_text(&parameter), bounds_text(&parameter))
    })
    .collect()
}

#[test]
fn single_and_multiple_bounds_parse() {
  assert_eq!(
    fn_parameters("fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = true\n"),
    [("T".to_owned(), vec!["Eq".to_owned()])]
  );
  assert_eq!(
    fn_parameters("fn maxOf<T: Eq + Ord>(xs: Array<T>) -> T = xs[0]\n"),
    [("T".to_owned(), vec!["Eq".to_owned(), "Ord".to_owned()])]
  );
  assert_eq!(
    fn_parameters("fn f<T: Eq, U: Hash + Inspect>(x: T, y: U) = x\n"),
    [
      ("T".to_owned(), vec!["Eq".to_owned()]),
      ("U".to_owned(), vec![
        "Hash".to_owned(),
        "Inspect".to_owned()
      ]),
    ]
  );
  assert_eq!(fn_parameters("fn g<T>(x: T) = x\n"), [(
    "T".to_owned(),
    Vec::new()
  )]);
}

#[test]
fn bounds_parse_on_type_declarations() {
  let source = "struct Pair<T: Eq> { first: T }\n\
                enum Opt<T: Eq + Ord> { Some(T), None }\n\
                type Id<T: Hash> = T\n";
  let parsed = parse(source, FileKind::Tg);
  assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
  let items: Vec<_> = parsed.tree().items().iter().collect();
  let [
    AnyTogiItem::TogiStructDeclaration(structure),
    AnyTogiItem::TogiEnumDeclaration(enumeration),
    AnyTogiItem::TogiTypeAliasDeclaration(alias),
  ] = items.as_slice()
  else {
    panic!("expected struct, enum and alias, got {items:?}");
  };
  for (declaration, expected) in [
    (
      structure.type_parameters().expect("struct type parameters"),
      vec!["Eq".to_owned()],
    ),
    (
      enumeration.type_parameters().expect("enum type parameters"),
      vec!["Eq".to_owned(), "Ord".to_owned()],
    ),
    (
      alias.type_parameters().expect("alias type parameters"),
      vec!["Hash".to_owned()],
    ),
  ] {
    let parameters: Vec<_> = declaration
      .parameters()
      .iter()
      .map(|parameter| bounds_text(&parameter.expect("a type parameter")))
      .collect();
    assert_eq!(parameters, [expected]);
  }
}

#[test]
fn missing_bound_after_colon_or_plus_recovers() {
  for source in [
    "fn f<T:>(x: T) = x\n",
    "fn f<T: Eq +>(x: T) = x\n",
    "fn f<T:, U>(x: T, y: U) = x\n",
    "fn f<T: Eq +, U>(x: T, y: U) = x\n",
  ] {
    let parsed = parse(source, FileKind::Tg);
    assert!(parsed.has_errors(), "must not parse cleanly: {source}");
    assert!(
      parsed
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.message().contains("type bound")),
      "expected a missing-bound diagnostic for {source:?}, got {:?}",
      parsed.diagnostics()
    );
    // Recovery: the function and its first parameter still parse.
    let items: Vec<_> = parsed.tree().items().iter().collect();
    let [AnyTogiItem::TogiFnDeclaration(function)] = items.as_slice() else {
      panic!("expected the function to survive in {source:?}, got {items:?}");
    };
    let first = function
      .type_parameters()
      .expect("type parameters")
      .parameters()
      .iter()
      .next()
      .expect("the first type parameter")
      .expect("a type parameter");
    assert_eq!(name_text(&first), "T", "source: {source}");
  }
}
