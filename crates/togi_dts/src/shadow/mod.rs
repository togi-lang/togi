//! Shadow TypeScript checking (ADR-0019, slice A): run tsrs in-process
//! over a generated shadow `.ts` file and read the results back.
//!
//! The shadow file lives only in an overlay file system: tsrs's bundled
//! TypeScript libraries (`lib.es*.d.ts`, `lib.dom.d.ts`) and the real
//! files under `project_root` (`node_modules`, `@types/*`) come from
//! disk, while the shadow source (and any virtual sibling `.d.ts`
//! files for local togi modules) are served from memory. Semantic
//! diagnostics are collected for the shadow file only, and each named
//! probe binding's type is projected to [`ProjectedType`].

use std::{path::Path, sync::Arc};

use rustc_hash::FxHashMap;
use togi_types::Type;
use tsrs_ast::Node;
use tsrs_compiler::{Context, Program, ProgramOptions, new_compiler_host, new_program};
use tsrs_core::{
  CompilerOptions,
  JsxEmit,
  ModuleKind,
  ModuleResolutionKind,
  P,
  ScriptTarget,
  Tristate,
  collections::OrderedMap,
  tspath::ComparePathsOptions,
};
use tsrs_tsoptions::new_parsed_command_line;
use tsrs_vfs::{FS, bundled};

mod host;
mod inflow;
mod jsdoc;
mod json;
mod project;
mod tsconfig;

use host::OverlayFs;
use inflow::Walk;
pub(crate) use inflow::{Inflow, InflowAt, InflowFault, Member, Members, Outflow};
pub use jsdoc::{JsdocLookup, export_jsdoc, export_jsdoc_lookup};
use project::{collect_probes, join_virtual, normalized_root, project_type, shadow_diagnostic};
use tsconfig::{TsconfigOptions, load_tsconfig};

/// One request to check a generated shadow TypeScript file against the
/// project rooted at `project_root`.
pub struct ShadowCheckRequest<'a> {
  /// Directory holding `node_modules` and any real sibling files.
  pub project_root: &'a Path,
  /// Name of the virtual shadow file, relative to `project_root`
  /// (for example `__togi_shadow__.ts`).
  pub virtual_file_name: &'a str,
  /// The shadow file's TypeScript source.
  pub source: &'a str,
  /// Binding names declared in `source` (for example
  /// `const __togi_probe_0 = ...`) whose types should be projected.
  pub probes: &'a [String],
  /// Per-probe collection origin (ADR-0024), parallel to `probes`:
  /// a probe whose top-level type is an array/map projects to the
  /// live `JsArray`/`JsMap` under [`CollectionOrigin::Live`] and to
  /// the plain `Array`/`Map` under [`CollectionOrigin::Fresh`].
  /// Missing entries default to `Fresh`.
  pub probe_origins: &'a [CollectionOrigin],
  /// Extra virtual files served alongside the shadow file, as
  /// `(name relative to project_root, source)` pairs, for example
  /// `("./local.d.ts", "...")` for a local togi module.
  pub sibling_files: &'a [(&'a str, &'a str)],
}

/// A semantic diagnostic from the shadow file, with a byte range and
/// 1-based line/column into [`ShadowCheckRequest::source`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShadowDiagnostic {
  /// TypeScript error code (for example `2345` for TS2345).
  pub code: u32,
  /// The localized diagnostic message.
  pub message: String,
  /// Byte offset of the start of the span in the shadow source.
  pub start: usize,
  /// Byte offset of the end of the span in the shadow source.
  pub end: usize,
  /// 1-based line of `start`.
  pub line: u32,
  /// 1-based column (in characters from the line start) of `start`.
  pub column: u32,
}

/// A TypeScript type projected into the subset togi can represent.
///
/// Anything outside the subset (records, functions, classes, untagged
/// unions, conditional/mapped types, ...) is [`ProjectedType::Extern`];
/// `unknown` is [`ProjectedType::Unknown`] and `any` is
/// [`ProjectedType::Any`] (audit #54; both were one bucket
/// under ADR-0004 before the boundary probe needed the split).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectedType {
  /// `string` (including string literals).
  String,
  /// `number` (including number literals).
  Number,
  /// `bigint`.
  BigInt,
  /// `boolean`.
  Bool,
  /// `void` (and a bare `undefined`).
  Void,
  /// `never`.
  Never,
  /// `unknown`, or a probe that was not found.
  Unknown,
  /// `any` (kept distinct from `Unknown`: an `any` boundary value
  /// is the sanctioned untyped-package flow, while a top-level
  /// `unknown` probe means an uninferred return-only generic).
  Any,
  /// `Array<T>` / `readonly T[]` / `T[]` projected as a fresh value
  /// (a function return, ADR-0024).
  Array(Box<Self>),
  /// `Array<T>` / `T[]` projected as a live JavaScript reference
  /// (a property read or live binding, ADR-0024): `JsArray<T>`.
  JsArray(Box<Self>),
  /// `T | undefined` / `T | null`.
  Option(Box<Self>),
  /// `Promise<T>` (and `PromiseLike<T>`).
  Promise(Box<Self>),
  /// `Map<K, V>` projected as a fresh value (ADR-0024).
  Map(Box<Self>, Box<Self>),
  /// `Map<K, V>` projected as a live JavaScript reference:
  /// `JsMap<K, V>` (ADR-0024).
  JsMap(Box<Self>, Box<Self>),
  /// `Set<T>`.
  Set(Box<Self>),
  /// A tuple type `[A, B, ...]`.
  Tuple(Vec<Self>),
  /// Any other (extern) type.
  Extern,
}

/// Where a probed extern collection value came from (ADR-0024).
///
/// `.d.ts` does not say whether a `T[]` is fresh or live, so the
/// caller — which sees the togi syntax — supplies the origin and
/// the shadow translation projects accordingly. Only the probe's
/// top-level array/map type is affected; nested collections keep
/// their plain projection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollectionOrigin {
  /// A function return value: assumed fresh, projects to the plain
  /// `Array<T>` / `Map<K, V>`.
  #[default]
  Fresh,
  /// A property read or live binding: assumed kept and mutated by
  /// JavaScript, projects to `JsArray<T>` / `JsMap<K, V>`.
  Live,
}

/// The outcome of [`check_shadow_ts`].
pub struct ShadowCheckResult {
  /// Semantic diagnostics for the shadow file only, in source order.
  pub diagnostics: Vec<ShadowDiagnostic>,
  /// `(probe name, projected type)` in the order probes were requested.
  /// A probe with no matching binding projects to `Unknown`.
  pub probe_types: Vec<(String, ProjectedType)>,
}

/// Checks `req.source` as shadow TypeScript against the real project
/// at `project_root`, using tsrs in-process.
///
/// Each call builds a fresh TypeScript program over the bundled
/// libraries plus `project_root/node_modules`; there is no caching
/// between calls in this slice.
#[must_use]
pub fn check_shadow_ts(req: &ShadowCheckRequest<'_>) -> ShadowCheckResult {
  check_shadow_inflows(req, &[], &[], &|_| Vec::new(), false).0
}

// How many shadow TypeScript programs this thread has built
// (tests only): proves a clean module runs one check, not two.
#[cfg(test)]
thread_local! {
  static SHADOW_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn shadow_runs_reset() {
  SHADOW_RUNS.with(|runs| runs.set(0));
}

#[cfg(test)]
pub(crate) fn shadow_runs() -> usize {
  SHADOW_RUNS.with(std::cell::Cell::get)
}

/// [`check_shadow_ts`], and the fault of each of `inflows`.
/// `branded` selects the branded second pass: a `NotInt` fault is
/// reported only where the value's type does not carry the brand
/// (see `inflow::Walk::node_fault`).
#[allow(
  clippy::type_complexity,
  reason = "the check result plus one fault or verdict per inflow/outflow, in request order"
)]
pub(crate) fn check_shadow_inflows(
  req: &ShadowCheckRequest<'_>,
  inflows: &[Inflow],
  outflows: &[Outflow],
  members: &Members<'_>,
  branded: bool,
) -> (
  ShadowCheckResult,
  Vec<Option<(InflowFault, Type)>>,
  Vec<bool>,
) {
  #[cfg(test)]
  SHADOW_RUNS.with(|runs| runs.set(runs.get() + 1));
  let root = normalized_root(req.project_root);
  let shadow_path = join_virtual(&root, req.virtual_file_name);

  let ctx = Context::default();
  let (program, file) =
    match build_shadow_program(&ctx, &root, &shadow_path, req.source, req.sibling_files) {
      Ok(pair) => pair,
      Err(message) => return (failed(&message), Vec::new(), Vec::new()),
    };

  // Syntactic diagnostics first (#53): a shadow source tsrs
  // cannot parse (a togi-valid identifier that is a TS keyword)
  // must fail closed, not vanish into an empty semantic list.
  let mut diagnostics: Vec<ShadowDiagnostic> = program
    .get_syntactic_diagnostics(&ctx, Some(file))
    .iter()
    .filter(|diagnostic| diagnostic.file() == Some(file))
    .map(|diagnostic| shadow_diagnostic(diagnostic, req.source))
    .collect();
  diagnostics.extend(
    program
      .get_semantic_diagnostics(&ctx, Some(file))
      .iter()
      .filter(|diagnostic| diagnostic.file() == Some(file))
      .map(|diagnostic| shadow_diagnostic(diagnostic, req.source)),
  );

  let mut probe_nodes: FxHashMap<String, P<Node>> = FxHashMap::default();
  for &statement in file.statements().nodes() {
    collect_probes(statement, req.probes, &mut probe_nodes);
  }

  let mut checker = program.get_type_checker(&ctx);
  let mut probe_types = Vec::with_capacity(req.probes.len());
  for (index, probe) in req.probes.iter().enumerate() {
    let origin = req.probe_origins.get(index).copied().unwrap_or_default();
    let projected = probe_nodes
      .get(probe.as_str())
      .map_or(ProjectedType::Unknown, |&node| {
        let ty = checker.get_type_at_location(node);
        project_type(&mut checker, ty, 0, origin)
      });
    probe_types.push((probe.clone(), projected));
  }
  let locate = |at: &InflowAt| -> Option<P<tsrs_ast::Node>> {
    match at {
      InflowAt::Probe(name) => probe_nodes.get(name.as_str()).copied(),
      InflowAt::Expression(ranges) => ranges.iter().find_map(|&(start, end)| {
        file
          .statements()
          .nodes()
          .iter()
          .find_map(|&statement| inflow::expression_at(file, statement, start, end))
      }),
    }
  };
  let faults = inflows
    .iter()
    .map(|inflow| {
      let node = locate(&inflow.at)?;
      Walk::new(&mut checker, program, members, branded).node_fault(node, &inflow.into)
    })
    .collect();
  let outflow_faults = outflows
    .iter()
    .map(|outflow| {
      let (Some(call_node), Some(arg_node)) = (locate(&outflow.call_at), locate(&outflow.arg_at))
      else {
        return false;
      };
      Walk::new(&mut checker, program, members, branded).outflow_fault(
        call_node,
        arg_node,
        outflow.position,
      )
    })
    .collect();
  drop(checker);

  let result = ShadowCheckResult {
    diagnostics,
    probe_types,
  };
  (result, faults, outflow_faults)
}

/// The default shadow libraries when no tsconfig sets `lib` (the
/// shadow checker reads no `target`, so a config setting only
/// `target` takes this default too): the newest bundled numbered
/// ES library — the greatest `lib.es<year>.d.ts` in tsrs's bundled
/// names, so a tsrs bump widens the default without a code change —
/// plus the DOM libraries. A stale fixed default (es2022) rejected
/// current methods such as `Array.prototype.toSorted` (ES2023,
/// ADR-0024) and `Object.groupBy` (ES2024).
fn default_shadow_lib() -> Vec<String> {
  let newest = bundled::LIB_NAMES
    .iter()
    .filter_map(|name| {
      name
        .strip_prefix("lib.es")
        .and_then(|rest| rest.strip_suffix(".d.ts"))
        .and_then(|digits| digits.parse::<u32>().ok())
    })
    .max();
  let es = newest.map_or_else(|| "es2022".to_owned(), |year| format!("es{year}"));
  vec![
    es,
    "dom".to_owned(),
    "dom.iterable".to_owned(),
    "dom.asynciterable".to_owned(),
  ]
}

/// Builds a tsrs program over a virtual shadow `source` file at
/// `root` (plus any virtual siblings) and returns the program with
/// the bound shadow source file. Real files under `root` (the
/// bundled libraries, `node_modules`, `@types/*`) come from disk;
/// see [`check_shadow_ts`] for the module doc.
fn build_shadow_program(
  ctx: &Context,
  root: &str,
  shadow_path: &str,
  source: &str,
  sibling_files: &[(&str, &str)],
) -> Result<(&'static Program, P<tsrs_ast::SourceFile>), String> {
  let mut files: FxHashMap<String, String> = FxHashMap::default();
  files.insert(shadow_path.to_owned(), source.to_owned());
  for (name, text) in sibling_files {
    files.insert(join_virtual(root, name), (*text).to_owned());
  }
  let fs: Arc<dyn FS> = Arc::new(OverlayFs::new(files));
  let host = new_compiler_host(
    root,
    Arc::clone(&fs),
    &bundled::lib_path(),
    None,
    None,
    None,
  );

  // The project's nearest `tsconfig.json` (walking up from
  // `root`, stopping at the filesystem root or a
  // `node_modules` boundary) overrides the hardcoded defaults for
  // `lib`, `types`, `typeRoots`, `baseUrl`, and `paths`; anything it
  // does not set keeps the bundled default libraries (see
  // `default_shadow_lib`) and the ambient `@types/*` auto-discovery below.
  let tsconfig = load_tsconfig(Path::new(root));
  let (types, type_roots) = shadow_types(tsconfig.as_ref(), Path::new(root));
  let lib = tsconfig
    .as_ref()
    .and_then(|config| config.lib.clone())
    .unwrap_or_else(default_shadow_lib);
  let options = shadow_options(tsconfig.as_ref(), lib, types, type_roots);
  let parsed = new_parsed_command_line(
    P::new(options),
    vec![shadow_path.to_owned()],
    Vec::new(),
    ComparePathsOptions {
      use_case_sensitive_file_names: true,
      current_directory: root.to_owned(),
    },
  );

  let program = new_program(ctx, ProgramOptions::new(P::new(parsed), host))
    .map_err(|error| format!("failed to create TypeScript program: {error:?}"))?;
  program.bind_source_files();
  let file = program
    .get_source_file(shadow_path)
    .ok_or_else(|| "shadow file is not in the TypeScript program".to_owned())?;
  Ok((program, file))
}

/// The result for a request that could not build a program at all: no
/// probes resolved, one synthetic diagnostic at the shadow start.
fn failed(message: &str) -> ShadowCheckResult {
  ShadowCheckResult {
    diagnostics: vec![ShadowDiagnostic {
      code: 0,
      message: message.to_owned(),
      start: 0,
      end: 0,
      line: 1,
      column: 1,
    }],
    probe_types: Vec::new(),
  }
}

/// The shadow program's compiler options: strict, bundler
/// resolution against the real project, honoring the tsconfig
/// `lib`/`types`/`paths`/`jsx` subset.
fn shadow_options(
  tsconfig: Option<&TsconfigOptions>,
  lib: Vec<String>,
  types: Option<Vec<String>>,
  type_roots: Option<Vec<String>>,
) -> CompilerOptions {
  let paths = tsconfig.and_then(|config| {
    config.paths.as_ref().map(|entries| {
      let mut map: OrderedMap<String, Option<Vec<String>>> = OrderedMap::default();
      for (pattern, substitutions) in entries {
        map.insert(pattern.clone(), Some(substitutions.clone()));
      }
      Arc::new(map)
    })
  });
  let (jsx, jsx_import_source) = shadow_jsx(tsconfig);
  CompilerOptions {
    strict: Tristate::True,
    strict_null_checks: Tristate::True,
    no_implicit_any: Tristate::True,
    strict_function_types: Tristate::True,
    no_implicit_this: Tristate::True,
    // Index-signature reads are `T | undefined` (#54): an
    // unchecked `idx['missing']` into a concrete binding errors
    // instead of silently typing `undefined` as the element type.
    no_unchecked_indexed_access: Tristate::True,
    no_emit: Tristate::True,
    skip_lib_check: Tristate::True,
    target: ScriptTarget::ES2022,
    module: ModuleKind::ES_NEXT,
    module_resolution: ModuleResolutionKind::BUNDLER,
    lib: Some(lib),
    types,
    type_roots,
    base_url: tsconfig
      .and_then(|config| config.base_url.clone())
      .unwrap_or_default(),
    paths,
    paths_base_path: tsconfig.map_or_else(String::new, |config| config.paths_base_path.clone()),
    jsx,
    jsx_import_source,
    ..CompilerOptions::default()
  }
}

/// The `jsx`/`jsxImportSource` pair for the shadow program: the
/// project's tsconfig wins (`preserve`/`react-native` kept as-is;
/// classic `react` is checked as `react-jsx` because the shadow file
/// has no in-scope `React` factory, while prop checking is the
/// same); with no setting, automatic runtime from `react`.
fn shadow_jsx(config: Option<&TsconfigOptions>) -> (JsxEmit, String) {
  let Some(config) = config else {
    return (JsxEmit::REACT_JSX, "react".to_owned());
  };
  let source = config
    .jsx_import_source
    .clone()
    .unwrap_or_else(|| "react".to_owned());
  match config.jsx.as_deref() {
    Some("preserve") => (JsxEmit::PRESERVE, String::new()),
    Some("react-native") => (JsxEmit::REACT_NATIVE, String::new()),
    Some("react-jsxdev") => (JsxEmit::REACT_JSX_DEV, source),
    _ => (JsxEmit::REACT_JSX, source),
  }
}

/// Ambient `@types` packages the shadow program loads explicitly
/// (when no tsconfig `types` says otherwise) so their globals
/// resolve from the real package instead of failing as uninstalled:
/// `node` (`process`, `Buffer`, …), `bun` (the `Bun` global), and
/// `deno` (the `Deno` global, when `@types/deno` is installed).
const AMBIENT_TYPE_NAMES: &[&str] = &["node", "bun", "deno"];

/// Candidate `@types` entry names for an ambient global group.
fn ambient_candidate_entries(name: &str) -> &'static [&'static str] {
  match name {
    "bun" => &["bun", "bun-types"],
    "node" => &["node"],
    "deno" => &["deno"],
    _ => &[],
  }
}

/// Finds a single `@types`-style `entry` directory either in
/// `explicit_roots` (when tsconfig sets `typeRoots`) or by walking
/// `node_modules/@types` from `root` upward.
fn find_entry_in_roots(
  root: &Path,
  explicit_roots: Option<&[String]>,
  entry: &str,
) -> Option<String> {
  if let Some(roots) = explicit_roots {
    return roots
      .iter()
      .find(|dir| Path::new(dir).join(entry).is_dir())
      .cloned();
  }
  let mut current: Option<&Path> = Some(root);
  while let Some(dir) = current {
    let types_dir = dir.join("node_modules").join("@types");
    if types_dir.join(entry).is_dir() {
      return Some(types_dir.to_string_lossy().replace('\\', "/"));
    }
    current = dir.parent();
  }
  None
}

/// The type root holding an installed entry for `name` (respecting
/// `explicit_roots` when set, otherwise `node_modules/@types`), as
/// `(root, types entry)`.
fn find_types_entry(
  root: &Path,
  explicit_roots: Option<&[String]>,
  name: &str,
) -> Option<(String, String)> {
  for entry in ambient_candidate_entries(name) {
    if let Some(dir) = find_entry_in_roots(root, explicit_roots, entry) {
      return Some((dir, (*entry).to_owned()));
    }
  }
  None
}

/// Whether the unscoped `bun-types` package is installed at or above
/// `root` (its types load only when a tsconfig `types` entry names
/// `"bun-types"`).
fn bun_types_package_installed(root: &Path) -> bool {
  let mut current: Option<&Path> = Some(root);
  while let Some(dir) = current {
    if dir.join("node_modules/bun-types").is_dir() {
      return true;
    }
    current = dir.parent();
  }
  false
}

/// Whether an explicit `tsconfig.types` entry actually resolves
/// under `root` and `explicit_roots`.
fn explicit_type_entry_resolves(
  root: &Path,
  explicit_roots: Option<&[String]>,
  entry: &str,
) -> bool {
  find_entry_in_roots(root, explicit_roots, entry).is_some()
    || (entry == "bun-types" && explicit_roots.is_none() && bun_types_package_installed(root))
}

/// Whether the shadow program will load real ambient types for
/// `name` (`"bun"`/`"deno"`/…) from `root`: an installed entry
/// reachable from the effective `typeRoots` (or `node_modules/bun-types`
/// when `types` explicitly names `"bun-types"`) and — when tsconfig
/// sets `types` explicitly — named there with a resolving entry.
/// Callers emitting a fallback `declare const …: any` use this to
/// never shadow real types.
pub(crate) fn ambient_types_will_load(root: &Path, name: &str) -> bool {
  let tsconfig = load_tsconfig(root);
  let explicit_roots = tsconfig
    .as_ref()
    .and_then(|config| config.type_roots.as_deref());
  let candidates = ambient_candidate_entries(name);
  tsconfig
    .as_ref()
    .and_then(|config| config.types.as_deref())
    .map_or_else(
      || find_types_entry(root, explicit_roots, name).is_some(),
      |types| {
        types.iter().any(|entry| {
          candidates.contains(&entry.as_str())
            && explicit_type_entry_resolves(root, explicit_roots, entry)
        })
      },
    )
}

/// The `types`/`typeRoots` pair for the shadow program: explicit
/// tsconfig values win; otherwise, when an ambient `@types` package
/// (`node`/`bun`/`deno`, see [`AMBIENT_TYPE_NAMES`]) is installed
/// in the effective type roots, include it explicitly so its
/// ambient declarations and globals resolve from the real package
/// instead of failing as uninstalled.
fn shadow_types(
  tsconfig: Option<&TsconfigOptions>,
  root: &Path,
) -> (Option<Vec<String>>, Option<Vec<String>>) {
  let explicit_roots = tsconfig.and_then(|config| config.type_roots.clone());
  let found: Vec<(String, String)> = AMBIENT_TYPE_NAMES
    .iter()
    .filter_map(|&name| find_types_entry(root, explicit_roots.as_deref(), name))
    .collect();
  let type_roots = explicit_roots.or_else(|| {
    let mut roots: Vec<String> = Vec::new();
    for (dir, _) in &found {
      if !roots.contains(dir) {
        roots.push(dir.clone());
      }
    }
    (!roots.is_empty()).then_some(roots)
  });
  let explicit_types = tsconfig.and_then(|config| config.types.clone());
  let types = explicit_types.or_else(|| {
    let entries: Vec<String> = found.into_iter().map(|(_, entry)| entry).collect();
    (!entries.is_empty()).then_some(entries)
  });
  (types, type_roots)
}

#[cfg(test)]
mod tests;
