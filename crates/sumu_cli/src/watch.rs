use std::{
  collections::{BTreeMap, hash_map::DefaultHasher},
  hash::Hasher,
  path::{Path, PathBuf},
  process::ExitCode,
  sync::mpsc::{Receiver, RecvTimeoutError, channel},
  time::{Duration, Instant, UNIX_EPOCH},
};

use notify::{Event, RecursiveMode, Watcher as _};
use togi_cli::build::build;
use togi_syntax::FileKind;

/// Poll interval for the fingerprint sweep: the loop always ticks on this
/// bound so missed/coalesced notify events are still caught, in every mode.
const POLL_INTERVAL: Duration = Duration::from_millis(200);

/// Quiet window after the first relevant event during which further events
/// are drained, so a multi-write save rebuilds once, not several times.
const DEBOUNCE: Duration = Duration::from_millis(200);

fn watch_root(path: &Path) -> PathBuf {
  if path.is_dir() {
    let src = path.join("src");
    if src.is_dir() {
      src
    } else {
      path.to_path_buf()
    }
  } else {
    path
      .parent()
      .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
  }
}

fn is_source_path(path: &Path) -> bool {
  path
    .extension()
    .and_then(|ext| ext.to_str())
    .is_some_and(|ext| FileKind::from_extension(ext).is_some())
}

fn is_relevant(event: &Event) -> bool {
  // Access and metadata-only events are excluded: the build itself reads
  // every source, and counting reads (or the atime updates they cause on
  // some backends) would rebuild forever. The old snapshot only tracked
  // length and mtime, so content, rename, create and remove events are
  // the relevant ones.
  let kind_relevant = match event.kind {
    notify::EventKind::Create(_) | notify::EventKind::Remove(_) => true,
    notify::EventKind::Modify(kind) => !matches!(kind, notify::event::ModifyKind::Metadata(_)),
    notify::EventKind::Access(_) | notify::EventKind::Any | notify::EventKind::Other => false,
  };
  kind_relevant && event.paths.iter().any(|p| is_source_path(p))
}

enum WaitOutcome {
  Relevant,
  TimedOut,
  Disconnected,
}

/// Block until an event touches a `.tg`/`.tgx` path or `timeout` elapses.
/// Events for other paths and notify-level errors are skipped, matching
/// the old tolerance for entries vanishing mid-scan.
fn wait_for_relevant(rx: &Receiver<notify::Result<Event>>, timeout: Duration) -> WaitOutcome {
  let deadline = Instant::now() + timeout;
  loop {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
      return WaitOutcome::TimedOut;
    }
    match rx.recv_timeout(remaining) {
      Ok(Ok(event)) if is_relevant(&event) => return WaitOutcome::Relevant,
      Ok(_) => {},
      Err(RecvTimeoutError::Timeout) => return WaitOutcome::TimedOut,
      Err(RecvTimeoutError::Disconnected) => return WaitOutcome::Disconnected,
    }
  }
}

/// One source file's content fingerprint: length, modification
/// time, and a hash of the contents. Length + mtime alone miss
/// same-length in-place overwrites landing within one mtime tick;
/// the hash alone would be enough, but the cheap fields keep the
/// common unchanged case readable in a pinch.
#[derive(Debug, PartialEq, Eq)]
struct FileFingerprint {
  len: u64,
  modified_ns: u128,
  hash: u64,
}

fn fingerprint_file(path: &Path) -> Option<FileFingerprint> {
  let metadata = std::fs::metadata(path).ok()?;
  if !metadata.is_file() {
    return None;
  }
  let contents = std::fs::read(path).ok()?;
  let mut hasher = DefaultHasher::new();
  hasher.write(&contents);
  let modified_ns = metadata
    .modified()
    .ok()
    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
    .map_or(0, |duration| duration.as_nanos());
  Some(FileFingerprint {
    len: metadata.len(),
    modified_ns,
    hash: hasher.finish(),
  })
}

/// Fingerprints of every source file under `root` (or `root` itself
/// when it is a file), keyed by path. Entries vanishing or becoming
/// unreadable mid-scan are skipped, matching the watch loop's
/// tolerance for editors caught mid-save.
fn source_fingerprint(root: &Path) -> BTreeMap<PathBuf, FileFingerprint> {
  let mut fingerprints = BTreeMap::new();
  collect_fingerprints(root, &mut fingerprints);
  fingerprints
}

/// Directory names never descended into, mirroring the LSP
/// workspace walk's vendored/build skips.
const SKIPPED_DIR_NAMES: &[&str] = &[".git", "node_modules", "target"];

fn collect_fingerprints(root: &Path, fingerprints: &mut BTreeMap<PathBuf, FileFingerprint>) {
  if root.is_file() {
    if is_source_path(root)
      && let Some(fingerprint) = fingerprint_file(root)
    {
      fingerprints.insert(root.to_path_buf(), fingerprint);
    }
    return;
  }
  // Iterative walk keyed on `DirEntry::file_type`, which does not
  // follow symlinks: a symlinked directory (including a cycle back
  // to an ancestor) is never descended into, and a symlinked file
  // is skipped rather than fingerprinted through its target.
  let mut stack = vec![root.to_path_buf()];
  while let Some(dir) = stack.pop() {
    let Ok(entries) = std::fs::read_dir(&dir) else {
      continue;
    };
    for entry in entries.flatten() {
      let Ok(file_type) = entry.file_type() else {
        continue;
      };
      if file_type.is_symlink() {
        continue;
      }
      let path = entry.path();
      if file_type.is_dir() {
        let skipped = path
          .file_name()
          .and_then(|name| name.to_str())
          .is_some_and(|name| SKIPPED_DIR_NAMES.contains(&name));
        if !skipped {
          stack.push(path);
        }
      } else if is_source_path(&path)
        && let Some(fingerprint) = fingerprint_file(&path)
      {
        fingerprints.insert(path, fingerprint);
      }
    }
  }
}

/// Drain every event arriving within `DEBOUNCE` of the first relevant one.
fn drain_events(rx: &Receiver<notify::Result<Event>>) {
  let deadline = Instant::now() + DEBOUNCE;
  loop {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
      return;
    }
    match rx.recv_timeout(remaining) {
      Ok(_) => {},
      Err(_) => return,
    }
  }
}

pub fn build_watch(
  path: &Path,
  out_dir: Option<&Path>,
  json: bool,
  max_cycles: Option<usize>,
) -> ExitCode {
  use std::io::Write as _;

  let root = watch_root(path);
  let label = if path.is_dir() {
    root.clone()
  } else {
    path.to_path_buf()
  };
  // Register the watch before the initial build so a change landing during
  // it is queued (as the old pre-build snapshot would have caught it on the
  // next poll) rather than missed.
  let (tx, rx) = channel::<notify::Result<Event>>();
  let mut watcher = match notify::recommended_watcher(tx) {
    Ok(watcher) => watcher,
    Err(error) => {
      eprintln!("error: failed to watch {}: {error}", label.display());
      return ExitCode::from(2);
    },
  };
  if let Err(error) = watcher.watch(&root, RecursiveMode::Recursive) {
    eprintln!("error: failed to watch {}: {error}", label.display());
    return ExitCode::from(2);
  }
  // Fingerprint before the initial build, so a change landing
  // during it differs from the baseline on the first tick.
  let mut baseline = source_fingerprint(&root);
  let mut last = build(path, out_dir, json);
  println!("watching {}...", label.display());
  let _ = std::io::stdout().flush();
  // `--max-cycles 0` means unlimited, matching the help text; `None`
  // (flag absent) is unlimited too. A cycle is one rebuild triggered by
  // a detected change, never an idle poll tick.
  let limit = max_cycles.filter(|&max| max != 0);
  let mut cycles = 0_usize;
  loop {
    // Always tick: notify events are the fast path, but the
    // per-tick fingerprint comparison is what catches in-place
    // overwrites the watcher coalesces or drops (e.g. a second
    // same-length rewrite a second after the first), including in
    // unlimited mode.
    match wait_for_relevant(&rx, POLL_INTERVAL) {
      WaitOutcome::Relevant => {
        drain_events(&rx);
      },
      WaitOutcome::TimedOut => {},
      WaitOutcome::Disconnected => break,
    }
    let current = source_fingerprint(&root);
    if current != baseline {
      // Baseline is the fingerprint as read for this build: a
      // change landing during the build then differs from it on
      // the next tick instead of being folded into the baseline.
      baseline = current;
      last = build(path, out_dir, json);
      println!("rebuilt {}...", label.display());
      let _ = std::io::stdout().flush();
      cycles += 1;
      if limit.is_some_and(|max| cycles >= max) {
        break;
      }
    }
  }
  last
}

#[cfg(test)]
mod tests {
  use super::source_fingerprint;

  #[test]
  #[cfg(unix)]
  fn fingerprint_skips_symlink_cycle_and_vendored_dirs() {
    // Regression: the recursive walk followed symlinks via
    // `path.is_dir()`, so a symlink cycle recursed until the stack
    // overflowed, and `.git`/`node_modules` were descended into.
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root =
      std::env::temp_dir().join(format!("sumu-watch-test-{}-{unique}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let write = |rel: &str| {
      let path = root.join(rel);
      std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
      std::fs::write(path, "fn f() = 1\n").expect("write fixture");
    };
    for rel in [
      "main.tg",
      "src/lib.tg",
      ".git/hidden.tg",
      "node_modules/pkg/dep.tg",
      "target/gen.tg",
    ] {
      write(rel);
    }
    std::os::unix::fs::symlink(&root, root.join("src/loop")).expect("symlink cycle");
    std::os::unix::fs::symlink(root.join("main.tg"), root.join("src/alias.tg"))
      .expect("symlink file");

    // Completing at all is the no-overflow/no-hang assertion.
    let found = source_fingerprint(&root);
    let rels: Vec<String> = found
      .keys()
      .filter_map(|path| path.strip_prefix(&root).ok())
      .map(|path| path.to_string_lossy().replace('\\', "/"))
      .collect();
    assert_eq!(rels, ["main.tg", "src/lib.tg"], "{rels:?}");

    let _ = std::fs::remove_dir_all(&root);
  }
}
