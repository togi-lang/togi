//! Integration tests for `sumu fmt --stdin` and `sumu migrate`
//! against the built binary.

use std::{
  fs,
  io::Write as _,
  path::{Path, PathBuf},
  process::{Command, Stdio},
};

fn sumu() -> Command {
  Command::new(env!("CARGO_BIN_EXE_sumu"))
}

fn temp_dir(tag: &str) -> PathBuf {
  let dir = std::env::temp_dir().join(format!(
    "sumu-fmt-migrate-cli-test-{tag}-{}",
    std::process::id()
  ));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).expect("create temp dir");
  dir
}

fn write(path: &Path, text: &str) {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent).expect("create parent");
  }
  fs::write(path, text).expect("write fixture");
}

fn run_with_stdin(args: &[&str], stdin: &str) -> std::process::Output {
  let mut child = sumu()
    .args(args)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .expect("spawn sumu");
  child
    .stdin
    .as_mut()
    .expect("stdin pipe")
    .write_all(stdin.as_bytes())
    .expect("write stdin");
  child.wait_with_output().expect("run sumu")
}

#[test]
fn fmt_stdin_formats_to_stdout() {
  let output = run_with_stdin(&["fmt", "--stdin"], "fn   double( x:Int )->Int=x*2\n");
  assert_eq!(output.status.code(), Some(0), "{output:?}");
  assert_eq!(
    String::from_utf8_lossy(&output.stdout),
    "fn double(x: Int) -> Int = x * 2\n"
  );

  // --ext tgx is accepted.
  let output = run_with_stdin(&["fmt", "--stdin", "--ext", "tgx"], "let   xs=[1,2]\n");
  assert_eq!(output.status.code(), Some(0), "{output:?}");
  assert_eq!(String::from_utf8_lossy(&output.stdout), "let xs = [1, 2]\n");

  // Unknown extension is a usage error.
  let output = run_with_stdin(&["fmt", "--stdin", "--ext", "txt"], "let xs = [1]\n");
  assert_eq!(output.status.code(), Some(2));
}

#[test]
fn fmt_stdin_check_and_parse_errors() {
  let unformatted = run_with_stdin(&["fmt", "--stdin", "--check"], "let   xs=[1,2]\n");
  assert_eq!(unformatted.status.code(), Some(1));
  assert_eq!(unformatted.stdout.len(), 0);

  let formatted = run_with_stdin(&["fmt", "--stdin", "--check"], "let xs = [1, 2]\n");
  assert_eq!(formatted.status.code(), Some(0), "{formatted:?}");

  let broken = run_with_stdin(&["fmt", "--stdin"], "fn broken( {\n");
  assert_eq!(broken.status.code(), Some(1));
  assert!(!String::from_utf8_lossy(&broken.stderr).is_empty());
  assert_eq!(broken.stdout.len(), 0);
}

#[test]
fn migrate_list_and_help() {
  let listed = sumu()
    .args(["migrate", "--list"])
    .output()
    .expect("run sumu migrate");
  assert_eq!(listed.status.code(), Some(0), "{listed:?}");
  let stdout = String::from_utf8_lossy(&listed.stdout).into_owned();
  assert!(stdout.contains("double-quotes-to-single"), "{stdout}");
  assert!(stdout.contains("rename-ident"), "{stdout}");
  assert!(stdout.contains("remove-redundant-closure"), "{stdout}");

  let help = sumu()
    .args(["migrate", "--help"])
    .output()
    .expect("run sumu migrate");
  assert_eq!(help.status.code(), Some(0), "{help:?}");
  let stdout = String::from_utf8_lossy(&help.stdout).into_owned();
  assert!(stdout.contains("usage: sumu migrate"), "{stdout}");
  assert!(stdout.contains("double-quotes-to-single"), "{stdout}");

  let unknown = sumu()
    .args(["migrate", "nope", "x.tg"])
    .output()
    .expect("run sumu migrate");
  assert_eq!(unknown.status.code(), Some(2));
}

#[test]
fn migrate_double_quotes_check_then_apply() {
  let dir = temp_dir("quotes");
  let file = dir.join("main.tg");
  write(&file, "fn f() -> String = \"hi\"\n");
  let file_arg = file.to_string_lossy().into_owned();

  let checked = sumu()
    .args(["migrate", "double-quotes-to-single", "--check", &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(checked.status.code(), Some(1), "{checked:?}");
  assert_eq!(
    fs::read_to_string(&file).expect("read back"),
    "fn f() -> String = \"hi\"\n"
  );

  let applied = sumu()
    .args(["migrate", "double-quotes-to-single", &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  assert_eq!(
    fs::read_to_string(&file).expect("read back"),
    "fn f() -> String = 'hi'\n"
  );

  // Now --check passes.
  let clean = sumu()
    .args(["migrate", "double-quotes-to-single", "--check", &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(clean.status.code(), Some(0), "{clean:?}");
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_rename_and_redundant_closure() {
  let dir = temp_dir("rename");
  let file = dir.join("main.tg");
  write(&file, "fn oldName() = 1\nfn useIt() = oldName()\n");
  let file_arg = file.to_string_lossy().into_owned();

  // rename without --from/--to is a usage error.
  let missing = sumu()
    .args(["migrate", "rename", &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(missing.status.code(), Some(2));

  let renamed = sumu()
    .args([
      "migrate", "rename", "--from", "oldName", "--to", "newName", &file_arg,
    ])
    .output()
    .expect("run sumu migrate");
  assert_eq!(renamed.status.code(), Some(0), "{renamed:?}");
  assert_eq!(
    fs::read_to_string(&file).expect("read back"),
    "fn newName() = 1\nfn useIt() = newName()\n"
  );

  let closure_file = dir.join("closure.tg");
  write(
    &closure_file,
    "fn f() = items.map(item => formatValue(item))\n",
  );
  let closure_arg = closure_file.to_string_lossy().into_owned();
  let applied = sumu()
    .args(["migrate", "remove-redundant-closure", &closure_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  assert_eq!(
    fs::read_to_string(&closure_file).expect("read back"),
    "fn f() = items.map(formatValue)\n"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_grit_rule_check_then_apply() {
  let dir = temp_dir("grit");
  let rule_file = dir.join("rename_old.grit");
  write(&rule_file, "`oldFn($arg)` => `newFn($arg)`\n");
  let rule_arg = rule_file.to_string_lossy().into_owned();
  let file = dir.join("main.tg");
  write(
    &file,
    "fn f() = oldFn(a + b)\nlet s = 'oldFn(x)'\nfn g() = oldFn(1)\n",
  );
  let file_arg = file.to_string_lossy().into_owned();

  // --check reports drift without modifying the file.
  let checked = sumu()
    .args(["migrate", &rule_arg, "--check", &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(checked.status.code(), Some(1), "{checked:?}");
  assert_eq!(
    fs::read_to_string(&file).expect("read back"),
    "fn f() = oldFn(a + b)\nlet s = 'oldFn(x)'\nfn g() = oldFn(1)\n"
  );

  let applied = sumu()
    .args(["migrate", &rule_arg, &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  assert_eq!(
    fs::read_to_string(&file).expect("read back"),
    "fn f() = newFn(a + b)\nlet s = 'oldFn(x)'\nfn g() = newFn(1)\n"
  );

  let clean = sumu()
    .args(["migrate", &rule_arg, "--check", &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(clean.status.code(), Some(0), "{clean:?}");

  // A malformed or missing .grit rule is a usage error.
  let missing = sumu()
    .args(["migrate", "nope.grit", &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(missing.status.code(), Some(2));
  let bad_rule = dir.join("bad.grit");
  write(&bad_rule, "`oldFn($a)` oops\n");
  let bad = sumu()
    .args(["migrate", &bad_rule.to_string_lossy(), &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(bad.status.code(), Some(2), "{bad:?}");
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_grit_reorder_and_variadic() {
  let dir = temp_dir("grit-variadic");
  let rule_file = dir.join("rules.grit");
  write(
    &rule_file,
    "// swap arguments, forward the rest\n\
     `swap($a, $b)` => `swap($b, $a)`\n\
     `foo($...args)` => `bar($...args)`\n",
  );
  let file = dir.join("main.tg");
  write(&file, "fn f() = swap(one, two) + foo(1, x + 2)\n");
  let applied = sumu()
    .args([
      "migrate",
      &rule_file.to_string_lossy(),
      &file.to_string_lossy(),
    ])
    .output()
    .expect("run sumu migrate");
  assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  assert_eq!(
    fs::read_to_string(&file).expect("read back"),
    "fn f() = swap(two, one) + bar(1, x + 2)\n"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_grit_nested_same_name_matches_rewrite_bottom_up() {
  let dir = temp_dir("grit-nested-same-name");
  let cases: &[(&str, &str, &str, &str, &str)] = &[
    (
      "wrap",
      "`wrap($x)` => `box($x)`\n",
      "main.tg",
      "fn f() = wrap(wrap(42))\nfn g() = wrap(wrap(wrap(1)))\n",
      "fn f() = box(box(42))\nfn g() = box(box(box(1)))\n",
    ),
    (
      "swap",
      "`swap($a, $b)` => `swap($b, $a)`\n",
      "main.tg",
      "fn f() = swap(1, 2)\nfn g() = swap(swap(1, 2), 3)\n",
      "fn f() = swap(2, 1)\nfn g() = swap(3, swap(2, 1))\n",
    ),
    (
      "jsx",
      "`<OldBox>$x</OldBox>` => `<NewBox>$x</NewBox>`\n\
       or { `<OldBox />` => `<NewBox />` }\n",
      "main.tgx",
      "let el = <OldBox><OldBox /></OldBox>\n",
      "let el = <NewBox><NewBox /></NewBox>\n",
    ),
    (
      "jsx-paired",
      "`<OldBox>$x</OldBox>` => `<NewBox>$x</NewBox>`\n",
      "main.tgx",
      "let a = <OldBox><OldBox>hi</OldBox></OldBox>\n",
      "let a = <NewBox><NewBox>hi</NewBox></NewBox>\n",
    ),
  ];
  for (index, (tag, rule, file_name, source, expected)) in cases.iter().enumerate() {
    let case_dir = dir.join(tag);
    let rule_file = case_dir.join("rule.grit");
    write(&rule_file, rule);
    let file = case_dir.join(file_name);
    write(&file, source);
    let applied = sumu()
      .args([
        "migrate",
        &rule_file.to_string_lossy(),
        &file.to_string_lossy(),
      ])
      .output()
      .expect("run sumu migrate");
    assert_eq!(applied.status.code(), Some(0), "case {index}: {applied:?}");
    assert_eq!(
      fs::read_to_string(&file).expect("read back"),
      *expected,
      "case {index}"
    );
  }
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_grit_nested_call_arguments_keep_paren_balance() {
  let dir = temp_dir("grit-nested");
  let rule_file = dir.join("swap.grit");
  write(
    &rule_file,
    "`fetchData($url, $opts)` => `request($opts, $url)`\n",
  );
  let cases = [
    (
      "fn f() = fetchData(buildUrl(1, 2), makeOpts('a', 'b'))\n",
      "fn f() = request(makeOpts('a', 'b'), buildUrl(1, 2))\n",
    ),
    (
      "fn f() = fetchData(arr[f(1, 2)], { a: 1, b: 2 })\n",
      "fn f() = request({ a: 1, b: 2 }, arr[f(1, 2)])\n",
    ),
  ];
  for (index, (source, expected)) in cases.iter().enumerate() {
    let file = dir.join(format!("main{index}.tg"));
    write(&file, source);
    let applied = sumu()
      .args([
        "migrate",
        &rule_file.to_string_lossy(),
        &file.to_string_lossy(),
      ])
      .output()
      .expect("run sumu migrate");
    assert_eq!(applied.status.code(), Some(0), "{applied:?}");
    assert_eq!(
      fs::read_to_string(&file).expect("read back"),
      *expected,
      "case {index}"
    );
  }
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_refuses_a_rewrite_that_does_not_parse() {
  let dir = temp_dir("grit-refuse");
  let rule_file = dir.join("unwrap.grit");
  // `$x` captures across the statement start: `let v = foo`.
  write(&rule_file, "`$x.unwrap()` => `unwrap($x)`\n");
  let file = dir.join("main.tg");
  let source = "fn load(foo: Option<Int>) -> Int {\n  let v = foo.unwrap()\n  v\n}\n";
  write(&file, source);
  let rule_arg = rule_file.to_string_lossy().into_owned();
  let file_arg = file.to_string_lossy().into_owned();

  for args in [vec!["migrate", rule_arg.as_str(), file_arg.as_str()], vec![
    "migrate",
    "--check",
    rule_arg.as_str(),
    file_arg.as_str(),
  ]] {
    let output = sumu().args(&args).output().expect("run sumu migrate");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
      stderr.contains("would produce code that does not parse"),
      "{stderr}"
    );
    assert_eq!(fs::read_to_string(&file).expect("read back"), source);
  }
  let _ = fs::remove_dir_all(&dir);
}
