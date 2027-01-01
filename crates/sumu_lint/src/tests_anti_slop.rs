use super::{
  EMPTY_TEST_CODE,
  NAMING_CODE,
  NO_UNWRAP_CODE,
  PLACEHOLDER_REASON_CODE,
  REDUNDANT_CLOSURE_CODE,
  SUSPICIOUS_OP_CODE,
  SWALLOWED_ERROR_CODE,
  UNUSED_MUST_USE_CODE,
  WILDCARD_MATCH_CODE,
  tests::{count_code, lint},
};

#[test]
fn no_unwrap_flags_unwrap_expect_and_panic_outside_tests() {
  let source = "fn a(opt: Option<Int>) -> Int = opt.unwrap()\n\
                fn b(opt: Option<Int>) -> Int = opt.expect('need a value')\n\
                fn c() = panic('boom')\n";
  let diags = lint(source, "main.tg");
  assert_eq!(count_code(&diags, NO_UNWRAP_CODE), 3, "{diags:?}");
}

#[test]
fn no_unwrap_allows_test_fns_and_unwrap_or() {
  let in_test = "#[test]\nfn t(opt: Option<Int>) {\n  inspect(opt.unwrap(), '1')\n}\n";
  assert_eq!(count_code(&lint(in_test, "main.tg"), NO_UNWRAP_CODE), 0);
  let fallback = "fn f(opt: Option<Int>) -> Int = opt.unwrapOr(0)\n";
  assert_eq!(count_code(&lint(fallback, "main.tg"), NO_UNWRAP_CODE), 0);
}

#[test]
fn no_unwrap_allow_with_reason_suppresses() {
  let source = "#[allow(sumu/no-unwrap, reason: 'fixture')]\n\
                fn f(opt: Option<Int>) -> Int = opt.unwrap()\n";
  assert!(
    lint(source, "main.tg").is_empty(),
    "{:?}",
    lint(source, "main.tg")
  );
}

#[test]
fn swallowed_error_flags_try_unwrap_or_and_discarded_err() {
  let try_source = "fn f() = JSON.parse('{}').try.unwrapOr(0)\n";
  assert_eq!(
    count_code(&lint(try_source, "main.tg"), SWALLOWED_ERROR_CODE),
    1
  );
  let err_source = "fn f(result: Result<Int, String>) -> Int = match result {\n\
                    Ok(value) => value\n  Err(_) => 0\n}\n";
  assert_eq!(
    count_code(&lint(err_source, "main.tg"), SWALLOWED_ERROR_CODE),
    1
  );
  let unused_binding = "fn f(result: Result<Int, String>) -> Int = match result {\n\
                        Ok(value) => value\n  Err(error) => 0\n}\n";
  assert_eq!(
    count_code(&lint(unused_binding, "main.tg"), SWALLOWED_ERROR_CODE),
    1
  );
}

#[test]
fn swallowed_error_allows_handled_try_and_used_err_binding() {
  let try_source = "fn f() = JSON.parse('{}').try\n";
  assert_eq!(
    count_code(&lint(try_source, "main.tg"), SWALLOWED_ERROR_CODE),
    0
  );
  let err_source = "fn f(result: Result<Int, String>) -> Int = match result {\n\
                    Ok(value) => value\n  Err(error) => error.length\n}\n";
  assert_eq!(
    count_code(&lint(err_source, "main.tg"), SWALLOWED_ERROR_CODE),
    0
  );
  let no_try = "fn f(opt: Option<Int>) -> Int = opt.unwrapOr(0)\n";
  assert_eq!(
    count_code(&lint(no_try, "main.tg"), SWALLOWED_ERROR_CODE),
    0
  );
}

#[test]
fn swallowed_error_allow_with_reason_suppresses() {
  let source = "#[allow(sumu/swallowed-error, reason: 'fixture')]\nfn f() = JSON.parse('{}').try.unwrapOr(0)\n";
  assert!(
    lint(source, "main.tg").is_empty(),
    "{:?}",
    lint(source, "main.tg")
  );
}

#[test]
fn wildcard_match_flags_wildcard_over_variant_arms() {
  let source = "fn f(shape) = match shape {\n\
                Circle(radius) => radius\n  Rect { width, height } => width\n  _ => 0\n}\n";
  assert_eq!(count_code(&lint(source, "main.tg"), WILDCARD_MATCH_CODE), 1);
}

#[test]
fn wildcard_match_skips_literal_and_range_matches() {
  let source = "fn f(x) = match x {\n  0 => 'zero'\n  1..3 => 'small'\n  _ => 'other'\n}\n";
  assert_eq!(count_code(&lint(source, "main.tg"), WILDCARD_MATCH_CODE), 0);
  let wrapped = "fn f(opt) = match opt {\n  Some(1) => 1\n  _ => 0\n}\n";
  assert_eq!(
    count_code(&lint(wrapped, "main.tg"), WILDCARD_MATCH_CODE),
    0
  );
}

#[test]
fn wildcard_match_allow_with_reason_suppresses() {
  let source = "#[allow('sumu/wildcard-match', reason: 'fixture')]\n\
                fn f(shape) = match shape {\n  Circle(radius) => radius\n  _ => 0\n}\n";
  assert_eq!(count_code(&lint(source, "main.tg"), WILDCARD_MATCH_CODE), 0);
}

#[test]
fn empty_test_flags_tests_without_an_assertion_call() {
  let source = "#[test]\nfn nothingChecked() {\n}\n";
  assert_eq!(count_code(&lint(source, "main.tg"), EMPTY_TEST_CODE), 1);
}

#[test]
fn empty_test_allows_assertions_and_property_tests() {
  let asserted = "#[test]\nfn checked() {\n  inspect(1, '1')\n}\n";
  assert_eq!(count_code(&lint(asserted, "main.tg"), EMPTY_TEST_CODE), 0);
  let panicking = "#[test]\nfn loud() {\n  panic('nope')\n}\n";
  assert_eq!(count_code(&lint(panicking, "main.tg"), EMPTY_TEST_CODE), 0);
  let property = "#[test]\nfn positive(x: Int) -> Bool = x > 0\n";
  assert_eq!(count_code(&lint(property, "main.tg"), EMPTY_TEST_CODE), 0);
}

#[test]
fn empty_test_allow_with_reason_suppresses() {
  let source = "#[allow(sumu/empty-test, reason: 'fixture')]\n\
                #[test]\nfn nothingChecked() {\n}\n";
  assert_eq!(count_code(&lint(source, "main.tg"), EMPTY_TEST_CODE), 0);
}

#[test]
fn suspicious_op_flags_identical_operands() {
  let source = "fn f(a) = a.x == a.x\nfn g(flag: Bool) = flag && flag\nfn h(x: Int) = x - x\n";
  assert_eq!(count_code(&lint(source, "main.tg"), SUSPICIOUS_OP_CODE), 3);
}

#[test]
fn suspicious_op_allows_different_operands_and_literals() {
  let source = "fn f(a) = a.x == a.y\nfn g() = 1 - 1\nfn h(x: Int) = x - 1\n";
  assert_eq!(count_code(&lint(source, "main.tg"), SUSPICIOUS_OP_CODE), 0);
}

#[test]
fn suspicious_op_allow_with_reason_suppresses() {
  let source = "#[allow(sumu/suspicious-op, reason: 'fixture')]\n\
                fn f(a) = a.x == a.x\n";
  assert_eq!(count_code(&lint(source, "main.tg"), SUSPICIOUS_OP_CODE), 0);
}

#[test]
fn redundant_closure_flags_forwarding_closures() {
  let source = "fn f() {\n  let mapped = items.map(item => formatValue(item))\n  mapped\n}\n";
  assert_eq!(
    count_code(&lint(source, "main.tg"), REDUNDANT_CLOSURE_CODE),
    1
  );
}

#[test]
fn redundant_closure_allows_transforming_or_self_using_closures() {
  let transformed =
    "fn f() {\n  let mapped = items.map(item => formatValue(item.length))\n  mapped\n}\n";
  assert_eq!(
    count_code(&lint(transformed, "main.tg"), REDUNDANT_CLOSURE_CODE),
    0
  );
  let self_using = "fn f() = items.map(item => item.format())\n";
  assert_eq!(
    count_code(&lint(self_using, "main.tg"), REDUNDANT_CLOSURE_CODE),
    0
  );
}

#[test]
fn unused_must_use_flags_discarded_try_and_constructors() {
  let try_source = "fn f() {\n  loadValue().try\n  1\n}\n";
  assert_eq!(
    count_code(&lint(try_source, "main.tg"), UNUSED_MUST_USE_CODE),
    1,
    "{:?}",
    lint(try_source, "main.tg")
  );
  let ok_source = "fn f() {\n  Ok(1)\n  1\n}\n";
  assert_eq!(
    count_code(&lint(ok_source, "main.tg"), UNUSED_MUST_USE_CODE),
    1
  );
  let err_source = "fn f() {\n  Err('bad')\n  1\n}\n";
  assert_eq!(
    count_code(&lint(err_source, "main.tg"), UNUSED_MUST_USE_CODE),
    1
  );
  let some_source = "fn f() {\n  Some(1)\n  1\n}\n";
  assert_eq!(
    count_code(&lint(some_source, "main.tg"), UNUSED_MUST_USE_CODE),
    1
  );
}

#[test]
fn unused_must_use_allows_used_and_tail_results() {
  let assigned = "fn f() {\n  let result = loadValue().try\n  result\n}\n";
  assert_eq!(
    count_code(&lint(assigned, "main.tg"), UNUSED_MUST_USE_CODE),
    0
  );
  let tail_try = "fn f() = loadValue().try\n";
  assert_eq!(
    count_code(&lint(tail_try, "main.tg"), UNUSED_MUST_USE_CODE),
    0
  );
  let tail_block = "fn f() {\n  loadValue().try\n}\n";
  assert_eq!(
    count_code(&lint(tail_block, "main.tg"), UNUSED_MUST_USE_CODE),
    0
  );
  let returned = "fn f() {\n  return Ok(1)\n}\n";
  assert_eq!(
    count_code(&lint(returned, "main.tg"), UNUSED_MUST_USE_CODE),
    0
  );
  let matched = "fn f() {\n  match loadValue().try {\n    Ok(v) => v\n    Err(_) => 0\n  }\n}\n";
  assert_eq!(
    count_code(&lint(matched, "main.tg"), UNUSED_MUST_USE_CODE),
    0
  );
}

#[test]
fn unused_must_use_allow_with_reason_suppresses() {
  let source = "#[allow(sumu/unused-must-use, reason: 'side effect only')]\n\
                fn f() {\n  loadValue().try\n  1\n}\n";
  assert_eq!(
    count_code(&lint(source, "main.tg"), UNUSED_MUST_USE_CODE),
    0
  );
}

#[test]
fn placeholder_reason_is_reported_and_does_not_suppress() {
  for reason in ["TODO", "todo", "fixme", "...", "none", "n/a", " N/A "] {
    let source = format!("#[allow(sumu/naming, reason: '{reason}')]\nfn bad_name() = 1\n");
    let diags = lint(&source, "main.tg");
    assert_eq!(
      count_code(&diags, PLACEHOLDER_REASON_CODE),
      1,
      "reason {reason:?}: {diags:?}"
    );
    assert_eq!(
      count_code(&diags, NAMING_CODE),
      1,
      "reason {reason:?} must not suppress: {diags:?}"
    );
    assert_eq!(diags.len(), 2, "reason {reason:?}: {diags:?}");
  }
  let concrete = "#[allow(sumu/naming, reason: 'legacy JS API')]\nfn bad_name() = 1\n";
  assert_eq!(
    count_code(&lint(concrete, "main.tg"), PLACEHOLDER_REASON_CODE),
    0
  );
  assert_eq!(lint(concrete, "main.tg"), Vec::new());
}

#[test]
fn redundant_closure_allow_with_reason_suppresses() {
  let source = "#[allow(sumu/redundant-closure, reason: 'fixture')]\n\
                fn f() = items.map(item => formatValue(item))\n";
  assert_eq!(
    count_code(&lint(source, "main.tg"), REDUNDANT_CLOSURE_CODE),
    0
  );
}
