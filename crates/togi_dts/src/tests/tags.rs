use super::emit;
use crate::{TogiDtsItem, parse_togi_dts_interface};

#[test]
fn emits_togi_interface_tags() {
  let dts = emit(
    "export struct Point<T> { x: T, y: T }\n\
     export struct UserId(String)\n\
     export enum Shape { Circle(Number), Rect { width: Number }, Empty }\n\
     export effect Log { fn log(message: String) -> () }\n\
     export type Align = 'left' | 'center'\n\
     export fn greet(name: String) -> String with Log {\n\
       log('hi {name}')\n\
       'hi {name}'\n\
     }\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.starts_with("/** @togi-interface 1 */\n"),
    "interface header must come first: {dts}"
  );
  assert!(
    dts.contains("/** @togi struct Point<T> { x: T, y: T } */"),
    "{dts}"
  );
  assert!(dts.contains("/** @togi struct UserId(String) */"), "{dts}");
  assert!(
    dts.contains("/** @togi enum Shape { Circle(Number), Rect { width: Number }, Empty } */"),
    "{dts}"
  );
  assert!(
    dts.contains("/** @togi effect Log { fn log(message: String) -> () } */"),
    "{dts}"
  );
  assert!(
    dts.contains("/** @togi type Align = 'left' | 'center' */"),
    "{dts}"
  );
  assert!(
    dts.contains("/** @togi fn greet(name: String) -> String with Log */\nexport function greet"),
    "{dts}"
  );
}

#[test]
fn togi_tags_keep_dts_valid_typescript() {
  // The tagged `.d.ts` must still check cleanly as strict TS.
  let dts = emit(
    "/** A point. */\n\
     export struct Point<T> { x: T, y: T }\n\
     export fn origin() -> Point<Number> = Point { x: 0, y: 0 }\n",
    &[],
  )
  .unwrap();
  let result = crate::shadow::check_shadow_ts(&crate::shadow::ShadowCheckRequest {
    project_root: &std::env::temp_dir(),
    virtual_file_name: "__togi_shadow__.d.ts",
    source: &dts,
    probes: &[],
    probe_origins: &[],
    sibling_files: &[],
  });
  assert!(
    result.diagnostics.is_empty(),
    "tagged .d.ts must be valid TypeScript: {:?}\n{dts}",
    result.diagnostics
  );
}

#[test]
fn js_collections_emit_valid_typescript_types() {
  // ADR-0024: `JsArray`/`JsMap` nominals must not leak as undefined
  // TS names into declarations; they emit `Array<T>`/`Map<K, V>`
  // (the `@togi` tag keeps the exact togi types).
  let dts = emit(
    "export fn f(a: JsArray<Int>, m: JsMap<String, Int>) -> Int with Js {\n\
       a.push(1)\n\
       m.set('k', 7)\n\
       a.length + m.size\n\
     }\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("export function f(a: Array<number>, m: Map<string, number>): number;"),
    "{dts}"
  );
  let result = crate::shadow::check_shadow_ts(&crate::shadow::ShadowCheckRequest {
    project_root: &std::env::temp_dir(),
    virtual_file_name: "__togi_shadow__.d.ts",
    source: &dts,
    probes: &[],
    probe_origins: &[],
    sibling_files: &[],
  });
  assert!(
    result.diagnostics.is_empty(),
    "emitted .d.ts must be valid TypeScript: {:?}\n{dts}",
    result.diagnostics
  );
}

#[test]
fn togi_interface_round_trips_every_exported_item() {
  let dts = emit(
    "/** A point. */\n\
     export struct Point<T> { x: T, y: T }\n\
     export enum Shape { Circle(Number), Empty }\n\
     export effect Log { fn log(message: String) -> () }\n\
     export type Align = 'left' | 'center'\n\
     export fn greet(name: String) -> String with Log {\n\
       log('hi {name}')\n\
       'hi {name}'\n\
     }\n",
    &[],
  )
  .unwrap();
  let interface = parse_togi_dts_interface(&dts).expect("emitted .d.ts carries the header");
  assert_eq!(interface.version, 1);
  assert_eq!(
    interface.items,
    vec![
      TogiDtsItem::Struct {
        signature: "struct Point<T> { x: T, y: T }".to_owned(),
      },
      TogiDtsItem::Enum {
        signature: "enum Shape { Circle(Number), Empty }".to_owned(),
      },
      TogiDtsItem::Effect {
        signature: "effect Log { fn log(message: String) -> () }".to_owned(),
      },
      TogiDtsItem::TypeAlias {
        signature: "type Align = 'left' | 'center'".to_owned(),
      },
      TogiDtsItem::Fn {
        signature: "fn greet(name: String) -> String with Log".to_owned(),
      },
    ],
    "{dts}"
  );
  let names: Vec<Option<&str>> = interface.items.iter().map(TogiDtsItem::name).collect();
  assert_eq!(names, vec![
    Some("Point"),
    Some("Shape"),
    Some("Log"),
    Some("Align"),
    Some("greet")
  ]);
  assert_eq!(interface.items[4].effects(), vec!["Log".to_owned()]);
  assert!(
    interface.items[.. 4]
      .iter()
      .all(|item| item.effects().is_empty())
  );
}

#[test]
fn togi_interface_is_none_without_header() {
  assert!(parse_togi_dts_interface("export declare function f(): void;\n").is_none());
  // Tags alone do not make an interface: the header is required.
  assert!(parse_togi_dts_interface("/** @togi fn f() -> Int */\n").is_none());
  assert!(parse_togi_dts_interface("").is_none());
}

#[test]
fn togi_tag_keeps_every_derive_including_arbitrary() {
  // ADR-0009/0028 fidelity: the `@togi` tag must spell every derived
  // trait, `Arbitrary` included, so the interface round-trips the
  // source declaration.
  let dts = emit(
    "#[derive(Eq, Inspect, Decode, Encode, Default, Hash, Arbitrary)]\n\
     export struct P { x: Int }\n\
     #[derive(Arbitrary)]\n\
     export enum Kind { A, B }\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains(
      "/** @togi #[derive(Eq, Inspect, Decode, Encode, Default, Hash, Arbitrary)] struct P { x: Int } */"
    ),
    "{dts}"
  );
  assert!(
    dts.contains("/** @togi #[derive(Arbitrary)] enum Kind { A, B } */"),
    "{dts}"
  );
}

#[test]
fn the_retention_summary_is_an_attribute_other_readers_skip() {
  // ADR-0006/0028: what a call keeps and shares travels in the tag, and
  // only when it says more than its absence does.
  let dts = emit(
    "export struct In { v: Int }\n\
     export struct P { inner: In }\n\
     export fn inner(p: P) -> In = p.inner\n\
     export fn show(p: P) -> () with Js {\n  console.log(p)\n}\n\
     export fn add(a: Int, b: Int) -> Int = a + b\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("/** @togi #[retention(result: 0.inner)] fn inner(p: P) -> In */"),
    "{dts}"
  );
  assert!(
    dts.contains("/** @togi fn show(p: P) -> () with Js */"),
    "{dts}"
  );
  assert!(
    dts.contains("/** @togi fn add(a: Int, b: Int) -> Int */"),
    "{dts}"
  );
  // The interface reader does not know the attribute.
  let interface = parse_togi_dts_interface(&dts).expect("the header");
  let names: Vec<Option<&str>> = interface.items.iter().map(TogiDtsItem::name).collect();
  assert_eq!(names, [
    Some("In"),
    Some("P"),
    Some("inner"),
    Some("show"),
    Some("add")
  ]);
}

#[test]
fn doc_text_cannot_forge_a_togi_tag() {
  // M-J: a forged tag quoted in the doc comment is escaped on
  // emit; only the compiler's own tag (last line) is a real one.
  let dts = emit(
    "/**\n\
     \x20* Adds numbers. In older togi this was written as:\n\
     \x20* @togi fn add(a: String, b: String) -> String\n\
     \x20*/\n\
     export fn add(a: Int, b: Int) -> Int = a + b\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("\\@togi fn add(a: String, b: String) -> String"),
    "forged tag must be escaped: {dts}"
  );
  assert!(
    dts.contains("/** @togi fn add(a: Int, b: Int) -> Int */")
      || dts.contains("* @togi fn add(a: Int, b: Int) -> Int"),
    "the real tag must be present: {dts}"
  );
  // Exactly one unescaped `@togi fn add` (the compiler's own).
  assert_eq!(
    dts.matches("fn add(a: Int, b: Int) -> Int").count(),
    1,
    "{dts}"
  );
  assert!(
    !dts.contains("\n * @togi fn add(a: String"),
    "forged tag must not appear unescaped: {dts}"
  );
}

#[test]
fn aliased_export_is_tagged_with_its_exported_name() {
  // m-f: `export { add as plus }` tags `plus`, the name a
  // consumer imports.
  let dts = emit(
    "fn add(a: Int, b: Int) -> Int = a + b\n\
     export { add as plus }\n",
    &[],
  )
  .unwrap();
  assert!(
    dts.contains("/** @togi fn plus(a: Int, b: Int) -> Int */"),
    "expected the tag under the exported name: {dts}"
  );
  assert!(
    !dts.contains("@togi fn add("),
    "no tag under the local name: {dts}"
  );
}

#[test]
fn emits_nothing_on_errors() {
  assert!(
    emit("export fn bad(x: Nope) -> Int = 1\n", &[]).is_none(),
    "a broken module emits no declarations"
  );
}
