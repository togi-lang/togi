use std::{
  path::{Path, PathBuf},
  process::ExitCode,
  time::Duration,
};

use togi_cli::workspace::{
  absolute_normalized,
  load_package_dir,
  normalize_path,
  rebase_to_common_ancestor,
  single_package,
  sorted_package,
};

mod doctest;
mod node_exec;
mod runner;
mod safe_write;
mod snapshots;

#[cfg(test)]
use doctest::example_bodies;
#[cfg(test)]
pub use doctest::{Doctest, collect_doctests, collect_skipped_doctests};
#[cfg(test)]
use node_exec::{has_json_report, has_summary, premature_exit_during};
pub use node_exec::{parse_summary, run_node_captured_timeout};
#[cfg(test)]
use runner::render_runner_with_doctest_skips;
use runner::run_tests;
pub use runner::{render_runner, report_unhandled_test_effects};
#[cfg(test)]
use snapshots::build_transformed_package_with;
pub use snapshots::{build_transformed_package, collect_snapshot_sites};

/// Default per-run time limit for `sumu test` node runs (one whole
/// suite run, or one probe/update run): long enough that no ordinary
/// suite reaches it, short enough that a runaway test cannot hang a
/// CI job forever. `--mutate` keeps its shorter per-mutant default
/// (see `mutate::MUTANT_RUN_TIMEOUT`) unless `--timeout` is given.
pub const DEFAULT_TEST_TIMEOUT: Duration = Duration::from_secs(120);

/// Options for `sumu test` beyond the target and name filter.
#[derive(Clone, Copy, Default)]
#[allow(
  clippy::struct_excessive_bools,
  reason = "four independent CLI flags; grouping them would churn every constructor for no gain"
)]
pub struct TestOptions {
  /// Rewrite inline snapshot literals and `file:` snapshots to the
  /// actual rendered values.
  pub update: bool,
  /// Generate `--fuzz` case counts for property tests.
  pub fuzz: bool,
  /// Run mutation testing over exported functions (`--mutate`).
  pub mutate: bool,
  /// External `--seed` for generated cases; `None` keeps the default
  /// deterministic derivation byte-identical.
  pub seed: Option<u64>,
  /// Emit the machine-readable JSON report instead of human lines
  /// (`--json`): stdout is a single
  /// `{tests:[{name,status,counterexample?,seed?,message?,output?}],passed,failed}`
  /// object (statuses `passed`/`failed`/`skipped`; seeds stay decimal
  /// strings so full u64 precision survives). Per-test `console.*`
  /// output — including the stdout-writing `dir`/`dirxml`/`table`/
  /// `count`/`timeLog`/`timeEnd` (plus `trace`/`assert`/`group`) —
  /// is captured into that test's `output` field (lines joined by
  /// `\n`, present only when non-empty) instead of polluting
  /// stdout; output produced outside any test (module loading)
  /// goes to stderr, so stdout stays exactly one JSON object.
  /// Direct `process.stdout.write` is the documented residual: it
  /// is not captured and still pollutes stdout.
  pub json: bool,
  /// Per-run wall-clock time limit for the node test runner
  /// (`--timeout`); enforced only in this Rust process (never inside
  /// the seeded test scheduler) and killing the runner's whole
  /// process group. `None` selects [`DEFAULT_TEST_TIMEOUT`] (or the
  /// shorter `--mutate` default).
  pub timeout: Option<Duration>,
}

impl TestOptions {
  /// The effective per-run time limit: the `--timeout` override when
  /// given, else [`DEFAULT_TEST_TIMEOUT`]. (`--mutate` substitutes
  /// its own shorter default when no override is given.)
  pub fn effective_timeout(self) -> Duration {
    self.timeout.unwrap_or(DEFAULT_TEST_TIMEOUT)
  }
}

pub fn test_command(path: &Path, filter: Option<&str>, options: TestOptions) -> ExitCode {
  if path.is_dir() {
    let loaded = match load_package_dir(path, "test") {
      Ok(loaded) => loaded,
      Err(code) => return code,
    };
    let src_abs = absolute_normalized(&path.join("src"));
    let abs_paths: Vec<PathBuf> = loaded
      .files
      .iter()
      .map(|file| normalize_path(&src_abs.join(&file.rel)))
      .collect();
    let (files, file_ids, common_root) =
      rebase_to_common_ancestor(&loaded.db, &loaded.files, &loaded.file_ids, &abs_paths);
    run_tests(&loaded.db, &files, &file_ids, &common_root, filter, options)
  } else {
    let (loaded, entry) = match single_package(path) {
      Ok(found) => found,
      Err(code) => return code,
    };
    let abs_paths: Vec<PathBuf> = loaded
      .files
      .iter()
      .map(|file| normalize_path(&entry.dir.join(&file.rel)))
      .collect();
    let (disk_files, file_ids, common_root) =
      rebase_to_common_ancestor(&loaded.db, &loaded.files, &loaded.file_ids, &abs_paths);
    let (sorted_files, sorted_ids) = sorted_package(&disk_files, &file_ids);
    run_tests(
      &loaded.db,
      &sorted_files,
      &sorted_ids,
      &common_root,
      filter,
      options,
    )
  }
}

#[cfg(test)]
mod tests {
  use togi_cli::workspace::DiskFile;

  use super::{Doctest, collect_doctests, collect_skipped_doctests, example_bodies};

  fn lines(text: &str) -> Vec<String> {
    text.lines().map(ToOwned::to_owned).collect()
  }

  #[test]
  fn example_bodies_read_fenced_and_inline_forms_only() {
    let fenced = lines("@example\n```\ninspect(add(1, 2), '4')\n```");
    assert_eq!(example_bodies(&fenced), ["inspect(add(1, 2), '4')"]);
    let fenced_lang = lines("@example\n```togi\nlet x = 1\ninspect(x, '1')\n```\n@param a");
    assert_eq!(example_bodies(&fenced_lang), ["let x = 1\ninspect(x, '1')"]);
    let inline = lines("@example inspect(add(1, 2), '4')");
    assert_eq!(example_bodies(&inline), ["inspect(add(1, 2), '4')"]);
    // A caption remainder that does not parse as togi is prose, not
    // a doctest body.
    let caption = lines("@example Usage: add two numbers");
    assert_eq!(example_bodies(&caption), Vec::<String>::new());
    let caption_words = lines("@example add two numbers together");
    assert_eq!(example_bodies(&caption_words), Vec::<String>::new());
    // Prose between a bare tag and a fence is skipped; the fence is
    // still this tag's example.
    let prose_then_fence =
      lines("@example\nHere is how you call it:\n```\ninspect(add(1, 2), '4')\n```");
    assert_eq!(example_bodies(&prose_then_fence), [
      "inspect(add(1, 2), '4')"
    ]);
    // A caption on the tag line likewise does not hide a later fence.
    let caption_then_fence =
      lines("@example Usage: add two numbers\n```\ninspect(add(1, 2), '4')\n```");
    assert_eq!(example_bodies(&caption_then_fence), [
      "inspect(add(1, 2), '4')"
    ]);
    // Unfenced lines after a bare `@example` are prose, even when
    // they look like code: capturing them would generate a doctest
    // out of explanatory text.
    let unfenced = lines("@example\ninspect(add(1, 2), '4')\n@returns sum");
    assert_eq!(example_bodies(&unfenced), Vec::<String>::new());
    let prose = lines("@example\nHere is how you call it:\ninspect(add(1, 2), '4')");
    assert_eq!(example_bodies(&prose), Vec::<String>::new());
    // A fence after blank lines still belongs to the tag.
    let blank_then_fence = lines("@example\n\n```\ninspect(add(1, 2), '4')\n```");
    assert_eq!(example_bodies(&blank_then_fence), [
      "inspect(add(1, 2), '4')"
    ]);
    // Prose after a bare tag does not hide a later example.
    let later = lines("@example\nSome prose.\n@example inspect(add(1, 2), '4')");
    assert_eq!(example_bodies(&later), ["inspect(add(1, 2), '4')"]);
    assert_eq!(
      example_bodies(&lines("Adds two numbers.")),
      Vec::<String>::new()
    );
    assert_eq!(
      example_bodies(&lines("@examples not a tag")),
      Vec::<String>::new()
    );
  }

  #[test]
  fn collect_doctests_finds_examples_through_the_cst() {
    let text = "/**\n * @example\n * ```\n * inspect(add(1, 2), '4')\n * ```\n */\nexport fn add(a: Int, b: Int) -> Int = a + b\n\n/** @example inspect(mul(2, 3), '6') */\nexport fn mul(a: Int, b: Int) -> Int = a * b\n";
    let db = togi_db::Database::default();
    let file_id = togi_db::SourceFile::new(
      &db,
      "m.tg".to_owned(),
      text.to_owned(),
      togi_syntax::FileKind::Tg,
    );
    let files = vec![DiskFile {
      rel: "m.tg".to_owned(),
      text: text.to_owned(),
      kind: togi_syntax::FileKind::Tg,
    }];
    let doctests = collect_doctests(&db, &files, &[file_id], None);
    assert_eq!(doctests.len(), 2);
    assert_eq!(doctests[0].test_name, "sumu_doctest_add_0");
    assert_eq!(doctests[0].body, "inspect(add(1, 2), '4')");
    assert_eq!(doctests[1].test_name, "sumu_doctest_mul_0");
    assert_eq!(doctests[1].body, "inspect(mul(2, 3), '6')");
    // The runner filter matches on the generated test name.
    let filtered = collect_doctests(&db, &files, &[file_id], Some("mul"));
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].test_name, "sumu_doctest_mul_0");
  }

  #[test]
  fn collect_doctests_ignores_prose_after_a_bare_example_tag() {
    // Regression: prose following `@example` must not become a
    // doctest (it would not compile and would fail every test run),
    // while the inline and fenced forms on sibling items still do.
    let text = "/**\n * Adds.\n * @example\n * Here is how you call it:\n * just add the numbers\n */\nexport fn add(a: Int, b: Int) -> Int = a + b\n\n/** @example inspect(mul(2, 3), '6') */\nexport fn mul(a: Int, b: Int) -> Int = a * b\n";
    let db = togi_db::Database::default();
    let file_id = togi_db::SourceFile::new(
      &db,
      "m.tg".to_owned(),
      text.to_owned(),
      togi_syntax::FileKind::Tg,
    );
    let files = vec![DiskFile {
      rel: "m.tg".to_owned(),
      text: text.to_owned(),
      kind: togi_syntax::FileKind::Tg,
    }];
    let doctests = collect_doctests(&db, &files, &[file_id], None);
    assert_eq!(doctests.len(), 1);
    assert_eq!(doctests[0].test_name, "sumu_doctest_mul_0");
    assert_eq!(doctests[0].body, "inspect(mul(2, 3), '6')");
  }

  #[test]
  fn collect_skipped_doctests_names_code_like_spellings() {
    // S13/#71: the three code-like spellings from the repro are
    // collected as named skips (never run, never dropped), while
    // pure prose after a bare tag stays silent and runnable forms
    // on sibling items still collect as doctests.
    let text = "/**\n * @example\n * inspect(add(1, 2), '999')\n */\nexport fn add(a: Int, b: Int) -> Int = a + b\n\n/** @example addEq(1, 2) == 999 */\nexport fn addEq(a: Int, b: Int) -> Int = a + b\n\n/** @example inspect(addProse(1, 2), '999') — wrong on purpose */\nexport fn addProse(a: Int, b: Int) -> Int = a + b\n\n/**\n * @example\n * Here is how you call it:\n * just add the numbers\n */\nexport fn prose(a: Int, b: Int) -> Int = a + b\n\n/** @example inspect(mul(2, 3), '6') */\nexport fn mul(a: Int, b: Int) -> Int = a * b\n";
    let db = togi_db::Database::default();
    let file_id = togi_db::SourceFile::new(
      &db,
      "m.tg".to_owned(),
      text.to_owned(),
      togi_syntax::FileKind::Tg,
    );
    let files = vec![DiskFile {
      rel: "m.tg".to_owned(),
      text: text.to_owned(),
      kind: togi_syntax::FileKind::Tg,
    }];
    let skipped = collect_skipped_doctests(&db, &files, &[file_id], None);
    let names: Vec<&str> = skipped.iter().map(|skip| skip.test_name.as_str()).collect();
    assert_eq!(names, [
      "sumu_doctest_add_0",
      "sumu_doctest_addEq_0",
      "sumu_doctest_addProse_0"
    ]);
    assert!(
      skipped[0].reason.contains("unfenced @example"),
      "{skipped:?}"
    );
    assert!(
      skipped[1].reason.contains("is not a call statement"),
      "{skipped:?}"
    );
    assert!(skipped[2].reason.contains("does not parse"), "{skipped:?}");
    // The runnable sibling still collects, and nothing runs for
    // the skipped spellings.
    let doctests = collect_doctests(&db, &files, &[file_id], None);
    assert_eq!(doctests.len(), 1);
    assert_eq!(doctests[0].test_name, "sumu_doctest_mul_0");
    assert_eq!(
      example_bodies(&lines("@example\ninspect(add(1, 2), '4')")),
      Vec::<String>::new()
    );
  }

  #[test]
  fn transformed_package_appends_doctest_functions() {
    let disk = DiskFile {
      rel: "m.tg".to_owned(),
      text: "export fn add(a: Int, b: Int) -> Int = a + b\n".to_owned(),
      kind: togi_syntax::FileKind::Tg,
    };
    let doctests = vec![Doctest {
      file_index: 0,
      test_name: "sumu_doctest_add_0".to_owned(),
      body: "inspect(add(1, 2), '4')".to_owned(),
    }];
    let transformed = super::build_transformed_package_with(
      std::slice::from_ref(&disk),
      &[],
      std::path::Path::new("."),
      false,
      None,
      &doctests,
    )
    .expect("doctests alone need the transform");
    assert!(
      transformed.files[0]
        .text
        .contains("#[test]\nfn sumu_doctest_add_0() {\ninspect(add(1, 2), '4')\n}")
    );
    // Without sites or doctests there is still nothing to transform.
    assert!(
      super::build_transformed_package_with(
        std::slice::from_ref(&disk),
        &[],
        std::path::Path::new("."),
        false,
        None,
        &[],
      )
      .is_none()
    );
  }

  #[test]
  fn runner_skips_modules_without_tests_or_contracts() {
    // A module with neither `#[test]`s nor a testable contract must
    // not be imported by the runner (its top-level side effects must
    // not run), unless a module that has tests imports it.
    let texts = [
      (
        "main.tg",
        "import * as h from './helper.tg'\n\n#[test]\nfn works() {\n  inspect(h.value(), '1')\n}\n",
      ),
      ("helper.tg", "export fn value() -> Int = 1\n"),
      ("stray.tg", "export fn unused() -> Int = 2\n"),
      (
        "contract.tg",
        "#[requires(n >= 0)]\nexport fn clamped(n: Int) -> Int = n\n",
      ),
    ];
    let db = togi_db::Database::default();
    let files: Vec<DiskFile> = texts
      .iter()
      .map(|(rel, text)| DiskFile {
        rel: (*rel).to_owned(),
        text: (*text).to_owned(),
        kind: togi_syntax::FileKind::Tg,
      })
      .collect();
    let file_ids: Vec<togi_db::SourceFile> = texts
      .iter()
      .map(|(rel, text)| {
        togi_db::SourceFile::new(
          &db,
          (*rel).to_owned(),
          (*text).to_owned(),
          togi_syntax::FileKind::Tg,
        )
      })
      .collect();
    let package = togi_db::Package::new(&db, ".".to_owned(), file_ids.clone());
    let runner = super::render_runner_with_doctest_skips(
      &db,
      package,
      &files,
      &file_ids,
      None,
      super::TestOptions::default(),
      &[],
      &[],
      None,
    );
    for kept in ["./main.js", "./helper.js", "./contract.js"] {
      assert!(
        runner.contains(&format!("\"{kept}\"")),
        "runner must import {kept}:\n{runner}"
      );
    }
    assert!(
      !runner.contains("\"./stray.js\""),
      "runner must not import a module with no tests or contracts:\n{runner}"
    );
  }

  #[test]
  fn completion_summary_detection() {
    assert!(super::has_summary("ok a\n2 passed, 0 failed\n"));
    assert!(!super::has_summary("FAIL a: nope\n"));
    assert!(!super::has_summary(""));
    assert!(super::has_json_report(
      "{\"tests\":[],\"passed\":0,\"failed\":0}\n"
    ));
    assert!(!super::has_json_report("FAIL a: nope\n"));
    assert!(!super::has_json_report("{\"tests\":[]}"));
    assert!(!super::has_json_report(""));
    assert_eq!(
      super::premature_exit_during(
        "sumu: test runner exited prematurely during test sneaky (no completion summary)\n"
      ),
      Some("test sneaky")
    );
    assert_eq!(super::premature_exit_during("node: boom\n"), None);
  }
}
