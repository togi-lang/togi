//! Atomic, package-contained rewrites for `sumu test --update`
//! (audit B3/B4/P17): a snapshot or source rewrite never truncates
//! in place, never follows a symlink out of the package, and refuses
//! when the file changed since it was read.

use std::{
  fs,
  io::{self, Write as _},
  path::{Path, PathBuf},
  sync::atomic::{AtomicU32, Ordering},
};

fn invalid(message: String) -> io::Error {
  io::Error::new(io::ErrorKind::InvalidData, message)
}

fn permission_denied(message: String) -> io::Error {
  io::Error::new(io::ErrorKind::PermissionDenied, message)
}

/// Ensures `parent` exists and canonicalizes inside `root`
/// (canonicalized by the caller). Creates missing directories only
/// below an existing ancestor that already resolves inside the
/// package, then re-checks the created path.
fn contained_parent(root_canonical: &Path, parent: &Path) -> io::Result<PathBuf> {
  if parent.as_os_str().is_empty() {
    return Ok(root_canonical.to_path_buf());
  }
  if !parent.exists() {
    // Nearest existing ancestor must resolve inside the package
    // before anything is created below it.
    let mut ancestor = parent;
    while !ancestor.exists() {
      ancestor = ancestor.parent().ok_or_else(|| {
        invalid(format!(
          "cannot write {}: no existing parent",
          parent.display()
        ))
      })?;
    }
    let ancestor_canonical = fs::canonicalize(ancestor)?;
    if !ancestor_canonical.starts_with(root_canonical) {
      return Err(permission_denied(format!(
        "refusing to write through a path that leaves the package: {}",
        parent.display()
      )));
    }
    fs::create_dir_all(parent)?;
  }
  let canonical = fs::canonicalize(parent)?;
  if !canonical.starts_with(root_canonical) {
    return Err(permission_denied(format!(
      "refusing to write through a symlink that leaves the package: {}",
      parent.display()
    )));
  }
  Ok(canonical)
}

/// Replaces `path` (inside `root`) with `contents` atomically:
/// temp file + rename in the same directory, so the file holds
/// either its old or its new contents, never a prefix. A final
/// symlink is followed only when its canonical target stays inside
/// the package (the target is replaced, the link kept); a symlink
/// leaving the package, a dangling symlink, or any parent resolving
/// outside the package is refused. When `expected_current` is
/// `Some`, the file must still hold exactly that text (checked
/// before writing and again just before the rename), so an edit
/// saved while the suite ran is reported, never clobbered.
pub(super) fn write_replacing_atomically(
  root: &Path,
  path: &Path,
  contents: &str,
  expected_current: Option<&str>,
) -> io::Result<()> {
  let root_canonical = fs::canonicalize(root)?;
  let parent = path.parent().unwrap_or_else(|| Path::new(""));
  contained_parent(&root_canonical, parent)?;

  // Resolve a final symlink only if it stays inside the package.
  let target: PathBuf = if let Ok(metadata) = fs::symlink_metadata(path)
    && metadata.file_type().is_symlink()
  {
    let canonical = fs::canonicalize(path).map_err(|error| {
      permission_denied(format!(
        "refusing to write through dangling symlink {}: {error}",
        path.display()
      ))
    })?;
    if !canonical.starts_with(&root_canonical) {
      return Err(permission_denied(format!(
        "refusing to write through a symlink that leaves the package: {}",
        path.display()
      )));
    }
    canonical
  } else {
    path.to_path_buf()
  };

  let check_unchanged = |target: &Path| -> io::Result<Option<fs::Permissions>> {
    match expected_current {
      Some(expected) => {
        let current = fs::read_to_string(target).map_err(|error| {
          invalid(format!(
            "{} changed since it was read (cannot re-read it: {error})",
            path.display()
          ))
        })?;
        if current != expected {
          return Err(invalid(format!(
            "{} changed since it was read",
            path.display()
          )));
        }
        Ok(fs::metadata(target).ok().map(|meta| meta.permissions()))
      },
      None => Ok(fs::metadata(target).ok().map(|meta| meta.permissions())),
    }
  };

  let permissions = check_unchanged(&target)?;
  let temp = temp_sibling(&target);
  let result = (|| -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
      .write(true)
      .create_new(true)
      .open(&temp)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    if let Some(permissions) = &permissions {
      fs::set_permissions(&temp, permissions.clone())?;
    }
    // Re-check right before the rename: the window for a concurrent
    // edit to slip through shrinks to the rename itself.
    check_unchanged(&target).inspect_err(|_| {
      let _ = fs::remove_file(&temp);
    })?;
    fs::rename(&temp, &target)
  })();
  if result.is_err() {
    let _ = fs::remove_file(&temp);
  }
  result
}

fn temp_sibling(target: &Path) -> PathBuf {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let name = target.file_name().map_or_else(
    || "file".to_owned(),
    |name| name.to_string_lossy().into_owned(),
  );
  let temp_name = format!(
    ".{name}.{}.{:?}.tmp",
    std::process::id(),
    COUNTER.fetch_add(1, Ordering::Relaxed)
  );
  target.with_file_name(temp_name)
}

#[cfg(test)]
mod tests {
  use std::{
    fs,
    sync::atomic::{AtomicU32, Ordering},
  };

  use super::write_replacing_atomically;

  fn setup() -> (std::path::PathBuf, std::path::PathBuf) {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
      "sumu-safe-write-{}-{}",
      std::process::id(),
      COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("pkg")).expect("pkg dir");
    fs::create_dir_all(dir.join("outside")).expect("outside dir");
    (dir.join("pkg"), dir.join("outside"))
  }

  #[test]
  fn replaces_contents_and_creates_missing_snapshot() {
    let (pkg, _outside) = setup();
    let file = pkg.join("a.tg");
    fs::write(&file, "old\n").unwrap();
    write_replacing_atomically(&pkg, &file, "new\n", Some("old\n")).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "new\n");
    let snap = pkg.join("sub").join("x.snap");
    write_replacing_atomically(&pkg, &snap, "v\n", None).unwrap();
    assert_eq!(fs::read_to_string(&snap).unwrap(), "v\n");
    let _ = fs::remove_dir_all(pkg.parent().unwrap());
  }

  #[test]
  fn refuses_changed_and_symlink_escape() {
    let (pkg, outside) = setup();
    let file = pkg.join("a.tg");
    fs::write(&file, "edited\n").unwrap();
    let err = write_replacing_atomically(&pkg, &file, "new\n", Some("old\n")).unwrap_err();
    assert!(
      err.to_string().contains("changed since it was read"),
      "{err}"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "edited\n");

    let victim = outside.join("victim.txt");
    fs::write(&victim, "PRECIOUS\n").unwrap();
    let link = pkg.join("link.snap");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let err = write_replacing_atomically(&pkg, &link, "42\n", None).unwrap_err();
    assert!(err.to_string().contains("leaves the package"), "{err}");
    assert_eq!(fs::read_to_string(&victim).unwrap(), "PRECIOUS\n");
    let _ = fs::remove_dir_all(pkg.parent().unwrap());
  }
}
