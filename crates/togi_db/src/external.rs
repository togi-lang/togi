//! The only filesystem seam for external files (`.d.ts`, `package.json`,
//! `.js`, `tsconfig.json`): tracked queries keyed by [`Package`].
//!
//! Epoch contract: `Package` identity is the extern epoch. Drivers recreate
//! the `Package` input on every rebuild (sumu LSP `server.rs`, napi
//! `core.rs`, CLI `workspace.rs`), so a new epoch re-reads every external
//! file, while within one epoch results are cached by salsa until the
//! epoch changes. Callers that hold a `Package` across a rebuild without
//! recreating it will see stale external contents by design.

use std::path::Path;

use crate::{Db, Package};

/// The salsa key for an external `path`: its lossy string form.
///
/// Paths are only ever compared as keys here, then reopened via
/// [`Path::new`]; a path that is not valid UTF-8 still reads back through
/// the same lossy spelling on Unix for the common case, and degrades to a
/// miss otherwise.
#[must_use]
pub fn path_key(path: &Path) -> String {
  path.to_string_lossy().into_owned()
}

/// Reads the whole external file at `path` (a [`path_key`] string), or
/// `None` when it cannot be read as UTF-8 text. Cached per `package` epoch;
/// see the module docs.
#[salsa::tracked(returns(clone))]
#[allow(
  clippy::needless_pass_by_value,
  reason = "salsa tracked queries take owned arguments"
)]
pub fn external_text(_db: &dyn Db, package: Package, path: String) -> Option<String> {
  let _ = package;
  std::fs::read_to_string(Path::new(&path)).ok()
}

/// Whether `path` (a [`path_key`] string) is an existing file. Cached per
/// `package` epoch; see the module docs.
#[salsa::tracked(returns(clone))]
#[allow(
  clippy::needless_pass_by_value,
  reason = "salsa tracked queries take owned arguments"
)]
pub fn external_is_file(_db: &dyn Db, package: Package, path: String) -> bool {
  let _ = package;
  Path::new(&path).is_file()
}

#[cfg(test)]
mod tests {
  use std::time::{SystemTime, UNIX_EPOCH};

  use super::{external_is_file, external_text, path_key};
  use crate::{Database, Package};

  fn temp_file(contents: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map_or(0, |d| d.as_nanos());
    let path = std::env::temp_dir().join(format!(
      "togi-db-external-test-{}-{nanos}.txt",
      std::process::id()
    ));
    std::fs::write(&path, contents).expect("write temp external file");
    path
  }

  fn package(db: &Database) -> Package {
    Package::new(db, String::new(), Vec::new())
  }

  #[test]
  fn external_text_is_cached_within_epoch_and_reread_in_new_epoch() {
    let db = Database::default();
    let path = temp_file("first\n");
    let epoch = package(&db);
    let key = path_key(&path);

    assert_eq!(
      external_text(&db, epoch, key.clone()).as_deref(),
      Some("first\n")
    );
    assert!(external_is_file(&db, epoch, key.clone()));

    std::fs::write(&path, "second\n").expect("rewrite temp external file");
    // Same Package epoch: the tracked result is served from cache.
    assert_eq!(
      external_text(&db, epoch, key.clone()).as_deref(),
      Some("first\n")
    );

    // New Package epoch (drivers recreate Package per rebuild): re-read.
    let next_epoch = package(&db);
    assert_eq!(
      external_text(&db, next_epoch, key.clone()).as_deref(),
      Some("second\n")
    );

    std::fs::remove_file(&path).expect("remove temp external file");
    let after_delete = package(&db);
    assert!(!external_is_file(&db, after_delete, key.clone()));
    assert_eq!(external_text(&db, after_delete, key), None);
  }
}
