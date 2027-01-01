//! End-to-end fixture harness: every `fixtures/run/*.tg` must compile with
//! no diagnostics, its JavaScript is snapshotted, then run with `node` and
//! its stdout/stderr/exit code join the same snapshot. Every
//! `fixtures/err/*.tg` must produce diagnostics and no code; the rendered
//! diagnostics are snapshotted. Adding a test is adding a file.

mod common;

use std::{
  env,
  fmt::Write as _,
  fs,
  path::{Path, PathBuf},
  process::Command,
};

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

fn source_file(path: &Path, source: &str) -> (Database, Package, SourceFile) {
  let db = Database::default();
  let name = path.file_name().unwrap().to_string_lossy().into_owned();
  let kind = path
    .extension()
    .and_then(|ext| ext.to_str())
    .and_then(FileKind::from_extension)
    .expect("fixtures are .tg files");
  let file = SourceFile::new(&db, name, source.to_owned(), kind);
  let package = Package::new(&db, String::new(), vec![file]);
  (db, package, file)
}

/// Every `.tg` file under `dir`, as (package-relative `/` path, host path,
/// source text), sorted by relative path. A directory fixture is a
/// package whose entry is `main.tg`.
fn package_files(dir: &Path) -> Vec<(String, PathBuf, String)> {
  fn walk(base: &Path, current: &Path, out: &mut Vec<(String, PathBuf, String)>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(current)
      .unwrap()
      .filter_map(Result::ok)
      .map(|entry| entry.path())
      .collect();
    entries.sort();
    for path in entries {
      if path.is_dir() {
        walk(base, &path, out);
      } else if path.extension().is_some_and(|ext| ext == "tg") {
        let rel = path
          .strip_prefix(base)
          .unwrap()
          .to_string_lossy()
          .replace('\\', "/");
        let source = fs::read_to_string(&path).unwrap();
        out.push((rel, path, source));
      }
    }
  }
  let mut files = Vec::new();
  walk(dir, dir, &mut files);
  files.sort();
  files
}

/// Copies every non-`.tg` file under `current` into `temp`, mirroring
/// its path relative to `base` (package-fixture data files, such as
/// the example package's `tasks.json`).
fn copy_data_files(base: &Path, current: &Path, temp: &Path) {
  let mut entries: Vec<PathBuf> = fs::read_dir(current)
    .unwrap()
    .filter_map(Result::ok)
    .map(|entry| entry.path())
    .collect();
  entries.sort();
  for path in entries {
    if path.is_dir() {
      copy_data_files(base, &path, temp);
    } else if path.extension().is_some_and(|ext| ext != "tg") {
      let rel = path.strip_prefix(base).unwrap();
      let target = temp.join(rel);
      if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).unwrap();
      }
      fs::copy(&path, &target).unwrap();
    }
  }
}

/// A package built from `(relative path, host path, source)` triples.
fn package_of(files: &[(String, PathBuf, String)]) -> (Database, Package, Vec<SourceFile>) {
  let db = Database::default();
  let sources: Vec<SourceFile> = files
    .iter()
    .map(|(rel, path, source)| {
      let kind = path
        .extension()
        .and_then(|ext| ext.to_str())
        .and_then(FileKind::from_extension)
        .expect("fixtures are .tg files");
      SourceFile::new(&db, rel.clone(), source.clone(), kind)
    })
    .collect();
  let package = Package::new(&db, String::new(), sources.clone());
  (db, package, sources)
}

fn rendered(diagnostics: &[togi_db::Diagnostic], name: &str, source: &str) -> String {
  diagnostics
    .iter()
    .map(|diagnostic| diagnostic.render(name, source))
    .collect()
}

/// What a fixture says about its own output. A line `X want Y` fails when
/// the two differ, and in a `path_copies` or `nested_writes` fixture so does
/// a printed `false`. A changed snapshot can be accepted by mistake; this
/// cannot.
fn assert_expected_output(path: &Path, stdout: &str) {
  let stem = path.file_stem().unwrap().to_string_lossy();
  let checks_only = stem.starts_with("path_copies") || stem.starts_with("nested_writes");
  for line in stdout.lines() {
    let compact = |text: &str| text.split_whitespace().collect::<String>();
    if let Some((found, wanted)) = line.split_once(" want ") {
      assert_eq!(
        compact(found),
        compact(wanted),
        "{}: `{line}`",
        path.display()
      );
    }
    assert!(
      !(checks_only && line.split_whitespace().any(|word| word == "false")),
      "{}: `{line}`",
      path.display()
    );
  }
}

#[test]
fn run_fixtures() {
  let node = node_path();
  insta::glob!("fixtures/run/*.tg", |path| {
    let source = fs::read_to_string(path).unwrap();
    let (db, package, file) = source_file(path, &source);
    let name = path.file_name().unwrap().to_string_lossy();
    let diagnostics = togi_types::module_diagnostics(&db, package, file);
    assert!(
      diagnostics.is_empty(),
      "{} must compile cleanly, got:\n{}",
      path.display(),
      rendered(&diagnostics, &name, &source)
    );
    let emitted = togi_codegen::emit_js(&db, package, file);
    let code = emitted.code.expect("a clean module emits code");
    let source_map = emitted.source_map.expect("emission includes a source map");
    // ADR-0033: the map names the package-relative `.tg` file (never an
    // absolute host path) and embeds its contents; the code references
    // the map file written beside it.
    let stem = path.file_stem().unwrap().to_string_lossy();
    assert!(
      source_map.contains(&format!("\"sources\":[\"{name}\"]")),
      "{}: source map sources must be the relative .tg path, got {source_map}",
      path.display()
    );
    assert!(
      !source_map.contains("\"sources\":[\"/"),
      "{}: source map must not contain absolute paths, got {source_map}",
      path.display()
    );
    assert!(
      source_map.contains("\"sourcesContent\":["),
      "{}: source map must include sourcesContent, got {source_map}",
      path.display()
    );
    assert!(
      code
        .trim_end()
        .ends_with(&format!("//# sourceMappingURL={stem}.js.map")),
      "{}: code must reference its source map, got:\n{code}",
      path.display()
    );

    let dir = env::temp_dir().join(format!(
      "togi-codegen-fixture-{}-{stem}",
      std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    common::link_std(&dir);
    // ESM, so top-level `.await` runs (and `export` would too).
    fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
    let js_path = dir.join(format!("{stem}.js"));
    fs::write(&js_path, &code).unwrap();
    fs::write(dir.join(format!("{stem}.js.map")), &source_map).unwrap();
    let output = Command::new(&node).arg(&js_path).output().unwrap();
    // Keep snapshots machine-independent (ADR-0033): no temp paths.
    let dir_text = dir.display().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).replace(&dir_text, "<tmp>");
    let stderr = String::from_utf8_lossy(&output.stderr).replace(&dir_text, "<tmp>");
    let status = output.status.code().unwrap_or(-1);
    // A run fixture is a working program: a crash is a failure even when
    // snapshots are being updated.
    assert_eq!(
      status,
      0,
      "{} exited with {status}:\n{stderr}",
      path.display()
    );

    assert_expected_output(path, &stdout);

    let mut snapshot = String::from("## JavaScript\n\n");
    snapshot.push_str(&code);
    if !code.ends_with('\n') {
      snapshot.push('\n');
    }
    let _ = write!(
      snapshot,
      "\n## Node\n\nexit code: {status}\n\nstdout:\n```\n{stdout}```\n\nstderr:\n```\n{stderr}```\n"
    );
    insta::with_settings!({ description => source.as_str(), omit_expression => true }, {
      insta::assert_snapshot!(snapshot);
    });
  });
}

/// Self-tail-calls emit as a labelled `_tco: while (true)` loop:
/// arguments evaluate into temporaries, parameters are assigned from
/// them, and `continue _tco` restarts the body. An `async` body, a
/// pattern parameter, or a parameter captured by a closure keeps the
/// ordinary recursive call.
#[test]
#[allow(
  clippy::too_many_lines,
  reason = "one emission case per eligibility rule, kept together"
)]
fn tail_call_optimization() {
  let emit = |name: &str, source: &str| -> String {
    let (db, package, file) = source_file(Path::new(name), source);
    let diagnostics = togi_types::module_diagnostics(&db, package, file);
    assert!(
      diagnostics.is_empty(),
      "{name} must compile cleanly, got:\n{}",
      rendered(&diagnostics, name, source)
    );
    togi_codegen::emit_js(&db, package, file)
      .code
      .unwrap_or_else(|| panic!("{name} must emit code"))
  };

  let code = emit(
    "sum_fib.tg",
    "\
fn sum(n: Int, acc: Int) -> Int =
  if n == 0 { acc } else { sum(n - 1, acc + n) }

fn fib(n: Int, a: Int, b: Int) -> Int =
  if n == 0 { a } else { fib(n - 1, b, a + b) }

console.log(sum(3, 0) + fib(4, 0, 1))
",
  );
  assert!(
    code.contains("_tco: while (true)") && code.contains("continue _tco;"),
    "tail self-calls must loop:\n{code}"
  );
  assert!(
    !code.contains("return sum(") && !code.contains("return fib("),
    "tail self-calls must not emit a recursive return:\n{code}"
  );
  // Simultaneous evaluation: every parameter assignment reads a
  // temporary declared from the old parameters, never a parameter
  // an earlier assignment in the same step already overwrote.
  for (function, params) in [("sum", &["n", "acc"][..]), ("fib", &["n", "a", "b"][..])] {
    let start = code
      .find(&format!("function {function}("))
      .unwrap_or_else(|| panic!("{function} must be emitted:\n{code}"));
    let body = &code[start ..];
    let body = &body[.. body.find("\n}\n").expect("function body ends")];
    for param in params {
      assert!(
        body.lines().any(|line| {
          let line = line.trim();
          line.starts_with(&format!("{param} = _t"))
        }),
        "{function} must assign `{param}` from a temporary:\n{body}"
      );
    }
  }

  // An effectful tail-recursive function keeps its `$h` evidence
  // unchanged across iterations.
  let code = emit(
    "effectful.tg",
    "\
effect Log {
  fn log(message: String) -> ()
}

fn repeat(message: String, n: Int) -> String with Log {
  if n == 0 {
    'done'
  } else {
    log(message)
    repeat(message, n - 1)
  }
}
",
  );
  assert!(
    code.contains("function repeat(message, n, $h)")
      && code.contains("$h.Log.log(message)")
      && code.contains("continue _tco;")
      && !code.contains("return repeat("),
    "an effectful tail self-call must loop with `$h` untouched:\n{code}"
  );
  // A parameter captured by a closure disables the loop.
  let code = emit(
    "captured.tg",
    "\
let stash = Ref::new(() => 0)

fn captured(n: Int, acc: Int) -> Int {
  let read = () => acc
  if n == 5 {
    stash.set(read)
  }
  if n == 0 { acc } else { captured(n - 1, acc + 1) }
}
",
  );
  assert!(
    !code.contains("_tco") && code.contains("captured(n - 1, acc + 1)"),
    "a captured parameter must keep the ordinary recursive call:\n{code}"
  );

  // A pattern parameter disables the loop.
  let code = emit(
    "pattern_param.tg",
    "\
fn sumPair((x, y): (Int, Int), acc: Int) -> Int =
  if x == 0 { acc } else { sumPair((x - 1, y), acc + y) }
",
  );
  assert!(
    !code.contains("_tco"),
    "a pattern parameter must keep the ordinary recursive call:\n{code}"
  );

  // An `async` body disables the loop.
  let code = emit(
    "async_tail.tg",
    "\
fn delayed(value: Int) = new Promise(resolve => {
  setTimeout(() => resolve(value), 1)
})

fn countdown(n: Int) -> Unknown {
  let tick = delayed(n).await
  if tick == 0 { 0 } else { countdown(tick - 1) }
}
",
  );
  assert!(
    !code.contains("_tco") && code.contains("async function countdown"),
    "an async body must keep the ordinary recursive call:\n{code}"
  );

  // A discarded self-call statement is never rewritten to
  // `continue _tco`, even when a true tail call elsewhere in the
  // same function enables the loop: statements after it must run.
  let code = emit(
    "non_tail_stmt.tg",
    "\
let log = Ref::new('')\n\
fn mixed(n: Int) -> Int {\n\
  if n > 100 { return mixed(n - 1) }\n\
  if n == 1 {\n\
    mixed(2)\n\
    log.update(s => s + 'after ')\n\
    return 10\n\
  }\n\
  5\n\
}\n",
  );
  assert!(
    code.contains("mixed(2);") && code.matches("continue _tco").count() == 1,
    "a non-tail expression-statement self-call must stay an ordinary call:\n{code}"
  );

  // A self-call inside a loop is not a tail call either.
  let code = emit(
    "loop_stmt.tg",
    "\
fn looped(n: Int) -> Int {\n\
  if n == 0 { return 0 }\n\
  for i in 0..3 {\n\
    if i == 0 {\n\
      looped(n - 1)\n\
    }\n\
  }\n\
  return looped(n - 1)\n\
}\n",
  );
  assert!(
    code.contains("looped(n - 1);") && code.matches("continue _tco").count() == 1,
    "a self-call inside a loop must stay an ordinary call:\n{code}"
  );

  // A self-call as the very last statement of a `()` body is in
  // tail position and still loops.
  let code = emit(
    "stmt_tail.tg",
    "\
fn stmtDown(n: Int) -> () {\n\
  if n == 0 { return }\n\
  stmtDown(n - 1)\n\
}\n",
  );
  assert!(
    code.contains("_tco: while (true)") && code.contains("continue _tco;"),
    "a final-statement self-call of a () body must loop:\n{code}"
  );
}

/// A guard folds into its arm condition exactly once: a
/// side-effecting guard call appears once per arm in the emitted
/// JavaScript (plus its definition), never re-emitted for the body.
#[test]
fn guard_side_effect_emitted_once_per_arm() {
  let source = "\
let calls = Ref::new(0)\n\
fn probe(n: Int) -> Bool {\n\
  calls.update(c => c + 1)\n\
  n > 0\n\
}\n\
fn classify(n: Int) -> String = match n {\n\
  v if probe(v) => 'positive'\n\
  v if probe(v) => 'again'\n\
  _ => 'other'\n\
}\n\
console.log(classify(5))\n\
console.log(calls.get())\n";
  let (db, package, file) = source_file(Path::new("guard_once.tg"), source);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "guard_once.tg must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|diagnostic| diagnostic.render("guard_once.tg", source))
      .collect::<String>()
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted.code.expect("a clean module emits code");
  // One definition (`function probe(`) plus one call site per arm.
  assert_eq!(
    code.matches("probe(").count(),
    3,
    "each guard must be emitted once per arm:\n{code}"
  );
  assert!(
    !code.contains("_matched") && !code.contains("false;"),
    "guards must not compile to a flag variable:\n{code}"
  );
}

#[test]
fn run_fixture_output_has_no_helper_functions() {
  // ADR-0014: emitted JavaScript may only declare the functions the
  // source declared (at the top level); everything the compiler needs is
  // inline statements. Closures emit as arrows and do not count here.
  // The general `ctl` driver is imported from `@togi-lang/std`
  // (ADR-0016), never declared here.
  let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/run");
  let mut entries: Vec<PathBuf> = fs::read_dir(&dir)
    .unwrap()
    .filter_map(Result::ok)
    .map(|entry| entry.path())
    .collect();
  entries.sort();
  assert!(!entries.is_empty(), "run fixtures exist");
  // Each top-level entry is a fixture: a `.tg` file, or a package directory.
  let mut checks: Vec<(PathBuf, Database, Package, SourceFile)> = Vec::new();
  for entry in &entries {
    if entry.is_dir() {
      let files = package_files(entry);
      let (db, package, sources) = package_of(&files);
      for (file, source) in files.iter().zip(&sources) {
        checks.push((file.1.clone(), db.clone(), package, *source));
      }
    } else if entry.extension().is_some_and(|ext| ext == "tg") {
      let source = fs::read_to_string(entry).unwrap();
      let (db, package, file) = source_file(entry, &source);
      checks.push((entry.clone(), db, package, file));
    }
  }
  assert!(!checks.is_empty(), "run fixtures exist");
  for (path, db, package, file) in &checks {
    let tree = togi_hir::module_item_tree(db, *file);
    let declared: std::collections::BTreeSet<String> = tree
      .items
      .iter()
      .filter_map(|item| match item {
        togi_hir::Item::Function(item) => Some(item.js_name()),
        _ => None,
      })
      .collect();
    let emitted = togi_codegen::emit_js(db, *package, *file);
    let code = emitted
      .code
      .unwrap_or_else(|| panic!("{} must emit code", path.display()));
    for line in code.lines() {
      // Top-level `function name(` declarations only (column 0). An
      // exported declaration is `export function name(`, which also
      // starts away from column 0 in the `export` prefix sense — check
      // both spellings.
      let rest = line
        .strip_prefix("function ")
        .or_else(|| line.strip_prefix("function* "))
        .or_else(|| line.strip_prefix("async function "))
        .or_else(|| line.strip_prefix("async function* "))
        .or_else(|| line.strip_prefix("export function "));
      if let Some(rest) = rest {
        let name = rest
          .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
          .next()
          .unwrap_or("");
        // Effect-polymorphic variants (`f$async`, `f$gen`,
        // `f$asyncGen`, ADR-0007) are the declared function's own
        // variants, not helpers.
        let bare = ["$asyncGen", "$async", "$gen"]
          .iter()
          .find_map(|suffix| name.strip_suffix(suffix))
          .unwrap_or(name);
        let derived = bare.rsplit('$').next().is_some_and(|suffix| {
          ["eq", "hash", "encode", "decode", "inspect", "default"].contains(&suffix)
        });
        assert!(
          declared.contains(name) || declared.contains(bare) || derived,
          "{}: helper function `{name}` in output, but the source declares only {declared:?}\n{code}",
          path.display()
        );
      }
    }
  }
}

/// A throw from a `.tg` line maps back through the source map: running
/// Node with `--enable-source-maps` shows the `.tg` file and line in the
/// stack trace. Only the mapped frames are snapshotted (with the temp
/// directory replaced), so the snapshot is machine-independent.
#[test]
fn source_map_stack_trace_points_at_tg() {
  let node = node_path();
  let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stack_trace.tg");
  let source = fs::read_to_string(&path).unwrap();
  let (db, package, file) = source_file(&path, &source);
  let name = path.file_name().unwrap().to_string_lossy();
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "{} must compile cleanly, got:\n{}",
    path.display(),
    rendered(&diagnostics, &name, &source)
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted.code.expect("a clean module emits code");
  let source_map = emitted.source_map.expect("emission includes a source map");
  assert!(
    source_map.contains(&format!("\"sources\":[\"{name}\"]")),
    "source map sources must be the relative .tg path, got {source_map}"
  );
  assert!(
    !source_map.contains("\"sources\":[\"/"),
    "source map must not contain absolute paths, got {source_map}"
  );

  let dir = env::temp_dir().join(format!("togi-codegen-stack-{}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  let stem = path.file_stem().unwrap().to_string_lossy();
  let js_path = dir.join(format!("{stem}.js"));
  fs::write(&js_path, &code).unwrap();
  fs::write(dir.join(format!("{stem}.js.map")), &source_map).unwrap();
  let output = Command::new(&node)
    .arg("--enable-source-maps")
    .arg(&js_path)
    .output()
    .unwrap();
  let status = output.status.code().unwrap_or(-1);
  assert_ne!(status, 0, "the fixture must throw");
  let dir_text = dir.display().to_string();
  let stderr = String::from_utf8_lossy(&output.stderr).replace(&dir_text, "<tmp>");
  let frames: Vec<&str> = stderr
    .lines()
    .filter(|line| line.contains("<tmp>") && line.contains(".tg:"))
    .collect();
  assert!(
    frames.iter().any(|line| line.contains("stack_trace.tg:2:")),
    "a frame must point at the throwing .tg line (line 2), got:\n{stderr}"
  );
  let mut snapshot = format!("exit code: {status}\n\nframes:\n");
  for frame in &frames {
    let _ = writeln!(snapshot, "{frame}");
  }
  insta::with_settings!({ description => source.as_str(), omit_expression => true }, {
    insta::assert_snapshot!(snapshot);
  });
}

/// Multi-line string values under Node: CRLF source line breaks are
/// `\n` in the value (no `\r` leaks), and dedent runs on the source
/// text before escapes decode, so the indentation after an escaped
/// `\n` stays content.
#[test]
fn multiline_string_values_under_node() {
  let node = node_path();
  let source = "let crlf = '''\r\n  a\r\n  b\r\n  '''\r\nconsole.log(JSON.stringify(crlf))\r\nlet escaped = '''\n    first\\n    x\n    '''\nconsole.log(JSON.stringify(escaped))\n";
  let path = Path::new("multiline_values.tg");
  let (db, package, file) = source_file(path, source);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "must compile cleanly, got:\n{}",
    rendered(&diagnostics, "multiline_values.tg", source)
  );
  let code = togi_codegen::emit_js(&db, package, file)
    .code
    .expect("a clean module emits code");
  let dir = env::temp_dir().join(format!(
    "togi-codegen-multiline-values-{}",
    std::process::id()
  ));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  let js_path = dir.join("multiline_values.js");
  fs::write(&js_path, &code).unwrap();
  let output = Command::new(&node).arg(&js_path).output().unwrap();
  let _ = fs::remove_dir_all(&dir);
  assert_eq!(
    output.status.code(),
    Some(0),
    "node failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(
    String::from_utf8(output.stdout).expect("node stdout is UTF-8"),
    "\"a\\nb\"\n\"first\\n    x\"\n"
  );
}

/// The ambiguous-variant and tag-clash diagnostics carry
/// machine-applicable fixes: applying the edit textually yields the
/// qualified name / the `#[tag(…)]` attribute.
#[test]
fn variant_diagnostics_carry_machine_applicable_fixes() {
  let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/err");
  let check = |file_name: &str, code: &str, expected: &str| {
    let path = dir.join(file_name);
    let source = fs::read_to_string(&path).unwrap();
    let (db, package, file) = source_file(&path, &source);
    let diagnostics = togi_types::module_diagnostics(&db, package, file);
    let diagnostic = diagnostics
      .iter()
      .find(|diagnostic| diagnostic.code() == code)
      .unwrap_or_else(|| {
        panic!("{file_name} must produce a {code} diagnostic, got {diagnostics:?}")
      });
    let fix = diagnostic
      .fixes()
      .first()
      .unwrap_or_else(|| panic!("{code} diagnostic must carry a fix"));
    assert_eq!(fix.edits.len(), 1, "{code} fix must be one textual edit");
    let edit = &fix.edits[0];
    assert_eq!(edit.replacement, expected, "{code} fix replacement");
    // Applying the edit yields exactly the intended new source.
    let start = u32::from(edit.range.start()) as usize;
    let end = u32::from(edit.range.end()) as usize;
    let mut applied = source;
    applied.replace_range(start .. end, &edit.replacement);
    assert!(
      applied.contains(expected.trim_end()),
      "{file_name}: applied fix missing {expected:?}:\n{applied}"
    );
  };
  check(
    "ambiguous_variant.tg",
    "togi/ambiguous-variant",
    "Left::Ping",
  );
  check(
    "tag_field_clash.tg",
    "togi/tag-field-clash",
    "#[tag('kind')]\n",
  );
}

/// Applies textual edits back-to-front, so earlier offsets stay valid.
fn apply_fixes(source: &str, edits: &mut Vec<(usize, usize, String)>) -> String {
  edits.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
  let mut applied = source.to_owned();
  for (start, end, replacement) in edits.drain(..) {
    applied.replace_range(start .. end, &replacement);
  }
  applied
}

/// The single textual edit of each diagnostic with one of `codes` (every
/// such diagnostic must carry a fix).
fn fix_edits(
  diagnostics: &[togi_db::Diagnostic],
  codes: &[&str],
  file_name: &str,
) -> Vec<(usize, usize, String)> {
  let mut edits = Vec::new();
  for diagnostic in diagnostics {
    if !codes.contains(&diagnostic.code()) {
      continue;
    }
    let fix = diagnostic
      .fixes()
      .first()
      .unwrap_or_else(|| panic!("{file_name} must carry a fix for {}", diagnostic.code()));
    // One fix may carry several edits (one diagnostic per call naming
    // every unnamed argument fixes them all at once).
    assert!(
      !fix.edits.is_empty(),
      "{} fix must have at least one edit",
      diagnostic.code()
    );
    for edit in &fix.edits {
      edits.push((
        u32::from(edit.range.start()) as usize,
        u32::from(edit.range.end()) as usize,
        edit.replacement.clone(),
      ));
    }
  }
  assert!(
    !edits.is_empty(),
    "{file_name} must produce a {codes:?} diagnostic"
  );
  edits
}

/// The meaning-fix diagnostics (ticket 02 of the syntax review) carry
/// machine-applicable fixes: applying every fix for the codes a fixture
/// produces, textually, yields source that compiles cleanly and emits.
#[test]
fn meaning_fix_diagnostics_carry_machine_applicable_fixes() {
  let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/err");

  let check = |file_name: &str, codes: &[&str], expected: &str| {
    let path = dir.join(file_name);
    let source = fs::read_to_string(&path).unwrap();
    let (db, package, file) = source_file(&path, &source);
    let diagnostics = togi_types::module_diagnostics(&db, package, file);
    let mut edits = fix_edits(&diagnostics, codes, file_name);
    let applied = apply_fixes(&source, &mut edits);
    assert!(
      applied.contains(expected),
      "{file_name}: applied fixes missing {expected:?}:\n{applied}"
    );
    let (db, package, file) = source_file(&path, &applied);
    let diagnostics = togi_types::module_diagnostics(&db, package, file);
    assert!(
      diagnostics.is_empty(),
      "{file_name}: applied fixes must compile cleanly, got:\n{}",
      rendered(&diagnostics, file_name, &applied)
    );
    assert!(
      togi_codegen::emit_js(&db, package, file).code.is_some(),
      "{file_name}: applied fixes must emit code"
    );
  };

  check(
    "pattern_field.tg",
    &["togi/pattern-field"],
    "Rect { height: h, width: w }",
  );
  check(
    "unknown_variant.tg",
    &["togi/unknown-variant"],
    "Green => 'green'",
  );
  check(
    "positional_construction.tg",
    &["togi/unnamed-construction"],
    "P { x: 1, y: 2 }",
  );
  check(
    "positional_after_named.tg",
    &["togi/positional-after-named"],
    "P { y: 1, x: 2 }",
  );
  check(
    "new_constructor.tg",
    &["togi/new-constructor"],
    "let id = UserId('u-1')",
  );
  check("missing_effects.tg", &["togi/missing-effects"], "with Js");
  check("missing_await.tg", &["togi/missing-await"], "load().await");

  // The extensionless import lives in a package directory: the fix adds
  // `.tg` (the file that exists beside `main.tg`), and the rebuilt
  // package compiles cleanly.
  let pkg_dir = dir.join("missing_extension");
  let files = package_files(&pkg_dir);
  let (db, package, sources) = package_of(&files);
  let (main_index, _) = files
    .iter()
    .enumerate()
    .find(|(_, (rel, _, _))| rel == "main.tg")
    .expect("missing_extension package has a main.tg");
  let diagnostics = togi_types::module_diagnostics(&db, package, sources[main_index]);
  let mut edits = fix_edits(
    &diagnostics,
    &["togi/missing-extension"],
    "missing_extension/main.tg",
  );
  let applied_main = apply_fixes(&files[main_index].2, &mut edits);
  assert!(
    applied_main.contains("'./math.tg'"),
    "missing_extension: applied fix missing './math.tg':\n{applied_main}"
  );
  let rebuilt: Vec<(String, PathBuf, String)> = files
    .iter()
    .enumerate()
    .map(|(index, (rel, path, source))| {
      (
        rel.clone(),
        path.clone(),
        if index == main_index {
          applied_main.clone()
        } else {
          source.clone()
        },
      )
    })
    .collect();
  let (db, package, sources) = package_of(&rebuilt);
  for ((rel, _, source), file) in rebuilt.iter().zip(&sources) {
    let diagnostics = togi_types::module_diagnostics(&db, package, *file);
    assert!(
      diagnostics.is_empty(),
      "missing_extension ({rel}): applied fix must compile cleanly, got:\n{}",
      rendered(&diagnostics, rel, source)
    );
  }
}

/// A `{` whose interpolation parses but does not resolve (`'.btn { display }'`)
/// is reported once, at the brace, and its fix (the raw-string rewrite)
/// applies to source that compiles cleanly (ADR-0008).
#[test]
fn brace_in_string_fix_compiles() {
  let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/err");
  let path = dir.join("brace_in_string.tg");
  let source = fs::read_to_string(&path).unwrap();
  let (db, package, file) = source_file(&path, &source);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert_eq!(
    diagnostics.len(),
    1,
    "brace_in_string.tg must give exactly one diagnostic, got:\n{}",
    rendered(&diagnostics, "brace_in_string.tg", &source)
  );
  let mut edits = fix_edits(
    &diagnostics,
    &["togi/habit-template-brace"],
    "brace_in_string.tg",
  );
  let applied = apply_fixes(&source, &mut edits);
  assert!(
    applied.contains("r'.btn { display }'"),
    "brace_in_string.tg: applied fix missing the raw string:\n{applied}"
  );
  let (db, package, file) = source_file(&path, &applied);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "brace_in_string.tg: applied fix must compile cleanly, got:\n{}",
    rendered(&diagnostics, "brace_in_string.tg", &applied)
  );
  assert!(
    togi_codegen::emit_js(&db, package, file).code.is_some(),
    "brace_in_string.tg: applied fix must emit code"
  );
}

/// `fn` operations and `handle` emit by evidence passing (`$h`
/// trailing parameter, `$h.Log.log(…)` performs, `handle` blocks
/// building the handlers object), while `ctl` operations emit as
/// generators (ADR-0016) and code whose only effects are
/// `Js`/`Async` emits exactly as before.
#[test]
fn effect_codegen_evidence() {
  let path = Path::new("effects.tg");
  let handled = "\
effect Log {
  fn log(message: String) -> ()
}

fn greet() -> String with Log {
  log('hello')
  'hi'
}

handle greet() {
  log(message) => {
    console.log(message)
  }
}
";
  let (db, package, file) = source_file(path, handled);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "handled effect code must type-check cleanly, got:\n{}",
    rendered(&diagnostics, "effects.tg", handled)
  );
  let codegen_diagnostics = togi_codegen::effect_codegen_diagnostics(&db, package, file);
  assert!(
    codegen_diagnostics.is_empty(),
    "handled fn-operation code has no codegen effect diagnostics, got: {codegen_diagnostics:?}"
  );
  let code = togi_codegen::emit_js(&db, package, file)
    .code
    .expect("handled code must emit by evidence passing");
  assert!(
    code.contains("function greet($h)") && code.contains("$h.Log.log('hello')"),
    "greet must take `$h` and perform through it, got:\n{code}"
  );
  assert!(
    code.contains("const $h = { Log: { log: (message)") && code.contains("greet($h)"),
    "handle must build the handlers object and pass it, got:\n{code}"
  );

  // A `ctl` operation emits as a generator (ADR-0016): performing
  // one is neither a type-stage nor a codegen-stage diagnostic.
  let ctl = "\
effect Abort {
  ctl abort(reason: String) -> Never
}

fn fail() -> Never with Abort = abort('empty cart')
";
  let (db, package, file) = source_file(path, ctl);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "performing a ctl operation must type-check cleanly, got:\n{}",
    rendered(&diagnostics, "effects.tg", ctl)
  );
  assert!(
    togi_codegen::effect_codegen_diagnostics(&db, package, file).is_empty(),
    "performed ctl operations have no codegen effect diagnostics"
  );
  let code = togi_codegen::emit_js(&db, package, file)
    .code
    .expect("ctl code must emit as a generator");
  assert!(
    code.contains("function* fail($h)") && code.contains("effect: 'Abort'"),
    "fail must be a generator yielding its request, got:\n{code}"
  );

  let plain = "\
export fn shout() -> String with Js {
  console.log('x')
  'y'
}
";
  let (db, package, file) = source_file(path, plain);
  assert!(
    togi_types::module_diagnostics(&db, package, file).is_empty(),
    "Js-only code must type-check cleanly"
  );
  assert!(
    togi_codegen::effect_codegen_diagnostics(&db, package, file).is_empty(),
    "Js-only code has no codegen effect diagnostics"
  );
  assert!(
    togi_codegen::emit_js(&db, package, file).code.is_some(),
    "Js-only code must emit exactly as before"
  );
}

#[test]
fn err_fixtures() {
  insta::glob!("fixtures/err/*.tg", |path| {
    let source = fs::read_to_string(path).unwrap();
    let (db, package, file) = source_file(path, &source);
    let name = path.file_name().unwrap().to_string_lossy();
    let diagnostics = togi_types::module_diagnostics(&db, package, file);
    assert!(
      !diagnostics.is_empty(),
      "{} must produce at least one diagnostic",
      path.display()
    );
    let emitted = togi_codegen::emit_js(&db, package, file);
    // Warnings (an unreachable match arm) do not stop emission; an
    // error diagnostic anywhere in the file does.
    let has_error = diagnostics
      .iter()
      .any(|diagnostic| !diagnostic.is_warning());
    assert!(
      !has_error || emitted.code.is_none(),
      "{} must not emit code while it has errors",
      path.display()
    );
    let snapshot = rendered(&diagnostics, &name, &source);
    insta::with_settings!({ description => source.as_str(), omit_expression => true }, {
      insta::assert_snapshot!(snapshot);
    });
  });
}

/// Directory run fixtures: a package (`main.tg` is the entry). Every
/// module's JavaScript is snapshotted (sorted by path), the package is
/// written to a temp dir mirroring its paths (any non-`.tg` files in
/// the fixture — data files such as `tasks.json` — are copied
/// verbatim), and the entry is run with `node` from that temp dir, so
/// a program reading a relative path finds its fixture data;
/// stdout/stderr/exit code join the same snapshot.
#[test]
fn run_package_fixtures() {
  let node = node_path();
  let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/run");
  let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
    .unwrap()
    .filter_map(Result::ok)
    .map(|entry| entry.path())
    .filter(|path| path.is_dir())
    .collect();
  dirs.sort();
  for dir in &dirs {
    let fixture = dir.file_name().unwrap().to_string_lossy().into_owned();
    let files = package_files(dir);
    assert!(!files.is_empty(), "{} has no .tg files", dir.display());
    let (db, package, sources) = package_of(&files);
    let dir_text = dir.display().to_string();
    let mut all_diagnostics = String::new();
    for ((rel, _, source), file) in files.iter().zip(&sources) {
      let diagnostics = togi_types::module_diagnostics(&db, package, *file);
      all_diagnostics.push_str(&rendered(&diagnostics, rel, source));
    }
    assert!(
      all_diagnostics.is_empty(),
      "{} must compile cleanly, got:\n{}",
      dir.display(),
      all_diagnostics.replace(&dir_text, "<fixture>")
    );

    let temp = env::temp_dir().join(format!("togi-codegen-pkg-{}-{fixture}", std::process::id()));
    fs::create_dir_all(&temp).unwrap();
    fs::write(temp.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
    common::link_std(&temp);
    // Data files ride along verbatim (mirroring their fixture paths);
    // `.tg` sources are represented by their emitted `.js` below.
    copy_data_files(dir, dir, &temp);
    let mut snapshot = String::new();
    for ((rel, _, _), file) in files.iter().zip(&sources) {
      let emitted = togi_codegen::emit_js(&db, package, *file);
      let code = emitted.code.expect("a clean module emits code");
      let source_map = emitted.source_map.expect("emission includes a source map");
      assert!(
        source_map.contains(&format!("\"sources\":[\"{rel}\"]")),
        "{}: source map sources must be the relative .tg path, got {source_map}",
        dir.display()
      );
      let js_rel = Path::new(rel).with_extension("js");
      let js_path = temp.join(&js_rel);
      if let Some(parent) = js_path.parent() {
        fs::create_dir_all(parent).unwrap();
      }
      fs::write(&js_path, &code).unwrap();
      fs::write(
        temp.join(Path::new(rel).with_extension("js.map")),
        &source_map,
      )
      .unwrap();
      let _ = write!(snapshot, "## {rel} → {}\n\n", js_rel.display());
      snapshot.push_str(&code);
      if !code.ends_with('\n') {
        snapshot.push('\n');
      }
      snapshot.push('\n');
    }
    let output = Command::new(&node)
      .current_dir(&temp)
      .arg(temp.join("main.js"))
      .output()
      .unwrap();
    let temp_text = temp.display().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).replace(&temp_text, "<tmp>");
    let stderr = String::from_utf8_lossy(&output.stderr).replace(&temp_text, "<tmp>");
    let status = output.status.code().unwrap_or(-1);
    assert_eq!(status, 0, "package fixture exited with {status}:\n{stderr}");
    let _ = write!(
      snapshot,
      "## Node\n\nexit code: {status}\n\nstdout:\n```\n{stdout}```\n\nstderr:\n```\n{stderr}```\n"
    );
    let description = files
      .iter()
      .map(|(rel, _, source)| format!("--- {rel}\n{source}"))
      .collect::<Vec<_>>()
      .join("\n");
    insta::with_settings!({ description => description.as_str(), omit_expression => true }, {
      insta::assert_snapshot!(format!("run_package_fixtures@{fixture}"), snapshot);
    });
  }
}

/// Directory err fixtures: a package that must produce diagnostics.
/// Every file's rendered diagnostics (sorted by path) are snapshotted.
#[test]
fn err_package_fixtures() {
  let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/err");
  let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
    .unwrap()
    .filter_map(Result::ok)
    .map(|entry| entry.path())
    .filter(|path| path.is_dir())
    .collect();
  dirs.sort();
  for dir in &dirs {
    let fixture = dir.file_name().unwrap().to_string_lossy().into_owned();
    let files = package_files(dir);
    assert!(!files.is_empty(), "{} has no .tg files", dir.display());
    let (db, package, sources) = package_of(&files);
    let mut snapshot = String::new();
    for ((rel, _, source), file) in files.iter().zip(&sources) {
      let diagnostics = togi_types::module_diagnostics(&db, package, *file);
      assert!(
        togi_codegen::emit_js(&db, package, *file).code.is_none()
          || diagnostics.iter().all(togi_db::Diagnostic::is_warning),
        "{} ({rel}) must not emit code while it has errors",
        dir.display()
      );
      if !diagnostics.is_empty() {
        let _ = write!(snapshot, "## {rel}\n\n");
        snapshot.push_str(&rendered(&diagnostics, rel, source));
      }
    }
    assert!(
      !snapshot.is_empty(),
      "{} must produce at least one diagnostic",
      dir.display()
    );
    let description = files
      .iter()
      .map(|(rel, _, source)| format!("--- {rel}\n{source}"))
      .collect::<Vec<_>>()
      .join("\n");
    insta::with_settings!({ description => description.as_str(), omit_expression => true }, {
      insta::assert_snapshot!(format!("err_package_fixtures@{fixture}"), snapshot);
    });
  }
}
