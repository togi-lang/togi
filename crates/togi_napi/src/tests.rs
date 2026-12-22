use std::{
  fs,
  path::{Path, PathBuf},
  time::{SystemTime, UNIX_EPOCH},
};

use super::Compiler;

fn root(name: &str) -> PathBuf {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let dir = std::env::temp_dir().join(format!("togi-napi-{name}-{}-{nanos}", std::process::id()));
  fs::create_dir_all(&dir).expect("create temp dir");
  dir
}

fn write(dir: &Path, rel: &str, text: &str) {
  let path = dir.join(rel);
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent).expect("create parent dir");
  }
  fs::write(&path, text).expect("write fixture");
}

fn cleanup(dir: &Path) {
  let _ = fs::remove_dir_all(dir);
}

#[test]
fn compiles_a_single_file() {
  let dir = root("single");
  write(
    &dir,
    "math.tg",
    "export fn add(a: Int, b: Int) -> Int = a + b\n",
  );
  let mut compiler = Compiler::new();
  let output = compiler
    .compile_file(dir.join("math.tg").display().to_string())
    .expect("single file compiles");
  assert!(output.code.contains("add"), "code:\n{}", output.code);
  assert!(output.dts.contains("add"), "dts:\n{}", output.dts);
  let parsed: serde_json::Value =
    serde_json::from_str(&output.map).expect("source map is valid JSON");
  assert_eq!(parsed["version"], 3, "map: {}", output.map);
  cleanup(&dir);
}

#[test]
fn resolves_jsx_config_from_the_entry_directory() {
  let dir = root("jsx-preserve");
  write(
    &dir,
    "tsconfig.json",
    "{ \"compilerOptions\": { \"jsx\": \"preserve\", \"jsxImportSource\": \"solid-js\" } }\n",
  );
  write(
    &dir,
    "view.tgx",
    "export fn Badge() -> Jsx = <span>hi</span>\n",
  );
  let mut compiler = Compiler::new();
  let output = compiler
    .compile_file(dir.join("view.tgx").display().to_string())
    .expect("preserved JSX compiles");
  assert!(
    output.jsx_preserved,
    "jsx preserved, code:\n{}",
    output.code
  );
  assert!(
    output.code.contains("<span>"),
    "native JSX must be preserved:\n{}",
    output.code
  );
  cleanup(&dir);
}

#[test]
fn recompiles_a_multi_file_graph_after_invalidate() {
  let dir = root("multi");
  write(&dir, "dep.tg", "export fn value() -> Int = 1\n");
  write(
    &dir,
    "main.tg",
    "import { value } from './dep.tg'\n\nexport fn main() -> Int = value()\n",
  );
  let mut compiler = Compiler::new();
  let main_path = dir.join("main.tg").display().to_string();
  let first = compiler
    .compile_file(main_path.clone())
    .expect("multi-file graph compiles");
  assert!(first.code.contains("value"), "main code:\n{}", first.code);

  // Edit the dependency, invalidate it, and the new output (and
  // the graph's type checking) must reflect the edit.
  write(&dir, "dep.tg", "export fn value() -> Int = 2\n");
  compiler.invalidate(dir.join("dep.tg").display().to_string());
  let dep_output = compiler
    .compile_file(dir.join("dep.tg").display().to_string())
    .expect("edited dependency compiles");
  assert!(
    dep_output.code.contains('2'),
    "edited dep code:\n{}",
    dep_output.code
  );
  compiler
    .compile_file(main_path.clone())
    .expect("graph still compiles after the edit");

  // A type-changing edit to the dependency must fail the graph.
  write(&dir, "dep.tg", "export fn value() -> String = 'two'\n");
  compiler.invalidate(dir.join("dep.tg").display().to_string());
  let error = compiler
    .compile_file(main_path)
    .expect_err("type-changing edit must fail");
  let rendered = error.to_string();
  assert!(
    rendered.contains("togi/") || rendered.contains("value"),
    "error must render diagnostics, got: {rendered}"
  );
  cleanup(&dir);
}

#[test]
fn returns_error_with_diagnostics_on_a_type_error() {
  let dir = root("error");
  write(
    &dir,
    "broken.tg",
    "export fn add(a: Int, b: Int) -> Int = a + nope\n",
  );
  let mut compiler = Compiler::new();
  let error = compiler
    .compile_file(dir.join("broken.tg").display().to_string())
    .expect_err("type error must be reported");
  let rendered = error.to_string();
  assert!(
    rendered.contains("nope") || rendered.contains("togi/"),
    "error must name the problem, got: {rendered}"
  );
  cleanup(&dir);
}

#[test]
fn an_error_shows_the_frame_of_the_other_file() {
  let dir = root("origin");
  write(
    &dir,
    "format.tg",
    "fn formatMoney(n: Int) {\n  console.log(n)\n}\n\nexport { formatMoney }\n",
  );
  write(
    &dir,
    "pricing.tg",
    "import { formatMoney } from './format.tg'\n\n\
     export fn price(n: Int) -> () {\n  formatMoney(n)\n}\n",
  );
  let mut compiler = Compiler::new();
  let Err(error) = compiler.compile_file(dir.join("pricing.tg").display().to_string()) else {
    panic!("a missing row is an error");
  };
  let error = error.to_string();
  assert!(error.contains("[format.tg:2:3]"), "{error}");
  assert!(error.contains("2 │   console.log(n)\n"), "{error}");
  cleanup(&dir);
}
