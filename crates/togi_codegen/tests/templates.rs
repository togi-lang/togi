//! String and template redesign (S1): plain single-quoted strings are
//! literal (braces included), backtick templates interpolate, and tagged
//! templates pass values straight to the tag — raw quasis preserved.

use std::{env, fs, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn module(source: &str) -> (Database, Package, SourceFile) {
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  (db, package, file)
}

fn emit(source: &str) -> String {
  let (db, package, file) = module(source);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "source must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render("m.tg", source))
      .collect::<String>()
  );
  togi_codegen::emit_js(&db, package, file)
    .code
    .expect("emission must produce code")
}

fn has_node() -> bool {
  Command::new("node")
    .arg("--version")
    .output()
    .is_ok_and(|output| output.status.success())
}

fn run_node(name: &str, code: &str, script: &str) -> String {
  run_node_with_files(name, code, script, &[])
}

fn run_node_with_files(name: &str, code: &str, script: &str, files: &[(&str, &str)]) -> String {
  let dir = env::temp_dir().join(format!("togi-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  fs::write(dir.join("m.js"), code).unwrap();
  for (file_name, contents) in files {
    fs::write(dir.join(file_name), contents).unwrap();
  }
  fs::write(dir.join("run.mjs"), script).unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let _ = fs::remove_dir_all(&dir);
  assert!(
    output.status.success(),
    "node must run the emitted JavaScript, stderr:\n{}\n{code}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn plain_strings_keep_braces_literal() {
  if !has_node() {
    return;
  }
  let code = emit(
    "let json = '{\"a\": 1}'\n\
     let braces = '{name} and {}'\n\
     console.log(json)\n\
     console.log(braces)\n",
  );
  let stdout = run_node("plain-braces", &code, "import './m.js';\n");
  assert_eq!(stdout, "{\"a\": 1}\n{name} and {}\n");
}

#[test]
fn untagged_template_interpolates_with_inspect() {
  if !has_node() {
    return;
  }
  let source = "#[derive(Inspect)]\n\
                struct Point { x: Int, y: Int }\n\
                export fn show(p: Point, n: Int) -> String = `p=${p} n=${n}`\n";
  let code = emit(source);
  let stdout = run_node(
    "untagged-inspect",
    &code,
    "import * as m from './m.js';\nconsole.log(m.show({ x: 1, y: 2 }, 42));\n",
  );
  assert_eq!(stdout, "p=Point { x: 1, y: 2 } n=42\n", "{code}");
}

#[test]
fn string_raw_preserves_backslashes() {
  if !has_node() {
    return;
  }
  let code = emit("export fn pattern() -> String = String.raw`\\d+`\n");
  let stdout = run_node(
    "string-raw",
    &code,
    "import * as m from './m.js';\nconsole.log(m.pattern());\n",
  );
  assert_eq!(stdout, "\\d+\n", "{code}");
}

#[test]
fn togi_tag_receives_values_directly() {
  if !has_node() {
    return;
  }
  // No Inspect bound on the tag's arguments: a struct without Inspect
  // passes straight through to the tag.
  let source = "struct Box { v: Int }\n\
                fn tag(strings: Array<String>, b: Box) -> String {\n\
                \x20 strings[0].length.toString() + ':' + b.v.toString() + strings[1]\n\
                }\n\
                export fn make() -> String with Js = tag`v=${Box { v: 7 }}!`\n";
  let code = emit(source);
  let stdout = run_node(
    "togi-tag",
    &code,
    "import * as m from './m.js';\nconsole.log(m.make());\n",
  );
  assert_eq!(stdout, "2:7!\n", "{code}");
}

#[test]
fn extern_tag_from_js_runs() {
  if !has_node() {
    return;
  }
  let source = "import { sql } from './tag.js'\n\
                export fn q(id: Int) -> String with Js = sql`SELECT ${id} END`\n";
  let code = emit(source);
  let stdout = run_node_with_files(
    "extern-tag",
    &code,
    "import * as m from './m.js';\nconsole.log(m.q(5));\n",
    &[(
      "tag.js",
      "export function sql(strings, ...values) {\n\
         return strings.join('|') + '::' + values.join(',');\n\
       }\n",
    )],
  );
  assert_eq!(stdout, "SELECT | END::5\n", "{code}");
}

#[test]
fn tagged_template_interpolation_copies_collections() {
  if !has_node() {
    return;
  }
  // ADR-0006: the tag receives a copy of `xs`, so pushing to `xs`
  // afterwards does not change what the tag kept.
  let source = "fn keep(strings: Array<String>, xs: Array<Int>) -> Array<Int> = xs\n\
                export fn make() -> Array<Int> {\n\
                \x20 let mut xs = [1]\n\
                \x20 let ys = keep`${xs}`\n\
                \x20 xs.push(2)\n\
                \x20 ys\n\
                }\n";
  let code = emit(source);
  let stdout = run_node(
    "tagged-copy",
    &code,
    "import * as m from './m.js';\nconsole.log(JSON.stringify(m.make()));\n",
  );
  assert_eq!(stdout, "[1]\n", "{code}");
}

#[test]
fn effectful_togi_tag_runs_under_handle() {
  if !has_node() {
    return;
  }
  // A togi tag performing `Log` lowers as a normal call (with
  // evidence), so a `handle` around the tagged template sees the
  // operation.
  let source = "effect Log { fn log(message: String) -> () }\n\
                fn label(strings: Array<String>, v: Int) -> String with Log {\n\
                \x20 log('tagged')\n\
                \x20 strings[0] + `v=${v}`\n\
                }\n\
                export fn make() -> String with Js = handle label`n=${42}` {\n\
                \x20 log(message) => {\n\
                \x20   console.log(message)\n\
                \x20 }\n\
                }\n";
  let code = emit(source);
  let stdout = run_node(
    "effectful-tag",
    &code,
    "import * as m from './m.js';\nconsole.log(m.make());\n",
  );
  assert_eq!(stdout, "tagged\nn=v=42\n", "{code}");
}

#[test]
fn awaited_tag_makes_template_async() {
  if !has_node() {
    return;
  }
  // The tag itself is awaited: the enclosing function is `async`
  // and the emitted JavaScript awaits the tag factory.
  let source = "fn getTag() -> (fn(Array<String>, Int) -> String) with Async =\n\
                \x20 (strings, v) => strings[0] + `v=${v}`\n\
                export fn make() -> String with Async = (getTag().await)`n=${42}`\n";
  let code = emit(source);
  assert!(code.contains("await"), "expected an await in:\n{code}");
  let stdout = run_node(
    "awaited-tag",
    &code,
    "import * as m from './m.js';\nconsole.log(await m.make());\n",
  );
  assert_eq!(stdout, "n=v=42\n", "{code}");
}
