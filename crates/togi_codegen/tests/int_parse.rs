//! `Int::parse(s: String) -> Option<Int>`: strict base-10 parsing at
//! runtime — empty, whitespace-only, float and trailing-garbage
//! strings and out-of-safe-range values are `None` (`undefined`);
//! plain integer strings (including negatives and zero) parse.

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

fn compile_and_run(case: &str, source: &str) -> String {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diags = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diags.is_empty(),
    "{case} must compile cleanly, got:\n{}",
    diags
      .iter()
      .map(|d| d.render("main.tg", source))
      .collect::<Vec<_>>()
      .join("\n")
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted
    .code
    .unwrap_or_else(|| panic!("{case} must emit code"));
  let dir = env::temp_dir().join(format!("togi-int-parse-{case}-{}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  let js_path = dir.join("main.js");
  fs::write(&js_path, &code).unwrap();
  let output = Command::new(node_path()).arg(&js_path).output().unwrap();
  assert!(
    output.status.success(),
    "{case}: node must run the emitted JavaScript, stderr:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8(output.stdout).expect("node stdout is UTF-8")
}

#[test]
fn int_parse_accepts_plain_integers() {
  let stdout = compile_and_run(
    "accepts",
    "console.log(Int::parse('-42').unwrapOr(0))\n\
     console.log(Int::parse('0').unwrapOr(9))\n\
     console.log(Int::parse('-0').unwrapOr(9))\n\
     console.log(Int::parse('123').unwrapOr(9))\n\
     console.log(Int::parse('9007199254740991').unwrapOr(9))\n",
  );
  // `-0` parses (the pattern allows the sign) and round-trips as
  // `-0`.
  assert_eq!(stdout.trim(), "-42\n0\n-0\n123\n9007199254740991");
}

#[test]
fn int_parse_rejects_non_integers() {
  let stdout = compile_and_run(
    "rejects",
    "console.log(Int::parse('').unwrapOr(-1))\n\
     console.log(Int::parse('  ').unwrapOr(-1))\n\
     console.log(Int::parse(' 12').unwrapOr(-1))\n\
     console.log(Int::parse('12 ').unwrapOr(-1))\n\
     console.log(Int::parse('1.5').unwrapOr(-1))\n\
     console.log(Int::parse('12px').unwrapOr(-1))\n\
     console.log(Int::parse('-').unwrapOr(-1))\n\
     console.log(Int::parse('+1').unwrapOr(-1))\n\
     console.log(Int::parse('-9007199254740992').unwrapOr(-1))\n\
     console.log(Int::parse('9007199254740993').unwrapOr(-1))\n",
  );
  // A leading `+` is not in the pattern (only `-`), and
  // `-9007199254740992` is outside the safe-integer range.
  assert_eq!(stdout.trim(), "-1\n-1\n-1\n-1\n-1\n-1\n-1\n-1\n-1\n-1");
}

#[test]
fn int_parse_evaluates_its_argument_once() {
  // A call argument with an observable side effect runs exactly once.
  let stdout = compile_and_run(
    "once",
    "fn read() -> String {\n  console.log('read')\n  '7'\n}\n\
     console.log(Int::parse(read()).unwrapOr(-1))\n",
  );
  assert_eq!(stdout.trim(), "read\n7");
}
