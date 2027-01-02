//! A statement block directly as the `handle` subject:
//! `handle { stmts } { clauses }`. Each case compiles, emits, and
//! runs under node with the exact expected output.

mod common;

use std::{env, fs, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn compile_and_run(case: &str, source: &str) -> String {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "{case} must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|diagnostic| diagnostic.render("main.tg", source))
      .collect::<Vec<_>>()
      .join("\n")
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted
    .code
    .unwrap_or_else(|| panic!("{case} must emit code"));
  let source_map = emitted.source_map.expect("emission includes a source map");
  let dir = env::temp_dir().join(format!("togi-handle-block-{case}-{}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  fs::write(dir.join("main.js"), &code).unwrap();
  fs::write(dir.join("main.js.map"), &source_map).unwrap();
  let node = env::split_paths(&env::var_os("PATH").expect("PATH is set"))
    .map(|dir| dir.join("node"))
    .find(|candidate| candidate.is_file())
    .expect("node is on PATH");
  let output = Command::new(node)
    .arg(dir.join("main.js"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{case}: node must run the emitted JavaScript, stderr:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8(output.stdout).expect("node stdout is UTF-8")
}

fn check(case: &str, source: &str, expected: &str) {
  assert_eq!(compile_and_run(case, source), expected, "{case}");
}

#[test]
fn fn_effect_in_block_subject() {
  check(
    "fn_effect",
    r"effect Emit { fn emit(x: Int) -> () }

let total = handle {
  let mut sum = 0
  for i in 0..5 {
    Emit::emit(i)
    sum += i
  }
  sum
} {
  emit(x) => {
    console.log(x)
  }
}
console.log(total)
",
    "0\n1\n2\n3\n4\n10\n",
  );
}

#[test]
fn ctl_resume_in_block_subject() {
  check(
    "ctl_resume",
    r"effect Ask { ctl ask(x: Int) -> Int }

let result = handle {
  let mut sum = 0
  for i in 0..3 {
    sum += ask(i)
  }
  sum
} {
  ask(x) => resume(x + 100)
}
console.log(result)
",
    "303\n",
  );
}

#[test]
fn ctl_through_call_in_block_subject() {
  check(
    "ctl_call",
    r"effect Ask { ctl ask() -> Int }

fn comp() -> Int with Ask = ask() + ask()

let result = handle {
  let a = comp()
  a * 10
} {
  ask() => resume(1)
}
console.log(result)
",
    "20\n",
  );
}

#[test]
fn ctl_abort_in_block_subject() {
  check(
    "ctl_abort",
    r"effect Fail { ctl fail(msg: String) -> Never }

let result = handle {
  if true {
    Fail::fail('boom')
  } else {
    1
  }
} {
  fail(msg) => {
    console.log(msg)
    -1
  }
}
console.log(result)
",
    "boom\n-1\n",
  );
}

#[test]
fn async_ctl_in_block_subject() {
  check(
    "async_ctl",
    r"effect Ask { ctl ask(x: Int) -> Int }

fn delayed(v: Int) = new Promise(resolve => {
  setTimeout(() => resolve(v), 1)
})

fn main() -> Int with Async + Js {
  let result = handle {
    let v = delayed(10).await
    ask(v) + 1
  } {
    ask(x) => resume(x + 100)
  }
  console.log(result)
  result
}
console.log(main().await)
",
    "111\n111\n",
  );
}

#[test]
fn unit_block_subject() {
  check(
    "unit_block",
    r"effect Work { fn work() -> () }

fn doWork() -> () with Work = work()

handle {
  doWork()
} {
  work() => {
    console.log('handled')
  }
}
console.log('done')
",
    "handled\ndone\n",
  );
}

#[test]
fn parenthesized_record_subject_unchanged() {
  check(
    "paren_record",
    r"effect Work { fn work() -> Int }

let result = handle ({ a: work() }) {
  work() => 9
}
console.log(result.a)
",
    "9\n",
  );
}

#[test]
fn handle_block_control_flow_and_nesting() {
  check(
    "handle_block_control_flow_and_nesting",
    r"effect Emit { fn emit(n: Int) -> () }
effect Step { ctl step(n: Int) -> Int }

fn earlyReturn(flag: Bool) -> Int {
  handle {
    emit(1)
    if flag {
      return 99
    }
    emit(2)
    10
  } {
    emit(_) => {}
  }
}

let mut acc = 0
for i in 0..5 {
  handle {
    let v = step(i)
    if v == 2 {
      continue
    }
    if v == 4 {
      break
    }
    acc += v
  } {
    step(n) => resume(n)
  }
}

let nested = handle {
  let inner = handle {
    step(10) + 1
  } {
    step(n) => resume(n * 2)
  }
  emit(inner)
  inner + 100
} {
  emit(n) => {
    console.log(n)
  }
}

console.log(earlyReturn(true), earlyReturn(false), acc, nested)
",
    "21\n99 10 4 121\n",
  );
}
