//! `sumu test --mutate` (ADR-0032): deterministically mutate exported
//! function bodies and the comparison operators of their
//! `#[requires]` / `#[ensures]` contract clauses, re-run the test
//! suite against each mutant through the same emit+node pipeline as
//! a plain `sumu test`, and report the mutants that survive (suite
//! still passes) with their source locations. Exit 1 when any mutant
//! survives, 0 when none does.
//!
//! The mutant set is deliberately small and compile-preserving:
//! integer literal bumps (`v + 1`, `v - 1`, `0`), arithmetic swaps
//! (`+` <-> `-`, `*` -> `+`), and comparison flips (`<` <-> `>`,
//! `<=` <-> `>=`, `==` <-> `!=`). A clause mutant flips one
//! comparison inside a `requires`/`ensures` clause of an exported
//! function (same operator set as body mutants) and is reported with
//! its clause location; a surviving clause mutant means the suite
//! (contract tests included) never exercises that clause boundary.
//! Refinement and loop-invariant ranges stay excluded. A mutant
//! whose mutated package no longer compiles or emits counts as
//! invalid, never as killed or surviving.

use std::{io::Write as _, path::Path, process::ExitCode, time::Duration};

use togi_cli::{
  json::{DiagSink, report_build_gate},
  workspace::{DiskFile, write_output},
};
use togi_syntax::{AstNode as _, TogiSyntaxKind};

use crate::{
  run::{EmitRequest, emit_package_and_link, prepare_temp},
  test_cmd::{
    TestOptions,
    build_transformed_package,
    collect_snapshot_sites,
    parse_summary,
    render_runner,
    report_unhandled_test_effects,
    run_node_captured_timeout,
  },
};

/// Maximum number of mutants run in one `--mutate` invocation;
/// generated mutants beyond the cap (in deterministic source order)
/// are reported and skipped.
pub const MAX_MUTANTS: usize = 50;

/// Per-run timeout for every captured suite run under `--mutate`
/// (baseline and mutants alike): a mutant whose suite does not
/// finish within it — e.g. a countdown mutated into an endless
/// loop — is killed and counts as killed by timeout, so total
/// `--mutate` wall time stays bounded (at most this per run plus
/// compile/emit overhead per mutant). The bound is disclosed in
/// every summary line.
pub const MUTANT_RUN_TIMEOUT: Duration = Duration::from_secs(5);

/// One generated mutant: a single source-text edit in an exported
/// function body, or in a `#[requires]` / `#[ensures]` clause of one
/// (`clause` is then `"requires"` or `"ensures"`).
#[derive(Debug)]
struct Mutant {
  file_index: usize,
  function_name: String,
  clause: Option<&'static str>,
  range: (usize, usize),
  original: String,
  replacement: String,
  description: String,
}

/// The outcome of one captured suite run (baseline or mutant).
enum SuiteOutcome {
  /// The package did not compile, emit, or reach node (gate, emit, or
  /// runner-write failure; diagnostics already shown when noisy).
  Invalid,
  /// Node ran the suite to completion with this captured output
  /// (or was killed at [`MUTANT_RUN_TIMEOUT`], in which case
  /// `timed_out` is set and the suite did not pass).
  Ran {
    code: ExitCode,
    stdout: String,
    stderr: String,
    timed_out: bool,
  },
}

/// Whether a captured runner output reports any failed test in its
/// `<n> passed, <m> failed` summary (the last such line wins, as in
/// `apply_snapshot_updates`).
fn suite_failed(stdout: &str) -> bool {
  stdout
    .lines()
    .rev()
    .find_map(parse_summary)
    .is_some_and(|(_, failed)| failed > 0)
}

/// Runs the suite once against `files` through the plain pipeline
/// (snapshot `file:` transform, build gate, emit, runner, node) with
/// output captured. When `noisy`, gate/effect diagnostics print to
/// stderr (the baseline run); otherwise the gate sink collects and
/// discards them so per-mutant failures stay silent.
#[allow(
  clippy::too_many_arguments,
  reason = "a suite run needs the package, filter/fuzz mode, output verbosity and timeout together"
)]
fn run_suite_once(
  db: &togi_db::Database,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  origin_dir: &Path,
  filter: Option<&str>,
  fuzz: bool,
  noisy: bool,
  timeout: Duration,
) -> SuiteOutcome {
  let original_package = togi_db::Package::new(
    db,
    origin_dir.to_string_lossy().into_owned(),
    file_ids.to_vec(),
  );
  let sites = collect_snapshot_sites(db, original_package, files, file_ids, origin_dir, filter);
  let transformed = build_transformed_package(files, &sites, origin_dir, false, None);
  let (eff_db, eff_files, eff_ids): (&togi_db::Database, &[DiskFile], &[togi_db::SourceFile]) =
    transformed
      .as_ref()
      .map_or((db, files, file_ids), |transformed| {
        (&transformed.db, &transformed.files, &transformed.file_ids)
      });
  let package = togi_db::Package::new(
    eff_db,
    origin_dir.to_string_lossy().into_owned(),
    eff_ids.to_vec(),
  );
  let mut sink = if noisy {
    DiagSink::Stderr
  } else {
    DiagSink::Json(Vec::new())
  };
  if report_build_gate(eff_db, package, eff_files, eff_ids, origin_dir, &mut sink) {
    return SuiteOutcome::Invalid;
  }
  // Unhandled-effect reporting prints itself; only the baseline run
  // pays it (a mutant text edit cannot introduce an effect row).
  if noisy && report_unhandled_test_effects(eff_db, package, eff_files, eff_ids, filter) {
    return SuiteOutcome::Invalid;
  }
  let Ok(temp) = prepare_temp(origin_dir) else {
    return SuiteOutcome::Invalid;
  };
  let entry_rel = eff_files
    .first()
    .map_or("main.tg", |file| file.rel.as_str());
  if emit_package_and_link(EmitRequest {
    db: eff_db,
    package,
    files: eff_files,
    file_ids: eff_ids,
    entry_rel,
    temp: temp.path(),
    test_mode: true,
    base_dir: origin_dir,
  })
  .is_err()
  {
    return SuiteOutcome::Invalid;
  }
  let options = TestOptions {
    update: false,
    fuzz,
    mutate: false,
    seed: None,
    json: false,
    timeout: Some(timeout),
  };
  let runner = render_runner(
    eff_db, package, eff_files, eff_ids, filter, options, &sites, None,
  );
  let runner_path = temp.path().join("run-tests.mjs");
  if write_output(&runner_path, &runner).is_err() {
    return SuiteOutcome::Invalid;
  }
  let run = run_node_captured_timeout(&runner_path, Some(timeout));
  SuiteOutcome::Ran {
    code: run.code,
    stdout: run.stdout,
    stderr: run.stderr,
    timed_out: run.timed_out,
  }
}

/// Line/column (1-based, in characters) of byte `start` in
/// `source`, mirroring the diagnostics helpers in `togi_cli::json`
/// and `crate::lint` (both private to their modules).
fn line_column(source: &str, start: usize) -> (usize, usize) {
  let upto = start.min(source.len());
  let prefix = &source[.. upto];
  let line = prefix.matches('\n').count() + 1;
  let column = prefix
    .rsplit('\n')
    .next()
    .map_or(1, |last| last.chars().count() + 1);
  (line, column)
}

/// The source range `(start, end)` bytes of `id` in `source_map`.
fn range_of(source_map: &togi_hir::BodySourceMap, id: togi_hir::ExprId) -> (usize, usize) {
  let range = source_map.expr_range(id);
  (usize::from(range.start()), usize::from(range.end()))
}

/// Whether `range` starts inside any excluded (refinement/invariant)
/// clause range. Contract clauses are not excluded wholesale: they
/// generate clause mutants instead (see `collect_mutants`).
fn in_excluded(range: (usize, usize), excluded: &[(usize, usize)]) -> bool {
  excluded
    .iter()
    .any(|(start, end)| range.0 >= *start && range.0 < *end)
}

/// The plain decimal integer spelled by a number literal, if any
/// (underscores allowed; hex, floats, exponents, and `n` suffixes are
/// skipped rather than guessed at). Literals are written unsigned in
/// the HIR (a leading `-` is a unary expression), so this parses the
/// digits as written.
fn plain_int(literal: &str) -> Option<i128> {
  if literal.is_empty() || !literal.chars().all(|ch| ch.is_ascii_digit() || ch == '_') {
    return None;
  }
  literal.replace('_', "").parse().ok()
}

/// One binary-expression operator token from the CST: its trimmed
/// byte range, its kind, and the exact text as written (so `===`
/// mutants to `!==`, not to `!=` plus a stray `=`).
struct OperatorToken {
  range: (usize, usize),
  kind: TogiSyntaxKind,
  text: String,
}

/// Every operator token of a `TOGI_BINARY_EXPRESSION` in `text`,
/// located through the CST (comments and strings are trivia/literal
/// tokens, never operator tokens, so an operator character inside
/// `x /* + */ + 1` cannot be mistaken for the real operator).
fn binary_operator_tokens(text: &str, kind: togi_syntax::FileKind) -> Vec<OperatorToken> {
  let parsed = togi_syntax::parse(text, kind);
  let mut tokens = Vec::new();
  for node in parsed.syntax().descendants() {
    let Some(binary) = togi_syntax::TogiBinaryExpression::cast(node) else {
      continue;
    };
    let Ok(operator) = binary.operator() else {
      continue;
    };
    let range = operator.text_trimmed_range();
    tokens.push(OperatorToken {
      range: (usize::from(range.start()), usize::from(range.end())),
      kind: operator.kind(),
      text: operator.text_trimmed().to_owned(),
    });
  }
  tokens
}

/// Locates the operator token between the operand ranges among the
/// CST operator `tokens` and returns its byte range plus the exact
/// text as written. `None` — the mutant is then skipped, never
/// guessed at — unless exactly one token for `op` lies wholly in
/// the gap and its text matches the spelling for its kind.
fn operator_range(
  text: &str,
  tokens: &[OperatorToken],
  left_end: usize,
  right_start: usize,
  op: togi_hir::BinaryOp,
) -> Option<((usize, usize), String, String)> {
  use togi_hir::BinaryOp;
  // (token kind, spelling as written, mutant spelling).
  let candidates: &[(TogiSyntaxKind, &str, &str)] = match op {
    BinaryOp::Add => &[(TogiSyntaxKind::PLUS, "+", "-")],
    BinaryOp::Subtract => &[(TogiSyntaxKind::MINUS, "-", "+")],
    BinaryOp::Multiply => &[(TogiSyntaxKind::STAR, "*", "+")],
    BinaryOp::LessThan => &[(TogiSyntaxKind::L_ANGLE, "<", ">")],
    BinaryOp::GreaterThan => &[(TogiSyntaxKind::R_ANGLE, ">", "<")],
    BinaryOp::LessOrEqual => &[(TogiSyntaxKind::LTEQ, "<=", ">=")],
    BinaryOp::GreaterOrEqual => &[(TogiSyntaxKind::GTEQ, ">=", "<=")],
    BinaryOp::Equal => &[
      (TogiSyntaxKind::EQ3, "===", "!=="),
      (TogiSyntaxKind::EQ2, "==", "!="),
    ],
    BinaryOp::NotEqual => &[
      (TogiSyntaxKind::NEQ2, "!==", "=="),
      (TogiSyntaxKind::NEQ, "!=", "=="),
    ],
    BinaryOp::Power | BinaryOp::Divide | BinaryOp::Remainder | BinaryOp::And | BinaryOp::Or => {
      return None;
    },
  };
  let mut found: Option<((usize, usize), String, String)> = None;
  for token in tokens {
    let Some(&(_, spelling, replacement)) =
      candidates.iter().find(|(kind, _, _)| *kind == token.kind)
    else {
      continue;
    };
    if token.range.0 < left_end || token.range.1 > right_start {
      continue;
    }
    // The token's own text must be the spelling for its kind, and
    // the source slice at its range must agree; otherwise the
    // location is ambiguous and the mutant is skipped.
    if token.text != spelling || text.get(token.range.0 .. token.range.1) != Some(spelling) {
      return None;
    }
    if found.is_some() {
      return None;
    }
    found = Some((token.range, spelling.to_owned(), replacement.to_owned()));
  }
  found
}

/// Whether `op` is a comparison operator (its flip is described as a
/// comparison, not an arithmetic swap).
const fn is_comparison(op: togi_hir::BinaryOp) -> bool {
  matches!(
    op,
    togi_hir::BinaryOp::LessThan
      | togi_hir::BinaryOp::GreaterThan
      | togi_hir::BinaryOp::LessOrEqual
      | togi_hir::BinaryOp::GreaterOrEqual
      | togi_hir::BinaryOp::Equal
      | togi_hir::BinaryOp::NotEqual
  )
}

/// Generates every mutant of every exported (non-test) function body
/// and every comparison flip of its `#[requires]` / `#[ensures]`
/// clauses, in source order: files in package order, then by byte
/// range, then by replacement text. Generation is a pure function
/// of the sources, so survivor ordering is identical across runs.
#[allow(
  clippy::too_many_lines,
  reason = "one scan over every exported body: exclusion ranges, literal bumps and operator flips belong together"
)]
fn collect_mutants(
  db: &togi_db::Database,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
) -> Vec<Mutant> {
  let mut mutants = Vec::new();
  for (file_index, file_id) in file_ids.iter().enumerate() {
    let Some(disk) = files.get(file_index) else {
      continue;
    };
    let operator_tokens = binary_operator_tokens(&disk.text, disk.kind);
    let tree = togi_hir::module_item_tree(db, *file_id);
    for item in &tree.items {
      let togi_hir::Item::Function(item) = item else {
        continue;
      };
      if item.is_test || !item.is_exported_value(&tree) {
        continue;
      }
      let with_map = togi_hir::function_body_with_source_map(db, *file_id, item.id);
      // Contract clauses generate clause mutants: a comparison flip
      // inside a `requires`/`ensures` clause (same operator set as
      // body mutants), reported with its clause. Refinement and
      // loop-invariant ranges stay excluded from generation.
      let mut clause_ranges: Vec<(&'static str, (usize, usize))> = Vec::new();
      for (kind, ranges) in [
        ("requires", &with_map.source_map.requires_ranges),
        ("ensures", &with_map.source_map.ensures_ranges),
      ] {
        clause_ranges.extend(
          ranges
            .iter()
            .map(|range| (kind, (usize::from(range.start()), usize::from(range.end())))),
        );
      }
      let mut excluded: Vec<(usize, usize)> = Vec::new();
      for ranges in [
        &with_map.source_map.refinement_ranges,
        &with_map.source_map.loop_invariant_ranges,
      ] {
        excluded.extend(
          ranges
            .iter()
            .map(|range| (usize::from(range.start()), usize::from(range.end()))),
        );
      }
      let clause_of = |range: (usize, usize)| {
        clause_ranges
          .iter()
          .find(|(_, (start, end))| range.0 >= *start && range.0 < *end)
          .map(|(kind, _)| *kind)
      };
      for (index, expr) in with_map.body.exprs.iter().enumerate() {
        let expr_id = togi_hir::ExprId(u32::try_from(index).unwrap_or(u32::MAX));
        let range = range_of(&with_map.source_map, expr_id);
        if let Some(clause) = clause_of(range) {
          // Only comparison flips are generated inside a clause:
          // literal bumps and arithmetic swaps there would change
          // the spec's constants rather than its boundary, and the
          // clause mutants exist to probe exactly those boundaries.
          let togi_hir::Expr::Binary { op, left, right } = expr else {
            continue;
          };
          if !is_comparison(*op) {
            continue;
          }
          let left_range = range_of(&with_map.source_map, *left);
          let right_range = range_of(&with_map.source_map, *right);
          let Some((op_range, original, replacement)) = operator_range(
            &disk.text,
            &operator_tokens,
            left_range.1,
            right_range.0,
            *op,
          ) else {
            continue;
          };
          if !clause_ranges.iter().any(|(kind, (start, end))| {
            *kind == clause && op_range.0 >= *start && op_range.0 < *end
          }) {
            continue;
          }
          mutants.push(Mutant {
            file_index,
            function_name: item.name.clone(),
            clause: Some(clause),
            range: op_range,
            description: format!("comparison {original} -> {replacement}"),
            original,
            replacement,
          });
          continue;
        }
        if in_excluded(range, &excluded) {
          continue;
        }
        match expr {
          togi_hir::Expr::NumberLiteral(literal) => {
            let Some(value) = plain_int(literal) else {
              continue;
            };
            let original = disk.text.get(range.0 .. range.1).unwrap_or(literal);
            let mut seen: Vec<i128> = vec![value];
            for candidate in [value.checked_add(1), value.checked_sub(1), Some(0)] {
              let Some(candidate) = candidate else {
                continue;
              };
              if seen.contains(&candidate) {
                continue;
              }
              seen.push(candidate);
              let replacement = candidate.to_string();
              mutants.push(Mutant {
                file_index,
                function_name: item.name.clone(),
                clause: None,
                range,
                original: original.to_owned(),
                description: format!("integer literal {original} -> {replacement}"),
                replacement,
              });
            }
          },
          togi_hir::Expr::Binary { op, left, right } => {
            let left_range = range_of(&with_map.source_map, *left);
            let right_range = range_of(&with_map.source_map, *right);
            let Some((op_range, original, replacement)) = operator_range(
              &disk.text,
              &operator_tokens,
              left_range.1,
              right_range.0,
              *op,
            ) else {
              continue;
            };
            if in_excluded(op_range, &excluded) {
              continue;
            }
            let kind = if is_comparison(*op) {
              "comparison"
            } else {
              "operator"
            };
            let description = format!("{kind} {original} -> {replacement}");
            mutants.push(Mutant {
              file_index,
              function_name: item.name.clone(),
              clause: None,
              range: op_range,
              original,
              description,
              replacement,
            });
          },
          _ => {},
        }
      }
    }
  }
  mutants.sort_by(|a, b| {
    (a.file_index, a.range.0, a.range.1, &a.replacement).cmp(&(
      b.file_index,
      b.range.0,
      b.range.1,
      &b.replacement,
    ))
  });
  mutants
}

/// A copy of the package with `mutant`'s single text edit applied:
/// a fresh database and file texts, exactly as the snapshot probe
/// builds its transformed package.
fn mutated_package(
  files: &[DiskFile],
  mutant: &Mutant,
) -> Option<(togi_db::Database, Vec<DiskFile>, Vec<togi_db::SourceFile>)> {
  let mut texts: Vec<String> = files.iter().map(|file| file.text.clone()).collect();
  let text = texts.get_mut(mutant.file_index)?;
  if text.get(mutant.range.0 .. mutant.range.1) != Some(mutant.original.as_str()) {
    return None;
  }
  text.replace_range(mutant.range.0 .. mutant.range.1, &mutant.replacement);
  let db = togi_db::Database::default();
  let mut out_files = Vec::with_capacity(files.len());
  let mut file_ids = Vec::with_capacity(files.len());
  for (disk, text) in files.iter().zip(texts) {
    file_ids.push(togi_db::SourceFile::new(
      &db,
      disk.rel.clone(),
      text.clone(),
      disk.kind,
    ));
    out_files.push(DiskFile {
      rel: disk.rel.clone(),
      text,
      kind: disk.kind,
    });
  }
  Some((db, out_files, file_ids))
}

/// `sumu test --mutate`: run the baseline suite, then re-run it
/// against each mutant. A mutant is killed when the mutated suite
/// fails (non-zero exit or a failing summary) or does not finish
/// within [`MUTANT_RUN_TIMEOUT`] (reported distinctly as a timeout
/// kill), survives when it still passes, and is invalid when the
/// mutated package cannot compile/emit. Prints one line per
/// surviving mutant with its source location; exits 1 when any
/// mutant survives.
pub fn run_mutation_tests(
  db: &togi_db::Database,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  origin_dir: &Path,
  filter: Option<&str>,
  options: TestOptions,
) -> ExitCode {
  let run_timeout = options.timeout.unwrap_or(MUTANT_RUN_TIMEOUT);
  match run_suite_once(
    db,
    files,
    file_ids,
    origin_dir,
    filter,
    options.fuzz,
    true,
    run_timeout,
  ) {
    SuiteOutcome::Invalid => {
      eprintln!("error: mutation testing requires a compiling baseline (see diagnostics above)");
      ExitCode::FAILURE
    },
    SuiteOutcome::Ran {
      code,
      stdout,
      stderr,
      timed_out,
    } if timed_out || code != ExitCode::SUCCESS || suite_failed(&stdout) => {
      print!("{stdout}");
      let _ = std::io::stdout().lock().flush();
      eprint!("{stderr}");
      if timed_out {
        println!(
          "mutation testing aborted: the baseline test suite timed out \
           after {}s ({}s per-run timeout)",
          run_timeout.as_secs(),
          run_timeout.as_secs()
        );
      } else {
        println!("mutation testing aborted: the baseline test suite does not pass");
      }
      ExitCode::FAILURE
    },
    SuiteOutcome::Ran { .. } => run_mutants(db, files, file_ids, origin_dir, filter, options),
  }
}

/// One per-mutant verdict line (`surviving mutant: …` /
/// `timeout mutant: …`) with its source location.
fn mutant_verdict_line(verdict: &str, files: &[DiskFile], mutant: &Mutant) -> String {
  let disk = files.get(mutant.file_index);
  let rel = disk.map_or("?", |disk| disk.rel.as_str());
  let (line, column) = line_column(disk.map_or("", |disk| disk.text.as_str()), mutant.range.0);
  let clause = mutant
    .clause
    .map_or_else(String::new, |clause| format!(" ({clause} clause)"));
  format!(
    "{verdict} mutant: {rel}:{line}:{column}: {} in `{}`{clause} ({} -> {})",
    mutant.description, mutant.function_name, mutant.original, mutant.replacement
  )
}

/// The baseline passed: generate mutants (capped) and run each one.
fn run_mutants(
  db: &togi_db::Database,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  origin_dir: &Path,
  filter: Option<&str>,
  options: TestOptions,
) -> ExitCode {
  let run_timeout = options.timeout.unwrap_or(MUTANT_RUN_TIMEOUT);
  let mut mutants = collect_mutants(db, files, file_ids);
  let generated = mutants.len();
  if generated == 0 {
    println!(
      "mutation testing: no mutants generated from exported functions \
       (no surviving mutants, cap {MAX_MUTANTS})"
    );
    return ExitCode::SUCCESS;
  }
  if generated > MAX_MUTANTS {
    println!(
      "mutation testing: mutant cap {MAX_MUTANTS} reached: \
       running the first {MAX_MUTANTS} of {generated} generated mutants"
    );
    mutants.truncate(MAX_MUTANTS);
  }
  let run_count = mutants.len();
  let mut killed = 0usize;
  let mut timed_out_count = 0usize;
  let mut invalid = 0usize;
  let mut survivors: Vec<String> = Vec::new();
  let mut timeouts: Vec<String> = Vec::new();
  for mutant in &mutants {
    let Some((mut_db, mut_files, mut_ids)) = mutated_package(files, mutant) else {
      invalid += 1;
      continue;
    };
    match run_suite_once(
      &mut_db,
      &mut_files,
      &mut_ids,
      origin_dir,
      filter,
      options.fuzz,
      false,
      run_timeout,
    ) {
      SuiteOutcome::Invalid => invalid += 1,
      SuiteOutcome::Ran {
        timed_out: true, ..
      } => {
        killed += 1;
        timed_out_count += 1;
        timeouts.push(format!(
          "{} killed after {}s timeout",
          mutant_verdict_line("timeout", files, mutant),
          run_timeout.as_secs()
        ));
      },
      SuiteOutcome::Ran { code, stdout, .. }
        if code == ExitCode::SUCCESS && !suite_failed(&stdout) =>
      {
        survivors.push(mutant_verdict_line("surviving", files, mutant));
      },
      SuiteOutcome::Ran { .. } => killed += 1,
    }
  }
  for timeout in &timeouts {
    println!("{timeout}");
  }
  for survivor in &survivors {
    println!("{survivor}");
  }
  if survivors.is_empty() {
    println!(
      "mutation testing: no survivors (no surviving mutants): \
       {killed} killed ({timed_out_count} by timeout), {invalid} invalid, \
       {run_count} run (cap {MAX_MUTANTS}; {}s timeout per mutant run)",
      run_timeout.as_secs()
    );
    ExitCode::SUCCESS
  } else {
    println!(
      "mutation testing: {} surviving mutant(s): {} killed \
       ({timed_out_count} by timeout), {} invalid, \
       {} run (cap {MAX_MUTANTS}; {}s timeout per mutant run)",
      survivors.len(),
      killed,
      invalid,
      run_count,
      run_timeout.as_secs()
    );
    ExitCode::FAILURE
  }
}

#[cfg(test)]
mod tests {
  use togi_cli::workspace::DiskFile;
  use togi_syntax::FileKind;

  use super::{Mutant, collect_mutants, mutant_verdict_line};

  fn collect(source: &str) -> Vec<Mutant> {
    let db = togi_db::Database::default();
    let file = togi_db::SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
    let files = vec![DiskFile {
      rel: "m.tg".to_owned(),
      text: source.to_owned(),
      kind: FileKind::Tg,
    }];
    collect_mutants(&db, &files, &[file])
  }

  #[test]
  fn contract_clauses_generate_comparison_mutants() {
    let source = "#[requires(x > 0)]\n\
                  #[ensures(result > x)]\n\
                  export fn inc(x: Int) -> Int = x + 1\n";
    let mutants = collect(source);
    let clauses: Vec<&Mutant> = mutants.iter().filter(|m| m.clause.is_some()).collect();
    assert_eq!(clauses.len(), 2, "{mutants:?}");
    assert_eq!(clauses[0].clause, Some("requires"), "{mutants:?}");
    assert_eq!(clauses[0].original, ">", "{mutants:?}");
    assert_eq!(clauses[0].replacement, "<", "{mutants:?}");
    assert_eq!(clauses[1].clause, Some("ensures"), "{mutants:?}");
    // Wholesale exclusion is gone for clauses, but literal bumps and
    // arithmetic swaps are still body-only: the `1` bump mutants
    // carry no clause, and no clause mutant edits the literal `0`.
    assert!(
      mutants
        .iter()
        .any(|m| m.clause.is_none() && m.description.starts_with("integer literal")),
      "{mutants:?}"
    );
    assert!(
      clauses.iter().all(|m| m.original == ">"),
      "clause mutants flip comparisons only: {mutants:?}"
    );
    // The verdict line reports the clause location.
    let files = vec![DiskFile {
      rel: "m.tg".to_owned(),
      text: source.to_owned(),
      kind: FileKind::Tg,
    }];
    let line = mutant_verdict_line("surviving", &files, clauses[1]);
    assert!(
      line.contains("(ensures clause)") && line.contains("m.tg:2:18:"),
      "verdict must name the clause and its line:col (`>` at 2:18): {line}"
    );
    let line = mutant_verdict_line("surviving", &files, clauses[0]);
    assert!(
      line.contains("(requires clause)") && line.contains("m.tg:1:14:"),
      "verdict must name the clause and its line:col (`>` at 1:14): {line}"
    );
  }

  #[test]
  fn identical_literals_on_one_line_have_distinguishable_verdicts() {
    // G8: `x + 2 * 2` — the two `2` literals share a line, so a
    // line-only location makes their survivors indistinguishable.
    // Columns are 1-based character offsets of each literal's first
    // byte: first `2` at byte 33 (column 34), second at byte 37
    // (column 38) in `export fn f(x: Int) -> Int = x + 2 * 2`.
    let source = "export fn f(x: Int) -> Int = x + 2 * 2\n";
    let mutants = collect(source);
    let files = vec![DiskFile {
      rel: "m.tg".to_owned(),
      text: source.to_owned(),
      kind: FileKind::Tg,
    }];
    let bumps: Vec<&Mutant> = mutants
      .iter()
      .filter(|m| m.description == "integer literal 2 -> 0")
      .collect();
    assert_eq!(bumps.len(), 2, "{mutants:?}");
    assert_eq!(bumps[0].range.0, 33, "{mutants:?}");
    assert_eq!(bumps[1].range.0, 37, "{mutants:?}");
    let lines: Vec<String> = bumps
      .iter()
      .map(|m| mutant_verdict_line("surviving", &files, m))
      .collect();
    assert!(
      lines[0].contains("m.tg:1:34:"),
      "first `2` survivor must carry column 34: {}",
      lines[0]
    );
    assert!(
      lines[1].contains("m.tg:1:38:"),
      "second `2` survivor must carry column 38: {}",
      lines[1]
    );
    assert_ne!(lines[0], lines[1]);
  }

  #[test]
  fn clause_arithmetic_and_literals_are_not_mutated() {
    // `x + 1 > 0`: only the comparison flips as a clause mutant;
    // the `+` swap and the `1`/`0` bumps stay body-only (none here,
    // the body is a plain name).
    let source = "#[requires(x + 1 > 0)]\nexport fn f(x: Int) -> Bool = x > 0\n";
    let mutants = collect(source);
    let clauses: Vec<&Mutant> = mutants.iter().filter(|m| m.clause.is_some()).collect();
    assert_eq!(clauses.len(), 1, "{mutants:?}");
    assert_eq!(clauses[0].original, ">", "{mutants:?}");
    // Two comparisons joined by `&&` in one clause flip separately.
    let source = "#[requires(x > 0 && x < 10)]\nexport fn g(x: Int) -> Int = x\n";
    let mutants = collect(source);
    let clauses: Vec<&Mutant> = mutants.iter().filter(|m| m.clause.is_some()).collect();
    assert_eq!(clauses.len(), 2, "{mutants:?}");
    assert!(
      clauses.iter().all(|m| m.clause == Some("requires")),
      "{mutants:?}"
    );
  }
}
