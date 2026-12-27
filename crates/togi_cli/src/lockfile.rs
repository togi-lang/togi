//! `togi.lock` pinning of `@togi` dependency inputs (ADR-0033).
//!
//! When a package's sources import bare packages installed in
//! `node_modules` whose resolved `.d.ts` carries an `@togi` interface
//! (ADR-0028), the resolved inputs are recorded in `togi.lock` next
//! to the nearest `package.json`: per dependency, its name, the
//! `version` from its own `package.json`, and per entrypoint the
//! SHA-256 of the `.d.ts` files the compiler actually reads for that
//! entrypoint (sorted by package-relative path; each file contributes
//! its relative path, a NUL separator, its bytes and a NUL separator).
//! Entrypoints are keyed `"."` for the package root and `"./<sub>"`
//! for subpaths. The format is JSON (version 2), keys sorted,
//! two-space indent:
//!
//! ```json
//! {
//!   "version": 2,
//!   "dependencies": {
//!     "dep-togi": {
//!       "version": "1.2.3",
//!       "entries": { ".": { "sha256": "…" }, "./sub": { "sha256": "…" } }
//!     }
//!   }
//! }
//! ```
//!
//! A successful build writes the lockfile when none exists; every
//! command that loads a package (`build`, `check`, `run`, `test`,
//! `verify`, `why`) verifies an existing lockfile and fails — naming every
//! drifted dependency/entrypoint (added, version or hash changed) —
//! when the inputs resolved in that invocation no longer match it.
//! Verification has subset semantics at entrypoint granularity: only
//! entrypoints resolved in the current invocation are compared, so a
//! single-file build or check inside a locked package never fails
//! over pins belonging to entrypoints (or files) it did not resolve.
//! An imported entrypoint this invocation could not resolve to a
//! `@togi` input (missing/unreadable `.d.ts`, or no `@togi` tags) is
//! drift when that dep/entrypoint is pinned — it is not the same as
//! an entrypoint this invocation never imported, which stays subset
//! (no drift). Imported plain deps with no pin for that entrypoint
//! stay unpinned.
//! Version 1 locks (one aggregate hash per dependency) are not read:
//! verification reports them as drift with an upgrade message and
//! exits 2; deleting the lockfile and rebuilding re-pins it as
//! version 2. There is no network or registry involved:
//! `node_modules` is the input.

use std::{
  collections::{BTreeMap, BTreeSet},
  fs,
  path::{Path, PathBuf},
  process::ExitCode,
};

use serde::{Deserialize, Serialize};

use crate::workspace::{absolute_normalized, item_specifier};

/// File name of the lockfile, written beside `package.json`.
const LOCKFILE_NAME: &str = "togi.lock";

/// The lockfile format version recorded under `version`. Version 2
/// pins hashes per entrypoint; version 1 pinned one aggregate hash
/// per dependency over only the current invocation's specifiers,
/// which made a root-only check of a root+subpath build look like
/// drift. V1 locks are rejected with an upgrade message (see the
/// module docs).
const LOCKFILE_VERSION: u32 = 2;

/// One pinned entrypoint of a dependency: the SHA-256 (lowercase
/// hex) of its resolved `@togi` `.d.ts` inputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct EntryPin {
  sha256: String,
}

/// One pinned dependency: its installed version (empty when its
/// `package.json` has none) and the per-entrypoint pins keyed by
/// entrypoint (`"."` for the root, `"./<sub>"` for subpaths).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LockEntry {
  version: String,
  entries: BTreeMap<String, EntryPin>,
}

/// The on-disk `togi.lock` shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Lockfile {
  version: u32,
  dependencies: BTreeMap<String, LockEntry>,
}

/// Verify an existing `togi.lock` against the `@togi` inputs this
/// invocation resolved. Nothing is written.
///
/// Verification has subset semantics at entrypoint granularity:
/// only entrypoints resolved in the current invocation are compared
/// against their pins (a resolved entrypoint that is unrecorded or
/// whose hash changed, or a dependency whose version changed,
/// drifts). Pins for dependencies/entrypoints this invocation did
/// not import are neither required nor treated as removed, so
/// checking one file of a locked package does not fail over another
/// file's dependencies or another entrypoint of the same dependency.
/// The exception is an entrypoint this invocation did import but
/// which no longer resolves to a `@togi` input: when that
/// dep/entrypoint is pinned, that is drift (see [`drift_lines`]).
///
/// # Errors
///
/// Returns exit code 2 (already reported on stderr) when the lockfile
/// is malformed or any resolved dependency drifted; a missing
/// lockfile, no `package.json` anchor, or no `@togi` deps pass.
pub fn verify_lockfile(
  db: &togi_db::Database,
  package: togi_db::Package,
  file_ids: &[togi_db::SourceFile],
) -> Result<(), ExitCode> {
  let Some((lock_path, resolved, unresolved)) = lock_context(db, package, file_ids) else {
    return Ok(());
  };
  if !lock_path.is_file() {
    return Ok(());
  }
  let recorded = match read_lockfile(&lock_path) {
    Ok(recorded) => recorded,
    Err(message) => {
      eprintln!("error: {message}");
      return Err(ExitCode::from(2));
    },
  };
  let drift = drift_lines(&recorded.dependencies, &resolved, &unresolved);
  if drift.is_empty() {
    return Ok(());
  }
  for line in drift {
    eprintln!("error: togi.lock drift: {line}");
  }
  eprintln!(
    "error: {} does not match the resolved @togi dependencies in node_modules; \
     if the change is intended, delete togi.lock and rebuild to re-pin",
    lock_path.display()
  );
  Err(ExitCode::from(2))
}

/// Record the resolved `@togi` inputs in `togi.lock` when none exists
/// yet. Called only after a build has emitted successfully.
///
/// # Errors
///
/// Returns exit code 2 (already reported) when the lockfile cannot be
/// serialized or written. An existing lockfile was already verified
/// by [`verify_lockfile`] and is left byte-identical.
pub fn record_lockfile(
  db: &togi_db::Database,
  package: togi_db::Package,
  file_ids: &[togi_db::SourceFile],
) -> Result<(), ExitCode> {
  let Some((lock_path, resolved, _unresolved)) = lock_context(db, package, file_ids) else {
    return Ok(());
  };
  if lock_path.exists() || resolved.is_empty() {
    return Ok(());
  }
  let lockfile = Lockfile {
    version: LOCKFILE_VERSION,
    dependencies: resolved,
  };
  let Ok(mut text) = serde_json::to_string_pretty(&lockfile) else {
    eprintln!("error: internal error: cannot serialize togi.lock");
    return Err(ExitCode::from(2));
  };
  text.push('\n');
  match crate::workspace::write_output(&lock_path, &text) {
    Ok(()) => Ok(()),
    Err(error) => {
      crate::report::print_error(format!("cannot write {}", lock_path.display()), error);
      Err(ExitCode::from(2))
    },
  }
}

/// The lockfile path and the currently resolved `@togi` inputs, or
/// `None` when there is no `package.json` anchor (the lockfile lives
/// beside the nearest one at or above the package root) to pin to.
fn lock_context(
  db: &togi_db::Database,
  package: togi_db::Package,
  file_ids: &[togi_db::SourceFile],
) -> Option<(PathBuf, BTreeMap<String, LockEntry>, UnresolvedImports)> {
  let root = package.root(db);
  if root.is_empty() {
    return None;
  }
  let base = Path::new(root);
  let lock_dir = base
    .ancestors()
    .find(|dir| dir.join("package.json").is_file())?;
  let (resolved, unresolved) = resolve_togi_deps(db, file_ids, base);
  let lock_path = absolute_normalized(&lock_dir.join(LOCKFILE_NAME));
  Some((lock_path, resolved, unresolved))
}

/// Bare specifiers imported by this invocation that no longer yield
/// a `@togi` input, as `(package name, entrypoint key)` pairs.
/// Distinguishing these from entrypoints this invocation never
/// imported is what keeps subset semantics (§[`drift_lines`]) from
/// silently swallowing a deleted or untagged `.d.ts`.
type UnresolvedImports = BTreeSet<(String, String)>;

/// One human-readable line per difference between the recorded pins
/// and the entrypoints resolved in this invocation, naming the
/// dependency (and the entrypoint for entry-level drift). Subset
/// semantics at entrypoint granularity: only resolved entrypoints
/// are compared — a pin whose dependency/entrypoint this invocation
/// did not import is not drift (it may belong to a file outside a
/// single-file build or check), while a resolved entrypoint that is
/// unrecorded or whose hash changed is drift. A version change is
/// reported once per dependency and supersedes its entry lines.
///
/// `unresolved` is the middle case §subset must not swallow: this
/// invocation imported the entrypoint, but it no longer resolves to
/// a `@togi` input. That is drift only when the dep/entrypoint is
/// pinned; an imported plain dep with no pin for that entrypoint
/// stays unpinned.
fn drift_lines(
  recorded: &BTreeMap<String, LockEntry>,
  resolved: &BTreeMap<String, LockEntry>,
  unresolved: &UnresolvedImports,
) -> Vec<String> {
  let mut lines = Vec::new();
  for (name, got) in resolved {
    let Some(want) = recorded.get(name) else {
      lines.push(format!(
        "dependency `{name}` resolves from node_modules but is not recorded in togi.lock"
      ));
      continue;
    };
    if got.version != want.version {
      lines.push(format!(
        "dependency `{name}` drifted: togi.lock records version {}, \
         node_modules now resolves version {}",
        want.version, got.version
      ));
      continue;
    }
    for (entry, got_pin) in &got.entries {
      match want.entries.get(entry) {
        None => lines.push(format!(
          "dependency `{name}` entrypoint `{entry}` resolves from node_modules \
           but is not recorded in togi.lock"
        )),
        Some(want_pin) if got_pin != want_pin => lines.push(format!(
          "dependency `{name}` entrypoint `{entry}` drifted: togi.lock records \
           sha256 {}, node_modules now resolves sha256 {}",
          want_pin.sha256, got_pin.sha256
        )),
        Some(_) => {},
      }
    }
  }
  for (name, entry) in unresolved {
    if resolved
      .get(name)
      .is_some_and(|got| got.entries.contains_key(entry))
    {
      continue;
    }
    if recorded
      .get(name)
      .is_some_and(|want| want.entries.contains_key(entry))
    {
      lines.push(format!(
        "dependency `{name}` entrypoint `{entry}` is imported but no longer \
         resolves to a @togi input in node_modules"
      ));
    }
  }
  lines
}

fn read_lockfile(path: &Path) -> Result<Lockfile, String> {
  let text =
    fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
  // Peek at `version` before deserializing the v2 shape: a v1 lock
  // carries a different per-dependency shape, and must be reported
  // as an upgradable version mismatch rather than malformed JSON.
  let value: serde_json::Value = serde_json::from_str(&text)
    .map_err(|error| format!("{} is malformed: {error}", path.display()))?;
  let Some(version) = value.get("version").and_then(serde_json::Value::as_u64) else {
    return Err(format!(
      "{} is malformed: missing or invalid lockfile version",
      path.display()
    ));
  };
  if version != u64::from(LOCKFILE_VERSION) {
    let upgrade = if version == 1 {
      "; delete togi.lock and rebuild to re-pin it as version 2"
    } else {
      ""
    };
    return Err(format!(
      "{} has unsupported lockfile version {version} (this togi reads version \
       {LOCKFILE_VERSION}){upgrade}",
      path.display()
    ));
  }
  let parsed: Lockfile = serde_json::from_value(value)
    .map_err(|error| format!("{} is malformed: {error}", path.display()))?;
  Ok(parsed)
}

/// Package name -> (version, entrypoint -> (package-relative
/// `.d.ts` path -> bytes)) while resolving.
type ByPackage = BTreeMap<String, (String, BTreeMap<String, BTreeMap<String, Vec<u8>>>)>;

/// Resolve every bare specifier the package imports to the `@togi`
/// `.d.ts` inputs the compiler reads for it, keyed by package name,
/// alongside the imported `(package, entrypoint)` pairs that no
/// longer yield a `@togi` input. The latter are not `@togi` inputs
/// (the same leniency the compiler itself applies when recording a
/// fresh lock), but [`drift_lines`] needs them to distinguish
/// "imported but tampered/missing" from "never imported".
fn resolve_togi_deps(
  db: &togi_db::Database,
  file_ids: &[togi_db::SourceFile],
  root: &Path,
) -> (BTreeMap<String, LockEntry>, UnresolvedImports) {
  let mut specifiers: BTreeSet<String> = BTreeSet::new();
  for file in file_ids {
    let tree = togi_hir::module_item_tree(db, *file);
    for item in &tree.items {
      if let Some(source) = item_specifier(item) {
        specifiers.insert(source.to_owned());
      }
    }
  }
  // package name -> (version, entrypoint -> (package-relative
  // .d.ts path -> bytes)). Hashing is per entrypoint: a root-only
  // invocation must match the root pin of a root+subpath build.
  let mut by_package: ByPackage = BTreeMap::new();
  let mut unresolved: UnresolvedImports = BTreeSet::new();
  for specifier in &specifiers {
    let Some((pkg, sub)) = togi_types::pkg_interface::split_bare(specifier) else {
      continue;
    };
    let entrypoint = entrypoint_key(&sub);
    let Some(pkg_dir) = find_pkg_dir(root, &pkg) else {
      unresolved.insert((pkg, entrypoint));
      continue;
    };
    let pkg_json = fs::read_to_string(pkg_dir.join("package.json"))
      .ok()
      .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    let version = pkg_json
      .as_ref()
      .and_then(|json| json.get("version"))
      .and_then(serde_json::Value::as_str)
      .unwrap_or_default()
      .to_owned();
    let Some(dts) = togi_types::pkg_interface::resolved_dts_in(&pkg_dir, pkg_json.as_ref(), &sub)
    else {
      unresolved.insert((pkg, entrypoint));
      continue;
    };
    let Ok(bytes) = fs::read(&dts) else {
      unresolved.insert((pkg, entrypoint));
      continue;
    };
    if !carries_togi_interface(&bytes) {
      unresolved.insert((pkg, entrypoint));
      continue;
    }
    let rel = dts
      .strip_prefix(&pkg_dir)
      .unwrap_or(&dts)
      .to_string_lossy()
      .replace('\\', "/");
    by_package
      .entry(pkg)
      .or_insert_with(|| (version, BTreeMap::new()))
      .1
      .entry(entrypoint)
      .or_default()
      .insert(rel, bytes);
  }
  let mut out = BTreeMap::new();
  for (name, (version, entry_groups)) in by_package {
    let mut entries = BTreeMap::new();
    for (entrypoint, files) in entry_groups {
      let mut hasher = Sha256::new();
      for (rel, bytes) in &files {
        hasher.update(rel.as_bytes());
        hasher.update(&[0]);
        hasher.update(bytes);
        hasher.update(&[0]);
      }
      entries.insert(entrypoint, EntryPin {
        sha256: hasher.finish_hex(),
      });
    }
    out.insert(name, LockEntry { version, entries });
  }
  (out, unresolved)
}

/// The lockfile key for a resolved subpath: `"."` for the package
/// root, `"./<sub>"` otherwise (the `exports` key spelling).
fn entrypoint_key(sub: &str) -> String {
  if sub.is_empty() {
    ".".to_owned()
  } else {
    format!("./{sub}")
  }
}

/// Whether a `.d.ts` carries an `@togi` interface (ADR-0028): the
/// `@togi-interface` header or a declaration `@togi` tag.
fn carries_togi_interface(bytes: &[u8]) -> bool {
  let text = String::from_utf8_lossy(bytes);
  text.contains("@togi-interface")
    || [
      "@togi fn",
      "@togi struct",
      "@togi enum",
      "@togi effect",
      "@togi type",
    ]
    .iter()
    .any(|tag| text.contains(tag))
}

fn find_pkg_dir(root: &Path, pkg: &str) -> Option<PathBuf> {
  for anc in root.ancestors() {
    let cand = anc.join("node_modules").join(pkg);
    if cand.join("package.json").is_file() || cand.is_dir() {
      return Some(cand);
    }
  }
  None
}

/// A small self-contained SHA-256 (FIPS 180-4): the lockfile needs a
/// stable content hash and no workspace crate provides one, so this
/// avoids a new dependency for ~60 lines.
struct Sha256 {
  state: [u32; 8],
  buffer: Vec<u8>,
  total_len: u64,
}

const SHA256_K: [u32; 64] = [
  0x428a_2f98,
  0x7137_4491,
  0xb5c0_fbcf,
  0xe9b5_dba5,
  0x3956_c25b,
  0x59f1_11f1,
  0x923f_82a4,
  0xab1c_5ed5,
  0xd807_aa98,
  0x1283_5b01,
  0x2431_85be,
  0x550c_7dc3,
  0x72be_5d74,
  0x80de_b1fe,
  0x9bdc_06a7,
  0xc19b_f174,
  0xe49b_69c1,
  0xefbe_4786,
  0x0fc1_9dc6,
  0x240c_a1cc,
  0x2de9_2c6f,
  0x4a74_84aa,
  0x5cb0_a9dc,
  0x76f9_88da,
  0x983e_5152,
  0xa831_c66d,
  0xb003_27c8,
  0xbf59_7fc7,
  0xc6e0_0bf3,
  0xd5a7_9147,
  0x06ca_6351,
  0x1429_2967,
  0x27b7_0a85,
  0x2e1b_2138,
  0x4d2c_6dfc,
  0x5338_0d13,
  0x650a_7354,
  0x766a_0abb,
  0x81c2_c92e,
  0x9272_2c85,
  0xa2bf_e8a1,
  0xa81a_664b,
  0xc24b_8b70,
  0xc76c_51a3,
  0xd192_e819,
  0xd699_0624,
  0xf40e_3585,
  0x106a_a070,
  0x19a4_c116,
  0x1e37_6c08,
  0x2748_774c,
  0x34b0_bcb5,
  0x391c_0cb3,
  0x4ed8_aa4a,
  0x5b9c_ca4f,
  0x682e_6ff3,
  0x748f_82ee,
  0x78a5_636f,
  0x84c8_7814,
  0x8cc7_0208,
  0x90be_fffa,
  0xa450_6ceb,
  0xbef9_a3f7,
  0xc671_78f2,
];

impl Sha256 {
  const fn new() -> Self {
    Self {
      state: [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
      ],
      buffer: Vec::new(),
      total_len: 0,
    }
  }

  fn update(&mut self, mut data: &[u8]) {
    self.total_len = self.total_len.wrapping_add(data.len() as u64);
    if !self.buffer.is_empty() {
      let take = (64 - self.buffer.len()).min(data.len());
      self.buffer.extend_from_slice(&data[.. take]);
      data = &data[take ..];
      if self.buffer.len() == 64 {
        let block = std::mem::take(&mut self.buffer);
        self.compress(&block);
      }
    }
    while data.len() >= 64 {
      self.compress(&data[.. 64]);
      data = &data[64 ..];
    }
    self.buffer.extend_from_slice(data);
  }

  fn finish_hex(mut self) -> String {
    let bit_len = self.total_len.wrapping_mul(8);
    self.update(&[0x80]);
    while self.buffer.len() != 56 {
      self.update(&[0]);
    }
    self.update(&bit_len.to_be_bytes());
    let mut out = String::with_capacity(64);
    for word in self.state {
      use std::fmt::Write as _;
      let _ = write!(out, "{word:08x}");
    }
    out
  }

  #[allow(
    clippy::many_single_char_names,
    reason = "the SHA-256 working variables are conventionally a..h"
  )]
  fn compress(&mut self, block: &[u8]) {
    let mut w = [0_u32; 64];
    for i in 0 .. 16 {
      w[i] = u32::from_be_bytes([
        block[i * 4],
        block[i * 4 + 1],
        block[i * 4 + 2],
        block[i * 4 + 3],
      ]);
    }
    for i in 16 .. 64 {
      let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
      let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
      w[i] = w[i - 16]
        .wrapping_add(s0)
        .wrapping_add(w[i - 7])
        .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
    for i in 0 .. 64 {
      let sum1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
      let ch = (e & f) ^ ((!e) & g);
      let temp1 = h
        .wrapping_add(sum1)
        .wrapping_add(ch)
        .wrapping_add(SHA256_K[i])
        .wrapping_add(w[i]);
      let sum0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
      let maj = (a & b) ^ (a & c) ^ (b & c);
      let temp2 = sum0.wrapping_add(maj);
      h = g;
      g = f;
      f = e;
      e = d.wrapping_add(temp1);
      d = c;
      c = b;
      b = a;
      a = temp1.wrapping_add(temp2);
    }
    for (slot, value) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
      *slot = slot.wrapping_add(value);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::{
    EntryPin,
    LOCKFILE_VERSION,
    LockEntry,
    Lockfile,
    Sha256,
    UnresolvedImports,
    drift_lines,
  };

  fn pin(sha256: &str) -> EntryPin {
    EntryPin {
      sha256: sha256.to_owned(),
    }
  }

  fn lock_entry(version: &str, entries: &[(&str, &str)]) -> LockEntry {
    LockEntry {
      version: version.to_owned(),
      entries: entries
        .iter()
        .map(|(entry, sha256)| ((*entry).to_owned(), pin(sha256)))
        .collect(),
    }
  }

  fn hash(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finish_hex()
  }

  #[test]
  fn sha256_matches_fips_vectors() {
    assert_eq!(
      hash(b""),
      "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
      hash(b"abc"),
      "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    // 56 bytes: exercises the two-block padding path.
    assert_eq!(
      hash(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
      "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    // Split updates hash identically to one update.
    let mut hasher = Sha256::new();
    hasher.update(b"ab");
    hasher.update(b"c".repeat(100).as_slice());
    let mut whole = Sha256::new();
    let mut data = b"ab".to_vec();
    data.extend(b"c".repeat(100));
    whole.update(&data);
    assert_eq!(hasher.finish_hex(), whole.finish_hex());
  }

  #[test]
  fn drift_names_changed_and_added_resolved_deps_only() {
    let recorded: std::collections::BTreeMap<String, LockEntry> = [
      (
        "changed".to_owned(),
        lock_entry("1.0.0", &[(".", "aaaa"), ("./sub", "aaaa")]),
      ),
      (
        "unresolved".to_owned(),
        lock_entry("2.0.0", &[(".", "bbbb")]),
      ),
      ("kept".to_owned(), lock_entry("3.0.0", &[(".", "cccc")])),
      (
        "multi".to_owned(),
        lock_entry("4.0.0", &[(".", "dddd"), ("./sub", "eeee")]),
      ),
    ]
    .into_iter()
    .collect();
    let mut resolved = recorded.clone();
    // Only the `./sub` entrypoint of `changed` drifted; its root pin
    // still matches, so exactly one line names dep + entrypoint.
    resolved.insert(
      "changed".to_owned(),
      lock_entry("1.0.0", &[(".", "aaaa"), ("./sub", "ffff")]),
    );
    // A pin this invocation did not resolve (e.g. a single-file
    // check of a file outside this dependency's closure) is not
    // drift: subset semantics neither require nor remove it.
    resolved.remove("unresolved");
    // Root-only resolution of `multi` (its `./sub` pin unresolved
    // this invocation) is not drift either: subset semantics apply
    // per entrypoint, not per dependency aggregate.
    if let Some(multi) = resolved.get_mut("multi") {
      multi.entries.remove("./sub");
    }
    resolved.insert("added".to_owned(), lock_entry("0.1.0", &[(".", "9999")]));
    let no_unresolved = UnresolvedImports::new();
    let lines = drift_lines(&recorded, &resolved, &no_unresolved);
    assert_eq!(lines.len(), 2, "kept/multi-root must not drift: {lines:?}");
    assert!(
      lines
        .iter()
        .any(|l| l.contains("`changed`") && l.contains("`./sub`")),
      "changed subpath entry must be named with its entrypoint: {lines:?}"
    );
    assert!(lines.iter().any(|l| l.contains("`added`")), "{lines:?}");
    assert!(
      !lines.iter().any(|l| l.contains("`unresolved`")),
      "unresolved pin must not drift: {lines:?}"
    );
    assert!(
      !lines.iter().any(|l| l.contains("`multi`")),
      "unresolved entrypoint of a resolved dep must not drift: {lines:?}"
    );
    assert_eq!(
      drift_lines(&recorded, &recorded, &no_unresolved),
      Vec::<String>::new()
    );
    assert_eq!(
      drift_lines(
        &recorded,
        &std::collections::BTreeMap::new(),
        &no_unresolved
      ),
      Vec::<String>::new(),
      "resolving nothing (and importing nothing) drifts nothing"
    );
    // A version change is one dep-level line, even if hashes moved too.
    let mut bumped = recorded.clone();
    bumped.insert("kept".to_owned(), lock_entry("3.0.1", &[(".", "0000")]));
    let lines = drift_lines(&recorded, &bumped, &no_unresolved);
    assert_eq!(lines.len(), 1, "version drift is one line: {lines:?}");
    assert!(lines[0].contains("`kept`"), "{lines:?}");
    // A resolved entrypoint with no recorded pin drifts by entrypoint.
    let mut extra = recorded.clone();
    if let Some(kept) = extra.get_mut("kept") {
      kept.entries.insert("./extra".to_owned(), pin("7777"));
    }
    let lines = drift_lines(&recorded, &extra, &no_unresolved);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
      lines[0].contains("`kept`") && lines[0].contains("`./extra`"),
      "{lines:?}"
    );
  }

  #[test]
  fn drift_names_imported_deps_that_no_longer_resolve_to_togi_inputs() {
    let recorded: std::collections::BTreeMap<String, LockEntry> = [
      (
        "dep-togi".to_owned(),
        lock_entry("1.2.3", &[(".", "aaaa"), ("./sub", "bbbb")]),
      ),
      ("kept".to_owned(), lock_entry("3.0.0", &[(".", "cccc")])),
    ]
    .into_iter()
    .collect();
    // Imported this invocation but no longer a @togi input, and
    // pinned: drift naming dep + entrypoint.
    let unresolved: UnresolvedImports =
      std::iter::once(("dep-togi".to_owned(), "./sub".to_owned())).collect();
    let lines = drift_lines(&recorded, &std::collections::BTreeMap::new(), &unresolved);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
      lines[0].contains("`dep-togi`") && lines[0].contains("`./sub`"),
      "{lines:?}"
    );
    // Imported plain dep with no lock entry: stays unpinned.
    let plain: UnresolvedImports = std::iter::once(("plain".to_owned(), ".".to_owned())).collect();
    assert_eq!(
      drift_lines(&recorded, &std::collections::BTreeMap::new(), &plain),
      Vec::<String>::new(),
      "an unpinned imported dep must not drift"
    );
    // Pinned dep, but an entrypoint that is not pinned: unpinned.
    let unpinned_entry: UnresolvedImports =
      std::iter::once(("kept".to_owned(), "./extra".to_owned())).collect();
    assert_eq!(
      drift_lines(
        &recorded,
        &std::collections::BTreeMap::new(),
        &unpinned_entry
      ),
      Vec::<String>::new(),
      "an imported entrypoint with no pin must not drift"
    );
    // Not imported at all: subset semantics, no drift even though
    // the pin exists and nothing resolved.
    assert_eq!(
      drift_lines(
        &recorded,
        &std::collections::BTreeMap::new(),
        &UnresolvedImports::new()
      ),
      Vec::<String>::new()
    );
  }

  #[test]
  fn lockfile_round_trips_through_json() {
    let lockfile = Lockfile {
      version: LOCKFILE_VERSION,
      dependencies: std::iter::once((
        "dep-togi".to_owned(),
        lock_entry("1.2.3", &[(".", "abc123"), ("./sub", "def456")]),
      ))
      .collect(),
    };
    let text = serde_json::to_string_pretty(&lockfile).unwrap();
    let parsed: Lockfile = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed, lockfile);
    assert!(
      text.contains("\"./sub\""),
      "entries keyed by entrypoint:\n{text}"
    );
  }
}
