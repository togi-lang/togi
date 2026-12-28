//! `sumu run` end-to-end: compile a `.tg` script (plus its relative
//! `.tg` imports) into a temp directory and execute it with `node`.

use std::{
  env,
  fs,
  path::{Path, PathBuf},
  process::Command,
};

fn bin() -> PathBuf {
  PathBuf::from(env!("CARGO_BIN_EXE_sumu"))
}

fn root(name: &str) -> PathBuf {
  let dir = env::temp_dir().join(format!("sumu-cli-run-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  dir
}

fn write(root: &Path, rel: &str, text: &str) {
  let path = root.join(rel);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

/// `node` on `PATH` (probed with `--version`); `None` skips the tests
/// that need to actually execute a script.
fn has_node() -> bool {
  Command::new("node")
    .arg("--version")
    .output()
    .is_ok_and(|output| output.status.success())
}

fn run_sumu(dir: &Path, file: &Path, args: &[&str]) -> (i32, String, String) {
  let output = Command::new(bin())
    .current_dir(dir)
    .arg("run")
    .arg(file)
    .args(args)
    .output()
    .unwrap();
  (
    output.status.code().unwrap_or(-1),
    String::from_utf8_lossy(&output.stdout).into_owned(),
    String::from_utf8_lossy(&output.stderr).into_owned(),
  )
}

const MAIN: &str = "import { add } from './math.tg'\n\nconsole.log(add(20, 22))\n";
const MATH: &str = "export fn add(a: Int, b: Int) -> Int = a + b\n";

#[test]
fn run_executes_script_and_prints_stdout() {
  if !has_node() {
    eprintln!("skipping run execution test: no node on PATH");
    return;
  }
  let dir = root("exec");
  write(&dir, "main.tg", MAIN);
  write(&dir, "math.tg", MATH);

  let (status, stdout, stderr) = run_sumu(&dir, &dir.join("main.tg"), &[]);
  assert_eq!(status, 0, "run failed: {stdout}\n{stderr}");
  assert_eq!(stdout.trim(), "42", "stdout must be the program output");
}

#[test]
fn run_passes_trailing_arguments_to_process_argv() {
  if !has_node() {
    eprintln!("skipping run argv test: no node on PATH");
    return;
  }
  let dir = root("argv");
  write(
    &dir,
    "main.tg",
    "let first = if process.argv[2] { process.argv[2] } else { 'none' }\n\
     let second = if process.argv[3] { process.argv[3] } else { 'none' }\n\
     console.log(first)\n\
     console.log(second)\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &dir.join("main.tg"), &["hello", "--flag"]);
  assert_eq!(status, 0, "run failed: {stdout}\n{stderr}");
  assert_eq!(stdout, "hello\n--flag\n", "args must reach process.argv");

  let (status, stdout, stderr) =
    run_sumu(&dir, &dir.join("main.tg"), &["--", "after-separator", "-x"]);
  assert_eq!(status, 0, "run with `--` failed: {stdout}\n{stderr}");
  assert_eq!(
    stdout, "after-separator\n-x\n",
    "`--` separates script args"
  );
}

#[test]
fn run_returns_node_exit_code_and_preserves_cwd() {
  if !has_node() {
    eprintln!("skipping run exit/cwd test: no node on PATH");
    return;
  }
  let dir = root("exit-cwd");
  write(&dir, "exit.tg", "process.exit(3)\n");
  let (status, _stdout, stderr) = run_sumu(&dir, &dir.join("exit.tg"), &[]);
  assert_eq!(
    status, 3,
    "node's exit code must propagate, stderr: {stderr}"
  );

  write(&dir, "cwd.tg", "console.log(process.cwd())\n");
  let (status, stdout, stderr) = run_sumu(&dir, &dir.join("cwd.tg"), &[]);
  assert_eq!(status, 0, "run failed: {stdout}\n{stderr}");
  let expected = dir.canonicalize().unwrap();
  assert_eq!(
    Path::new(stdout.trim()),
    expected.as_path(),
    "the caller's working directory must be preserved"
  );
}

#[test]
fn run_exits_1_on_compile_error_without_running_node() {
  let dir = root("err");
  write(
    &dir,
    "main.tg",
    "console.log('SHOULD_NOT_PRINT')\nconsole.log(nope)\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &dir.join("main.tg"), &[]);
  assert_eq!(status, 1, "a compile error must exit 1, stderr: {stderr}");
  assert!(
    stderr.contains("togi/unresolved-name"),
    "stderr must name the error, got:\n{stderr}"
  );
  assert!(
    !stdout.contains("SHOULD_NOT_PRINT"),
    "node must not run on a compile error, got stdout:\n{stdout}"
  );
}

#[test]
fn run_resolves_bare_imports_from_project_node_modules() {
  if !has_node() {
    eprintln!("skipping run node_modules test: no node on PATH");
    return;
  }
  let dir = root("node_modules");
  // The source sits below the project root; the nearest ancestor
  // `node_modules` (at the root) must be linked into the temp dir.
  write(
    &dir,
    "app/main.tg",
    "import { greet } from 'fake-pkg'\n\nconsole.log(greet('Ada'))\n",
  );
  write(
    &dir,
    "node_modules/fake-pkg/package.json",
    "{ \"name\": \"fake-pkg\", \"version\": \"1.0.0\", \"type\": \"module\", \"main\": \"index.js\", \"types\": \"./index.d.ts\" }\n",
  );
  write(
    &dir,
    "node_modules/fake-pkg/index.js",
    "export function greet(name) { return 'hi ' + name }\n",
  );
  write(
    &dir,
    "node_modules/fake-pkg/index.d.ts",
    "export declare function greet(name: string): string;\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &dir.join("app/main.tg"), &[]);
  assert_eq!(
    status, 0,
    "run must resolve bare imports: {stdout}\n{stderr}"
  );
  assert_eq!(stdout.trim(), "hi Ada", "stdout must be the program output");
}

#[test]
fn run_resolves_relative_js_ffi_imports() {
  if !has_node() {
    eprintln!("skipping run relative-ffi test: no node on PATH");
    return;
  }
  let dir = root("ffi");
  write(
    &dir,
    "main.tg",
    "import { answer } from './ffi.js'\n\
     import { label } from './sub/bar.mjs'\n\n\
     console.log(answer())\n\
     console.log(label())\n",
  );
  write(&dir, "ffi.js", "export function answer() { return 42 }\n");
  write(
    &dir,
    "sub/bar.mjs",
    "export function label() { return 'sub' }\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &dir.join("main.tg"), &[]);
  assert_eq!(
    status, 0,
    "run must resolve relative JS FFI imports: {stdout}\n{stderr}"
  );
  assert_eq!(stdout, "42\nsub\n", "stdout must be the program output");
}

#[test]
fn run_resolves_parent_directory_imports() {
  if !has_node() {
    eprintln!("skipping run parent-import test: no node on PATH");
    return;
  }
  let dir = root("parent");
  write(
    &dir,
    "sub/main.tg",
    "import { value } from '../lib.tg'\n\nconsole.log(value())\n",
  );
  write(&dir, "lib.tg", "export fn value() -> Int = 42\n");

  let (status, stdout, stderr) = run_sumu(&dir, &dir.join("sub/main.tg"), &[]);
  assert_eq!(
    status, 0,
    "run must resolve parent-directory imports: {stdout}\n{stderr}"
  );
  assert_eq!(stdout.trim(), "42", "stdout must be the program output");
}

#[test]
fn run_resolves_parent_directory_js_ffi_imports() {
  if !has_node() {
    eprintln!("skipping run parent-ffi test: no node on PATH");
    return;
  }
  let dir = root("parent-ffi");
  write(
    &dir,
    "sub/main.tg",
    "import { answer } from '../ffi.js'\n\nconsole.log(answer())\n",
  );
  write(&dir, "ffi.js", "export function answer() { return 42 }\n");

  let (status, stdout, stderr) = run_sumu(&dir, &dir.join("sub/main.tg"), &[]);
  assert_eq!(
    status, 0,
    "run must resolve parent-directory JS imports: {stdout}\n{stderr}"
  );
  assert_eq!(stdout.trim(), "42", "stdout must be the program output");
}

/// Smoke check against the usability-loop fixture, when present
/// (`.scratch/` is local-only and gitignored, so this skips instead of
/// failing on a checkout without it).
#[test]
fn run_fixture_script_if_present() {
  if !has_node() {
    eprintln!("skipping run fixture test: no node on PATH");
    return;
  }
  let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
  let candidates = [
    env::var_os("TOGI_RUN_FIXTURE").map(PathBuf::from),
    Some(
      manifest_dir.join("../../.scratch/loops/usability-gaps/fixtures/08_togi_run_cli/script.tg"),
    ),
  ];
  let Some(fixture) = candidates.into_iter().flatten().find(|path| path.is_file()) else {
    eprintln!("skipping run fixture test: fixture script not present");
    return;
  };
  let parent = fixture.parent().unwrap_or(&fixture).to_path_buf();
  let (status, stdout, stderr) = run_sumu(&parent, &fixture, &[]);
  assert_eq!(status, 0, "fixture run failed: {stdout}\n{stderr}");
  assert!(
    stdout.contains("hello togi"),
    "fixture output, got:\n{stdout}"
  );
  assert!(stdout.contains("42"), "fixture output, got:\n{stdout}");
}
