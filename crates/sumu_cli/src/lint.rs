//! The `sumu lint` subcommand.

use std::{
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
    println!("{}", render_json(&findings, &files, &sources));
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
  let end = (offset as usize).min(source.len());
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

fn render_json(findings: &[LintFinding], files: &[PathBuf], sources: &[String]) -> String {
  let out: Vec<FindingOut> = findings
    .iter()
    .map(|finding| {
      let source = files
        .iter()
        .zip(sources)
        .find(|(path, _)| path.display().to_string() == finding.file)
        .map_or("", |(_, text)| text.as_str());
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
            togi_cli::json::JsonRelated::from_location(
              &finding.file,
              source,
              &std::collections::BTreeMap::new(),
              location,
            )
          })
          .collect(),
      }
    })
    .collect();
  serde_json::to_string(&out).unwrap_or_else(|_| "[]".to_owned())
}
