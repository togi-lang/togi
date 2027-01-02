//! Runtime contract assertions (ADR-0029): `#[requires(...)]` throws
//! at entry and `#[ensures(...)]` at every return when violated.

use std::{
  io::Write as _,
  process::{Command, Stdio},
};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn emit(source: &str) -> String {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render("main.tg", source))
      .collect::<String>()
  );
  togi_codegen::emit_js(&db, package, file)
    .code
    .expect("a clean module emits code")
}

/// Runs `code` (plus `script`) with node as an ES module and returns
/// its stdout.
fn run(code: &str, script: &str) -> String {
  let mut child = Command::new("node")
    .args(["--input-type=module", "-"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .expect("node is on PATH");
  let mut input = child.stdin.take().expect("stdin");
  let payload = format!("{code}\n{script}\n");
  let writer = std::thread::spawn(move || {
    let _ = input.write_all(payload.as_bytes());
  });
  let output = child.wait_with_output().expect("run node");
  let _ = writer.join();
  assert!(
    output.status.success(),
    "node failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8_lossy(&output.stdout).into_owned()
}

const CONTRACTED: &str = "#[requires(valid: x > 0)]\n\
                          #[ensures(hit: result > x)]\n\
                          export fn bump(x: Int) -> Int = x + 1\n\
                          #[requires(x > 0)]\n\
                          #[ensures(result > 0)]\n\
                          export fn positive(x: Int) -> Int = x\n";

#[test]
fn passing_contracts_run() {
  let code = emit(CONTRACTED);
  let out = run(&code, "console.log(bump(2)); console.log(positive(3))");
  assert_eq!(out, "3\n3\n");
}

#[test]
fn violated_requires_throws_with_clause_name() {
  let code = emit(CONTRACTED);
  let out = run(
    &code,
    "try { bump(-1); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("contract violation: requires"), "{out}");
  assert!(out.contains("valid"), "{out}");
  assert!(out.contains("bump"), "{out}");
}

#[test]
fn violated_ensures_throws_on_early_return() {
  let source = "#[ensures(hit: result > 0)]\n\
                export fn early(x: Int) -> Int {\n\
                  if x < 0 {\n\
                    return x\n\
                  }\n\
                  x\n\
                }\n";
  let code = emit(source);
  let out = run(
    &code,
    "try { early(-2); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("contract violation: ensures"), "{out}");
  assert!(out.contains("hit"), "{out}");
  assert!(out.contains("early"), "{out}");
  // The passing path still returns normally.
  let out = run(&code, "console.log(early(5))");
  assert_eq!(out, "5\n");
}

const LOOP_INVARIANT: &str = r"export fn sum(n: Int) -> Int {
  let mut i = 0
  let mut s = 0
  #[invariant(i <= n)]
  while i < n {
    i = i + 1
    s = s + i
  }
  s
}
";

#[test]
fn holding_loop_invariant_runs() {
  let code = emit(LOOP_INVARIANT);
  assert!(code.contains("contract violation: invariant"), "{code}");
  let out = run(&code, "console.log(sum(4))");
  assert_eq!(out, "10\n");
}

#[test]
fn loop_invariant_violated_at_entry_throws() {
  // `s < 0` is a counterexample invariant (false at entry, `s == 0`):
  // covered by an emitted guard like a counterexample `ensures`.
  let source = LOOP_INVARIANT.replace("i <= n", "s < 0");
  let code = emit(&source);
  let out = run(
    &code,
    "try { sum(3); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("contract violation: invariant"), "{out}");
  assert!(out.contains("s < 0"), "{out}");
  assert!(out.contains("sum"), "{out}");
}

#[test]
fn loop_invariant_violated_mid_loop_throws() {
  let source = r"export fn count() -> Int {
  let mut i = 0
  #[invariant(i <= 2)]
  while i < 10 {
    i = i + 1
  }
  i
}
";
  let code = emit(source);
  let out = run(
    &code,
    "try { count(); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("contract violation: invariant"), "{out}");
  assert!(out.contains("i <= 2"), "{out}");
}

#[test]
fn never_entered_loop_invariant_still_checked_at_entry() {
  // Head checks run before the first condition evaluation: a loop
  // whose condition is already false still asserts its invariant.
  let source = r"export fn idle() -> Int {
  let mut i = 10
  #[invariant(i < 5)]
  while i < 5 {
    i = i + 1
  }
  i
}
";
  let code = emit(source);
  let out = run(
    &code,
    "try { console.log(idle()) } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("contract violation: invariant"), "{out}");
  assert!(out.contains("i < 5"), "{out}");
}

#[test]
fn second_loop_invariant_is_named() {
  let source = LOOP_INVARIANT.replace(
    "#[invariant(i <= n)]",
    "#[invariant(i >= 0)]\n  #[invariant(s < 0)]",
  );
  let code = emit(&source);
  let out = run(
    &code,
    "try { sum(2); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("s < 0"), "{out}");
}

#[test]
fn loop_without_invariant_has_no_check_code() {
  let source = LOOP_INVARIANT.replace("  #[invariant(i <= n)]\n", "");
  let code = emit(&source);
  assert!(!code.contains("contract violation"), "{code}");
}

#[test]
fn while_let_loop_invariant_throws() {
  let source = r"export fn probe() -> Int {
  let mut n = 0
  #[invariant(n == 0)]
  while let Some(x) = Some(1) {
    n = x
  }
  n
}
";
  let code = emit(source);
  let out = run(
    &code,
    "try { probe(); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("contract violation: invariant"), "{out}");
  assert!(out.contains("n == 0"), "{out}");
}

#[test]
fn newtype_struct_invariant_on_zero_field() {
  // `self.0` in an invariant on a one-field newtype is the payload
  // itself, never `_t[0]`.
  let source = "#[invariant(self.0 > 0)]\nstruct Pos(Int)\nlet p = Pos(5)\nconsole.log(p.0)\n";
  let code = emit(source);
  let out = run(&code, "");
  assert_eq!(out, "5\n");
  let source = "#[invariant(self.0 > 0)]\nstruct Pos(Int)\nfn makePos(n: Int) -> Pos = Pos(n)\n";
  let code = emit(source);
  let out = run(
    &code,
    "try { makePos(0); console.log('no-throw') } catch (e) { console.log(e.message) }",
  );
  assert!(out.contains("contract violation: invariant"), "{out}");
  assert!(out.contains("self.0 > 0"), "{out}");
}

#[test]
fn no_contracts_no_check_code() {
  let code = emit("export fn plain(x: Int) -> Int = x + 1\n");
  assert!(!code.contains("contract violation"), "{code}");
}
