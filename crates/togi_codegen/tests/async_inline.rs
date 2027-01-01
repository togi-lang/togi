//! Forty hand-written async programs over simple (inline-loop)
//! `ctl` handles (ADR-0016): async handled expressions, awaiting
//! clauses and return clauses, nested async handles in both
//! directions, exits from async clauses, and sync handles inside
//! async code. Each compiles, runs under node, and must print the
//! expected lines; simple handles must not emit the driver helper.

mod common;

use std::{env, fs, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn node_path() -> std::path::PathBuf {
  if let Some(path) = env::var_os("PATH") {
    for dir in env::split_paths(&path) {
      let candidate = dir.join("node");
      if candidate.is_file() {
        return candidate;
      }
    }
  }
  panic!("node is not on PATH: run under `nix develop`")
}

fn compile_and_run(case: &str, source: &str) -> (String, String) {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "{case} must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render("main.tg", source))
      .collect::<Vec<_>>()
      .join("\n")
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted
    .code
    .unwrap_or_else(|| panic!("{case} must emit code"));
  let source_map = emitted.source_map.expect("emission includes a source map");
  let dir = env::temp_dir().join(format!("togi-async-inline-{}-{case}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  fs::write(dir.join("main.js"), &code).unwrap();
  fs::write(dir.join("main.js.map"), &source_map).unwrap();
  let output = Command::new(node_path())
    .arg(dir.join("main.js"))
    .output()
    .unwrap();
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

const PRELUDE: &str = "\
effect Ask { ctl ask(x: Int) -> Int }
effect Other { ctl other(x: Int) -> Int }
effect Log { fn log(x: Int) -> Int }
fn delayed(v: Int) = new Promise(resolve => {
  setTimeout(() => resolve(v), 1)
})
fn work(n: Int) -> Int with Ask + Async + Js {
  let v = delayed(n).await
  ask(v) + 1
}
fn work2(n: Int) -> Int with Ask + Other + Async + Js {
  let v = delayed(n).await
  ask(v) + other(v + 1)
}
fn syncGet(n: Int) -> Int with Ask = ask(n) + 1
fn loopAsk(n: Int) -> Int with Ask + Async + Js {
  let mut s = 0
  for i in 0..n {
    s += ask(i)
  }
  s
}
";

/// (case name, body appended to the prelude, expected stdout)
const CASES: &[(&str, &str, &str)] = &[
  (
    "awaited-tail",
    "console.log(handle work(10).await {\n  ask(x) => resume(x + 100)\n})\n",
    "111\n",
  ),
  (
    "awaited-abort",
    "console.log(handle work(10).await {\n  ask(x) => x * 2\n})\n",
    "20\n",
  ),
  (
    "awaited-cond",
    "console.log(handle work(10).await {\n  ask(x) => if x > 5 {\n    resume(1)\n  } else {\n    2\n  }\n})\n",
    "2\n",
  ),
  (
    "awaited-match",
    "console.log(handle work(0).await {\n  ask(x) => match x {\n    0 => resume(5)\n    _ => 9\n  }\n})\n",
    "6\n",
  ),
  (
    "clause-awaits-resume",
    "console.log(handle work(10).await {\n  ask(x) => resume(delayed(x).await + 100)\n})\n",
    "111\n",
  ),
  (
    "clause-awaits-abort",
    "console.log(handle work(10).await {\n  ask(x) => {\n    let y = delayed(x).await\n    y * 3\n  }\n})\n",
    "30\n",
  ),
  (
    "clause-awaits-loop",
    "console.log(handle work(10).await {\n  ask(x) => {\n    let mut s = x\n    for i in 0..3 {\n      s += delayed(i).await\n    }\n    resume(s)\n  }\n})\n",
    "14\n",
  ),
  (
    "return-clause-awaits",
    "console.log(handle work(10).await {\n  ask(x) => resume(x)\n  return(v) => delayed(v).await + 1\n})\n",
    "12\n",
  ),
  (
    "return-clause-sync",
    "console.log(handle work(10).await {\n  ask(x) => resume(x)\n  return(v) => v + 100\n})\n",
    "111\n",
  ),
  (
    "return-clause-block-awaits",
    "console.log(handle work(10).await {\n  ask(x) => resume(x)\n  return(v) => {\n    let y = delayed(v).await\n    y + 5\n  }\n})\n",
    "16\n",
  ),
  (
    "sync-handled-async-return",
    "console.log(handle syncGet(1) {\n  ask(x) => resume(10)\n  return(v) => delayed(v).await\n})\n",
    "11\n",
  ),
  (
    "sync-handle-in-async-fn",
    "fn main() -> Int with Async + Js {\n  let r = handle syncGet(1) {\n    ask(x) => resume(10)\n  }\n  console.log(r)\n  r\n}\nconsole.log(main().await)\n",
    "11\n11\n",
  ),
  (
    "async-handle-in-async-fn",
    "fn main() -> Int with Async + Js {\n  let r = handle work(10).await {\n    ask(x) => resume(x + 1)\n  }\n  console.log(r)\n  r\n}\nconsole.log(main().await)\n",
    "12\n12\n",
  ),
  (
    "two-ops",
    "console.log(handle work2(10).await {\n  ask(x) => resume(x + 1)\n  other(x) => resume(x * 10)\n})\n",
    "121\n",
  ),
  (
    "two-ops-one-aborts",
    "console.log(handle work2(10).await {\n  ask(x) => resume(x + 1)\n  other(x) => 7\n})\n",
    "7\n",
  ),
  (
    "unhandled-forwards",
    "fn layer() -> Int with Other + Async + Js {\n  handle work2(10).await {\n    ask(x) => resume(x + 1)\n  }\n}\nconsole.log(handle layer().await {\n  other(x) => resume(x + 100)\n})\n",
    "122\n",
  ),
  (
    "nested-inner-tail",
    "console.log(handle work(10).await {\n  ask(x) => {\n    let inner = handle syncGet(1) {\n      ask(y) => resume(y + 1)\n    }\n    resume(inner + x)\n  }\n})\n",
    "14\n",
  ),
  (
    "nested-outer-in-clause",
    "console.log(handle work2(1).await {\n  ask(x) => resume(x)\n  other(x) => {\n    let inner = handle work(10).await {\n      ask(y) => resume(y + 1)\n    }\n    resume(inner)\n  }\n})\n",
    "13\n",
  ),
  (
    "driver-inside-inline",
    "console.log(handle work(10).await {\n  ask(x) => {\n    let inner = handle work(1).await {\n      ask(y) => resume(y + 1) + 100\n    }\n    resume(inner)\n  }\n})\n",
    "104\n",
  ),
  (
    "inline-inside-driver",
    "console.log(handle work(10).await {\n  ask(x) => resume(x + 1) * 2\n})\n",
    "24\n",
  ),
  (
    "exit-return-in-clause",
    "fn main() -> Int with Async + Js {\n  let r = handle work(10).await {\n    ask(x) => {\n      if x > 5 {\n        return 77\n      }\n      resume(x)\n    }\n  }\n  console.log(r)\n  r\n}\nconsole.log(main().await)\n",
    "77\n",
  ),
  (
    "exit-return-resume",
    "fn main() -> Int with Async + Js {\n  handle work(10).await {\n    ask(x) => {\n      if x > 5 {\n        return resume(100)\n      }\n      1\n    }\n  }\n}\nconsole.log(main().await)\n",
    "101\n",
  ),
  (
    "exit-break-in-clause",
    "fn main() -> Int with Async + Js {\n  let mut s = 0\n  for i in 0..5 {\n    let r = handle work(i).await {\n      ask(x) => {\n        if x == 2 {\n          break\n        }\n        resume(x)\n      }\n    }\n    s += r\n  }\n  console.log(s)\n  s\n}\nconsole.log(main().await)\n",
    "3\n3\n",
  ),
  (
    "exit-continue-in-clause",
    "fn main() -> Int with Async + Js {\n  let mut s = 0\n  for i in 0..4 {\n    let r = handle work(i).await {\n      ask(x) => {\n        if x == 1 {\n          continue\n        }\n        resume(x + 10)\n      }\n    }\n    s += r\n  }\n  console.log(s)\n  s\n}\nconsole.log(main().await)\n",
    "38\n38\n",
  ),
  (
    "exit-question-in-clause",
    "fn main() -> Option<Int> with Async + Js {\n  let r = handle work(10).await {\n    ask(x) => {\n      let o: Option<Int> = None\n      let v = o?\n      resume(x + v)\n    }\n  }\n  Some(r)\n}\nconsole.log(JSON.stringify(main().await))\n",
    "undefined\n",
  ),
  (
    "handled-throws",
    "let r: Result<Int, Unknown> = handle unsafe {\n  panic('boom')\n} {\n  ask(x) => resume(x)\n}.try\nconsole.log(r.ok)\n",
    "false\n",
  ),
  (
    "clause-throws-awaited",
    "let r: Result<Int, Unknown> = handle work(10).await {\n  ask(x) => {\n    panic('clause-boom')\n  }\n}.try\nconsole.log(r.ok)\nconsole.log(r.error.message)\n",
    "false\nclause-boom\n",
  ),
  (
    "fn-clause-mixed",
    "fn layer() -> Int with Log + Async + Js {\n  handle work(10).await {\n    ask(x) => resume(log(x) + 1)\n  }\n}\nconsole.log(handle layer().await {\n  log(x) => x * 2\n})\n",
    "22\n",
  ),
  (
    "loop-of-ops",
    "console.log(handle loopAsk(3).await {\n  ask(x) => {\n    let y = delayed(x).await\n    resume(y + 10)\n  }\n})\n",
    "33\n",
  ),
  (
    "closure-captures-param",
    "console.log(handle work(10).await {\n  ask(x) => {\n    let f = (y: Int) => y + x\n    resume(f(1))\n  }\n})\n",
    "12\n",
  ),
  (
    "per-iteration-capture",
    "console.log(handle loopAsk(3).await {\n  ask(x) => {\n    let f = (y: Int) => y * 100 + x\n    resume(f(x))\n  }\n})\n",
    "303\n",
  ),
  (
    "async-closure-handler",
    "let f: fn(Int) -> Int with Async + Js = (n: Int) => handle work(n).await {\n  ask(x) => resume(x + 1)\n}\nconsole.log(f(10).await)\n",
    "12\n",
  ),
  (
    "hom-async-handle",
    "console.log(JSON.stringify([1, 2].map(n => handle work(n).await {\n  ask(x) => resume(x + 100)\n}).await))\n",
    "[102,103]\n",
  ),
  (
    "top-level-multi",
    "console.log(handle work(1).await {\n  ask(x) => resume(x)\n})\nconsole.log(handle work(2).await {\n  ask(x) => resume(x)\n})\n",
    "2\n3\n",
  ),
  (
    "async-in-sync-gen",
    "fn caller(n: Int) -> Int with Ask + Async + Js {\n  handle work(n).await {\n    ask(x) => resume(x + 1)\n  }\n}\nconsole.log(handle caller(10).await {\n  ask(x) => resume(x + 100)\n})\n",
    "12\n",
  ),
  (
    "abort-skips-return-clause",
    "console.log(handle work(10).await {\n  ask(x) => 5\n  return(v) => v + 100\n})\n",
    "5\n",
  ),
  (
    "resume-arg-performs-op",
    "fn layer() -> Int with Ask + Async + Js {\n  handle work(10).await {\n    ask(x) => resume(syncGet(x))\n  }\n}\nconsole.log(handle layer().await {\n  ask(x) => resume(x * 10)\n})\n",
    "102\n",
  ),
  (
    "clause-performs-outer-op",
    "fn layer() -> Int with Other + Async + Js {\n  handle work2(10).await {\n    ask(x) => resume(other(x))\n    other(y) => resume(y + 1000)\n  }\n}\nconsole.log(handle layer().await {\n  other(x) => resume(x + 1)\n})\n",
    "1022\n",
  ),
  (
    "await-in-handled-block",
    "console.log(handle unsafe {\n  let v = delayed(10).await\n  ask(v)\n} {\n  ask(x) => resume(x + 1)\n})\n",
    "11\n",
  ),
  (
    "two-async-handles-seq",
    "fn main() -> Int with Async + Js {\n  let a = handle work(1).await {\n    ask(x) => resume(x)\n  }\n  let b = handle work(2).await {\n    ask(x) => resume(x)\n  }\n  a + b\n}\nconsole.log(main().await)\n",
    "5\n",
  ),
];

#[test]
fn forty_async_inline_programs() {
  assert_eq!(
    CASES.len(),
    40,
    "the hand-written async set has forty programs"
  );
  for (name, body, expected) in CASES {
    let source = format!("{PRELUDE}{body}");
    let (code, stdout) = compile_and_run(name, &source);
    assert_eq!(stdout, *expected, "{name} stdout mismatch");
    if !matches!(
      *name,
      "inline-inside-driver"
        | "async-in-sync-gen"
        | "nested-inner-tail"
        | "nested-outer-in-clause"
        | "clause-performs-outer-op"
        | "driver-inside-inline"
    ) {
      assert!(
        !code.contains("_togi_ctl_handle"),
        "{name}: a simple handle must inline (no driver), got:\n{code}"
      );
    }
  }
}
