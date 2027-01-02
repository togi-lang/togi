//! ADR-0016 `ctl` driver correctness (ticket 05): `return`, `?`,
//! `break` and `continue` in a handled expression or a `ctl`
//! clause act on the enclosing function or loop, via a branded
//! completion every driver layer passes on; nested handles keep
//! their continuations; a clause performing an outer `ctl`
//! effect delegates to the enclosing generator; tail `resume`
//! is loop-driven. Every case compiles, emits, and runs under
//! node with the exact expected output (derived from ADR-0016's
//! deep-handler, one-shot-resume semantics, as Koka does).
//! The ticket programs (`gf_*`, `g_c4`, `h_c1`) were rebuilt
//! from their audit descriptions; their original sources are
//! gone.

mod common;

use std::{env, fs, path::PathBuf, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn node_path() -> PathBuf {
  if let Some(paths) = env::var_os("PATH") {
    for dir in env::split_paths(&paths) {
      let candidate = dir.join("node");
      if candidate.is_file() {
        return candidate;
      }
    }
  }
  panic!(
    "node is not on PATH: this harness runs emitted JavaScript with node; \
     install Node.js or run the tests through the nix dev shell (`nix develop`)"
  );
}

fn rendered(diagnostics: &[togi_db::Diagnostic], name: &str, source: &str) -> String {
  diagnostics
    .iter()
    .map(|diagnostic| diagnostic.render(name, source))
    .collect()
}

/// Compiles `source` (as `main.tg`), asserts a clean compile,
/// runs the emitted JavaScript under node as an ES module, and
/// returns `(emitted code, stdout)`.
fn compile_and_run(case: &str, source: &str) -> (String, String) {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "{case} must compile cleanly, got:\n{}",
    rendered(&diagnostics, "main.tg", source)
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted
    .code
    .unwrap_or_else(|| panic!("{case} must emit code"));
  let source_map = emitted.source_map.expect("emission includes a source map");

  let dir = env::temp_dir().join(format!("togi-ctl-driver-{}-{case}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  let js_path = dir.join("main.js");
  fs::write(&js_path, &code).unwrap();
  fs::write(dir.join("main.js.map"), &source_map).unwrap();
  let output = Command::new(node_path()).arg(&js_path).output().unwrap();
  assert!(
    output.status.success(),
    "{case}: node must run the emitted JavaScript, stderr:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  (
    code,
    String::from_utf8(output.stdout).expect("node stdout is UTF-8"),
  )
}

fn check(case: &str, source: &str, expected: &str) {
  let (_code, stdout) = compile_and_run(case, source);
  assert_eq!(stdout, expected, "{case}");
}

#[test]
fn ctl_c01_nested_same() {
  check(
    "c01_nested_same",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + ask()
fn comp2() -> Int with Ask = ask() * 10
fn f() -> Int {
  handle comp() {
    ask() => {
      let inner = handle comp2() { ask() => resume(1) }
      resume(inner)
    }
  }
}
console.log(f())
",
    r"20
",
  );
}

#[test]
fn ctl_c02_nested_three_same() {
  check(
    "c02_nested_three_same",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + 1
fn f() -> Int {
  handle comp() {
    ask() => {
      let a = handle comp() { ask() => resume(1) }
      let b = handle comp() { ask() => resume(2) }
      resume(a + b)
    }
  }
}
console.log(f())
",
    r"6
",
  );
}

#[test]
fn ctl_c03_nested_diff() {
  check(
    "c03_nested_diff",
    r"effect Ask { ctl ask() -> Int }
effect Other { ctl other() -> Int }

fn comp() -> Int with Ask + Other = ask() * 10 + other()
fn layer() -> Int with Other {
  handle comp() { ask() => resume(10) }
}
console.log(handle layer() { other() => resume(5) })
",
    r"105
",
  );
}

#[test]
fn ctl_c04_handle_in_clause() {
  check(
    "c04_handle_in_clause",
    r"effect Ask { ctl ask() -> Int }

fn comp(n: Int) -> Int with Ask = ask() + n
fn f() -> Int {
  handle comp(100) {
    ask() => {
      let inner = handle comp(1) { ask() => resume(10) }
      resume(inner * 2)
    }
  }
}
console.log(f())
",
    r"122
",
  );
}

#[test]
fn ctl_c05_resume_nontail() {
  check(
    "c05_resume_nontail",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + 1
console.log(handle comp() { ask() => resume(10) * 2 + 1000 })
",
    r"1022
",
  );
}

#[test]
fn ctl_c06_resume_nontail_return_in_handled() {
  check(
    "c06_resume_nontail_return_in_handled",
    r"effect Ask { ctl ask() -> Int }

fn f(b: Bool) -> Int {
  handle unsafe {
    let n = ask()
    if b { return 77 }
    n
  } {
    ask() => {
      let r = resume(10)
      r + 1000
    }
  }
}
console.log(f(true))
console.log(f(false))
",
    r"77
1010
",
  );
}

#[test]
fn ctl_c07_abort_return_clause() {
  check(
    "c07_abort_return_clause",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + 1
console.log(handle comp() {
  ask() => 5
  return(x) => x + 1000
})
",
    r"5
",
  );
}

#[test]
fn ctl_c08_return_skips_return_clause() {
  check(
    "c08_return_skips_return_clause",
    r"effect Ask { ctl ask() -> Int }

fn useAsk(x: Int) -> Int with Ask = ask() + x
fn f(b: Bool) -> Int {
  let n = handle useAsk(if b { return 99 } else { 1 }) {
    ask() => resume(10)
    return(x) => x + 1000
  }
  n
}
console.log(f(true))
console.log(f(false))
",
    r"99
1011
",
  );
}

#[test]
fn ctl_c09_question_in_handled_for() {
  check(
    "c09_question_in_handled_for",
    r"effect Ask { ctl ask() -> Int }

fn p(s: String) -> Result<Int, String> = if s == 'ok' { Ok(3) } else { Err('bad') }
fn f(s: String) -> Result<Int, String> {
  let mut total = 0
  for _ in 0..2 {
    total += handle unsafe { ask() + p(s)? } { ask() => resume(10) }
  }
  Ok(total)
}
console.log(JSON.stringify(f('no')))
console.log(JSON.stringify(f('ok')))
",
    r#"{"ok":false,"error":"bad"}
{"ok":true,"value":26}
"#,
  );
}

#[test]
fn ctl_c10_question_in_clause_while() {
  check(
    "c10_question_in_clause_while",
    r"effect Ask { ctl ask() -> Int }

fn p(s: String) -> Result<Int, String> = if s == 'ok' { Ok(10) } else { Err('bad') }
fn comp() -> Int with Ask = ask()
fn f(s: String) -> Result<Int, String> {
  let mut i = 0
  while i < 3 {
    i += 1
    let n = handle comp() { ask() => resume(p(s)?) }
    if i == 2 { return Ok(n + 1000) }
  }
  Ok(0)
}
console.log(JSON.stringify(f('no')))
console.log(JSON.stringify(f('ok')))
",
    r#"{"ok":false,"error":"bad"}
{"ok":true,"value":1010}
"#,
  );
}

#[test]
fn ctl_c11_break_from_handled_for() {
  check(
    "c11_break_from_handled_for",
    r"effect Ask { ctl ask() -> Int }

fn comp(b: Bool) -> Int with Ask = ask()
fn f(b: Bool) -> Int {
  let mut s = 0
  for _ in 0..5 {
    let n = handle unsafe {
      let m = comp(b)
      if b { break }
      m + 1
    } { ask() => resume(10) }
    s += n
  }
  s
}
console.log(f(true))
console.log(f(false))
",
    r"0
55
",
  );
}

#[test]
fn ctl_c12_continue_from_handled() {
  check(
    "c12_continue_from_handled",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask()
fn f() -> Int {
  let mut s = 0
  for i in 0..5 {
    let n = handle unsafe {
      let m = comp()
      if i == 2 { continue }
      if i == 3 { continue }
      m
    } { ask() => resume(10) }
    s += n
  }
  s
}
console.log(f())
",
    r"30
",
  );
}

#[test]
fn ctl_c13_break_loop_inside_handled() {
  check(
    "c13_break_loop_inside_handled",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask {
  let mut s = 0
  for i in 0..10 {
    if i == 3 { break }
    s += ask()
  }
  s
}
console.log(handle comp() { ask() => resume(2) })
",
    r"6
",
  );
}

#[test]
fn ctl_c14_continue_loop_inside_handled() {
  check(
    "c14_continue_loop_inside_handled",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask {
  let mut s = 0
  for i in 0..5 {
    if i == 2 { continue }
    s += ask()
  }
  s
}
console.log(handle comp() { ask() => resume(3) })
",
    r"12
",
  );
}

#[test]
fn ctl_c15_break_from_clause() {
  check(
    "c15_break_from_clause",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + 1
fn f(stop: Bool) -> Int {
  let mut s = 0
  for i in 0..5 {
    let n = handle comp() {
      ask() => {
        if stop && i == 1 { break }
        resume(10)
      }
    }
    s += n
  }
  s
}
console.log(f(true))
console.log(f(false))
",
    r"11
55
",
  );
}

#[test]
fn ctl_c16_continue_from_clause_while() {
  check(
    "c16_continue_from_clause_while",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + 1
fn f() -> Int {
  let mut s = 0
  let mut i = 0
  while i < 4 {
    i += 1
    let n = handle comp() {
      ask() => {
        if i == 2 { continue }
        resume(10)
      }
    }
    s += n
  }
  s
}
console.log(f())
",
    r"33
",
  );
}

#[test]
fn ctl_c17_return_from_clause_match() {
  check(
    "c17_return_from_clause_match",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + 1
fn f(x: Int) -> Int {
  let n = handle comp() {
    ask() => match x {
      1 => { return 55 }
      _ => resume(10)
    }
  }
  n + 1000
}
console.log(f(1))
console.log(f(2))
",
    r"55
1011
",
  );
}

#[test]
fn ctl_c18_break_from_handled_match() {
  check(
    "c18_break_from_handled_match",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask()
fn f(x: Int) -> Int {
  let mut s = 0
  for i in 0..5 {
    let n = handle unsafe {
      let m = comp()
      match x {
        9 => { break }
        _ => m
      }
    } { ask() => resume(10) }
    s += n + i
  }
  s
}
console.log(f(9))
console.log(f(0))
",
    r"0
60
",
  );
}

#[test]
fn ctl_c19_try_around_handle_return() {
  check(
    "c19_try_around_handle_return",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask()
fn f(b: Bool) -> Int {
  let r: Result<Int, Unknown> = handle unsafe {
    let m = comp()
    if b { return 55 }
    m
  } { ask() => resume(10) }.try
  match r {
    Ok(n) => n + 1000
    Err(e) => -1
  }
}
console.log(f(true))
console.log(f(false))
",
    r"55
1010
",
  );
}

#[test]
fn ctl_c20_try_inside_handled_return() {
  check(
    "c20_try_inside_handled_return",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask()
fn f(b: Bool) -> Int {
  handle unsafe {
    let r: Result<Int, Unknown> = comp().try
    if b { return 66 }
    match r {
      Ok(n) => n
      Err(e) => -1
    }
  } { ask() => resume(10) }
}
console.log(f(true))
console.log(f(false))
",
    r"66
10
",
  );
}

#[test]
fn ctl_c21_try_around_resume_return() {
  check(
    "c21_try_around_resume_return",
    r"effect Ask { ctl ask() -> Int }

fn f(b: Bool) -> Int {
  handle unsafe {
    let n = ask()
    if b { return 88 }
    n
  } {
    ask() => {
      let r: Result<Int, Unknown> = resume(10).try
      match r {
        Ok(n) => n + 1000
        Err(e) => -5
      }
    }
  }
}
console.log(f(true))
console.log(f(false))
",
    r"88
1010
",
  );
}

#[test]
fn ctl_c22_try_user_throw_in_clause() {
  check(
    "c22_try_user_throw_in_clause",
    r#"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + 1
fn boom() -> Int = eval('throw "kaboom"')
fn f() -> Int {
  let r: Result<Int, Unknown> = handle comp() {
    ask() => {
      let t: Result<Int, Unknown> = boom().try
      match t {
        Ok(n) => resume(n)
        Err(e) => resume(20)
      }
    }
  }.try
  match r {
    Ok(n) => n
    Err(e) => -9
  }
}
console.log(f())
"#,
    r"21
",
  );
}

#[test]
fn ctl_c23_async_return_in_handled() {
  check(
    "c23_async_return_in_handled",
    r"effect Ask { ctl ask() -> Int }

fn delayed(v: Int) = new Promise(resolve => { setTimeout(() => resolve(v), 1) })
fn comp(b: Bool) -> Int with Ask + Async + Js {
  let x = delayed(10).await
  if b { return 44 }
  ask() + x
}
fn f(b: Bool) -> Int with Async + Js {
  handle comp(b).await {
    ask() => resume(1)
    return(x) => x + 1000
  }
}
console.log(f(true).await)
console.log(f(false).await)
",
    r"1044
1011
",
  );
}

#[test]
fn ctl_c24_async_question_in_clause() {
  check(
    "c24_async_question_in_clause",
    r"effect Ask { ctl ask() -> Int }

fn delayed(v: Int) = new Promise(resolve => { setTimeout(() => resolve(v), 1) })
fn p(s: String) -> Result<Int, String> = if s == 'ok' { Ok(10) } else { Err('bad') }
fn comp() -> Int with Ask + Async + Js {
  let x = delayed(1).await
  ask() + x
}
fn f(s: String) -> Result<Int, String> with Async + Js {
  let n = handle comp().await {
    ask() => {
      let extra = delayed(5).await
      resume(p(s)? + extra)
    }
  }
  Ok(n + 1000)
}
console.log(JSON.stringify(f('no').await))
console.log(JSON.stringify(f('ok').await))
",
    r#"{"ok":false,"error":"bad"}
{"ok":true,"value":1016}
"#,
  );
}

#[test]
fn ctl_c25_async_nested_handles() {
  check(
    "c25_async_nested_handles",
    r"effect Ask { ctl ask() -> Int }
effect Other { ctl other() -> Int }

fn delayed(v: Int) = new Promise(resolve => { setTimeout(() => resolve(v), 1) })
fn comp() -> Int with Ask + Other + Async + Js {
  let x = delayed(10).await
  ask() * 100 + other() + x
}
fn layer() -> Int with Async + Other + Js {
  handle comp().await { ask() => resume(10) }
}
console.log(handle layer().await { other() => resume(0) })
",
    r"1010
",
  );
}

#[test]
fn ctl_c26_stored_closure() {
  check(
    "c26_stored_closure",
    r"effect Ask { ctl ask() -> Int }

fn applyAll(fs: Array<fn() -> Int with Ask>) -> Int with Ask {
  let mut s = 0
  for f in fs { s += f() }
  s
}
fn f() -> Int {
  let g = () => ask() * 2
  let arr = [g]
  handle applyAll(arr) { ask() => resume(10) }
}
console.log(f())
",
    r"20
",
  );
}

#[test]
fn ctl_c27_closure_returned_then_handled() {
  check(
    "c27_closure_returned_then_handled",
    r"effect Ask { ctl ask() -> Int }

fn make() -> fn() -> Int with Ask = () => ask() + 5
fn f() -> Int {
  let g = make()
  handle g() { ask() => resume(10) }
}
console.log(f())
",
    r"15
",
  );
}

#[test]
fn ctl_c28_recursion_ops() {
  check(
    "c28_recursion_ops",
    r"effect Ask { ctl ask() -> Int }

fn down(n: Int) -> Int with Ask {
  if n == 0 { 0 } else { ask() + down(n - 1) }
}
console.log(handle down(3000) { ask() => resume(1) })
",
    r"3000
",
  );
}

#[test]
fn ctl_c29_two_handles_100k() {
  check(
    "c29_two_handles_100k",
    r"effect Ask { ctl ask() -> Int }
effect Other { ctl other() -> Int }

fn comp(n: Int) -> Int with Ask + Other {
  let mut s = 0
  for _ in 0..n { s += ask() + other() }
  s
}
fn layer(n: Int) -> Int with Other {
  handle comp(n) { ask() => resume(1) }
}
console.log(handle layer(50000) { other() => resume(2) })
",
    r"150000
",
  );
}

#[test]
fn ctl_c30_outer_op_nontail() {
  check(
    "c30_outer_op_nontail",
    r"effect Ask { ctl ask() -> Int }
effect Other { ctl other() -> Int }

fn comp() -> Int with Ask = ask() + 1
fn f() -> Int with Other {
  handle comp() { ask() => resume(other() + 1) }
}
console.log(handle f() { other() => resume(41) })
",
    r"43
",
  );
}

#[test]
fn ctl_c31_outer_op_return_in_clause() {
  check(
    "c31_outer_op_return_in_clause",
    r"effect Ask { ctl ask() -> Int }
effect Other { ctl other() -> Int }

fn comp() -> Int with Ask = ask() + 1
fn f(go: Bool) -> Int with Other {
  handle comp() {
    ask() => {
      if go { return 123 }
      resume(other())
    }
  }
}
console.log(handle f(true) { other() => resume(41) })
console.log(handle f(false) { other() => resume(41) })
",
    r"123
42
",
  );
}

#[test]
fn ctl_c32_break_inside_clause_loop() {
  check(
    "c32_break_inside_clause_loop",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + 1
fn f() -> Int {
  handle comp() {
    ask() => {
      let mut s = 0
      for i in 0..10 {
        if i == 3 { break }
        s += i
      }
      resume(s)
    }
  }
}
console.log(f())
",
    r"4
",
  );
}

#[test]
fn ctl_c33_return_nested_handle_in_clause() {
  check(
    "c33_return_nested_handle_in_clause",
    r"effect Ask { ctl ask() -> Int }

fn comp(b: Bool) -> Int with Ask {
  let n = ask()
  if b { return 31 }
  n
}
fn f(b: Bool) -> Int {
  handle comp(b) {
    ask() => {
      let inner = handle comp(b) { ask() => resume(10) }
      resume(inner)
    }
  }
}
console.log(f(true))
console.log(f(false))
",
    r"31
10
",
  );
}

#[test]
fn ctl_c34_continue_inner_loop_in_outer_handled() {
  check(
    "c34_continue_inner_loop_in_outer_handled",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask()
fn f() -> Int {
  handle unsafe {
    let mut s = 0
    for i in 0..5 {
      let n = handle unsafe {
        let m = comp()
        if i == 1 { continue }
        m
      } { ask() => resume(10) }
      s += n
    }
    s
  } { ask() => resume(1000) }
}
console.log(f())
",
    r"40
",
  );
}

#[test]
fn ctl_c35_async_tail_many() {
  check(
    "c35_async_tail_many",
    r"effect Ask { ctl ask() -> Int }

fn delayed(v: Int) = new Promise(resolve => { resolve(v) })
fn comp(n: Int) -> Int with Ask + Async + Js {
  let x = delayed(0).await
  let mut s = x
  for _ in 0..n { s += ask() }
  s
}
fn f() -> Int with Async + Js {
  handle comp(20000).await { ask() => resume(1) }
}
console.log(f().await)
",
    r"20000
",
  );
}

#[test]
fn ctl_c36_match_return_in_handled() {
  check(
    "c36_match_return_in_handled",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask()
fn f(x: Int) -> Int {
  let n = handle unsafe {
    let m = comp()
    match x {
      1 => { return 71 }
      _ => m
    }
  } { ask() => resume(10) }
  n + 1000
}
console.log(f(1))
console.log(f(2))
",
    r"71
1010
",
  );
}

#[test]
fn ctl_c37_while_break_from_handled() {
  check(
    "c37_while_break_from_handled",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask()
fn f() -> Int {
  let mut s = 0
  let mut i = 0
  while i < 10 {
    i += 1
    let n = handle unsafe {
      let m = comp()
      if i == 3 { break }
      m
    } { ask() => resume(10) }
    s += n
  }
  s
}
console.log(f())
",
    r"20
",
  );
}

#[test]
fn ctl_c38_question_option_in_clause() {
  check(
    "c38_question_option_in_clause",
    r"
effect Ask { ctl ask() -> Int }
fn po(s: String) -> Option<Int> = if s == 'ok' { Some(7) } else { None }
fn comp() -> Int with Ask = ask() + 1
fn f(s: String) -> Option<Int> {
  let n = handle comp() { ask() => resume(po(s)?) }
  Some(n + 1000)
}
console.log(JSON.stringify(f('no')))
console.log(JSON.stringify(f('ok')))
",
    r"undefined
1008
",
  );
}

#[test]
fn ctl_gf_b() {
  check(
    "gf_b",
    r"effect Ask { ctl ask() -> Int }
fn comp(n: Int) -> Int with Ask {
  let mut s = 0
  for _ in 0..n { s += ask() }
  s
}
console.log(handle comp(100000) { ask() => resume(1) })
",
    r"100000
",
  );
}

#[test]
fn ctl_gf_e1() {
  check(
    "gf_e1",
    r"effect Outer { ctl outer() -> Int }
effect Ask { ctl ask() -> Int }
fn comp() -> Int with Ask = ask() + 1
fn f() -> Int with Outer {
  handle comp() { ask() => resume(outer()) }
}
console.log(handle f() { outer() => resume(41) })
",
    r"42
",
  );
}

#[test]
fn ctl_gf_e2() {
  check(
    "gf_e2",
    r"effect Ask { ctl ask() -> Int }
fn parse(s: String) -> Result<Int, String> = if s == 'ok' { Ok(1) } else { Err('bad') }
fn useAsk(x: Int) -> Int with Ask = ask() + x
fn f(s: String) -> Result<Int, String> {
  let n = handle useAsk(parse(s)?) { ask() => resume(1) }
  Ok(n + 1)
}
fn g(b: Bool) -> Int {
  let n = handle useAsk(if b { return 99 } else { 1 }) { ask() => resume(1) }
  n + 1000
}
console.log(JSON.stringify(f('no')))
console.log(g(true))
console.log(g(false))
console.log(JSON.stringify(f('ok')))
",
    r#"{"ok":false,"error":"bad"}
99
1002
{"ok":true,"value":3}
"#,
  );
}

#[test]
fn ctl_gf_e6() {
  check(
    "gf_e6",
    r"effect Ask { ctl ask() -> Int }
fn p(s: String) -> Result<Int, String> = if s == 'ok' { Ok(10) } else { Err('bad') }
fn comp() -> Int with Ask = ask()
fn f(s: String) -> Result<Int, String> {
  let n = handle comp() { ask() => resume(p(s)?) }
  Ok(n + 1000)
}
console.log(JSON.stringify(f('no')))
console.log(JSON.stringify(f('ok')))
",
    r#"{"ok":false,"error":"bad"}
{"ok":true,"value":1010}
"#,
  );
}

#[test]
fn ctl_h_c1() {
  check(
    "h_c1",
    r"effect Ask { ctl ask() -> Int }
fn comp() -> Int with Ask = ask() + 1
fn f(go: Bool) -> Int {
  let n = handle comp() {
    ask() => {
      if go { return 99 }
      resume(1)
    }
  }
  n + 1000
}
console.log(f(true))
console.log(f(false))
",
    r"99
1002
",
  );
}

/// `gf_c`: `continue` in an `fn` clause is rejected with help
/// toward making the operation `ctl` (ADR-0016). The same holds
/// for `return`, `?` and `break` targeting outside the clause,
/// while a `break` inside a loop of the clause itself is fine.
#[test]
fn fn_clause_exits_rejected_with_help() {
  let cases: &[(&str, &str, &str)] = &[
    (
      "continue in fn clause",
      "effect Ask { fn ask() -> Int }\nfn compute() -> Int with Ask = ask() + 1\nfn f() -> Int {\n  let mut s = 0\n  for i in 0..3 {\n    let n = handle compute() {\n      ask() => {\n        if i == 1 { continue }\n        5\n      }\n    }\n    s += n\n  }\n  s\n}\nconsole.log(f())\n",
      "`continue`",
    ),
    (
      "return in fn clause",
      "effect Ask { fn ask() -> Int }\nfn compute() -> Int with Ask = ask() + 1\nfn f() -> Int {\n  let n = handle compute() {\n    ask() => {\n      return 99\n    }\n  }\n  n + 1000\n}\nconsole.log(f())\n",
      "`return`",
    ),
    (
      "question in fn clause",
      "effect Ask { fn ask() -> Int }\nfn p() -> Result<Int, String> = Err('bad')\nfn compute() -> Int with Ask = ask() + 1\nfn f() -> Result<Int, String> {\n  let n = handle compute() {\n    ask() => {\n      let v = p()?\n      v\n    }\n  }\n  Ok(n)\n}\nconsole.log(JSON.stringify(f()))\n",
      "`?`",
    ),
    (
      "break in fn clause",
      "effect Ask { fn ask() -> Int }\nfn compute() -> Int with Ask = ask() + 1\nfn f() -> Int {\n  for i in 0..3 {\n    let n = handle compute() {\n      ask() => {\n        break\n      }\n    }\n    console.log(n)\n  }\n  0\n}\nconsole.log(f())\n",
      "`break`",
    ),
  ];
  for (case, source, needle) in cases {
    let db = Database::default();
    let file = SourceFile::new(
      &db,
      "main.tg".to_owned(),
      (*source).to_owned(),
      FileKind::Tg,
    );
    let package = Package::new(&db, String::new(), vec![file]);
    let diagnostics = togi_types::module_diagnostics(&db, package, file);
    let text: String = diagnostics
      .iter()
      .map(togi_db::Diagnostic::message)
      .collect::<Vec<_>>()
      .join("\n");
    assert!(
      text.contains(needle)
        && text.contains("`fn` clause for operation `ask`")
        && text.contains("help: make operation `ask` a `ctl` operation"),
      "{case} must be rejected with help, got:\n{text}"
    );
  }
  // A `break` whose loop is inside the clause itself is ordinary.
  check(
    "break inside fn clause loop",
    "effect Ask { fn ask() -> Int }\nfn compute() -> Int with Ask = ask() + 1\nconsole.log(handle compute() {\n  ask() => {\n    let mut s = 0\n    for i in 0..10 {\n      if i == 2 { break }\n      s += 1\n    }\n    s\n  }\n})\n",
    "3\n",
  );
}

/// Differential-fuzzer defects in the `ctl` driver rewrite:
/// a `return` clause performs outer `ctl` effects and exits the
/// enclosing function or loop (ADR-0016); a block whose only
/// diverging-looking statement is a conditional `return` `if`
/// still completes normally; a throw in a clause escapes at the
/// handle site, past any `.try` inside the handled expression.
#[test]
fn ctl_return_clause_outer_ctl_and_exits() {
  check(
    "return clause performs outer ctl",
    r"effect A { ctl a(x: Int) -> Int }
fn run() -> Int with A {
  handle unsafe { a(1) } {
    a(x) => resume(0)
    return(r) => a(r) + 1
  }
}
let res = handle run() { a(x) => resume(x + 10) }
console.log(`result ${res}`)
",
    "result 11\n",
  );
  check(
    "return in return clause",
    r"effect A { ctl a(x: Int) -> Int }
fn f(b: Bool) -> Int {
  let n = handle unsafe { a(1) } {
    a(x) => resume(1)
    return(r) => {
      if b { return 77 }
      r + 10
    }
  }
  n + 1000
}
console.log(f(true))
console.log(f(false))
",
    "77\n1011\n",
  );
  check(
    "propagate in return clause",
    r"effect A { ctl a(x: Int) -> Int }
fn f(b: Bool) -> Result<Int, String> {
  let n = handle unsafe { a(1) } {
    a(x) => resume(1)
    return(r) => {
      let m: Result<Int, String> = if b { Err('stop') } else { Ok(r + 10) }
      m?
    }
  }
  Ok(n + 1000)
}
console.log(JSON.stringify(f(true)))
console.log(JSON.stringify(f(false)))
",
    "{\"ok\":false,\"error\":\"stop\"}\n{\"ok\":true,\"value\":1011}\n",
  );
  check(
    "break in return clause",
    r"effect A { ctl a(x: Int) -> Int }
fn withLoop() -> Int {
  let mut acc = 0
  for i in 0..5 {
    let n = handle unsafe { a(i) } {
      a(x) => resume(x)
      return(r) => {
        if r == 3 { break }
        r + 100
      }
    }
    acc += n
  }
  acc
}
console.log(withLoop())
",
    "303\n",
  );
  check(
    "return clause outer ctl async",
    r"effect A { ctl a(x: Int) -> Int }
effect B { ctl b(x: Int) -> Int }
fn dbl(x: Int) -> Int with Async {
  x * 2
}
fn runAsync() -> Int with A + B + Async {
  let v = handle unsafe { a(1) } {
    a(x) => resume(0)
    return(r) => {
      let w = dbl(b(r + 1)).await
      w + 1
    }
  }
  v
}
let res = handle unsafe { runAsync().await } {
  a(x) => resume(x + 10)
  b(x) => resume(x + 100)
}
console.log(res)
",
    "203\n",
  );
}

#[test]
fn ctl_conditional_return_block_completes() {
  check(
    "conditional return in handled block",
    r"effect A { ctl a(x: Int) -> Int }
fn f(b: Bool) -> Int {
  let x = handle unsafe {
    if b { return 1 }
    2
  } { a(p) => 2 }
  x
}
console.log(f(true))
console.log(f(false))
",
    "1\n2\n",
  );
  check(
    "conditional return in plain block",
    r"fn f(b: Bool, c: Bool) -> Int {
  let x = if c { if b { return 1 }
    2 } else { 3 }
  x + 10
}
console.log(f(true, true))
console.log(f(false, true))
console.log(f(true, false))
",
    "1\n12\n13\n",
  );
}

#[test]
fn ctl_clause_throw_escapes_at_handle_site() {
  check(
    "clause throw escapes handle",
    r"effect E2 { ctl e2(x: Int) -> Int }
fn boom() -> Int = panic('kaboom')
fn f() -> Int {
  match (handle unsafe {
    match e2(1).try {
      Ok(v) => v + 100
      Err(_) => 200
    }
  } {
    e2(p) => boom()
  }).try {
    Ok(v) => v
    Err(_) => 300
  }
}
console.log(f())
",
    "300\n",
  );
  check(
    "clause exit value is evaluated",
    r"effect E { ctl op(x: Int) -> Int }
effect F { fn fop(x: Int) -> Int }
fn g(x: Int) -> Int with F = fop(x)
fn run() -> Int with E + F {
  handle unsafe { op(1) } {
    op(p) => {
      let r = resume(p)
      if (r > 0) { return g(4) }
      r
    }
  }
}
let res = handle unsafe {
  handle unsafe { run() } {
    fop(p) => {
      console.log(`fop ${p}`)
      p * 3
    }
  }
} {
  op(p) => resume(p + 1)
}
console.log(res)
",
    "fop 4\n12\n",
  );
}

#[test]
fn ctl_array_hom_effectful_closures_under_handle() {
  check(
    "array hom under handle",
    r"effect E { ctl op(x: Int) -> Int }
fn run() -> Int with E {
  let xs = [1, 2, 3].map(x => op(x) + 1)
  let s = xs.reduce((a, b) => a + b, 0)
  let any = [1, 2, 3].some(x => op(x) == 2)
  let red = [4, 5].reduce((a, x) => a + op(x), 0)
  s + red + (if any { 100 } else { 0 })
}
let res = handle unsafe { run() } {
  op(p) => resume(p * 10)
}
console.log(res)
",
    "153\n",
  );
}

/// An exit in an inner function's `return` clause belongs to that
/// inner call (ADR-0016): it is invisible to the caller and to a
/// clause waiting on `resume` for the handled expression further
/// out, so the waiting clause continues with the handled value
/// once the inner call returns. Shrunk from differential-fuzzer
/// mismatches (`return(r)` clauses that exit inside nested
/// handles, with a non-tail `resume` waiting outside).
#[test]
#[allow(
  clippy::too_many_lines,
  reason = "three shrunk fuzz programs in one case"
)]
fn ctl_inner_return_clause_exit_waiting_clause_continues() {
  check(
    "inner return clause exit, waiting clause continues",
    r"effect E { ctl eop(x: Int) -> Int }
effect F { ctl fop(x: Int) -> Int }
fn h(a: Int) -> Int with E + F {
  let t = fop(2)
  let v = (handle unsafe {
    a
  } {
    return(r) => {
      return 5
    }
  })
  t + v
}
fn run() -> Int with E + F {
  (handle unsafe {
    if (h(3) <= 3) {
      5
    } else {
      7
    }
    3
  } {
    fop(p) => {
      let r = resume(eop(eop(p)))
      if (r < 0) {
        r
      } else {
        (r + 8)
      }
    }
  })
}
let res = (handle unsafe {
  run()
} {
  eop(p) => resume(p + 6)
  fop(p) => resume(p)
})
console.log(res)
",
    "11\n",
  );
  check(
    "inner return clause exit, resume result multiplied",
    r"effect E { ctl eop(x: Int) -> Int }
effect F { ctl fop(x: Int) -> Int }
fn h(a: Int) -> Int with E + F + Js {
  let t = fop(2)
  let v = (handle unsafe {
    a
  } {
    return(r) => {
      return 5
    }
  })
  t + v
}
fn run() -> Int with E + F + Js {
  (handle unsafe {
    if (h(3) <= 3) {
      5
    } else {
      7
    }
    3
  } {
    fop(p) => (resume(eop(eop(p))) * 4)
  })
}
let res = (handle unsafe {
  run()
} {
  eop(p) => resume(p + 6)
  fop(p) => resume(p)
})
console.log(`result ${res}`)
",
    "result 12\n",
  );
  check(
    "break in inner return clause, waiting clause continues",
    r"effect E { ctl eop(x: Int) -> Int }
effect F { ctl fop(x: Int) -> Int }
fn h(a: Int) -> Int with E + F + Js {
  for i in 0..3 {
    let v = (handle unsafe {
      fop(a)
    } {
      eop(p) => resume(p)
      return(r) => {
        if (r > 0) {
          break
        }
        r
      }
    })
    console.log(`h loop body ${v} i=${i}`)
  }
  42
}
fn run() -> Int with E + F + Js {
  (handle unsafe {
    h(3)
  } {
    fop(p) => {
      let r = resume(p + 1)
      console.log(`run clause after resume ${r}`)
      (r + 8)
    }
  })
}
let res = (handle unsafe {
  run()
} {
  eop(p) => resume(p)
  fop(p) => resume(p)
})
console.log(`result ${res}`)
",
    "run clause after resume 42\nresult 50\n",
  );
}

/// A `break` in a `match` arm targeting a loop enclosing the
/// match breaks the loop, not the `switch` the match compiles
/// to (shrunk from a differential-fuzzer mismatch: the loop ran
/// one extra iteration).
#[test]
fn ctl_match_arm_break_exits_loop() {
  check(
    "match arm break exits enclosing loop",
    r"effect E { ctl eop(x: Int) -> Int }
fn d(x: Int) -> Int with E + Js {
  console.log(`eop ${x}`)
  eop(x)
}
fn run() -> Result<Int, String> with E + Js {
  let mut w = 0
  while (w < 2) {
    w += 1
    let v = (match d(0) {
      1 => 0
      2 => d(10)
      3 => 10
      _ => {
        break
      }
    })
    console.log(`iter ${v}`)
  }
  Ok(0)
}
fn fmt(r: Result<Int, String>) -> String = match r { Ok(v) => `ok ${v}`, Err(e) => `err ${e}` }
let res = (handle unsafe {
  run()
} {
  eop(p) => resume(p + 6)
})
console.log(`result ${fmt(res)}`)
",
    "eop 0\nresult ok 0\n",
  );
}

/// `break`/`continue`/`?` in the `return` clause of a handle with
/// no `ctl` operation are rejected: the clause is an ordinary
/// arrow, so it cannot leave the enclosing loop or function (it
/// previously emitted a plain `break` outside any loop). A plain
/// `return` stays the arrow's own return value.
#[test]
fn fn_return_clause_loop_exits_rejected() {
  let source = "effect Log { fn log(x: Int) -> Int }\nfn f(a: Int) -> Int with Log + Js {\n  for i in 0..3 {\n    let v = (handle log(a) {\n      log(p) => p\n      return(r) => {\n        break\n      }\n    })\n    console.log(`loop ${v}`)\n  }\n  42\n}\nlet out = (handle f(1) { log(p) => p })\nconsole.log(out)\n";
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  let text: String = diagnostics
    .iter()
    .map(togi_db::Diagnostic::message)
    .collect::<Vec<_>>()
    .join("\n");
  assert!(
    text.contains("`break`") && text.contains("return` clause"),
    "break in fn return clause must be rejected, got:\n{text}"
  );
}

/// Regression (fuzz case 721): a nested inline `ctl` handle inside
/// `.try` inside an outer handle's clause, all inside a plain
/// (non-generator) closure, must not emit `yield` to forward
/// unhandled effects: the inline clause replay must not upgrade
/// the enclosing plain arrow to a generator context.
#[test]
fn ctl_nested_inline_handle_in_clause_of_plain_closure() {
  check(
    "nested_inline_handle_in_clause_of_plain_closure",
    r"effect E { ctl eop(x: Int) -> Int }
effect F { fn fop(x: Int) -> Int }
fn id(x: Int) -> Int = x
fn boom() -> Int = panic('kaboom')
fn df(x: Int) -> Int with F {
  fop(x)
}
fn run(a: Int) -> Int with E + F {
  let g = (y: Int) => (match ((id((handle unsafe {
    df(a)
  } {
    eop(p) => {
      (match ((match ((id((handle unsafe {
    boom()
  } {
    eop(q) => {
      boom()
    }
  })))).try {
    Ok(ok5) => boom()
    Err(_) => boom()
  })) {
    0 => resume(5)
    _ => p
  })
    }
  })))).try {
    Ok(ok6) => y
    Err(_) => 7
  })
  g(3)
}
console.log((handle run(1) {
  eop(t) => resume(t + 1)
  fop(t) => t * 10
}))
",
    "3\n",
  );
}
