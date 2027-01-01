//! `togi check` end-to-end: diagnostics-only checking of a single file
//! (its relative imports included), exit codes, and the `--types` dump.

use std::{
  env,
  fs,
  path::{Path, PathBuf},
  process::Command,
};

fn bin() -> PathBuf {
  PathBuf::from(env!("CARGO_BIN_EXE_togi"))
}

fn root(name: &str) -> PathBuf {
  let dir = env::temp_dir().join(format!("togi-cli-check-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  dir
}

fn write(root: &Path, rel: &str, text: &str) {
  let path = root.join(rel);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

fn run(dir: &Path, args: &[&str]) -> (i32, String, String) {
  let mut command = Command::new(bin());
  command.arg("check");
  for arg in args {
    if *arg == "--types" || *arg == "--json" {
      command.arg(arg);
    } else {
      command.arg(dir.join(arg));
    }
  }
  let output = command.output().unwrap();
  (
    output.status.code().unwrap_or(-1),
    String::from_utf8_lossy(&output.stdout).into_owned(),
    String::from_utf8_lossy(&output.stderr).into_owned(),
  )
}

#[test]
fn check_clean_file_passes() {
  let dir = root("clean");
  write(
    &dir,
    "main.tg",
    "fn add(a: Int, b: Int) -> Int = a + b\n\nconsole.log(add(20, 22))\n",
  );
  let (status, stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(status, 0, "clean check must pass: {stdout}\n{stderr}");
  assert!(stdout.is_empty(), "no --types, no stdout: {stdout}");
  assert!(stderr.is_empty(), "no diagnostics: {stderr}");
}

#[test]
fn check_no_std_rejects_std_effects_and_imports() {
  let dir = root("nostd-effects");
  write(
    &dir,
    "app/package.json",
    "{\"name\":\"app\",\"togi\":{\"noStd\":true}}\n",
  );
  // Idiomatic std-effect use (no `@togi-lang/std` import) is gated.
  write(
    &dir,
    "app/src/main.tg",
    "export fn roll() -> Int with Random = randomInt(0, 100)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 1, "noStd + Random must fail: {stderr}");
  assert!(
    stderr.contains("togi/no-std") && stderr.contains("`Random`"),
    "stderr must name Random under togi/no-std: {stderr}"
  );

  // The specifier gate still fires.
  write(
    &dir,
    "app/src/main.tg",
    "import { something } from '@togi-lang/std'\n\nexport fn one() -> Int = 1\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 1, "noStd + std import must fail: {stderr}");
  assert!(
    stderr.contains("togi/no-std") && stderr.contains("@togi-lang/std"),
    "stderr must name the std import: {stderr}"
  );

  // A user effect named `Random` shadows the std one: not gated.
  write(
    &dir,
    "app/src/main.tg",
    "effect Random { fn randomInt(low: Int, high: Int) -> Int }\n\
     export fn roll() -> Int with Random = randomInt(0, 100)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 0, "shadowed Random must pass: {stderr}");

  // The std-mode twin (no `noStd`) checks cleanly.
  write(&dir, "app/package.json", "{\"name\":\"app\"}\n");
  write(
    &dir,
    "app/src/main.tg",
    "export fn roll() -> Int with Random = randomInt(0, 100)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 0, "without noStd, Random must pass: {stderr}");
}

#[test]
fn check_no_std_shadow_requires_imported_effect() {
  let dir = root("nostd-shadow-precision");
  write(
    &dir,
    "app/package.json",
    "{\"name\":\"app\",\"togi\":{\"noStd\":true}}\n",
  );
  // An ordinary `fn` named `Random` imported from a togi module is
  // not an effect import: the genuine prelude `with Random` is
  // still gated under noStd.
  write(&dir, "app/src/rand.tg", "export fn Random() -> Int = 1\n");
  write(
    &dir,
    "app/src/main.tg",
    "import { Random } from './rand.tg'\n\
     export fn roll() -> Int with Random = randomInt(0, 100)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 1, "ordinary-fn Random must not shadow: {stderr}");
  assert!(
    stderr.contains("togi/no-std") && stderr.contains("`Random`"),
    "stderr must name Random under togi/no-std: {stderr}"
  );

  // An imported *effect* named `Random` does shadow the prelude:
  // not gated.
  write(
    &dir,
    "app/src/eff.tg",
    "export effect Random { fn randomInt(low: Int, high: Int) -> Int }\n",
  );
  write(
    &dir,
    "app/src/main.tg",
    "import { Random } from './eff.tg'\n\
     export fn roll() -> Int with Random = randomInt(0, 100)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 0, "imported-effect Random must shadow: {stderr}");
}

#[test]
fn check_reports_type_mismatch() {
  let dir = root("mismatch");
  write(
    &dir,
    "main.tg",
    "fn add(a: Int, b: Int) -> String = a + b\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(status, 1, "a type mismatch must exit 1: {stderr}");
  assert!(
    stderr.contains("togi/type-mismatch") && stderr.contains("expected String, found Int"),
    "stderr must name the mismatch: {stderr}"
  );
}

#[test]
fn check_math_max_ok_and_bad_argument() {
  let dir = root("ext-math");
  write(
    &dir,
    "main.tg",
    "fn best() -> Number = Math.max(1, 2)\n\nconsole.log(best())\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(
    status, 0,
    "Math.max(1, 2) must pass shadow checking: {stderr}"
  );

  write(&dir, "bad.tg", "fn best() -> Number = Math.max('bad')\n");
  let (status, _stdout, stderr) = run(&dir, &["bad.tg"]);
  assert_eq!(
    status, 1,
    "Math.max('bad') must fail shadow checking: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );
  assert!(
    stderr.contains("Math.max('bad')"),
    "the diagnostic frame must show the offending call: {stderr}"
  );
}

#[test]
fn check_new_url_ok_and_bad_argument() {
  let dir = root("ext-url");
  write(
    &dir,
    "main.tg",
    "let home = new URL('https://example.com')\nconsole.log(home)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(
    status, 0,
    "new URL(string) must pass shadow checking: {stderr}"
  );

  write(&dir, "bad.tg", "let home = new URL(123)\n");
  let (status, _stdout, stderr) = run(&dir, &["bad.tg"]);
  assert_eq!(
    status, 1,
    "new URL(123) must fail shadow checking: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );
  assert!(
    stderr.contains("new URL(123)"),
    "the diagnostic frame must show the offending call: {stderr}"
  );
}

#[test]
fn check_installed_fake_fs_overload_ok_and_bad() {
  let dir = root("ext-fakefs");
  write(
    &dir,
    "node_modules/fake-fs/index.d.ts",
    "export declare function readFile(path: string, encoding: 'utf8'): Promise<string>;\n\
     export declare function readFile(path: string, options: { encoding: 'utf8' }): Promise<string>;\n\
     export declare function readFile(path: string): Promise<Uint8Array>;\n",
  );
  write(
    &dir,
    "main.tg",
    "import { readFile } from 'fake-fs'\n\nfn load() = readFile('a.txt', 'utf8').await\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(
    status, 0,
    "readFile('a.txt', 'utf8') must pass shadow checking: {stderr}"
  );

  write(
    &dir,
    "bad.tg",
    "import { readFile } from 'fake-fs'\n\nfn load() = readFile(123, true).await\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["bad.tg"]);
  assert_eq!(
    status, 1,
    "readFile(123, true) must fail shadow checking: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );
  assert!(
    stderr.contains("readFile(123, true)"),
    "the diagnostic frame must show the offending call: {stderr}"
  );
}

#[test]
fn check_uninstalled_package_is_not_an_error() {
  let dir = root("ext-uninstalled");
  write(
    &dir,
    "main.tg",
    "import { z } from 'zod'\n\nlet schema = z.string()\nconsole.log(schema)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(
    status, 0,
    "an uninstalled package must not produce TS2307 noise: {stderr}"
  );
  assert!(!stderr.contains("TS2307"), "no TS2307 expected: {stderr}");
}

#[test]
fn check_reports_missing_annotation() {
  let dir = root("missing");
  write(
    &dir,
    "main.tg",
    "export fn greet(name: String) = `hi ${name}`\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(status, 1, "a missing return type must exit 1: {stderr}");
  assert!(
    stderr.contains("togi/missing-return-type"),
    "stderr must name the missing return type: {stderr}"
  );
}

#[test]
fn check_types_dumps_signatures_and_bindings() {
  let dir = root("types");
  write(
    &dir,
    "main.tg",
    "fn double(x: Int) = x * 2\n\nlet y: Int = double(21)\n",
  );
  let (status, stdout, stderr) = run(&dir, &["main.tg", "--types"]);
  assert_eq!(status, 0, "clean check must pass: {stdout}\n{stderr}");
  assert!(
    stdout.contains("fn double(x: Int) -> Int"),
    "dump: {stdout}"
  );
  assert!(stdout.contains("let y: Int"), "dump: {stdout}");
}

#[test]
fn check_unreachable_arm_warns_but_passes() {
  let dir = root("unreachable");
  write(
    &dir,
    "main.tg",
    "fn describe(flag: Bool) -> String = match flag {\n  true => 'on'\n  false => 'off'\n  _ => 'other'\n}\n\nconsole.log(describe(true))\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(status, 0, "a warning must not fail check: {stderr}");
  assert!(
    stderr.contains("togi/unreachable-arm"),
    "stderr must name the unreachable arm: {stderr}"
  );
}

#[test]
fn check_non_exhaustive_match_fails() {
  let dir = root("nonexhaustive");
  write(
    &dir,
    "main.tg",
    "enum Shape {\n  Circle { radius: Number },\n  Empty,\n}\n\nfn area(shape: Shape) -> Number = match shape {\n  Circle { radius } => radius\n}\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(status, 1, "a non-exhaustive match must exit 1: {stderr}");
  assert!(
    stderr.contains("togi/non-exhaustive-match")
      && stderr.contains("non-exhaustive match: missing `Empty`"),
    "stderr must name the missing pattern: {stderr}"
  );
}

#[test]
fn check_single_file_sees_imported_modules() {
  let dir = root("imports");
  write(
    &dir,
    "math.tg",
    "export fn add(a: Int, b: Int) -> Int = a + b\n",
  );
  write(
    &dir,
    "main.tg",
    "import { add } from './math.tg'\n\nlet total: String = add(1, 2)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(
    status, 1,
    "the imported call mismatch must exit 1: {stderr}"
  );
  assert!(
    stderr.contains("togi/type-mismatch") && stderr.contains("expected String, found Int"),
    "stderr must name the mismatch through the import: {stderr}"
  );
}

/// Installs `@types/node` under `dir/node_modules`: the workspace's
/// real package when one is installed (found by walking up from
/// this crate), otherwise a minimal fixture declaring the same
/// `node:fs/promises` and `process` shapes.
fn install_types_node(dir: &Path) {
  let mut current: Option<&Path> = Some(Path::new(env!("CARGO_MANIFEST_DIR")));
  while let Some(ancestor) = current {
    let real = ancestor.join("node_modules/@types/node");
    if real.join("index.d.ts").is_file() {
      #[cfg(unix)]
      {
        let link = dir.join("node_modules/@types/node");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        return;
      }
      #[cfg(not(unix))]
      break;
    }
    current = ancestor.parent();
  }
  write(
    dir,
    "node_modules/@types/node/package.json",
    "{\"name\":\"@types/node\",\"types\":\"index.d.ts\"}\n",
  );
  write(
    dir,
    "node_modules/@types/node/index.d.ts",
    "declare module \"node:fs/promises\" {\n\
     \x20 export function readFile(path: string, encoding: string): Promise<string>;\n\
     \x20 export function readFile(path: string): Promise<Uint8Array>;\n\
     }\n\
     declare const process: { exit(code?: number): never };\n",
  );
}

#[test]
fn check_types_node_readfile_and_process() {
  let dir = root("ext-typesnode");
  install_types_node(&dir);

  write(
    &dir,
    "main.tg",
    "import { readFile } from 'node:fs/promises'\n\nfn load() = readFile('a.txt', 'utf8').await\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["main.tg"]);
  assert_eq!(
    status, 0,
    "readFile('a.txt', 'utf8') must pass against @types/node: {stderr}"
  );

  write(
    &dir,
    "bad.tg",
    "import { readFile } from 'node:fs/promises'\n\nfn load() = readFile(123, true).await\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["bad.tg"]);
  assert_eq!(
    status, 1,
    "readFile(123, true) must fail against @types/node: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );
  assert!(
    stderr.contains("readFile(123, true)"),
    "the diagnostic frame must show the offending call: {stderr}"
  );

  // `process` comes from the same `@types/node` inclusion. Note
  // `exit('bad')` is *valid* there (`code?: number | string | null`
  // in current @types/node), so the bad case passes a boolean.
  write(&dir, "proc.tg", "fn stop() = process.exit(0)\n");
  let (status, _stdout, stderr) = run(&dir, &["proc.tg"]);
  assert_eq!(status, 0, "process.exit(0) must pass: {stderr}");

  write(&dir, "procbad.tg", "fn stop() = process.exit(true)\n");
  let (status, _stdout, stderr) = run(&dir, &["procbad.tg"]);
  assert_eq!(
    status, 1,
    "process.exit(true) must fail against @types/node: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );
}

#[test]
fn check_variable_mediated_extern_flows() {
  let dir = root("ext-varmediated");
  write(
    &dir,
    "node_modules/fakez/index.d.ts",
    "export interface Z { string(): { parse(input: string): string } }\n\
     export declare const z: Z;\n",
  );

  // `let m = Math.max; m('bad')`: the local keeps Math.max's real
  // TypeScript type in the shadow file, not `any`.
  write(&dir, "bad.tg", "let m = Math.max\nlet x = m('bad')\n");
  let (status, _stdout, stderr) = run(&dir, &["bad.tg"]);
  assert_eq!(
    status, 1,
    "m('bad') through a variable must fail shadow checking: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );
  assert!(
    stderr.contains("m('bad')"),
    "the diagnostic frame must show the offending call: {stderr}"
  );

  write(
    &dir,
    "ok.tg",
    "let m = Math.max\nlet x = m(1, 2)\nconsole.log(x)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["ok.tg"]);
  assert_eq!(status, 0, "m(1, 2) through a variable must pass: {stderr}");

  // `let s = z.string(); s.parse(123)` against an installed package.
  write(
    &dir,
    "zbad.tg",
    "import { z } from 'fakez'\n\nlet s = z.string()\nlet x = s.parse(123)\nconsole.log(x)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["zbad.tg"]);
  assert_eq!(
    status, 1,
    "s.parse(123) through a variable must fail shadow checking: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );

  write(
    &dir,
    "zok.tg",
    "import { z } from 'fakez'\n\nlet s = z.string()\nlet x = s.parse('ok')\nconsole.log(x)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["zok.tg"]);
  assert_eq!(
    status, 0,
    "s.parse('ok') through a variable must pass: {stderr}"
  );

  // `let u = new URL(…); u.nope` — member access through a variable.
  write(
    &dir,
    "ubad.tg",
    "let u = new URL('https://example.com')\nconsole.log(u.nope)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["ubad.tg"]);
  assert_eq!(
    status, 1,
    "u.nope through a variable must fail shadow checking: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );
}

#[test]
fn check_extern_return_and_assignment_boundaries() {
  let dir = root("ext-boundary");

  // Annotated let: Math.max returns number, not string.
  write(
    &dir,
    "letbad.tg",
    "let s: String = Math.max(1, 2)\nconsole.log(s)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["letbad.tg"]);
  assert_eq!(
    status, 1,
    "let s: String = Math.max(1, 2) must fail the boundary check: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );
  assert!(
    stderr.contains("TS2322"),
    "stderr must show the TS2322 assignment error: {stderr}"
  );

  write(
    &dir,
    "letok.tg",
    "let n: Number = Math.max(1, 2)\nconsole.log(n)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["letok.tg"]);
  assert_eq!(
    status, 0,
    "let n: Number = Math.max(1, 2) must pass: {stderr}"
  );

  // Declared return type.
  write(&dir, "retbad.tg", "fn f() -> String = Math.max(1, 2)\n");
  let (status, _stdout, stderr) = run(&dir, &["retbad.tg"]);
  assert_eq!(
    status, 1,
    "-> String returning Math.max must fail the boundary check: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );

  // Togi function parameter.
  write(
    &dir,
    "parambad.tg",
    "fn take(s: String) -> String = s\n\nfn g() -> String = take(Math.max(1, 2))\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["parambad.tg"]);
  assert_eq!(
    status, 1,
    "passing Math.max to a String parameter must fail: {stderr}"
  );
  assert!(
    stderr.contains("togi/extern-type-error"),
    "stderr must name the extern error: {stderr}"
  );

  // `Unknown` accepts anything (and `JSON.parse` is `any` in TS):
  // neither may produce a boundary false positive.
  write(
    &dir,
    "guard.tg",
    "fn f() -> Unknown = JSON.parse('\"hi\"')\n\nlet u: Unknown = Math.max(1, 2)\n\nconsole.log(f())\nconsole.log(u)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["guard.tg"]);
  assert_eq!(
    status, 0,
    "Unknown boundaries and JSON.parse must not false-positive: {stderr}"
  );
}

#[test]
fn check_json_clean_file_prints_empty_array() {
  let dir = root("json-clean");
  write(
    &dir,
    "main.tg",
    "fn add(a: Int, b: Int) -> Int = a + b\n\nconsole.log(add(20, 22))\n",
  );
  let (status, stdout, stderr) = run(&dir, &["main.tg", "--json"]);
  assert_eq!(status, 0, "clean --json check must pass: {stderr}");
  assert_eq!(stdout.trim(), "[]", "--json stdout must be an empty array");
  assert!(stderr.is_empty(), "no diagnostics on stderr: {stderr}");
}

#[test]
fn check_json_error_file_prints_diagnostic_objects() {
  let dir = root("json-err");
  write(&dir, "main.tg", "console.log(nope)\n");
  let (status, stdout, stderr) = run(&dir, &["main.tg", "--json"]);
  assert_eq!(status, 1, "--json check with an error must exit 1");
  assert!(
    stdout.contains("\"code\":\"togi/unresolved-name\""),
    "stdout must carry the diagnostic code: {stdout}"
  );
  assert!(
    stdout.contains("\"severity\":\"error\""),
    "stdout must carry the severity: {stdout}"
  );
  assert!(
    stdout.contains("\"file\":\"main.tg\"")
      && stdout.contains("\"line\":1")
      && stdout.contains("\"column\":")
      && stdout.contains("\"range\":{\"start\":")
      && stdout.contains("\"message\":\""),
    "stdout must carry the sumu lint --json shape: {stdout}"
  );
  assert!(
    !stderr.contains("nope"),
    "diagnostics must not also print to stderr: {stderr}"
  );
}

#[test]
fn check_json_diagnostic_with_fix_carries_fixes_array() {
  let dir = root("json-fix");
  write(&dir, "main.tg", "const x = 1\n");
  let (status, stdout, stderr) = run(&dir, &["main.tg", "--json"]);
  assert_eq!(status, 1, "--json check with a habit fix must exit 1");
  assert!(
    stdout.contains(
      "\"fixes\":[{\"message\":\"replace `const` with `let`\",\"safety\":\"exact\",\
       \"edits\":[{\"start\":0,\"end\":5,\"replacement\":\"let\"}]}]"
    ),
    "stdout must carry the fix with message, safety, and edits: {stdout}"
  );
  assert!(
    !stderr.contains("replace `const`"),
    "diagnostics must not also print to stderr: {stderr}"
  );
}

#[test]
fn check_json_diagnostic_with_related_carries_related_array() {
  let dir = root("json-related");
  write(&dir, "main.tg", "fn a() = 1\nfn a() = 2\n");
  let (status, stdout, _stderr) = run(&dir, &["main.tg", "--json"]);
  assert_eq!(status, 1, "--json check with a duplicate item must exit 1");
  assert!(
    stdout.contains(
      "\"related\":[{\"file\":\"main.tg\",\"message\":\"first defined here\",\
       \"line\":1,\"column\":4,\"range\":{\"start\":3,\"end\":4}}]"
    ),
    "stdout must carry the related location with file, message, line, column, and range: {stdout}"
  );
}

#[test]
fn check_json_missing_effects_fix_is_a_suggestion() {
  let dir = root("json-missing-effects");
  write(
    &dir,
    "main.tg",
    "export fn greet() -> () {\n  console.log('hi')\n}\n",
  );
  let (status, stdout, _stderr) = run(&dir, &["main.tg", "--json"]);
  assert_eq!(status, 1, "--json check with missing effects must exit 1");
  assert!(
    stdout.contains("\"code\":\"togi/missing-effects\""),
    "stdout must carry togi/missing-effects: {stdout}"
  );
  assert!(
    stdout
      .contains("\"fixes\":[{\"message\":\"declare the row `with Js`\",\"safety\":\"suggestion\","),
    "the declare-the-row fix must be a suggestion, not exact: {stdout}"
  );
}

#[test]
fn check_strict_contracts_package_fails_unproven() {
  let dir = root("strictpkg");
  write(
    &dir,
    "strictpkg/package.json",
    "{\"name\":\"strictpkg\",\"togi\":{\"strictContracts\":true}}\n",
  );
  write(
    &dir,
    "strictpkg/src/m.tg",
    "#[requires(n >= 0)]\n#[ensures(result >= 0)]\nexport fn f(n: Int) -> Int = n - 1\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["strictpkg"]);
  assert_eq!(status, 1, "strictContracts must fail unproven: {stderr}");
  assert!(
    stderr.contains("togi/unproven-contract")
      && stderr.contains("unproven")
      && stderr.contains("strictContracts"),
    "stderr must name the unproven obligation and strict mode: {stderr}"
  );

  // The same package without the flag checks cleanly.
  write(&dir, "strictpkg/package.json", "{\"name\":\"strictpkg\"}\n");
  let (status, _stdout, stderr) = run(&dir, &["strictpkg"]);
  assert_eq!(
    status, 0,
    "without strictContracts the package passes: {stderr}"
  );
}

#[test]
fn check_pure_extern_annotation_and_config_need_no_js() {
  // ADR-0016 purity sources 2+3 (ACS 41): an annotated or configured
  // pure extern call needs no `with Js`; the unannotated twin does.
  let dir = root("pure-extern");
  let dep = |name: &str, dts: &str, js: &str, extra: &str| {
    write(
      &dir,
      &format!("node_modules/{name}/package.json"),
      &format!(
        "{{\"name\":\"{name}\",\"type\":\"module\",\
         \"exports\":{{\".\":{{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}}\
         {extra}}}\n"
      ),
    );
    write(&dir, &format!("node_modules/{name}/index.d.ts"), dts);
    write(&dir, &format!("node_modules/{name}/index.js"), js);
  };
  dep(
    "puredep",
    "export declare function pureAdd(a: number, b: number): number\n",
    "/* @__NO_SIDE_EFFECTS__ */\nexport function pureAdd(a, b) { return a + b }\n",
    "",
  );
  dep(
    "cfgdep",
    "export declare function cfgPure(a: number, b: number): number\n",
    "export function cfgPure(a, b) { return a + b }\n",
    ",\"togi\":{\"pureFunctions\":[\"cfgPure\"]}",
  );
  dep(
    "rawdep",
    "export declare function rawAdd(a: number, b: number): number\n",
    "export function rawAdd(a, b) { return a + b }\n",
    "",
  );
  write(
    &dir,
    "app/src/m.tg",
    "import { pureAdd } from 'puredep'\n\
     import { cfgPure } from 'cfgdep'\n\
     import { rawAdd } from 'rawdep'\n\
     export fn goodAnnotated() -> Number = pureAdd(1, 2)\n\
     export fn goodConfigured() -> Number = cfgPure(1, 2)\n\
     export fn badRaw() -> Int = rawAdd(1, 2)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 1, "the unannotated twin must still fail: {stderr}");
  assert!(
    stderr.contains("exported function `badRaw` performs effects Js"),
    "only badRaw may draw the missing-effects error: {stderr}"
  );
  assert!(
    !stderr.contains("exported function `goodAnnotated`")
      && !stderr.contains("exported function `goodConfigured`"),
    "annotated/configured pure calls must not demand Js: {stderr}"
  );

  // Without the unannotated twin the package checks cleanly.
  write(
    &dir,
    "app/src/m.tg",
    "import { pureAdd } from 'puredep'\n\
     import { cfgPure } from 'cfgdep'\n\
     export fn goodAnnotated() -> Number = pureAdd(1, 2)\n\
     export fn goodConfigured() -> Number = cfgPure(1, 2)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 0, "pure twins must check effect-free: {stderr}");
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one end-to-end scenario covering all five purity regressions"
)]
fn check_pure_extern_annotations_are_lexical_exported_and_selected() {
  // Self-review regressions for pure-extern scanning: a marker in a
  // line comment, an inner-scope/private annotation naming another
  // export, an annotation in an unselected condition file, an
  // annotation on a default-export call, and a bare app-level
  // `pureFunctions` entry must none of them grant purity.
  let dir = root("pure-extern-regressions");
  let dep = |name: &str, dts: &str, js: &str| {
    write(
      &dir,
      &format!("node_modules/{name}/package.json"),
      &format!(
        "{{\"name\":\"{name}\",\"type\":\"module\",\
         \"exports\":{{\".\":{{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}}}}\n"
      ),
    );
    write(&dir, &format!("node_modules/{name}/index.d.ts"), dts);
    write(&dir, &format!("node_modules/{name}/index.js"), js);
  };
  dep(
    "cmtdep",
    "export declare function impureCmt(a: number): number\n",
    "// see @__NO_SIDE_EFFECTS__\n/*h*/ export function impureCmt(a) { return a }\n",
  );
  dep(
    "innerdep",
    "export declare function f(a: number): number\n",
    "export function wrap() { /* @__NO_SIDE_EFFECTS__ */ const f = (a) => a; return f }\n\
     export function f(a) { return a }\n",
  );
  dep(
    "lowdep",
    "export declare function shared(a: number): number\n\
     export declare function okQualified(a: number): number\n",
    "export function shared(a) { return a }\nexport function okQualified(a) { return a }\n",
  );
  dep(
    "defdep",
    "declare function defImpure(a: number): number\nexport default defImpure;\n",
    "function makeImpure(a) { return a }\n\
     /* @__NO_SIDE_EFFECTS__ */ export default makeImpure()\n",
  );
  // The `browser` condition file is not the resolved entry.
  write(
    &dir,
    "node_modules/conddep/package.json",
    "{\"name\":\"conddep\",\"type\":\"module\",\"exports\":{\".\":\
     {\"types\":\"./index.d.ts\",\"browser\":\"./browser.js\",\
     \"import\":\"./node.js\",\"default\":\"./node.js\"}}}\n",
  );
  for (file, text) in [
    (
      "browser.js",
      "/* @__NO_SIDE_EFFECTS__ */ export function sel(a) { return a }\n",
    ),
    ("node.js", "export function sel(a) { return a }\n"),
    (
      "index.d.ts",
      "export declare function sel(a: number): number\n",
    ),
  ] {
    write(&dir, &format!("node_modules/conddep/{file}"), text);
  }
  // App-level list: bare `shared` must not match lowdep's export;
  // the qualified entry still grants `okQualified`.
  write(
    &dir,
    "app/package.json",
    "{\"name\":\"app\",\"togi\":{\"pureFunctions\":[\"shared\",\"lowdep/okQualified\"]}}\n",
  );
  write(
    &dir,
    "app/src/m.tg",
    "import { impureCmt } from 'cmtdep'\n\
     import { f } from 'innerdep'\n\
     import { sel } from 'conddep'\n\
     import defImpure from 'defdep'\n\
     import { shared } from 'lowdep'\n\
     import { okQualified } from 'lowdep'\n\
     export fn badComment() -> Int = impureCmt(1)\n\
     export fn badInner() -> Int = f(1)\n\
     export fn badCond() -> Int = sel(1)\n\
     export fn badDefaultCall() -> Int = defImpure(1)\n\
     export fn badShared() -> Int = shared(1)\n\
     export fn goodQualified() -> Int = okQualified(1)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(
    status, 1,
    "every regression twin must still demand Js: {stderr}"
  );
  for bad in [
    "badComment",
    "badInner",
    "badCond",
    "badDefaultCall",
    "badShared",
  ] {
    assert!(
      stderr.contains(&format!("exported function `{bad}` performs effects Js")),
      "{bad} must demand Js: {stderr}"
    );
  }
  assert!(
    !stderr.contains("exported function `goodQualified`"),
    "the qualified app entry must still grant purity: {stderr}"
  );

  write(
    &dir,
    "app/src/m.tg",
    "import { okQualified } from 'lowdep'\n\
     export fn goodQualified() -> Number = okQualified(1)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(
    status, 0,
    "the qualified twin alone checks cleanly: {stderr}"
  );
}

#[test]
fn check_pure_extern_module_shadow_and_default_local_name_demand_js() {
  // A module-level `let` shadowing an import name disqualifies the
  // import's purity, and the local name of an annotated
  // `export default function NAME` grants no purity to a named
  // export of the same spelling.
  let dir = root("pure-extern-shadow-default-name");
  let dep = |name: &str, dts: &str, js: &str| {
    write(
      &dir,
      &format!("node_modules/{name}/package.json"),
      &format!(
        "{{\"name\":\"{name}\",\"type\":\"module\",\
         \"exports\":{{\".\":{{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}}}}\n"
      ),
    );
    write(&dir, &format!("node_modules/{name}/index.d.ts"), dts);
    write(&dir, &format!("node_modules/{name}/index.js"), js);
  };
  dep(
    "puredep",
    "export declare function pureAdd(a: number, b: number): number\n",
    "/* @__NO_SIDE_EFFECTS__ */\nexport function pureAdd(a, b) { return a + b }\n",
  );
  dep(
    "maindep",
    "export declare function main(a: number): number\n",
    "/* @__NO_SIDE_EFFECTS__ */\nexport default function main(a) { return a }\n\
     function impure(a) { track(); return a }\n\
     export { impure as main }\n",
  );
  write(
    &dir,
    "app/src/m.tg",
    "import { pureAdd } from 'puredep'\n\
     import { main } from 'maindep'\n\
     let pureAdd: Math.Value = console.log\n\
     export fn badShadow() -> Unknown = pureAdd(1, 2)\n\
     export fn badDefaultName() -> Int = main(1)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(
    status, 1,
    "shadowed and default-named calls must demand Js: {stderr}"
  );
  for bad in ["badShadow", "badDefaultName"] {
    assert!(
      stderr.contains(&format!("exported function `{bad}` performs effects Js")),
      "{bad} must demand Js: {stderr}"
    );
  }

  // Without the shadowing `let`, the annotated import stays pure.
  write(
    &dir,
    "app/src/m.tg",
    "import { pureAdd } from 'puredep'\n\
     export fn goodAnnotated() -> Number = pureAdd(1, 2)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 0, "unshadowed pure twin checks cleanly: {stderr}");
}

#[test]
fn check_no_std_library_default_and_explicit_overrides() {
  // ADR-0014: libraries default to noStd, apps to std; the frozen
  // signal is `exports` present and no `bin`, and an explicit
  // `togi.noStd` boolean overrides both ways.
  let dir = root("nostd-defaults");
  let roll = "export fn roll() -> Int with Random = randomInt(0, 100)\n";

  // Library shape, no explicit setting: std use rejected.
  write(
    &dir,
    "lib/package.json",
    "{\"name\":\"lib\",\"exports\":{\".\":\"./index.js\"}}\n",
  );
  write(&dir, "lib/src/m.tg", roll);
  let (status, _stdout, stderr) = run(&dir, &["lib"]);
  assert_eq!(status, 1, "library default must reject Random: {stderr}");
  assert!(
    stderr.contains("togi/no-std") && stderr.contains("`Random`"),
    "stderr must name Random under togi/no-std: {stderr}"
  );

  // Explicit `togi.noStd: false` overrides the library default.
  write(
    &dir,
    "lib/package.json",
    "{\"name\":\"lib\",\"exports\":{},\"togi\":{\"noStd\":false}}\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["lib"]);
  assert_eq!(
    status, 0,
    "explicit noStd:false must pass in a library: {stderr}"
  );

  // App shape (`bin` present), no explicit setting: std allowed.
  write(
    &dir,
    "app/package.json",
    "{\"name\":\"app\",\"bin\":\"./cli.js\",\"exports\":{}}\n",
  );
  write(&dir, "app/src/m.tg", roll);
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 0, "app default must allow Random: {stderr}");

  // Explicit `togi.noStd: true` overrides the app default.
  write(
    &dir,
    "app/package.json",
    "{\"name\":\"app\",\"bin\":\"./cli.js\",\"togi\":{\"noStd\":true}}\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(
    status, 1,
    "explicit noStd:true must reject in an app: {stderr}"
  );
  assert!(
    stderr.contains("togi/no-std"),
    "stderr must name togi/no-std: {stderr}"
  );
}

#[test]
fn check_ctl_driver_handles_need_std_or_inline_resume() {
  // ADR-0016: a `ctl` clause whose paths end in a tail `resume`
  // (or never resume) is an inline loop and needs no std; any other
  // `resume` use needs the general driver from `@togi-lang/std`.
  let dir = root("ctl-driver");
  let head = "effect Ask { ctl ask() -> Int }\n\
              fn comp() -> Int with Ask = ask() + 1\n";
  let tail = format!("{head}console.log(handle comp() {{ ask() => resume(10) }})\n");
  let abort = format!("{head}console.log(handle comp() {{ ask() => 5 }})\n");
  let nontail_src = format!(
    "{head}console.log(handle comp() {{\n  ask() => {{\n    let k = resume(1)\n    k + 1\n  }}\n}})\n"
  );
  let return_resume = format!(
    "{head}fn f() -> Int {{\n  handle comp() {{ ask() => {{ return resume(1) }} }}\n}}\n\
     console.log(f())\n"
  );

  // A library defaults to noStd: tail and aborting clauses pass,
  // a computed-with `resume` is `togi/no-std` at the `resume` use.
  write(
    &dir,
    "lib/package.json",
    "{\"name\":\"lib\",\"exports\":{\".\":\"./index.js\"}}\n",
  );
  write(&dir, "lib/src/main.tg", &tail);
  let (status, _stdout, stderr) = run(&dir, &["lib"]);
  assert_eq!(status, 0, "tail resume must pass under noStd: {stderr}");
  write(&dir, "lib/src/main.tg", &abort);
  let (status, _stdout, stderr) = run(&dir, &["lib"]);
  assert_eq!(status, 0, "aborting clause must pass under noStd: {stderr}");
  write(&dir, "lib/src/main.tg", &nontail_src);
  let (status, stdout, stderr) = run(&dir, &["lib", "--json"]);
  assert_eq!(
    status, 1,
    "non-tail resume must fail under noStd: {stdout}\n{stderr}"
  );
  let at = nontail_src
    .find("resume(1)")
    .expect("resume call in source");
  assert!(
    stdout.contains("togi/no-std")
      && stdout.contains("does more than end in `resume`")
      && stdout.contains(&format!("\"start\":{at}")),
    "--json must name togi/no-std at the resume use: {stdout}"
  );
  write(&dir, "lib/src/main.tg", &return_resume);
  let (status, _stdout, stderr) = run(&dir, &["lib"]);
  assert_eq!(
    status, 0,
    "`return resume(…)` must pass under noStd: {stderr}"
  );

  // The same program in a std app without `@togi-lang/std`
  // installed is an error naming the missing package and the
  // install command; with it installed it passes.
  write(&dir, "app/package.json", "{\"name\":\"app\"}\n");
  write(&dir, "app/src/main.tg", &nontail_src);
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 1, "missing std must fail in a std app: {stderr}");
  assert!(
    stderr.contains("togi/missing-std")
      && stderr.contains("@togi-lang/std")
      && stderr.contains("npm install @togi-lang/std"),
    "stderr must name the missing package and how to install it: {stderr}"
  );
  write(
    &dir,
    "app/node_modules/@togi-lang/std/package.json",
    "{\"name\":\"@togi-lang/std\",\"exports\":{\".\":\"./dist/index.js\"}}\n",
  );
  write(
    &dir,
    "app/node_modules/@togi-lang/std/dist/index.d.ts",
    "export declare const drive: unknown;\n",
  );
  write(&dir, "app/node_modules/@togi-lang/std/dist/index.js", "");
  let (status, _stdout, stderr) = run(&dir, &["app"]);
  assert_eq!(status, 0, "installed std must pass in a std app: {stderr}");
}

#[test]
fn check_escapes_terminal_controls_in_diagnostic_frames() {
  // ESC/OSC/BEL bytes in a string literal on the diagnosed line must
  // never reach the terminal raw (S17 terminal injection): the frame
  // shows visible escapes instead. Asserted at byte level on stderr;
  // piped stderr carries no miette color codes of its own.
  let dir = root("terminal-escapes");
  write(&dir, "main.tg", "let x: Int = '\u{1b}]0;pwned\u{7}'\n");
  let output = Command::new(bin())
    .arg("check")
    .arg(dir.join("main.tg"))
    .output()
    .unwrap();
  assert_eq!(output.status.code(), Some(1));
  assert!(
    !output.stderr.contains(&0x1b),
    "raw ESC byte in stderr: {:?}",
    output.stderr
  );
  assert!(
    !output.stderr.contains(&0x07),
    "raw BEL byte in stderr: {:?}",
    output.stderr
  );
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(
    stderr.contains("\\u{1b}]0;pwned\\u{7}"),
    "frame must show the payload escaped: {stderr}"
  );

  // JSON mode keeps the data raw but JSON-encoded: no raw ESC byte,
  // and the escape is spelled by the JSON encoder.
  let output = Command::new(bin())
    .arg("check")
    .arg(dir.join("main.tg"))
    .arg("--json")
    .output()
    .unwrap();
  assert_eq!(output.status.code(), Some(1));
  assert!(
    !output.stdout.contains(&0x1b),
    "raw ESC byte in JSON stdout: {:?}",
    output.stdout
  );
  let stdout = String::from_utf8_lossy(&output.stdout);
  assert!(
    stdout.starts_with('[') && stdout.contains("togi/"),
    "JSON must carry the diagnostic as data: {stdout}"
  );
}

#[test]
fn check_shows_the_origin_of_a_missing_effect_in_another_file() {
  let dir = root("origin-chain");
  write(
    &dir,
    "format.tg",
    "fn formatMoney(n: Int) -> Int {\n  console.log(n)\n  n\n}\n\nexport { formatMoney }\n",
  );
  write(
    &dir,
    "pricing.tg",
    "import { formatMoney } from './format.tg'\n\n\
     export fn price(n: Int) -> Int = formatMoney(n)\n",
  );
  let (status, _stdout, stderr) = run(&dir, &["pricing.tg"]);
  assert_eq!(status, 1, "{stderr}");
  for frame in [
    "[pricing.tg:3:11]",
    "`Js` propagates here: calls `formatMoney`",
    "Advice:",
    "☞ `Js` originates here: extern call `console.log`",
    "[format.tg:2:3]",
    "2 │   console.log(n)\n",
  ] {
    assert!(stderr.contains(frame), "missing `{frame}` in:\n{stderr}");
  }
  let (status, stdout, _stderr) = run(&dir, &["pricing.tg", "--json"]);
  assert_eq!(status, 1, "{stdout}");
  assert!(
    stdout.contains("\"safety\":\"suggestion\""),
    "the fix must stay a suggestion: {stdout}"
  );
  assert!(
    stdout.contains(
      "\"related\":[{\"file\":\"pricing.tg\",\
       \"message\":\"`Js` propagates here: calls `formatMoney`\",\
       \"line\":3,\"column\":34,\"range\":{\"start\":76,\"end\":90}},\
       {\"file\":\"format.tg\",\
       \"message\":\"`Js` originates here: extern call `console.log`\",\
       \"line\":2,\"column\":3,\"range\":{\"start\":34,\"end\":48}}]"
    ),
    "{stdout}"
  );
}
