//! Workspace indexing: the on-disk `.tg` / `.tgx` files under the
//! roots announced at `initialize` (`rootUri` / `workspaceFolders`).
//!
//! The walk lives here rather than in `togi_cli::workspace`: this
//! crate must not pull the compiler CLI driver (and its reporting /
//! exit-code surface) just to list files, and the LSP needs things
//! `collect_disk_files` does not offer — absolute paths for URIs,
//! hidden/vendored-directory and size/count caps, and best-effort
//! skipping of unreadable files instead of a hard error. `walkdir`
//! is the same walker the CLI uses, with following disabled.
//!
//! Skip policy (conservative, documented): hidden entries (names
//! starting with `.`, which covers `.git` and `.scratch`), the
//! vendored/build directory names in [`SKIPPED_DIR_NAMES`], files
//! under symlinked directories (never followed), non-`.tg`/`.tgx`
//! files, files larger than [`MAX_FILE_BYTES`], and unreadable or
//! non-UTF-8 files. At most [`MAX_INDEXED_FILES`] files are kept
//! (paths sorted first, so the cut is deterministic), walked to at
//! most [`MAX_DEPTH`] levels. Roots that do not exist index empty.

use std::{
  collections::BTreeSet,
  fs,
  path::{Path, PathBuf},
};

use togi_db::SourceFile;
use togi_syntax::FileKind;
use walkdir::WalkDir;

use super::{
  server::{Document, Server},
  util::{kind_for_path, percent_decode, uri_to_path},
};
use crate::json::Json;

/// Cap on indexed files per session (all roots combined).
pub const MAX_INDEXED_FILES: usize = 2000;
/// Cap on one indexed file's size in bytes.
pub const MAX_FILE_BYTES: u64 = 1 << 20;
/// Cap on directory depth below a workspace root.
pub const MAX_DEPTH: usize = 32;

/// Directory names never descended into (hidden names starting with
/// `.` are skipped separately).
const SKIPPED_DIR_NAMES: &[&str] = &["target", "node_modules", "dist", "build", "out", "vendor"];

/// The workspace roots named by an `initialize` request: every
/// `workspaceFolders[].uri`, else `rootUri`, else the deprecated
/// `rootPath`. Duplicates collapse; non-`file://` or missing values
/// yield no roots (single-file mode, unchanged).
fn push_root(roots: &mut Vec<PathBuf>, uri: &str) {
  if let Some(path) = uri_to_fs_path(uri)
    && !roots.contains(&path)
  {
    roots.push(path);
  }
}

pub fn workspace_roots_from_initialize(params: &Json) -> Vec<PathBuf> {
  let mut roots: Vec<PathBuf> = Vec::new();
  if let Some(Json::Array(folders)) = params.get("workspaceFolders") {
    for folder in folders {
      if let Some(uri) = folder.get("uri").and_then(Json::as_str) {
        push_root(&mut roots, uri);
      }
    }
  }
  if roots.is_empty()
    && let Some(uri) = params.get("rootUri").and_then(Json::as_str)
  {
    push_root(&mut roots, uri);
  }
  if roots.is_empty()
    && let Some(root_path) = params.get("rootPath").and_then(Json::as_str)
    && !root_path.is_empty()
  {
    let path = PathBuf::from(root_path);
    if !roots.contains(&path) {
      roots.push(path);
    }
  }
  roots
}

/// The filesystem path a `file://` URI names, or `None` for other
/// schemes.
pub fn uri_to_fs_path(uri: &str) -> Option<PathBuf> {
  let rest = uri.strip_prefix("file://")?;
  // `file://host/path` names the same local path for an empty or
  // `localhost` host; anything else is not a local file we can walk.
  let path = match rest.split_once('/') {
    Some(("" | "localhost", tail)) => format!("/{tail}"),
    Some((_, _)) => return None,
    None => rest.to_owned(),
  };
  Some(PathBuf::from(percent_decode(&path)))
}

/// The `file://` URI for a filesystem path (percent-encoded outside
/// the unreserved set).
pub fn path_to_uri(path: &Path) -> String {
  let mut uri = String::from("file://");
  for byte in path.to_string_lossy().bytes() {
    match byte {
      b'A' ..= b'Z' | b'a' ..= b'z' | b'0' ..= b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
        uri.push(char::from(byte));
      },
      _ => {
        use std::fmt::Write as _;
        let _ = write!(uri, "%{byte:02X}");
      },
    }
  }
  uri
}

/// Every indexable `.tg` / `.tgx` path under `roots`, sorted and
/// deduplicated (see the module docs for the skip policy).
pub fn collect_workspace_paths(roots: &[PathBuf]) -> Vec<PathBuf> {
  let mut found: BTreeSet<PathBuf> = BTreeSet::new();
  for root in roots {
    for entry in WalkDir::new(root)
      .follow_links(false)
      .max_depth(MAX_DEPTH)
      .into_iter()
      .filter_entry(|entry| {
        entry.depth() == 0 || !is_skipped(entry.path(), entry.file_type().is_dir())
      })
    {
      let Ok(entry) = entry else {
        continue;
      };
      if entry.file_type().is_dir() {
        continue;
      }
      let path = entry.path();
      if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| FileKind::from_extension(ext).is_some())
      {
        found.insert(path.to_path_buf());
      }
    }
  }
  found.into_iter().collect()
}

/// Whether `path` (a walk entry below a root) is skipped: hidden
/// names, vendored/build directory names, and — for files — hidden
/// file names.
fn is_skipped(path: &Path, is_dir: bool) -> bool {
  let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
    return false;
  };
  if name.starts_with('.') {
    return true;
  }
  is_dir && SKIPPED_DIR_NAMES.contains(&name)
}

/// Reads one indexable file's text, honouring [`MAX_FILE_BYTES`];
/// `None` for missing, oversized, unreadable or non-UTF-8 files.
pub fn read_indexable_file(path: &Path) -> Option<String> {
  let metadata = fs::metadata(path).ok()?;
  if metadata.len() > MAX_FILE_BYTES {
    return None;
  }
  fs::read_to_string(path).ok()
}

impl Server {
  /// Records the `initialize` roots and builds the disk index.
  pub fn set_workspace_roots(&mut self, roots: Vec<PathBuf>) {
    self.workspace_roots = roots;
    self.index_workspace();
  }

  /// (Re)builds the disk index once from the recorded roots. Open
  /// documents are untouched; [`Server::rebuild_package`] gives
  /// them precedence over same-path disk snapshots.
  pub fn index_workspace(&mut self) {
    self.index_workspace_capped(MAX_INDEXED_FILES);
  }

  /// [`Server::index_workspace`] with an explicit cap, so the
  /// truncation path is testable without indexing thousands of
  /// files. Hitting the cap with candidate paths still unindexed
  /// warns on stderr (the crate's existing diagnostic channel,
  /// cf. rename refusals) instead of silently dropping files.
  fn index_workspace_capped(&mut self, max_indexed: usize) {
    let mut indexed: std::collections::BTreeMap<String, Document> =
      std::collections::BTreeMap::new();
    let mut count = 0_usize;
    let paths = collect_workspace_paths(&self.workspace_roots.clone());
    for (position, path) in paths.iter().enumerate() {
      if count >= max_indexed {
        eprintln!(
          "[sumu-lsp] workspace index truncated at {max_indexed} files: {} candidate(s) not indexed",
          paths.len() - position,
        );
        break;
      }
      let Some(text) = read_indexable_file(path) else {
        continue;
      };
      count += 1;
      let uri = path_to_uri(path);
      let rel = uri_to_path(&uri);
      let kind = kind_for_path(&rel);
      let file = SourceFile::new(&self.db, rel.clone(), text.clone(), kind);
      indexed.insert(uri.clone(), Document {
        uri,
        path: rel,
        text,
        file,
      });
    }
    self.indexed = indexed;
    self.rebuild_package();
  }

  /// Refreshes one disk snapshot from `workspace/didChangeWatchedFiles`
  /// (`type` 1/2). An open overlay for the same path keeps winning in
  /// the package; the snapshot underneath is still refreshed, so it
  /// is what a later `didClose` falls back to. A file that can no
  /// longer be read drops its snapshot.
  /// Index-only refresh: updates or drops the disk snapshot for
  /// `uri` without rebuilding the package. Returns whether the
  /// index changed, so batch callers rebuild once per batch.
  fn refresh_indexed_file(&mut self, uri: &str) -> bool {
    let Some(fs_path) = uri_to_fs_path(uri) else {
      return false;
    };
    if fs_path
      .extension()
      .and_then(|ext| ext.to_str())
      .is_none_or(|ext| FileKind::from_extension(ext).is_none())
    {
      return false;
    }
    let Some(text) = read_indexable_file(&fs_path) else {
      return self.remove_indexed_file(uri);
    };
    let canonical_uri = path_to_uri(&fs_path);
    let rel = uri_to_path(&canonical_uri);
    let kind = kind_for_path(&rel);
    let file = SourceFile::new(&self.db, rel.clone(), text.clone(), kind);
    self.indexed.insert(canonical_uri.clone(), Document {
      uri: canonical_uri,
      path: rel,
      text,
      file,
    });
    true
  }

  /// Drops one disk snapshot (`type` 3, deleted) from the index
  /// only; an open overlay for the same path stays in the package
  /// until it closes. Returns whether anything was removed.
  fn remove_indexed_file(&mut self, uri: &str) -> bool {
    // Client URIs and our encoded URIs can differ in spelling; match
    // on the decoded path as well as the exact key.
    let rel = uri_to_path(uri);
    let keys: Vec<String> = self
      .indexed
      .values()
      .filter(|doc| doc.uri == uri || doc.path == rel)
      .map(|doc| doc.uri.clone())
      .collect();
    let changed = !keys.is_empty();
    for key in keys {
      self.indexed.remove(&key);
    }
    changed
  }

  /// Applies a `workspace/didChangeWatchedFiles` notification:
  /// `type` 3 deletes the snapshot, 1/2 re-reads it from disk. The
  /// whole batch updates the index first and rebuilds the package
  /// once, so one notification with N changes costs one rebuild
  /// instead of N (nothing publishes diagnostics between changes).
  pub fn handle_watched_files(&mut self, params: &Json) {
    let Some(Json::Array(changes)) = params.get("changes") else {
      return;
    };
    let mut index_changed = false;
    for change in changes {
      let Some(uri) = change.get("uri").and_then(Json::as_str) else {
        continue;
      };
      index_changed |= if change.get("type").and_then(Json::as_i64) == Some(3) {
        self.remove_indexed_file(uri)
      } else {
        self.refresh_indexed_file(uri)
      };
    }
    if index_changed {
      self.rebuild_package();
    }
  }

  /// The effective document for a package-relative `path`: the open
  /// overlay when the file is open, else its disk snapshot.
  pub fn doc_for_path(&self, path: &str) -> Option<&Document> {
    self
      .docs
      .values()
      .chain(self.indexed.values())
      .find(|doc| doc.path == path)
  }

  /// Every effective document: open overlays first (by URI), then
  /// disk snapshots whose path is not open.
  pub fn effective_documents(&self) -> Vec<&Document> {
    let open_paths: BTreeSet<&str> = self.docs.values().map(|doc| doc.path.as_str()).collect();
    self
      .docs
      .values()
      .chain(
        self
          .indexed
          .values()
          .filter(|doc| !open_paths.contains(doc.path.as_str())),
      )
      .collect()
  }
}

#[cfg(test)]
pub mod tests {
  use super::{
    collect_workspace_paths,
    path_to_uri,
    uri_to_fs_path,
    workspace_roots_from_initialize,
  };
  use crate::{json::Json, server::Server};

  pub fn fixture(name: &str) -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-{name}-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("create fixture root");
    root
  }

  #[test]
  fn indexed_definition_overlay_and_watched_lifecycle() {
    let root = fixture("indexed-nav");
    std::fs::write(
      root.join("lib.tg"),
      "export fn helper(x: Int) -> Int = x + 1\n",
    )
    .expect("write lib");
    std::fs::write(
      root.join("main.tg"),
      "import { helper } from './lib.tg'\n\nexport fn useIt(x: Int) -> Int = helper(x)\n",
    )
    .expect("write main");
    let lib_uri = format!("file://{}/lib.tg", root.display());
    let main_uri = format!("file://{}/main.tg", root.display());
    let at_helper: Json = serde_json::json!({
      "textDocument": {"uri": main_uri},
      "position": {"line": 0, "character": 11},
    });

    let mut server = Server::new();
    server.set_workspace_roots(vec![root.clone()]);
    assert_eq!(server.indexed.len(), 2, "both files indexed at initialize");

    // Definition from the unopened main lands in the unopened lib.
    let definition = server.definition(&at_helper).to_string();
    assert!(
      definition.contains(&format!("\"uri\":\"{lib_uri}\"")),
      "{definition}"
    );
    assert!(definition.contains("\"line\":0"), "{definition}");

    // Overlay precedence: an open lib buffer wins over its snapshot.
    server.open_document(
      lib_uri.clone(),
      "\n\nexport fn helper(x: Int) -> Int = x + 1\n".to_owned(),
    );
    let overlaid = server.definition(&at_helper).to_string();
    assert!(overlaid.contains("\"line\":2"), "overlay: {overlaid}");
    server.docs.remove(&lib_uri);
    server.rebuild_package();
    let reverted = server.definition(&at_helper).to_string();
    assert!(reverted.contains("\"line\":0"), "after close: {reverted}");

    // Watched change re-reads the snapshot from disk.
    std::fs::write(
      root.join("lib.tg"),
      "\nexport fn helper(x: Int) -> Int = x + 1\n",
    )
    .expect("rewrite lib");
    server.handle_watched_files(&serde_json::json!({
      "changes": [{"uri": lib_uri, "type": 2}],
    }));
    let refreshed = server.definition(&at_helper).to_string();
    assert!(refreshed.contains("\"line\":1"), "watched: {refreshed}");

    // Watched delete drops the snapshot; definition falls back to
    // the import binding in main.
    std::fs::remove_file(root.join("lib.tg")).expect("delete lib");
    server.handle_watched_files(&serde_json::json!({
      "changes": [{"uri": lib_uri, "type": 3}],
    }));
    assert!(!server.indexed.contains_key(&lib_uri));
    let fallback = server.definition(&at_helper).to_string();
    assert!(
      fallback.contains(&format!("\"uri\":\"{main_uri}\"")),
      "{fallback}"
    );

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn watched_batch_applies_all_changes_then_rebuilds_once() {
    // One notification carrying a refresh and a delete lands both
    // in the index before the single batched rebuild (the one
    // `rebuild_package` call in `handle_watched_files`); the
    // observable end state is both changes effective at once.
    let root = fixture("indexed-batch");
    std::fs::write(
      root.join("lib.tg"),
      "export fn helper(x: Int) -> Int = x + 1\n",
    )
    .expect("write lib");
    std::fs::write(root.join("gone.tg"), "export fn gone(x: Int) -> Int = x\n")
      .expect("write gone");
    std::fs::write(
      root.join("main.tg"),
      "import { helper } from './lib.tg'\n\nexport fn useIt(x: Int) -> Int = helper(x)\n",
    )
    .expect("write main");
    let lib_uri = format!("file://{}/lib.tg", root.display());
    let gone_uri = format!("file://{}/gone.tg", root.display());
    let at_helper: Json = serde_json::json!({
      "textDocument": {"uri": format!("file://{}/main.tg", root.display())},
      "position": {"line": 0, "character": 11},
    });

    let mut server = Server::new();
    server.set_workspace_roots(vec![root.clone()]);
    assert_eq!(server.indexed.len(), 3, "all files indexed at initialize");

    std::fs::write(
      root.join("lib.tg"),
      "\n\nexport fn helper(x: Int) -> Int = x + 1\n",
    )
    .expect("rewrite lib");
    std::fs::remove_file(root.join("gone.tg")).expect("delete gone");
    server.handle_watched_files(&serde_json::json!({
      "changes": [
        {"uri": lib_uri, "type": 2},
        {"uri": gone_uri, "type": 3},
      ],
    }));
    assert!(!server.indexed.contains_key(&gone_uri), "delete applied");
    let definition = server.definition(&at_helper).to_string();
    assert!(
      definition.contains("\"line\":2"),
      "batched refresh effective: {definition}"
    );

    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn index_cap_truncates_and_keeps_first_candidates() {
    // The capped index stops at the cap (warning to stderr in
    // `index_workspace_capped`) instead of indexing past it.
    let root = fixture("indexed-cap");
    std::fs::write(root.join("a.tg"), "export fn a(x: Int) -> Int = x\n").expect("write a");
    std::fs::write(root.join("b.tg"), "export fn b(x: Int) -> Int = x\n").expect("write b");
    let mut server = Server::new();
    server.workspace_roots = vec![root.clone()];
    server.index_workspace_capped(1);
    assert_eq!(server.indexed.len(), 1, "cap keeps exactly one file");
    let _ = std::fs::remove_dir_all(&root);
  }

  #[test]
  fn roots_come_from_folders_then_root_uri_then_root_path() {
    let folders: Json = serde_json::json!({
      "workspaceFolders": [{"uri": "file:///a", "name": "a"}, {"uri": "file:///b", "name": "b"}, {"uri": "file:///a", "name": "dup"}],
      "rootUri": "file:///c",
    });
    assert_eq!(workspace_roots_from_initialize(&folders), vec![
      std::path::PathBuf::from("/a"),
      std::path::PathBuf::from("/b")
    ]);
    let root_uri: Json = serde_json::json!({"rootUri": "file:///c", "workspaceFolders": null});
    assert_eq!(workspace_roots_from_initialize(&root_uri), vec![
      std::path::PathBuf::from("/c")
    ]);
    let none: Json = serde_json::json!({"capabilities": {}});
    assert_eq!(workspace_roots_from_initialize(&none), []
      as [std::path::PathBuf; 0]);
    let untitled: Json = serde_json::json!({"rootUri": "untitled:Untitled-1"});
    assert_eq!(workspace_roots_from_initialize(&untitled), []
      as [std::path::PathBuf; 0]);
  }

  #[test]
  fn uri_path_round_trip_encodes_spaces() {
    let path = std::path::Path::new("/tmp/my ws/a.tg");
    let uri = path_to_uri(path);
    assert_eq!(uri, "file:///tmp/my%20ws/a.tg");
    assert_eq!(uri_to_fs_path(&uri), Some(path.to_path_buf()));
    assert_eq!(uri_to_fs_path("untitled:x"), None);
  }

  #[test]
  fn walk_skips_hidden_vendored_and_non_togi_entries() {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
      "sumu-lsp-walk-test-{}-{unique}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, "fn f() = 1\n").expect("write fixture");
    };
    for rel in [
      "main.tg",
      "src/lib.tgx",
      "notes.txt",
      ".git/hidden.tg",
      ".hidden.tg",
      "node_modules/pkg/dep.tg",
      "target/gen.tg",
    ] {
      write(rel);
    }
    let found = collect_workspace_paths(std::slice::from_ref(&root));
    let rels: Vec<String> = found
      .iter()
      .map(|path| {
        path
          .strip_prefix(&root)
          .expect("under root")
          .to_string_lossy()
          .replace('\\', "/")
      })
      .collect();
    assert_eq!(rels, ["main.tg", "src/lib.tgx"], "{rels:?}");
    let _ = std::fs::remove_dir_all(&root);
  }
}
