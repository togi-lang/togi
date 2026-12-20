use std::{
  path::{Path, PathBuf},
  process::ExitCode,
};

use crate::{
  json::{DiagSink, report_build_gate},
  paths::{common_ancestor, normalize_path},
  workspace::{load_package_dir, remove_stale_output, single_package, write_output},
};

/// Compile the file or package at `path`; see `togi build --help`.
pub fn build(path: &Path, out_dir: Option<&Path>, json: bool) -> ExitCode {
  if path.is_dir() {
    build_package_dir(path, out_dir, json)
  } else {
    build_single_file(path, out_dir, json)
  }
}

fn build_package_dir(dir: &Path, out_dir: Option<&Path>, json: bool) -> ExitCode {
  let loaded = match load_package_dir(dir, "build") {
    Ok(loaded) => loaded,
    Err(code) => return code,
  };
  let crate::workspace::LoadedPackage {
    db,
    package,
    files,
    file_ids,
  } = &loaded;
  let out_root = out_dir.map_or_else(|| dir.join("dist"), Path::to_path_buf);
  let mut sink = DiagSink::new(json);
  if report_build_gate(db, *package, files, file_ids, dir, &mut sink) {
    for disk in files {
      let rel_path = Path::new(&disk.rel);
      for stale in [
        out_root.join(rel_path.with_extension("js")),
        out_root.join(rel_path.with_extension("js.map")),
        out_root.join(rel_path.with_extension("jsx")),
        out_root.join(rel_path.with_extension("jsx.map")),
        out_root.join(rel_path.with_extension("d.ts")),
      ] {
        if let Err(error) = remove_stale_output(&stale) {
          eprintln!(
            "error: cannot remove stale output {}: {error}",
            stale.display()
          );
          return ExitCode::from(2);
        }
      }
    }
    sink.finish();
    return ExitCode::FAILURE;
  }
  for (disk, file) in files.iter().zip(file_ids.iter()) {
    let emitted = togi_codegen::emit_js(db, *package, *file);
    let ext = emitted.extension();
    let (Some(code), Some(source_map)) = (emitted.code, emitted.source_map) else {
      eprintln!(
        "error: internal error: emission produced no code for {}",
        disk.rel
      );
      return ExitCode::from(2);
    };
    let rel_path = Path::new(&disk.rel);
    let js_path = out_root.join(rel_path.with_extension(ext));
    if let Err(error) = write_output(&js_path, &code) {
      eprintln!("error: cannot write {}: {error}", js_path.display());
      return ExitCode::from(2);
    }
    let map_path = out_root.join(rel_path.with_extension(format!("{ext}.map")));
    if let Err(error) = write_output(&map_path, &source_map) {
      eprintln!("error: cannot write {}: {error}", map_path.display());
      return ExitCode::from(2);
    }
    // Remove stale opposite-extension outputs when switching between
    // `"jsx": "preserve"` (`.jsx`) and runtime lowering (`.js`).
    let other_ext = if ext == "jsx" { "js" } else { "jsx" };
    let _ = std::fs::remove_file(out_root.join(rel_path.with_extension(other_ext)));
    let _ =
      std::fs::remove_file(out_root.join(rel_path.with_extension(format!("{other_ext}.map"))));
    let Some(declarations) = togi_dts::emit_dts(db, *package, *file) else {
      eprintln!(
        "error: internal error: declaration emission produced nothing for {}",
        disk.rel
      );
      return ExitCode::from(2);
    };
    let dts_path = out_root.join(rel_path.with_extension("d.ts"));
    if let Err(error) = write_output(&dts_path, &declarations) {
      eprintln!("error: cannot write {}: {error}", dts_path.display());
      return ExitCode::from(2);
    }
  }
  sink.finish();
  ExitCode::SUCCESS
}

fn build_single_file(file: &Path, out_dir: Option<&Path>, json: bool) -> ExitCode {
  let (loaded, entry) = match single_package(file) {
    Ok(found) => found,
    Err(code) => return code,
  };
  let sorted_files = &loaded.files;
  let sorted_ids = &loaded.file_ids;
  let package = loaded.package;
  let db = &loaded.db;
  let rels: Vec<&str> = sorted_files.iter().map(|disk| disk.rel.as_str()).collect();
  let layout_dir = out_dir.map_or_else(
    // In place: every output sits beside its own source.
    || {
      file
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    },
    |out_dir| single_file_layout_dir(out_dir, &entry.dir, &rels),
  );
  let outputs: Vec<(PathBuf, PathBuf, PathBuf)> = rels
    .iter()
    .map(|rel| {
      let rel_path = Path::new(rel);
      (
        normalize_path(&layout_dir.join(rel_path.with_extension("js"))),
        normalize_path(&layout_dir.join(rel_path.with_extension("js.map"))),
        normalize_path(&layout_dir.join(rel_path.with_extension("d.ts"))),
      )
    })
    .collect();
  if let Some(out_dir) = out_dir {
    let out_root = normalize_path(out_dir);
    // `--out-dir .` normalizes to `.`, which no relative output path
    // starts with (`main.js`, not `./main.js`); the current directory
    // contains every output by construction.
    let is_current_dir = out_root == Path::new(".");
    if let Some((js_path, ..)) = outputs
      .iter()
      .find(|(js_path, ..)| !is_current_dir && !js_path.starts_with(&out_root))
    {
      eprintln!(
        "error: internal error: output {} is outside --out-dir {}",
        js_path.display(),
        out_dir.display()
      );
      return ExitCode::from(2);
    }
  }
  let mut sink = DiagSink::new(json);
  if report_build_gate(db, package, sorted_files, sorted_ids, &entry.dir, &mut sink) {
    for (js_path, map_path, dts_path) in &outputs {
      let jsx_path = js_path.with_extension("jsx");
      let jsx_map_path = js_path.with_extension("jsx.map");
      for stale in [js_path, map_path, &jsx_path, &jsx_map_path, dts_path] {
        if let Err(error) = remove_stale_output(stale) {
          eprintln!(
            "error: cannot remove stale output {}: {error}",
            stale.display()
          );
          return ExitCode::from(2);
        }
      }
    }
    sink.finish();
    return ExitCode::FAILURE;
  }
  for ((disk, file_id), (js_path, map_path, dts_path)) in
    sorted_files.iter().zip(sorted_ids).zip(&outputs)
  {
    if let Err(code) = write_emitted_file(
      db, package, *file_id, &disk.rel, js_path, map_path, dts_path,
    ) {
      return code;
    }
  }
  sink.finish();
  ExitCode::SUCCESS
}

/// Where the entry directory's outputs go under an explicit `--out-dir`.
///
/// Package-relative paths are relative to the entry's directory, so a
/// module the entry reaches through `../` has a path that leaves it, and
/// joining that onto `out_dir` would write outside the output directory.
/// The outputs instead mirror the sources from the deepest directory
/// that holds all of them: the entry directory's outputs move down by
/// its path below that directory, and every `../` stays inside
/// `out_dir`. With no module outside the entry directory this is
/// `out_dir` itself.
fn single_file_layout_dir(out_dir: &Path, entry_dir: &Path, rels: &[&str]) -> PathBuf {
  let sources: Vec<PathBuf> = rels
    .iter()
    .map(|rel| normalize_path(&entry_dir.join(rel)))
    .collect();
  let root = common_ancestor(&sources);
  entry_dir
    .strip_prefix(&root)
    .map_or_else(|_| out_dir.to_path_buf(), |below| out_dir.join(below))
}

fn write_emitted_file(
  db: &togi_db::Database,
  package: togi_db::Package,
  file_id: togi_db::SourceFile,
  rel: &str,
  js_path: &Path,
  _map_path: &Path,
  dts_path: &Path,
) -> Result<(), ExitCode> {
  let emitted = togi_codegen::emit_js(db, package, file_id);
  let ext = emitted.extension();
  let js_path_owned = js_path.with_extension(ext);
  let js_path = &js_path_owned;
  let map_path_owned = js_path.with_extension(format!("{ext}.map"));
  let map_path = &map_path_owned;
  let Some(code) = emitted.code else {
    eprintln!("error: internal error: emission produced no code for {rel}");
    return Err(ExitCode::from(2));
  };
  if let Err(error) = write_output(js_path, &code) {
    eprintln!("error: cannot write {}: {error}", js_path.display());
    return Err(ExitCode::from(2));
  }
  if let Some(source_map) = emitted.source_map
    && let Err(error) = write_output(map_path, &source_map)
  {
    eprintln!("error: cannot write {}: {error}", map_path.display());
    return Err(ExitCode::from(2));
  }
  // Remove stale opposite-extension outputs when switching between
  // `"jsx": "preserve"` (`.jsx`) and runtime lowering (`.js`).
  let other_ext = if ext == "jsx" { "js" } else { "jsx" };
  let _ = std::fs::remove_file(js_path.with_extension(other_ext));
  let _ = std::fs::remove_file(js_path.with_extension(format!("{other_ext}.map")));
  let Some(declarations) = togi_dts::emit_dts(db, package, file_id) else {
    eprintln!("error: internal error: declaration emission produced nothing for {rel}");
    return Err(ExitCode::from(2));
  };
  if let Err(error) = write_output(dts_path, &declarations) {
    eprintln!("error: cannot write {}: {error}", dts_path.display());
    return Err(ExitCode::from(2));
  }
  Ok(())
}
