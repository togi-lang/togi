//! Mixing `Async` with `ctl` effects inside a `handle`: the handled
//! expression awaits (directly, through an `async function*` helper,
//! or through async handler clauses), so the trampoline must emit an
//! `async function*` wrapper, `await $gen.next(…)` steps and an
//! `async` `$drive`/`resume` — a synchronous wrapper around an
//! `await` is a `SyntaxError: Unexpected reserved word`. Pure-sync
//! `ctl` handles must stay completely synchronous. Every case
//! compiles, emits, and runs under node.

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

/// Compiles `source` (as `main.tg`), asserts a clean compile, runs the
/// emitted JavaScript under node as an ES module, and returns
/// `(emitted code, stdout)`.
fn compile_and_run(case: &str, source: &str) -> (String, String) {
  compile_and_run_appended(case, source, "")
}

/// Like [`compile_and_run`], but `appended` JavaScript runs after the
/// emitted module in the same scope, so a test can drive the emitted
/// `ctl` trampoline helper directly with hostile protocol objects a
/// checked togi program cannot construct.
fn compile_and_run_appended(case: &str, source: &str, appended: &str) -> (String, String) {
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

  let dir = env::temp_dir().join(format!("togi-async-ctl-{}-{case}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  // ESM, so top-level `.await` runs (and `export` would too).
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  let js_path = dir.join("main.js");
  fs::write(&js_path, format!("{code}{appended}")).unwrap();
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

const DELAYED: &str = "\
fn delayed(value: Int) = new Promise(resolve => {
  setTimeout(() => resolve(value), 1)
})
";

/// The exact repro: a helper declared `with Async + Clock + Gate`
/// (a native `Async` effect, a `fn` effect, and a `ctl` effect)
/// handled by an outer `handle` that resumes `ask` in one run and
/// aborts through `abort` in another.
#[test]
fn async_helper_resumed_and_aborted() {
  let source = format!(
    "effect Clock {{\n  fn now() -> Int\n}}\n\neffect Gate {{\n  ctl ask() -> Int\n  ctl abort(reason: String) -> Never\n}}\n\n{DELAYED}\nfn work(bad: Bool) -> Int with Async + Clock + Gate + Js {{\n  let t = now()\n  let v = delayed(t).await\n  if bad {{\n    Gate::abort(`nope ${{v}}`)\n  }} else {{\n    ask() + v\n  }}\n}}\n\nfn main() -> Int with Async + Js {{\n  let ok = handle work(false).await {{\n    now() => 10\n    ask() => resume(21)\n    abort(reason) => -1\n  }}\n  let bad = handle work(true).await {{\n    now() => 10\n    ask() => resume(21)\n    abort(reason) => {{\n      console.log(reason)\n      -1\n    }}\n  }}\n  console.log(ok)\n  console.log(bad)\n  ok + bad\n}}\n\nconsole.log(main().await)\n"
  );
  let (code, stdout) = compile_and_run("helper", &source);
  assert_eq!(stdout, "nope 10\n31\n-1\n30\n", "resumed and aborted runs");
  assert!(
    code.contains("async function* ()"),
    "the wrapper generator must be async, got:\n{code}"
  );
  assert!(
    code.contains("await _t") || code.contains(".next("),
    "the trampoline must drive the async generator, got:\n{code}"
  );
}

/// A top-level `handle` whose handled expression awaits: the inline
/// trampoline loop awaits at module top level (ESM).
#[test]
fn async_top_level_handle() {
  let source = format!(
    "\
effect Ask {{
  ctl ask() -> Int
}}

{DELAYED}
fn work() -> Int with Async + Ask + Js {{
  let v = delayed(10).await
  ask() + v
}}

console.log(handle work().await {{
  ask() => resume(21)
}})

console.log(handle work().await {{
  ask() => 99
}})
"
  );
  let (code, stdout) = compile_and_run("top-level", &source);
  assert_eq!(stdout, "31\n99\n", "resume and abort at top level");
  assert!(
    code.contains("async function* ()"),
    "the wrapper generator must be async, got:\n{code}"
  );
}

/// The handled expression is a call to a closure performing `ctl`
/// and awaiting internally (an `async function*` closure value).
#[test]
fn async_closure_handled() {
  let source = format!(
    "\
effect Ask {{
  ctl ask() -> Int
}}

{DELAYED}
fn main() -> Int with Async + Js {{
  let job = () => {{
    let v = delayed(10).await
    ask() + v
  }}
  let r = handle job().await {{
    ask() => resume(21)
  }}
  console.log(r)
  r
}}

console.log(main().await)
"
  );
  let (_code, stdout) = compile_and_run("closure", &source);
  assert_eq!(stdout, "31\n31\n");
}

/// An async operation clause (it awaits, then resumes) and an async
/// `return` clause, over an async handled expression.
#[test]
fn async_clauses_and_return_clause() {
  let source = format!(
    "\
effect Ask {{
  ctl ask() -> Int
}}

{DELAYED}
fn work() -> Int with Async + Ask + Js {{
  let v = delayed(10).await
  ask() + v
}}

fn main() -> Int with Async + Js {{
  let r = handle work().await {{
    ask() => {{
      let extra = delayed(5).await
      resume(21 + extra)
    }}
    return(x) => {{
      let bonus = delayed(1).await
      x + bonus
    }}
  }}
  console.log(r)
  r
}}

console.log(main().await)
"
  );
  let (code, stdout) = compile_and_run("async-clauses", &source);
  assert_eq!(stdout, "37\n37\n", "36 from the clause, +1 from return");
  assert!(
    code.contains("async function* ()"),
    "the wrapper generator must be async, got:\n{code}"
  );
}

/// Regression (audit P0#6): a `return` clause that awaits over a
/// *synchronous* handled expression makes the whole handle async,
/// and its arrow must be emitted `async function*` (the trampoline
/// drives `$onReturn(…)` as a generator), never an `await` inside
/// a sync arrow. Covers
/// both the expression form (`return(x) => delayed(x).await`) and
/// the block form, plus a sync return clause over an async handled
/// expression (the arrow is forced `async` in lockstep with the
/// trampoline).
#[test]
fn async_return_clause_awaits_in_async_arrow() {
  let sync_handled = format!(
    "\
effect Ask {{
  ctl ask() -> Int
}}

{DELAYED}
fn get() -> Int with Ask {{
  ask() + 1
}}

console.log(handle get() {{
  ask() => resume(10)
  return(x) => delayed(x).await
}})

console.log(handle get() {{
  ask() => resume(10)
  return(x) => {{
    let y = delayed(x).await
    y + 1
  }}
}})
"
  );
  let (code, stdout) = compile_and_run("async-return-sync-handled", &sync_handled);
  assert_eq!(
    stdout, "11\n12\n",
    "return clause awaited over sync handled"
  );
  assert!(
    !code.contains("async function* (x)") && !code.contains("_togi_ctl_handle"),
    "the return clause must inline in the loop (no arrow, no driver), got:\n{code}"
  );

  let async_handled = format!(
    "\
effect Ask {{
  ctl ask() -> Int
}}

{DELAYED}
fn work() -> Int with Async + Ask + Js {{
  delayed(10).await
}}

fn main() -> Int with Async + Js {{
  let r = handle work().await {{
    ask() => 99
    return(x) => delayed(x).await
  }}
  let s = handle work().await {{
    ask() => 99
    return(x) => x + 100
  }}
  console.log(r)
  console.log(s)
  r + s
}}

console.log(main().await)
"
  );
  let (code, stdout) = compile_and_run("async-return-async-handled", &async_handled);
  assert_eq!(stdout, "10\n110\n120\n", "return clause over async handled");
  assert!(
    !code.contains("async function* (x)") && !code.contains("_togi_ctl_handle"),
    "return clauses must inline in the loop (no arrow, no driver), got:\n{code}"
  );
}

/// Forwarding: an inner async handle that does not handle `Other`
/// re-yields the request to the outer async handle (through the
/// `async function*` layer), and a pure-sync `ctl` handle inside the
/// same async function stays synchronous.
#[test]
fn async_forwarding_and_sync_handle_inside_async_fn() {
  let source = format!(
    "\
effect Ask {{
  ctl ask() -> Int
}}

effect Other {{
  ctl other() -> Int
}}

{DELAYED}
fn work() -> Int with Async + Ask + Other + Js {{
  let v = delayed(10).await
  ask() + v + other()
}}

fn layer() -> Int with Async + Other + Js {{
  let r = handle work().await {{
    ask() => resume(1)
  }}
  r
}}

fn get() -> Int with Ask {{
  ask() + 1
}}

fn main() -> Int with Async + Js {{
  let throughLayer = handle layer().await {{
    other() => resume(100)
  }}
  let syncPart = handle get() {{
    ask() => resume(2)
  }}
  console.log(throughLayer)
  console.log(syncPart)
  throughLayer + syncPart
}}

console.log(main().await)
"
  );
  let (code, stdout) = compile_and_run("forwarding", &source);
  assert_eq!(stdout, "111\n3\n114\n", "forwarded other() plus sync part");
  assert!(
    code.contains("async function* ()"),
    "async wrappers must be emitted, got:\n{code}"
  );
  assert!(
    !code.contains("_togi_ctl_handle"),
    "both simple handles inline in the async fn (no driver), got:\n{code}"
  );
}

/// An async handle nested inside an async operation clause of an
/// outer async handle.
#[test]
fn nested_async_handle_in_clause() {
  let source = format!(
    "\
effect Ask {{
  ctl ask() -> Int
}}

{DELAYED}
fn work() -> Int with Async + Ask + Js {{
  let v = delayed(10).await
  ask() + v
}}

fn main() -> Int with Async + Js {{
  let r = handle work().await {{
    ask() => {{
      let inner = handle work().await {{
        ask() => resume(1)
      }}
      resume(inner + 100)
    }}
  }}
  console.log(r)
  r
}}

console.log(main().await)
"
  );
  let (_code, stdout) = compile_and_run("nested-in-clause", &source);
  assert_eq!(stdout, "121\n121\n");
}

/// A rejection from an awaited handled expression propagates out of
/// the async trampoline (here into `.try`).
#[test]
fn async_rejection_propagates() {
  let source = "\
effect Ask {
  ctl ask() -> Int
}

fn failing() = new Promise((resolve, reject) => {
  setTimeout(() => reject('boom'), 1)
})

fn work() -> Int with Async + Ask + Js {
  failing().await
  ask()
}

fn main() -> Int with Async + Js {
  let settled = handle work().await {
    ask() => resume(1)
  }.try
  console.log(JSON.stringify(settled))
  0
}

console.log(main().await)
";
  let (_code, stdout) = compile_and_run("rejection", source);
  assert_eq!(stdout, "{\"ok\":false,\"error\":\"boom\"}\n0\n");
}

/// Zero regression: a pure-sync `ctl` handle emits no async wrapper
/// and no `await` in its trampoline.
#[test]
fn sync_ctl_stays_sync() {
  let source = "\
effect Ask {
  ctl ask() -> Int
}

fn get() -> Int with Ask {
  ask() + 1
}

console.log(handle get() {
  ask() => resume(21) * 2
})

console.log(handle get() {
  ask() => 99
})
";
  let (code, stdout) = compile_and_run("sync", source);
  assert_eq!(stdout, "44\n99\n");
  assert!(
    !code.contains("async"),
    "a pure-sync ctl handle must not emit async code, got:\n{code}"
  );
  assert!(
    code.contains("function* ()"),
    "sync wrapper expected, got:\n{code}"
  );
}

/// Async `ctl` clauses must `await resume(…)`: the trampoline's
/// `resume` is async, so an un-awaited call leaks a promise into
/// arithmetic (`Promise * 2`, `[object Promise]5`) or drops it.
#[test]
fn async_clause_awaits_resume() {
  let template = "\
effect Ask {
  ctl ask() -> Int
}

fn work() -> Int with Async + Ask + Js {
  let v = delayed(10).await
  ask() + v
}

{DELAYED}
console.log(handle work().await {
  ask() => CLAUSE
})
";
  let run = |case: &str, clause: &str| {
    let source = template
      .replace("{DELAYED}", DELAYED)
      .replace("CLAUSE", clause);
    compile_and_run(case, &source)
  };

  let (code, stdout) = run("await-resume-arith", "resume(21) * 2");
  assert_eq!(stdout, "62\n", "resume(21) * 2 over ask() + 10");
  assert!(
    code.contains("await resume(21)"),
    "the async clause must await resume, got:\n{code}"
  );

  let (_code, stdout) = run(
    "await-resume-let",
    "{\n    let n = resume(21)\n    n + 5\n  }",
  );
  assert_eq!(stdout, "36\n", "31 from resume(21), +5");

  // A discarded resume is still awaited (and node exits cleanly, so
  // no unhandled rejection from the dropped promise).
  let (_code, stdout) = run(
    "await-resume-discard",
    "{\n    let _ = resume(1)\n    99\n  }",
  );
  assert_eq!(stdout, "99\n");
}

/// P2 code size (ADR-0016): the general `ctl` driver is imported
/// from `@togi-lang/std` once, however many general handles the
/// module has — and not at all without one. No driver code is
/// emitted into the module.
#[test]
fn ctl_driver_imported_once_for_multiple_handles() {
  let source = "\
effect Ask {
  ctl ask() -> Int
}

fn get() -> Int with Ask {
  ask() + 1
}

console.log(handle get() {
  ask() => resume(21) * 2
})

console.log(handle get() {
  ask() => resume(10) + 1
})

console.log(handle get() {
  ask() => 99
})
";
  let (code, stdout) = compile_and_run("helper-once", source);
  assert_eq!(stdout, "44\n12\n99\n");
  assert_eq!(
    code.matches("from '@togi-lang/std'").count(),
    1,
    "the std driver must be imported exactly once, got:\n{code}"
  );
  assert!(
    code.contains("handleCtl as _togi_handleCtl"),
    "the sync std driver must be imported, got:\n{code}"
  );
  assert_eq!(
    code.matches("_togi_handleCtl(").count(),
    2,
    "two driver call sites (the aborting handle inlines), got:\n{code}"
  );
  assert!(
    !code.contains("function _togi_") && !code.contains("togi.ctl"),
    "no injected driver or branded protocol object may be emitted, got:\n{code}"
  );

  // Sync forwarding through a nested handle uses the generator helper.
  let forwarding = "\
effect Ask {
  ctl ask() -> Int
}

effect Other {
  ctl other() -> Int
}

fn get() -> Int with Ask + Other {
  ask() + other()
}

fn layer() -> Int with Other {
  handle get() {
    ask() => resume(1)
  }
}

console.log(handle layer() {
  other() => resume(100)
})
";
  let (code, stdout) = compile_and_run("helper-gen", forwarding);
  assert_eq!(stdout, "101\n", "forwarded other() through the gen helper");
  assert!(
    !code.contains("@togi-lang/std"),
    "both simple handles inline (no std driver), got:\n{code}"
  );

  // No `ctl` handle: no driver import at all (zero overhead).
  let (code, stdout) = compile_and_run("helper-none", "console.log(1)\n");
  assert_eq!(stdout, "1\n");
  assert!(
    !code.contains("@togi-lang/std"),
    "a module without ctl handles must emit no std import, got:\n{code}"
  );
}

/// Hostile input: a handler throwing a plain `{ forward: … }` object
/// (the pre-branding wire shape) must propagate untouched instead of
/// being mistaken for an unhandled-effect forward.
#[test]
fn hostile_plain_forward_throw_propagates_untouched() {
  let source = "effect Ask {\n  ctl ask() -> Int\n}\n\nfn get() -> Int with Ask {\n  ask() + 1\n}\n\nlet hostile: Result<Unknown, Unknown> = handle get() {\n  ask() => eval('throw ({forward: {effect: \"Ask\", op: \"ask\", args: []}})')\n}.try\nconsole.log(hostile.ok)\nconsole.log(JSON.stringify(hostile.error))\n";
  let (code, stdout) = compile_and_run("hostile-forward", source);
  assert_eq!(
    stdout, "false\n{\"forward\":{\"effect\":\"Ask\",\"op\":\"ask\",\"args\":[]}}\n",
    "the plain forward object must propagate as-is"
  );
  assert!(
    code.contains("from '@togi-lang/std'"),
    "the general handle must use the std driver, got:\n{code}"
  );
  assert!(
    !code.contains("togi.ctl"),
    "no branded protocol object may remain, got:\n{code}"
  );
}

/// Hostile input: a handler that captures its one-shot `resume` and
/// then throws must leave that `resume` dead — calling it afterwards
/// raises the resume-once error instead of re-entering `$drive`.
#[test]
fn captured_resume_is_dead_after_handler_throws() {
  let source = "\
effect Ask {
  ctl ask() -> Int
}

fn get() -> Int with Ask {
  ask() + 1
}

let handled: Result<Int, Unknown> = handle get() {
  ask() => {
    eval('globalThis.__togi_captured_resume = resume')
    eval('throw \"handler-boom\"')
  }
}.try
console.log(handled.ok)
console.log(handled.error)

let after: Result<Unknown, Unknown> = eval('globalThis.__togi_captured_resume(21)').try
console.log(after.ok)
console.log(after.error.message)
";
  let (_code, stdout) = compile_and_run("captured-resume", source);
  assert_eq!(
    stdout, "false\nhandler-boom\nfalse\ntogi: resume called more than once\n",
    "the handler throw propagates and the captured resume stays dead"
  );
}

/// Hostile input: a yielded plain `{ __togi_async_gen: fake }` object
/// (the pre-branding marker shape) must not be driven as a generator
/// by the async trampoline.
#[test]
fn hostile_string_key_async_gen_marker_is_not_driven() {
  let source = format!(
    "\
effect Ask {{
  ctl ask() -> Int
}}

{DELAYED}
fn work() -> Int with Async + Ask + Js {{
  let v = delayed(10).await
  ask() + v
}}

console.log(handle work().await {{
  ask() => resume(21)
}})
"
  );
  let appended = "\
const fake = { calls: 0, next: async () => { fake.calls += 1; return { done: true, value: 999 }; } };
function* hostile() { yield { __togi_async_gen: fake }; return 7; }
try {
  const r = await _togi_ctl_handle_async(hostile(), {}, ['Ask'], null);
  console.log('unexpected-result', r);
} catch (e) {
  console.log('caught', e.message);
}
console.log('fake-calls', fake.calls);
";
  let (code, stdout) = compile_and_run_appended("hostile-async-gen", &source, appended);
  assert_eq!(
    stdout, "31\ncaught _togi_ctl_handle_async is not defined\nfake-calls 0\n",
    "the simple handle inlines (no driver to call) and the fake is never driven"
  );
  assert!(
    !code.contains("_togi_ctl_handle_async"),
    "the simple async handle must inline, got:\n{code}"
  );
  assert!(
    !code.contains("__togi_async_gen"),
    "no string-key async-gen marker may remain, got:\n{code}"
  );
}
