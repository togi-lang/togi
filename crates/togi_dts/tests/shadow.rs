//! Integration tests for the shadow TypeScript engine (ADR-0019
//! slice A): real tsrs checking of JS built-ins, `node_modules`
//! `.d.ts` resolution, and virtual sibling files.

use std::{
  path::PathBuf,
  sync::atomic::{AtomicU32, Ordering},
  time::Instant,
};

use togi_dts::shadow::{CollectionOrigin, ProjectedType, ShadowCheckRequest, check_shadow_ts};

/// A temporary project root, removed on drop.
struct TempProject {
  root: PathBuf,
}

impl TempProject {
  fn new() -> Self {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root =
      std::env::temp_dir().join(format!("togi-shadow-test-{}-{unique}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("create temp project root");
    Self { root }
  }

  fn write(&self, relative: &str, text: &str) {
    let path = self.root.join(relative);
    if let Some(parent) = path.parent() {
      std::fs::create_dir_all(parent).expect("create temp project directory");
    }
    std::fs::write(&path, text).expect("write temp project file");
  }

  fn check<'a>(
    &'a self,
    source: &'a str,
    probes: &'a [String],
    siblings: &'a [(&'a str, &'a str)],
  ) -> togi_dts::shadow::ShadowCheckResult {
    check_shadow_ts(&ShadowCheckRequest {
      project_root: &self.root,
      virtual_file_name: "__togi_shadow__.ts",
      source,
      probes,
      probe_origins: &[],
      sibling_files: siblings,
    })
  }

  fn check_source(&self, source: &str) -> togi_dts::shadow::ShadowCheckResult {
    self.check(source, &probe_names(), &[])
  }

  fn check_with_origins(
    &self,
    source: &str,
    probes: &[String],
    origins: &[CollectionOrigin],
  ) -> togi_dts::shadow::ShadowCheckResult {
    check_shadow_ts(&ShadowCheckRequest {
      project_root: &self.root,
      virtual_file_name: "__togi_shadow__.ts",
      source,
      probes,
      probe_origins: origins,
      sibling_files: &[],
    })
  }
}

impl Drop for TempProject {
  fn drop(&mut self) {
    let _ = std::fs::remove_dir_all(&self.root);
  }
}

fn probe_names() -> Vec<String> {
  vec!["__togi_probe_0".to_owned()]
}

fn probe_type(result: &togi_dts::shadow::ShadowCheckResult) -> ProjectedType {
  result
    .probe_types
    .iter()
    .find(|(name, _)| name == "__togi_probe_0")
    .map_or_else(
      || panic!("probe missing: {:?}", result.probe_types),
      |(_, ty)| ty.clone(),
    )
}

fn assert_no_diagnostics(result: &togi_dts::shadow::ShadowCheckResult) {
  assert!(
    result.diagnostics.is_empty(),
    "expected no diagnostics, got: {:?}",
    result.diagnostics
  );
}

#[test]
fn newest_bundled_es_lib_is_the_default_without_tsconfig_lib() {
  // No tsconfig at all: the newest bundled numbered ES library (plus
  // the DOM ones) is the default, so ES2023 `toSorted` (ADR-0024)
  // and ES2024 `Object.groupBy` check instead of being rejected
  // against a stale es2022 default.
  let project = TempProject::new();
  let result = project.check_source(
    "const xs: number[] = [3, 1, 2];\n\
     const ys = xs.toSorted();\n\
     const grouped = Object.groupBy([1, 2, 3], (n) => (n > 1 ? 'big' : 'small'));\n\
     const __togi_probe_0 = ys.length + Object.keys(grouped).length;\n",
  );
  assert_no_diagnostics(&result);
  assert_eq!(probe_type(&result), ProjectedType::Number);
}

#[test]
fn newest_bundled_es_lib_is_the_default_with_tsconfig_without_lib() {
  // A tsconfig that sets no `lib` (and no `target`) gets the same
  // newest-bundled default.
  let project = TempProject::new();
  project.write(
    "tsconfig.json",
    "{ \"compilerOptions\": { \"strict\": true } }\n",
  );
  let result = project.check_source(
    "const xs: number[] = [3, 1, 2];\n\
     const __togi_probe_0 = xs.toSorted();\n",
  );
  assert_no_diagnostics(&result);
  assert_eq!(
    probe_type(&result),
    ProjectedType::Array(Box::new(ProjectedType::Number))
  );
}

#[test]
fn builtin_string_repeat_ok() {
  let project = TempProject::new();
  let result = project.check_source("const __togi_probe_0 = 'hi'.repeat(3);\n");
  assert_no_diagnostics(&result);
  assert_eq!(probe_type(&result), ProjectedType::String);
}

#[test]
fn builtin_string_repeat_rejects_string_argument() {
  let project = TempProject::new();
  let source = "const __togi_probe_0 = 'hi'.repeat('bad');\n";
  let result = project.check_source(source);
  assert_eq!(result.diagnostics.len(), 1, "{:?}", result.diagnostics);
  let diagnostic = &result.diagnostics[0];
  assert_eq!(diagnostic.code, 2345, "{diagnostic:?}");
  assert_eq!(diagnostic.line, 1);
  assert!(
    source[diagnostic.start .. diagnostic.end].contains("bad"),
    "span {}..{} should cover the bad argument in {source:?}",
    diagnostic.start,
    diagnostic.end
  );
  assert_ne!(diagnostic.message, "");
}

#[test]
fn builtin_array_flat_map() {
  let project = TempProject::new();
  let result = project.check_source("const __togi_probe_0 = [1, 2].flatMap((x) => [x, x * 2]);\n");
  assert_no_diagnostics(&result);
  assert_eq!(
    probe_type(&result),
    ProjectedType::Array(Box::new(ProjectedType::Number))
  );
}

#[test]
fn builtin_map_get_is_option() {
  let project = TempProject::new();
  let result = project.check_source("const __togi_probe_0 = new Map<string, number>().get('a');\n");
  assert_no_diagnostics(&result);
  assert_eq!(
    probe_type(&result),
    ProjectedType::Option(Box::new(ProjectedType::Number))
  );
}

#[test]
fn builtin_json_parse_is_any() {
  // `JSON.parse` returns `any`, which projects to `Any` (audit
  // #54: kept distinct from `unknown` so an uninferred
  // return-only generic can be told from an `any` value).
  let project = TempProject::new();
  let result = project.check_source("const __togi_probe_0 = JSON.parse('{}');\n");
  assert_no_diagnostics(&result);
  assert_eq!(probe_type(&result), ProjectedType::Any);
}

const FAKE_FS_DTS: &str = "\
export declare function readFile(path: string, encoding: 'utf8'): Promise<string>;\n\
export declare function readFile(\n\
  path: string,\n\
  options: { encoding: 'utf8' },\n\
): Promise<string>;\n\
export declare function readFile(path: string): Promise<Uint8Array>;\n";

#[test]
fn node_modules_read_file_overload_resolves() {
  let project = TempProject::new();
  project.write("node_modules/fake-fs/index.d.ts", FAKE_FS_DTS);
  let result = project.check_source(
    "import { readFile } from 'fake-fs';\n\
     const __togi_probe_0 = readFile('a.txt', 'utf8');\n",
  );
  assert_no_diagnostics(&result);
  assert_eq!(
    probe_type(&result),
    ProjectedType::Promise(Box::new(ProjectedType::String))
  );
}

#[test]
fn node_modules_read_file_rejects_bad_arguments() {
  let project = TempProject::new();
  project.write("node_modules/fake-fs/index.d.ts", FAKE_FS_DTS);
  let result = project.check_source(
    "import { readFile } from 'fake-fs';\n\
     const __togi_probe_0 = readFile(123, true);\n",
  );
  assert!(!result.diagnostics.is_empty(), "expected a diagnostic");
  assert!(
    result
      .diagnostics
      .iter()
      .any(|diagnostic| diagnostic.line == 2),
    "{:?}",
    result.diagnostics
  );
}

const FAKE_ZOD_DTS: &str = "\
export interface ZodString {\n\
  parse(input: unknown): string;\n\
}\n\
export interface ZodObject {\n\
  parse(input: unknown): { name: string };\n\
}\n\
export declare const z: {\n\
  string(): ZodString;\n\
  object(shape: Record<string, ZodString>): ZodObject;\n\
};\n";

#[test]
fn node_modules_zod_parse_resolves_cleanly() {
  let project = TempProject::new();
  project.write("node_modules/fake-zod/index.d.ts", FAKE_ZOD_DTS);
  let result = project.check_source(
    "import { z } from 'fake-zod';\n\
     const input: unknown = null;\n\
     const __togi_probe_0 = z.object({ name: z.string() }).parse(input);\n",
  );
  assert_no_diagnostics(&result);
  assert_eq!(probe_type(&result), ProjectedType::Extern);
}

#[test]
fn node_modules_zod_rejects_bad_shape() {
  let project = TempProject::new();
  project.write("node_modules/fake-zod/index.d.ts", FAKE_ZOD_DTS);
  let result = project.check_source(
    "import { z } from 'fake-zod';\n\
     const __togi_probe_0 = z.object({ name: 123 });\n",
  );
  assert!(
    !result.diagnostics.is_empty(),
    "expected a diagnostic for a non-schema shape value"
  );
}

#[test]
fn virtual_sibling_declaration_file_resolves() {
  let project = TempProject::new();
  let siblings: [(&str, &str); 1] = [(
    "./local.d.ts",
    "export declare function shout(s: string): string;\n",
  )];
  let result = project.check(
    "import { shout } from './local';\nconst __togi_probe_0 = shout('hi');\n",
    &probe_names(),
    &siblings,
  );
  assert_no_diagnostics(&result);
  assert_eq!(probe_type(&result), ProjectedType::String);
}

const MATH_DTS: &str = "export declare function double(n: number): number;\n";

#[test]
fn tsconfig_paths_alias_resolves_aliased_dts_import() {
  // The nearest `tsconfig.json`'s `paths` (here with JSONC comments
  // and trailing commas) must be honored by the shadow checker:
  // `@util/math` resolves to `src/util/math.d.ts` under `baseUrl`.
  let project = TempProject::new();
  project.write("src/util/math.d.ts", MATH_DTS);
  project.write(
    "tsconfig.json",
    "{\n\
     // path aliases\n\
     \"compilerOptions\": {\n\
       \"baseUrl\": \".\",\n\
       \"paths\": {\n\
         \"@util/*\": [\"./src/util/*\"],\n\
       },\n\
     },\n\
     }\n",
  );
  let result = project
    .check_source("import { double } from '@util/math';\nconst __togi_probe_0 = double(21);\n");
  assert_no_diagnostics(&result);
  assert_eq!(probe_type(&result), ProjectedType::Number);
}

#[test]
fn tuple_and_set_probes() {
  let project = TempProject::new();
  let result = project.check(
    "const __togi_probe_0: [string, number] = ['a', 1];\n\
     const __togi_probe_1 = new Set<string>(['a']);\n",
    &["__togi_probe_0".to_owned(), "__togi_probe_1".to_owned()],
    &[],
  );
  assert_no_diagnostics(&result);
  assert_eq!(result.probe_types, vec![
    (
      "__togi_probe_0".to_owned(),
      ProjectedType::Tuple(vec![ProjectedType::String, ProjectedType::Number])
    ),
    (
      "__togi_probe_1".to_owned(),
      ProjectedType::Set(Box::new(ProjectedType::String))
    ),
  ]);
}

#[test]
fn collection_origin_distinguishes_property_read_from_return() {
  // ADR-0024: the same `number[]` TS type projects to live
  // `JsArray` for a property read and plain `Array` for a return.
  let project = TempProject::new();
  project.write("node_modules/libpkg/package.json", "{\"name\":\"libpkg\"}");
  project.write(
    "node_modules/libpkg/index.d.ts",
    "export interface Scene { children: number[] }\n\
     export declare const scene: Scene;\n\
     export declare function fresh(): number[];\n",
  );
  let result = project.check_with_origins(
    "import { scene, fresh } from 'libpkg';\n\
     const __togi_probe_0 = scene.children;\n\
     const __togi_probe_1 = fresh();\n",
    &["__togi_probe_0".to_owned(), "__togi_probe_1".to_owned()],
    &[CollectionOrigin::Live, CollectionOrigin::Fresh],
  );
  assert_no_diagnostics(&result);
  assert_eq!(result.probe_types, vec![
    (
      "__togi_probe_0".to_owned(),
      ProjectedType::JsArray(Box::new(ProjectedType::Number))
    ),
    (
      "__togi_probe_1".to_owned(),
      ProjectedType::Array(Box::new(ProjectedType::Number))
    ),
  ]);
}

/// Benchmark: one `check_shadow_ts` call over the bundled libraries.
/// Run with `cargo test -p togi_dts --test shadow bench -- --ignored --nocapture`.
#[test]
#[ignore = "benchmark, prints timing instead of asserting"]
fn bench_single_check() {
  let project = TempProject::new();
  let started = Instant::now();
  let result = project.check_source("const __togi_probe_0 = 'hi'.repeat(3);\n");
  let elapsed = started.elapsed();
  assert_no_diagnostics(&result);
  assert_eq!(probe_type(&result), ProjectedType::String);
  println!("single check_shadow_ts call: {elapsed:?}");
}

#[test]
fn ambient_generator_declaration_in_dts_parses() {
  // Audit #58: the emitted `export function*` declaration shape
  // must parse as ambient TypeScript in a `.d.ts` (it is an error
  // in a `.ts` body, TS1222, so it is checked from a sibling).
  let project = TempProject::new();
  let result = project.check(
    "import { run } from './gen.js';\n\
     const g: Generator<unknown, number, unknown> = run(1, { Abort: { abort: (m: string) => { throw new Error(m); } } });\n\
     const n: number = g.next().value as number;\n",
    &[],
    &[(
      "gen.d.ts",
      "export function* run(x: number, handlers: { Abort: Abort }): Generator<unknown, number, unknown>;\n\
       export interface Abort { abort(msg: string): never; }\n",
    )],
  );
  assert!(
    result.diagnostics.is_empty(),
    "ambient generator declaration must parse and check: {:?}",
    result.diagnostics
  );
}
