//! Built-in type parameter bounds (`<T: Eq + Ord>`): typed accessors and
//! recovery from a bound missing after `:` or `+`.

use biome_rowan::{AstNodeList, AstSeparatedList};
use togi_syntax::{
  AnyTogiItem,
  AnyTogiMethodReceiverTypeArgument,
  FileKind,
  TogiGenericParameter,
  parse,
};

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
#[allow(
  clippy::type_complexity,
  reason = "the table is (source, expected (name, bounds) pairs)"
)]
fn bounds_parse_on_method_receivers() {
  let cases: &[(&str, &[(&str, &[&str])])] = &[
    ("fn Bag<T: Inspect>::describe(self) -> String = 'x'\n", &[(
      "T",
      &["Inspect"],
    )]),
    (
      "fn Pair<A: Eq + Ord, B: Hash>::check(self) -> Bool = true\n",
      &[("A", &["Eq", "Ord"]), ("B", &["Hash"])],
    ),
    ("fn Bag<T:Eq+Ord>::describe(self) -> String = 'x'\n", &[(
      "T",
      &["Eq", "Ord"],
    )]),
  ];
  for (source, expected) in cases {
    let parsed = parse(source, FileKind::Tg);
    assert!(!parsed.has_errors(), "{source}: {:?}", parsed.diagnostics());
    let items: Vec<_> = parsed.tree().items().iter().collect();
    let [AnyTogiItem::TogiFnDeclaration(function)] = items.as_slice() else {
      panic!("expected one function for {source:?}, got {items:?}");
    };
    let receiver = function.receiver().expect("a method receiver");
    let receiver_type = receiver.ty().expect("the receiver type");
    let arguments = receiver_type
      .type_arguments()
      .expect("receiver type arguments")
      .items();
    let parameters: Vec<_> = (&arguments)
      .into_iter()
      .map(|argument| {
        let Ok(AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(parameter)) = argument
        else {
          panic!("expected a bounded generic parameter in {source:?}");
        };
        (name_text(&parameter), bounds_text(&parameter))
      })
      .collect();
    let expected_owned: Vec<(String, Vec<String>)> = expected
      .iter()
      .map(|(name, bounds)| {
        (
          (*name).to_owned(),
          bounds.iter().map(|bound| (*bound).to_owned()).collect(),
        )
      })
      .collect();
    assert_eq!(parameters, expected_owned, "source: {source}");
    assert_eq!(
      function.name().expect("method name").to_string(),
      if source.contains("check") {
        "check"
      } else {
        "describe"
      }
    );
  }
}

#[test]
fn specialized_method_receivers_still_parse_as_types() {
  for source in [
    "fn Bag<Int>::sum(self) -> Int = 0\n",
    "fn Pair<Int, String>::show(self) -> String = 'x'\n",
    "fn Pair<Array<Int>, String>::show(self) -> String = 'x'\n",
  ] {
    let parsed = parse(source, FileKind::Tg);
    assert!(!parsed.has_errors(), "{source}: {:?}", parsed.diagnostics());
    let items: Vec<_> = parsed.tree().items().iter().collect();
    let [AnyTogiItem::TogiFnDeclaration(function)] = items.as_slice() else {
      panic!("expected one function for {source:?}");
    };
    let receiver = function.receiver().expect("a method receiver");
    let receiver_type = receiver.ty().expect("the receiver type");
    assert!(
      receiver_type
        .type_arguments()
        .expect("receiver type arguments")
        .items()
        .iter()
        .all(|argument| matches!(
          argument,
          Ok(AnyTogiMethodReceiverTypeArgument::AnyTogiType(_))
        )),
      "specialized receiver arguments stay plain types: {source}"
    );
  }
}

#[test]
fn rust_habit_colon2_before_angle_on_receiver_recovers() {
  let source = "fn Bag::<T>::empty() -> Int = 0\n";
  let parsed = parse(source, FileKind::Tg);
  assert!(parsed.has_errors(), "the habit must be diagnosed");
  let messages: Vec<String> = parsed
    .diagnostics()
    .iter()
    .map(|diagnostic| diagnostic.message().to_owned())
    .collect();
  assert!(
    messages
      .iter()
      .any(|message| message.contains("`::` before `<` is not togi syntax")),
    "expected the ::< habit diagnostic, got {messages:?}"
  );
  let fixes: Vec<String> = parsed
    .diagnostics()
    .iter()
    .flat_map(|diagnostic| diagnostic.fixes().iter().map(|fix| fix.message.clone()))
    .collect();
  assert!(
    fixes
      .iter()
      .any(|message| message.contains("remove the `::`")),
    "expected a removal fix, got {fixes:?}"
  );
  // Recovery: the method declaration (receiver, name, params) survives
  // as one function item instead of cascading into a bogus path.
  let items: Vec<_> = parsed.tree().items().iter().collect();
  let [AnyTogiItem::TogiFnDeclaration(function)] = items.as_slice() else {
    panic!("expected the method to survive, got {items:?}");
  };
  assert!(function.receiver().is_some(), "receiver: {function:?}");
  assert_eq!(function.name().expect("method name").to_string(), "empty");
  assert!(
    function.parameters().is_ok(),
    "parameters survive: {function:?}"
  );
}

#[test]
fn nested_generic_receiver_closes_both_angles() {
  let parsed = parse("fn Box<Array<Int>>::f(self) -> Int = 0\n", FileKind::Tg);
  assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
  let items: Vec<_> = parsed.tree().items().iter().collect();
  let [AnyTogiItem::TogiFnDeclaration(function)] = items.as_slice() else {
    panic!("expected one function, got {items:?}");
  };
  let receiver = function.receiver().expect("a method receiver");
  let receiver_type = receiver.ty().expect("the receiver type");
  assert_eq!(
    receiver_type.names().len(),
    1,
    "receiver names: {receiver_type:?}"
  );
  assert!(
    receiver_type
      .type_arguments()
      .expect("receiver type arguments")
      .items()
      .iter()
      .all(|argument| matches!(
        argument,
        Ok(AnyTogiMethodReceiverTypeArgument::AnyTogiType(_))
      )),
    "nested `Array<Int>` stays a plain type argument"
  );
  assert_eq!(function.name().expect("method name").to_string(), "f");
}

#[test]
fn dotted_receiver_with_bounds_parses() {
  let parsed = parse("fn m.Bag<T: Eq>::f(self) -> Bool = true\n", FileKind::Tg);
  assert!(!parsed.has_errors(), "{:?}", parsed.diagnostics());
  let items: Vec<_> = parsed.tree().items().iter().collect();
  let [AnyTogiItem::TogiFnDeclaration(function)] = items.as_slice() else {
    panic!("expected one function, got {items:?}");
  };
  let receiver = function.receiver().expect("a method receiver");
  let receiver_type = receiver.ty().expect("the receiver type");
  assert_eq!(
    receiver_type.names().len(),
    2,
    "dotted receiver keeps both name segments: {receiver_type:?}"
  );
  let arguments = receiver_type
    .type_arguments()
    .expect("receiver type arguments")
    .items();
  let parameters: Vec<_> = (&arguments)
    .into_iter()
    .map(|argument| {
      let Ok(AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(parameter)) = argument else {
        panic!("expected a bounded generic parameter");
      };
      (name_text(&parameter), bounds_text(&parameter))
    })
    .collect();
  assert_eq!(parameters, [("T".to_owned(), vec!["Eq".to_owned()])]);
}

#[test]
fn missing_bound_on_receiver_recovers() {
  let parsed = parse("fn Bag<T:>::f(self) -> Bool = true\n", FileKind::Tg);
  assert!(parsed.has_errors(), "must not parse cleanly");
  assert!(
    parsed
      .diagnostics()
      .iter()
      .any(|diagnostic| diagnostic.message().contains("type bound")),
    "expected a missing-bound diagnostic, got {:?}",
    parsed.diagnostics()
  );
  let items: Vec<_> = parsed.tree().items().iter().collect();
  let [AnyTogiItem::TogiFnDeclaration(function)] = items.as_slice() else {
    panic!("expected the method to survive, got {items:?}");
  };
  assert_eq!(function.name().expect("method name").to_string(), "f");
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
