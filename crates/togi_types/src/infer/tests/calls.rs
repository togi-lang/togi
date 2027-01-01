use super::check;

#[test]
fn wrong_argument_names_the_parameter() {
  let diagnostics =
    check("fn greet(name: String) -> String = `hi ${name}`\n\nconsole.log(greet(42))\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")
      && d.contains("expected String, found Int")
      && d.contains("parameter `name` of `greet`")),
    "{diagnostics:?}"
  );
}

#[test]
fn missing_and_unknown_fields_are_named() {
  // A constructor call omitting a required field: the error
  // names the field and shows the full construction.
  let diagnostics =
    check("struct User { name: String, age: Int }\n\nlet user = User { name: 'Ada' }\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/no-field")
      && d.contains("missing field `age`")
      && d.contains("User { name: …, age: … }")),
    "{diagnostics:?}"
  );
  // A record literal missing a declared field.
  let diagnostics = check(
    "fn greet(user: { name: String, age: Int }) -> String = user.name\n\nlet x = greet({ name: 'Ada' })\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/no-field") && d.contains("missing field `age`")),
    "{diagnostics:?}"
  );
  // A misspelled field access names the fields that exist
  // (and suggests the intended one when it is close).
  let diagnostics = check(
    "struct User { name: String, age: Int }\n\nlet user = User { name: 'Ada', age: 36 }\nconsole.log(user.naem)\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/no-field")
      && d.contains("has no field `naem`")
      && d.contains("its fields are `name`, `age`")),
    "{diagnostics:?}"
  );
  let diagnostics = check(
    "struct User { name: String, age: Int }\n\nlet user = User { name: 'Ada', age: 36 }\nconsole.log(user.nam)\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/no-field")
      && d.contains("has no field `nam`")
      && d.contains("did you mean `name`")),
    "{diagnostics:?}"
  );
}
