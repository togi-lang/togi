use std::{
  collections::{BTreeMap, BTreeSet, hash_map::DefaultHasher},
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

/// How often a tick forces a full content hash of every source file,
/// regardless of metadata. Between sweeps a file whose length and
/// mtime are unchanged since its baseline fingerprint is reused
/// without being read, so the common idle tick costs one `stat` per
/// file instead of a read + hash. The sweep bounds detection of a
/// same-length, same-mtime-tick in-place overwrite the notify backend
/// dropped (the 7c31ae3 case) to one period: 2s keeps that latency
/// close to the old per-tick detection while making full reads 1% of
/// ticks (10x the 200ms poll interval).
const FULL_SWEEP_INTERVAL: Duration = Duration::from_secs(2);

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
  /// Source paths named by the relevant event: these are hashed on
  /// the next sweep even if their metadata matches the baseline.
  Relevant(BTreeSet<PathBuf>),
  TimedOut,
  Disconnected,
}

/// The source paths a relevant event names (empty for irrelevant ones).
fn relevant_paths(event: &Event) -> BTreeSet<PathBuf> {
  if is_relevant(event) {
    event
      .paths
      .iter()
      .filter(|path| is_source_path(path))
      .cloned()
      .collect()
  } else {
    BTreeSet::new()
  }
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
      Ok(Ok(event)) if is_relevant(&event) => return WaitOutcome::Relevant(relevant_paths(&event)),
      Ok(_) => {},
      Err(RecvTimeoutError::Timeout) => return WaitOutcome::TimedOut,
      Err(RecvTimeoutError::Disconnected) => return WaitOutcome::Disconnected,
    }
  }
}

/// One source file's content fingerprint: length, modification
/// time, and a hash of the contents. Length + mtime alone miss
/// same-length in-place overwrites landing within one mtime tick;
/// the hash alone would be enough, but the cheap fields let an
/// unchanged file be recognised from `stat` alone (see
/// [`fingerprint_file`]) and keep that case readable in a pinch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileFingerprint {
  len: u64,
  modified_ns: u128,
  hash: u64,
}

/// Fingerprints one file, reusing `previous` without reading the
/// contents when its length and mtime still match and `force_hash`
/// is false. A full read + hash happens only for a new file, a
/// metadata-changed file, a notify-flagged file, or a periodic
/// full sweep (`force_hash` from either caller): the sweep is what
/// still catches a same-length overwrite within one mtime tick.
fn fingerprint_file(
  path: &Path,
  previous: Option<&FileFingerprint>,
  force_hash: bool,
) -> Option<FileFingerprint> {
  let metadata = std::fs::metadata(path).ok()?;
  if !metadata.is_file() {
    return None;
  }
  let modified_ns = metadata
    .modified()
    .ok()
    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
    .map_or(0, |duration| duration.as_nanos());
  if !force_hash
    && let Some(previous) = previous
    && previous.len == metadata.len()
    && previous.modified_ns == modified_ns
  {
    return Some(*previous);
  }
  let contents = std::fs::read(path).ok()?;
  let mut hasher = DefaultHasher::new();
  hasher.write(&contents);
  Some(FileFingerprint {
    len: metadata.len(),
    modified_ns,
    hash: hasher.finish(),
  })
}

/// Fingerprints of every source file under `root` (or `root` itself
/// when it is a file), keyed by path, hashing every file. Entries
/// vanishing or becoming unreadable mid-scan are skipped, matching
/// the watch loop's tolerance for editors caught mid-save.
fn source_fingerprint(root: &Path) -> BTreeMap<PathBuf, FileFingerprint> {
  source_fingerprint_inner(root, &BTreeMap::new(), &BTreeSet::new(), true)
}

/// Like [`source_fingerprint`] but metadata-first against `previous`:
/// a file is read + hashed only when it is new, its length/mtime
/// changed, notify flagged it (`flagged`), or `force_all` (the
/// periodic sweep) is set.
fn source_fingerprint_inner(
  root: &Path,
  previous: &BTreeMap<PathBuf, FileFingerprint>,
  flagged: &BTreeSet<PathBuf>,
  force_all: bool,
) -> BTreeMap<PathBuf, FileFingerprint> {
  let mut fingerprints = BTreeMap::new();
  collect_fingerprints(root, previous, flagged, force_all, &mut fingerprints);
  fingerprints
}

/// Directory names never descended into, mirroring the LSP
/// workspace walk's vendored/build skips.
const SKIPPED_DIR_NAMES: &[&str] = &[".git", "node_modules", "target"];

fn collect_fingerprints(
  root: &Path,
  previous: &BTreeMap<PathBuf, FileFingerprint>,
  flagged: &BTreeSet<PathBuf>,
  force_all: bool,
  fingerprints: &mut BTreeMap<PathBuf, FileFingerprint>,
) {
  if root.is_file() {
    if is_source_path(root)
      && let Some(fingerprint) = fingerprint_file(
        root,
        previous.get(root),
        force_all || flagged.contains(root),
      )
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
        && let Some(fingerprint) = fingerprint_file(
          &path,
          previous.get(&path),
          force_all || flagged.contains(&path),
        )
      {
        fingerprints.insert(path, fingerprint);
      }
    }
  }
}

/// Drain every event arriving within `DEBOUNCE` of the first relevant
/// one, returning the source paths those events named so the next
/// sweep hashes them even if their metadata matches the baseline.
fn drain_events(rx: &Receiver<notify::Result<Event>>) -> BTreeSet<PathBuf> {
  let mut flagged = BTreeSet::new();
  let deadline = Instant::now() + DEBOUNCE;
  loop {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
      return flagged;
    }
    match rx.recv_timeout(remaining) {
      Ok(Ok(event)) => flagged.extend(relevant_paths(&event)),
      Ok(_) => {},
      Err(_) => return flagged,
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
  // The initial baseline hashed every file; the first full sweep is
  // due one period after it.
  let mut next_full_sweep = Instant::now() + FULL_SWEEP_INTERVAL;
  loop {
    // Always tick: notify events are the fast path, but the
    // per-tick fingerprint comparison is what catches in-place
    // overwrites the watcher coalesces or drops (e.g. a second
    // same-length rewrite a second after the first), including in
    // unlimited mode. Most ticks are metadata-only (`stat` per
    // file); notify-flagged and metadata-changed files are hashed
    // immediately, and every file is re-hashed on the periodic
    // full sweep so a same-mtime-tick overwrite cannot hide
    // forever.
    let mut flagged = BTreeSet::new();
    match wait_for_relevant(&rx, POLL_INTERVAL) {
      WaitOutcome::Relevant(mut paths) => {
        flagged.append(&mut paths);
        flagged.extend(drain_events(&rx));
      },
      WaitOutcome::TimedOut => {},
      WaitOutcome::Disconnected => break,
    }
    let force_all = Instant::now() >= next_full_sweep;
    if force_all {
      next_full_sweep = Instant::now() + FULL_SWEEP_INTERVAL;
    }
    let current = source_fingerprint_inner(&root, &baseline, &flagged, force_all);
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
  use std::{collections::BTreeSet, time::UNIX_EPOCH};

  use super::{BTreeMap, fingerprint_file, source_fingerprint, source_fingerprint_inner};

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

  #[test]
  fn metadata_match_reuses_hash_but_forced_and_changed_paths_rehash() {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root =
      std::env::temp_dir().join(format!("sumu-watch-meta-{}-{unique}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("create fixture root");
    let path = root.join("main.tg");

    // Baseline for "console.log('v1')\n" (20 bytes).
    std::fs::write(&path, "console.log('v1')\n").expect("write v1");
    let v1 = fingerprint_file(&path, None, false).expect("fingerprint v1");

    // Same-length in-place overwrite with the exact metadata of v1
    // fabricated into the previous fingerprint: reuse is proven by
    // the stale v1 hash coming back without reading the file.
    std::fs::write(&path, "console.log('v2')\n").expect("write v2");
    let metadata = std::fs::metadata(&path).expect("metadata");
    let modified_ns = metadata
      .modified()
      .ok()
      .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
      .map_or(0, |duration| duration.as_nanos());
    let fabricated = super::FileFingerprint {
      len: metadata.len(),
      modified_ns,
      hash: v1.hash,
    };
    let reused = fingerprint_file(&path, Some(&fabricated), false).expect("reuse");
    assert_eq!(reused.hash, v1.hash, "metadata match must not re-read");
    // The periodic sweep (force_hash) and a metadata change both
    // re-read, so the same-mtime-tick overwrite is caught within
    // one sweep period.
    let forced = fingerprint_file(&path, Some(&fabricated), true).expect("forced");
    assert_ne!(forced.hash, v1.hash, "forced sweep must re-read");
    let stale_mtime = super::FileFingerprint {
      modified_ns: fabricated.modified_ns.wrapping_add(1),
      ..fabricated
    };
    let changed = fingerprint_file(&path, Some(&stale_mtime), false).expect("changed");
    assert_eq!(changed.hash, forced.hash, "metadata change must re-read");

    // Same through the sweep entry point, against a baseline holding
    // the stale v1 hash under v2's metadata: unflagged reuse keeps
    // it (the overwrite hides for now), while a notify flag or the
    // periodic full sweep surfaces the v2 hash within one period.
    let baseline = BTreeMap::from([(path.clone(), fabricated)]);
    let flagged = BTreeSet::from([path.clone()]);
    let swept = source_fingerprint_inner(&root, &baseline, &flagged, false);
    assert_eq!(swept[&path].hash, forced.hash, "flagged path re-reads");
    let unflagged = source_fingerprint_inner(&root, &baseline, &BTreeSet::new(), false);
    assert_eq!(unflagged[&path], fabricated, "unflagged match reuses");
    let forced_all = source_fingerprint_inner(&root, &baseline, &BTreeSet::new(), true);
    assert_eq!(forced_all[&path].hash, forced.hash, "full sweep re-reads");
    assert_ne!(forced_all[&path], fabricated);

    let _ = std::fs::remove_dir_all(&root);
  }
}
