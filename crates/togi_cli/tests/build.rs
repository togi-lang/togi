//! `togi build` end-to-end: directory packages (`src/` → `dist/`),
//! single files, exit codes, and byte-identical output (ADR-0033).

use std::{
  collections::BTreeMap,
  env,
  fmt::Write as _,
  fs,
  path::{Path, PathBuf},
  process::Command,
};

fn bin() -> PathBuf {
  PathBuf::from(env!("CARGO_BIN_EXE_togi"))
}

fn root(name: &str) -> PathBuf {
  let dir = env::temp_dir().join(format!("togi-cli-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  dir
}

fn write(root: &Path, rel: &str, text: &str) {
  let path = root.join(rel);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

fn run(root: &Path, arg: &str) -> (i32, String, String) {
  let output = Command::new(bin())
    .arg("build")
    .arg(root.join(arg))
    .output()
    .unwrap();
  (
    output.status.code().unwrap_or(-1),
    String::from_utf8_lossy(&output.stdout).into_owned(),
    String::from_utf8_lossy(&output.stderr).into_owned(),
  )
}

fn dist_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
  fn walk(base: &Path, current: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(current).unwrap().filter_map(Result::ok) {
      let path = entry.path();
      if path.is_dir() {
        walk(base, &path, out);
      } else {
        let rel = path
          .strip_prefix(base)
          .unwrap()
          .to_string_lossy()
          .replace('\\', "/");
        out.insert(rel, fs::read(&path).unwrap());
      }
    }
  }
  let dist = root.join("dist");
  let mut out = BTreeMap::new();
  if dist.is_dir() {
    walk(&dist, &dist, &mut out);
  }
  out
}

const MAIN: &str = "import { add } from './math.tg'\n\nconsole.log(add(20, 22))\n";
const MATH: &str = "export fn add(a: Int, b: Int) -> Int = a + b\n";

#[test]
fn build_directory_package() {
  let dir = root("pkg");
  write(&dir, "src/main.tg", MAIN);
  write(&dir, "src/math.tg", MATH);

  let (status, stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "build failed: {stdout}\n{stderr}");
  let files = dist_files(&dir);
  assert!(
    files.contains_key("main.js") && files.contains_key("main.js.map"),
    "dist must hold main.js and its map, got {:?}",
    files.keys().collect::<Vec<_>>()
  );
  assert!(files.contains_key("math.js"), "dist must hold math.js");
  let main_js = String::from_utf8_lossy(&files["main.js"]).into_owned();
  assert!(
    main_js.contains("from './math.js'"),
    "the .tg specifier must be rewritten to .js, got:\n{main_js}"
  );
  assert!(
    !main_js.contains(".tg'"),
    "no .tg specifier may remain, got:\n{main_js}"
  );
  let map = String::from_utf8_lossy(&files["main.js.map"]).into_owned();
  assert!(
    map.contains("\"sources\":[\"main.tg\"]"),
    "the map must name the package-relative source, got {map}"
  );
}

#[test]
#[cfg(unix)]
fn build_package_with_symlink_cycle_in_src_terminates() {
  // `src/loop` points back at `src/` itself: the recursive walk used to
  // follow `is_dir()` symlinks forever here. WalkDir does not follow
  // symlinks, so the build must terminate and find the real files.
  let dir = root("symlink-cycle");
  write(&dir, "src/main.tg", MAIN);
  write(&dir, "src/math.tg", MATH);
  std::os::unix::fs::symlink(dir.join("src"), dir.join("src/loop")).unwrap();

  let (status, stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "build failed: {stdout}\n{stderr}");
  let files = dist_files(&dir);
  assert!(
    files.contains_key("main.js") && files.contains_key("math.js"),
    "the real .tg files must still be found, got {:?}",
    files.keys().collect::<Vec<_>>()
  );
  assert!(
    !files.keys().any(|rel| rel.contains("loop")),
    "the symlink cycle must not be descended into, got {:?}",
    files.keys().collect::<Vec<_>>()
  );
}

#[test]
fn build_directory_writes_nothing_on_error() {
  let dir = root("err");
  write(
    &dir,
    "src/main.tg",
    "import { nope } from './a.tg'\n\nconsole.log(nope())\n",
  );
  write(&dir, "src/a.tg", "export fn yes() -> String = 'yes'\n");

  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 1, "a diagnostic must exit 1, stderr: {stderr}");
  assert!(
    stderr.contains("togi/missing-export"),
    "stderr must name the missing export, got:\n{stderr}"
  );
  assert!(
    dist_files(&dir).is_empty() && !dir.join("dist").exists(),
    "nothing may be written while diagnostics exist"
  );
}

#[test]
fn build_directory_output_is_deterministic() {
  let mut outputs = Vec::new();
  for name in ["det-a", "det-b"] {
    let dir = root(name);
    write(&dir, "src/main.tg", MAIN);
    write(&dir, "src/math.tg", MATH);
    write(
      &dir,
      "src/sub/deep.tg",
      "import { add } from '../math.tg'\n\nexport fn deep() -> Int = add(1, 2)\n",
    );
    write(
      &dir,
      "src/main.tg",
      "import { add } from './math.tg'\nimport { deep } from './sub/deep.tg'\n\nconsole.log(add(20, 22))\nconsole.log(deep())\n",
    );
    let (status, _stdout, stderr) = run(&dir, ".");
    assert_eq!(status, 0, "build in {name} failed: {stderr}");
    let files = dist_files(&dir);
    let dir_text = dir.display().to_string();
    for (rel, bytes) in &files {
      assert!(
        !String::from_utf8_lossy(bytes).contains(&dir_text),
        "{rel} must not contain the build directory path"
      );
    }
    outputs.push(files);
  }
  assert_eq!(
    outputs[0], outputs[1],
    "output bytes must not depend on the directory"
  );
  assert_eq!(
    outputs[0].len(),
    10,
    "three modules, js + map + d.ts each, plus the emitted package.json"
  );
}

/// One `togi build` run as a snapshot: exit code, stdout, stderr and
/// the files written (`.js` contents in full; source maps by name —
/// their contents are long deterministic JSON asserted byte-for-byte
/// by the determinism test above). Package diagnostics render with
/// paths relative to `src/`, so the snapshot is machine-independent.
fn build_snapshot(name: &str, sources: &[(&str, &str)], target: &str) -> String {
  let dir = root(name);
  for (rel, text) in sources {
    write(&dir, rel, text);
  }
  let (status, stdout, stderr) = run(&dir, target);
  let mut snapshot = format!(
    "exit code: {status}\n\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}\n--- files written ---\n"
  );
  let files = dist_files(&dir);
  if files.is_empty() {
    snapshot.push_str("(none)\n");
  }
  for (rel, bytes) in &files {
    let _ = writeln!(snapshot, "## {rel}");
    if Path::new(rel)
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case("map"))
    {
      snapshot.push_str("<source map>\n\n");
    } else {
      snapshot.push_str(&String::from_utf8_lossy(bytes));
      snapshot.push('\n');
    }
  }
  snapshot
}

#[test]
fn build_ok_package_snapshot() {
  insta::assert_snapshot!(build_snapshot(
    "snap-ok",
    &[("src/main.tg", MAIN), ("src/math.tg", MATH)],
    "."
  ));
}

#[test]
fn build_err_package_snapshot() {
  insta::assert_snapshot!(build_snapshot(
    "snap-err",
    &[
      (
        "src/main.tg",
        "import { nope } from './a.tg'\n\nconsole.log(nope())\n",
      ),
      ("src/a.tg", "export fn yes() -> String = 'yes'\n"),
    ],
    "."
  ));
}

#[test]
fn failed_single_file_build_removes_stale_output() {
  let dir = root("stale-single");
  write(&dir, "main.tg", "console.log('ok')\n");
  let (status, _stdout, stderr) = run(&dir, "main.tg");
  assert_eq!(status, 0, "first build must succeed: {stderr}");
  assert!(
    dir.join("main.js").is_file()
      && dir.join("main.js.map").is_file()
      && dir.join("main.d.ts").is_file()
  );

  write(&dir, "main.tg", "console.log(nope)\n");
  let (status, _stdout, stderr) = run(&dir, "main.tg");
  assert_eq!(status, 1, "broken build must exit 1, stderr: {stderr}");
  assert!(
    stderr.contains("togi/unresolved-name"),
    "stderr must name the error, got:\n{stderr}"
  );
  assert!(
    stderr.contains("removed stale output"),
    "stderr must say the stale output was removed, got:\n{stderr}"
  );
  assert!(
    !dir.join("main.js").exists()
      && !dir.join("main.js.map").exists()
      && !dir.join("main.d.ts").exists(),
    "stale .js/.js.map/.d.ts must be deleted by the failed build"
  );
}

#[test]
fn failed_package_build_removes_stale_output() {
  let dir = root("stale-pkg");
  write(&dir, "src/main.tg", MAIN);
  write(&dir, "src/math.tg", MATH);
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "first build must succeed: {stderr}");
  assert!(dir.join("dist/main.js").is_file() && dir.join("dist/math.js").is_file());

  write(
    &dir,
    "src/math.tg",
    "export fn add(a: Int, b: Int) -> Int = a + nope\n",
  );
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 1, "broken build must exit 1, stderr: {stderr}");
  assert!(
    stderr.contains("removed stale output"),
    "stderr must say the stale output was removed, got:\n{stderr}"
  );
  for stale in [
    "main.js",
    "main.js.map",
    "main.d.ts",
    "math.js",
    "math.js.map",
    "math.d.ts",
  ] {
    assert!(
      !dir.join("dist").join(stale).exists(),
      "stale dist/{stale} must be deleted by the failed build"
    );
  }
}

#[test]
fn build_single_file_resolves_imports() {
  let dir = root("single");
  write(&dir, "main.tg", MAIN);
  write(&dir, "math.tg", MATH);

  let (status, _stdout, stderr) = run(&dir, "main.tg");
  assert_eq!(status, 0, "single-file build failed: {stderr}");
  let js = fs::read_to_string(dir.join("main.js")).unwrap();
  assert!(
    js.contains("from './math.js'"),
    "the .tg specifier must be rewritten to .js, got:\n{js}"
  );
  assert!(
    dir.join("main.js.map").is_file(),
    "the source map is written too"
  );
  assert!(
    dir.join("main.d.ts").is_file(),
    "the declarations are written too"
  );
}

#[test]
fn build_single_file_emits_relative_dependencies() {
  let dir = root("single-deps");
  write(
    &dir,
    "main.tg",
    "import { add } from './math.tg'\nimport { deep } from './sub/deep.tg'\n\nconsole.log(add(20, 22))\nconsole.log(deep())\n",
  );
  write(&dir, "math.tg", MATH);
  write(
    &dir,
    "sub/deep.tg",
    "import { add } from '../math.tg'\n\nexport fn deep() -> Int = add(1, 2)\n",
  );

  let (status, _stdout, stderr) = run(&dir, "main.tg");
  assert_eq!(status, 0, "single-file build failed: {stderr}");
  for emitted in [
    "main.js",
    "math.js",
    "sub/deep.js",
    "math.d.ts",
    "sub/deep.d.ts",
  ] {
    assert!(
      dir.join(emitted).is_file(),
      "dependency output {emitted} must be written beside the sources"
    );
  }
  let output = Command::new("node")
    .arg(dir.join("main.js"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node must run the single-file build immediately: {stdout}\n{stderr}"
  );
  assert_eq!(stdout, "42\n3\n");

  // With `--out-dir`, dependencies mirror their relative paths there.
  let out_dir = dir.join("out");
  let output = Command::new(bin())
    .arg("build")
    .arg(dir.join("main.tg"))
    .arg("--out-dir")
    .arg(&out_dir)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "--out-dir build failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  for emitted in ["main.js", "math.js", "sub/deep.js"] {
    assert!(
      out_dir.join(emitted).is_file(),
      "--out-dir output {emitted} must mirror relative paths"
    );
  }
  let output = Command::new("node")
    .arg(out_dir.join("main.js"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "node must run the --out-dir build: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(
    String::from_utf8_lossy(&output.stdout).into_owned(),
    "42\n3\n"
  );
}

#[test]
fn build_tgx_single_file_and_package() {
  let view = "\
export struct Props { title: String, count: Int }

export fn Badge({ title, count }: Props) -> Jsx {
  <div className=\"badge\">
    <h1>{title}</h1>
    <span>{count}</span>
  </div>
}
";
  // Single file: `<stem>.js`, `<stem>.js.map` and `<stem>.d.ts` beside it.
  let dir = root("tgx-single");
  write(&dir, "view.tgx", view);
  let (status, _stdout, stderr) = run(&dir, "view.tgx");
  assert_eq!(status, 0, "single .tgx build failed: {stderr}");
  let js = fs::read_to_string(dir.join("view.js")).unwrap();
  assert!(
    js.contains("import { jsx as _jsx, jsxs as _jsxs } from 'react/jsx-runtime';"),
    "the emitted module imports the automatic runtime:\n{js}"
  );
  assert!(
    dir.join("view.js.map").is_file(),
    "the source map is written"
  );
  let dts = fs::read_to_string(dir.join("view.d.ts")).unwrap();
  assert!(
    dts.contains("export function Badge(arg0: Props): unknown;"),
    "the declaration renders Jsx self-contained:\n{dts}"
  );
  if let Some(tsc) = find_tsc() {
    write(
      &dir,
      "consumer.ts",
      "import { Badge } from './view.js'\n\
       import type { Props } from './view.js'\n\
       const props: Props = { title: 'Hi', count: 3 }\n\
       const element = Badge(props)\n\
       void element\n",
    );
    let output = Command::new(&tsc)
      .args(["--ignoreConfig", "--noEmit", "--strict"])
      .arg(dir.join("consumer.ts"))
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "tsc must accept the .tgx declarations with no React types:\n{}",
      String::from_utf8_lossy(&output.stderr)
    );
  }

  // Package: `src/*.tgx` builds into `dist/` the same way.
  let dir = root("tgx-pkg");
  write(&dir, "src/view.tgx", view);
  write(
    &dir,
    "src/main.tg",
    "import { Badge, Props } from './view.tgx'\n\nconsole.log(Badge(Props { title: 'Hi', count: 3 }))\n",
  );
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "package build failed: {stderr}");
  for stale in [
    "view.js",
    "view.js.map",
    "view.d.ts",
    "main.js",
    "main.d.ts",
  ] {
    assert!(
      dir.join("dist").join(stale).is_file(),
      "dist/{stale} written"
    );
  }
  let main_js = fs::read_to_string(dir.join("dist/main.js")).unwrap();
  assert!(
    main_js.contains("from './view.js'"),
    "the .tgx specifier is rewritten to .js:\n{main_js}"
  );
}

/// Locates a TypeScript compiler: `$TOGI_TEST_TSC`, `tsc` on `PATH`, or
/// the workspace's installed `node_modules/.bin/tsc`. `None` skips the
/// strict-check test below (the toolchain is not installed here).
fn find_tsc() -> Option<PathBuf> {
  if let Ok(tsc) = env::var("TOGI_TEST_TSC")
    && !tsc.is_empty()
  {
    return Some(PathBuf::from(tsc));
  }
  let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
  for candidate in [
    workspace.join("node_modules/.bin/tsc"),
    workspace.join("node_modules/typescript/bin/tsc"),
  ] {
    if candidate.is_file() {
      return Some(candidate);
    }
  }
  // `tsc` on PATH: probe through the shell's command lookup portably
  // enough for a test (a missing compiler just skips).
  let probe = Command::new("tsc").arg("--version").output();
  match probe {
    Ok(output) if output.status.success() => Some(PathBuf::from("tsc")),
    _ => None,
  }
}

#[test]
fn build_emits_strict_clean_dts() {
  let dir = root("dts-tsc");
  write(
    &dir,
    "src/shapes.tg",
    "export struct Point<T> { x: T, y: T }\n\
     export struct UserId(String)\n\
     export enum Shape { Circle(Number), Empty }\n\
     export effect Log { fn log(message: String) -> () }\n\
     export fn area(shape: Shape) -> Number = match shape { Circle(r) => r, Empty => 0 }\n\
     export fn greet(name: String) -> String with Log {\n\
       log('hi {name}')\n\
       'hi {name}'\n\
     }\n\
     export fn opt(x: Option<Int>) -> Result<Int, String> = match x { Some(v) => Ok(v), None => Err('none') }\n",
  );
  write(
    &dir,
    "src/main.tg",
    "import { opt } from './shapes.tg'\n\
     export { Point } from './shapes.tg'\n\
     console.log(opt(Some(1)))\n",
  );

  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "build failed: {stderr}");
  let dts = fs::read_to_string(dir.join("dist/shapes.d.ts")).unwrap();
  assert!(!dts.contains("any"), "no `any` may appear:\n{dts}");
  assert!(!dts.contains(".tg"), "no .tg specifier may remain:\n{dts}");
  // `Point` is type-only in `shapes.tg` (no runtime export), so the
  // re-export in `main.d.ts` must be `export type`.
  let main_dts = fs::read_to_string(dir.join("dist/main.d.ts")).unwrap();
  assert!(
    main_dts.contains("export type { Point } from \"./shapes.js\";"),
    "type-only re-export must use `export type`:\n{main_dts}"
  );
  assert!(
    !main_dts.contains("export { Point } from"),
    "no value re-export of a type-only name:\n{main_dts}"
  );

  let Some(tsc) = find_tsc() else {
    eprintln!("skipping strict tsc check: no TypeScript compiler found");
    return;
  };
  write(
    &dir,
    "consumer.ts",
    "import { area, greet, opt } from './dist/shapes.js'\n\
     import type { Point, Shape, UserId } from './dist/shapes.js'\n\
     import type { Point as MainPoint } from './dist/main.js'\n\
     const mp: MainPoint<number> = { x: 3, y: 4 }\n\
     void mp\n\
     const p: Point<number> = { x: 1, y: 2 }\n\
     const shape: Shape = { type: 'Circle', value: 3 }\n\
     const id = 'u-1' as UserId\n\
     const n: number = area(shape)\n\
     const s: string = greet('Ada', { Log: { log(message: string) { void message } } })\n\
     const r = opt(1)\n\
     if (r.ok) { const v: number = r.value; void v }\n\
     void p; void id; void n; void s\n",
  );
  let output = Command::new(&tsc)
    .args([
      "--ignoreConfig",
      "--noEmit",
      "--strict",
      "--target",
      "ES2022",
      "--module",
      "NodeNext",
      "--moduleResolution",
      "NodeNext",
    ])
    .arg(dir.join("consumer.ts"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "tsc must accept the emitted declarations:\nstdout:\n{}\nstderr:\n{}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );
}

#[test]
fn build_inlines_unexported_effect_in_strict_dts() {
  let dir = root("dts-private-effect");
  write(
    &dir,
    "src/shapes.tg",
    "effect PrivateLog { fn log(message: String) -> () }\n\
     export fn greet(name: String) -> String with PrivateLog {\n\
       log('hi {name}')\n\
       'hi {name}'\n\
     }\n",
  );
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "build failed: {stderr}");
  let dts = fs::read_to_string(dir.join("dist/shapes.d.ts")).unwrap();
  assert!(
    dts.contains("handlers: { PrivateLog: { log(message: string): void; } }"),
    "the unexported effect's shape must be inlined:\n{dts}"
  );
  assert!(
    !dts.contains("PrivateLog: PrivateLog"),
    "the signature must not reference the unexported interface:\n{dts}"
  );

  let Some(tsc) = find_tsc() else {
    eprintln!("skipping strict tsc check: no TypeScript compiler found");
    return;
  };
  write(
    &dir,
    "consumer.ts",
    "import { greet } from './dist/shapes.js'\n\
     const s: string = greet('Ada', { PrivateLog: { log(message: string) { void message } } })\n\
     void s\n",
  );
  let output = Command::new(&tsc)
    .args([
      "--ignoreConfig",
      "--noEmit",
      "--strict",
      "--target",
      "ES2022",
      "--module",
      "NodeNext",
      "--moduleResolution",
      "NodeNext",
    ])
    .arg(dir.join("consumer.ts"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "tsc --strict must accept the inlined handler shape:\nstdout:\n{}\nstderr:\n{}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );
}

#[test]
fn build_generic_derive_eq_structural_equality() {
  // `#[derive(Eq)] struct Box<T>`: comparing `Box<Array<Int>>` must
  // substitute the concrete type argument into the field type, so
  // the array field compares structurally instead of by reference.
  let dir = root("generic-eq");
  write(
    &dir,
    "main.tg",
    "#[derive(Eq)]\nstruct Box<T> { value: T }\n\n\
     let b: Box<Array<Int>> = Box{value: [1, 2]}\n\
     console.log(b == Box{value: [1, 2]})\n\
     console.log(b == Box{value: [1, 3]})\n\
     console.log(b != Box{value: [1, 2]})\n",
  );
  let (status, _stdout, stderr) = run(&dir, "main.tg");
  assert_eq!(status, 0, "build failed: {stderr}");
  let output = Command::new("node")
    .arg(dir.join("main.js"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node must run the build immediately: {stdout}\n{stderr}"
  );
  assert_eq!(stdout, "true\nfalse\nfalse\n");
}

#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one end-to-end boundary scenario: build, JS, Node and tsc checks"
)]
fn build_boundary_soundness_dts_and_runtime() {
  // Boundary soundness: `export { User }` parity for derived
  // functions, truthful nested-`Option` declarations, an exported
  // `Option` returning `undefined` (not `null`), and a branded
  // newtype codec — verified from strict TypeScript and Node.
  let dir = root("boundary");
  write(
    &dir,
    "src/main.tg",
    "#[derive(Encode, Decode, Inspect)]\n\
     struct User { id: Int, name: String, scores: Map<String, Int>, nick: Option<Option<String>> }\n\
     \n\
     export { User }\n\
     \n\
     #[derive(Encode, Decode)]\n\
     export struct UserId(String)\n\
     \n\
     export fn ident(v: Option<Int>) -> Option<Int> = v\n\
     \n\
     export fn jsonNull() -> Option<Int> with Js {\n\
     \x20 match decode::<Option<Int>>(JSON.parse('null')) { Ok(v) => v, Err(_) => None }\n\
     }\n\
     \n\
     export fn nested() -> Option<Option<Int>> = Some(None)\n",
  );
  write(
    &dir,
    "src/entry.tg",
    "import { ident, jsonNull } from './main.tg'\n\
     console.log(ident(undefined))\n\
     console.log(jsonNull())\n",
  );

  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "build failed: {stderr}");
  let js = fs::read_to_string(dir.join("dist/main.js")).unwrap();
  for needle in [
    "export function User$encode",
    "export function User$decode",
    "export function User$inspect",
    "export function UserId$encode",
    "export function UserId$decode",
  ] {
    assert!(js.contains(needle), "JS missing {needle}:\n{js}");
  }
  let dts = fs::read_to_string(dir.join("dist/main.d.ts")).unwrap();
  for needle in [
    "export function User$encode",
    "export function User$decode",
    "export function User$inspect",
    "export function UserId$decode",
    "export function nested(): number | symbol | undefined;",
    "nick: string | symbol | undefined;",
    "__togi_brand: \"UserId\"",
  ] {
    assert!(dts.contains(needle), ".d.ts missing {needle}:\n{dts}");
  }
  assert!(!dts.contains("any"), "no `any` may appear:\n{dts}");

  // Node: the exported `Option` return is `undefined`, never `null`.
  assert!(js.contains("?? undefined"), "normalisation missing:\n{js}");
  let output = Command::new("node")
    .arg(dir.join("dist/entry.js"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success() && stdout == "undefined\nundefined\n",
    "exported Option must return undefined:\n{stdout}\n{stderr}"
  );

  let Some(tsc) = find_tsc() else {
    eprintln!("skipping strict tsc check: no TypeScript compiler found");
    return;
  };
  write(
    &dir,
    "consumer.ts",
    "import { User$encode, User$decode, User$inspect, UserId$encode, UserId$decode, ident, nested } from './dist/main.js'\n\
     import type { User, UserId } from './dist/main.js'\n\
     const user: User = { id: 1, name: 'Ada', scores: new Map<string, number>(), nick: undefined }\n\
     const encoded: unknown = User$encode(user)\n\
     const decoded = User$decode(encoded)\n\
     if (decoded.ok) { const roundTripped: User = decoded.value; void roundTripped }\n\
     const text: string = User$inspect(user)\n\
     const id = 'u-1' as UserId\n\
     const back = UserId$decode(UserId$encode(id))\n\
     if (back.ok) { const restored: UserId = back.value; void restored }\n\
     const maybeNumber: number | undefined = ident(1)\n\
     const nestedValue = nested()\n\
     // @ts-expect-error the nested-None marker symbol is not a number\n\
     const wronglyNarrowed: number = nestedValue\n\
     // @ts-expect-error a plain string is not the branded UserId without a cast\n\
     const unbranded: UserId = 'u-1'\n\
     void text; void maybeNumber; void wronglyNarrowed; void unbranded\n",
  );
  let output = Command::new(&tsc)
    .args([
      "--ignoreConfig",
      "--noEmit",
      "--strict",
      "--target",
      "ES2022",
      "--module",
      "NodeNext",
      "--moduleResolution",
      "NodeNext",
    ])
    .arg(dir.join("consumer.ts"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "tsc must accept the boundary-sound declarations (and reject the\n\
     @ts-expect-error lines):\nstdout:\n{}\nstderr:\n{}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );
}

#[test]
fn build_tgx_uses_jsx_import_source_from_project_tsconfig() {
  // Package-relative `SourceFile.path` values must still resolve the
  // project tsconfig via `Package.root`, not fall back to `react`.
  let view = "export fn Badge() -> Jsx = <span>hi</span>\n";
  let tsconfig = "{ \"compilerOptions\": { \"jsxImportSource\": \"hono/jsx\" } }\n";

  let dir = root("jsx-import-source-pkg");
  write(&dir, "tsconfig.json", tsconfig);
  write(&dir, "src/view.tgx", view);
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "package build failed: {stderr}");
  let js = fs::read_to_string(dir.join("dist/view.js")).unwrap();
  assert!(
    js.contains("from 'hono/jsx/jsx-runtime';"),
    "jsxImportSource must drive the runtime import:\n{js}"
  );
  assert!(
    !js.contains("react/jsx-runtime"),
    "must not fall back to react:\n{js}"
  );
  // ADR-0033: the absolute root must not leak into output or the map.
  assert!(
    !js.contains(&dir.to_string_lossy().into_owned()),
    "emitted JS must not contain the project path:\n{js}"
  );
  let map = fs::read_to_string(dir.join("dist/view.js.map")).unwrap();
  assert!(
    map.contains("\"sources\":[\"view.tgx\"]"),
    "the map must name the package-relative source, got {map}"
  );

  // Single-file builds resolve the same way.
  let dir = root("jsx-import-source-single");
  write(&dir, "tsconfig.json", tsconfig);
  write(&dir, "view.tgx", view);
  let (status, _stdout, stderr) = run(&dir, "view.tgx");
  assert_eq!(status, 0, "single-file build failed: {stderr}");
  let js = fs::read_to_string(dir.join("view.js")).unwrap();
  assert!(
    js.contains("from 'hono/jsx/jsx-runtime';"),
    "jsxImportSource must drive the runtime import:\n{js}"
  );
  assert!(
    !js.contains("react/jsx-runtime"),
    "must not fall back to react:\n{js}"
  );
}

#[test]
fn build_json_reports_diagnostics_and_clean_builds() {
  let dir = root("json");
  write(&dir, "main.tg", "console.log(nope)\n");

  let output = Command::new(bin())
    .arg("build")
    .arg(dir.join("main.tg"))
    .arg("--json")
    .output()
    .unwrap();
  let status = output.status.code().unwrap_or(-1);
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert_eq!(status, 1, "failing --json build must exit 1: {stderr}");
  assert!(
    stdout.contains("\"code\":\"togi/unresolved-name\""),
    "--json build must print the diagnostic on stdout: {stdout}"
  );
  assert!(
    !dir.join("main.js").exists(),
    "a failing build must write nothing"
  );

  write(&dir, "main.tg", "console.log(42)\n");
  let output = Command::new(bin())
    .arg("build")
    .arg(dir.join("main.tg"))
    .arg("--json")
    .output()
    .unwrap();
  assert_eq!(
    output.status.code(),
    Some(0),
    "clean --json build must pass"
  );
  assert_eq!(
    String::from_utf8_lossy(&output.stdout).trim(),
    "[]",
    "clean --json build prints an empty array"
  );
  assert!(dir.join("main.js").exists(), "clean build still emits");
}

#[test]
fn build_preserve_writes_jsx_output() {
  let dir = root("preserve-jsx");
  write(
    &dir,
    "tsconfig.json",
    "{ \"compilerOptions\": { \"jsx\": \"preserve\", \"jsxImportSource\": \"solid-js\" } }\n",
  );
  write(
    &dir,
    "src/main.tgx",
    "export struct Props { title: String }\n\
     export fn Badge({ title }: Props) -> Jsx = <span>{title}</span>\n\
     export fn App() -> Jsx = <Badge title=\"hi\" />\n",
  );
  let (status, stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "preserve build failed: {stdout}\n{stderr}");
  let files = dist_files(&dir);
  assert!(
    files.contains_key("main.jsx") && files.contains_key("main.jsx.map"),
    "preserve build must write .jsx output, got {:?}",
    files.keys().collect::<Vec<_>>()
  );
  assert!(
    !files.contains_key("main.js"),
    "preserve build must not write .js, got {:?}",
    files.keys().collect::<Vec<_>>()
  );
  let code = String::from_utf8_lossy(&files["main.jsx"]).into_owned();
  assert!(
    code.contains("<Badge") && code.contains("<span>"),
    "preserved output must contain native JSX, got:\n{code}"
  );
  assert!(
    !code.contains("jsx-runtime"),
    "preserved output must not import a JSX runtime, got:\n{code}"
  );
}

#[test]
fn build_preserve_multi_module_imports_jsx_and_mode_switch_cleans_stale() {
  let dir = root("preserve-multi");
  write(
    &dir,
    "tsconfig.json",
    "{ \"compilerOptions\": { \"jsx\": \"preserve\", \"jsxImportSource\": \"solid-js\" } }\n",
  );
  write(
    &dir,
    "src/view.tgx",
    "export struct Props { title: String }\n\
     export fn Badge({ title }: Props) -> Jsx = <span>{title}</span>\n",
  );
  write(
    &dir,
    "src/main.tg",
    "import { Badge, Props } from './view.tgx'\n\nconsole.log(Badge(Props { title: 'Hi' }))\n",
  );
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "preserve multi-module build failed: {stderr}");
  assert!(
    dir.join("dist/view.jsx").is_file(),
    "preserve build must write dist/view.jsx"
  );
  assert!(
    !dir.join("dist/view.js").exists(),
    "preserve build must not write dist/view.js"
  );
  let main_js = fs::read_to_string(dir.join("dist/main.js")).unwrap();
  assert!(
    main_js.contains("from './view.jsx'"),
    "preserve import specifier must rewrite .tgx to .jsx, got:\n{main_js}"
  );
  assert!(
    !main_js.contains("from './view.js'"),
    "preserve specifier must not point at .js, got:\n{main_js}"
  );

  // Switching out of preserve mode cleans up the stale .jsx output
  // (package-directory builds, not just single-file builds).
  write(&dir, "tsconfig.json", "{ \"compilerOptions\": {} }\n");
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "runtime-mode rebuild failed: {stderr}");
  assert!(
    dir.join("dist/view.js").is_file(),
    "runtime-mode build must write dist/view.js"
  );
  assert!(
    !dir.join("dist/view.jsx").exists() && !dir.join("dist/view.jsx.map").exists(),
    "stale .jsx/.jsx.map must be removed when switching modes"
  );
  let main_js = fs::read_to_string(dir.join("dist/main.js")).unwrap();
  assert!(
    main_js.contains("from './view.js'"),
    "runtime-mode specifier must rewrite .tgx to .js, got:\n{main_js}"
  );

  // Switching back to preserve cleans the stale .js output.
  write(
    &dir,
    "tsconfig.json",
    "{ \"compilerOptions\": { \"jsx\": \"preserve\", \"jsxImportSource\": \"solid-js\" } }\n",
  );
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "preserve rebuild failed: {stderr}");
  assert!(
    dir.join("dist/view.jsx").is_file() && !dir.join("dist/view.js").exists(),
    "stale .js must be removed when switching back to preserve"
  );
}

#[test]
fn build_package_tg_tgx_stem_collision_is_diagnosed() {
  let dir = root("tg-tgx-stem-collision");
  write(&dir, "src/foo.tg", "export fn a() -> Int = 1\n");
  write(&dir, "src/foo.tgx", "export fn b() -> Int = 2\n");

  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 2, "stem collision must exit 2, stderr: {stderr}");
  assert!(
    stderr.contains("collision") && stderr.contains("foo.tg") && stderr.contains("foo.tgx"),
    "the diagnostic must name both inputs, got:\n{stderr}"
  );
  assert!(
    !dir.join("dist/foo.js").exists() && !dir.join("dist/foo.d.ts").exists(),
    "no output may be written for a colliding stem"
  );

  // JSX preserve splits .js/.jsx but the .d.ts (and the stale-output
  // cleanup) still collide, so the diagnostic must remain.
  write(
    &dir,
    "tsconfig.json",
    "{ \"compilerOptions\": { \"jsx\": \"preserve\", \"jsxImportSource\": \"solid-js\" } }\n",
  );
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(
    status, 2,
    "preserve-mode collision must exit 2, stderr: {stderr}"
  );
  assert!(
    stderr.contains("foo.tg") && stderr.contains("foo.tgx"),
    "the diagnostic must name both inputs, got:\n{stderr}"
  );
}

#[test]
fn build_single_file_importing_both_stems_is_diagnosed() {
  let dir = root("tg-tgx-single-collision");
  write(
    &dir,
    "main.tg",
    "import { a } from './foo.tg'\nimport { b } from './foo.tgx'\n\nconsole.log(a() + b())\n",
  );
  write(&dir, "foo.tg", "export fn a() -> Int = 1\n");
  write(&dir, "foo.tgx", "export fn b() -> Int = 2\n");

  let (status, _stdout, stderr) = run(&dir, "main.tg");
  assert_eq!(status, 2, "stem collision must exit 2, stderr: {stderr}");
  assert!(
    stderr.contains("collision") && stderr.contains("foo.tg") && stderr.contains("foo.tgx"),
    "the diagnostic must name both inputs, got:\n{stderr}"
  );
  assert!(
    !dir.join("foo.js").exists() && !dir.join("main.js").exists(),
    "no output may be written for a colliding stem"
  );
}

#[test]
fn build_single_file_ignores_unimported_same_stem_sibling() {
  // A single-file build of one file is unchanged: an unimported
  // same-stem sibling is not part of the build and its output is not
  // written, so there is nothing to collide with.
  let dir = root("tg-tgx-single-sibling");
  write(&dir, "foo.tg", "export fn a() -> Int = 1\n");
  write(&dir, "foo.tgx", "export fn b() -> Int = 2\n");

  let (status, _stdout, stderr) = run(&dir, "foo.tg");
  assert_eq!(status, 0, "single-file build must succeed: {stderr}");
  let js = fs::read_to_string(dir.join("foo.js")).unwrap();
  assert!(js.contains("return 1"), "foo.js is foo.tg's output:\n{js}");
}

/// Every regular file under `dir`, as sorted `/` paths relative to it.
fn files_under(dir: &Path) -> Vec<String> {
  fn walk(base: &Path, current: &Path, out: &mut Vec<String>) {
    for entry in fs::read_dir(current).unwrap().filter_map(Result::ok) {
      let path = entry.path();
      if path.is_dir() {
        walk(base, &path, out);
      } else {
        out.push(
          path
            .strip_prefix(base)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/"),
        );
      }
    }
  }
  let mut out = Vec::new();
  walk(dir, dir, &mut out);
  out.sort();
  out
}

#[test]
fn single_file_out_dir_contains_modules_imported_from_above_the_entry() {
  let dir = root("out-dir-parent-import");
  write(&dir, "x.tg", "export fn helper() -> Int = 41\n");
  write(
    &dir,
    "app/main.tg",
    "import { helper } from '../x.tg'\nconsole.log(helper() + 1)\n",
  );
  let sources = files_under(&dir);
  let out_dir = dir.join("out/dist");
  let build = |entry: &str| {
    Command::new(bin())
      .arg("build")
      .arg(dir.join(entry))
      .arg("--out-dir")
      .arg(&out_dir)
      .output()
      .unwrap()
  };

  let output = build("app/main.tg");
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  // The layout mirrors the sources from their common ancestor, so the
  // module above the entry lands inside --out-dir, not beside it.
  assert_eq!(files_under(&out_dir), [
    "app/main.d.ts",
    "app/main.js",
    "app/main.js.map",
    "x.d.ts",
    "x.js",
    "x.js.map",
  ]);
  assert_eq!(
    files_under(&dir.join("out")).len(),
    6,
    "nothing beside dist/"
  );
  let node = Command::new("node")
    .arg(out_dir.join("app/main.js"))
    .output()
    .unwrap();
  assert_eq!(String::from_utf8_lossy(&node.stdout), "42\n");

  // A failing build removes its stale outputs, again only inside --out-dir.
  write(&dir, "out/x.js", "keep me\n");
  write(
    &dir,
    "app/main.tg",
    "import { helper } from '../x.tg'\nconsole.log(nope)\n",
  );
  let output = build("app/main.tg");
  assert_eq!(output.status.code(), Some(1));
  assert_eq!(files_under(&dir.join("out")), ["x.js"]);
  assert_eq!(
    fs::read_to_string(dir.join("out/x.js")).unwrap(),
    "keep me\n"
  );
  fs::remove_file(dir.join("out/x.js")).unwrap();
  let mut remaining = files_under(&dir);
  remaining.retain(|path| !path.starts_with("out/"));
  assert_eq!(remaining, sources, "the sources are untouched");
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn build_package_emits_computed_side_effects() {
  // ADR-0016: `dist/package.json` carries `sideEffects` computed
  // from effectful top-level code — false when none, true when
  // every module, else the effectful modules.
  let dir = root("side-effects-pure");
  write(
    &dir,
    "src/math.tg",
    "export fn add(a: Int, b: Int) -> Int = a + b\n",
  );
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "pure package build failed: {stderr}");
  assert_eq!(
    fs::read_to_string(dir.join("dist/package.json")).unwrap(),
    "{\"sideEffects\":false}\n"
  );

  // Mixed: main logs at top level, math stays pure.
  let dir = root("side-effects-mixed");
  write(&dir, "src/main.tg", MAIN);
  write(&dir, "src/math.tg", MATH);
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "mixed package build failed: {stderr}");
  assert_eq!(
    fs::read_to_string(dir.join("dist/package.json")).unwrap(),
    "{\"sideEffects\":[\"./main.js\"]}\n"
  );

  // Every module effectful at top level.
  let dir = root("side-effects-all");
  write(&dir, "src/main.tg", "console.log('hi')\n");
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "effectful package build failed: {stderr}");
  assert_eq!(
    fs::read_to_string(dir.join("dist/package.json")).unwrap(),
    "{\"sideEffects\":true}\n"
  );
}

#[test]
fn build_package_manifest_carries_the_declared_type() {
  // The emitted `package.json` shadows the source manifest inside the
  // output directory. A declared `"type"` must survive as
  // `"type":"module"` (emitted code is always ESM), including a
  // declared `"commonjs"`, which inheriting verbatim would make Node
  // parse the outputs as CommonJS. No declared type: unchanged.
  for (name, manifest, expected) in [
    (
      "type-module",
      "{\"name\":\"app\",\"type\":\"module\"}\n",
      "{\"type\":\"module\",\"sideEffects\":false}\n",
    ),
    (
      "type-commonjs",
      "{\"name\":\"app\",\"type\":\"commonjs\"}\n",
      "{\"type\":\"module\",\"sideEffects\":false}\n",
    ),
    (
      "type-absent",
      "{\"name\":\"app\"}\n",
      "{\"sideEffects\":false}\n",
    ),
  ] {
    let dir = root(name);
    write(&dir, "package.json", manifest);
    write(
      &dir,
      "src/math.tg",
      "export fn add(a: Int, b: Int) -> Int = a + b\n",
    );
    let (status, _stdout, stderr) = run(&dir, ".");
    assert_eq!(status, 0, "{name} package build failed: {stderr}");
    assert_eq!(
      fs::read_to_string(dir.join("dist/package.json")).unwrap(),
      expected,
      "{name} emitted manifest"
    );
  }
}

#[test]
fn package_build_refuses_an_out_dir_that_holds_the_package() {
  // The emitted `package.json` (computed `sideEffects`) sits at the top
  // of the output directory, and a failed build removes it as stale
  // output. Neither may land on a source manifest: the package's own
  // for `--out-dir .`, the enclosing workspace's for `--out-dir ..`.
  let dir = root("out-dir-holds-package");
  let workspace_manifest = "{ \"name\": \"workspace\", \"private\": true }\n";
  let package_manifest = "{ \"name\": \"app\", \"scripts\": { \"build\": \"togi build .\" } }\n";
  write(&dir, "package.json", workspace_manifest);
  write(&dir, "app/package.json", package_manifest);
  let app = dir.join("app");
  let build = |source: &str, out_dir: &str| {
    write(&dir, "app/src/main.tg", source);
    let output = Command::new(bin())
      .current_dir(&app)
      .args(["build", ".", "--out-dir", out_dir])
      .output()
      .unwrap();
    (
      output.status.code().unwrap_or(-1),
      String::from_utf8_lossy(&output.stderr).into_owned(),
    )
  };
  let ok = "console.log(1)\n";
  let broken = "let x: Int = 'no'\n";
  for (source, out_dir) in [(ok, "."), (broken, "."), (ok, ".."), (broken, "..")] {
    let (code, stderr) = build(source, out_dir);
    assert_eq!(code, 2, "--out-dir {out_dir} must be refused: {stderr}");
    assert!(
      stderr.contains("contains the package directory"),
      "--out-dir {out_dir} must say why: {stderr}"
    );
    assert_eq!(
      fs::read_to_string(app.join("package.json")).unwrap(),
      package_manifest,
      "--out-dir {out_dir} must leave the package manifest alone"
    );
    assert_eq!(
      fs::read_to_string(dir.join("package.json")).unwrap(),
      workspace_manifest,
      "--out-dir {out_dir} must leave the workspace manifest alone"
    );
    assert!(
      !app.join("src/main.js").exists() && !dir.join("app/src/main.js").exists(),
      "a refused build writes nothing"
    );
  }
  // A directory inside the package is still a fine output directory.
  let (code, stderr) = build(ok, "out");
  assert_eq!(code, 0, "--out-dir out must build: {stderr}");
  assert!(app.join("out/main.js").exists());
  assert_eq!(
    fs::read_to_string(app.join("out/package.json")).unwrap(),
    "{\"sideEffects\":true}\n"
  );
  assert_eq!(
    fs::read_to_string(app.join("package.json")).unwrap(),
    package_manifest
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_file_out_dir_dot_writes_into_the_current_directory() {
  let dir = root("out-dir-dot");
  write(&dir, "main.tg", "console.log(1)\n");
  let output = Command::new(bin())
    .arg("build")
    .arg(dir.join("main.tg"))
    .arg("--out-dir")
    .arg(".")
    .current_dir(&dir)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(files_under(&dir), [
    "main.d.ts",
    "main.js",
    "main.js.map",
    "main.tg"
  ]);
  let _ = fs::remove_dir_all(&dir);
}

/// `togi build <args>` run in `cwd`: the exit code and stderr.
#[cfg(unix)]
fn build_in(args: &[&str], cwd: &Path) -> (i32, String) {
  let output = Command::new(bin())
    .current_dir(cwd)
    .arg("build")
    .args(args)
    .output()
    .unwrap();
  (
    output.status.code().unwrap_or(-1),
    String::from_utf8_lossy(&output.stderr).into_owned(),
  )
}

#[cfg(unix)]
#[test]
fn package_build_refuses_symlinks_in_the_output_tree() {
  use std::os::unix::fs::symlink;

  let dir = root("output-symlinks");
  let outside = dir.join("outside");
  fs::create_dir_all(&outside).unwrap();
  let ok = "console.log(1)\n";
  let broken = "let x: Int = 'no'\n";

  // A link where an output file goes: the write must not follow it.
  let file_link = dir.join("file-link");
  write(&file_link, "package.json", "{ \"name\": \"a\" }\n");
  write(&file_link, "src/main.tg", ok);
  write(&outside, "victim.txt", "KEEP\n");
  fs::create_dir_all(file_link.join("dist")).unwrap();
  symlink(outside.join("victim.txt"), file_link.join("dist/main.js")).unwrap();
  let (code, stderr) = build_in(&["."], &file_link);
  assert_eq!(code, 2, "a linked output file must be refused: {stderr}");
  assert!(stderr.contains("is a symbolic link"), "{stderr}");
  assert_eq!(
    fs::read_to_string(outside.join("victim.txt")).unwrap(),
    "KEEP\n"
  );

  // A link where an output directory goes: neither writes nor stale
  // removals may pass through it.
  let dir_link = dir.join("dir-link");
  write(&dir_link, "package.json", "{ \"name\": \"b\" }\n");
  write(&dir_link, "src/sub/mod.tg", ok);
  write(&outside, "sub/mod.js", "KEEP\n");
  fs::create_dir_all(dir_link.join("dist")).unwrap();
  symlink(outside.join("sub"), dir_link.join("dist/sub")).unwrap();
  for source in [ok, broken] {
    write(&dir_link, "src/sub/mod.tg", source);
    let (code, stderr) = build_in(&["."], &dir_link);
    assert_eq!(
      code, 2,
      "a linked output directory must be refused: {stderr}"
    );
    assert!(stderr.contains("is a symbolic link"), "{stderr}");
    assert_eq!(
      fs::read_to_string(outside.join("sub/mod.js")).unwrap(),
      "KEEP\n"
    );
    assert_eq!(files_under(&outside.join("sub")), ["mod.js"]);
  }

  // The default `dist` belongs to the package and may not be a link.
  let dist_link = dir.join("dist-link");
  write(&dist_link, "package.json", "{ \"name\": \"c\" }\n");
  write(&dist_link, "src/main.tg", ok);
  fs::create_dir_all(outside.join("dist")).unwrap();
  symlink(outside.join("dist"), dist_link.join("dist")).unwrap();
  let (code, stderr) = build_in(&["."], &dist_link);
  assert_eq!(code, 2, "a linked default dist must be refused: {stderr}");
  assert_eq!(files_under(&outside.join("dist")), Vec::<String>::new());

  // An explicit `--out-dir` is the caller's choice, link or not.
  let explicit = outside.join("explicit");
  fs::create_dir_all(&explicit).unwrap();
  symlink(&explicit, dist_link.join("chosen")).unwrap();
  let (code, stderr) = build_in(&[".", "--out-dir", "chosen"], &dist_link);
  assert_eq!(code, 0, "an explicit linked --out-dir must build: {stderr}");
  assert!(explicit.join("main.js").exists());

  let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn single_file_build_refuses_symlinks_in_the_output_tree() {
  use std::os::unix::fs::symlink;

  let dir = root("output-symlinks-single");
  let outside = dir.join("outside");
  write(&outside, "victim.txt", "KEEP\n");
  fs::create_dir_all(outside.join("sub")).unwrap();
  let ok = "console.log(1)\n";
  let broken = "let x: Int = 'no'\n";

  // Single file, in place: the output beside the source is checked.
  let single = dir.join("single");
  write(&single, "x.tg", ok);
  symlink(outside.join("victim.txt"), single.join("x.js")).unwrap();
  let (code, stderr) = build_in(&["x.tg"], &single);
  assert_eq!(
    code, 2,
    "a linked in-place output must be refused: {stderr}"
  );
  assert_eq!(
    fs::read_to_string(outside.join("victim.txt")).unwrap(),
    "KEEP\n"
  );
  // togi never writes a link, so a failed build leaves this one alone,
  // and its target too.
  write(&single, "x.tg", broken);
  let (code, _) = build_in(&["x.tg"], &single);
  assert_eq!(code, 1);
  assert_eq!(
    fs::read_link(single.join("x.js")).unwrap(),
    outside.join("victim.txt")
  );
  assert_eq!(
    fs::read_to_string(outside.join("victim.txt")).unwrap(),
    "KEEP\n"
  );

  // Single file with `--out-dir .`: outputs are relative to the
  // current directory, and links below it are still refused.
  let dot = dir.join("dot");
  write(&dot, "src/y.tg", ok);
  write(&dot, "main.tg", "import './src/y.tg'\n");
  symlink(outside.join("sub"), dot.join("out")).unwrap();
  let (code, stderr) = build_in(&["main.tg", "--out-dir", "."], &dot);
  assert_eq!(code, 0, "{stderr}");
  fs::remove_file(dot.join("src/y.js")).unwrap();
  symlink(outside.join("victim.txt"), dot.join("src/y.js")).unwrap();
  let (code, stderr) = build_in(&["main.tg", "--out-dir", "."], &dot);
  assert_eq!(
    code, 2,
    "a link under --out-dir . must be refused: {stderr}"
  );
  assert_eq!(
    fs::read_to_string(outside.join("victim.txt")).unwrap(),
    "KEEP\n"
  );
  let _ = fs::remove_dir_all(&dir);
}

/// Files no togi build writes, though a build of `util.tg` would use
/// their names. The `.js` is what `tsc` emits for a `util.ts`.
const FOREIGN: &[(&str, &str)] = &[
  (
    "util.js",
    "export const a = 1;\n//# sourceMappingURL=util.js.map\n",
  ),
  (
    "util.js.map",
    "{\"version\":3,\"sources\":[\"util.ts\"],\"names\":[],\"mappings\":\"\"}",
  ),
  ("util.jsx", "export const View = () => <p />;\n"),
  ("util.d.ts", "export declare const a: number;\n"),
];

#[test]
fn failed_build_leaves_foreign_files_alone() {
  let dir = root("foreign-failed");
  let broken = "export fn f() -> Int = nope\n";
  write(&dir, "util.tg", broken);
  write(&dir, "pkg/src/util.tg", broken);
  let manifest = "{ \"name\": \"mine\" }\n";
  write(&dir, "pkg/dist/package.json", manifest);
  for (name, text) in FOREIGN {
    write(&dir, name, text);
    write(&dir, &format!("pkg/dist/{name}"), text);
  }
  for target in ["util.tg", "pkg"] {
    let (status, _stdout, stderr) = run(&dir, target);
    assert_eq!(status, 1, "{stderr}");
    assert!(!stderr.contains("removed stale output"), "{stderr}");
  }
  for (name, text) in FOREIGN {
    assert_eq!(&fs::read_to_string(dir.join(name)).unwrap(), text);
    assert_eq!(
      &fs::read_to_string(dir.join("pkg/dist").join(name)).unwrap(),
      text
    );
  }
  assert_eq!(
    fs::read_to_string(dir.join("pkg/dist/package.json")).unwrap(),
    manifest
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn build_refuses_to_overwrite_a_foreign_file_and_writes_nothing() {
  let ok = "export fn f() -> Int = 1\n";
  for (name, text) in FOREIGN {
    let dir = root("foreign-overwrite");
    write(&dir, "util.tg", ok);
    write(&dir, "pkg/src/util.tg", ok);
    write(&dir, "pkg/src/a.tg", ok);
    write(&dir, name, text);
    write(&dir, &format!("pkg/dist/{name}"), text);
    for target in ["util.tg", "pkg"] {
      let (status, _stdout, stderr) = run(&dir, target);
      // A `.jsx` is in nobody's way: this build writes `.js`.
      if *name == "util.jsx" {
        assert_eq!(status, 0, "{target}: {stderr}");
      } else {
        assert_eq!(status, 2, "{target}, {name}: {stderr}");
        assert!(
          stderr.contains(name) && stderr.contains("not written by togi"),
          "{stderr}"
        );
      }
    }
    if *name != "util.jsx" {
      assert_eq!(files_under(&dir.join("pkg/dist")), [*name]);
    }
    assert_eq!(&fs::read_to_string(dir.join(name)).unwrap(), text);
    assert_eq!(
      &fs::read_to_string(dir.join("pkg/dist").join(name)).unwrap(),
      text
    );
    let _ = fs::remove_dir_all(&dir);
  }
}

#[test]
fn package_build_refuses_to_overwrite_a_foreign_manifest() {
  let dir = root("foreign-manifest");
  write(&dir, "src/main.tg", "console.log(1)\n");
  let manifest = "{ \"type\": \"module\" }\n";
  write(&dir, "dist/package.json", manifest);
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 2, "{stderr}");
  assert!(stderr.contains("not written by togi"), "{stderr}");
  assert_eq!(files_under(&dir.join("dist")), ["package.json"]);
  assert_eq!(
    fs::read_to_string(dir.join("dist/package.json")).unwrap(),
    manifest
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn build_replaces_output_an_earlier_togi_wrote() {
  // The bytes togi has emitted since before builds checked for them.
  let dir = root("older-output");
  write(&dir, "src/util.tg", "export fn f() -> Int = 2\n");
  write(
    &dir,
    "dist/util.js",
    "export function f() {\n  return 1;\n}\n//# sourceMappingURL=util.js.map\n",
  );
  write(
    &dir,
    "dist/util.js.map",
    "{\"version\":3,\"names\":[],\"sources\":[\"util.tg\"],\"mappings\":\"\"}",
  );
  write(
    &dir,
    "dist/util.d.ts",
    "/** @togi-interface 1 */\n\nexport function f(): number;\n",
  );
  write(&dir, "dist/package.json", "{\"sideEffects\":false}\n");
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "{stderr}");
  let js = fs::read_to_string(dir.join("dist/util.js")).unwrap();
  assert!(js.contains("return 2"), "{js}");

  // Without the map, the `.d.ts` still identifies the `.js`.
  fs::remove_file(dir.join("dist/util.js.map")).unwrap();
  let (status, _stdout, stderr) = run(&dir, ".");
  assert_eq!(status, 0, "{stderr}");
  let _ = fs::remove_dir_all(&dir);
}
