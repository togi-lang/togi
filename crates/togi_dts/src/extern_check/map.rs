use std::{collections::BTreeSet, path::Path};

use rustc_hash::FxHashMap;
use togi_db::{Db, Diagnostic, Package, SourceFile};
use togi_hir::{Item, ItemId, ModuleItemTree};
use togi_syntax::TextRange;
use togi_types::Type;

use super::{
  EXTERN_TYPE_ERROR_CODE,
  emit::source_names,
  paths::{normalize_path, quoted_name},
};

/// Parameter types of every togi function callable by bare name from
/// this module: its own `fn` items and `fn`s imported from `.tg`
/// modules. Used for call-argument boundary checks.
pub(super) fn togi_fn_params(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &ModuleItemTree,
  file_path: &str,
) -> FxHashMap<String, Vec<(String, Option<Type>)>> {
  let mut out: FxHashMap<String, Vec<(String, Option<Type>)>> = FxHashMap::default();
  let params_of = |file: SourceFile, item: ItemId| -> Vec<(String, Option<Type>)> {
    togi_types::item_signature(db, package, file, item)
      .params
      .iter()
      .map(|param| (param.name.clone(), param.ty.clone()))
      .collect()
  };
  for item in &tree.items {
    if let Item::Function(fn_item) = item {
      let params = params_of(file, fn_item.id);
      out.insert(fn_item.name.clone(), params.clone());
      out.insert(fn_item.js_name(), params);
    }
  }
  let parent = file_path.rsplit_once('/').map_or("", |(dir, _)| dir);
  for item in &tree.items {
    let Item::Import(import) = item else { continue };
    let Some(spec) = &import.source else { continue };
    if !togi_hir::is_togi_specifier(spec) {
      continue;
    }
    let module_path = normalize_path(&Path::new(parent).join(spec))
      .to_string_lossy()
      .replace('\\', "/");
    let Some(foreign) = togi_db::package_file(db, package, module_path) else {
      continue;
    };
    let foreign_tree = togi_hir::module_item_tree(db, foreign);
    for binding in &import.bindings {
      for item in &foreign_tree.items {
        if let Item::Function(fn_item) = item
          && fn_item.name == binding.imported
        {
          out.insert(binding.local.clone(), params_of(foreign, fn_item.id));
        }
      }
    }
  }
  out
}

/// Maps shadow diagnostics to togi diagnostics, dropping
/// uninstalled-package noise (`TS2307`), unknown JS globals the bundled libs do not declare
/// (`process` without `@types/node`, `TS2304`/`TS2580`), and any
/// diagnostic not overlapping a recorded interaction span.
pub(super) fn map_diagnostics(
  diagnostics: &[crate::shadow::ShadowDiagnostic],
  spans: &[(usize, usize, TextRange)],
) -> Vec<Diagnostic> {
  let mut seen: BTreeSet<(u32, u32, u32)> = BTreeSet::new();
  let mut out: Vec<Diagnostic> = Vec::new();
  let mut fallback_used = false;
  for diagnostic in diagnostics {
    if diagnostic.code == 2307 {
      continue;
    }
    // No JSX type definitions installed at all: tsrs cannot check
    // JSX props, and every JSX diagnostic is about the missing
    // namespace/runtime rather than the element itself.
    if matches!(diagnostic.code, 7026)
      || (diagnostic.code == 2503 && diagnostic.message.contains("JSX"))
      || (diagnostic.code == 2875 && diagnostic.message.contains("jsx-runtime"))
    {
      continue;
    }
    if matches!(diagnostic.code, 2304 | 2580 | 2591)
      && quoted_name(&diagnostic.message)
        .is_some_and(|name| togi_hir::JS_GLOBALS.contains(&name) || matches!(name, "JSX" | "React"))
    {
      continue;
    }
    // Fail closed (#53): a shadow syntax error (TS1xxx) or a
    // program-creation failure (code 0, reported at offset 0) that
    // lands outside every recorded span still surfaces once,
    // mapped to the smallest recorded span, instead of dropping
    // the whole shadow verdict.
    let range = match mapped_range(diagnostic.start, diagnostic.end, spans) {
      Some(range) => range,
      None if diagnostic.code < 2000 && !fallback_used => {
        fallback_used = true;
        match spans.iter().min_by_key(|span| span.1 - span.0) {
          Some((_, _, range)) => *range,
          None => continue,
        }
      },
      None => continue,
    };
    let start = u32::from(range.start());
    let end = u32::from(range.end());
    if !seen.insert((diagnostic.code, start, end)) {
      continue;
    }
    // De-duplicate identical findings at the same range that only
    // differ by the code a nested/outer emission produced twice.
    let message = if diagnostic.code == 7016 {
      untyped_package(quoted_name(&diagnostic.message).unwrap_or_default())
    } else {
      format!(
        "TS{}: {}",
        diagnostic.code,
        source_names(&diagnostic.message)
      )
    };
    out.push(Diagnostic::new(EXTERN_TYPE_ERROR_CODE, message, range));
  }
  out
}

/// The error for an installed package that declares no types: its
/// values would be `any`, which togi does not have (ADR-0004).
fn untyped_package(specifier: &str) -> String {
  let package = togi_types::split_bare(specifier).map_or_else(|| specifier.to_owned(), |it| it.0);
  let types = package
    .strip_prefix('@')
    .map_or_else(|| package.clone(), |scoped| scoped.replacen('/', "__", 1));
  format!(
    "package `{package}` has no TypeScript types, so togi cannot check what it returns. \
     Install `@types/{types}` if it exists. Otherwise write a `.d.ts` file and map `{specifier}` \
     to it in `compilerOptions.paths` of `tsconfig.json`"
  )
}

pub(super) fn mapped_range(
  start: usize,
  end: usize,
  spans: &[(usize, usize, TextRange)],
) -> Option<TextRange> {
  // An exact shadow-range match wins (assignment spans record the
  // target's shadow range against the value's togi range, since
  // tsrs points TS2322 at the target); among exact matches the
  // last recorded span is the most specific emission. Otherwise
  // the smallest containing/overlapping span wins, as before.
  let mut best: Option<(bool, usize, &(usize, usize, TextRange))> = None;
  for (index, span) in spans.iter().enumerate() {
    let contains = start >= span.0 && start < span.1.max(span.0 + 1);
    let overlaps = start < span.1 && end > span.0;
    if !(contains || overlaps) {
      continue;
    }
    let exact = span.0 == start && span.1 == end;
    let replace = match best {
      None => true,
      Some((best_exact, best_index, best_span)) =>
        if exact != best_exact {
          exact
        } else if exact {
          index > best_index
        } else {
          span.1 - span.0 < best_span.1 - best_span.0
        },
    };
    if replace {
      best = Some((exact, index, span));
    }
  }
  best.map(|(_, _, span)| span.2)
}
