//! Cross-package bare imports (ADR-0028, ADR-0031): a togi dep's
//! emitted `.d.ts` `@togi` interface gives its functions real types
//! and effect rows; a package's `exports` field blocks subpaths it
//! does not export.

use std::{
  env,
  fs,
  path::{Path, PathBuf},
  process::Command,
};

fn bin() -> PathBuf {
  PathBuf::from(env!("CARGO_BIN_EXE_togi"))
}

fn root(name: &str) -> PathBuf {
  let dir = env::temp_dir().join(format!("togi-cli-cross-pkg-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  dir
}

fn cleanup(dir: &Path) {
  let _ = fs::remove_dir_all(dir);
}

fn write(root: &Path, rel: &str, text: &str) {
  let path = root.join(rel);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

fn run_togi(dir: &Path, verb: &str, arg: &str) -> (i32, String, String) {
  let output = Command::new(bin())
    .arg(verb)
    .arg(dir.join(arg))
    .output()
    .unwrap();
  (
    output.status.code().unwrap_or(-1),
    String::from_utf8_lossy(&output.stdout).into_owned(),
    String::from_utf8_lossy(&output.stderr).into_owned(),
  )
}

/// Builds a tiny togi dep (`double`) and installs the result as
/// `node_modules/dep-togi` in `app` with a `types`-rooted `exports`.
fn install_dep_togi(app: &Path) {
  let dep = app.parent().unwrap().join("cross-pkg-dep-src");
  let _ = fs::remove_dir_all(&dep);
  fs::create_dir_all(dep.join("src")).unwrap();
  write(
    &dep,
    "src/lib.tg",
    "export fn double(x: Int) -> Int = x * 2\n",
  );
  let (status, stdout, stderr) = run_togi(&dep, "build", ".");
  assert_eq!(status, 0, "dep build must pass: {stdout}\n{stderr}");
  let dts = fs::read_to_string(dep.join("dist/lib.d.ts"))
    .unwrap_or_else(|_| panic!("dep .d.ts missing: {}", dep.join("dist/lib.d.ts").display()));
  assert!(
    dts.contains("@togi-interface") && dts.contains("@togi fn double"),
    "dep .d.ts must carry the @togi interface:\n{dts}"
  );
  write(
    app,
    "node_modules/dep-togi/package.json",
    "{\n  \"name\": \"dep-togi\",\n  \"exports\": {\n    \".\": {\n      \"types\": \"./dist/index.d.ts\",\n      \"import\": \"./dist/index.js\"\n    }\n  }\n}\n",
  );
  write(app, "node_modules/dep-togi/dist/index.d.ts", &dts);
  write(
    app,
    "node_modules/dep-togi/dist/index.js",
    "export function double(x) { return x * 2; }\n",
  );
}

#[test]
fn cross_pkg_togi_interface_types_and_pure_row() {
  let app = root("iface");
  install_dep_togi(&app);

  // Pure (no `with Js`): `double` has an empty effect row.
  write(
    &app,
    "good.tg",
    "import { double } from 'dep-togi'\n\nexport fn good() -> Int = double(21)\n",
  );
  let (status, _stdout, stderr) = run_togi(&app, "check", "good.tg");
  assert_eq!(
    status, 0,
    "double(21) must pass with no Js effect: {stderr}"
  );

  write(
    &app,
    "bad.tg",
    "import { double } from 'dep-togi'\n\nexport fn bad() -> Int = double('oops')\n",
  );
  let (status, _stdout, stderr) = run_togi(&app, "check", "bad.tg");
  assert_eq!(status, 1, "double('oops') must be rejected: {stderr}");
  assert!(
    stderr.contains("togi/type-mismatch"),
    "stderr must name the type mismatch: {stderr}"
  );
  cleanup(&app);
  cleanup(&app.parent().unwrap().join("cross-pkg-dep-src"));
}

#[test]
fn cross_pkg_exports_boundary_blocks_unexported_subpath() {
  let dir = root("exports");
  write(
    &dir,
    "node_modules/encap/package.json",
    "{\n  \"name\": \"encap\",\n  \"exports\": { \".\": \"./index.js\" }\n}\n",
  );
  write(&dir, "node_modules/encap/index.js", "export const x = 1;\n");
  write(
    &dir,
    "node_modules/encap/dist/secret.js",
    "export const secret = 1;\n",
  );
  write(
    &dir,
    "main.tg",
    "import { secret } from 'encap/dist/secret.js'\n\nconsole.log(secret)\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(
    status, 1,
    "an unexported subpath must be rejected: {stderr}"
  );
  assert!(
    stderr.contains("togi/unresolved-module") && stderr.contains("package.json"),
    "stderr must name the exports boundary: {stderr}"
  );
  assert!(
    stderr.contains("./dist/secret.js") && stderr.contains("encap"),
    "stderr must name the blocked subpath and package: {stderr}"
  );
  cleanup(&dir);
}

/// Builds a tiny generic togi dep (`id<T>`) and installs it as
/// `node_modules/dep-generic` in `app`.
fn install_generic_dep(app: &Path) {
  let dep = app.parent().unwrap().join("cross-pkg-dep-generic-src");
  let _ = fs::remove_dir_all(&dep);
  fs::create_dir_all(dep.join("src")).unwrap();
  write(&dep, "src/lib.tg", "export fn id<T>(x: T) -> T = x\n");
  let (status, stdout, stderr) = run_togi(&dep, "build", ".");
  assert_eq!(status, 0, "generic dep build must pass: {stdout}\n{stderr}");
  let dts = fs::read_to_string(dep.join("dist/lib.d.ts"))
    .unwrap_or_else(|_| panic!("dep .d.ts missing: {}", dep.join("dist/lib.d.ts").display()));
  assert!(
    dts.contains("@togi-interface") && dts.contains("@togi #[retention(result: 0)] fn id"),
    "generic dep .d.ts must carry the @togi interface:\n{dts}"
  );
  write(
    app,
    "node_modules/dep-generic/package.json",
    "{\n  \"name\": \"dep-generic\",\n  \"exports\": {\n    \".\": {\n      \"types\": \"./dist/index.d.ts\",\n      \"import\": \"./dist/index.js\"\n    }\n  }\n}\n",
  );
  write(app, "node_modules/dep-generic/dist/index.d.ts", &dts);
  write(
    app,
    "node_modules/dep-generic/dist/index.js",
    "export function id(x) { return x; }\n",
  );
}

#[test]
fn cross_pkg_conditional_root_exports() {
  let dir = root("cond-root");
  write(
    &dir,
    "node_modules/acme/package.json",
    "{\n  \"name\": \"acme\",\n  \"exports\": { \"types\": \"./index.d.ts\", \"import\": \"./index.js\" }\n}\n",
  );
  write(
    &dir,
    "node_modules/acme/index.d.ts",
    "/** @togi-interface 1 */\n\n/** @togi fn ok(x: Int) -> Int */\nexport function ok(x: number): number;\n",
  );
  write(
    &dir,
    "node_modules/acme/index.js",
    "export function ok(x) { return x; }\n",
  );
  write(
    &dir,
    "node_modules/acme/secret.js",
    "export function secret(x) { return x; }\n",
  );
  write(
    &dir,
    "node_modules/acme/secret.d.ts",
    "/** @togi-interface 1 */\n\n/** @togi fn secret(x: Int) -> Int */\nexport function secret(x: number): number;\n",
  );

  // Conditional-root shorthand exports `"."` only: the root import
  // resolves its `types` condition and `ok(21)` is an `Int`.
  write(
    &dir,
    "main.tg",
    "import { ok } from 'acme'\n\nexport fn main() -> Int = ok(21)\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(
    status, 0,
    "conditional-root exports must allow the root import: {stderr}"
  );

  write(
    &dir,
    "bad.tg",
    "import { ok } from 'acme'\n\nexport fn bad() -> Int = ok('oops')\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "bad.tg");
  assert_eq!(
    status, 1,
    "root types must be checked (ok('oops') rejected): {stderr}"
  );
  assert!(
    stderr.contains("togi/type-mismatch"),
    "stderr must name the type mismatch: {stderr}"
  );

  write(
    &dir,
    "secret.tg",
    "import { secret } from 'acme/secret.js'\n\nexport fn main() -> Int = secret(21)\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "secret.tg");
  assert_eq!(
    status, 1,
    "conditional-root exports must block subpaths: {stderr}"
  );
  assert!(
    stderr.contains("togi/unresolved-module") && stderr.contains("./secret.js"),
    "stderr must name the exports boundary: {stderr}"
  );
  cleanup(&dir);
}

/// ADR-0031 entry-module boundary at the name level: a bare import
/// whose `exports` entry is a togi *source* module may take only
/// that entry's expanded exports (its own plus its re-exports);
/// a name defined in a non-entry sibling module without a
/// re-export is `togi/missing-export`, whether the named package
/// is installed or the importing package itself (self-referencing).
#[test]
fn cross_pkg_source_entry_exports_boundary() {
  let dir = root("src-entry");
  write(
    &dir,
    "node_modules/aa/package.json",
    "{\n  \"name\": \"aa\",\n  \"type\": \"module\",\n  \"exports\": { \".\": \"./index.tg\", \"./*.tg\": \"./*.tg\" }\n}\n",
  );
  write(
    &dir,
    "node_modules/aa/index.tg",
    "export fn pubFn() -> Int = 1\n",
  );
  write(
    &dir,
    "node_modules/aa/internal.tg",
    "export fn secret() -> Int = 2\n",
  );

  // The entry's own export passes.
  write(
    &dir,
    "main.tg",
    "import { pubFn } from 'aa'\n\nexport fn go() -> Int with Js = pubFn()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(status, 0, "entry export pubFn must pass: {stderr}");

  // A non-re-exported name from a non-entry sibling is diagnosed.
  write(
    &dir,
    "main.tg",
    "import { secret } from 'aa'\n\nexport fn go() -> Int with Js = secret()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(status, 1, "non-entry secret must be rejected: {stderr}");
  assert!(
    stderr.contains("togi/missing-export")
      && stderr.contains("secret")
      && stderr.contains("exports"),
    "stderr must name the missing entry export: {stderr}"
  );

  // The same name through a pattern subpath whose entry *is* the
  // sibling module passes (that subpath's entry exports it).
  write(
    &dir,
    "main.tg",
    "import { secret } from 'aa/internal.tg'\n\nexport fn go() -> Int with Js = secret()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(status, 0, "pattern-entry export secret must pass: {stderr}");

  // Namespace member access is checked against the same entry
  // exports: an entry member passes, a non-entry or absent member
  // is `togi/missing-export` at the access.
  write(
    &dir,
    "main.tg",
    "import * as aa from 'aa'\n\nexport fn go() -> Int with Js = aa.pubFn()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(
    status, 0,
    "namespace entry export pubFn must pass: {stderr}"
  );

  write(
    &dir,
    "main.tg",
    "import * as aa from 'aa'\n\nexport fn go() -> Int with Js = aa.secret()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(
    status, 1,
    "namespace non-entry secret must be rejected: {stderr}"
  );
  assert!(
    stderr.contains("togi/missing-export")
      && stderr.contains("secret")
      && stderr.contains("exports"),
    "stderr must name the missing entry export: {stderr}"
  );

  write(
    &dir,
    "main.tg",
    "import * as aa from 'aa'\n\nexport fn go() -> Int with Js = aa.notThere()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(
    status, 1,
    "namespace absent member must be rejected: {stderr}"
  );
  assert!(
    stderr.contains("togi/missing-export") && stderr.contains("notThere"),
    "stderr must name the missing entry export: {stderr}"
  );

  // Re-exporting the name from the entry makes it public.
  write(
    &dir,
    "node_modules/aa/index.tg",
    "export fn pubFn() -> Int = 1\nexport { secret } from './internal.tg'\n",
  );
  write(
    &dir,
    "main.tg",
    "import { secret } from 'aa'\n\nexport fn go() -> Int with Js = secret()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(status, 0, "re-exported secret must pass: {stderr}");

  write(
    &dir,
    "main.tg",
    "import * as aa from 'aa'\n\nexport fn go() -> Int with Js = aa.secret()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", "main.tg");
  assert_eq!(
    status, 0,
    "namespace re-exported secret must pass: {stderr}"
  );
  cleanup(&dir);
}

/// The self-referencing twin: a package importing its own name is
/// held to its own `exports` entry module exactly like an installed
/// dependency, while a relative sibling import stays package-internal
/// (ADR-0031: an exported item is visible to every module of the
/// package).
#[test]
fn cross_pkg_source_entry_self_reference_boundary() {
  let dir = root("src-entry-self");
  write(
    &dir,
    "package.json",
    "{\n  \"name\": \"aa\",\n  \"type\": \"module\",\n  \"exports\": { \".\": \"./src/index.tg\" }\n}\n",
  );
  write(&dir, "src/index.tg", "export fn pubFn() -> Int = 1\n");
  write(&dir, "src/internal.tg", "export fn secret() -> Int = 2\n");

  write(
    &dir,
    "src/main.tg",
    "import { secret } from 'aa'\n\nexport fn go() -> Int with Js = secret()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", ".");
  assert_eq!(
    status, 1,
    "self-referenced non-entry secret must be rejected: {stderr}"
  );
  assert!(
    stderr.contains("togi/missing-export"),
    "stderr must name the missing entry export: {stderr}"
  );

  write(
    &dir,
    "src/main.tg",
    "import { pubFn } from 'aa'\n\nexport fn go() -> Int with Js = pubFn()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", ".");
  assert_eq!(status, 0, "self entry export pubFn must pass: {stderr}");

  // The namespace twin of the self-reference boundary.
  write(
    &dir,
    "src/main.tg",
    "import * as aa from 'aa'\n\nexport fn go() -> Int with Js = aa.secret()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", ".");
  assert_eq!(
    status, 1,
    "self-referenced namespace secret must be rejected: {stderr}"
  );
  assert!(
    stderr.contains("togi/missing-export") && stderr.contains("secret"),
    "stderr must name the missing entry export: {stderr}"
  );

  write(
    &dir,
    "src/main.tg",
    "import { secret } from './internal.tg'\n\nexport fn go() -> Int = secret()\n",
  );
  let (status, _stdout, stderr) = run_togi(&dir, "check", ".");
  assert_eq!(
    status, 0,
    "relative sibling import stays package-internal: {stderr}"
  );
  cleanup(&dir);
}

/// Builds a tiny struct/enum dep and installs it as
/// `node_modules/dep-types` in `app`.
fn install_types_dep(app: &Path) {
  let dep = app.parent().unwrap().join("cross-pkg-dep-types-src");
  let _ = fs::remove_dir_all(&dep);
  fs::create_dir_all(dep.join("src")).unwrap();
  write(
    &dep,
    "src/lib.tg",
    "export struct User { name: String, age: Int }\nexport enum Role { Member(String), Guest }\nexport fn greet() -> String = 'hi'\n",
  );
  let (status, stdout, stderr) = run_togi(&dep, "build", ".");
  assert_eq!(status, 0, "dep build must pass: {stdout}\n{stderr}");
  let dts = fs::read_to_string(dep.join("dist/lib.d.ts"))
    .unwrap_or_else(|_| panic!("dep .d.ts missing: {}", dep.join("dist/lib.d.ts").display()));
  assert!(
    dts.contains("@togi struct User { name: String, age: Int }")
      && dts.contains("@togi enum Role { Member(String), Guest }"),
    "dep .d.ts must carry struct/enum @togi tags:\n{dts}"
  );
  write(
    app,
    "node_modules/dep-types/package.json",
    "{\n  \"name\": \"dep-types\",\n  \"exports\": {\n    \".\": {\n      \"types\": \"./dist/index.d.ts\",\n      \"import\": \"./dist/index.js\"\n    }\n  }\n}\n",
  );
  write(app, "node_modules/dep-types/dist/index.d.ts", &dts);
  write(
    app,
    "node_modules/dep-types/dist/index.js",
    "export function greet() { return 'hi'; }\n",
  );
}

#[test]
fn cross_pkg_struct_and_enum_constructors() {
  let app = root("types-ctors");
  install_types_dep(&app);

  write(
    &app,
    "src/main.tg",
    "import { User, Role, greet } from 'dep-types'\n\nexport fn make() -> User = User { name: 'compiler', age: 3 }\n\nexport fn role() -> Role = Role::Member('compiler')\n\nconsole.log(greet())\n",
  );
  let (status, _stdout, stderr) = run_togi(&app, "check", "src/main.tg");
  assert_eq!(
    status, 0,
    "imported struct/enum constructors must check: {stderr}"
  );

  // Building must not import the erased struct/enum names (the dep's
  // `.js` exports only `greet`): constructors lower to object
  // literals, so `User`/`Role` specifiers would fail at link time.
  write(
    &app,
    "src/reexport.tg",
    "export { User, greet } from 'dep-types'\n",
  );
  let (status, stdout, stderr) = run_togi(&app, "build", ".");
  assert_eq!(status, 0, "app build must pass: {stdout}\n{stderr}");
  let js = fs::read_to_string(app.join("dist/main.js")).unwrap_or_else(|_| {
    panic!(
      "app dist/main.js missing: {}",
      app.join("dist/main.js").display()
    )
  });
  assert!(
    js.contains("greet"),
    "dist/main.js must still use the greet value import:\n{js}"
  );
  assert!(
    !js.contains("User") && !js.contains("Role"),
    "dist/main.js must not import erased struct/enum names:\n{js}"
  );
  let reexport_js = fs::read_to_string(app.join("dist/reexport.js")).unwrap_or_else(|_| {
    panic!(
      "app dist/reexport.js missing: {}",
      app.join("dist/reexport.js").display()
    )
  });
  assert!(
    reexport_js.contains("greet") && !reexport_js.contains("User"),
    "dist/reexport.js must re-export greet but not erased User:\n{reexport_js}"
  );
  cleanup(&app);
  cleanup(&app.parent().unwrap().join("cross-pkg-dep-types-src"));
}

#[test]
fn cross_pkg_generic_fn_instantiates() {
  let app = root("generic");
  install_generic_dep(&app);

  write(
    &app,
    "main.tg",
    "import { id } from 'dep-generic'\n\nexport fn main() -> Int = id(21)\n",
  );
  let (status, _stdout, stderr) = run_togi(&app, "check", "main.tg");
  assert_eq!(
    status, 0,
    "id(21) must instantiate T = Int and return Int: {stderr}"
  );

  write(
    &app,
    "bad.tg",
    "import { id } from 'dep-generic'\n\nexport fn bad() -> String = id(21)\n",
  );
  let (status, _stdout, stderr) = run_togi(&app, "check", "bad.tg");
  assert_eq!(
    status, 1,
    "id(21) as String must be rejected (return is Int): {stderr}"
  );
  assert!(
    stderr.contains("togi/type-mismatch"),
    "stderr must name the type mismatch: {stderr}"
  );
  cleanup(&app);
  cleanup(&app.parent().unwrap().join("cross-pkg-dep-generic-src"));
}

/// ADR-0007 (ticket 03): a togi package importing an
/// effect-polymorphic function from another togi package names
/// the statically chosen variant (`apply$async`, `apply$gen`)
/// exported by the dep's built JavaScript, while the plain
/// variant stays the unsuffixed `.d.ts` declaration.
#[test]
fn cross_pkg_poly_variants_imported_and_run() {
  let app = root("poly-variants");
  let dep_src = app.parent().unwrap().join("cross-pkg-poly-dep-src");
  let _ = fs::remove_dir_all(&dep_src);
  fs::create_dir_all(dep_src.join("src")).unwrap();
  write(
    &dep_src,
    "package.json",
    "{\n  \"name\": \"dep-poly\",\n  \"type\": \"module\"\n}\n",
  );
  write(
    &dep_src,
    "src/lib.tg",
    "export fn apply<e>(f: fn(Int) -> Int with e, x: Int) -> Int with e = f(x)\n",
  );
  let (status, stdout, stderr) = run_togi(&dep_src, "build", ".");
  assert_eq!(status, 0, "dep build must pass: {stdout}\n{stderr}");
  let dts = fs::read_to_string(dep_src.join("dist/lib.d.ts")).expect("dep .d.ts");
  assert!(
    dts.contains("fn apply<e>(f: fn(Int) -> Int with e, x: Int) -> Int with e"),
    "the @togi tag must tell importers the function is polymorphic:\n{dts}"
  );
  let js = fs::read_to_string(dep_src.join("dist/lib.js")).expect("dep .js");
  assert!(
    js.contains("export async function apply$async")
      && js.contains("export function* apply$gen")
      && js.contains("export function apply("),
    "the dep must export every variant with the plain name unsuffixed:\n{js}"
  );
  write(
    &app,
    "package.json",
    "{\n  \"name\": \"app\",\n  \"type\": \"module\"\n}\n",
  );
  write(
    &app,
    "node_modules/dep-poly/package.json",
    "{\n  \"name\": \"dep-poly\",\n  \"exports\": {\n    \".\": {\n      \"types\": \"./dist/index.d.ts\",\n      \"import\": \"./dist/index.js\"\n    }\n  }\n}\n",
  );
  write(&app, "node_modules/dep-poly/dist/index.d.ts", &dts);
  write(&app, "node_modules/dep-poly/dist/index.js", &js);
  write(
    &app,
    "src/main.tg",
    "import { apply } from 'dep-poly'\n\
     \n\
     effect Ask { ctl ask() -> Int }\n\
     fn delayed(v: Int) = new Promise(resolve => { setTimeout(() => resolve(v), 1) })\n\
     fn load(n: Int) -> Int with Async + Js = delayed(n * 2).await\n\
     fn incAsk(n: Int) -> Int with Ask = n + ask()\n\
     fn inc(n: Int) -> Int = n + 1\n\
     fn main() -> Int with Async + Js {\n\
       let a = apply(load, 3).await\n\
       let b = handle apply(incAsk, 4) { ask() => resume(10) }\n\
       let c = apply(inc, 5)\n\
       a + b + c\n\
     }\n\
     console.log(main().await)\n",
  );
  let (status, stdout, stderr) = run_togi(&app, "build", ".");
  assert_eq!(status, 0, "app build must pass: {stdout}\n{stderr}");
  let built = fs::read_to_string(app.join("dist/main.js")).expect("app main.js");
  assert!(
    built.contains("apply$async") && built.contains("apply$gen"),
    "the app must import the statically chosen variants:\n{built}"
  );
  let node = env::var_os("PATH")
    .and_then(|paths| {
      env::split_paths(&paths)
        .map(|dir| dir.join("node"))
        .find(|candidate| candidate.is_file())
    })
    .expect("node on PATH (run through nix develop)");
  let output = Command::new(node)
    .arg(app.join("dist/main.js"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "node must run the app: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(String::from_utf8_lossy(&output.stdout), "26\n");
  cleanup(&app);
  cleanup(&dep_src);
}

/// Builds a dep deriving `Eq`/`Ord`/`Inspect` on `Point` with a
/// bounded generic `Bag<T>` and bounded plain functions, installing
/// its real built `.d.ts`/`.js` as `node_modules/dep-derived`.
fn install_derived_dep(app: &Path) {
  let dep = app.parent().unwrap().join("cross-pkg-dep-derived-src");
  let _ = fs::remove_dir_all(&dep);
  fs::create_dir_all(dep.join("src")).unwrap();
  write(
    &dep,
    "package.json",
    "{\n  \"name\": \"dep-derived\",\n  \"type\": \"module\"\n}\n",
  );
  write(
    &dep,
    "src/lib.tg",
    "#[derive(Eq, Ord, Hash, Inspect)]\n\
     export struct Point { x: Int }\n\
     #[derive(Eq, Ord, Hash, Inspect)]\n\
     export struct UserId(String)\n\
     export struct Bag<T: Eq + Ord + Inspect> { item: T }\n\
     export fn Bag<T: Eq + Ord + Inspect>::describe(self) -> String = `Bag(${self.item})`\n\
     export fn Bag<T: Eq + Ord + Inspect>::contains(self, x: T) -> Bool = self.item == x\n\
     export fn Bag<T: Eq + Ord + Inspect>::maxOf(self, other: T) -> T = if self.item < other { other } else { self.item }\n\
     export fn choose<T: Ord>(a: T, b: T) -> T = if a < b { b } else { a }\n\
     export fn inspectIt<T: Inspect>(x: T) -> String = `${x}`\n\
     export fn makeBag() -> Bag<Point> = Bag { item: Point { x: 1 } }\n",
  );
  let (status, stdout, stderr) = run_togi(&dep, "build", ".");
  assert_eq!(status, 0, "derived dep build must pass: {stdout}\n{stderr}");
  let dts = fs::read_to_string(dep.join("dist/lib.d.ts")).expect("dep .d.ts");
  let js = fs::read_to_string(dep.join("dist/lib.js")).expect("dep .js");
  assert!(
    dts.contains("@togi #[derive(Eq, Ord, Inspect, Hash)] struct Point"),
    "dep .d.ts must carry Point's derives:\n{dts}"
  );
  assert!(
    js.contains("Point$eq") && js.contains("Point$cmp") && js.contains("Point$inspect"),
    "dep .js must export the derived helpers:\n{js}"
  );
  write(
    app,
    "node_modules/dep-derived/package.json",
    "{\n  \"name\": \"dep-derived\",\n  \"exports\": {\n    \".\": {\n      \"types\": \"./dist/index.d.ts\",\n      \"import\": \"./dist/index.js\"\n    }\n  }\n}\n",
  );
  write(app, "node_modules/dep-derived/dist/index.d.ts", &dts);
  write(app, "node_modules/dep-derived/dist/index.js", &js);
}

fn node_bin() -> PathBuf {
  env::var_os("PATH")
    .and_then(|paths| {
      env::split_paths(&paths)
        .map(|dir| dir.join("node"))
        .find(|candidate| candidate.is_file())
    })
    .expect("node on PATH (run through nix develop)")
}

#[test]
fn cross_pkg_derived_helpers_and_bounds_run_in_node() {
  let app = root("derived");
  install_derived_dep(&app);
  write(
    &app,
    "src/main.tg",
    "import { Bag, Point, UserId, choose, inspectIt } from 'dep-derived'\n\
     \n\
     console.log(Bag { item: 'hello' }.describe())\n\
     console.log(Bag { item: Point { x: 1 } }.describe())\n\
     console.log(Bag { item: UserId('alice') }.describe())\n\
     console.log(Point { x: 1 } == Point { x: 1 })\n\
     console.log(Bag { item: Point { x: 1 } }.contains(Point { x: 1 }))\n\
     console.log(inspectIt(Bag { item: Point { x: 1 } }.maxOf(Point { x: 2 })))\n\
     console.log(inspectIt(choose(Point { x: 1 }, Point { x: 2 })))\n\
     console.log(inspectIt(Point { x: 1 }))\n",
  );
  let (status, stdout, stderr) = run_togi(&app, "build", ".");
  assert_eq!(
    status, 0,
    "derived consumer build must pass: {stdout}\n{stderr}"
  );
  let built = fs::read_to_string(app.join("dist/main.js")).expect("app main.js");
  assert!(
    built.contains("Point$eq")
      && built.contains("Point$cmp")
      && built.contains("Point$inspect")
      && built.contains("dep-derived"),
    "the app must import the producer's derived helpers:\n{built}"
  );
  let output = Command::new(node_bin())
    .arg(app.join("dist/main.js"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "node must run the app: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  let stdout = String::from_utf8_lossy(&output.stdout);
  let lines: Vec<&str> = stdout.lines().collect();
  assert_eq!(
    lines,
    [
      "Bag(hello)",
      "Bag(Point { x: 1 })",
      lines[2],
      "true",
      "true",
      "Point { x: 2 }",
      "Point { x: 2 }",
      "Point { x: 1 }",
    ],
    "consumer output:\n{stdout}"
  );
  assert_eq!(
    lines[2], "Bag(alice)",
    "UserId must print through its derived Inspect:\n{stdout}"
  );

  // Unsatisfied bounds across packages: a method on `Bag<NoOrd>`
  // and plain bounded functions both report `togi/unsatisfied-bound`.
  for (name, body) in [
    (
      "bad-method",
      "export fn bad() -> String = Bag { item: NoOrd { x: 1 } }.describe()\n",
    ),
    (
      "bad-choose",
      "export fn bad() -> NoOrd = choose(NoOrd { x: 1 }, NoOrd { x: 2 })\n",
    ),
    (
      "bad-inspect",
      "export fn bad() -> String = inspectIt(NoOrd { x: 1 })\n",
    ),
  ] {
    write(
      &app,
      &format!("src/{name}.tg"),
      &format!(
        "import {{ Bag, choose, inspectIt }} from 'dep-derived'\n\
         \n\
         struct NoOrd {{ x: Int }}\n\
         \n\
         {body}"
      ),
    );
    let (status, _stdout, stderr) = run_togi(&app, "check", &format!("src/{name}.tg"));
    assert_eq!(status, 1, "{name} must be rejected: {stderr}");
    assert!(
      stderr.contains("togi/unsatisfied-bound"),
      "{name} must name the unsatisfied bound: {stderr}"
    );
  }
  cleanup(&app);
  cleanup(&app.parent().unwrap().join("cross-pkg-dep-derived-src"));
}

#[test]
fn cross_pkg_indirect_package_type_method() {
  let app = root("derived-indirect");
  install_derived_dep(&app);
  write(
    &app,
    "package.json",
    "{\n  \"name\": \"app\",\n  \"type\": \"module\"\n}\n",
  );
  // `lib.tg` imports `Bag` from the bare package; `main.tg` never
  // does, yet `makeBag().describe()` must resolve `Bag::describe`.
  write(
    &app,
    "src/lib.tg",
    "import { Bag, Point } from 'dep-derived'\n\nexport fn makeBag() -> Bag<Point> = Bag { item: Point { x: 1 } }\n",
  );
  write(
    &app,
    "src/main.tg",
    "import { makeBag } from './lib.tg'\n\nconsole.log(makeBag().describe())\n",
  );
  let (status, stdout, stderr) = run_togi(&app, "build", ".");
  assert_eq!(
    status, 0,
    "indirect consumer build must pass: {stdout}\n{stderr}"
  );
  let output = Command::new(node_bin())
    .arg(app.join("dist/main.js"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "node must run the app: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(
    String::from_utf8_lossy(&output.stdout),
    "Bag(Point { x: 1 })\n"
  );
  cleanup(&app);
  cleanup(&app.parent().unwrap().join("cross-pkg-dep-derived-src"));
}
