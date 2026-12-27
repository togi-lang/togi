//! A binding or parameter whose name is reserved in a JavaScript
//! module (`package`, Sonner-style strict-mode words, …) is renamed
//! in the emitted JavaScript; exports keep their public name through
//! an alias (`export { package_ as package }`), and the `.d.ts`
//! agrees with the exported names. Record field names are untouched.
//! Emitted modules are checked by importing them in Node as ES
//! modules, not only by reading the text.

use std::{env, fs, path::Path, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn module(source: &str) -> (Database, Package, SourceFile) {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  (db, package, file)
}

fn emit(source: &str) -> (String, String) {
  let (db, package, file) = module(source);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "must compile cleanly: {diagnostics:?}"
  );
  let js = togi_codegen::emit_js(&db, package, file)
    .code
    .expect("clean module emits code");
  let dts = togi_dts::emit_dts(&db, package, file).expect("clean module emits declarations");
  (js, dts)
}

/// Imports the emitted module in Node and evaluates `expression`
/// with the namespace bound to `m`; returns stdout (trimmed).
fn import_eval(js: &str, expression: &str) -> String {
  static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
  let dir = env::temp_dir().join(format!("togi-reserved-{}-{unique}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  let path = dir.join("main.mjs");
  fs::write(&path, js).unwrap();
  let script = format!(
    "import * as m from {path:?};\nconsole.log({expression});\n",
    path = path.display().to_string()
  );
  let output = Command::new("node")
    .arg("--input-type=module")
    .arg("-e")
    .arg(script)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "node import failed: {}\njs:\n{js}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
fn reserved_parameter_and_top_level_let_are_renamed() {
  // The audit repro (`docs/audit/2026-12-22-review/repro/ge_reserved_word.tg`).
  let (js, _dts) = emit(
    "fn f(package: Int) -> Int = package + 1\n\
     let package = f(1)\n\
     export fn g() -> Int = package\n",
  );
  assert!(js.contains("function f(package_"), "param renamed:\n{js}");
  assert!(!js.contains("(package:"), "no reserved binding:\n{js}");
  assert_eq!(import_eval(&js, "m.g()"), "2");
}

#[test]
fn exported_reserved_function_keeps_its_public_name() {
  let (js, dts) = emit("export fn delete(package: Int) -> Int = package\n");
  assert!(
    js.contains("function delete_(package_)"),
    "declaration renamed:\n{js}"
  );
  assert!(
    js.contains("export { delete_ as delete }"),
    "export alias keeps the public name:\n{js}"
  );
  assert_eq!(import_eval(&js, "m.delete(41)"), "41");
  assert_eq!(import_eval(&js, "Object.keys(m).join(',')"), "delete");
  // The `.d.ts` agrees with the exported names and stays valid.
  assert!(
    dts.contains("function delete_") && dts.contains("delete_ as delete"),
    ".d.ts alias:\n{dts}"
  );
  assert!(
    !dts.contains("function delete("),
    "no reserved decl:\n{dts}"
  );
}

#[test]
fn reserved_locals_patterns_closures_and_fields() {
  let (js, _dts) = emit(
    "struct R { package: Int, interface: Int }\n\
     export fn scoped(r: R, package: Int) -> Int {\n\
       let interface = package + 1\n\
       let bump = (static: Int) => static + interface\n\
       match r {\n\
         R { package, interface } => bump(package) + interface,\n\
       }\n\
     }\n\
     export fn fields() -> Int {\n\
       let r = R { package: 40, interface: 2 }\n\
       r.package + r.interface\n\
     }\n",
  );
  // Field names stay untouched; bindings are renamed.
  assert!(js.contains("package: 40"), "field key untouched:\n{js}");
  assert!(
    js.contains("r.package") && js.contains("r.interface"),
    "pattern keys untouched:\n{js}"
  );
  assert_eq!(
    import_eval(&js, "m.scoped({ package: 1, interface: 2 }, 10)"),
    "14"
  );
  assert_eq!(import_eval(&js, "m.fields()"), "42");
}

#[test]
fn reserved_rename_avoids_a_user_binding_with_the_suffix() {
  let (js, _dts) = emit("export fn f(package: Int, package_: Int) -> Int = package + package_\n");
  assert_eq!(import_eval(&js, "m.f(1, 2)"), "3");
  assert!(
    !js.contains("f(package_, package_)"),
    "renames must not collide:\n{js}"
  );
}

#[test]
fn listed_reserved_let_export_keeps_its_public_name() {
  let (js, dts) = emit("let package = 7\nexport { package }\n");
  assert!(
    js.contains("export { package_ as package }"),
    "export alias keeps the public name:\n{js}"
  );
  assert_eq!(import_eval(&js, "m.package"), "7");
  assert!(
    dts.contains("package_ as package"),
    ".d.ts alias agrees:\n{dts}"
  );
  assert!(
    !dts.contains("const package:"),
    "no reserved declaration:\n{dts}"
  );
}

#[test]
fn reserved_word_module_path_is_a_valid_es_module() {
  // Several reserved words across binding kinds in one module must
  // still load as an ES module and behave.
  let source = Path::new(env!("CARGO_MANIFEST_DIR"))
    .join("../../docs/audit/2026-12-22-review/repro/ge_reserved_word.tg");
  let text = fs::read_to_string(&source)
    .unwrap_or_else(|_| "fn f(package: Int) -> Int = package + 1\nlet package = f(1)\nexport fn g() -> Int = package\n".to_owned());
  let (js, _dts) = emit(&text);
  assert_eq!(import_eval(&js, "m.g()"), "2");
}
