//! Shared helpers for the Node-running codegen tests.
//!
//! Emitted modules with a general `ctl` handle import the driver
//! from `@togi-lang/std` (ADR-0016). [`link_std`] writes a minimal
//! package shim in the temp output directory whose `index.mjs`
//! re-exports `packages/std/src/ctl.ts` via a `file://` URL (outside
//! `node_modules/`, so Node's native TypeScript stripping loads the
//! current source directly without needing a prior `pnpm build`).

use std::{
  fs,
  path::{Path, PathBuf},
};

/// Makes `@togi-lang/std` resolvable from `dir` (the directory an
/// emitted module is written to and run from) by writing a minimal
/// `node_modules/@togi-lang/std` shim that re-exports
/// `packages/std/src/ctl.ts`.
pub fn link_std(dir: &Path) {
  let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
  let ctl = root
    .join("packages/std/src/ctl.ts")
    .canonicalize()
    .expect("packages/std/src/ctl.ts must exist in the workspace");
  let ctl_path = ctl
    .to_str()
    .expect("workspace path must be valid UTF-8")
    .replace('\\', "/");
  let url = if ctl_path.starts_with('/') {
    format!("file://{ctl_path}")
  } else {
    format!("file:///{ctl_path}")
  };
  let pkg = dir.join("node_modules/@togi-lang/std");
  fs::create_dir_all(&pkg).unwrap();
  fs::write(
    pkg.join("package.json"),
    "{\"type\":\"module\",\"exports\":\"./index.mjs\"}\n",
  )
  .unwrap();
  fs::write(pkg.join("index.mjs"), format!("export * from '{url}';\n")).unwrap();
}
