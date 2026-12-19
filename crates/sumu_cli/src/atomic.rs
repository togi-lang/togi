//! Replacing a source file without ever leaving it half written.

use std::{
  fs,
  io::{self, Write as _},
  path::{Path, PathBuf},
  sync::atomic::{AtomicU32, Ordering},
};

/// Replaces the contents of the existing file `path` with `contents`.
///
/// `sumu fmt` and `sumu migrate` overwrite the user's sources. Writing
/// in place truncates the file first, so a full disk, a file size
/// limit or a crash part-way leaves a truncated source and no way
/// back. The new text is instead written to a temporary file in the
/// same directory, flushed to disk, and renamed over the original:
/// the file holds either its old or its new contents, never a prefix.
///
/// A symlink is followed, so the link stays a link and its target is
/// replaced. The original's permissions carry over to the new file.
///
/// # Errors
///
/// Returns the I/O error of the failing step; the original file is
/// untouched and the temporary file is removed.
pub fn replace_file(path: &Path, contents: &str) -> io::Result<()> {
  let target = fs::canonicalize(path)?;
  let permissions = fs::metadata(&target)?.permissions();
  let temp = temp_path(&target)?;
  let written = write_new(&temp, contents)
    .and_then(|()| fs::set_permissions(&temp, permissions))
    .and_then(|()| fs::rename(&temp, &target));
  if written.is_err() {
    let _ = fs::remove_file(&temp);
  }
  written
}

/// A sibling of `target` that no other writer picks: hidden, and named
/// after this process and a per-process counter.
fn temp_path(target: &Path) -> io::Result<PathBuf> {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let name = target
    .file_name()
    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
  let mut temp_name = std::ffi::OsString::from(".");
  temp_name.push(name);
  temp_name.push(format!(
    ".{}.{}.tmp",
    std::process::id(),
    COUNTER.fetch_add(1, Ordering::Relaxed)
  ));
  Ok(target.with_file_name(temp_name))
}

fn write_new(temp: &Path, contents: &str) -> io::Result<()> {
  let mut file = fs::OpenOptions::new()
    .write(true)
    .create_new(true)
    .open(temp)?;
  file.write_all(contents.as_bytes())?;
  file.sync_all()
}

#[cfg(test)]
mod tests {
  use std::{
    fs,
    path::{Path, PathBuf},
  };

  use super::replace_file;

  fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumu-atomic-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
  }

  fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
      .expect("read temp dir")
      .map(|entry| {
        entry
          .expect("dir entry")
          .file_name()
          .to_string_lossy()
          .into_owned()
      })
      .collect();
    names.sort();
    names
  }

  #[test]
  fn replaces_contents_and_leaves_no_temp_file() {
    let dir = temp_dir("replace");
    let file = dir.join("a.tg");
    fs::write(&file, "old\n").expect("write fixture");
    replace_file(&file, "new\n").expect("replace");
    assert_eq!(fs::read_to_string(&file).expect("read back"), "new\n");
    assert_eq!(entries(&dir), ["a.tg"]);
    let _ = fs::remove_dir_all(&dir);
  }

  #[test]
  fn missing_file_is_an_error_and_creates_nothing() {
    let dir = temp_dir("missing");
    assert!(replace_file(&dir.join("absent.tg"), "new\n").is_err());
    assert_eq!(entries(&dir), Vec::<String>::new());
    let _ = fs::remove_dir_all(&dir);
  }

  #[cfg(unix)]
  #[test]
  fn keeps_permissions_and_follows_symlinks() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = temp_dir("perms");
    let real = dir.join("real.tg");
    let link = dir.join("link.tg");
    fs::write(&real, "old\n").expect("write fixture");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).expect("chmod");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");
    replace_file(&link, "new\n").expect("replace through link");
    assert_eq!(fs::read_to_string(&real).expect("read back"), "new\n");
    assert!(
      fs::symlink_metadata(&link)
        .expect("lstat")
        .file_type()
        .is_symlink()
    );
    let mode = fs::metadata(&real).expect("stat").permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    let _ = fs::remove_dir_all(&dir);
  }

  #[cfg(unix)]
  #[test]
  fn failed_write_leaves_the_original_intact() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = temp_dir("readonly");
    let file = dir.join("a.tg");
    fs::write(&file, "old\n").expect("write fixture");
    // No temporary file can be created in a read-only directory.
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).expect("chmod dir");
    let result = replace_file(&file, "new\n");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).expect("restore dir");
    // Root ignores directory permissions, so the write succeeds there.
    if result.is_err() {
      assert_eq!(fs::read_to_string(&file).expect("read back"), "old\n");
    }
    assert_eq!(entries(&dir), ["a.tg"]);
    let _ = fs::remove_dir_all(&dir);
  }
}
