//! The `sumu fmt` subcommand.

use std::{
  collections::BTreeSet,
  fs,
  io::{Read as _, Write as _},
  path::{Path, PathBuf},
  process::ExitCode,
};

struct FmtArgs {
  check: bool,
  stdin: bool,
  ext: Option<String>,
  paths: Vec<PathBuf>,
}

fn parse_fmt_args(args: &[String]) -> Result<FmtArgs, ExitCode> {
  let mut check = false;
  let mut stdin = false;
  let mut ext: Option<String> = None;
  let mut paths: Vec<PathBuf> = Vec::new();
  let mut iter = args.iter();
  while let Some(arg) = iter.next() {
    match arg.as_str() {
      "--check" => check = true,
      "--stdin" => stdin = true,
      "--ext" => {
        let Some(value) = iter.next() else {
          eprintln!("error: --ext needs a value (tg or tgx)");
          return Err(ExitCode::from(2));
        };
        ext = Some(value.clone());
      },
      "-h" | "--help" => {
        println!("usage: sumu fmt [--check] [--stdin [--ext tg|tgx]] <file-or-dir>...");
        return Err(ExitCode::SUCCESS);
      },
      other if other.starts_with("--ext=") => {
        ext = Some(other["--ext=".len() ..].to_owned());
      },
      other if other.starts_with('-') => {
        eprintln!(
          "error: unknown flag '{other}'\nusage: sumu fmt [--check] [--stdin [--ext tg|tgx]] \
         <file-or-dir>..."
        );
        return Err(ExitCode::from(2));
      },
      other => paths.push(PathBuf::from(other)),
    }
  }
  Ok(FmtArgs {
    check,
    stdin,
    ext,
    paths,
  })
}

pub fn fmt(args: &[String]) -> ExitCode {
  let FmtArgs {
    check,
    stdin,
    ext,
    paths,
  } = match parse_fmt_args(args) {
    Ok(args) => args,
    Err(code) => return code,
  };
  let kind = match ext.as_deref() {
    None | Some("tg") => sumu_fmt::FileKind::Tg,
    Some("tgx") => sumu_fmt::FileKind::Tgx,
    Some(other) => {
      eprintln!("error: unknown extension '{other}' (expected tg or tgx)");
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
    eprintln!(
      "error: no files given\nusage: sumu fmt [--check] [--stdin [--ext tg|tgx]] <file-or-dir>..."
    );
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
    eprintln!("error: cannot read stdin: {error}");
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
          eprintln!("error: cannot read {}: {error}", path.display());
          io_error = true;
        },
      }
    } else if path.is_file() {
      if file_kind_for(path).is_none() {
        eprintln!("error: {} is not a .tg or .tgx file", path.display());
        return Err(ExitCode::from(2));
      }
      if seen.insert(dedupe_key(path)) {
        files.push(path.clone());
      }
    } else {
      eprintln!("error: {} does not exist", path.display());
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
      eprintln!("error: cannot read {}: {error}", file.display());
      return FileOutcome::IoError;
    },
  };
  let Some(kind) = file_kind_for(file) else {
    eprintln!("error: {} is not a .tg or .tgx file", file.display());
    return FileOutcome::IoError;
  };
  let formatted = match sumu_fmt::format_source(&source, kind) {
    Ok(formatted) => formatted,
    Err(error) => {
      for message in &error.messages {
        eprintln!("{}: {message}", file.display());
      }
      return FileOutcome::Failed;
    },
  };
  if formatted == source {
    FileOutcome::Clean
  } else if check {
    eprintln!("error: {} is not formatted", file.display());
    FileOutcome::Differs
  } else if let Err(error) = crate::atomic::replace_file(file, &formatted) {
    eprintln!("error: cannot write {}: {error}", file.display());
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
        eprintln!("{message}");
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
          eprintln!("error: cannot read {}: {error}", path.display());
          io_error = true;
        },
      }
    } else if path.is_file() {
      if file_kind_for(path).is_none() {
        eprintln!("error: {} is not a .tg or .tgx file", path.display());
        return Err(());
      }
      if seen.insert(dedupe_key(path)) {
        files.push(path.clone());
      }
    } else {
      eprintln!("error: {} does not exist", path.display());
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

pub fn collect_dir(root: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
  let mut found = Vec::new();
  let mut stack = vec![root.to_path_buf()];
  while let Some(current) = stack.pop() {
    let mut entries: Vec<PathBuf> = fs::read_dir(&current)?
      .filter_map(Result::ok)
      .map(|entry| entry.path())
      .collect();
    entries.sort();
    for path in entries {
      let hidden = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'));
      if hidden {
        continue;
      }
      if path.is_dir() {
        stack.push(path);
      } else if file_kind_for(&path).is_some() {
        found.push(path);
      }
    }
  }
  found.sort();
  Ok(found)
}
