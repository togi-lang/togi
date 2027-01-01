use std::{collections::BTreeMap, path::Path};

use serde::Serialize;

use crate::workspace::DiskFile;

/// A byte range in `--json` output (`range` object).
#[derive(Serialize)]
pub struct JsonRange {
  /// Start byte offset.
  pub start: u32,
  /// End byte offset.
  pub end: u32,
}

/// One related location in `--json` output.
#[derive(Serialize)]
pub struct JsonRelated {
  /// The package-relative path of the file it points into (the
  /// diagnostic's own `file` for a same-file location).
  pub file: String,
  /// The related location's label.
  pub message: String,
  /// The 1-based line of `range.start`, or `null` when that file's
  /// source text is not loaded.
  pub line: Option<usize>,
  /// The 1-based column (in characters) of `range.start`, or `null`
  /// when that file's source text is not loaded.
  pub column: Option<usize>,
  /// Where it points, as a byte range in `file`.
  pub range: JsonRange,
}

impl JsonRelated {
  /// The `--json` form of `location`, a related location of a diagnostic
  /// reported for `file` (text `source`). `sources` maps other
  /// package-relative paths to their text; a location in a file missing
  /// from it gets a `null` line and column.
  #[must_use]
  pub fn from_location(
    file: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
    location: &togi_db::RelatedLocation,
  ) -> Self {
    Self::from_location_indexed(file, source, sources, location, None)
  }

  /// Like [`Self::from_location`], but a location in `file` itself
  /// (file-less or naming `file`) reads its line and column from
  /// `line_index` instead of rescanning `source`'s prefix.
  fn from_location_indexed(
    file: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
    location: &togi_db::RelatedLocation,
    line_index: Option<&LineIndex>,
  ) -> Self {
    let target = location.file().unwrap_or(file);
    let start = u32::from(location.range().start());
    let (line, column) = if target == file {
      let (line, column) = line_index.map_or_else(
        || line_column(source, start),
        |index| index.line_column(source, start),
      );
      (Some(line), Some(column))
    } else {
      sources.get(target).copied().map_or((None, None), |text| {
        let (line, column) = line_column(text, start);
        (Some(line), Some(column))
      })
    };
    Self {
      file: target.to_owned(),
      message: location.message().to_owned(),
      line,
      column,
      range: JsonRange {
        start,
        end: u32::from(location.range().end()),
      },
    }
  }
}

#[derive(Serialize)]
struct JsonEdit {
  start: u32,
  end: u32,
  replacement: String,
}

#[derive(Serialize)]
struct JsonFix {
  message: String,
  safety: &'static str,
  edits: Vec<JsonEdit>,
}

/// One diagnostic collected for `--json` output, in wire field order.
#[derive(Serialize)]
pub struct CollectedDiagnostic {
  file: String,
  code: String,
  severity: &'static str,
  message: String,
  line: usize,
  column: usize,
  range: JsonRange,
  hint: Option<String>,
  fixes: Vec<JsonFix>,
  related: Vec<JsonRelated>,
}

/// Where diagnostics go: human-readable stderr frames or a JSON array.
pub enum DiagSink {
  /// Render diagnostics as human-readable frames on stderr.
  Stderr,
  /// Collect diagnostics for a JSON array on stdout.
  Json(Vec<CollectedDiagnostic>),
}

impl DiagSink {
  /// Create a sink: JSON-collecting when `json`, stderr otherwise.
  #[must_use]
  pub const fn new(json: bool) -> Self {
    if json {
      Self::Json(Vec::new())
    } else {
      Self::Stderr
    }
  }

  /// Record one diagnostic for `file`/`source`.
  ///
  /// A related location in another file renders without its code frame
  /// and serializes with a `null` line and column; use
  /// [`Self::emit_with_sources`] when the package sources are at hand.
  pub fn emit(&mut self, file: &str, source: &str, diagnostic: &togi_db::Diagnostic) {
    self.emit_with_sources(file, source, &BTreeMap::new(), diagnostic);
  }

  /// Record one diagnostic for `file`/`source`, with `sources` mapping
  /// the other package-relative paths to their text, so that related
  /// locations in other files get code frames and line/column numbers.
  pub fn emit_with_sources(
    &mut self,
    file: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
    diagnostic: &togi_db::Diagnostic,
  ) {
    match self {
      Self::Stderr => eprint!(
        "{}",
        diagnostic.render_terminal_with_sources(file, source, sources)
      ),
      Self::Json(collected) => {
        collect_json(collected, file, source, sources, None, diagnostic);
      },
    }
  }

  /// Record one diagnostic for `file`/`source` using the per-file
  /// prepared renderer and line index, so reporting many diagnostics in
  /// one file stays linear in their count. `prepared` is only consulted
  /// in stderr mode; JSON mode uses `line_index` alone.
  fn emit_prepared(
    &mut self,
    file: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
    line_index: Option<&LineIndex>,
    prepared: Option<&togi_db::diagnostic::PreparedSource>,
    diagnostic: &togi_db::Diagnostic,
  ) {
    match self {
      Self::Stderr => eprint!(
        "{}",
        prepared.map_or_else(
          || diagnostic.render_terminal_with_sources(file, source, sources),
          |prepared| { diagnostic.render_terminal_with_prepared(file, source, sources, prepared) },
        )
      ),
      Self::Json(collected) => {
        collect_json(collected, file, source, sources, line_index, diagnostic);
      },
    }
  }

  /// Flush collected diagnostics as JSON when in JSON mode.
  pub fn finish(self) {
    if let Self::Json(collected) = self {
      println!(
        "{}",
        serde_json::to_string(&collected).unwrap_or_else(|_| "[]".to_owned())
      );
    }
  }
}

/// Collect one diagnostic as JSON, reading the main file's line and
/// column (and same-file related locations') from `line_index` when
/// given instead of rescanning `source`'s prefix per diagnostic.
fn collect_json(
  collected: &mut Vec<CollectedDiagnostic>,
  file: &str,
  source: &str,
  sources: &BTreeMap<&str, &str>,
  line_index: Option<&LineIndex>,
  diagnostic: &togi_db::Diagnostic,
) {
  let (start, end) = diagnostic.range().map_or((0, 0), |range| {
    (u32::from(range.start()), u32::from(range.end()))
  });
  let (line, column) = line_index.map_or_else(
    || line_column(source, start),
    |index| index.line_column(source, start),
  );
  collected.push(CollectedDiagnostic {
    file: file.to_owned(),
    code: diagnostic.code().to_owned(),
    severity: if diagnostic.is_warning() {
      "warning"
    } else {
      "error"
    },
    message: diagnostic.message().to_owned(),
    line,
    column,
    range: JsonRange { start, end },
    hint: diagnostic
      .hint()
      .map(ToOwned::to_owned)
      .or_else(|| diagnostic.fixes().first().map(|fix| fix.message.clone())),
    fixes: diagnostic
      .fixes()
      .iter()
      .map(|fix| JsonFix {
        message: fix.message.clone(),
        safety: fix.safety.as_str(),
        edits: fix
          .edits
          .iter()
          .map(|edit| JsonEdit {
            start: u32::from(edit.range.start()),
            end: u32::from(edit.range.end()),
            replacement: edit.replacement.clone(),
          })
          .collect(),
      })
      .collect(),
    related: diagnostic
      .related()
      .iter()
      .map(|location| {
        JsonRelated::from_location_indexed(file, source, sources, location, line_index)
      })
      .collect(),
  });
}

/// Per-file indexes built once for a whole batch of diagnostics in one
/// file: a line index in JSON mode, a prepared source in stderr mode
/// (never both, so JSON mode pays no prepared-source clone).
pub(crate) struct FileIndexes {
  line_index: Option<LineIndex>,
  prepared: Option<togi_db::diagnostic::PreparedSource>,
}

impl FileIndexes {
  pub(crate) fn new(sink: &DiagSink, rel: &str, source: &str) -> Self {
    Self {
      line_index: matches!(sink, DiagSink::Json(_)).then(|| LineIndex::new(source)),
      prepared: matches!(sink, DiagSink::Stderr)
        .then(|| togi_db::diagnostic::PreparedSource::new(rel, source)),
    }
  }

  pub(crate) fn emit(
    &self,
    sink: &mut DiagSink,
    file: &str,
    source: &str,
    sources: &BTreeMap<&str, &str>,
    diagnostic: &togi_db::Diagnostic,
  ) {
    sink.emit_prepared(
      file,
      source,
      sources,
      self.line_index.as_ref(),
      self.prepared.as_ref(),
      diagnostic,
    );
  }
}

/// Line start offsets for one source, so many diagnostics in the same
/// file find their line and column without rescanning its prefix.
struct LineIndex {
  starts: Vec<usize>,
}

impl LineIndex {
  fn new(source: &str) -> Self {
    let mut starts = vec![0];
    for (at, byte) in source.bytes().enumerate() {
      if byte == b'\n' {
        starts.push(at + 1);
      }
    }
    Self { starts }
  }

  fn line_column(&self, source: &str, start: u32) -> (usize, usize) {
    let upto = source.floor_char_boundary(usize::try_from(start).unwrap_or(usize::MAX));
    let line = self.starts.partition_point(|&at| at <= upto);
    let line_start = self
      .starts
      .get(line.saturating_sub(1))
      .copied()
      .unwrap_or(0);
    let column = source
      .get(line_start .. upto.min(source.len()))
      .map_or(1, |prefix| prefix.chars().count() + 1);
    (line, column)
  }
}

/// Every package file's text by its package-relative path, for related
/// locations that point into other files.
fn source_table(files: &[DiskFile]) -> BTreeMap<&str, &str> {
  files
    .iter()
    .map(|disk| (disk.rel.as_str(), disk.text.as_str()))
    .collect()
}

/// The 1-based line and column, in characters, of the byte offset `start`
/// in `source`. An offset inside a character counts as that character's start.
#[must_use]
pub fn line_column(source: &str, start: u32) -> (usize, usize) {
  let upto = source.floor_char_boundary(usize::try_from(start).unwrap_or(usize::MAX));
  let prefix = &source[.. upto];
  let line = prefix.matches('\n').count() + 1;
  let column = prefix
    .rsplit('\n')
    .next()
    .map_or(1, |last| last.chars().count() + 1);
  (line, column)
}

/// Render `text` as a JSON string literal.
#[must_use]
pub fn json_string(text: &str) -> String {
  serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}

/// Report type diagnostics; returns true when any error-severity one exists.
pub fn report_diagnostics(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  sink: &mut DiagSink,
) -> bool {
  let sources = source_table(files);
  let mut any = false;
  for (disk, file) in files.iter().zip(file_ids) {
    let diagnostics = togi_types::module_diagnostics(db, package, *file);
    if diagnostics
      .iter()
      .any(|diagnostic| !diagnostic.is_warning())
    {
      any = true;
    }
    if diagnostics.is_empty() {
      continue;
    }
    let indexes = FileIndexes::new(sink, &disk.rel, &disk.text);
    for diagnostic in &diagnostics {
      indexes.emit(sink, &disk.rel, &disk.text, &sources, diagnostic);
    }
  }
  any
}

/// Report effect-codegen diagnostics; returns true when any exist.
pub fn report_effect_diagnostics(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  sink: &mut DiagSink,
) -> bool {
  let sources = source_table(files);
  let mut any = false;
  for (disk, file) in files.iter().zip(file_ids) {
    let diagnostics = togi_codegen::effect_codegen_diagnostics(db, package, *file);
    any |= !diagnostics.is_empty();
    if diagnostics.is_empty() {
      continue;
    }
    let indexes = FileIndexes::new(sink, &disk.rel, &disk.text);
    for diagnostic in &diagnostics {
      indexes.emit(sink, &disk.rel, &disk.text, &sources, diagnostic);
    }
  }
  any
}

/// Report extern (`.d.ts`) diagnostics; returns true when any exist.
pub fn report_extern_diagnostics(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  project_root: &Path,
  sink: &mut DiagSink,
) -> bool {
  let sources = source_table(files);
  let mut any = false;
  for (disk, file) in files.iter().zip(file_ids) {
    let diagnostics = togi_dts::check_module_externs(db, package, *file, project_root);
    any |= !diagnostics.is_empty();
    if diagnostics.is_empty() {
      continue;
    }
    let indexes = FileIndexes::new(sink, &disk.rel, &disk.text);
    for diagnostic in &diagnostics {
      indexes.emit(sink, &disk.rel, &disk.text, &sources, diagnostic);
    }
  }
  any
}

/// Diagnostic code for a std feature used under `togi.noStd`
/// (ADR-0014).
const NO_STD_CODE: &str = "togi/no-std";

/// Whether `source` names the std runtime package (`@togi-lang/std`
/// or a subpath of it).
fn is_std_specifier(source: &str) -> bool {
  source == "@togi-lang/std" || source.starts_with("@togi-lang/std/")
}

/// The compiler-declared `std` prelude effects (ADR-0016/0030) and
/// their operations, mirroring `STD_EFFECTS` in `togi_hir`
/// resolution; genuine uses target the pseudo-module `core`.
const STD_EFFECTS: &[(&str, &[&str])] = &[
  ("Clock", &["now"]),
  ("Console", &["error", "log", "warn"]),
  ("Net", &["fetch"]),
  ("Random", &["randomInt"]),
  ("Task", &["all", "allMap", "race", "sleep", "spawn"]),
];

/// Whether `(effect, operation)` is a genuine `std` operation.
fn is_std_operation(effect: &str, operation: &str) -> bool {
  STD_EFFECTS
    .iter()
    .any(|(name, ops)| *name == effect && ops.contains(&operation))
}

/// The range of `name` searched for in `text` at or after `cursor`
/// (bounded by `container`'s end); advances `cursor` past the hit.
fn find_name_range(
  text: &str,
  container: togi_syntax::TextRange,
  name: &str,
  cursor: &mut usize,
) -> Option<togi_syntax::TextRange> {
  let end = usize::try_from(u32::from(container.end())).unwrap_or(usize::MAX);
  let start = (*cursor).min(end).min(text.len());
  let at = text.get(start .. end.min(text.len()))?.find(name)? + start;
  *cursor = at + name.len();
  Some(togi_syntax::TextRange::new(
    u32::try_from(at).unwrap_or(u32::MAX).into(),
    u32::try_from(at + name.len()).unwrap_or(u32::MAX).into(),
  ))
}

/// Emits one `togi/no-std` diagnostic for a std effect use.
fn emit_no_std_effect(
  sink: &mut DiagSink,
  indexes: &FileIndexes,
  rel: &str,
  text: &str,
  range: togi_syntax::TextRange,
  effect: &str,
  operation: Option<&str>,
) {
  let feature = operation.map_or_else(
    || format!("`{effect}` is a std effect"),
    |operation| format!("`{effect}` is a std effect (operation `{operation}`)"),
  );
  indexes.emit(
    sink,
    rel,
    text,
    &BTreeMap::new(),
    &togi_db::Diagnostic::new(
      NO_STD_CODE,
      format!(
        "{feature}, but this package is noStd (libraries default to noStd), \
         so std features are not available under noStd"
      ),
      range,
    )
    .with_hint(format!(
      "remove the `{effect}` std effect use, or set `togi.noStd: false` \
       in package.json to use std features"
    )),
  );
}

/// The package file a relative togi `source` written in the module
/// at `from_path` names, if any.
fn togi_target_module(
  db: &togi_db::Database,
  package: togi_db::Package,
  from_path: &str,
  source: &str,
) -> Option<togi_db::SourceFile> {
  let target_path = togi_hir::resolve_togi_specifier(from_path, source)?;
  togi_db::package_file(db, package, target_path)
}

/// Whether `binding` of import `item` in `file` resolves to an
/// imported effect declaration: traced from the import's target
/// module through its re-exports (`export { … } from`, named or
/// aliased, and `export *`) to an exported `effect`/`effect alias`
/// declaration — or one of its operations, as the resolver's
/// effect environment treats an imported operation as bringing
/// its effect in. Ordinary exported values (`fn`, `let`, types)
/// never count.
fn imported_binding_is_effect(
  db: &togi_db::Database,
  package: togi_db::Package,
  file: togi_db::SourceFile,
  item: &togi_hir::ImportItem,
  binding: &togi_hir::ImportBinding,
) -> bool {
  let Some(source) = item.source.as_deref() else {
    return false;
  };
  let Some(target) = togi_target_module(db, package, file.path(db), source) else {
    return false;
  };
  resolves_to_effect_decl(
    db,
    package,
    target,
    &binding.imported,
    &mut std::collections::BTreeSet::new(),
  )
}

/// Whether `module` exports `exported` as an effect declaration
/// (or one of its operations), traced through re-exports and
/// `export *` chains to the origin declaration.
fn resolves_to_effect_decl(
  db: &togi_db::Database,
  package: togi_db::Package,
  module: togi_db::SourceFile,
  exported: &str,
  visited: &mut std::collections::BTreeSet<(String, String)>,
) -> bool {
  let path = module.path(db).to_owned();
  if !visited.insert((path.clone(), exported.to_owned())) {
    return false;
  }
  let tree = togi_hir::module_item_tree(db, module);
  // Direct effect declarations and explicit re-exports win over
  // stars, mirroring the resolver's origin tracing.
  for item in &tree.items {
    match item {
      togi_hir::Item::Effect(item)
        if item.exported
          && (item.name == exported || item.operations.iter().any(|op| op.name == exported)) =>
      {
        return true;
      },
      togi_hir::Item::EffectAlias(item) if item.exported && item.name == exported => {
        return true;
      },
      togi_hir::Item::ExportNamed(item) => {
        for specifier in &item.specifiers {
          if specifier.exported() != exported {
            continue;
          }
          let traced = if let Some(source) = &item.source {
            togi_target_module(db, package, &path, source).is_some_and(|target| {
              resolves_to_effect_decl(db, package, target, &specifier.name, visited)
            })
          } else {
            // A local export of an imported binding: follow it.
            let mut found = false;
            for candidate in &tree.items {
              let togi_hir::Item::Import(import) = candidate else {
                continue;
              };
              let Some(binding) = import
                .bindings
                .iter()
                .find(|binding| binding.local == specifier.name)
              else {
                continue;
              };
              if binding.kind == togi_hir::ImportBindingKind::Namespace {
                continue;
              }
              let Some(source) = import.source.as_deref() else {
                continue;
              };
              found |= togi_target_module(db, package, &path, source).is_some_and(|target| {
                resolves_to_effect_decl(db, package, target, &binding.imported, visited)
              });
            }
            found
          };
          if traced {
            return true;
          }
        }
      },
      _ => {},
    }
  }
  // Stars: follow every plain `export *` target.
  for item in &tree.items {
    let togi_hir::Item::ExportAll(item) = item else {
      continue;
    };
    if item.name.is_some() {
      continue;
    }
    let Some(source) = item.source.as_deref() else {
      continue;
    };
    if let Some(target) = togi_target_module(db, package, &path, source)
      && resolves_to_effect_decl(db, package, target, exported, visited)
    {
      return true;
    }
  }
  false
}

/// Reports genuine `std` effect uses in one file under `noStd`:
/// effect-row terms and resolved `core` operations. Returns true
/// when any diagnostic was emitted.
#[allow(
  clippy::too_many_lines,
  clippy::too_many_arguments,
  reason = "one scan per effect-use shape (item rows, fn types, closures, resolved ops)"
)]
fn report_no_std_effects_in_file(
  db: &togi_db::Database,
  package: togi_db::Package,
  disk: &DiskFile,
  file: togi_db::SourceFile,
  tree: &togi_hir::ModuleItemTree,
  map: &togi_hir::ModuleItemTreeSourceMap,
  sink: &mut DiagSink,
  indexes: &FileIndexes,
) -> bool {
  let mut any = false;
  // Names a user declaration or an imported *effect* brings in
  // under a `std` effect's name: those shadow the prelude effect.
  // An ordinary imported value (a `fn` named `Random`, say) is not
  // an effect import and shadows nothing — only bindings that
  // resolve to an imported effect declaration count, mirroring
  // the resolver's effect environment.
  let mut shadowed: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
  for item in &tree.items {
    match item {
      togi_hir::Item::Effect(item) => {
        shadowed.insert(item.name.clone());
      },
      togi_hir::Item::EffectAlias(item) => {
        shadowed.insert(item.name.clone());
      },
      togi_hir::Item::Import(item)
        if item
          .source
          .as_deref()
          .is_some_and(togi_hir::is_togi_specifier) =>
        for binding in &item.bindings {
          if binding.kind != togi_hir::ImportBindingKind::Namespace
            && imported_binding_is_effect(db, package, file, item, binding)
          {
            shadowed.insert(binding.local.clone());
          }
        },
      _ => {},
    }
  }
  let is_genuine_std = |name: &str| {
    STD_EFFECTS.iter().any(|(std_name, _)| *std_name == name) && !shadowed.contains(name)
  };
  let mut emitted: std::collections::BTreeSet<(u32, u32, String)> =
    std::collections::BTreeSet::new();
  let mut row_flagged: std::collections::BTreeSet<(usize, String)> =
    std::collections::BTreeSet::new();
  // Effect rows carried by items (`fn … with …`, `effect A = …`).
  for (index, item) in tree.items.iter().enumerate() {
    let (terms, item_map) = match item {
      togi_hir::Item::Function(item) => (item.effects.as_deref(), map.item(item.id)),
      togi_hir::Item::EffectAlias(item) => (Some(item.effects.as_slice()), map.item(item.id)),
      _ => (None, map.item(item.id())),
    };
    let Some(terms) = terms else { continue };
    let container = item_map.effects.unwrap_or(item_map.range);
    let mut cursor = usize::try_from(u32::from(container.start())).unwrap_or(usize::MAX);
    for term in terms {
      let name = term.name.trim();
      if !is_genuine_std(name) {
        continue;
      }
      let Some(range) = find_name_range(&disk.text, container, name, &mut cursor) else {
        continue;
      };
      let key = (
        u32::from(range.start()),
        u32::from(range.end()),
        name.to_owned(),
      );
      if !emitted.insert(key) {
        continue;
      }
      emit_no_std_effect(sink, indexes, &disk.rel, &disk.text, range, name, None);
      row_flagged.insert((index, name.to_owned()));
      any = true;
    }
  }
  // Effect rows of `fn` types in signatures (`fn(A) -> B with …`).
  for (index, ty) in tree.types.iter().enumerate() {
    let togi_hir::Type::Function { effects, .. } = ty else {
      continue;
    };
    let Some(container) = map.type_ranges.get(index).copied() else {
      continue;
    };
    let mut cursor = usize::try_from(u32::from(container.start())).unwrap_or(usize::MAX);
    for term in effects {
      let name = term.name.trim();
      if !is_genuine_std(name) {
        continue;
      }
      let Some(range) = find_name_range(&disk.text, container, name, &mut cursor) else {
        continue;
      };
      let key = (
        u32::from(range.start()),
        u32::from(range.end()),
        name.to_owned(),
      );
      if !emitted.insert(key) {
        continue;
      }
      emit_no_std_effect(sink, indexes, &disk.rel, &disk.text, range, name, None);
      any = true;
    }
  }
  // Closure rows and function-type rows in bodies, plus resolved
  // genuine `std` operations (their target module is `core`;
  // a shadowed user effect resolves to its own module instead).
  for (index, item) in tree.items.iter().enumerate() {
    if !matches!(
      item,
      togi_hir::Item::Function(_) | togi_hir::Item::TopLevel(_) | togi_hir::Item::ExportDefault(_)
    ) {
      continue;
    }
    let body_with = togi_hir::function_body_with_source_map(db, file, item.id());
    let body = &body_with.body;
    let body_map = &body_with.source_map;
    for (expr_index, expr) in body.exprs.iter().enumerate() {
      let togi_hir::Expr::Closure {
        effects: Some(terms),
        ..
      } = expr
      else {
        continue;
      };
      let expr_id = togi_hir::ExprId(u32::try_from(expr_index).unwrap_or(u32::MAX));
      let container = body_map.expr_range(expr_id);
      let mut cursor = usize::try_from(u32::from(container.start())).unwrap_or(usize::MAX);
      for term in terms {
        let name = term.name.trim();
        if !is_genuine_std(name) {
          continue;
        }
        let Some(range) = find_name_range(&disk.text, container, name, &mut cursor) else {
          continue;
        };
        let key = (
          u32::from(range.start()),
          u32::from(range.end()),
          name.to_owned(),
        );
        if !emitted.insert(key) {
          continue;
        }
        emit_no_std_effect(sink, indexes, &disk.rel, &disk.text, range, name, None);
        row_flagged.insert((index, name.to_owned()));
        any = true;
      }
    }
    for (type_index, ty) in body.types.iter().enumerate() {
      let togi_hir::Type::Function { effects, .. } = ty else {
        continue;
      };
      let Some(container) = body_map.type_ranges.get(type_index).copied() else {
        continue;
      };
      let mut cursor = usize::try_from(u32::from(container.start())).unwrap_or(usize::MAX);
      for term in effects {
        let name = term.name.trim();
        if !is_genuine_std(name) {
          continue;
        }
        let Some(range) = find_name_range(&disk.text, container, name, &mut cursor) else {
          continue;
        };
        let key = (
          u32::from(range.start()),
          u32::from(range.end()),
          name.to_owned(),
        );
        if !emitted.insert(key) {
          continue;
        }
        emit_no_std_effect(sink, indexes, &disk.rel, &disk.text, range, name, None);
        any = true;
      }
    }
    let resolved = togi_hir::resolve_body(db, package, file, item.id());
    for (expr_id, resolved_expr) in &resolved.exprs {
      let togi_hir::ResolvedExpr::Operation(target) = resolved_expr else {
        continue;
      };
      if target.module != "core"
        || !is_std_operation(&target.effect, &target.operation)
        || row_flagged.contains(&(index, target.effect.clone()))
      {
        continue;
      }
      let range = body_map.expr_range(*expr_id);
      let key = (
        u32::from(range.start()),
        u32::from(range.end()),
        target.effect.clone(),
      );
      if !emitted.insert(key) {
        continue;
      }
      emit_no_std_effect(
        sink,
        indexes,
        &disk.rel,
        &disk.text,
        range,
        &target.effect,
        Some(&target.operation),
      );
      any = true;
    }
  }
  any
}

/// Report `togi/no-std` for std imports and genuine `std` effect
/// uses under `togi.noStd`.
///
/// When the package at `root` is effectively noStd — explicit
/// `"togi": { "noStd": true }`, or the library default (ADR-0014) —
/// every import or re-export of the std runtime
/// package, every effect-row term naming a `std` prelude effect
/// (`Clock`/`Console`/`Net`/`Random`/`Task`), and every use of
/// their operations is a compile error naming the feature. A
/// user-declared or imported effect of the same name shadows the
/// `std` one (mirroring name resolution) and is not gated; an
/// imported ordinary value of the same name shadows nothing.
/// Only genuine `std`/`core` effects are gated. Returns true when
/// any diagnostic was emitted.
pub fn report_no_std_diagnostics(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  root: &Path,
  sink: &mut DiagSink,
) -> bool {
  if !crate::workspace::no_std_for_path(root) {
    return false;
  }
  let mut any = false;
  for (disk, file) in files.iter().zip(file_ids) {
    let with = togi_hir::module_item_tree_with_source_map(db, *file);
    let tree = &with.tree;
    let map = &with.source_map;
    let indexes = FileIndexes::new(sink, &disk.rel, &disk.text);
    any |= report_no_std_effects_in_file(db, package, disk, *file, tree, map, sink, &indexes);
    let mut cursor = 0_usize;
    for item in &tree.items {
      let Some(source) = crate::workspace::item_specifier(item) else {
        continue;
      };
      if !is_std_specifier(source) {
        continue;
      }
      let (start, end) = disk.text[cursor ..]
        .find(source)
        .map_or((0_usize, 0_usize), |at| {
          cursor += at + source.len();
          (cursor - source.len(), cursor)
        });
      let range = togi_syntax::TextRange::new(
        u32::try_from(start).unwrap_or(u32::MAX).into(),
        u32::try_from(end).unwrap_or(u32::MAX).into(),
      );
      indexes.emit(
        sink,
        &disk.rel,
        &disk.text,
        &BTreeMap::new(),
        &togi_db::Diagnostic::new(
          NO_STD_CODE,
          format!(
            "`{source}` is a std feature, but this package is noStd \
             (libraries default to noStd), so std features are not available under noStd"
          ),
          range,
        )
        .with_hint(
          "remove the `@togi-lang/std` import, or set `togi.noStd: false` \
           in package.json to use std features",
        ),
      );
      any = true;
    }
  }
  any
}

/// Diagnostic code for a general-driver `ctl` handle whose
/// `@togi-lang/std` package cannot be resolved (ADR-0016).
const MISSING_STD_CODE: &str = "togi/missing-std";

/// Why a handle needs the general driver, without blaming `resume`
/// for reasons that are not about it.
const fn driver_reason_phrase(reason: togi_codegen::DriverReason) -> &'static str {
  use togi_codegen::DriverReason;
  match reason {
    DriverReason::ResumeNotTail => "this `ctl` clause does more than end in `resume`",
    DriverReason::ResumeBound => "this `ctl` clause binds its own `resume`",
    DriverReason::ResumeInReturn => "the `return` clause uses `resume`",
    DriverReason::EvalReadsScope => "this `ctl` clause uses `eval`, which reads its scope as text",
    DriverReason::AsyncHandleInSyncGenerator =>
      "this `handle` is async inside a synchronous generator",
    DriverReason::HandledCallsAsyncGenerator =>
      "the handled expression calls an async generator and is not a single call",
    DriverReason::AwaitWithoutAsyncContext =>
      "this `handle` awaits where the enclosing code cannot await",
    DriverReason::ClauseCallsGenerator =>
      "this `ctl` clause calls a generator function or performs a `ctl` operation",
    DriverReason::ClauseCallsAsyncGenerator =>
      "this `ctl` clause calls an async generator inside a synchronous generator",
  }
}

/// Report `ctl` handles that need the general driver.
///
/// Under `noStd` they are `togi/no-std` at the offending `resume`
/// use; in a `std` package where `@togi-lang/std` does not resolve
/// from the file they are `togi/missing-std`. A file outside any
/// package counts as `std`. Returns true when any diagnostic was
/// emitted.
pub fn report_ctl_driver_diagnostics(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  root: &Path,
  sink: &mut DiagSink,
) -> bool {
  let no_std = crate::workspace::no_std_for_path(root);
  let std_resolvable =
    !no_std && togi_types::bare_pkg_resolved_dts(db, package, "@togi-lang/std").is_some();
  if !no_std && std_resolvable {
    return false;
  }
  let mut any = false;
  for (disk, file) in files.iter().zip(file_ids) {
    let needs = togi_codegen::ctl_driver_needs(db, package, *file);
    if needs.is_empty() {
      continue;
    }
    let indexes = FileIndexes::new(sink, &disk.rel, &disk.text);
    for need in needs {
      let with = togi_hir::function_body_with_source_map(db, *file, need.item);
      let range = with
        .source_map
        .expr_ranges
        .get(need.at.index())
        .copied()
        .unwrap_or_else(|| togi_syntax::TextRange::empty(togi_syntax::TextSize::from(0)));
      let phrase = driver_reason_phrase(need.reason);
      if no_std {
        let hint = match need.reason {
          togi_codegen::DriverReason::ResumeNotTail =>
            "make `resume(…)` the last thing on each path through the clause, \
             or set `togi.noStd: false` in package.json to use the general driver \
             from `@togi-lang/std`",
          togi_codegen::DriverReason::ResumeBound =>
            "rename the binding so `resume` still names the handler continuation \
             (`resume(…)` as the last thing on each path), or set `togi.noStd: false` \
             in package.json to use the general driver from `@togi-lang/std`",
          togi_codegen::DriverReason::ResumeInReturn =>
            "remove the `resume` use from the `return` clause, or set \
             `togi.noStd: false` in package.json to use the general driver \
             from `@togi-lang/std`",
          _ =>
            "set `togi.noStd: false` in package.json to use the general driver \
             from `@togi-lang/std`, or restructure the `handle` as an inline loop \
             (every path through a `ctl` clause ends in a tail `resume(…)` or never resumes)",
        };
        indexes.emit(
          sink,
          &disk.rel,
          &disk.text,
          &BTreeMap::new(),
          &togi_db::Diagnostic::new(
            NO_STD_CODE,
            format!(
              "{phrase}, so it needs the general driver from `@togi-lang/std`, \
               but this package is noStd (libraries default to noStd), \
               so std features are not available under noStd"
            ),
            range,
          )
          .with_hint(hint),
        );
      } else {
        indexes.emit(
          sink,
          &disk.rel,
          &disk.text,
          &BTreeMap::new(),
          &togi_db::Diagnostic::new(
            MISSING_STD_CODE,
            format!(
              "{phrase}, so it needs the general driver from `@togi-lang/std`, \
               but `@togi-lang/std` is not installed or cannot be resolved from this file"
            ),
            range,
          )
          .with_hint(
            "install `@togi-lang/std` (for example `npm install @togi-lang/std`), \
             or add it to the package's dependencies in package.json and install again",
          ),
        );
      }
      any = true;
    }
  }
  any
}

/// The full build gate: type, effect-codegen, noStd, general-driver
/// `ctl` handles, and extern diagnostics.
pub fn report_build_gate(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  root: &Path,
  sink: &mut DiagSink,
) -> bool {
  report_diagnostics(db, package, files, file_ids, sink)
    || report_effect_diagnostics(db, package, files, file_ids, sink)
    || report_no_std_diagnostics(db, package, files, file_ids, root, sink)
    || report_ctl_driver_diagnostics(db, package, files, file_ids, root, sink)
    || report_extern_diagnostics(db, package, files, file_ids, root, sink)
}

#[cfg(test)]
mod tests {
  use super::DiagSink;

  #[test]
  fn json_sink_keeps_raw_message_and_encodes_controls() {
    // JSON output is unchanged by terminal escaping: the collected
    // message keeps the raw ESC byte, and JSON encoding spells it.
    let range = togi_syntax::TextRange::new(0_u32.into(), 1_u32.into());
    let diagnostic = togi_db::Diagnostic::new("togi/unsupported", "bad \u{1b} msg", range);
    let mut sink = DiagSink::new(true);
    sink.emit("f.tg", "x\n", &diagnostic);
    let DiagSink::Json(collected) = sink else {
      panic!("json sink expected");
    };
    assert_eq!(collected[0].message, "bad \u{1b} msg");
    let encoded = serde_json::to_string(&collected).unwrap();
    assert!(
      !encoded.as_bytes().contains(&0x1b),
      "raw ESC in JSON: {encoded}"
    );
    assert!(
      encoded.contains("\\u001b"),
      "JSON must encode ESC: {encoded}"
    );
  }

  fn range(start: u32, end: u32) -> togi_syntax::TextRange {
    togi_syntax::TextRange::new(
      togi_syntax::TextSize::from(start),
      togi_syntax::TextSize::from(end),
    )
  }

  fn related_json(sources: &std::collections::BTreeMap<&str, &str>) -> String {
    let main = "import { formatMoney } from './format.tg'\n";
    let diagnostic = togi_db::Diagnostic::new("togi/missing-effects", "performs Js", range(9, 20))
      .with_related("same file", range(9, 20))
      .with_related_location(togi_db::RelatedLocation::with_file(
        "other file",
        "format.tg",
        range(35, 51),
      ));
    let mut sink = DiagSink::new(true);
    sink.emit_with_sources("pricing.tg", main, sources, &diagnostic);
    let DiagSink::Json(collected) = sink else {
      unreachable!("a JSON sink collects");
    };
    serde_json::to_string(&collected).unwrap_or_default()
  }

  #[test]
  fn related_location_in_another_file_gets_its_line_and_column() {
    let sources = std::collections::BTreeMap::from([(
      "format.tg",
      "fn debugLog(msg: String) -> () {\n  console.log(msg)\n}\n",
    )]);
    let json = related_json(&sources);
    assert!(
      json.contains(
        "\"related\":[\
         {\"file\":\"pricing.tg\",\"message\":\"same file\",\"line\":1,\"column\":10,\
         \"range\":{\"start\":9,\"end\":20}},\
         {\"file\":\"format.tg\",\"message\":\"other file\",\"line\":2,\"column\":3,\
         \"range\":{\"start\":35,\"end\":51}}]"
      ),
      "{json}"
    );
  }

  #[test]
  fn related_location_starting_inside_a_character_reports_that_character() {
    let location = togi_db::RelatedLocation::with_file("other file", "o.tg", range(1, 4));
    let sources = std::collections::BTreeMap::from([("o.tg", "é console\n")]);
    let related = super::JsonRelated::from_location("m.tg", "", &sources, &location);
    assert_eq!((related.line, related.column), (Some(1), Some(1)));
  }

  #[test]
  fn line_index_matches_line_column() {
    let sources = [
      "",
      "a",
      "a\n",
      "\n\n",
      "one\r\ntwo\r\nthree",
      "é\n\nabc éé",
      "no newline é",
      "fn f() {\r\n  éé()\r\n}\r\n",
    ];
    for source in sources {
      let index = super::LineIndex::new(source);
      for offset in 0 ..= u32::try_from(source.len() + 5).expect("length") {
        assert_eq!(
          index.line_column(source, offset),
          super::line_column(source, offset),
          "{source:?} at {offset}"
        );
      }
      assert_eq!(
        index.line_column(source, u32::MAX),
        super::line_column(source, u32::MAX),
        "{source:?} at u32::MAX"
      );
    }
  }

  fn scaling_diagnostics(lines: usize) -> (String, Vec<togi_db::Diagnostic>) {
    let mut source = String::new();
    let mut diagnostics = Vec::new();
    for index in 0 .. lines {
      let name = format!("missing{index}");
      let line = format!("fn f{index}() -> Int = {name}\n");
      let start = source.len() + line.find(&name).expect("name offset");
      let end = start + name.len();
      source.push_str(&line);
      let range = togi_syntax::TextRange::new(
        togi_syntax::TextSize::try_from(start).expect("offset"),
        togi_syntax::TextSize::try_from(end).expect("offset"),
      );
      diagnostics.push(togi_db::Diagnostic::new(
        "togi/unresolved-name",
        "unknown",
        range,
      ));
    }
    (source, diagnostics)
  }

  fn text_render_time(lines: usize) -> std::time::Duration {
    let (source, diagnostics) = scaling_diagnostics(lines);
    let prepared = togi_db::diagnostic::PreparedSource::new("m.tg", &source);
    let sources = std::collections::BTreeMap::new();
    let started = std::time::Instant::now();
    for diagnostic in &diagnostics {
      let rendered = diagnostic.render_terminal_with_prepared("m.tg", &source, &sources, &prepared);
      std::hint::black_box(rendered);
    }
    started.elapsed()
  }

  fn json_render_time(lines: usize) -> std::time::Duration {
    let (source, diagnostics) = scaling_diagnostics(lines);
    let prepared = togi_db::diagnostic::PreparedSource::new("m.tg", &source);
    let index = super::LineIndex::new(&source);
    let sources = std::collections::BTreeMap::new();
    let mut sink = DiagSink::new(true);
    let started = std::time::Instant::now();
    for diagnostic in &diagnostics {
      sink.emit_prepared(
        "m.tg",
        &source,
        &sources,
        Some(&index),
        Some(&prepared),
        diagnostic,
      );
    }
    started.elapsed()
  }

  #[test]
  fn rendering_many_diagnostics_is_not_quadratic() {
    let best =
      |run: fn(usize) -> std::time::Duration, lines| (0 .. 3).map(|_| run(lines)).min().unwrap();
    let small = best(text_render_time, 100);
    let large = best(text_render_time, 800);
    println!("text rendering: 100 {small:?}, 800 {large:?}");
    assert!(
      large < small * 28,
      "text rendering 100 took {small:?}, 800 took {large:?}"
    );
    let small = best(json_render_time, 100);
    let large = best(json_render_time, 800);
    println!("json rendering: 100 {small:?}, 800 {large:?}");
    assert!(
      large < small * 28,
      "json rendering 100 took {small:?}, 800 took {large:?}"
    );
  }

  #[test]
  fn related_location_in_a_file_without_source_has_null_line_and_column() {
    let json = related_json(&std::collections::BTreeMap::new());
    assert!(
      json.contains(
        "{\"file\":\"format.tg\",\"message\":\"other file\",\"line\":null,\"column\":null,\
         \"range\":{\"start\":35,\"end\":51}}"
      ),
      "{json}"
    );
  }
}
