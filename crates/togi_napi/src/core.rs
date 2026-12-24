//! The persistent, salsa-backed compiler core behind the NAPI
//! surface (ADR-0036): one `togi_db::Database` plus the on-disk
//! `SourceFile` handles stay alive between `compile_file` calls, so
//! unchanged files stay memoized in salsa. File discovery reuses
//! `togi_cli::paths` / `togi_cli::workspace` helpers, but runs here
//! instead of via `discover_single_package` because that helper
//! always creates fresh salsa inputs, which is exactly the
//! re-parsing (and package-id churn) this binding exists to avoid.

use std::{
  collections::{BTreeMap, VecDeque},
  fs,
  path::{Path, PathBuf},
  time::SystemTime,
};

use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Setter as _;
use togi_syntax::FileKind;

/// What one `compile_file` call produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledOutput {
  /// The emitted JavaScript.
  pub code: String,
  /// The emitted TypeScript declarations.
  pub dts: String,
  /// The source map JSON.
  pub map: String,
  /// Whether the code preserves native JSX (`"jsx": "preserve"`),
  /// so consumers should treat it as `.jsx` rather than `.js`.
  pub jsx_preserved: bool,
}

/// One loaded source file: the persistent salsa handle plus the
/// text and mtime it was loaded with.
struct CachedFile {
  id: togi_db::SourceFile,
  text: String,
  mtime: Option<SystemTime>,
}

/// The long-lived incremental compiler. Not `Send`-friendly by
/// design: the NAPI class is used from the Node main thread.
#[derive(Default)]
pub struct PersistentCompiler {
  db: togi_db::Database,
  /// Keyed by (absolute path, package-relative path): the same
  /// physical file can appear under different relative paths from
  /// different entry points, and salsa fixes a `SourceFile`'s path
  /// at creation, so each relative spelling gets its own handle.
  files: FxHashMap<(PathBuf, String), CachedFile>,
  /// Absolute paths forced to re-read on the next compile.
  invalidated: FxHashSet<PathBuf>,
  /// Entry absolute path -> (its sorted file ids, its package).
  packages: FxHashMap<PathBuf, (Vec<togi_db::SourceFile>, togi_db::Package)>,
}

impl PersistentCompiler {
  /// Compile the `.tg`/`.tgx` file at `file_path` plus its local
  /// togi dependencies, re-reading only changed (or invalidated)
  /// files from disk.
  ///
  /// # Errors
  ///
  /// Returns the rendered diagnostics on any error-severity
  /// diagnostic, or a plain message for unreadable/non-togi paths
  /// and internal emission failures.
  pub fn compile_file(&mut self, file_path: &str) -> Result<CompiledOutput, String> {
    let entry_abs = togi_cli::paths::absolute_normalized(Path::new(file_path));
    let entry_rel = entry_abs
      .file_name()
      .and_then(|name| name.to_str())
      .map_or_else(|| "main.tg".to_owned(), str::to_owned);
    let entry_dir = entry_abs
      .parent()
      .map_or_else(|| PathBuf::from("/"), Path::to_path_buf);
    let mut graph = self.discover(&entry_abs, &entry_rel, &entry_dir)?;
    graph.sort_by(|a, b| a.rel.cmp(&b.rel));
    let entry_id = graph
      .iter()
      .find(|file| file.abs == entry_abs)
      .map_or_else(|| graph.first().map(|file| file.id), |file| Some(file.id))
      .ok_or_else(|| format!("{}: no source file discovered", entry_abs.display()))?;
    let package = self.package_for(&entry_abs, &entry_dir.to_string_lossy(), &graph);
    self.check_diagnostics(package, &graph, &entry_dir)?;
    let emitted = togi_codegen::emit_js(&self.db, package, entry_id);
    let (Some(code), Some(map)) = (emitted.code, emitted.source_map) else {
      return Err(format!(
        "internal error: emission produced no code for {entry_rel}"
      ));
    };
    let dts = togi_dts::emit_dts(&self.db, package, entry_id).ok_or_else(|| {
      format!("internal error: declaration emission produced nothing for {entry_rel}")
    })?;
    Ok(CompiledOutput {
      code,
      dts,
      map,
      jsx_preserved: emitted.jsx_preserved,
    })
  }

  /// Mark `file_path` so the next compile re-reads it from disk
  /// (and pushes any change into its existing salsa handle).
  pub fn invalidate(&mut self, file_path: &str) {
    self
      .invalidated
      .insert(togi_cli::paths::absolute_normalized(Path::new(file_path)));
  }

  /// Clear every cached mtime (and pending invalidations), so the
  /// next compile re-reads each file; salsa handles are kept, so
  /// unchanged content still hits the memo tables.
  pub fn invalidate_all(&mut self) {
    self.invalidated.clear();
    for cached in self.files.values_mut() {
      cached.mtime = None;
    }
  }

  /// The cached package for this entry and file set, rebuilding
  /// the salsa `Package` input only when the set changed.
  fn package_for(
    &mut self,
    entry_abs: &Path,
    entry_dir: &str,
    graph: &[GraphFile],
  ) -> togi_db::Package {
    let ids: Vec<togi_db::SourceFile> = graph.iter().map(|file| file.id).collect();
    if let Some((cached_ids, package)) = self.packages.get(entry_abs)
      && *cached_ids == ids
    {
      return *package;
    }
    // The package root anchors `tsconfig.json` lookup for `jsx` /
    // `jsxImportSource` (and `.d.ts` extern resolution) at the
    // entry's directory; an empty root would resolve them against
    // the process cwd instead.
    let package = togi_db::Package::new(&self.db, entry_dir.to_owned(), ids.clone());
    self
      .packages
      .insert(entry_abs.to_path_buf(), (ids, package));
    package
  }

  /// The build gate as an error string: type diagnostics first
  /// (error-severity only render), then effect-codegen, then
  /// extern (`.d.ts`) diagnostics — mirroring `togi_cli`'s
  /// `report_build_gate` ordering and short-circuiting.
  fn check_diagnostics(
    &self,
    package: togi_db::Package,
    graph: &[GraphFile],
    project_root: &Path,
  ) -> Result<(), String> {
    let mut rendered = String::new();
    // A related location can be in another file of the graph.
    let sources: BTreeMap<&str, &str> = graph
      .iter()
      .map(|file| (file.rel.as_str(), file.text.as_str()))
      .collect();
    for file in graph {
      for diagnostic in togi_types::module_diagnostics(&self.db, package, file.id)
        .iter()
        .filter(|diagnostic| !diagnostic.is_warning())
      {
        rendered.push_str(&diagnostic.render_with_sources(&file.rel, &file.text, &sources));
      }
    }
    if rendered.is_empty() {
      for file in graph {
        for diagnostic in togi_codegen::effect_codegen_diagnostics(&self.db, package, file.id) {
          rendered.push_str(&diagnostic.render_with_sources(&file.rel, &file.text, &sources));
        }
      }
    }
    if rendered.is_empty() {
      for file in graph {
        for diagnostic in togi_dts::check_module_externs(&self.db, package, file.id, project_root) {
          rendered.push_str(&diagnostic.render_with_sources(&file.rel, &file.text, &sources));
        }
      }
    }
    if rendered.is_empty() {
      Ok(())
    } else {
      Err(rendered)
    }
  }

  /// Breadth-first discovery of the entry and its transitive
  /// local `.tg`/`.tgx` imports, upserting each into the
  /// persistent database.
  fn discover(
    &mut self,
    entry_abs: &Path,
    entry_rel: &str,
    entry_dir: &Path,
  ) -> Result<Vec<GraphFile>, String> {
    let mut seen: FxHashSet<PathBuf> = FxHashSet::from_iter([entry_abs.to_path_buf()]);
    let mut queue: VecDeque<(PathBuf, String)> =
      VecDeque::from([(entry_abs.to_path_buf(), entry_rel.to_owned())]);
    let mut graph = Vec::new();
    while let Some((abs, rel)) = queue.pop_front() {
      match self.upsert(&abs, &rel) {
        Ok((id, text)) => {
          let tree = togi_hir::module_item_tree(&self.db, id);
          graph.push(GraphFile {
            abs: abs.clone(),
            rel: rel.clone(),
            text,
            id,
          });
          for item in &tree.items {
            let Some(specifier) = togi_cli::workspace::item_specifier(item) else {
              continue;
            };
            let Some(target_rel) = togi_hir::resolve_togi_specifier(&rel, specifier) else {
              continue;
            };
            let target_abs = togi_cli::paths::normalize_path(&entry_dir.join(&target_rel));
            if seen.contains(&target_abs)
              || target_abs
                .extension()
                .and_then(|ext| ext.to_str())
                .and_then(FileKind::from_extension)
                .is_none()
              || !target_abs.is_file()
            {
              continue;
            }
            seen.insert(target_abs.clone());
            queue.push_back((target_abs, target_rel));
          }
        },
        Err(error) if graph.is_empty() => return Err(error),
        Err(_) => {},
      }
    }
    Ok(graph)
  }

  /// Load (or reuse) the persistent salsa handle for one file:
  /// an unchanged mtime skips the read entirely, changed text
  /// goes through `set_text` on the existing handle, and new
  /// files get a fresh handle.
  fn upsert(&mut self, abs: &Path, rel: &str) -> Result<(togi_db::SourceFile, String), String> {
    let forced = self.invalidated.remove(abs);
    let mtime = fs::metadata(abs).ok().and_then(|meta| meta.modified().ok());
    let key = (abs.to_path_buf(), rel.to_owned());
    if let Some(cached) = self.files.get(&key)
      && !forced
      && cached.mtime.is_some()
      && cached.mtime == mtime
    {
      return Ok((cached.id, cached.text.clone()));
    }
    let kind = abs
      .extension()
      .and_then(|ext| ext.to_str())
      .and_then(FileKind::from_extension)
      .ok_or_else(|| format!("{} is not a .tg or .tgx file", abs.display()))?;
    let text =
      fs::read_to_string(abs).map_err(|error| format!("cannot read {}: {error}", abs.display()))?;
    if let Some(cached) = self.files.get_mut(&key) {
      let id = cached.id;
      if cached.text != text || forced {
        id.set_text(&mut self.db).to(text.clone());
      }
      cached.text.clone_from(&text);
      cached.mtime = mtime;
      Ok((id, text))
    } else {
      let id = togi_db::SourceFile::new(&self.db, rel.to_owned(), text.clone(), kind);
      self.files.insert(key, CachedFile {
        id,
        text: text.clone(),
        mtime,
      });
      Ok((id, text))
    }
  }
}

/// One discovered file during a compile.
struct GraphFile {
  abs: PathBuf,
  rel: String,
  text: String,
  id: togi_db::SourceFile,
}

#[cfg(test)]
mod tests {
  use std::fs;

  use super::*;

  #[test]
  fn invalidate_is_consumed_by_the_next_upsert() {
    let nanos = SystemTime::now()
      .duration_since(SystemTime::UNIX_EPOCH)
      .map_or(0, |duration| duration.as_nanos());
    let dir = std::env::temp_dir().join(format!(
      "togi-napi-invalidate-test-{}-{nanos}",
      std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    let abs = dir.join("main.tg");
    fs::write(&abs, "export fn value() -> Int = 1\n").expect("write fixture");

    let mut compiler = PersistentCompiler::default();
    compiler.upsert(&abs, "main.tg").expect("first upsert");
    compiler.invalidate(&abs.display().to_string());
    assert!(compiler.invalidated.contains(&abs));

    compiler.upsert(&abs, "main.tg").expect("forced upsert");
    // The invalidation is spent: later compiles trust the mtime
    // fast path again instead of re-reading on every call.
    assert!(
      !compiler.invalidated.contains(&abs),
      "invalidate must not stay sticky"
    );
    compiler.upsert(&abs, "main.tg").expect("cached upsert");
    assert!(!compiler.invalidated.contains(&abs));

    // `invalidate_all` still forces a re-read via cleared mtimes
    // (and keeps salsa handles), independent of the set above.
    compiler.invalidate_all();
    assert!(compiler.invalidated.is_empty());
    assert!(
      compiler.files.values().all(|cached| cached.mtime.is_none()),
      "invalidate_all clears cached mtimes"
    );
    compiler
      .upsert(&abs, "main.tg")
      .expect("upsert after invalidate_all");

    let _ = fs::remove_dir_all(dir);
  }
}
