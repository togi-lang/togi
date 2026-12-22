//! The `sumu lint` subcommand.

use std::{
  collections::BTreeMap,
  fs,
  path::{Path, PathBuf},
  process::ExitCode,
};

use crate::fmt::{collect_target_files, file_kind_for};

pub struct LintFinding {
  file: String,
  code: String,
  severity: sumu_lint::Severity,
  message: String,
  start: u32,
  end: u32,
  hint: Option<String>,
  related: Vec<togi_db::RelatedLocation>,
}

fn finding(file: &str, diagnostic: &togi_db::Diagnostic) -> LintFinding {
  let (start, end) = diagnostic.range().map_or((0, 0), |range| {
    (u32::from(range.start()), u32::from(range.end()))
  });
  LintFinding {
    file: file.to_owned(),
    code: diagnostic.code().to_owned(),
    severity: if diagnostic.is_warning() {
      sumu_lint::Severity::Warning
    } else {
      sumu_lint::Severity::Error
    },
    message: diagnostic.message().to_owned(),
    start,
    end,
    hint: diagnostic
      .hint()
      .map(ToOwned::to_owned)
      .or_else(|| diagnostic.fixes().first().map(|fix| fix.message.clone())),
    related: diagnostic.related().to_vec(),
  }
}

/// Lint `.tg`/`.tgx` sources.
#[derive(clap::Args)]
pub struct LintArgs {
  /// Print findings as a JSON array
  #[arg(long)]
  pub json: bool,
  /// Fail on warnings too
  #[arg(long)]
  pub deny_warnings: bool,
  /// Files or directories to lint
  #[arg(value_name = "FILE_OR_DIR")]
  pub paths: Vec<PathBuf>,
}

fn load_files(
  db: &togi_db::Database,
  files: &[PathBuf],
) -> (PathBuf, Vec<String>, Vec<togi_db::SourceFile>, Vec<bool>) {
  let common = package_root_for(&common_parent(files));
  let mut sources: Vec<String> = Vec::new();
  let mut file_ids: Vec<togi_db::SourceFile> = Vec::new();
  let mut read_ok: Vec<bool> = Vec::new();
  for file in files {
    let (source, ok) = match fs::read_to_string(file) {
      Ok(source) => (source, true),
      Err(error) => {
        togi_cli::report::print_error(format!("cannot read {}", file.display()), error);
        (String::new(), false)
      },
    };
    read_ok.push(ok);
    sources.push(source.clone());
    let rel = relative_path(&common, file);
    let kind = file_kind_for(file).unwrap_or(sumu_fmt::FileKind::Tg);
    file_ids.push(togi_db::SourceFile::new(db, rel, source, kind));
  }
  (common, sources, file_ids, read_ok)
}

fn collect_findings(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[PathBuf],
  file_ids: &[togi_db::SourceFile],
  read_ok: &[bool],
) -> Vec<LintFinding> {
  // Batch the lint pass so the contract rule's verification receipt
  // is computed once for the whole invocation, not per file. Configs
  // stay per-file (architecture rules resolve by path).
  let indexed_pairs: Vec<(usize, togi_db::SourceFile, sumu_lint::LintConfig)> = files
    .iter()
    .enumerate()
    .filter(|(index, _)| read_ok[*index])
    .map(|(index, file)| {
      (index, file_ids[index], sumu_lint::LintConfig {
        architecture_rules: sumu_lint::architecture_rules_for_path(file),
        grit_rules: Vec::new(),
      })
    })
    .collect();
  let pairs: Vec<(togi_db::SourceFile, sumu_lint::LintConfig)> = indexed_pairs
    .iter()
    .map(|&(_, file_id, ref config)| (file_id, config.clone()))
    .collect();
  let mut lint_by_index: Vec<Option<Vec<sumu_lint::LintDiagnostic>>> = vec![None; files.len()];
  for ((_, diagnostics), &(index, _, _)) in sumu_lint::lint_files_with_configs(db, package, &pairs)
    .into_iter()
    .zip(&indexed_pairs)
  {
    lint_by_index[index] = Some(diagnostics);
  }
  let mut findings: Vec<LintFinding> = Vec::new();
  for (index, file) in files.iter().enumerate() {
    if !read_ok[index] {
      continue;
    }
    let file_id = file_ids[index];
    let display = file.display().to_string();
    for diagnostic in togi_db::parse(db, file_id).diagnostics() {
      findings.push(finding(&display, diagnostic));
    }
    if let Some(diagnostics) = lint_by_index[index].take() {
      for diagnostic in diagnostics {
        findings.push(finding(&display, &diagnostic.into_diagnostic()));
      }
    }
  }
  findings
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "clap dispatch consumes the parsed args"
)]
pub fn lint(args: LintArgs) -> ExitCode {
  let LintArgs {
    json,
    deny_warnings,
    paths,
  } = args;
  if paths.is_empty() {
    eprintln!("error: no files given");
    return ExitCode::from(2);
  }
  let (files, mut io_error) = match collect_target_files(&paths) {
    Ok(collected) => collected,
    Err(code) => return code,
  };
  if files.is_empty() {
    eprintln!("error: no .tg or .tgx files found");
    return ExitCode::from(2);
  }

  let db = togi_db::Database::default();
  let (common, sources, file_ids, read_ok) = load_files(&db, &files);
  if read_ok.contains(&false) {
    io_error = true;
  }
  // The package also carries the sibling modules under the package
  // root as read-only context: cross-file rules (the `@deprecated`
  // registry behind `sumu/tsdoc-deprecated`, the workspace rules)
  // resolve import bindings against them even when only one file
  // was named. Only the target files are linted/reported below.
  let mut package_files = file_ids.clone();
  {
    let known: std::collections::BTreeSet<String> = package_files
      .iter()
      .map(|file| file.path(&db).to_owned())
      .collect();
    for path in package_context_files(&common) {
      let rel = relative_path(&common, &path);
      if known.contains(&rel) {
        continue;
      }
      if let Ok(source) = fs::read_to_string(&path) {
        let kind = file_kind_for(&path).unwrap_or(sumu_fmt::FileKind::Tg);
        package_files.push(togi_db::SourceFile::new(&db, rel, source, kind));
      }
    }
  }
  let package = togi_db::Package::new(&db, common.to_string_lossy().into_owned(), package_files);
  let findings = collect_findings(&db, package, &files, &file_ids, &read_ok);
  if json {
    println!(
      "{}",
      render_json(&db, package, &findings, &files, &file_ids, &sources)
    );
  } else {
    for finding in &findings {
      let source = sources
        .iter()
        .zip(&files)
        .find(|(_, path)| path.display().to_string() == finding.file)
        .map_or("", |(text, _)| text.as_str());
      let (line, column) = line_column(source, finding.start);
      // Text output only (JSON above keeps raw text): a crafted file
      // name or message must not inject terminal sequences.
      let esc = togi_syntax::escape_terminal_controls;
      println!(
        "{}:{line}:{column}: {} {}: {}",
        esc(&finding.file),
        finding.severity,
        esc(&finding.code),
        esc(&finding.message)
      );
      if let Some(hint) = &finding.hint {
        println!("  hint: {}", esc(hint));
      }
    }
  }
  let has_error = findings
    .iter()
    .any(|finding| finding.severity == sumu_lint::Severity::Error);
  let has_warning = findings
    .iter()
    .any(|finding| finding.severity == sumu_lint::Severity::Warning);
  if io_error {
    ExitCode::from(2)
  } else if has_error || (deny_warnings && has_warning) {
    ExitCode::FAILURE
  } else {
    ExitCode::SUCCESS
  }
}

/// Every `.tg`/`.tgx` file under `root`, recursively, skipping
/// hidden entries and `node_modules` (sibling context for the
/// package-level lint registries).
fn package_context_files(root: &Path) -> Vec<PathBuf> {
  let mut found = Vec::new();
  let mut stack = vec![root.to_path_buf()];
  while let Some(current) = stack.pop() {
    let Ok(entries) = fs::read_dir(&current) else {
      continue;
    };
    for entry in entries.flatten() {
      let path = entry.path();
      let name = entry.file_name();
      let name = name.to_string_lossy();
      if name.starts_with('.') {
        continue;
      }
      if path.is_dir() {
        if name != "node_modules" {
          stack.push(path);
        }
      } else if file_kind_for(&path).is_some() {
        found.push(path);
      }
    }
  }
  found
}

fn common_parent(files: &[PathBuf]) -> PathBuf {
  let mut common: Vec<std::path::Component<'_>> = files
    .first()
    .and_then(|file| file.parent())
    .map_or_else(Vec::new, |parent| parent.components().collect());
  for file in &files[1 ..] {
    let parent: Vec<std::path::Component<'_>> = file
      .parent()
      .map_or_else(Vec::new, |parent| parent.components().collect());
    let keep = common
      .iter()
      .zip(&parent)
      .take_while(|(a, b)| a == b)
      .count();
    common.truncate(keep);
  }
  common.iter().collect()
}

/// The nearest ancestor containing a `package.json`, so package-relative
/// paths (`src/domain/main.tg`) keep the shape architecture globs expect;
/// falls back to the files' common parent.
fn package_root_for(common: &Path) -> PathBuf {
  let start = if common.as_os_str().is_empty() {
    Path::new(".")
  } else {
    common
  };
  for dir in start.ancestors() {
    if dir.join("package.json").is_file() {
      return dir.to_path_buf();
    }
  }
  common.to_path_buf()
}

fn relative_path(common: &Path, file: &Path) -> String {
  let relative = file.strip_prefix(common).unwrap_or(file);
  relative
    .components()
    .filter_map(|component| match component {
      std::path::Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
      _ => None,
    })
    .collect::<Vec<_>>()
    .join("/")
}

fn line_column(source: &str, offset: u32) -> (usize, usize) {
  let end = source.floor_char_boundary(offset as usize);
  let prefix = &source[.. end];
  let line = prefix.matches('\n').count() + 1;
  let column = prefix
    .rsplit('\n')
    .next()
    .map_or(1, |last| last.chars().count() + 1);
  (line, column)
}

#[derive(serde::Serialize)]
struct FindingOut {
  file: String,
  code: String,
  severity: &'static str,
  message: String,
  line: usize,
  column: usize,
  range: togi_cli::json::JsonRange,
  hint: Option<String>,
  related: Vec<togi_cli::json::JsonRelated>,
}

fn render_json(
  db: &togi_db::Database,
  package: togi_db::Package,
  findings: &[LintFinding],
  files: &[PathBuf],
  file_ids: &[togi_db::SourceFile],
  sources: &[String],
) -> String {
  // Related locations name files by package-relative path, but findings
  // name the linted files by display path.
  let package_files = package.files(db);
  let texts: BTreeMap<&str, &str> = package_files
    .iter()
    .map(|file| (file.path(db), file.text(db)))
    .collect();
  let displays: BTreeMap<&str, String> = file_ids
    .iter()
    .zip(files)
    .map(|(file, path)| (file.path(db), path.display().to_string()))
    .collect();
  let out: Vec<FindingOut> = findings
    .iter()
    .map(|finding| {
      let (source, own) = files
        .iter()
        .zip(sources)
        .zip(file_ids)
        .find(|((path, _), _)| path.display().to_string() == finding.file)
        .map_or(("", finding.file.as_str()), |((_, text), file)| {
          (text.as_str(), file.path(db))
        });
      let (line, column) = line_column(source, finding.start);
      FindingOut {
        file: finding.file.clone(),
        code: finding.code.clone(),
        severity: finding.severity.as_str(),
        message: finding.message.clone(),
        line,
        column,
        range: togi_cli::json::JsonRange {
          start: finding.start,
          end: finding.end,
        },
        hint: finding.hint.clone(),
        related: finding
          .related
          .iter()
          .map(|location| {
            let mut related =
              togi_cli::json::JsonRelated::from_location(own, source, &texts, location);
            if related.file == own {
              related.file.clone_from(&finding.file);
            } else if let Some(display) = displays.get(related.file.as_str()) {
              related.file.clone_from(display);
            }
            related
          })
          .collect(),
      }
    })
    .collect();
  serde_json::to_string(&out).unwrap_or_else(|_| "[]".to_owned())
}

#[cfg(test)]
mod tests {
  use std::path::PathBuf;

  use super::{finding, line_column, render_json};

  #[test]
  fn line_column_clamps_to_a_character_boundary_and_to_the_end() {
    let source = "é console\n";
    assert_eq!(line_column(source, 1), (1, 1));
    assert_eq!(line_column(source, 100), (2, 1));
  }

  #[test]
  fn json_related_locations_resolve_against_the_package_files() {
    let db = togi_db::Database::default();
    let source_file = |path: &str, text: &str| {
      togi_db::SourceFile::new(
        &db,
        path.to_owned(),
        text.to_owned(),
        sumu_fmt::FileKind::Tg,
      )
    };
    let sources = vec!["fn main() {}\n".to_owned(), "\nfn other() {}\n".to_owned()];
    let files = vec![
      PathBuf::from("/pkg/src/main.tg"),
      PathBuf::from("/pkg/src/other.tg"),
    ];
    let file_ids = vec![
      source_file("src/main.tg", &sources[0]),
      source_file("src/other.tg", &sources[1]),
    ];
    let mut package_files = file_ids.clone();
    package_files.push(source_file("src/context.tg", "\n\nfn context() {}\n"));
    let package = togi_db::Package::new(&db, "/pkg".to_owned(), package_files);
    let range = |start: u32, end: u32| togi_syntax::TextRange::new(start.into(), end.into());
    let mut diagnostic = togi_db::Diagnostic::new("togi/unsupported", "boom", range(3, 7))
      .with_related("no file", range(3, 7));
    for (path, at) in [
      ("src/main.tg", 3),
      ("src/other.tg", 4),
      ("src/context.tg", 5),
      ("src/absent.tg", 3),
    ] {
      diagnostic = diagnostic.with_related_location(togi_db::RelatedLocation::with_file(
        path,
        path,
        range(at, at + 1),
      ));
    }
    let json = render_json(
      &db,
      package,
      &[finding("/pkg/src/main.tg", &diagnostic)],
      &files,
      &file_ids,
      &sources,
    );
    let out: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    let related: Vec<_> = out[0]["related"]
      .as_array()
      .expect("related array")
      .iter()
      .map(|entry| {
        (
          entry["file"].as_str().unwrap_or_default(),
          entry["line"].as_u64(),
          entry["column"].as_u64(),
        )
      })
      .collect();
    assert_eq!(related, [
      ("/pkg/src/main.tg", Some(1), Some(4)),
      ("/pkg/src/main.tg", Some(1), Some(4)),
      ("/pkg/src/other.tg", Some(2), Some(4)),
      ("src/context.tg", Some(3), Some(4)),
      ("src/absent.tg", None, None),
    ]);
  }
}
