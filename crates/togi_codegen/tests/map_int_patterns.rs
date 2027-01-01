//! Round 1 syntax polish: typed `Map<K, V>` iteration entries and
//! the `Int(n)` runtime type-test pattern.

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
  let dir = env::temp_dir().join(format!("togi-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  fs::write(dir.join("m.js"), code).unwrap();
  fs::write(dir.join("run.mjs"), script).unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node {name} test failed: {stdout}\n{stderr}"
  );
  stdout
}

const SOURCE: &str = "export fn classify(v: Unknown) -> String = match v {\nInt(n) => `int ${n}`\n_ => 'other'\n}\nexport fn classifyNumber(n: Number) -> String = match n {\nInt(i) => `int ${i}`\n_ => 'number'\n}\nexport fn sumEntries() -> Number with Js {\nlet mut totals: Map<String, Number> = Map::new()\ntotals.set('ada', 1.5)\ntotals.set('ben', 2.5)\nlet mut total = 0\nfor [user, amount] in totals {\nconsole.log(`entry ${user}`)\ntotal = total + amount\n}\ntotal\n}\nexport fn sumTuples() -> Int with Js {\nlet mut counts: Map<String, Int> = Map::new()\ncounts.set('ada', 3)\ncounts.set('ben', 4)\nlet mut total = 0\nfor (user, count) in counts {\nconsole.log(`count ${user}`)\ntotal = total + count\n}\ntotal\n}\n";

#[test]
fn map_iteration_and_int_pattern_lower_and_run() {
  let code = emit(SOURCE);
  assert!(
    code.contains("Number.isSafeInteger"),
    "Int(n) must emit a Number.isSafeInteger test:\n{code}"
  );
  assert!(
    code.contains("of") && code.contains('['),
    "Map iteration must emit a for-of destructuring loop:\n{code}"
  );
  if !has_node() {
    eprintln!("skipping node map/int-pattern test: no node on PATH");
    return;
  }
  let stdout = run_node(
    "map-int-patterns",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.classify(42));\n\
     console.log(m.classify(0));\n\
     console.log(m.classify(-42));\n\
     console.log(m.classify(1.5));\n\
     console.log(m.classify(NaN));\n\
     console.log(m.classify('42'));\n\
     console.log(m.classify(Infinity));\n\
     console.log(m.classifyNumber(7));\n\
     console.log(m.classifyNumber(7.25));\n\
     console.log('sum', m.sumEntries());\n\
     console.log('tuple-sum', m.sumTuples());\n",
  );
  assert_eq!(
    stdout,
    "int 42\nint 0\nint -42\nother\nother\nother\nother\n\
     int 7\nnumber\nentry ada\nentry ben\nsum 4\ncount ada\ncount ben\ntuple-sum 7\n",
    "map/int-pattern results:\n{stdout}\n{code}"
  );
}
