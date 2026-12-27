use std::{
  fmt::Write as _,
  fs,
  io::Write as _,
  path::{Component, Path, PathBuf},
  process::ExitCode,
  sync::atomic::{AtomicU64, Ordering},
  time::{SystemTime, UNIX_EPOCH},
};

use togi_cli::workspace::{DiskFile, write_output};

use super::{
  TestOptions,
  doctest::{Doctest, render_doctest},
  node_exec::{has_summary, parse_summary, report_missing_summary, run_node_captured_timeout},
  runner::render_runner,
  safe_write::write_replacing_atomically,
};
use crate::run::{EmitRequest, emit_package_and_link, prepare_temp};

/// The per-site update sentinel substituted for a `file:` site's
/// expected while updating: encoding the site index lets the host
/// attribute a failure to that exact site (never to a same-named
/// site in another test or helper), unlike a shared sentinel.
fn snapshot_sentinel(index: usize) -> String {
  format!("__sumu_snapshot_{index}__")
}

/// The site index encoded by a per-site sentinel, if `expected` is
/// one (the shared sentinel and ordinary literals return `None`).
fn sentinel_site_index(expected: &str) -> Option<usize> {
  expected
    .strip_prefix("__sumu_snapshot_")?
    .strip_suffix("__")?
    .parse()
    .ok()
}

#[derive(serde::Deserialize)]
struct SnapshotActualPayload {
  name: String,
  expected: String,
  actual: String,
}

/// The private snapshot-results channel for one runner temp dir:
/// each failing `inspect` appends one JSON line
/// (`{"name":…,"expected":…,"actual":…}`) to this file.
pub(super) fn snapshot_channel_path(dir: &Path) -> PathBuf {
  // Snapshot results travel over a private file in the runner's
  // 0700 temp dir under an unpredictable name embedded only in the
  // generated runner (never argv/env), so program output cannot
  // forge them by printing (audit B1).
  static COUNTER: AtomicU64 = AtomicU64::new(0);
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |elapsed| elapsed.as_nanos());
  dir.join(format!(
    ".sumu-snapshots-{}-{nanos:X}-{:X}.jsonl",
    std::process::id(),
    COUNTER.fetch_add(1, Ordering::Relaxed)
  ))
}

/// Reads the snapshot payloads a runner appended to its private
/// channel file (one JSON object per line, in emission order).
/// A missing channel means no payloads; the file is never parsed
/// from stdout, so printed program output cannot forge entries.
fn read_snapshot_payloads(channel: Option<&Path>) -> Vec<SnapshotActualPayload> {
  let Some(channel) = channel else {
    return Vec::new();
  };
  let Ok(text) = fs::read_to_string(channel) else {
    return Vec::new();
  };
  parse_snapshot_payloads(&text)
}

fn parse_snapshot_payloads(text: &str) -> Vec<SnapshotActualPayload> {
  text
    .lines()
    .filter_map(|line| serde_json::from_str::<SnapshotActualPayload>(line).ok())
    .collect()
}

/// One `inspect` snapshot assertion in a test body: an inline
/// string-literal expectation, or a `file: 'name.snap'` golden.
#[derive(Clone, Debug)]
pub enum SnapshotKind {
  Inline {
    /// The literal exactly as written in the source.
    literal_text: String,
    /// Byte range of the literal in its file's source text.
    range: (usize, usize),
  },
  File {
    /// The snapshot file name as written.
    name: String,
    /// Byte range of the whole `file: 'name'` segment in the source.
    arg_range: (usize, usize),
  },
}

/// One pending inline rewrite: (payload index, file index, byte
/// range, literal as recorded, replacement literal).
type InlineEdit = (usize, usize, (usize, usize), String, String);

#[derive(Clone, Debug)]
pub struct SnapshotSite {
  pub file_index: usize,
  pub test_name: String,
  /// Expected text compared at runtime: the decoded literal for
  /// inline snapshots, or the existing `.snap` contents when present
  /// and quotable (falling back to the per-site update sentinel when
  /// missing, unreadable or unquotable) for `file:` snapshots.
  pub expected: String,
  pub kind: SnapshotKind,
}

fn byte_range(range: togi_syntax::TextRange) -> (usize, usize) {
  (usize::from(range.start()), usize::from(range.end()))
}

/// The byte range of the whole `file: <literal>` segment ending at
/// `value_range`: scans back over whitespace, the colon and the key
/// (verified to be `file`), so the rewrite replaces the segment
/// itself, never a guessed substring.
fn named_file_arg_range(source: &str, value_range: (usize, usize)) -> Option<(usize, usize)> {
  let bytes = source.as_bytes();
  let mut at = value_range.0;
  let skip_ws_back = |at: &mut usize| {
    while *at > 0 && matches!(bytes[*at - 1], b' ' | b'\t' | b'\n' | b'\r') {
      *at -= 1;
    }
  };
  skip_ws_back(&mut at);
  if at == 0 || bytes[at - 1] != b':' {
    return None;
  }
  at -= 1;
  skip_ws_back(&mut at);
  let key_end = at;
  while at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
    at -= 1;
  }
  if source.get(at .. key_end) != Some("file") {
    return None;
  }
  Some((at, value_range.1))
}

/// Every `inspect` snapshot assertion in every (filter-matching)
/// test function, plus every `file:` assertion in any other
/// function (helpers included: the compiler emits nothing for the
/// `file:` form, so without collecting those sites a helper's
/// golden would never be compared), located through the HIR source
/// map: the callee must resolve to the `inspect` built-in, and the
/// expected/file argument must be a string literal whose CST range
/// is recorded. Inline sites stay test-body-scoped (their update
/// rewriting has no caller context to attribute a helper failure
/// to); `file:` sites are collected from all functions and
/// transformed the same way wherever they appear.
#[allow(
  clippy::too_many_lines,
  reason = "one scan over every test body: resolution, classification and range recording belong together"
)]
pub fn collect_snapshot_sites(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  origin_dir: &Path,
  filter: Option<&str>,
) -> Vec<SnapshotSite> {
  let mut sites = Vec::new();
  for (file_index, file_id) in file_ids.iter().enumerate() {
    let Some(disk) = files.get(file_index) else {
      continue;
    };
    let tree = togi_hir::module_item_tree(db, *file_id);
    for item in &tree.items {
      let togi_hir::Item::Function(item) = item else {
        continue;
      };
      // A matching test contributes both kinds; any other function
      // (helpers included) contributes only `file:` sites. A
      // non-matching test body itself is skipped.
      let is_matching_test =
        item.is_test && filter.is_none_or(|pattern| item.name.contains(pattern));
      if item.is_test && !is_matching_test {
        continue;
      }
      let with_map = togi_hir::function_body_with_source_map(db, *file_id, item.id);
      let resolved = togi_hir::resolve_body(db, package, *file_id, item.id);
      for expr in &with_map.body.exprs {
        let togi_hir::Expr::Call { callee, args, .. } = expr else {
          continue;
        };
        let is_inspect = resolved.exprs.iter().any(|(id, kind)| {
          *id == *callee && matches!(kind, togi_hir::ResolvedExpr::InspectBuiltin)
        });
        if !is_inspect {
          continue;
        }
        let mut positional: Vec<togi_hir::ExprId> = Vec::new();
        let mut file_value: Option<togi_hir::ExprId> = None;
        for arg in args {
          match arg {
            togi_hir::CallArg::Positional(value) => positional.push(*value),
            togi_hir::CallArg::Named { key, value } if key == "file" => file_value = Some(*value),
            _ => {},
          }
        }
        if let Some(value_id) = file_value
          && positional.len() == 1
          && let togi_hir::Expr::StringLiteral(name) = with_map.body.expr(value_id)
        {
          let value_range = byte_range(with_map.source_map.expr_range(value_id));
          if let Some(arg_range) = named_file_arg_range(&disk.text, value_range) {
            let expected = effective_file_expected(
              origin_dir,
              files,
              file_index,
              name,
              snapshot_sentinel(sites.len()),
            );
            sites.push(SnapshotSite {
              file_index,
              test_name: item.name.clone(),
              expected,
              kind: SnapshotKind::File {
                name: name.clone(),
                arg_range,
              },
            });
          }
          continue;
        }
        if is_matching_test
          && positional.len() >= 2
          && let togi_hir::Expr::StringLiteral(expected) = with_map.body.expr(positional[1])
        {
          let range = byte_range(with_map.source_map.expr_range(positional[1]));
          if let Some(literal_text) = disk.text.get(range.0 .. range.1) {
            sites.push(SnapshotSite {
              file_index,
              test_name: item.name.clone(),
              expected: expected.clone(),
              kind: SnapshotKind::Inline {
                literal_text: literal_text.to_owned(),
                range,
              },
            });
          }
        }
      }
    }
  }
  sites
}

/// The snapshot file for a `file:` site: next to the source file
/// that holds the assertion. Absolute names and `..` escapes are
/// refused (the site then never updates).
fn snapshot_path_for(
  origin_dir: &Path,
  files: &[DiskFile],
  file_index: usize,
  name: &str,
) -> Option<PathBuf> {
  let name_path = Path::new(name);
  let escapes = name_path.is_absolute()
    || name_path.components().any(|component| {
      matches!(
        component,
        Component::ParentDir | Component::RootDir | Component::Prefix(_)
      )
    });
  if escapes {
    return None;
  }
  let disk = files.get(file_index)?;
  let source_path = origin_dir.join(&disk.rel);
  Some(source_path.parent()?.join(name_path))
}

fn snapshot_path(origin_dir: &Path, files: &[DiskFile], site: &SnapshotSite) -> Option<PathBuf> {
  let SnapshotKind::File { name, .. } = &site.kind else {
    return None;
  };
  snapshot_path_for(origin_dir, files, site.file_index, name)
}

/// The runtime expected text for a `file:` snapshot site: the
/// existing snapshot contents when present (every value is
/// quotable as a togi literal now, control characters included),
/// or the per-site sentinel when missing, unreadable, or escaping
/// `origin_dir`. Reusing existing contents during `--update` lets
/// already-matching `file:` snapshots pass so later snapshots in
/// the same test can be reached and updated.
fn effective_file_expected(
  origin_dir: &Path,
  files: &[DiskFile],
  file_index: usize,
  name: &str,
  sentinel: String,
) -> String {
  snapshot_path_for(origin_dir, files, file_index, name)
    .and_then(|path| read_snapshot(&path))
    .unwrap_or(sentinel)
}

/// A snapshot file's expected text: the file contents with exactly
/// one trailing `\n` removed (the terminator `--update` writes).
/// Only `\n` is stripped: a `\r` before it belongs to the value
/// (a value ending in `\r` is written as `…\r\n` and must read
/// back with its `\r` intact).
fn read_snapshot(path: &Path) -> Option<String> {
  let text = fs::read_to_string(path).ok()?;
  Some(text.strip_suffix('\n').unwrap_or(&text).to_owned())
}

/// Quotes a rendered value as a togi single-quoted string literal
/// (escapes resolved by the lexer, `{` escaped so no interpolation
/// opens). Every control character is spelled `\u{…}` (as the
/// lexer already spells U+2028/9), so no snapshot value — ANSI
/// escapes included — is unquotable and can never pass (audit B5).
fn quote_togi_string(value: &str) -> String {
  let mut out = String::from("'");
  for ch in value.chars() {
    match ch {
      '\\' => out.push_str("\\\\"),
      '\'' => out.push_str("\\'"),
      '{' => out.push_str("\\{"),
      '\n' => out.push_str("\\n"),
      '\r' => out.push_str("\\r"),
      '\t' => out.push_str("\\t"),
      '\0' => out.push_str("\\0"),
      // The lexer treats these as line breaks, so a raw one inside
      // the literal would leave the rewritten source unparseable;
      // the `\u{…}` escape spells the same character.
      '\u{2028}' => out.push_str("\\u{2028}"),
      '\u{2029}' => out.push_str("\\u{2029}"),
      c if c.is_control() => {
        let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
      },
      c => out.push(c),
    }
  }
  out.push('\'');
  out
}

/// A package copy whose `file:` snapshot assertions are rewritten
/// to plain inline `inspect(value, '<expected>')` calls: the
/// snapshot contents when present and quotable, or the per-site
/// update sentinel when missing. The compiler's `file:` form emits
/// nothing today, so this in-memory rewrite is what makes both plain
/// and `--update` runs compare against the golden and surface actual
/// values on mismatch: already-matching `file:` sites pass during
/// `--update`, so later sites in the same test stay reachable.
///
/// `probe` names one inline site whose expected is rewritten to
/// the given value instead (see `run_snapshot_probe`); while
/// probing, `file:` sites keep their snapshot contents so sites
/// before the probed one pass or fail exactly as in a plain run.
pub struct TransformedPackage {
  pub db: togi_db::Database,
  pub files: Vec<DiskFile>,
  pub file_ids: Vec<togi_db::SourceFile>,
}

pub fn build_transformed_package(
  files: &[DiskFile],
  sites: &[SnapshotSite],
  origin_dir: &Path,
  update: bool,
  probe: Option<(usize, &str)>,
) -> Option<TransformedPackage> {
  build_transformed_package_with(files, sites, origin_dir, update, probe, &[])
}

/// As [`build_transformed_package`], additionally appending one
/// generated `#[test]` function per `@example` doctest to its file,
/// so doctests compile and run in their module's context through the
/// ordinary pipeline. The transform is needed whenever snapshots or
/// doctests are present.
pub(super) fn build_transformed_package_with(
  files: &[DiskFile],
  sites: &[SnapshotSite],
  _origin_dir: &Path,
  _update: bool,
  probe: Option<(usize, &str)>,
  doctests: &[Doctest],
) -> Option<TransformedPackage> {
  if probe.is_none()
    && doctests.is_empty()
    && !sites
      .iter()
      .any(|site| matches!(site.kind, SnapshotKind::File { .. }))
  {
    return None;
  }
  let mut texts: Vec<String> = files.iter().map(|file| file.text.clone()).collect();
  for (file_index, text) in texts.iter_mut().enumerate() {
    let mut edits: Vec<((usize, usize), String)> = Vec::new();
    for (site_index, site) in sites
      .iter()
      .enumerate()
      .filter(|(_, site)| site.file_index == file_index)
    {
      let (range, expected) = match &site.kind {
        SnapshotKind::File { arg_range, .. } => {
          let expected = match probe {
            Some((probe_index, probe_expected)) if probe_index == site_index =>
              probe_expected.to_owned(),
            _ => site.expected.clone(),
          };
          (*arg_range, expected)
        },
        SnapshotKind::Inline { range, .. } => {
          let Some((probe_index, probe_expected)) = probe else {
            continue;
          };
          if probe_index != site_index {
            continue;
          }
          (*range, probe_expected.to_owned())
        },
      };
      let replacement = quote_togi_string(&expected);
      if text.get(range.0 .. range.1).is_some() {
        edits.push((range, replacement));
      }
    }
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.0));
    for ((start, end), replacement) in edits {
      text.replace_range(start .. end, &replacement);
    }
    for doctest in doctests
      .iter()
      .filter(|doctest| doctest.file_index == file_index)
    {
      if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
      }
      text.push_str(&render_doctest(doctest));
    }
  }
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
  Some(TransformedPackage {
    db,
    files: out_files,
    file_ids,
  })
}

/// Writes pending inline rewrites, grouped per file in descending
/// range order (so earlier offsets stay valid). A file whose
/// recorded range no longer holds the recorded literal is refused
/// wholesale rather than guessed at. Returns the updated runner
/// line indices and whether any write failed.
fn write_inline_edits(
  inline_edits: &[InlineEdit],
  files: &[DiskFile],
  origin_dir: &Path,
) -> (Vec<usize>, bool) {
  let mut write_failed = false;
  let mut updated_lines = Vec::new();
  let mut file_indices: Vec<usize> = inline_edits
    .iter()
    .map(|edit| edit.1)
    .collect::<std::collections::BTreeSet<_>>()
    .into_iter()
    .collect();
  file_indices.sort_unstable();
  for file_index in file_indices {
    let Some(disk) = files.get(file_index) else {
      continue;
    };
    // Re-read from disk (not the in-memory copy loaded before the
    // run): an edit saved while the suite ran must be reported,
    // never clobbered by writing the stale buffer back (audit B3).
    let path = origin_dir.join(&disk.rel);
    match fs::read_to_string(&path) {
      Ok(current) if current == disk.text => {},
      Ok(_) => {
        eprintln!(
          "error: cannot update snapshot in {}: source changed since it was read",
          disk.rel
        );
        write_failed = true;
        continue;
      },
      Err(error) => {
        write_failed = true;
        togi_cli::report::print_error(format!("cannot read {}", path.display()), error);
        continue;
      },
    }
    let mut text = disk.text.clone();
    let mut edits: Vec<&InlineEdit> = inline_edits
      .iter()
      .filter(|edit| edit.1 == file_index)
      .collect();
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.2.0));
    let mut file_ok = true;
    for edit in &edits {
      if text.get(edit.2.0 .. edit.2.1) != Some(edit.3.as_str()) {
        // The recorded range no longer holds the recorded literal:
        // refuse to guess at a rewrite of this file.
        eprintln!(
          "error: cannot update snapshot in {}: source changed since it was read",
          disk.rel
        );
        file_ok = false;
        break;
      }
    }
    if !file_ok {
      write_failed = true;
      continue;
    }
    for edit in &edits {
      text.replace_range(edit.2.0 .. edit.2.1, &edit.4);
    }
    match write_replacing_atomically(origin_dir, &path, &text, Some(&disk.text)) {
      Ok(()) => updated_lines.extend(edits.iter().map(|edit| edit.0)),
      Err(error) => {
        write_failed = true;
        togi_cli::report::print_error(format!("cannot write {}", path.display()), error);
      },
    }
  }
  (updated_lines, write_failed)
}

/// A disambiguation probe: re-run with one site's expected
/// rewritten to a probe value and report the outcome. The probe
/// takes the site index, the probe value (the original failure's
/// actual), and the original payload's name and expected, so the
/// verdict can reject a probe run in which the original failure
/// still reproduces. See `run_snapshot_probe`.
type SnapshotProbe<'a> = &'a dyn Fn(usize, &str, &str, &str) -> ProbeResult;

/// The outcome of one disambiguation probe run (see
/// `run_snapshot_probe`): whether the probed site failed against
/// the probe value (or the original failure still reproduced),
/// the probe run completed clean of both, or no verdict could be
/// reached.
enum ProbeResult {
  /// No payload in the probe run failed against the probe value,
  /// the original failure did not reproduce, and the runner
  /// completed: the probed site produced the original failure's
  /// actual (rewriting it to that actual made it pass, whatever
  /// else happened in the run).
  Passed,
  /// Some payload in the probe run failed expecting the probe
  /// value (the probed site executed against the probe value and
  /// its actual differs from it), or the original failure still
  /// reproduced (the probed site was never executed, or is not
  /// the failing site): the probed site is not the site that
  /// produced the original failure.
  FailedAtProbe,
  /// The probe could not run or could not be classified; no site
  /// may be rewritten on its basis.
  Inconclusive,
}

/// Re-runs the suite with one site's expected rewritten to
/// `probe_expected`, to tell a passing site from the failing one
/// when several sites share the expected string a failure
/// reported. Sites before the probed one keep their plain
/// expectations (and `file:` sites their contents), so in
/// straight-line test bodies the outcome is exact: a failure
/// expecting the probe value proves the site passed originally;
/// a completed probe run with no such failure proves the probe
/// made the failing site pass. The verdict keys on payloads
/// only, never on outcome lines: another test's failure (its
/// payload carries its own expected string) must not sway it.
///
/// A completed run is not by itself enough: when the probed site
/// sits behind the original failure (a helper call after the
/// failing assertion, say), the probe never executes, no payload
/// expects the probe value, yet the original failure reproduces
/// untouched. That reproduction (a payload with the original
/// payload's name and expected) also fails the probe.
#[allow(
  clippy::too_many_arguments,
  reason = "a probe run needs the same inputs as a normal run plus the probed site"
)]
fn run_snapshot_probe(
  files: &[DiskFile],
  sites: &[SnapshotSite],
  origin_dir: &Path,
  filter: Option<&str>,
  options: TestOptions,
  site_index: usize,
  probe_expected: &str,
  original_name: &str,
  original_expected: &str,
  doctests: &[Doctest],
) -> ProbeResult {
  let Some(transformed) = build_transformed_package_with(
    files,
    sites,
    origin_dir,
    false,
    Some((site_index, probe_expected)),
    doctests,
  ) else {
    return ProbeResult::Inconclusive;
  };
  // The runner watches the probed site's probe value plus every
  // original site's expected, so its outcome arrives on the
  // side channel rather than only in the human FAIL lines.
  // Appending (not replacing) is load-bearing: when the probed
  // site is the only collected site with the original expected
  // `E`, replacing it drops `E` from the watch list, so an
  // uncollected inspect expecting `E` (a helper inline or a
  // doctest) whose failure is the true one emits no payload,
  // the reproduction check goes blind, and the probe passes
  // empty-handed. Keeping `E` watched lets that payload still
  // arrive and fail the probe. `render_runner` consumes these
  // sites only for the watch list; the transformed package
  // already rewrites the probed literal via the probe parameter.
  let mut probe_sites: Vec<SnapshotSite> = sites.to_vec();
  if let Some(site) = sites.get(site_index) {
    let mut probe_site = site.clone();
    probe_expected.clone_into(&mut probe_site.expected);
    probe_sites.push(probe_site);
  }
  let package = togi_db::Package::new(
    &transformed.db,
    origin_dir.to_string_lossy().into_owned(),
    transformed.file_ids.clone(),
  );
  let Ok(temp) = prepare_temp(origin_dir) else {
    return ProbeResult::Inconclusive;
  };
  let entry_rel = transformed
    .files
    .first()
    .map_or("main.tg", |file| file.rel.as_str());
  if emit_package_and_link(EmitRequest {
    db: &transformed.db,
    package,
    files: &transformed.files,
    file_ids: &transformed.file_ids,
    entry_rel,
    temp: temp.path(),
    test_mode: true,
    base_dir: origin_dir,
  })
  .is_err()
  {
    return ProbeResult::Inconclusive;
  }
  let probe_options = TestOptions {
    update: true,
    fuzz: options.fuzz,
    mutate: false,
    seed: options.seed,
    json: false,
    timeout: options.timeout,
  };
  let channel = snapshot_channel_path(temp.path());
  let runner = render_runner(
    &transformed.db,
    package,
    &transformed.files,
    &transformed.file_ids,
    filter,
    probe_options,
    &probe_sites,
    Some(&channel),
  );
  let runner_path = temp.path().join("run-tests.mjs");
  if write_output(&runner_path, &runner).is_err() {
    return ProbeResult::Inconclusive;
  }
  let run = run_node_captured_timeout(&runner_path, Some(options.effective_timeout()));
  let stdout = run.stdout;
  let probe_payloads = read_snapshot_payloads(Some(&channel));
  // Payloads only: a site rewritten to the probe value that now
  // fails reports `expected == probe_expected`; the probed
  // failing site instead passes (its payload disappears), and
  // other tests' payloads carry their own expected strings. A
  // payload still reporting the original failure (`name` and
  // `expected` unchanged) proves the probed site never ran or
  // is not the failing site, even when no payload expects the
  // probe value.
  if probe_payloads.iter().any(|payload| {
    payload.expected == probe_expected
      || (payload.name == original_name && payload.expected == original_expected)
  }) {
    return ProbeResult::FailedAtProbe;
  }
  // No failure at the probe value: the probed site is the
  // originator when the runner ran to completion (its summary
  // line is present); a missing summary means the probe run
  // itself broke and proves nothing.
  if stdout.lines().any(|line| parse_summary(line).is_some()) {
    ProbeResult::Passed
  } else {
    ProbeResult::Inconclusive
  }
}

/// Applies `--update` to a captured runner output: each failing
/// `inspect` with a recorded snapshot site rewrites its inline
/// literal (verified against the recorded CST range and literal
/// text) or its snapshot file, using the actual value from the
/// runner's payloads on the private channel file — never from
/// stdout, and never by scraping the human `FAIL` line, whose
/// rendered actual may span lines or end in text resembling a
/// seed suffix. Returns the output to print (updated failures
/// read as `ok … (snapshot updated)`, summary counts adjusted),
/// how many snapshots were updated, and whether any write failed.
#[allow(
  clippy::too_many_lines,
  reason = "payload matching, snapshot writes and output rewriting belong together"
)]
fn apply_snapshot_updates(
  stdout: &str,
  payloads: &[SnapshotActualPayload],
  sites: &[SnapshotSite],
  files: &[DiskFile],
  origin_dir: &Path,
  probe: Option<SnapshotProbe<'_>>,
) -> (String, usize, bool) {
  let lines: Vec<String> = stdout.lines().map(ToOwned::to_owned).collect();
  let trailing_newline = stdout.ends_with('\n') || stdout.is_empty();
  let mut used: Vec<usize> = Vec::new();
  // (payload index, site index)
  let mut matched: Vec<(usize, usize)> = Vec::new();
  for (payload_index, payload) in payloads.iter().enumerate() {
    // A `file:` failure against a missing snap reports its per-site
    // sentinel, which names the exact site whatever test or helper
    // called it.
    if let Some(site_index) = sentinel_site_index(&payload.expected) {
      if !used.contains(&site_index)
        && sites
          .get(site_index)
          .is_some_and(|site| matches!(site.kind, SnapshotKind::File { .. }))
      {
        used.push(site_index);
        matched.push((payload_index, site_index));
      }
      continue;
    }
    // A failure against an existing snap reports its contents as
    // expected; an inline failure reports its literal. Candidates
    // are the unused sites with that expected in source order:
    // `file:` sites match by content alone (helper sites attribute
    // by content, since the payload name is the calling test, not
    // the helper function), inline sites only within their test.
    //
    // Every candidate is probed (in source order: a passing
    // candidate fails its probe, the failing one passes it),
    // including a lone inline site in the failing test itself:
    // content alone can be coincidence there too, e.g. an
    // uncollected helper inline failure whose expected happens
    // to equal a passing snapshot's contents in the same test,
    // and such a lone candidate must never steal the payload.
    // Unprobed acceptance is only the fallback for when no probe
    // is available at all, and then only a lone inline site in
    // the failing test itself.
    let candidates: Vec<usize> = sites
      .iter()
      .enumerate()
      .filter(|(site_index, site)| {
        !used.contains(site_index)
          && site.expected == payload.expected
          && (matches!(site.kind, SnapshotKind::File { .. }) || site.test_name == payload.name)
      })
      .map(|(site_index, _)| site_index)
      .collect();
    let same_test_inline = |site_index: usize| {
      sites.get(site_index).is_some_and(|site| {
        matches!(site.kind, SnapshotKind::Inline { .. }) && site.test_name == payload.name
      })
    };
    let site_index = if candidates.is_empty() {
      None
    } else if let Some(probe) = probe {
      let mut found = None;
      for candidate in &candidates {
        match probe(
          *candidate,
          &payload.actual,
          &payload.name,
          &payload.expected,
        ) {
          ProbeResult::FailedAtProbe => {},
          ProbeResult::Passed => {
            found = Some(*candidate);
            break;
          },
          ProbeResult::Inconclusive => break,
        }
      }
      found
    } else {
      // No probe available: accept unprobed only a lone inline
      // site in the failing test itself.
      match candidates.as_slice() {
        [only] if same_test_inline(*only) => Some(*only),
        _ => None,
      }
    };
    if let Some(site_index) = site_index {
      used.push(site_index);
      matched.push((payload_index, site_index));
    }
  }
  let mut write_failed = false;
  // Payload indices whose snapshot was rewritten.
  let mut updated_payloads: Vec<usize> = Vec::new();
  // File snapshots first, then inline literals grouped per file
  // (descending ranges so earlier offsets stay valid).
  let mut inline_edits: Vec<InlineEdit> = Vec::new();
  for (payload_index, site_index) in &matched {
    let site = &sites[*site_index];
    let actual = &payloads[*payload_index].actual;
    match &site.kind {
      SnapshotKind::File { name, .. } => {
        let Some(path) = snapshot_path(origin_dir, files, site) else {
          continue;
        };
        // Detect a snapshot changed on disk since it was read at
        // collection (audit B3): the effective expected now must
        // still be the recorded one before anything is rewritten.
        let now_expected = effective_file_expected(
          origin_dir,
          files,
          site.file_index,
          name,
          snapshot_sentinel(*site_index),
        );
        if now_expected != site.expected {
          eprintln!(
            "error: cannot update snapshot {}: snapshot changed since it was read",
            path.display()
          );
          write_failed = true;
          continue;
        }
        let write_result =
          write_replacing_atomically(origin_dir, &path, &format!("{actual}\n"), None);
        match write_result {
          Ok(()) => updated_payloads.push(*payload_index),
          Err(error) => {
            write_failed = true;
            togi_cli::report::print_error(
              format!("cannot write snapshot {}", path.display()),
              error,
            );
          },
        }
      },
      SnapshotKind::Inline {
        literal_text,
        range,
        ..
      } => inline_edits.push((
        *payload_index,
        site.file_index,
        *range,
        literal_text.clone(),
        quote_togi_string(actual),
      )),
    }
  }
  let (inline_updated, inline_failed) = write_inline_edits(&inline_edits, files, origin_dir);
  updated_payloads.extend(inline_updated);
  write_failed |= inline_failed;
  let updated = updated_payloads.len();
  // An updated failure's whole `FAIL` record (which may span lines
  // when either expected or actual does) collapses to one `ok`
  // line. Payloads arrive in emission order, which is the order
  // their `FAIL` records print, so scan forward from the previous
  // collapsed record for the matching `FAIL <name>:` or
  // `FAIL <name> (` header whose record (up to the next result
  // line) carries the expected marker.
  let is_result_line = |line: &str| {
    line.starts_with("ok ")
      || line.starts_with("FAIL ")
      || line.starts_with("skip ")
      || parse_summary(line).is_some()
  };
  let mut dropped: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
  let mut replacements: std::collections::BTreeMap<usize, String> =
    std::collections::BTreeMap::new();
  let mut ordered_updated = updated_payloads.clone();
  ordered_updated.sort_unstable();
  let mut cursor = 0usize;
  for payload_index in &ordered_updated {
    let payload = &payloads[*payload_index];
    let marker =
      format!("inspect failed: expected {}, got ", payload.expected).replace("\r\n", "\n");
    let fail_colon = format!("FAIL {}:", payload.name);
    let fail_paren = format!("FAIL {} (", payload.name);
    let mut at = cursor;
    while at < lines.len() {
      if lines[at].starts_with(&fail_colon) || lines[at].starts_with(&fail_paren) {
        let mut record_end = at + 1;
        while record_end < lines.len() && !is_result_line(&lines[record_end]) {
          record_end += 1;
        }
        if lines[at .. record_end].join("\n").contains(&marker) {
          replacements.insert(at, format!("ok {} (snapshot updated)", payload.name));
          dropped.extend(at .. record_end);
          cursor = record_end;
          break;
        }
        at = record_end;
        continue;
      }
      at += 1;
    }
  }
  let mut out_lines: Vec<String> = Vec::new();
  for (index, line) in lines.iter().enumerate() {
    if let Some(replacement) = replacements.get(&index) {
      out_lines.push(replacement.clone());
    } else if !dropped.contains(&index) {
      out_lines.push(line.clone());
    }
  }
  if updated > 0
    && let Some(summary_at) = out_lines
      .iter()
      .rposition(|line| parse_summary(line).is_some())
    && let Some((passed, failed)) = parse_summary(&out_lines[summary_at].clone())
  {
    out_lines[summary_at] = format!(
      "{} passed, {} failed",
      passed + updated,
      failed.saturating_sub(updated)
    );
  }
  let mut out = out_lines.join("\n");
  if trailing_newline && !out.is_empty() {
    out.push('\n');
  }
  (out, updated, write_failed)
}

/// `--update` runs: capture the runner output, apply snapshot
/// updates from it, and require the completion summary — a run
/// that exited prematurely never counts as an update success.
#[allow(
  clippy::too_many_arguments,
  reason = "an update run needs the runner, package, sites, options and channel together"
)]
pub(super) fn run_snapshot_update(
  runner_path: &Path,
  files: &[DiskFile],
  sites: &[SnapshotSite],
  origin_dir: &Path,
  filter: Option<&str>,
  options: TestOptions,
  doctests: &[Doctest],
  snapshot_channel: Option<&Path>,
) -> ExitCode {
  let run = run_node_captured_timeout(runner_path, Some(options.effective_timeout()));
  let (code, stdout, stderr) = (run.code, run.stdout, run.stderr);
  let payloads = read_snapshot_payloads(snapshot_channel);
  if !stderr.is_empty() {
    let _ = std::io::stderr().lock().write_all(stderr.as_bytes());
  }
  let probe =
    |site_index: usize, probe_expected: &str, original_name: &str, original_expected: &str| {
      run_snapshot_probe(
        files,
        sites,
        origin_dir,
        filter,
        options,
        site_index,
        probe_expected,
        original_name,
        original_expected,
        doctests,
      )
    };
  let (out, updated, write_failed) =
    apply_snapshot_updates(&stdout, &payloads, sites, files, origin_dir, Some(&probe));
  let _ = std::io::stdout().lock().write_all(out.as_bytes());
  if write_failed {
    return ExitCode::from(2);
  }
  if !has_summary(&out) {
    return report_missing_summary(&stderr, false);
  }
  if updated > 0 {
    let failed = out
      .lines()
      .rev()
      .find_map(parse_summary)
      .map_or(1, |(_, failed)| failed);
    return if failed == 0 {
      ExitCode::SUCCESS
    } else {
      ExitCode::FAILURE
    };
  }
  code
}
