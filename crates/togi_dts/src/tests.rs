use salsa::Setter as _;
use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::{emit_dts, name};

#[test]
fn name_is_stable() {
  assert_eq!(name(), "togi_dts");
}

#[test]
fn emit_dts_is_memoized_and_updates_after_edit() {
  let mut db = Database::default();
  let file = SourceFile::new(
    &db,
    "main.tg".to_owned(),
    "export fn answer() -> Int = 42\n".to_owned(),
    FileKind::Tg,
  );
  let package = Package::new(&db, String::new(), vec![file]);

  let first = emit_dts(&db, package, file).unwrap();
  assert!(
    first.contains("export function answer(): number;"),
    "{first}"
  );
  let repeated = emit_dts(&db, package, file).unwrap();
  assert_eq!(first, repeated);

  file
    .set_text(&mut db)
    .to("export fn answer() -> String = 'x'\n".to_owned());
  let updated = emit_dts(&db, package, file).unwrap();
  assert!(
    updated.contains("export function answer(): string;"),
    "{updated}"
  );
  assert!(
    !updated.contains("export function answer(): number;"),
    "{updated}"
  );
}

/// Emits the `.d.ts` of a one-file package whose module is `main.tg`
/// (plus any extra `path -> source` modules).
fn emit(source: &str, extra: &[(&str, &str)]) -> Option<String> {
  let db = Database::default();
  let mut files = vec![SourceFile::new(
    &db,
    "main.tg".to_owned(),
    source.to_owned(),
    FileKind::Tg,
  )];
  for (path, text) in extra {
    files.push(SourceFile::new(
      &db,
      (*path).to_owned(),
      (*text).to_owned(),
      FileKind::Tg,
    ));
  }
  let package = Package::new(&db, String::new(), files.clone());
  emit_dts(&db, package, files[0])
}

/// Emits `main.tgx` in a temp package root, with an optional
/// `tsconfig.json` at that root.
fn emit_with_tsconfig(source: &str, tsconfig: Option<&str>, tag: &str) -> String {
  let dir = std::env::temp_dir().join(format!("togi-dts-jsx-{tag}-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&dir);
  std::fs::create_dir_all(&dir).unwrap();
  if let Some(tsconfig) = tsconfig {
    std::fs::write(dir.join("tsconfig.json"), tsconfig).unwrap();
  }
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tgx".to_owned(), source.to_owned(), FileKind::Tgx);
  let package = Package::new(&db, dir.to_string_lossy().into_owned(), vec![file]);
  let dts = emit_dts(&db, package, file).unwrap();
  let _ = std::fs::remove_dir_all(&dir);
  dts
}

fn tsconfig_with_jsx_source(source: &str) -> String {
  format!(
    "{{ \"compilerOptions\": {{ \"jsx\": \"react-jsx\", \"jsxImportSource\": \"{source}\" }} }}\n"
  )
}

#[test]
fn emits_structs_newtypes_and_enums() {
  let dts = emit(
    "export struct Point<T> { x: T, y: T }\n\
     export struct UserId(String)\n\
     export enum Shape { Circle(Number), Rect { width: Number, height: Number }, Empty }\n\
     #[tag('kind')]\n\
     export enum Asset { Image { type: String, src: String } }\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("export interface Point<T> {\n  x: T;\n  y: T;\n}"),
    "{dts}"
  );
  assert!(
    dts.contains("export type UserId = string & { readonly __togi_brand: \"UserId\" };"),
    "{dts}"
  );
  assert!(
    dts.contains(
      "export type Shape = { type: \"Circle\"; value: number } | { type: \"Rect\"; width: number; height: number } | \"Empty\";"
    ),
    "{dts}"
  );
  assert!(
    dts.contains("export type Asset = { kind: \"Image\"; type: string; src: string };"),
    "{dts}"
  );
}

#[test]
fn emits_aliases_option_result_and_primitives() {
  let dts = emit(
    "export type Align = 'left' | 'center'\n\
     export fn f(a: Int, b: BigInt, c: Bool, d: (), e: Never, g: Unknown, h: Option<Option<Int>>, i: Result<Int, String>, j: (Int, String), k: Array<Map<String, Set<Int>>>) -> Option<Int> = None\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("export type Align = 'left' | 'center';"),
    "{dts}"
  );
  assert!(dts.contains("a: number"), "{dts}");
  assert!(dts.contains("b: bigint"), "{dts}");
  assert!(dts.contains("c: boolean"), "{dts}");
  assert!(dts.contains("d: void"), "{dts}");
  assert!(dts.contains("e: never"), "{dts}");
  assert!(dts.contains("g: unknown"), "{dts}");
  // Nested `Option<Option<Int>>`: `Some(None)` is the marker
  // symbol at runtime (ADR-0015), so the union names `symbol`.
  assert!(dts.contains("h: number | symbol | undefined"), "{dts}");
  assert!(
    dts.contains("i: { readonly ok: true; readonly value: number } | { readonly ok: false; readonly error: string }"),
    "{dts}"
  );
  assert!(dts.contains("j: [number, string]"), "{dts}");
  assert!(dts.contains("k: Array<Map<string, Set<number>>>"), "{dts}");
  assert!(!dts.contains("any"), "{dts}");
}

/// `Option<()>` in `.d.ts` emission (ADR-0015): `Some(())` is the
/// runtime none-marker symbol, not `undefined`, so the union names
/// `symbol` alongside `void` (pinned before the shared-renderer
/// extraction; the shadow renderer intentionally differs).
#[test]
fn emits_option_unit_with_symbol() {
  let dts = emit(
    "export fn f(x: Option<()>, y: Option<Option<Int>>) -> Option<()> = None\n",
    &[],
  )
  .unwrap();
  assert!(dts.contains("x: void | symbol | undefined"), "{dts}");
  assert!(dts.contains("y: number | symbol | undefined"), "{dts}");
  assert!(dts.contains("): void | symbol | undefined;"), "{dts}");
}

#[test]
fn exported_block_body_without_return_type_emits_void() {
  // An omitted return type on an exported block-body function
  // defaults to `-> ()`, emitted as `: void` like an explicit one;
  // an exported expression-body function without one is an error
  // (asserted in `togi_types`).
  let dts = emit(
    "export fn log(s: String) with Js { console.log(s) }\n\
     export fn explicit(s: String) -> () with Js { console.log(s) }\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("export function log(s: string): void;"),
    "{dts}"
  );
  assert!(
    dts.contains("export function explicit(s: string): void;"),
    "{dts}"
  );
}

#[test]
fn emits_jsx_as_unknown() {
  // `Jsx` (ADR-0018) renders self-contained: `unknown`, never `any`
  // and never a `JSX.Element` name that needs React's types.
  let dts = emit("export fn passthrough(element: Jsx) -> Jsx = element\n", &[
  ])
  .unwrap();
  assert!(
    dts.contains("export function passthrough(element: unknown): unknown;"),
    "{dts}"
  );
  assert!(!dts.contains("any"), "{dts}");
  assert!(!dts.contains("JSX"), "{dts}");
}

#[test]
fn emits_jsx_element_with_react_jsx_import_source() {
  let tsconfig = tsconfig_with_jsx_source("react");
  let dts = emit_with_tsconfig(
    "export struct BadgeProps { label: String }\n\
     export fn Badge(props: BadgeProps, element: Jsx) -> Jsx = element\n",
    Some(&tsconfig),
    "react",
  );
  assert!(
    dts.contains("import type { JSX as _TogiJsx } from 'react/jsx-runtime';"),
    "{dts}"
  );
  assert!(
    dts.contains(
      "export function Badge(props: BadgeProps, element: _TogiJsx.Element): _TogiJsx.Element;"
    ),
    "{dts}"
  );
}

#[test]
fn emits_jsx_element_with_hono_jsx_import_source() {
  let tsconfig = tsconfig_with_jsx_source("hono/jsx");
  let dts = emit_with_tsconfig(
    "export fn Badge(element: Jsx) -> Jsx = element\n",
    Some(&tsconfig),
    "hono",
  );
  assert!(
    dts.contains("import type { JSX as _TogiJsx } from 'hono/jsx/jsx-runtime';"),
    "{dts}"
  );
  assert!(dts.contains(": _TogiJsx.Element;"), "{dts}");
}

#[test]
fn emits_jsx_element_with_solid_js_import_source() {
  let tsconfig = tsconfig_with_jsx_source("solid-js");
  let dts = emit_with_tsconfig(
    "export fn Badge(element: Jsx) -> Jsx = element\n",
    Some(&tsconfig),
    "solid",
  );
  assert!(
    dts.contains("import type { JSX as _TogiJsx } from 'solid-js';"),
    "{dts}"
  );
  assert!(dts.contains(": _TogiJsx.Element;"), "{dts}");
}

#[test]
fn no_jsx_import_without_jsx_usage_or_tsconfig() {
  // A configured project whose module never mentions `Jsx` gets no
  // JSX import.
  let tsconfig = tsconfig_with_jsx_source("react");
  let dts = emit_with_tsconfig(
    "export fn answer() -> Int = 42\n",
    Some(&tsconfig),
    "unused",
  );
  assert!(!dts.contains("_TogiJsx"), "{dts}");
  assert!(!dts.contains("JSX"), "{dts}");

  // No tsconfig at all: `Jsx` stays self-contained `unknown`.
  let dts = emit_with_tsconfig(
    "export fn Badge(element: Jsx) -> Jsx = element\n",
    None,
    "notconfig",
  );
  assert!(dts.contains(": unknown;"), "{dts}");
  assert!(!dts.contains("_TogiJsx"), "{dts}");
}

#[test]
fn emits_async_effects_and_function_types() {
  let dts = emit(
    "export effect Log { fn log(message: String) -> () }\nexport fn greet(name: String) -> String with Log {\nlog(`hi ${name}`)\n`hi ${name}`\n}\nexport fn fetchIt(url: String) -> String with Async + Js = fetch(url).await\nexport fn call(f: fn(Int) -> String with Log) -> String with Log = f(1)\nexport fn plain(f: fn(Int) -> String) -> fn(Int) -> String = f\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("export interface Log {\n  log(message: string): void;\n}"),
    "{dts}"
  );
  assert!(
    dts.contains("export function greet(name: string, handlers: { Log: Log }): string;"),
    "{dts}"
  );
  assert!(
    dts.contains("export function fetchIt(url: string): Promise<string>;"),
    "{dts}"
  );
  assert!(
    dts.contains("f: (arg0: number, handlers: { Log: Log }) => string"),
    "{dts}"
  );
  assert!(dts.contains("f: (arg0: number) => string"), "{dts}");
}

#[test]
fn emits_async_operation_rows_as_promises_and_carries_them_in_the_tag() {
  // ADR-0016: an operation declaring `with Async` returns a Promise
  // in the handler interface, and the `@togi` tag carries the row so
  // it round-trips across packages.
  let dts = emit(
    "export effect Http { fn get(url: String) -> String with Async }\nexport fn page(id: Int) -> String with Http + Async = get(`u${id}`).await\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("export interface Http {\n  get(url: string): Promise<string>;\n}"),
    "{dts}"
  );
  assert!(
    dts.contains("/** @togi effect Http { fn get(url: String) -> String with Async } */"),
    "{dts}"
  );
  let interface = crate::parse_togi_dts_interface(&dts).expect("emitted .d.ts carries the header");
  assert!(
    interface.items.iter().any(|item| matches!(
      item,
      crate::TogiDtsItem::Effect { signature }
        if signature == "effect Http { fn get(url: String) -> String with Async }"
    )),
    "{interface:?}"
  );
  // The inlined shape of an unexported effect promises likewise.
  let dts = emit(
    "effect Http { fn get(url: String) -> String with Async }\nexport fn page(id: Int) -> String with Http + Async = get(`u${id}`).await\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("handlers: { Http: { get(url: string): Promise<string>; } }"),
    "{dts}"
  );
}

#[test]
fn inlines_unexported_effect_in_exported_signature() {
  // An exported function using a non-exported effect must not
  // reference the unexported interface name in its signature.
  let dts = emit(
    "effect PrivateLog { fn log(message: String) -> () }\nexport fn greet(name: String) -> String with PrivateLog {\nlog(`hi ${name}`)\n`hi ${name}`\n}\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("handlers: { PrivateLog: { log(message: string): void; } }"),
    "{dts}"
  );
  assert!(!dts.contains("PrivateLog: PrivateLog"), "{dts}");
}

#[test]
fn emits_methods_generics_and_tsdoc() {
  let dts = emit(
    "/** A point. */\n\
     export struct Point<T> { x: T, y: T }\n\
     fn Point<T>::swap(self) -> Point<T> = Point { x: self.y, y: self.x }\n\
     export fn identity<T>(value: T) -> T = value\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains(
      "/**\n * A point.\n * @togi struct Point<T> { x: T, y: T }\n */\nexport interface Point<T>"
    ),
    "{dts}"
  );
  assert!(
    dts.contains("@togi #[retention(kept: 0; result.x: 0.y; result.y: 0.x)] fn swap"),
    "{dts}"
  );
  assert!(
    dts.contains("export function Point$swap<T>(self: Point<T>): Point<T>;"),
    "{dts}"
  );
  assert!(
    dts.contains("export function identity<T>(value: T): T;"),
    "{dts}"
  );
}

#[test]
fn emits_reexports_and_imports() {
  let main = emit(
    "import { Point } from './shapes.tg'\n\
     export fn origin() -> Point<Number> = Point { x: 0, y: 0 }\n\
     export { Size } from './shapes.tg'\n\
     export * from './shapes.tg'\n\
     export * as shapes from './shapes.tg'\n",
    &[(
      "shapes.tg",
      "export struct Point<T> { x: T, y: T }\nexport struct Size { width: Number }\n",
    )],
  )
  .unwrap();
  assert!(
    main.contains("import type { Point } from \"./shapes.js\";"),
    "{main}"
  );
  assert!(
    main.contains("export function origin(): Point<number>;"),
    "{main}"
  );
  // `Size` is a type-only declaration in `shapes.tg` (no runtime
  // export), so the re-export must be `export type`.
  assert!(
    main.contains("export type { Size } from \"./shapes.js\";"),
    "{main}"
  );
  assert!(main.contains("export * from \"./shapes.js\";"), "{main}");
  assert!(
    main.contains("export * as shapes from \"./shapes.js\";"),
    "{main}"
  );
}

#[test]
fn emits_type_only_export_lists() {
  // A local `export { … }` naming type-only declarations: each
  // declaration is emitted as an exported type (never a bare
  // value `export { Foo };`, which would name a runtime export
  // that does not exist).
  let dts = emit(
    "struct Foo { x: Int }\n\
     enum Bar { A, B }\n\
     type Baz = String\n\
     effect Log { fn log(message: String) -> () }\n\
     export { Foo }\n\
     export { Bar }\n\
     export { Baz }\n\
     export { Log }\n",
    &[],
  )
  .unwrap();
  assert!(dts.contains("export interface Foo"), "{dts}");
  assert!(dts.contains("export type Bar"), "{dts}");
  assert!(dts.contains("export type Baz = string;"), "{dts}");
  assert!(dts.contains("export interface Log"), "{dts}");
  assert!(!dts.contains("export { Foo };"), "{dts}");
  assert!(!dts.contains("export { Bar };"), "{dts}");
  assert!(!dts.contains("export { Baz };"), "{dts}");
  assert!(!dts.contains("export { Log };"), "{dts}");

  // Importing a type-only name and re-exporting it locally is an
  // `export type … from …`, matching the target's erased runtime.
  let main = emit(
    "import { Size } from './shapes.tg'\n\
     export { Size }\n\
     export fn area(s: Size) -> Int = s.w\n",
    &[("shapes.tg", "export struct Size { w: Int }\n")],
  )
  .unwrap();
  assert!(
    main.contains("export type { Size } from \"./shapes.js\";"),
    "{main}"
  );
  assert!(!main.contains("export { Size } from"), "{main}");
}

#[test]
fn emits_exported_lets_and_default() {
  let dts = emit(
    "let version = '1'\nexport { version }\nexport default 42\n",
    &[],
  )
  .unwrap();
  assert!(dts.contains("export const version: string;"), "{dts}");
  assert!(dts.contains("declare const _default: number;"), "{dts}");
  assert!(dts.contains("export default _default;"), "{dts}");
}

#[cfg(test)]
mod tags;

#[test]
fn s7_58_private_type_named_in_exported_signature_is_declared() {
  let dts = emit(
    "struct Priv { n: Int }\n\
     export fn mk() -> Priv = Priv { n: 1 }\n",
    &[],
  )
  .expect("dts emitted");
  assert!(
    dts.contains("type Priv") || dts.contains("interface Priv"),
    "private type named by an exported signature must be declared, got:\n{dts}"
  );
}

#[test]
fn s7_58_ctl_effect_function_is_a_generator_in_dts() {
  let dts = emit(
    "export effect Abort { ctl abort(msg: String) -> Never }\n\
     export fn run(x: Int) -> Int with Abort {\n\
     \x20 if x > 0 { abort('no') }\n\
     \x20 x\n\
     }\n",
    &[],
  )
  .expect("dts emitted");
  assert!(
    dts.contains("function*") || dts.contains("Generator"),
    "ctl-performing function must be a generator declaration, got:\n{dts}"
  );
}

#[test]
fn waiting_std_operations_return_promises() {
  // ADR-0030: every `Task` operation but `spawn`, and `Net.fetch`,
  // declares `Async`; closures may be plain or async.
  let text = emit(
    "export fn f() -> () with Task + Net + Async {\n  sleep(1).await\n  let _ = Net::fetch('x').await\n}\n",
    &[],
  )
  .expect("module emits a .d.ts");
  for needle in [
    "fetch(url: string): Promise<string>;",
    "sleep(ms: number): Promise<void>;",
    "all<T>(tasks: Array<() => Promise<T> | T>): Promise<Array<T>>;",
    "race<T>(tasks: Array<() => Promise<T> | T>): Promise<T>;",
    "f: (item: A) => Promise<B> | B): Promise<Array<B>>;",
    "spawn<T>(task: () => Promise<T> | T): void;",
  ] {
    assert!(text.contains(needle), "missing {needle} in:\n{text}");
  }
}

#[test]
fn effect_polymorphic_handlers_parameter_is_optional() {
  // ADR-0007: the unsuffixed variant of an effect-polymorphic
  // function is the plain calling convention, so its `handlers`
  // parameter is optional; a function-typed parameter with a
  // handled row carries the handlers argument.
  let dts = emit(
    "export effect Log { fn log(message: String) -> () }\nexport fn apply<e>(f: fn(Int) -> String with Log + e) -> String with Log + e = f(1)\nexport fn greet(name: String) -> String with Log {\n  log(`hi ${name}`)\n  `hi ${name}`\n}\n",
    &[],
  )
  .expect("module emits a .d.ts");
  assert!(
    dts.contains("handlers?: {"),
    "polymorphic handlers must be optional:\n{dts}"
  );
  assert!(
    dts.contains("f: (arg0: number, handlers: { Log: Log"),
    "handled-row parameter must carry handlers:\n{dts}"
  );
  assert!(
    dts.contains("export function greet(name: string, handlers: { Log: Log }): string;"),
    "concrete handlers stay required:\n{dts}"
  );
}

#[test]
fn derive_ord_and_bound_evidence_parameters() {
  // Decision 1 (Slice 3): `#[derive(Ord)]` gains the `Ord` derive
  // tag and a `$cmp` declaration; an exported bounded generic
  // function carries one trailing evidence parameter per bound
  // before `handlers`.
  let dts = emit(
    "#[derive(Ord)]\n\
     export struct Rank { score: Int }\n\
     #[derive(Ord)]\n\
     export struct Wrap<T: Ord> { v: T }\n\
     export effect Ask { fn ask() -> Int }\n\
     export fn maxOf<T: Ord>(a: T, b: T) -> T with Ask = if ask() > 0 { a } else { b }\n\
     export fn contains<T: Eq + Hash>(xs: Array<T>, x: T) -> Bool = true\n\
     export fn show<T: Inspect>(x: T) -> String = 'x'\n",
    &[],
  )
  .expect("module emits a .d.ts");
  assert!(
    dts.contains("@togi #[derive(Ord)] struct Rank"),
    "Ord derive tag missing:\n{dts}"
  );
  assert!(
    dts.contains("export function Rank$cmp(a: Rank, b: Rank): number;"),
    "$cmp declaration missing:\n{dts}"
  );
  assert!(
    dts.contains(
      "export function Wrap$cmp<T>(a: Wrap<T>, b: Wrap<T>, $ord_T: (a: T, b: T) => number): number;"
    ),
    "generic $cmp declaration missing:\n{dts}"
  );
  assert!(
    dts.contains(
      "export function maxOf<T>(a: T, b: T, $ord_T: (a: T, b: T) => number, handlers: { Ask: Ask }): T;"
    ),
    "bound evidence must precede handlers:\n{dts}"
  );
  assert!(
    dts.contains(
      "export function contains<T>(xs: Array<T>, x: T, $eq_T: (a: T, b: T) => boolean, $hash_T: (a: T) => number): boolean;"
    ),
    "multi-bound evidence missing:\n{dts}"
  );
  assert!(
    dts.contains("export function show<T>(x: T, $inspect_T: (a: T) => string): string;"),
    "inspect evidence missing:\n{dts}"
  );
}
