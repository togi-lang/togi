//! `Option`/`Result` callback combinators (`map`, `mapErr`, `andThen`,
//! `orElse`, `unwrapOrElse`) are effect-polymorphic like the nine
//! `Array` methods: a callback performing `Async`, a handled `fn`
//! effect, or a `ctl` effect is applied at its own convention in the
//! branch that needs it (inlined when it is a literal closure),
//! instead of storing its promise/generator as the payload. Pure
//! callbacks keep the compact inline emission (pinned by the run
//! fixtures). Every case compiles, runs on Node, and asserts exact
//! stdout; no-callback cases print a marker from inside the callback
//! so a wrong call is visible.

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
  panic!("node is not on PATH: install Node.js or run through the nix dev shell (`nix develop`)");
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
      .map(|d| format!("{}: {}", d.code(), d.message()))
      .collect::<Vec<_>>()
      .join("\n")
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted
    .code
    .unwrap_or_else(|| panic!("{case} must emit code"));
  let source_map = emitted.source_map.expect("emission includes a source map");

  let dir = env::temp_dir().join(format!(
    "togi-option-result-effects-{case}-{}",
    std::process::id()
  ));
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

fn run(case: &str, source: &str, expected: &str) {
  let (_code, stdout) = compile_and_run(case, source);
  assert_eq!(stdout, expected, "{case}");
}

const DELAYED: &str =
  "fn delayed(v: Int) = new Promise(resolve => { setTimeout(() => resolve(v), 1) })\n";
const ASK: &str = "effect Ask { ctl ask() -> Int }\n";

#[test]
fn async_option_map_named_and_none_skips_callback() {
  run(
    "async-option-map",
    &format!(
      "{DELAYED}fn load(n: Int) -> Int with Async + Js {{\n  console.log(`load ${{n}}`)\n  delayed(n * 2).await\n}}\nconsole.log(Some(21).map(load).await.unwrapOr(-1))\nlet noneOpt: Option<Int> = None\nconsole.log(noneOpt.map(load).await.unwrapOr(-1))\n"
    ),
    "load 21\n42\n-1\n",
  );
}

#[test]
fn async_option_map_literal_closure() {
  run(
    "async-option-map-literal",
    &format!(
      "{DELAYED}console.log(Some(21).map(x => delayed(x * 2).await).await.unwrapOr(-1))\nlet noneOpt: Option<Int> = None\nconsole.log(noneOpt.map(x => delayed(x * 2).await).await.unwrapOr(-1))\n"
    ),
    "42\n-1\n",
  );
}

#[test]
fn async_result_and_then_ok_and_err_skips_callback() {
  run(
    "async-result-andThen",
    &format!(
      "{DELAYED}fn step(n: Int) -> Result<Int, String> with Async + Js {{\n  console.log(`step ${{n}}`)\n  Ok(delayed(n + 2).await)\n}}\nconsole.log(JSON.stringify(Ok(10).andThen(step).await))\nconsole.log(JSON.stringify(Err('x').andThen(step).await))\n"
    ),
    "step 10\n{\"ok\":true,\"value\":12}\n{\"ok\":false,\"error\":\"x\"}\n",
  );
}

#[test]
fn async_result_map_err_and_option_and_then() {
  run(
    "async-mapErr",
    &format!(
      "{DELAYED}fn errLen(e: String) -> Int with Async + Js = delayed(e.length).await\nconsole.log(JSON.stringify(Err('abcd').mapErr(errLen).await))\nconsole.log(JSON.stringify(Ok(3).mapErr(errLen).await))\n"
    ),
    "{\"ok\":false,\"error\":4}\n{\"ok\":true,\"value\":3}\n",
  );
  run(
    "async-option-andThen",
    &format!(
      "{DELAYED}fn step(n: Int) -> Option<Int> with Async + Js {{\n  console.log(`step ${{n}}`)\n  Some(delayed(n + 1).await)\n}}\nconsole.log(Some(4).andThen(step).await.unwrapOr(-1))\nlet noneOpt: Option<Int> = None\nconsole.log(noneOpt.andThen(step).await.unwrapOr(-1))\n"
    ),
    "step 4\n5\n-1\n",
  );
}

#[test]
fn async_unwrap_or_else_and_or_else() {
  run(
    "async-unwrapOrElse",
    &format!(
      "{DELAYED}console.log(Some(5).unwrapOrElse(() => delayed(9).await).await)\nlet noneOpt: Option<Int> = None\nconsole.log(noneOpt.unwrapOrElse(() => delayed(9).await).await)\nconsole.log(Err('abcd').unwrapOrElse(e => delayed(e.length).await).await)\n"
    ),
    "5\n9\n4\n",
  );
  run(
    "async-option-orElse",
    &format!(
      "{DELAYED}fn fallback() -> Option<Int> with Async + Js {{\n  console.log('fallback')\n  Some(delayed(9).await)\n}}\nconsole.log(Some(5).orElse(fallback).await.unwrapOr(-1))\nlet noneOpt: Option<Int> = None\nconsole.log(noneOpt.orElse(fallback).await.unwrapOr(-1))\n"
    ),
    "5\nfallback\n9\n",
  );
}

#[test]
fn js_effect_callbacks() {
  run(
    "js-option-map",
    "fn shout(n: Int) -> Int with Js {\n  console.log(`shout ${n}`)\n  n * 2\n}\nconsole.log(Some(3).map(shout).unwrapOr(0))\n",
    "shout 3\n6\n",
  );
  run(
    "js-result-unwrapOrElse",
    &format!(
      "{DELAYED}fn fallback(e: String) -> Int with Async + Js {{\n  console.log(`fb ${{e}}`)\n  delayed(e.length).await\n}}\nconsole.log(Err('hey').unwrapOrElse(fallback).await)\n"
    ),
    "fb hey\n3\n",
  );
}

#[test]
fn ctl_option_map_literal_and_named() {
  run(
    "ctl-option-map-literal",
    &format!(
      "{ASK}let r = handle Some(5).map(x => x + ask()) {{ ask() => resume(10) }}\nconsole.log(r.unwrapOr(0))\nlet noneOpt: Option<Int> = None\nlet r2 = handle noneOpt.map(x => x + ask()) {{ ask() => resume(10) }}\nconsole.log(r2.unwrapOr(0))\n"
    ),
    "15\n0\n",
  );
  run(
    "ctl-option-map-named",
    &format!(
      "{ASK}fn plusAsk(n: Int) -> Int with Ask = n + ask()\nlet r = handle Some(5).map(plusAsk) {{ ask() => resume(10) }}\nconsole.log(r.unwrapOr(0))\n"
    ),
    "15\n",
  );
}

#[test]
fn ctl_unwrap_or_else_and_and_then() {
  run(
    "ctl-none-unwrapOrElse",
    &format!(
      "{ASK}fn fallback() -> Int with Ask = ask()\nconsole.log(handle None.unwrapOrElse(fallback) {{ ask() => resume(7) }})\nconsole.log(handle Some(5).unwrapOrElse(fallback) {{ ask() => resume(7) }})\n"
    ),
    "7\n5\n",
  );
  run(
    "ctl-option-andThen-literal",
    &format!(
      "{ASK}let r = handle Some(5).andThen(x => Some(x + ask())) {{ ask() => resume(10) }}\nconsole.log(r.unwrapOr(0))\n"
    ),
    "15\n",
  );
  run(
    "ctl-result-orElse-and-mapErr",
    &format!(
      "{ASK}console.log(JSON.stringify(handle Err(3).orElse(e => Ok(e + ask())) {{ ask() => resume(10) }}))\nconsole.log(JSON.stringify(handle Err('ab').mapErr(e => e.length + ask()) {{ ask() => resume(10) }}))\n"
    ),
    "{\"ok\":true,\"value\":13}\n{\"ok\":false,\"error\":12}\n",
  );
}

#[test]
fn ctl_general_driver_and_abort() {
  // A non-tail `resume` forces the general (`std`) driver: the
  // inlined literal closure must still yield its request from the
  // wrapper generator.
  run(
    "ctl-option-map-general",
    &format!(
      "{ASK}let r = handle Some(5).map(x => x + ask()) {{ ask() => {{ let v = resume(10)\n  v }} }}\nconsole.log(r.unwrapOr(0))\n"
    ),
    "15\n",
  );
  // Abort mid-combinator: the clause's value is the whole result.
  run(
    "ctl-option-map-abort",
    "effect Raise { ctl raise(msg: String) -> Never }\nfn check(n: Int) -> Int with Raise {\n  if n < 0 {\n    Raise::raise('neg')\n  } else {\n    n * 10\n  }\n}\nlet r = handle Some(-1).map(check) {\n  raise(m) => {\n    console.log(`caught ${m}`)\n    Some(-1)\n  }\n}\nconsole.log(r.unwrapOr(0))\n",
    "caught neg\n-1\n",
  );
}

#[test]
fn async_and_ctl_together() {
  run(
    "async-ctl-option-map",
    &format!(
      "{DELAYED}{ASK}let r = handle Some(5).map(x => delayed(x).await + ask()).await {{ ask() => resume(10) }}\nconsole.log(r.unwrapOr(0))\n"
    ),
    "15\n",
  );
  run(
    "async-ctl-result-andThen-named",
    &format!(
      "{DELAYED}{ASK}fn step(n: Int) -> Result<Int, String> with Async + Ask + Js = Ok(delayed(n).await + ask())\nconsole.log(JSON.stringify(handle Ok(5).andThen(step).await {{ ask() => resume(10) }}))\nconsole.log(JSON.stringify(handle Err('x').andThen(step).await {{ ask() => resume(10) }}))\n"
    ),
    "{\"ok\":true,\"value\":15}\n{\"ok\":false,\"error\":\"x\"}\n",
  );
}

#[test]
fn poly_wrapper_all_conventions() {
  run(
    "poly-mapOpt",
    &format!(
      "{DELAYED}{ASK}fn mapOpt<e>(o: Option<Int>, f: fn(Int) -> Int with e) -> Option<Int> with e = o.map(f)\nfn load(n: Int) -> Int with Async + Js = delayed(n * 10).await\nfn plusAsk(n: Int) -> Int with Ask = n + ask()\nconsole.log(mapOpt(Some(2), x => x * 3).unwrapOr(0))\nconsole.log(mapOpt(Some(2), load).await.unwrapOr(0))\nlet noneOpt: Option<Int> = None\nconsole.log(mapOpt(noneOpt, load).await.unwrapOr(0))\nlet r = handle mapOpt(Some(2), plusAsk) {{ ask() => resume(10) }}\nconsole.log(r.unwrapOr(0))\nlet r2 = handle mapOpt(Some(2), x => delayed(x).await + ask()).await {{ ask() => resume(10) }}\nconsole.log(r2.unwrapOr(0))\n"
    ),
    "6\n20\n0\n12\n12\n",
  );
}

#[test]
fn poly_handle_with_async_callback_instantiation() {
  // The handle is inside the polymorphic wrapper: instantiated at
  // `Async`, the wrapper must be an async generator (the combinator
  // branch awaits the callback), not a sync `function*` holding an
  // `await` (a SyntaxError under Node).
  run(
    "poly-pick-async",
    &format!(
      "{DELAYED}{ASK}fn load(n: Int) -> Int with Async + Js = delayed(n * 10).await\nfn pick<e>(o: Option<Int>, f: fn(Int) -> Int with e) -> Option<Int> with e = handle o.map(f) {{ ask() => resume(10) }}\nconsole.log(pick(Some(5), load).await.unwrapOr(0))\nlet noneOpt: Option<Int> = None\nconsole.log(pick(noneOpt, load).await.unwrapOr(0))\n"
    ),
    "50\n0\n",
  );
}

#[test]
fn ctl_zero_param_callback_evidence_slot() {
  // A zero-parameter callback receives the evidence in its first
  // slot, not after the decoded payload it never declared.
  run(
    "ctl-zero-param-map",
    &format!(
      "{ASK}fn zero() -> Int with Ask = ask()\nconsole.log(handle Some(5).map(zero) {{ ask() => resume(10) }}.unwrapOr(0))\n"
    ),
    "10\n",
  );
}

#[test]
fn pure_callbacks_unchanged_shape() {
  let (code, stdout) = compile_and_run(
    "pure-plain",
    "console.log(Some(21).map(x => x * 2).unwrapOr(0))\nconsole.log(Ok(10).andThen(x => Ok(x + 1)).unwrapOr(0))\nconsole.log(Err('abcd').unwrapOrElse(e => e.length))\n",
  );
  assert_eq!(stdout, "42\n11\n4\n");
  assert!(
    !code.contains(".map(") && !code.contains("await"),
    "pure combinators keep the compact inline emission, got:\n{code}"
  );
}
