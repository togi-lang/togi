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

/// One ast-grep rule file's contents: `pattern` rewritten by `fix`.
fn ast_grep_rule(id: &str, pattern: &str, fix: &str) -> String {
  format!("id: {id}\nmessage: \"{id}\"\nrule:\n  pattern: {pattern}\nfix: {fix}\n")
}

fn run_with_stdin(args: &[&str], stdin: &str) -> std::process::Output {
  let mut child = sumu()
    .args(args)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .expect("spawn sumu");
  // Write from a side thread: under parallel test load the child may
  // not have started reading yet (or may exit early), and a synchronous
  // write on this thread races that into a BrokenPipe panic that hides
  // the child's real status and output, which the assertions check.
  let mut input = child.stdin.take().expect("stdin pipe");
  let payload = stdin.as_bytes().to_vec();
  let writer = std::thread::spawn(move || {
    let _ = input.write_all(&payload);
  });
  let output = child.wait_with_output().expect("run sumu");
  let _ = writer.join();
  output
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
fn fmt_stdin_parse_error_includes_line_and_column() {
  let source = "let a = 1\nlet b = 2\nlet c = ;\n";
  let output = run_with_stdin(&["fmt", "--stdin"], source);
  assert_eq!(output.status.code(), Some(1), "{output:?}");
  assert_eq!(output.stdout.len(), 0);
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  // The stray `;` is on line 3, column 9 (1-indexed).
  assert!(
    stderr.contains("stdin:3:9:"),
    "expected stdin:<line>:<col> location, got: {stderr}"
  );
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
  assert!(stdout.contains("Usage: sumu migrate"), "{stdout}");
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
    "fn formatValue(x: Int) -> Int = x\nfn f() = items.map(item => formatValue(item))\n",
  );
  let closure_arg = closure_file.to_string_lossy().into_owned();
  let applied = sumu()
    .args(["migrate", "remove-redundant-closure", &closure_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  assert_eq!(
    fs::read_to_string(&closure_file).expect("read back"),
    "fn formatValue(x: Int) -> Int = x\nfn f() = items.map(formatValue)\n"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_ast_grep_rule_check_then_apply() {
  let dir = temp_dir("astgrep");
  let rule_file = dir.join("rename_old.yaml");
  write(
    &rule_file,
    &ast_grep_rule("rename-old", "oldFn($ARG)", "newFn($ARG)"),
  );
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

  // A malformed or missing ast-grep rule is a usage error.
  let missing = sumu()
    .args(["migrate", "nope.yaml", &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(missing.status.code(), Some(2));
  let bad_rule = dir.join("bad.yaml");
  write(&bad_rule, "id: [unclosed\n");
  let bad = sumu()
    .args(["migrate", &bad_rule.to_string_lossy(), &file_arg])
    .output()
    .expect("run sumu migrate");
  assert_eq!(bad.status.code(), Some(2), "{bad:?}");
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_ast_grep_reorder_and_variadic() {
  let dir = temp_dir("astgrep-variadic");
  let file = dir.join("main.tg");
  write(&file, "fn f() = swap(one, two) + foo(1, x + 2)\n");
  // One rule file per invocation: swap the arguments, then forward
  // the rest of `foo(...)` to `bar(...)`.
  for (name, pattern, fix) in [
    ("swap.yaml", "swap($A, $B)", "swap($B, $A)"),
    ("forward.yaml", "foo($$$ARGS)", "bar($$$ARGS)"),
  ] {
    let rule_file = dir.join(name);
    write(&rule_file, &ast_grep_rule("rewrite", pattern, fix));
    let applied = sumu()
      .args([
        "migrate",
        &rule_file.to_string_lossy(),
        &file.to_string_lossy(),
      ])
      .output()
      .expect("run sumu migrate");
    assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  }
  assert_eq!(
    fs::read_to_string(&file).expect("read back"),
    "fn f() = swap(two, one) + bar(1, x + 2)\n"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
#[allow(
  clippy::type_complexity,
  reason = "table of (tag, rules, file, source, expected) cases"
)]
fn migrate_ast_grep_nested_same_name_matches_rewrite_bottom_up() {
  let dir = temp_dir("astgrep-nested-same-name");
  // Each case lists one (pattern, fix) ast-grep rule per file,
  // applied in order.
  let cases: &[(&str, &[(&str, &str)], &str, &str, &str)] = &[
    (
      "wrap",
      &[("wrap($X)", "box($X)")],
      "main.tg",
      "fn f() = wrap(wrap(42))\nfn g() = wrap(wrap(wrap(1)))\n",
      "fn f() = box(box(42))\nfn g() = box(box(box(1)))\n",
    ),
    (
      "swap",
      &[("swap($A, $B)", "swap($B, $A)")],
      "main.tg",
      "fn f() = swap(1, 2)\nfn g() = swap(swap(1, 2), 3)\n",
      "fn f() = swap(2, 1)\nfn g() = swap(3, swap(2, 1))\n",
    ),
    (
      "jsx",
      &[
        ("<OldBox>$X</OldBox>", "<NewBox>$X</NewBox>"),
        ("<OldBox />", "<NewBox />"),
      ],
      "main.tgx",
      "let el = <OldBox><OldBox /></OldBox>\n",
      "let el = <NewBox><NewBox /></NewBox>\n",
    ),
    (
      "jsx-paired",
      &[("<OldBox>$X</OldBox>", "<NewBox>$X</NewBox>")],
      "main.tgx",
      "let a = <OldBox><OldBox>hi</OldBox></OldBox>\n",
      "let a = <NewBox><NewBox>hi</NewBox></NewBox>\n",
    ),
  ];
  for (index, (tag, rules, file_name, source, expected)) in cases.iter().enumerate() {
    let case_dir = dir.join(tag);
    let file = case_dir.join(file_name);
    write(&file, source);
    for (rule_index, (pattern, fix)) in rules.iter().enumerate() {
      let rule_file = case_dir.join(format!("rule{rule_index}.yaml"));
      write(&rule_file, &ast_grep_rule("rewrite", pattern, fix));
      let applied = sumu()
        .args([
          "migrate",
          &rule_file.to_string_lossy(),
          &file.to_string_lossy(),
        ])
        .output()
        .expect("run sumu migrate");
      assert_eq!(applied.status.code(), Some(0), "case {index}: {applied:?}");
    }
    assert_eq!(
      fs::read_to_string(&file).expect("read back"),
      *expected,
      "case {index}"
    );
  }
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_ast_grep_nested_call_arguments_keep_paren_balance() {
  let dir = temp_dir("astgrep-nested");
  let rule_file = dir.join("swap.yaml");
  write(
    &rule_file,
    &ast_grep_rule("swap", "fetchData($URL, $OPTS)", "request($OPTS, $URL)"),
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
fn migrate_ast_grep_unwrap_capture_stays_within_assignment() {
  // The `$X` capture binds `foo` alone here — not `let v = foo` —
  // and the rewrite is applied: `let v = unwrap(foo)` parses.
  let dir = temp_dir("astgrep-unwrap-eq");
  let rule_file = dir.join("unwrap.yaml");
  write(
    &rule_file,
    &ast_grep_rule("unwrap", "$X.unwrap()", "unwrap($X)"),
  );
  let file = dir.join("main.tg");
  write(
    &file,
    "fn load(foo: Option<Int>) -> Int {\n  let v = foo.unwrap()\n  v\n}\n",
  );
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
    "fn load(foo: Option<Int>) -> Int {\n  let v = unwrap(foo)\n  v\n}\n"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migrate_refuses_a_rewrite_that_does_not_parse() {
  let dir = temp_dir("astgrep-refuse");
  let rule_file = dir.join("unwrap.yaml");
  // The replacement itself breaks the syntax (`unwrap(foo +)`):
  // the fix template parses as a pattern on its own, but its output
  // truly does not parse. The diagnostic-multiset gate in
  // `report_result` must refuse it.
  write(
    &rule_file,
    &ast_grep_rule("unwrap", "$X.unwrap()", "unwrap($X +)"),
  );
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

#[test]
#[cfg(unix)]
fn fmt_directory_symlink_cycle_terminates_and_skips_hidden_and_linked_dirs() {
  // `a/link` cycles back into `a/`; `extlink` points outside the
  // formatted dir. Neither may be descended (the old hand-rolled walk
  // followed `is_dir()` symlinks), and dot-entries stay skipped.
  let dir = temp_dir("fmt-symlink-cycle");
  let outside = dir.join("outside");
  write(&outside.join("victim.tg"), "let   victim = 1\n");
  let root = dir.join("root");
  let a_file = root.join("a.tg");
  let b_file = root.join("b.tg");
  write(&a_file, "let a = 1\n");
  write(&b_file, "let b = 1\n");
  write(&root.join(".secret.tg"), "let   secret = 1\n");
  write(&root.join(".hdir/inner.tg"), "let   hidden = 1\n");
  let a_dir = root.join("a-dir");
  write(&a_dir.join("main.tg"), "let main = 1\n");
  std::os::unix::fs::symlink("../a-dir", a_dir.join("link")).expect("cycle link");
  std::os::unix::fs::symlink("../a-dir", a_dir.join("link2")).expect("second cycle link");
  std::os::unix::fs::symlink("../outside", root.join("extlink")).expect("external link");

  // Real files are formatted; hidden and linked-out files are not
  // collected, so --check passes and the outside file is untouched.
  let clean = sumu()
    .args(["fmt", "--check", &root.to_string_lossy()])
    .output()
    .expect("run sumu fmt");
  assert_eq!(clean.status.code(), Some(0), "{clean:?}");
  assert_eq!(
    fs::read_to_string(outside.join("victim.tg")).expect("read back"),
    "let   victim = 1\n"
  );

  // Unformat the real files: --check names only the real paths, in
  // sorted order, never a path through a link or a hidden entry.
  write(&a_file, "let   a = 1\n");
  write(&b_file, "let   b = 1\n");
  write(&a_dir.join("main.tg"), "let   main = 1\n");
  let dirty = sumu()
    .args(["fmt", "--check", &root.to_string_lossy()])
    .output()
    .expect("run sumu fmt");
  assert_eq!(dirty.status.code(), Some(1), "{dirty:?}");
  let stderr = String::from_utf8_lossy(&dirty.stderr).into_owned();
  assert!(stderr.contains("a.tg is not formatted"), "{stderr}");
  assert!(stderr.contains("main.tg is not formatted"), "{stderr}");
  assert!(!stderr.contains("link/"), "{stderr}");
  assert!(!stderr.contains("extlink"), "{stderr}");
  assert!(!stderr.contains(".secret"), "{stderr}");
  assert!(!stderr.contains(".hdir"), "{stderr}");
  assert!(!stderr.contains("victim"), "{stderr}");
  let a_pos = stderr.find("a.tg").expect("a.tg in stderr");
  let b_pos = stderr.find("b.tg").expect("b.tg in stderr");
  assert!(a_pos < b_pos, "files must be sorted: {stderr}");
  let _ = fs::remove_dir_all(&dir);
}

#[test]
#[cfg(unix)]
fn fmt_directory_skips_symlinked_files_and_dirs() {
  let dir = temp_dir("fmt-filelink");
  let outside = dir.join("outside");
  let target = outside.join("target.tg");
  write(&target, "let   target = 1\n");
  write(&outside.join("inner.tg"), "let   inner = 1\n");
  let root = dir.join("root");
  write(&root.join("ok.tg"), "let ok = 1\n");
  // Neither a symlinked `.tg` file nor a symlinked dir named `*.tg` is
  // collected: both would write outside the given root.
  std::os::unix::fs::symlink("../outside/target.tg", root.join("alias.tg")).expect("file link");
  std::os::unix::fs::symlink("../outside", root.join("fake.tg")).expect("dir link");

  let applied = sumu()
    .args(["fmt", &root.to_string_lossy()])
    .output()
    .expect("run sumu fmt");
  assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  assert_eq!(
    fs::read_to_string(&target).expect("read back"),
    "let   target = 1\n"
  );
  assert_eq!(
    fs::read_to_string(outside.join("inner.tg")).expect("read back"),
    "let   inner = 1\n"
  );
  // Naming the link on the command line is asking for its target.
  let applied = sumu()
    .args(["fmt", &root.join("alias.tg").to_string_lossy()])
    .output()
    .expect("run sumu fmt");
  assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  assert_eq!(
    fs::read_to_string(&target).expect("read back"),
    "let target = 1\n"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
#[cfg(unix)]
fn fmt_explicit_hidden_and_symlinked_roots_are_walked() {
  let dir = temp_dir("fmt-hidden-root");
  let hidden_root = dir.join(".hiddenroot");
  let hidden_file = hidden_root.join("inner.tg");
  write(&hidden_file, "let   hidden = 1\n");
  let checked = sumu()
    .args(["fmt", "--check", &hidden_root.to_string_lossy()])
    .output()
    .expect("run sumu fmt");
  assert_eq!(checked.status.code(), Some(1), "{checked:?}");
  assert!(
    String::from_utf8_lossy(&checked.stderr).contains("inner.tg is not formatted"),
    "{checked:?}"
  );

  let real_root = dir.join("real");
  write(&real_root.join("inner.tg"), "let   real = 1\n");
  let link_root = dir.join("linkroot");
  std::os::unix::fs::symlink("real", &link_root).expect("root link");
  let checked = sumu()
    .args(["fmt", "--check", &link_root.to_string_lossy()])
    .output()
    .expect("run sumu fmt");
  assert_eq!(checked.status.code(), Some(1), "{checked:?}");
  assert!(
    String::from_utf8_lossy(&checked.stderr).contains("inner.tg is not formatted"),
    "{checked:?}"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
#[cfg(unix)]
fn migrate_directory_symlink_cycle_terminates() {
  let dir = temp_dir("migrate-symlink-cycle");
  let file = dir.join("a/main.tg");
  write(&file, "fn f() -> String = \"hi\"\n");
  std::os::unix::fs::symlink("../a", dir.join("a/link")).expect("cycle link");
  let applied = sumu()
    .args(["migrate", "double-quotes-to-single", &dir.to_string_lossy()])
    .output()
    .expect("run sumu migrate");
  assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  assert_eq!(
    fs::read_to_string(&file).expect("read back"),
    "fn f() -> String = 'hi'\n"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn directory_targets_skip_node_modules_unless_named() {
  let dir = temp_dir("node-modules");
  let own = dir.join("src/a.tg");
  let dep = dir.join("node_modules/dep/src/d.tg");
  let text = "fn   f() -> String = \"hi\"\n";
  write(&own, text);
  write(&dep, text);
  let run = |args: &[&str], target: &Path| {
    sumu()
      .args(args)
      .arg(target)
      .output()
      .expect("run sumu")
      .status
      .code()
  };
  let migrate = ["migrate", "double-quotes-to-single"];
  assert_eq!(run(&migrate, &dir), Some(0));
  assert_eq!(run(&["fmt"], &dir), Some(0));
  assert_eq!(
    fs::read_to_string(&own).expect("read back"),
    "fn f() -> String = 'hi'\n"
  );
  assert_eq!(fs::read_to_string(&dep).expect("read back"), text);
  let linted = sumu()
    .args(["lint", "--json"])
    .arg(&dir)
    .output()
    .expect("run sumu lint");
  assert!(
    !String::from_utf8_lossy(&linted.stdout).contains("node_modules"),
    "{linted:?}"
  );

  assert_eq!(run(&migrate, &dir.join("node_modules")), Some(0));
  assert_eq!(
    fs::read_to_string(&dep).expect("read back"),
    "fn   f() -> String = 'hi'\n"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
#[cfg(unix)]
fn migrate_does_not_write_through_a_link_out_of_the_root() {
  let dir = temp_dir("migrate-filelink");
  let text = "fn f() -> String = \"hi\"\n";
  let target = dir.join("outside/notes.txt");
  write(&target, text);
  write(&dir.join("root/ok.tg"), text);
  std::os::unix::fs::symlink("../outside/notes.txt", dir.join("root/n.tg")).expect("file link");
  let applied = sumu()
    .args(["migrate", "double-quotes-to-single"])
    .arg(dir.join("root"))
    .output()
    .expect("run sumu migrate");
  assert_eq!(applied.status.code(), Some(0), "{applied:?}");
  assert_eq!(fs::read_to_string(&target).expect("read back"), text);
  let _ = fs::remove_dir_all(&dir);
}

/// Two self links make a walk that follows them take 2^40 steps, so a
/// regression here hangs until the runner's timeout.
#[test]
#[cfg(unix)]
fn lint_and_bare_migrate_terminate_on_link_cycles() {
  let dir = temp_dir("context-cycle");
  write(&dir.join("src/a.tg"), "let a = 1\n");
  for name in ["l1", "l2"] {
    std::os::unix::fs::symlink(".", dir.join("src").join(name)).expect("cycle link");
  }
  for command in ["lint", "migrate"] {
    let done = sumu().arg(command).arg(&dir).output().expect("run sumu");
    assert_eq!(done.status.code(), Some(0), "{command}: {done:?}");
  }
  let _ = fs::remove_dir_all(&dir);
}
