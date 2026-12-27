use std::{
  fs,
  path::{Path, PathBuf},
  process::ExitCode,
};

use togi_syntax::FileKind;
use walkdir::WalkDir;

pub use crate::paths::{absolute_normalized, common_ancestor, mirror_rel, normalize_path};
use crate::{lockfile::verify_lockfile, ownership::is_togi_output};

/// One source file read from disk, with its package-relative path.
pub struct DiskFile {
  /// Package-relative (`/`-separated) path.
  pub rel: String,
  /// File contents.
  pub text: String,
  /// `.tg` or `.tgx`.
  pub kind: FileKind,
}

/// Recursively collect every `.tg`/`.tgx` file under `root`, sorted by path.
///
/// # Panics
///
/// Panics only if a collected file lacks a `.tg`/`.tgx` extension (cannot happen: filtering precedes it).
///
/// # Errors
///
/// Returns an error (already reported on stderr) on I/O or usage problems.
pub fn collect_disk_files(root: &Path) -> Result<Vec<DiskFile>, (PathBuf, std::io::Error)> {
  let mut found = Vec::new();
  // `WalkDir` does not follow symlinks by default, so a symlink cycle
  // terminates instead of recursing forever.
  for entry in WalkDir::new(root) {
    let entry = entry.map_err(|error| {
      let path = error
        .path()
        .map_or_else(|| root.to_path_buf(), Path::to_path_buf);
      let io_error = error.into_io_error().unwrap_or_else(|| {
        std::io::Error::other("directory traversal failed without an I/O error")
      });
      (path, io_error)
    })?;
    if entry.depth() == 0 {
      // WalkDir yields the root itself; a non-directory root used to fail
      // in `read_dir(root)`, so preserve that error instead of collecting
      // (or silently skipping) the root entry.
      if !entry.path().is_dir() {
        return Err(match fs::read_dir(root) {
          Err(error) => (root.to_path_buf(), error),
          Ok(_) => (
            root.to_path_buf(),
            std::io::Error::new(
              std::io::ErrorKind::NotADirectory,
              "collect_disk_files root is not a directory",
            ),
          ),
        });
      }
      continue;
    }
    let path = entry.path();
    if path.is_dir() {
      continue;
    }
    if path
      .extension()
      .and_then(|ext| ext.to_str())
      .is_some_and(|ext| FileKind::from_extension(ext).is_some())
    {
      let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
      found.push((rel, path.to_path_buf()));
    }
  }
  found.sort();
  let mut files = Vec::new();
  for (rel, path) in found {
    let text = fs::read_to_string(&path).map_err(|error| (path.clone(), error))?;
    let kind = path
      .extension()
      .and_then(|ext| ext.to_str())
      .and_then(FileKind::from_extension)
      .expect("collect_disk_files only keeps .tg/.tgx files");
    files.push(DiskFile { rel, text, kind });
  }
  Ok(files)
}

/// Write `contents` to `path`, creating parent directories as needed.
///
/// # Errors
///
/// Returns an error (already reported on stderr) on I/O or usage problems.
pub fn write_output(path: &Path, contents: &str) -> Result<(), std::io::Error> {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }
  fs::write(path, contents)
}

/// Fail when a path component below `root` is a symbolic link.
///
/// Every component strictly below `root` is checked, down to and
/// including `last`.
///
/// Build outputs are written with plain `fs::write` and stale ones
/// removed with `fs::remove_file`, both of which follow links in the
/// directory part of a path (and `fs::write` in the file name too). A
/// link planted in the output tree would otherwise send the write, or
/// the removal, to wherever it points. `root` itself is the caller's
/// choice and may be a link. A component that does not exist yet ends
/// the walk: everything below it is created by the build.
fn refuse_symlink_below(root: &Path, last: &Path) -> Result<(), std::io::Error> {
  let (mut current, below) = match last.strip_prefix(root) {
    Ok(below) => (root.to_path_buf(), below),
    // `--out-dir .` yields outputs like `main.js`, which `.` is not a
    // prefix of: a relative path is walked from the current directory.
    Err(_) if last.is_relative() => (PathBuf::new(), last),
    // Not below `root` at all: only the final component can be judged.
    Err(_) => match (last.parent(), last.file_name()) {
      (Some(parent), Some(name)) => (parent.to_path_buf(), Path::new(name)),
      _ => return Ok(()),
    },
  };
  for component in below.components() {
    current.push(component);
    match fs::symlink_metadata(&current) {
      Ok(metadata) if metadata.file_type().is_symlink() => {
        return Err(std::io::Error::other(format!(
          "{} is a symbolic link; refusing to follow it out of the output directory",
          current.display()
        )));
      },
      Ok(_) => {},
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
      Err(error) => return Err(error),
    }
  }
  Ok(())
}

/// [`write_output`] for a build output below `root`.
///
/// Fails instead of writing through a symbolic link at or above `path`
/// (below `root`).
///
/// # Errors
///
/// Returns an error when a component below `root` is a symbolic link,
/// or on I/O problems.
pub fn write_output_below(root: &Path, path: &Path, contents: &str) -> Result<(), std::io::Error> {
  refuse_symlink_below(root, path)?;
  write_output(path, contents)
}

/// Fail when a build may not write its output to `path`.
///
/// Nothing may be there yet, or a file an earlier build wrote (see
/// `ownership`). Called for every output before the first write, so a
/// refused build changes nothing.
///
/// # Errors
///
/// Returns an error when a component below `root` is a symbolic link,
/// when `path` holds something togi did not write, or on I/O problems.
pub fn check_output_below(root: &Path, path: &Path) -> Result<(), std::io::Error> {
  refuse_symlink_below(root, path)?;
  match fs::symlink_metadata(path) {
    Ok(_) if is_togi_output(path) => Ok(()),
    Ok(_) => Err(std::io::Error::other(
      "the existing file was not written by togi; move or delete it, or choose another --out-dir",
    )),
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
    Err(error) => Err(error),
  }
}

/// [`remove_stale_output`] for a build output below `root`.
///
/// Fails instead of removing through a symbolic link in the directory
/// part of `path` (below `root`).
///
/// # Errors
///
/// Returns an error when a directory component below `root` is a
/// symbolic link, or on I/O problems.
pub fn remove_stale_output_below(root: &Path, path: &Path) -> Result<(), std::io::Error> {
  if let Some(parent) = path.parent()
    && !parent.as_os_str().is_empty()
    && parent != root
  {
    refuse_symlink_below(root, parent)?;
  }
  remove_stale_output(path)
}

/// Remove a stale output file, printing a note.
///
/// A missing file is fine, and one togi did not write (see `ownership`)
/// is left alone.
///
/// # Errors
///
/// Returns an error (already reported on stderr) on I/O or usage problems.
pub fn remove_stale_output(path: &Path) -> Result<(), std::io::Error> {
  if !is_togi_output(path) {
    return Ok(());
  }
  match fs::remove_file(path) {
    Ok(()) => {
      eprintln!("removed stale output {}", path.display());
      Ok(())
    },
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
    Err(error) => Err(error),
  }
}

/// Whether strict contract mode is enabled for `path` (a file path, or
/// a package directory).
///
/// The nearest `package.json` at or above it must have
/// `"togi": { "strictContracts": true }` (ADR-0029); only the exact
/// frozen key `strictContracts` with the boolean value `true` counts.
#[must_use]
pub fn strict_contracts_for_path(path: &Path) -> bool {
  togi_db::manifest::nearest_package_json(path).is_some_and(|manifest| manifest.strict_contracts())
}

/// Parses the `togi.strictContracts` flag out of `package.json` text.
#[must_use]
pub fn strict_contracts_from_package_json(text: &str) -> bool {
  togi_db::manifest::PackageManifest::from_text(text).strict_contracts()
}

/// Whether `noStd` mode is enabled for `path` (a file path, or a
/// package directory).
///
/// The nearest `package.json` at or above it decides (ADR-0014):
/// an explicit boolean `"togi": { "noStd": … }` (exact frozen key)
/// wins both ways; absent one, libraries default to `no_std` and
/// applications to `std` (see [`no_std_from_package_json`]).
#[must_use]
pub fn no_std_for_path(path: &Path) -> bool {
  togi_db::manifest::nearest_package_json(path).is_some_and(|manifest| manifest.no_std())
}

/// Parses the effective `noStd` mode out of `package.json` text
/// (ADR-0014).
///
/// The frozen signal: an explicit boolean `togi.noStd` overrides
/// both ways. Without one, a package is a library — and defaults
/// to `no_std` — exactly when the document has an `exports` key
/// and no `bin` key; every other shape (including unparsable text)
/// is an application and defaults to `std`. A non-boolean
/// `togi.noStd` reads as absent.
#[must_use]
pub fn no_std_from_package_json(text: &str) -> bool {
  togi_db::manifest::PackageManifest::from_text(text).no_std()
}

/// The `togi.pureFunctions` list for `path` (a file path, or a
/// package directory): the nearest `package.json` at or above it
/// decides, exactly as for [`strict_contracts_for_path`].
#[must_use]
pub fn pure_functions_for_path(path: &Path) -> Vec<String> {
  togi_db::manifest::nearest_package_json(path)
    .map_or_else(Vec::new, |manifest| manifest.pure_functions())
}

/// Parses the `togi.pureFunctions` list out of `package.json` text.
///
/// ADR-0016's project-config purity source: the key is frozen as
/// `pureFunctions` in the `togi` field; only an array of strings
/// counts, every other shape reads as no list.
#[must_use]
pub fn pure_functions_from_package_json(text: &str) -> Vec<String> {
  togi_db::manifest::PackageManifest::from_text(text).pure_functions()
}

/// The declared `"type"` for `path`.
///
/// The nearest readable `package.json` at or above it decides,
/// exactly as for [`strict_contracts_for_path`], and only a string
/// value counts. `None` when no manifest is found or it declares no
/// string `"type"`.
#[must_use]
pub fn package_type_for_path(path: &Path) -> Option<String> {
  togi_db::manifest::nearest_package_json(path).and_then(|manifest| manifest.package_type())
}

/// Parses the declared `"type"` out of `package.json` text.
#[must_use]
pub fn package_type_from_package_json(text: &str) -> Option<String> {
  togi_db::manifest::PackageManifest::from_text(text).package_type()
}

#[cfg(test)]
mod package_type_tests {
  use super::package_type_from_package_json;

  #[test]
  fn reads_the_declared_type_only() {
    assert_eq!(
      package_type_from_package_json("{\"type\":\"module\"}").as_deref(),
      Some("module")
    );
    assert_eq!(
      package_type_from_package_json("{\"type\":\"commonjs\"}").as_deref(),
      Some("commonjs")
    );
    assert_eq!(package_type_from_package_json("{\"name\":\"app\"}"), None);
    assert_eq!(package_type_from_package_json("{\"type\":true}"), None);
    assert_eq!(package_type_from_package_json("not json"), None);
    assert_eq!(
      package_type_from_package_json("\u{feff}{\"type\":\"module\"}").as_deref(),
      Some("module")
    );
  }
}

#[cfg(test)]
mod no_std_tests {
  use super::no_std_from_package_json;

  #[test]
  fn reads_the_frozen_no_std_key() {
    assert!(no_std_from_package_json("{\"togi\":{\"noStd\":true}}"));
    assert!(!no_std_from_package_json("{\"togi\":{\"noStd\":false}}"));
    assert!(!no_std_from_package_json("{\"togi\":{\"no_std\":true}}"));
    assert!(!no_std_from_package_json("{\"togi\":{\"noStd\":\"true\"}}"));
    assert!(!no_std_from_package_json("not json"));
    assert!(no_std_from_package_json(
      "\u{feff}{\"togi\":{\"noStd\":true}}"
    ));
  }

  #[test]
  fn library_shape_defaults_to_no_std_and_explicit_overrides() {
    // Library = `exports` present and no `bin` (ADR-0014 default).
    assert!(no_std_from_package_json(
      "{\"name\":\"lib\",\"exports\":{\".\":\"./index.js\"}}"
    ));
    assert!(no_std_from_package_json(
      "{\"name\":\"lib\",\"exports\":\"./index.js\"}"
    ));
    // An app shape (`bin`, or no `exports`) defaults to std.
    assert!(!no_std_from_package_json(
      "{\"name\":\"app\",\"bin\":\"./cli.js\",\"exports\":{\".\":\"./index.js\"}}"
    ));
    assert!(!no_std_from_package_json(
      "{\"name\":\"app\",\"bin\":\"./cli.js\"}"
    ));
    assert!(!no_std_from_package_json("{\"name\":\"app\"}"));
    assert!(!no_std_from_package_json(
      "{\"name\":\"app\",\"main\":\"./x.js\"}"
    ));
    // Explicit `togi.noStd` wins both ways over the shape default.
    assert!(!no_std_from_package_json(
      "{\"name\":\"lib\",\"exports\":{},\"togi\":{\"noStd\":false}}"
    ));
    assert!(no_std_from_package_json(
      "{\"name\":\"app\",\"bin\":\"./cli.js\",\"togi\":{\"noStd\":true}}"
    ));
    assert!(no_std_from_package_json(
      "{\"name\":\"app\",\"togi\":{\"noStd\":true}}"
    ));
  }
}

#[cfg(test)]
mod pure_functions_tests {
  use super::pure_functions_from_package_json;

  #[test]
  fn reads_the_frozen_pure_functions_key() {
    let text = "{\"togi\":{\"pureFunctions\":[\"cfgPure\", 1, \"dep/f\"]}}";
    assert_eq!(pure_functions_from_package_json(text), ["cfgPure", "dep/f"]);
    let empty: Vec<String> = Vec::new();
    assert_eq!(pure_functions_from_package_json("{\"togi\":{}}"), empty);
    assert_eq!(pure_functions_from_package_json("not json"), empty);
    assert_eq!(
      pure_functions_from_package_json("{\"togi\":{\"pureFunctions\":\"cfgPure\"}}"),
      empty
    );
    assert_eq!(
      pure_functions_from_package_json("\u{feff}{\"togi\":{\"pureFunctions\":[\"cfgPure\"]}}"),
      ["cfgPure"]
    );
  }
}

/// The module specifier of an import/re-export item, when it has one.
#[must_use]
pub fn item_specifier(item: &togi_hir::Item) -> Option<&str> {
  match item {
    togi_hir::Item::Import(item) => item.source.as_deref(),
    togi_hir::Item::ExportNamed(item) => item.source.as_deref(),
    togi_hir::Item::ExportAll(item) => item.source.as_deref(),
    _ => None,
  }
}

/// Sort a package's files by relative path (ids reordered to match).
#[must_use]
pub fn sorted_package(
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
) -> (Vec<DiskFile>, Vec<togi_db::SourceFile>) {
  let mut order: Vec<usize> = (0 .. files.len()).collect();
  order.sort_by(|a, b| files[*a].rel.cmp(&files[*b].rel).then(a.cmp(b)));
  (
    order
      .iter()
      .map(|i| DiskFile {
        rel: files[*i].rel.clone(),
        text: files[*i].text.clone(),
        kind: files[*i].kind,
      })
      .collect(),
    order.iter().map(|i| file_ids[*i]).collect(),
  )
}

/// A package loaded into a fresh incremental database.
pub struct LoadedPackage {
  /// The database holding every file below.
  pub db: togi_db::Database,
  /// The package over all files.
  pub package: togi_db::Package,
  /// Files read from disk, in load order.
  pub files: Vec<DiskFile>,
  /// Database ids matching `files`.
  pub file_ids: Vec<togi_db::SourceFile>,
}

/// Whether `dir` contains any `.tg`/`.tgx` file (recursively, best-effort).
fn contains_togi_file(dir: &Path) -> bool {
  for entry in WalkDir::new(dir).into_iter().flatten() {
    if entry.depth() == 0 {
      continue;
    }
    let path = entry.path();
    if path.is_dir() {
      continue;
    }
    if path
      .extension()
      .and_then(|ext| ext.to_str())
      .is_some_and(|ext| FileKind::from_extension(ext).is_some())
    {
      return true;
    }
  }
  false
}

/// Load a package directory (every `.tg`/`.tgx` file under `src/`).
///
/// An existing `togi.lock` is enforced here rather than in each command,
/// so no command can run on drifted dependencies (ADR-0033).
///
/// # Errors
///
/// Returns an error (already reported on stderr) on I/O or usage
/// problems, or when `togi.lock` does not match.
pub fn load_package_dir(dir: &Path, verb: &str) -> Result<LoadedPackage, ExitCode> {
  let src = dir.join("src");
  if !src.is_dir() {
    let guidance = "pass a package root directory containing src/, or a single .tg/.tgx file";
    let is_src_named = dir.file_name().is_some_and(|name| name == "src");
    if is_src_named && contains_togi_file(dir) {
      let parent = dir
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
      eprintln!(
        "error: {} has no src/ directory to {verb}: {guidance}. \
         {} itself looks like a src/ directory (it contains .tg/.tgx files); \
         pass its parent directory {} instead",
        dir.display(),
        dir.display(),
        parent.display()
      );
    } else {
      eprintln!(
        "error: {} has no src/ directory to {verb}: {guidance}",
        dir.display()
      );
    }
    return Err(ExitCode::from(2));
  }
  let files = match collect_disk_files(&src) {
    Ok(files) => files,
    Err((path, error)) => {
      crate::report::print_error(format!("cannot read {}", path.display()), error);
      return Err(ExitCode::from(2));
    },
  };
  if files.is_empty() {
    eprintln!("error: no .tg/.tgx files under {}", src.display());
    return Err(ExitCode::from(2));
  }
  let db = togi_db::Database::default();
  let file_ids: Vec<togi_db::SourceFile> = files
    .iter()
    .map(|file| togi_db::SourceFile::new(&db, file.rel.clone(), file.text.clone(), file.kind))
    .collect();
  // File paths are relative to `src/`; the resolved root lets codegen
  // find the project `tsconfig.json` above it (ADR-0033 still keeps
  // `SourceFile.path` itself package-relative).
  let root = absolute_normalized(&src).to_string_lossy().into_owned();
  let package = togi_db::Package::new(&db, root, file_ids.clone());
  verify_lockfile(&db, package, &file_ids)?;
  Ok(LoadedPackage {
    db,
    package,
    files,
    file_ids,
  })
}

/// The entry file of a single-file build, resolved on disk.
pub struct EntryFile {
  /// `.tg` or `.tgx`.
  pub kind: FileKind,
  /// File contents.
  pub source: String,
  /// Absolute normalized path.
  pub abs: PathBuf,
  /// Directory containing the entry file.
  pub dir: PathBuf,
  /// Bare file name, used as the package-relative path.
  pub rel: String,
}

/// Read and resolve a single `.tg`/`.tgx` entry file.
///
/// # Errors
///
/// Returns an error (already reported on stderr) on I/O or usage problems.
pub fn load_entry(path: &Path) -> Result<EntryFile, ExitCode> {
  let Some(kind) = path
    .extension()
    .and_then(|it| it.to_str())
    .and_then(FileKind::from_extension)
  else {
    eprintln!("error: {} is not a .tg or .tgx file", path.display());
    return Err(ExitCode::from(2));
  };
  let source = match fs::read_to_string(path) {
    Ok(source) => source,
    Err(error) => {
      crate::report::print_error(format!("cannot read {}", path.display()), error);
      return Err(ExitCode::from(2));
    },
  };
  let abs = absolute_normalized(path);
  let dir = abs
    .parent()
    .map_or_else(|| PathBuf::from("/"), Path::to_path_buf);
  let rel = path
    .file_name()
    .and_then(|name| name.to_str())
    .unwrap_or("main.tg")
    .to_owned();
  Ok(EntryFile {
    kind,
    source,
    abs,
    dir,
    rel,
  })
}

/// Load a single file plus the relative `.tg`/`.tgx` modules it imports.
///
/// Enforces `togi.lock` as [`load_package_dir`] does.
///
/// # Errors
///
/// Returns an error (already reported on stderr) on I/O or usage
/// problems, or when `togi.lock` does not match.
pub fn single_package(path: &Path) -> Result<(LoadedPackage, EntryFile), ExitCode> {
  let entry = load_entry(path)?;
  let db = togi_db::Database::default();
  let (files, file_ids) = discover_single_package(
    &db,
    &entry.rel,
    &entry.abs,
    &entry.dir,
    entry.source.clone(),
    entry.kind,
  )?;
  let (files, file_ids) = sorted_package(&files, &file_ids);
  let package = togi_db::Package::new(
    &db,
    entry.dir.to_string_lossy().into_owned(),
    file_ids.clone(),
  );
  verify_lockfile(&db, package, &file_ids)?;
  Ok((
    LoadedPackage {
      db,
      package,
      files,
      file_ids,
    },
    entry,
  ))
}

mod discover;

pub use discover::{discover_single_package, rebase_to_common_ancestor};
