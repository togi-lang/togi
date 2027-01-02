//! The `sumu fmt` subcommand.

use std::{
  collections::BTreeSet,
  fs,
  io::{Read as _, Write as _},
  path::{Path, PathBuf},
  process::ExitCode,
};

/// Format `.tg`/`.tgx` sources in place (or stdin with `--stdin`).
#[derive(clap::Args)]
pub struct FmtArgs {
  /// Exit 1 when any file differs from its formatted form
  #[arg(long)]
  pub check: bool,
  /// Read from stdin and write the formatted result to stdout
  #[arg(long)]
  pub stdin: bool,
  /// Source extension for `--stdin` input (`tg` or `tgx`, default `tg`)
  #[arg(long)]
  pub ext: Option<String>,
  /// Files or directories to format
  #[arg(value_name = "FILE_OR_DIR")]
  pub paths: Vec<PathBuf>,
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "clap dispatch consumes the parsed args"
)]
pub fn fmt(args: FmtArgs) -> ExitCode {
  let FmtArgs {
    check,
    stdin,
    ext,
    paths,
  } = args;
  let kind = match ext.as_deref() {
    None | Some("tg") => sumu_fmt::FileKind::Tg,
    Some("tgx") => sumu_fmt::FileKind::Tgx,
    Some(other) => {
      eprintln!(
        "error: unknown extension '{}' (expected tg or tgx)",
        togi_syntax::escape_terminal_controls(other)
      );
      return ExitCode::from(2);
    },
  };
  if stdin {
    return run_fmt_stdin(kind, check, !paths.is_empty());
  }
  if ext.is_some() {
    eprintln!("error: --ext is only valid with --stdin");
    return ExitCode::from(2);
  }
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

  let mut failed = false;
  let mut differs = false;
  for file in &files {
    match format_file(file, check) {
      FileOutcome::Clean => {},
      FileOutcome::Failed => failed = true,
      FileOutcome::Differs => differs = true,
      FileOutcome::IoError => io_error = true,
    }
  }

  if io_error {
    ExitCode::from(2)
  } else if failed || differs {
    ExitCode::FAILURE
  } else {
    ExitCode::SUCCESS
  }
}

fn run_fmt_stdin(kind: sumu_fmt::FileKind, check: bool, has_paths: bool) -> ExitCode {
  if has_paths {
    eprintln!("error: --stdin cannot be combined with file arguments");
    return ExitCode::from(2);
  }
  let mut source = String::new();
  if let Err(error) = std::io::stdin().read_to_string(&mut source) {
    togi_cli::report::print_error("cannot read stdin".to_owned(), error);
    return ExitCode::from(2);
  }
  let (code, output) = fmt_stdin_source(&source, kind, check);
  if let Some(output) = output {
    print!("{output}");
    let _ = std::io::stdout().flush();
  }
  code
}

pub fn collect_target_files(paths: &[PathBuf]) -> Result<(Vec<PathBuf>, bool), ExitCode> {
  let mut files: Vec<PathBuf> = Vec::new();
  let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
  let mut io_error = false;
  for path in paths {
    if path.is_dir() {
      match collect_dir(path) {
        Ok(found) =>
          for file in found {
            if seen.insert(dedupe_key(&file)) {
              files.push(file);
            }
          },
        Err(error) => {
          togi_cli::report::print_error(format!("cannot read {}", path.display()), error);
          io_error = true;
        },
      }
    } else if path.is_file() {
      if file_kind_for(path).is_none() {
        eprintln!(
          "error: {} is not a .tg or .tgx file",
          togi_syntax::escape_terminal_controls(&path.display().to_string())
        );
        return Err(ExitCode::from(2));
      }
      if seen.insert(dedupe_key(path)) {
        files.push(path.clone());
      }
    } else {
      eprintln!(
        "error: {} does not exist",
        togi_syntax::escape_terminal_controls(&path.display().to_string())
      );
      io_error = true;
    }
  }
  Ok((files, io_error))
}

enum FileOutcome {
  Clean,
  Failed,
  Differs,
  IoError,
}

fn format_file(file: &Path, check: bool) -> FileOutcome {
  let source = match fs::read_to_string(file) {
    Ok(source) => source,
    Err(error) => {
      togi_cli::report::print_error(format!("cannot read {}", file.display()), error);
      return FileOutcome::IoError;
    },
  };
  // Text output only: escape file names and formatter messages so a
  // crafted path or source cannot inject terminal sequences.
  let esc = togi_syntax::escape_terminal_controls;
  let display = esc(&file.display().to_string());
  let Some(kind) = file_kind_for(file) else {
    eprintln!("error: {display} is not a .tg or .tgx file");
    return FileOutcome::IoError;
  };
  let formatted = match sumu_fmt::format_source(&source, kind) {
    Ok(formatted) => formatted,
    Err(error) => {
      for message in &error.messages {
        let escaped = esc(message);
        if escaped.chars().next().is_some_and(|c| c.is_ascii_digit()) {
          eprintln!("{display}:{escaped}");
        } else {
          eprintln!("{display}: {escaped}");
        }
      }
      return FileOutcome::Failed;
    },
  };
  if formatted == source {
    FileOutcome::Clean
  } else if check {
    eprintln!("error: {display} is not formatted");
    FileOutcome::Differs
  } else if let Err(error) = crate::atomic::replace_file(file, &formatted) {
    togi_cli::report::print_error(format!("cannot write {}", file.display()), error);
    FileOutcome::IoError
  } else {
    FileOutcome::Clean
  }
}

/// Pure core of `sumu fmt --stdin`: formats `source`, returning the
/// exit code and, outside `--check`, the formatted output to print.
pub fn fmt_stdin_source(
  source: &str,
  kind: sumu_fmt::FileKind,
  check: bool,
) -> (ExitCode, Option<String>) {
  match sumu_fmt::format_source(source, kind) {
    Ok(formatted) =>
      if check {
        (
          if formatted == source {
            ExitCode::SUCCESS
          } else {
            ExitCode::FAILURE
          },
          None,
        )
      } else {
        (ExitCode::SUCCESS, Some(formatted))
      },
    Err(error) => {
      for message in &error.messages {
        // Located messages start with `<line>:<col>:` (see
        // `sumu_fmt`); then the prefix joins canonically as
        // `stdin:<line>:<col>: <message>`.
        let escaped = togi_syntax::escape_terminal_controls(message);
        if escaped.chars().next().is_some_and(|c| c.is_ascii_digit()) {
          eprintln!("stdin:{escaped}");
        } else {
          eprintln!("stdin: {escaped}");
        }
      }
      (ExitCode::FAILURE, None)
    },
  }
}

/// Collects `.tg`/`.tgx` files from file/dir arguments (deduplicated,
/// in argument order), reporting problems on stderr. `Err(())` means
/// an I/O error was already reported (exit 2).
pub fn collect_files(paths: &[PathBuf]) -> Result<Vec<PathBuf>, ()> {
  let mut files: Vec<PathBuf> = Vec::new();
  let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
  let mut io_error = false;
  for path in paths {
    if path.is_dir() {
      match collect_dir(path) {
        Ok(found) =>
          for file in found {
            if seen.insert(dedupe_key(&file)) {
              files.push(file);
            }
          },
        Err(error) => {
          togi_cli::report::print_error(format!("cannot read {}", path.display()), error);
          io_error = true;
        },
      }
    } else if path.is_file() {
      if file_kind_for(path).is_none() {
        eprintln!(
          "error: {} is not a .tg or .tgx file",
          togi_syntax::escape_terminal_controls(&path.display().to_string())
        );
        return Err(());
      }
      if seen.insert(dedupe_key(path)) {
        files.push(path.clone());
      }
    } else {
      eprintln!(
        "error: {} does not exist",
        togi_syntax::escape_terminal_controls(&path.display().to_string())
      );
      io_error = true;
    }
  }
  if io_error { Err(()) } else { Ok(files) }
}

pub fn file_kind_for(path: &Path) -> Option<sumu_fmt::FileKind> {
  path
    .extension()
    .and_then(|ext| ext.to_str())
    .and_then(sumu_fmt::FileKind::from_extension)
}

pub fn dedupe_key(path: &Path) -> PathBuf {
  fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Every `.tg`/`.tgx` file below `root`, sorted.
///
/// Dot-entries and `node_modules` are skipped, unless `root` itself is
/// one. So are symbolic links: `sumu fmt` and `sumu migrate` write what
/// is collected here, and a link can lead out of `root` or to a file
/// that is no source. A linked source inside `root` is still collected
/// under its own name, and a link named on the command line is followed.
pub fn collect_dir(root: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
  let mut found = Vec::new();
  for entry in walk_sources(root) {
    let entry = entry.map_err(|error| {
      error
        .into_io_error()
        .unwrap_or_else(|| std::io::Error::other("directory traversal failed without an I/O error"))
    })?;
    if entry.file_type().is_file() && file_kind_for(entry.path()).is_some() {
      found.push(entry.into_path());
    }
  }
  found.sort();
  Ok(found)
}

/// The sources below `root` that are only read, to resolve names the
/// target files import.
///
/// Walks like [`collect_dir`], but ignores unreadable entries and keeps
/// linked files.
pub fn package_context_files(root: &Path) -> Vec<PathBuf> {
  walk_sources(root)
    .flatten()
    .map(walkdir::DirEntry::into_path)
    .filter(|path| file_kind_for(path).is_some() && path.is_file())
    .collect()
}

/// Walks `root` without following links below it, so a link cycle ends.
fn walk_sources(root: &Path) -> impl Iterator<Item = walkdir::Result<walkdir::DirEntry>> {
  walkdir::WalkDir::new(root)
    .into_iter()
    .filter_entry(|entry| {
      entry.depth() == 0
        || !entry
          .file_name()
          .to_str()
          .is_some_and(|name| name.starts_with('.') || name == "node_modules")
    })
}
