use std::{
  collections::BTreeMap,
  path::{Path, PathBuf},
  process::ExitCode,
};

use crate::{
  json::{DiagSink, report_build_gate},
  ownership::{is_togi_output, manifest_text},
  paths::{normalize_path, output_layout_prefix},
  workspace::{
    check_output_below,
    load_package_dir,
    package_type_for_path,
    remove_stale_output_below,
    single_package,
    write_output_below,
  },
};

/// Compile the file or package at `path`; see `togi build --help`.
pub fn build(path: &Path, out_dir: Option<&Path>, json: bool) -> ExitCode {
  if path.is_dir() {
    if let Some(out_dir) = out_dir
      && out_dir_holds_package(out_dir, path)
    {
      eprintln!(
        "error: --out-dir {} contains the package directory {}: the emitted package.json would \
         replace a source package.json",
        out_dir.display(),
        path.display()
      );
      return ExitCode::from(2);
    }
    build_package_dir(path, out_dir, json)
  } else {
    build_single_file(path, out_dir, json)
  }
}

/// Report inputs that differ only by `.tg`/`.tgx` extension.
///
/// Both emit `<stem>.d.ts`, outside JSX preserve they also emit the
/// same `<stem>.js`, and in preserve mode the stale opposite-extension
/// cleanup would delete the sibling's output, so one module silently
/// overwrites the other. Naming the collision (rather than renaming
/// outputs) keeps the documented output layout. Returns whether any
/// collision was reported.
fn report_output_stem_collisions(rels: &[&str], out_root: &Path) -> bool {
  let mut by_stem: BTreeMap<String, Vec<&str>> = BTreeMap::new();
  for rel in rels {
    let stem = Path::new(rel)
      .with_extension("")
      .to_string_lossy()
      .replace('\\', "/");
    by_stem.entry(stem).or_default().push(rel);
  }
  let mut reported = false;
  for (stem, inputs) in by_stem.into_iter().filter(|(_, inputs)| inputs.len() > 1) {
    reported = true;
    eprintln!(
      "error: output stem collision: {} share one output stem: both would write {} \
       (and the same .js output outside JSX-preserve mode); rename one file so each \
       module has its own stem",
      inputs.join(", "),
      out_root.join(format!("{stem}.d.ts")).display()
    );
  }
  reported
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
  let guard = package_guard_root(dir, out_dir);
  let rels: Vec<&str> = files.iter().map(|disk| disk.rel.as_str()).collect();
  if report_output_stem_collisions(&rels, &out_root) {
    return ExitCode::from(2);
  }
  let mut sink = DiagSink::new(json);
  if report_build_gate(db, *package, files, file_ids, dir, &mut sink) {
    if let Err(code) = remove_stale_package_outputs(guard, &out_root, files) {
      return code;
    }
    sink.finish();
    return ExitCode::FAILURE;
  }
  let mut effectful_modules: Vec<String> = Vec::new();
  let mut modules = Vec::with_capacity(files.len());
  for (disk, file) in files.iter().zip(file_ids.iter()) {
    let js_path = out_root.join(Path::new(&disk.rel).with_extension("js"));
    let module = match emit_module(db, *package, *file, &disk.rel, &js_path) {
      Ok(module) => module,
      Err(code) => return code,
    };
    if togi_codegen::module_has_effectful_top_level(db, *package, *file) {
      effectful_modules.push(format!(
        "./{}",
        Path::new(&disk.rel)
          .with_extension(module.ext)
          .to_string_lossy()
          .replace('\\', "/")
      ));
    }
    modules.push(module);
  }
  let manifest = OutputFile {
    path: out_root.join("package.json"),
    text: side_effects_manifest(
      &effectful_modules,
      files.len(),
      package_type_for_path(dir).as_deref(),
    ),
  };
  if let Err(code) = write_outputs(Some(guard), &modules, Some(&manifest)) {
    return code;
  }
  if let Err(code) = crate::lockfile::record_lockfile(db, *package, file_ids) {
    return code;
  }
  sink.finish();
  ExitCode::SUCCESS
}

/// Whether the package directory is `out_root` itself or lies inside it.
///
/// A package build writes its own `package.json` (the computed
/// `sideEffects`) at the top of the output directory, and a failed
/// build removes that file as stale output. With the package inside
/// the output directory that path is a source manifest: the package's
/// own for `--out-dir .`, an enclosing workspace's for `--out-dir ..`.
/// Both sides are resolved first, so a relative or symlinked spelling
/// of the same directory is recognized. An output directory that does
/// not exist yet cannot hold the package.
fn out_dir_holds_package(out_root: &Path, package_dir: &Path) -> bool {
  let (Ok(out_root), Ok(package_dir)) = (out_root.canonicalize(), package_dir.canonicalize())
  else {
    return false;
  };
  package_dir.starts_with(out_root)
}

/// The emitted `package.json` carrying the computed `sideEffects`
/// (ADR-0016).
///
/// `false` when no module runs effectful top-level code, `true` when
/// every module does, else the list of modules that do (relative to the
/// output directory).
///
/// `declared_type` is the source package's declared `"type"`. The
/// emitted manifest shadows it inside the output directory, so a
/// declared type is carried over as `"type":"module"`: emitted code
/// is always ESM, and a typeless or `"commonjs"` manifest makes Node
/// parse the `.js` outputs as `CommonJS` (`export` is a `SyntaxError`
/// under `--no-experimental-detect-module`). For the same reason a
/// declared `"commonjs"` is overridden to `"module"` rather than
/// inherited verbatim or omitted — both leave the outputs unrunnable
/// as emitted. With no declared type the manifest is unchanged
/// (today's typeless shape).
fn side_effects_manifest(
  effectful_modules: &[String],
  total_modules: usize,
  declared_type: Option<&str>,
) -> String {
  let side_effects = if effectful_modules.is_empty() {
    serde_json::Value::Bool(false)
  } else if effectful_modules.len() == total_modules {
    serde_json::Value::Bool(true)
  } else {
    serde_json::Value::from(effectful_modules)
  };
  manifest_text(
    matches!(declared_type, Some("module" | "commonjs")),
    &side_effects,
  )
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
    |out_dir| out_dir.join(output_layout_prefix(&entry.dir, rels.iter().copied())),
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
  if report_output_stem_collisions(&rels, &layout_dir) {
    return ExitCode::from(2);
  }
  let guard_dir = out_dir.map(normalize_path);
  let guard = guard_dir.as_deref();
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
        if let Err(error) = remove_stale_output_below(guard_root(guard, stale), stale) {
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
  let mut modules = Vec::with_capacity(sorted_files.len());
  for ((disk, file_id), (js_path, ..)) in sorted_files.iter().zip(sorted_ids).zip(&outputs) {
    match emit_module(db, package, *file_id, &disk.rel, js_path) {
      Ok(module) => modules.push(module),
      Err(code) => return code,
    }
  }
  if let Err(code) = write_outputs(guard, &modules, None) {
    return code;
  }
  if let Err(code) = crate::lockfile::record_lockfile(db, package, sorted_ids) {
    return code;
  }
  sink.finish();
  ExitCode::SUCCESS
}

/// Remove what an earlier successful build of these files left behind.
fn remove_stale_package_outputs(
  guard: &Path,
  out_root: &Path,
  files: &[crate::workspace::DiskFile],
) -> Result<(), ExitCode> {
  let mut stale_outputs = vec![out_root.join("package.json")];
  for disk in files {
    let rel_path = Path::new(&disk.rel);
    for ext in ["js", "js.map", "jsx", "jsx.map", "d.ts"] {
      stale_outputs.push(out_root.join(rel_path.with_extension(ext)));
    }
  }
  for stale in stale_outputs {
    if let Err(error) = remove_stale_output_below(guard, &stale) {
      eprintln!(
        "error: cannot remove stale output {}: {error}",
        stale.display()
      );
      return Err(ExitCode::from(2));
    }
  }
  Ok(())
}

/// The directory below which a package build refuses symbolic links.
///
/// An explicit `--out-dir` is the caller's choice and may itself be a
/// link; the default `dist` belongs to the package and may not.
fn package_guard_root<'a>(dir: &'a Path, out_dir: Option<&'a Path>) -> &'a Path {
  out_dir.unwrap_or(dir)
}

/// The directory below which a single-file build refuses symbolic
/// links for `output`.
///
/// That is the explicit `--out-dir`, else (in place) the directory
/// `output` sits in, which leaves only the file itself to check.
fn guard_root<'a>(guard: Option<&'a Path>, output: &'a Path) -> &'a Path {
  guard.or_else(|| output.parent()).unwrap_or(output)
}

struct OutputFile {
  path: PathBuf,
  text: String,
}

/// One module's emitted files, not written yet.
struct EmittedModule {
  /// `js`, or `jsx` under `"jsx": "preserve"`.
  ext: &'static str,
  js: OutputFile,
  map: OutputFile,
  dts: OutputFile,
}

/// Emit one module; `js_path` is its output path with a `.js` extension.
fn emit_module(
  db: &togi_db::Database,
  package: togi_db::Package,
  file_id: togi_db::SourceFile,
  rel: &str,
  js_path: &Path,
) -> Result<EmittedModule, ExitCode> {
  let emitted = togi_codegen::emit_js(db, package, file_id);
  let ext = emitted.extension();
  let (Some(code), Some(source_map)) = (emitted.code, emitted.source_map) else {
    crate::report::print_message(&format!(
      "internal error: emission produced no code for {rel}"
    ));
    return Err(ExitCode::from(2));
  };
  let Some(declarations) = togi_dts::emit_dts(db, package, file_id) else {
    crate::report::print_message(&format!(
      "internal error: declaration emission produced nothing for {rel}"
    ));
    return Err(ExitCode::from(2));
  };
  Ok(EmittedModule {
    ext,
    js: OutputFile {
      path: js_path.with_extension(ext),
      text: code,
    },
    map: OutputFile {
      path: js_path.with_extension(format!("{ext}.map")),
      text: source_map,
    },
    dts: OutputFile {
      path: js_path.with_extension("d.ts"),
      text: declarations,
    },
  })
}

/// Write every output, or none when one of them would replace a file
/// togi did not write.
///
/// A module's source map goes first: it is what marks the `.js` beside
/// it as togi's, so after a build that stopped between two files the
/// next one still recognizes them.
fn write_outputs(
  guard: Option<&Path>,
  modules: &[EmittedModule],
  manifest: Option<&OutputFile>,
) -> Result<(), ExitCode> {
  let files: Vec<&OutputFile> = modules
    .iter()
    .flat_map(|module| [&module.map, &module.js, &module.dts])
    .chain(manifest)
    .collect();
  let mut refused = false;
  for file in &files {
    if let Err(error) = check_output_below(guard_root(guard, &file.path), &file.path) {
      crate::report::print_error(format!("cannot write {}", file.path.display()), error);
      refused = true;
    }
  }
  if refused {
    return Err(ExitCode::from(2));
  }
  // Remove stale opposite-extension outputs when switching between
  // `"jsx": "preserve"` (`.jsx`) and runtime lowering (`.js`). The
  // `.js` goes before the map that marks it as togi's.
  for module in modules {
    let other_ext = if module.ext == "jsx" { "js" } else { "jsx" };
    for stale in [
      module.js.path.with_extension(other_ext),
      module.js.path.with_extension(format!("{other_ext}.map")),
    ] {
      if is_togi_output(&stale) {
        let _ = std::fs::remove_file(stale);
      }
    }
  }
  for file in files {
    if let Err(error) = write_output_below(guard_root(guard, &file.path), &file.path, &file.text) {
      crate::report::print_error(format!("cannot write {}", file.path.display()), error);
      return Err(ExitCode::from(2));
    }
  }
  Ok(())
}
