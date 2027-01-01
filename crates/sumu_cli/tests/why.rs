//! `sumu why` end-to-end against the built binary.

use std::{
  env,
  fs,
  path::{Path, PathBuf},
  process::Command,
};

/// A temporary directory that is removed when the test ends.
struct Project(PathBuf);

impl Project {
  fn new(name: &str, files: &[(&str, &str)]) -> Self {
    let root = env::temp_dir().join(format!("sumu-cli-why-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    for (rel, text) in files {
      let path = root.join(rel);
      fs::create_dir_all(path.parent().unwrap()).unwrap();
      fs::write(path, text).unwrap();
    }
    Self(root)
  }

  /// `sumu why <args>` run in the project directory.
  fn why(&self, args: &[&str]) -> (i32, String, String) {
    run_why(&self.0, args)
  }
}

impl Drop for Project {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}

fn run_why(dir: &Path, args: &[&str]) -> (i32, String, String) {
  let output = Command::new(env!("CARGO_BIN_EXE_sumu"))
    .current_dir(dir)
    .arg("why")
    .args(args)
    .output()
    .unwrap();
  (
    output.status.code().unwrap_or(-1),
    String::from_utf8(output.stdout).unwrap(),
    String::from_utf8(output.stderr).unwrap(),
  )
}

/// Asserts a successful run with nothing on stderr and returns stdout.
fn explain(project: &Project, args: &[&str]) -> String {
  let (status, stdout, stderr) = project.why(args);
  assert_eq!((status, stderr.as_str()), (0, ""), "{args:?}: {stdout}");
  stdout
}

/// Asserts exit code 2 with nothing on stdout and returns stderr.
fn fail(project: &Project, args: &[&str]) -> String {
  let (status, stdout, stderr) = project.why(args);
  assert_eq!((status, stdout.as_str()), (2, ""), "{args:?}: {stderr}");
  stderr
}

const FORMAT: &str = "fn formatMoney(cents: Int) -> String {\n  debugLog(`cents=${cents}`)\n  `${cents / 100}`\n}\n\nfn debugLog(msg: String) -> () {\n  console.log(msg)\n}\n\nexport { formatMoney }\n";

const PRICING: &str = "import { formatMoney } from './format.tg'

export fn price(cents: Int) -> String = formatMoney(cents)
";

const PRICE_TEXT: &str = "price (pricing.tg:3:11) performs Js:
  1. pricing.tg:3:41  calls `formatMoney`
  2. format.tg:2:3    calls `debugLog`
  3. format.tg:7:3    extern call `console.log` [origin: Js]
";

#[test]
fn single_file() {
  let project = Project::new("single", &[(
    "main.tg",
    "fn say() -> () = console.log('a')\n",
  )]);
  assert_eq!(
    explain(&project, &["main.tg", "say"]),
    "say (main.tg:1:4) performs Js:
  1. main.tg:1:18  extern call `console.log` [origin: Js]
"
  );
}

#[test]
fn cross_module_chain_in_text_and_json() {
  let project = Project::new("cross", &[
    ("src/format.tg", FORMAT),
    ("src/pricing.tg", PRICING),
  ]);
  assert_eq!(explain(&project, &["src/pricing.tg", "price"]), PRICE_TEXT);
  assert_eq!(explain(&project, &[".", "price"]), PRICE_TEXT);
  assert_eq!(
    explain(&project, &[".", "price", "--effect", "Js", "--json"]),
    concat!(
      r#"{"symbol":"price","file":"pricing.tg","line":3,"column":11,"effects":[{"effect":"Js","#,
      r#""truncated":false,"chains":[["#,
      r#"{"file":"pricing.tg","line":3,"column":41,"range":{"start":83,"end":101},"kind":"call","target":"formatMoney"},"#,
      r#"{"file":"format.tg","line":2,"column":3,"range":{"start":41,"end":67},"kind":"call","target":"debugLog"},"#,
      r#"{"file":"format.tg","line":7,"column":3,"range":{"start":125,"end":141},"kind":"extern_call","target":"console.log"}"#,
      "]]}]}\n"
    )
  );
}

#[test]
fn columns_count_characters() {
  let project = Project::new("unicode", &[(
    "main.tg",
    "fn say() -> String = '研ぎ' + String(Math.random())\n",
  )]);
  let json = explain(&project, &["main.tg", "say", "--json"]);
  // `String(` starts at byte 33 and at character column 29.
  assert!(
    json.contains(r#""line":1,"column":29,"range":{"start":32,"#),
    "{json}"
  );
  assert_eq!(
    explain(&project, &["main.tg", "say"]),
    "say (main.tg:1:4) performs Js:
  1. main.tg:1:29  extern call `String` [origin: Js]
"
  );
}

const METHODS: &str = "struct Counter { n: Int }
struct Other { n: Int }
fn Counter::inc(self) -> () = console.log(self.n)
fn Other::inc(self) -> () = ()
fn Other::reset(self) -> () = ()
";

#[test]
fn methods_by_type_and_name() {
  let project = Project::new("methods", &[("main.tg", METHODS)]);
  let expected = "Counter::inc (main.tg:3:13) performs Js:
  1. main.tg:3:31  extern call `console.log` [origin: Js]
";
  assert_eq!(explain(&project, &["main.tg", "Counter::inc"]), expected);
  // A bare name matches when exactly one method has it.
  assert_eq!(
    explain(&project, &["main.tg", "reset"]),
    "Other::reset performs no effects\n"
  );
  assert_eq!(
    fail(&project, &["main.tg", "inc"]),
    "error: `inc` matches more than one function:
  main.tg#Counter::inc (main.tg:3:13)
  main.tg#Other::inc (main.tg:4:11)
"
  );
}

#[test]
fn receiver_with_several_segments() {
  let project = Project::new("segments", &[(
    "main.tg",
    "fn shapes.Shape::area(self) -> Int = 1\n",
  )]);
  // `shapes` is not declared, so the module has errors.
  let (status, stdout, stderr) = project.why(&["main.tg", "shapes::Shape::area"]);
  assert_eq!(
    (status, stdout.as_str()),
    (0, "shapes::Shape::area performs no effects\n")
  );
  assert_eq!(
    stderr,
    "note: main.tg has errors, so this result can be incomplete; `sumu check` shows the errors\n"
  );
}

#[test]
fn file_prefix() {
  let project = Project::new("prefix", &[
    ("src/format.tg", METHODS),
    ("src/main.tg", "fn main() -> () = ()\n"),
  ]);
  for prefix in [
    "format.tg",
    "src/format.tg",
    "./format.tg",
    "./src/format.tg",
  ] {
    let query = format!("{prefix}#Counter::inc");
    let stdout = explain(&project, &[".", &query]);
    assert!(
      stdout.starts_with("Counter::inc (format.tg:3:13)"),
      "{stdout}"
    );
  }
  // A path that resolves from the current directory to a loaded file.
  let (status, stdout, stderr) = run_why(&project.0.join("src"), &[
    "..",
    "../src/format.tg#Counter::inc",
  ]);
  assert_eq!((status, stderr.as_str()), (0, ""));
  assert!(
    stdout.starts_with("Counter::inc (format.tg:3:13)"),
    "{stdout}"
  );
  for prefix in ["mat.tg", "other/format.tg", "nope.tg"] {
    let query = format!("{prefix}#main");
    assert_eq!(
      fail(&project, &[".", &query]),
      format!(
        "error: no loaded file matches `{prefix}`; the loaded files are:\n  format.tg\n  main.tg\n"
      )
    );
  }
}

#[test]
fn ambiguous_and_unknown_symbols() {
  let project = Project::new("ambiguous", &[
    ("src/a.tg", "fn helper() -> () = ()\n"),
    ("src/b.tg", "fn helper() -> () = ()\n"),
  ]);
  assert_eq!(
    fail(&project, &[".", "helper"]),
    "error: `helper` matches more than one function:
  a.tg#helper (a.tg:1:4)
  b.tg#helper (b.tg:1:4)
"
  );
  assert_eq!(
    fail(&project, &[".", "helpr"]),
    "error: no function `helpr`
candidates:
  a.tg#helper (a.tg:1:4)
  b.tg#helper (b.tg:1:4)
"
  );
  assert_eq!(
    fail(&project, &[".", "zzz", "--json"]),
    "error: no function `zzz`
candidates:
  a.tg#helper (a.tg:1:4)
  b.tg#helper (b.tg:1:4)
"
  );
}

#[test]
fn entry_file_wins_over_an_import() {
  let project = Project::new("entry", &[
    (
      "main.tg",
      "import { other } from './lib.tg'\nfn helper() -> () = other()\n",
    ),
    (
      "lib.tg",
      "export fn other() -> () = ()\nfn helper() -> () = ()\nfn only() -> () = ()\n",
    ),
  ]);
  assert_eq!(
    explain(&project, &["main.tg", "helper"]),
    "helper performs no effects\n"
  );
  assert_eq!(
    explain(&project, &["main.tg", "only"]),
    "only performs no effects\n"
  );
}

const EFFECTS: &str = "effect Log { fn write(msg: String) -> () }
fn pure() -> Int = 1
export fn wide() -> Int with Js = 1
fn logs() -> () = Log::write('a')
fn prints() -> () = Console::log('a')
";

#[test]
fn effects_that_are_not_performed() {
  let project = Project::new("pure", &[("main.tg", EFFECTS)]);
  for (args, expected) in [
    (vec!["pure"], "pure performs no effects\n"),
    (
      vec!["wide"],
      "wide performs no effects (declared via `with Js`, body performs none)\n",
    ),
    (
      vec!["wide", "--effect", "Js"],
      "wide does not perform Js (declared via `with Js`, body does not perform it)\n",
    ),
    (
      vec!["wide", "--effect", "Async"],
      "wide does not perform Async\n",
    ),
    (
      vec!["logs", "--effect", "Task"],
      "logs does not perform Task\n",
    ),
    (
      vec!["pure", "--effect", "Log"],
      "pure does not perform Log\n",
    ),
  ] {
    let mut full = vec!["main.tg"];
    full.extend(args);
    assert_eq!(explain(&project, &full), expected);
  }
  assert_eq!(
    explain(&project, &["main.tg", "pure", "--json"]),
    "{\"symbol\":\"pure\",\"file\":\"main.tg\",\"line\":2,\"column\":4,\"effects\":[]}\n"
  );
  assert_eq!(
    explain(&project, &["main.tg", "wide", "--json"]),
    "{\"symbol\":\"wide\",\"file\":\"main.tg\",\"line\":3,\"column\":11,\"effects\":[]}\n"
  );
  assert_eq!(
    explain(&project, &["main.tg", "logs", "--effect", "Js", "--json"]),
    "{\"symbol\":\"logs\",\"file\":\"main.tg\",\"line\":4,\"column\":4,\"effects\":[]}\n"
  );
  assert_eq!(
    fail(&project, &["main.tg", "pure", "--effect", "Nope"]),
    "error: unknown effect `Nope`\n"
  );
  assert_eq!(
    fail(&project, &["main.tg", "logs", "--effect", "log", "--json"]),
    "error: unknown effect `log`\n"
  );
}

#[test]
fn declared_and_prelude_effects() {
  let project = Project::new("declared", &[("main.tg", EFFECTS)]);
  let logs = "logs (main.tg:4:4) performs Log:
  1. main.tg:4:19  performs operation `Log::write` [origin: Log]
";
  assert_eq!(explain(&project, &["main.tg", "logs"]), logs);
  assert_eq!(
    explain(&project, &["main.tg", "logs", "--effect", "Log"]),
    logs
  );
  assert_eq!(
    explain(&project, &["main.tg", "prints", "--effect", "Console"]),
    "prints (main.tg:5:4) performs Console:
  1. main.tg:5:21  performs operation `Console::log` [origin: Console]
"
  );
}

#[test]
fn labels_of_the_origin_kinds() {
  let source = "fn say(x: Int) -> () = console.log(x)
fn declared(x: Int) -> () with Js = console.log(x)
fn passed(xs: Array<Int>) -> Array<()> = xs.map(say)
fn passedDeclared(xs: Array<Int>) -> Array<()> = xs.map(declared)
fn waits(p: Promise<Int>) -> Int = p.await
fn apply<e>(f: fn() -> () with e) -> () with e = f()
fn writes() -> () {
  let d = new Date()
  document.title = 'x'
}
";
  let project = Project::new("kinds", &[("main.tg", source)]);
  for (symbol, steps) in [
    (
      "passed",
      "  1. main.tg:3:42  runs function value `say`\n  2. main.tg:1:24  extern call `console.log` [origin: Js]\n",
    ),
    (
      "passedDeclared",
      "  1. main.tg:4:50  uses `declared`, whose `with` row declares it [origin: Js]\n",
    ),
    (
      "waits",
      "  1. main.tg:5:36  `.await` on `p` [origin: Async]\n",
    ),
    (
      "apply",
      "  1. main.tg:6:50  effect parameter through `f` [origin: e]\n",
    ),
    (
      "writes",
      "  1. main.tg:8:11  extern `new Date` [origin: Js]\n",
    ),
  ] {
    let stdout = explain(&project, &["main.tg", symbol]);
    assert_eq!(stdout.split_once('\n').unwrap().1, steps, "{symbol}");
  }
  assert!(
    explain(&project, &["main.tg", "writes", "--all"])
      .contains("extern write to `document.title` [origin: Js]"),
  );
}

#[test]
fn all_chains_and_both_effects() {
  let project = Project::new("all", &[(
    "main.tg",
    "effect Log { fn write(msg: String) -> () }
fn both() -> () {
  console.log('a')
  console.log('b')
  Log::write('c')
}
",
  )]);
  let log = "both (main.tg:2:4) performs Log:
  1. main.tg:5:3  performs operation `Log::write` [origin: Log]
";
  let first = "both (main.tg:2:4) performs Js:
  1. main.tg:3:3  extern call `console.log` [origin: Js]
";
  assert_eq!(
    explain(&project, &["main.tg", "both"]),
    format!("{log}\n{first}")
  );
  assert_eq!(
    explain(&project, &["main.tg", "both", "--all"]),
    format!("{log}\n{first}\n  1. main.tg:4:3  extern call `console.log` [origin: Js]\n")
  );
}

#[test]
fn all_chains_are_truncated() {
  let source = format!(
    "fn many() -> () {{\n{}}}\n",
    "  console.log('a')\n".repeat(25)
  );
  let project = Project::new("truncated", &[("main.tg", &source)]);
  let text = explain(&project, &["main.tg", "many", "--all"]);
  assert_eq!(text.matches("[origin: Js]").count(), 20, "{text}");
  assert!(
    text.ends_with(
      "  1. main.tg:21:3  extern call `console.log` [origin: Js]\n  output is limited to 20 chains\n"
    ),
    "{text}"
  );
  let json = explain(&project, &["main.tg", "many", "--all", "--json"]);
  assert!(json.contains(r#""truncated":true"#), "{json}");
}

#[test]
fn missing_effects_do_not_stop_the_command() {
  let project = Project::new("missing", &[
    ("src/format.tg", FORMAT),
    ("src/pricing.tg", PRICING),
  ]);
  let check = Command::new(env!("CARGO_BIN_EXE_sumu"))
    .current_dir(&project.0)
    .args(["check", "."])
    .output()
    .unwrap();
  assert_eq!(check.status.code(), Some(1));
  assert!(String::from_utf8_lossy(&check.stderr).contains("togi/missing-effects"));
  assert_eq!(explain(&project, &[".", "price"]), PRICE_TEXT);
}

#[test]
fn other_errors_add_a_note() {
  let project = Project::new("note", &[(
    "main.tg",
    "fn say() -> () = console.log('a')\nfn wrong() -> Int = 'a'\n",
  )]);
  let note =
    "note: main.tg has errors, so this result can be incomplete; `sumu check` shows the errors\n";
  let (status, stdout, stderr) = project.why(&["main.tg", "say"]);
  assert_eq!((status, stderr.as_str()), (0, note));
  assert_eq!(
    stdout,
    "say (main.tg:1:4) performs Js:
  1. main.tg:1:18  extern call `console.log` [origin: Js]
"
  );
  // An unknown symbol in a module with errors gets the note too.
  let stderr = fail(&project, &["main.tg", "absent"]);
  assert!(stderr.ends_with(note), "{stderr}");
}

/// The unclosed comment hides the call from the parser.
const BROKEN: &str = "export fn say() -> () {
  /* todo
  console.log('a')
}
";

fn note(rel: &str) -> String {
  format!(
    "note: {rel} has errors, so this result can be incomplete; `sumu check` shows the errors\n"
  )
}

#[test]
fn errors_in_an_imported_module_add_a_note() {
  let project = Project::new("note-import", &[
    (
      "src/main.tg",
      "import { say } from './lib.tg'\nfn run() -> () = say()\n",
    ),
    ("src/lib.tg", BROKEN),
  ]);
  for path in ["src/main.tg", "."] {
    let (status, stdout, stderr) = project.why(&[path, "run"]);
    assert_eq!(
      (status, stdout.as_str(), stderr),
      (0, "run performs no effects\n", note("lib.tg")),
      "{path}"
    );
  }
  let (status, stdout, stderr) = project.why(&["src/main.tg", "run", "--json"]);
  assert_eq!((status, stderr), (0, note("lib.tg")));
  let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
  assert_eq!(json["effects"], serde_json::json!([]));
}

#[test]
fn errors_behind_re_exports_and_import_cycles_add_a_note() {
  for re_export in ["export { say } from './lib.tg'", "export * from './lib.tg'"] {
    let project = Project::new("note-re-export", &[
      (
        "src/main.tg",
        "import { say } from './deep/barrel.tg'\nfn run() -> () = say()\n",
      ),
      ("src/deep/barrel.tg", &format!("{re_export}\n")),
      (
        "src/deep/lib.tg",
        &format!("import {{ ping }} from '../cycle.tg'\n{BROKEN}"),
      ),
      (
        "src/cycle.tg",
        "import { say } from './deep/lib.tg'\nexport fn ping() -> () = ()\n",
      ),
    ]);
    let (status, _stdout, stderr) = project.why(&[".", "run"]);
    assert_eq!(status, 0, "{re_export}: {stderr}");
    assert_eq!(
      stderr.matches(&note("deep/lib.tg")).count(),
      1,
      "{re_export}: {stderr}"
    );
  }
}

#[test]
fn errors_in_a_module_that_is_not_imported_add_no_note() {
  let project = Project::new("note-unrelated", &[
    (
      "src/main.tg",
      "import { quiet } from './lib.tg'\nfn run() -> () = quiet()\n",
    ),
    ("src/lib.tg", "export fn quiet() -> () = ()\n"),
    // It imports a module of the chain, but no module of the chain
    // imports it.
    (
      "src/broken.tg",
      &format!("import {{ quiet }} from './lib.tg'\n{BROKEN}"),
    ),
  ]);
  assert_eq!(
    explain(&project, &[".", "run"]),
    "run performs no effects\n"
  );
  let (_, _, stderr) = project.why(&[".", "say"]);
  assert_eq!(stderr, note("broken.tg"));
}

#[test]
fn a_lockfile_mismatch_stops_the_command() {
  const INTERFACE: &str = "node_modules/dep-togi/index.d.ts";
  let project = Project::new("lockfile", &[
    ("package.json", r#"{"name": "app"}"#),
    (
      "node_modules/dep-togi/package.json",
      r#"{"name": "dep-togi", "version": "1.2.3", "exports": {".": {"types": "./index.d.ts"}}}"#,
    ),
    (
      INTERFACE,
      "/** @togi-interface 1 */
/** @togi fn shout(message: String) -> () with Js */
export declare function shout(message: string): void;
",
    ),
    (
      "src/main.tg",
      "import { shout } from 'dep-togi'

fn greet() -> () = shout('a')
",
    ),
  ]);
  let build = Command::new(env!("CARGO_BIN_EXE_sumu"))
    .current_dir(&project.0)
    .args(["build", "."])
    .output()
    .unwrap();
  assert!(
    project.0.join("togi.lock").is_file(),
    "{}",
    String::from_utf8_lossy(&build.stderr)
  );
  explain(&project, &[".", "greet"]);

  // The installed interface changes, so the recorded hash is wrong.
  let interface = project.0.join(INTERFACE);
  let text = fs::read_to_string(&interface).unwrap();
  fs::write(&interface, format!("{text}// changed\n")).unwrap();
  for path in [".", "src/main.tg"] {
    let stderr = fail(&project, &[path, "greet"]);
    assert!(
      stderr.contains("togi.lock drift") && stderr.contains("dep-togi"),
      "{path}: {stderr}"
    );
  }
}

#[test]
fn package_function_calls() {
  let project = Project::new("package", &[
    (
      "node_modules/dep-togi/package.json",
      r#"{"name": "dep-togi", "exports": {".": {"types": "./index.d.ts"}}}"#,
    ),
    (
      "node_modules/dep-togi/index.d.ts",
      "/** @togi-interface 1 */
/** @togi fn shout(message: String) -> () with Js */
export declare function shout(message: string): void;
",
    ),
    (
      "src/main.tg",
      "import { shout } from 'dep-togi'

fn greet() -> () = shout('a')
",
    ),
  ]);
  assert_eq!(
    explain(&project, &[".", "greet"]),
    "greet (main.tg:3:4) performs Js:
  1. main.tg:3:20  uses `@togi` package function `shout` [origin: Js]
"
  );
}

#[test]
fn effects_with_the_same_name_are_kept_apart() {
  let project = Project::new("same-name", &[
    (
      "src/lib.tg",
      "export effect Log { fn log(msg: String) -> () }

export fn note() -> () with Log = Log::log('a')
",
    ),
    (
      "src/main.tg",
      "import { note } from './lib.tg'

effect Log { fn log(msg: String) -> () }

fn both() -> () {
  note()
  Log::log('b')
}
",
    ),
  ]);
  let (status, stdout, stderr) = project.why(&[".", "both", "--effect", "Log"]);
  assert_eq!(status, 0, "{stderr}");
  assert_eq!(
    stdout,
    "both (main.tg:5:4) performs Log:
  1. main.tg:6:3  uses `note`, whose `with` row declares it [origin: Log]

both (main.tg:5:4) performs Log:
  1. main.tg:7:3  performs operation `Log::log` [origin: Log]
"
  );
  // The clash itself is an error of the module.
  assert!(stderr.contains("main.tg has errors"), "{stderr}");
}

/// Asserts that `sumu check <path>` reports nothing.
fn assert_checks(project: &Project, path: &str) {
  let output = Command::new(env!("CARGO_BIN_EXE_sumu"))
    .current_dir(&project.0)
    .args(["check", path])
    .output()
    .unwrap();
  assert_eq!(
    (
      output.status.code(),
      String::from_utf8_lossy(&output.stderr).as_ref()
    ),
    (Some(0), "")
  );
}

const DEP_PACKAGE: (&str, &str) = (
  "node_modules/dep-togi/package.json",
  r#"{"name": "dep-togi", "exports": {".": {"types": "./index.d.ts"}}}"#,
);

const DEP_TYPES: (&str, &str) = (
  "node_modules/dep-togi/index.d.ts",
  "/** @togi-interface 1 */
/** @togi effect Log { fn write(message: String) -> () } */
export declare const Log: unknown;
/** @togi fn shout(message: String) -> () with Js */
export declare function shout(message: string): void;
",
);

#[test]
fn extern_values_used_as_togi_functions() {
  let project = Project::new("coercion", &[(
    "main.tg",
    "fn plain(f: fn(String) -> ()) -> () = f('a')
fn direct() -> () = plain(console.log)
fn caller() -> () = direct()
",
  )]);
  assert_checks(&project, "main.tg");
  assert_eq!(
    explain(&project, &["main.tg", "direct"]),
    "direct (main.tg:2:4) performs Js:
  1. main.tg:2:27  extern call `console.log` [origin: Js]
"
  );
  assert_eq!(
    explain(&project, &["main.tg", "caller"]),
    "caller (main.tg:3:4) performs Js:
  1. main.tg:3:21  calls `direct`
  2. main.tg:2:27  extern call `console.log` [origin: Js]
"
  );
  assert_eq!(
    explain(&project, &["main.tg", "caller", "--json"]),
    concat!(
      r#"{"symbol":"caller","file":"main.tg","line":3,"column":4,"effects":[{"effect":"Js","#,
      r#""truncated":false,"chains":[["#,
      r#"{"file":"main.tg","line":3,"column":21,"range":{"start":104,"end":112},"kind":"call","target":"direct"},"#,
      r#"{"file":"main.tg","line":2,"column":27,"range":{"start":71,"end":82},"kind":"extern_call","target":"console.log"}"#,
      "]]}]}\n"
    )
  );
}

#[test]
fn package_namespace_member_used_as_a_function() {
  let project = Project::new("namespace", &[
    DEP_PACKAGE,
    DEP_TYPES,
    (
      "src/main.tg",
      "import * as pkg from 'dep-togi'

fn plain(f: fn(String) -> ()) -> () = f('a')
fn greet() -> () = plain(pkg.shout)
",
    ),
  ]);
  assert_checks(&project, ".");
  let json = explain(&project, &[".", "greet", "--json"]);
  assert!(
    json.contains(r#""kind":"package_call","target":"pkg.shout""#),
    "{json}"
  );
}

#[test]
fn jsx_names_only_the_prop_that_runs() {
  let project = Project::new("jsx", &[(
    "main.tgx",
    "fn Run<e>(props: { action: fn() -> () with e, other: fn() -> () with Js }) -> Jsx with e {
  props.action()
  <span />
}
fn noisy() { console.log(1) }
fn logger() { console.log(2) }
fn App() -> Jsx { <Run action={noisy} other={logger} /> }
",
  )]);
  assert_checks(&project, "main.tgx");
  let stdout = explain(&project, &["main.tgx", "App", "--all"]);
  assert!(stdout.contains("`noisy`"), "{stdout}");
  assert!(!stdout.contains("logger"), "{stdout}");
}

#[test]
fn control_characters_are_escaped_in_text_output() {
  let project = Project::new("controls", &[
    (
      "src/a\u{1b}.tg",
      "import { say } from './lib.tg'\nfn run() -> () = say()\n",
    ),
    (
      "src/lib.tg",
      "export fn say() -> () with Js = console.log('a')\n",
    ),
  ]);
  assert_eq!(
    explain(&project, &[".", "run"]),
    "run (a\\u{1b}.tg:2:4) performs Js:
  1. a\\u{1b}.tg:2:18  uses `say`, whose `with` row declares it [origin: Js]
"
  );
  let json = explain(&project, &[".", "run", "--json"]);
  assert!(json.contains(r#""file":"a\u001b.tg""#), "{json}");

  for (args, shown) in [
    (vec!["ru\u{1b}n"], "no function `ru\\u{1b}n`"),
    (vec!["x\u{7}#run"], "no loaded file matches `x\\u{7}`"),
    (vec!["#\u{7}"], "`#\\u{7}` is not a query"),
    (
      vec!["say", "--effect", "J\u{1b}"],
      "unknown effect `J\\u{1b}`",
    ),
  ] {
    let mut full = vec!["."];
    full.extend(args);
    let stderr = fail(&project, &full);
    assert!(stderr.contains(shown), "{stderr:?}");
    assert!(
      !stderr.chars().any(|c| c.is_control() && c != '\n'),
      "{stderr:?}"
    );
  }
}

#[test]
fn chain_positions_stay_aligned_after_escaping() {
  let project = Project::new("aligned", &[
    (
      "src/a\u{1b}.tg",
      "import { say } from './lib.tg'\nfn run() -> () = say()\n",
    ),
    (
      "src/lib.tg",
      "export fn say() -> () { console.log('a') }\nfn other() -> () = ()\n",
    ),
  ]);
  let (status, stdout, _) = project.why(&[".", "run"]);
  assert_eq!(status, 0);
  assert_eq!(
    stdout,
    "run (a\\u{1b}.tg:2:4) performs Js:
  1. a\\u{1b}.tg:2:18  calls `say`
  2. lib.tg:1:25      extern call `console.log` [origin: Js]
"
  );
}

#[test]
fn file_names_can_contain_a_hash() {
  let project = Project::new("hash", &[
    ("src/a#b.tg", "fn helper() -> () = console.log('a')\n"),
    ("src/c.tg", "fn helper() -> () = ()\n"),
  ]);
  assert_checks(&project, ".");
  assert_eq!(
    fail(&project, &[".", "helper"]),
    "error: `helper` matches more than one function:
  a#b.tg#helper (a#b.tg:1:4)
  c.tg#helper (c.tg:1:4)
"
  );
  // A printed candidate works as a query.
  assert_eq!(
    explain(&project, &[".", "a#b.tg#helper"]),
    "helper (a#b.tg:1:4) performs Js:
  1. a#b.tg:1:21  extern call `console.log` [origin: Js]
"
  );
}

#[test]
fn printed_candidates_work_as_queries() {
  let project = Project::new("paste", &[("src/a.tg", METHODS), ("src/b.tg", METHODS)]);
  let stderr = fail(&project, &[".", "inc"]);
  let candidates: Vec<&str> = stderr
    .lines()
    .skip(1)
    .filter_map(|line| line.split_whitespace().next())
    .collect();
  assert_eq!(candidates, [
    "a.tg#Counter::inc",
    "a.tg#Other::inc",
    "b.tg#Counter::inc",
    "b.tg#Other::inc",
  ]);
  for candidate in candidates {
    explain(&project, &[".", candidate]);
  }
}

#[test]
fn incomplete_queries() {
  let project = Project::new("incomplete", &[("main.tg", "fn say() -> () = ()\n")]);
  for query in ["", "#", "#say", "main.tg#"] {
    assert_eq!(
      fail(&project, &["main.tg", query]),
      format!("error: `{query}` is not a query; expected `<symbol>` or `<file>#<symbol>`\n")
    );
  }
}

#[test]
fn effect_filter_accepts_an_imported_alias() {
  let project = Project::new("alias", &[
    (
      "src/lib.tg",
      "export effect Log { fn write(message: String) -> () }\n",
    ),
    (
      "src/main.tg",
      "import { Log as Audit } from './lib.tg'

fn uses() -> () with Audit = Audit::write('a')
fn pure() -> Int = 1
",
    ),
  ]);
  assert_checks(&project, ".");
  assert_eq!(
    explain(&project, &[".", "uses", "--effect", "Audit"]),
    "uses (main.tg:3:4) performs Log:
  1. main.tg:3:30  performs operation `Log::write` [origin: Log]
"
  );
  assert_eq!(
    explain(&project, &[".", "pure", "--effect", "Audit"]),
    "pure does not perform Audit\n"
  );
}

#[test]
fn effect_filter_accepts_a_package_effect() {
  let project = Project::new("package-effect", &[
    DEP_PACKAGE,
    DEP_TYPES,
    (
      "src/main.tg",
      "import { Log, Log as Audit, shout } from 'dep-togi'

fn pure() -> Int = 1
",
    ),
  ]);
  for effect in ["Log", "Audit"] {
    assert_eq!(
      explain(&project, &[".", "pure", "--effect", effect]),
      format!("pure does not perform {effect}\n")
    );
  }
  assert_eq!(
    fail(&project, &[".", "pure", "--effect", "shout"]),
    "error: unknown effect `shout`\n"
  );
}

#[test]
fn effect_filter_accepts_an_effect_parameter() {
  let project = Project::new("parameter", &[(
    "main.tg",
    "fn hold<e>(f: fn() -> () with e) -> () = ()
fn pure<T>(x: T) -> Int = 1
",
  )]);
  assert_checks(&project, "main.tg");
  assert_eq!(
    explain(&project, &["main.tg", "hold", "--effect", "e"]),
    "hold does not perform e\n"
  );
  for name in ["e", "T"] {
    assert_eq!(
      fail(&project, &["main.tg", "pure", "--effect", name]),
      format!("error: unknown effect `{name}`\n")
    );
  }
}

#[test]
fn all_chains_in_json() {
  let source = format!(
    "fn many() -> () {{\n{}}}\n",
    "  console.log('a')\n".repeat(21)
  );
  let project = Project::new("json-all", &[("main.tg", &source)]);
  let json = explain(&project, &["main.tg", "many", "--all", "--json"]);
  assert!(
    json.starts_with(concat!(
      r#"{"symbol":"many","file":"main.tg","line":1,"column":4,"effects":[{"effect":"Js","#,
      r#""truncated":true,"chains":[[{"file":"main.tg","line":2,"column":3,"#,
      r#""range":{"start":20,"end":36},"kind":"extern_call","target":"console.log"}],"#
    )),
    "{json}"
  );
}
