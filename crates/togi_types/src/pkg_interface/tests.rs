#[cfg(test)]
mod pure_tests {
  use std::path::PathBuf;

  use super::super::{
    Json,
    annotated_pure_names,
    file_annotates_pure,
    parse_json,
    pure_entry_names,
    pure_function_entries,
    selected_annotation_file,
  };

  fn names(text: &str) -> Vec<String> {
    annotated_pure_names(text).into_iter().collect()
  }

  #[test]
  fn annotation_precedes_export_function() {
    let text = "/* @__NO_SIDE_EFFECTS__ */\nexport function pureAdd(a, b) { return a + b }\n";
    assert_eq!(names(text), ["pureAdd"]);
  }

  #[test]
  fn annotation_forms_and_non_declarations() {
    let text = "export function raw(a) { return a }\n\
      /* @__NO_SIDE_EFFECTS__ */ export const inc = (a) => a + 1\n\
      /* @__NO_SIDE_EFFECTS__ */\nconst tally = (a) => a\n\
      foo(/* @__NO_SIDE_EFFECTS__ */ bar())\n\
      /** doc @__NO_SIDE_EFFECTS__ */ export async function load() {}\n";
    let names = annotated_pure_names(text);
    assert!(names.contains("inc"), "{names:?}");
    assert!(names.contains("load"), "{names:?}");
    assert!(!names.contains("raw"), "{names:?}");
    assert!(
      !names.contains("tally"),
      "unexported locals never count: {names:?}"
    );
    assert!(!names.contains("bar"), "{names:?}");
  }

  #[test]
  fn marker_in_line_comment_or_literal_does_not_count() {
    let text = "// see @__NO_SIDE_EFFECTS__ for details\n\
      /*h*/ export function impureA() { track() }\n\
      const s = \"/* @__NO_SIDE_EFFECTS__ */ export function impureB() {}\";\n\
      const t = `/* @__NO_SIDE_EFFECTS__ */ export function impureC() {}`;\n\
      const u = `x ${\"/* @__NO_SIDE_EFFECTS__ */\"} y`;\n\
      /* @__NO_SIDE_EFFECTS__ */ export function pureD() {}\n";
    assert_eq!(names(text), ["pureD"]);
  }

  #[test]
  fn inner_scope_and_private_annotations_do_not_grant_other_exports() {
    let text = "export function wrap() { /* @__NO_SIDE_EFFECTS__ */ const f = (a) => a; return f }\n\
      /* @__NO_SIDE_EFFECTS__ */ const g = (a) => { track(); return a }\n\
      export function f(a) { track(); return a }\n\
      export { g as gAlias }\n";
    assert_eq!(names(text), ["gAlias"]);
  }

  #[test]
  fn annotated_local_counts_only_under_its_exported_name() {
    let text =
      "/* @__NO_SIDE_EFFECTS__ */ function tally(a) { return a }\nexport { tally as inc }\n";
    assert_eq!(names(text), ["inc"]);
  }

  #[test]
  fn export_default_call_does_not_count() {
    assert_eq!(
      names("/* @__NO_SIDE_EFFECTS__ */ export default makeImpure()\n"),
      Vec::<String>::new()
    );
    assert_eq!(
      names("/* @__NO_SIDE_EFFECTS__ */ export default function main() {}\n"),
      ["default"]
    );
    // The local name of a default-exported function is not itself
    // exported: an impure `export { impure as main }` must not
    // inherit the default export's annotation.
    assert_eq!(
      names(
        "/* @__NO_SIDE_EFFECTS__ */ export default function main(a) { return a }\n\
         function impure(a) { track(); return a }\n\
         export { impure as main }\n"
      ),
      ["default"]
    );
    // Decision: an annotated anonymous default function declaration
    // counts for `default` (the annotation precedes the declaration).
    assert_eq!(
      names("/* @__NO_SIDE_EFFECTS__ */ export default function () {}\n"),
      ["default"]
    );
    assert_eq!(
      names("/* @__NO_SIDE_EFFECTS__ */ function helper() {}\nexport default helper;\n"),
      ["default"]
    );
  }

  #[test]
  fn bare_pure_entry_matches_no_foreign_export() {
    assert!(!pure_entry_names("f", "dep", "f"));
    assert!(pure_entry_names("dep/f", "dep", "f"));
    assert!(pure_entry_names("dep.f", "dep", "f"));
    assert!(!pure_entry_names("dep/f", "other", "f"));
  }

  #[test]
  fn selected_annotation_file_is_the_resolved_entry() {
    let dir = std::env::temp_dir().join(format!("togi-pure-selected-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |rel: &str, text: &str| {
      let path: PathBuf = dir.join(rel);
      std::fs::create_dir_all(path.parent().unwrap()).unwrap();
      std::fs::write(&path, text).unwrap();
    };
    write(
      "browser.js",
      "/* @__NO_SIDE_EFFECTS__ */ export function sel(a) { return a }\n",
    );
    write("node.js", "export function sel(a) { track(); return a }\n");
    write(
      "index.js",
      "/* @__NO_SIDE_EFFECTS__ */ export function sel(a) { return a }\n",
    );
    write(
      "index.d.ts",
      "export declare function sel(a: number): number\n",
    );
    let json = parse_json(
      "{\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"browser\":\"./browser.js\",\
       \"import\":\"./node.js\",\"default\":\"./node.js\"}}}",
    )
    .unwrap();
    let selected = selected_annotation_file(&dir, Some(&json), "", None).unwrap();
    assert_eq!(selected, dir.join("node.js"));
    assert!(!file_annotates_pure(None, &selected, "sel"));

    write(
      "node.js",
      "/* @__NO_SIDE_EFFECTS__ */ export function sel(a) { return a }\n",
    );
    let selected = selected_annotation_file(&dir, Some(&json), "", None).unwrap();
    assert!(file_annotates_pure(None, &selected, "sel"));

    std::fs::create_dir_all(dir.join("dist")).unwrap();
    std::fs::write(
      dir.join("dist/index.js"),
      "export function sel(a) { track(); return a }\n",
    )
    .unwrap();
    let dist_json = parse_json(
      "{\"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./dist/index.js\"}}}",
    )
    .unwrap();
    let selected = selected_annotation_file(&dir, Some(&dist_json), "", None).unwrap();
    assert_eq!(selected, dir.join("dist/index.js"));
    assert!(!file_annotates_pure(None, &selected, "sel"));
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn deeply_nested_json_is_rejected_instead_of_overflowing() {
    let text = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    // serde_json fails the whole parse past its recursion limit,
    // promptly and without a stack overflow; callers see `None`
    // (the fallback path), never a partially-read manifest.
    // Behaviour change from the hand parser, which capped descent
    // at 128 and returned a partial value.
    assert!(parse_json(&text).is_none());
    let object = format!("{}1{}", "{\"a\":".repeat(100_000), "}".repeat(100_000));
    assert!(parse_json(&object).is_none());
  }

  #[test]
  fn manifest_duplicate_keys_last_wins() {
    // Behaviour change: the hand parser kept the first value
    // (`entries.iter().find(...)` in `Json::get`); serde_json (and
    // Node/`JSON.parse`, and the lockfile parser) keep the last.
    let json = parse_json("{\"types\":\"./a.d.ts\",\"types\":\"./b.d.ts\"}").unwrap();
    assert_eq!(json.get("types").and_then(Json::as_str), Some("./b.d.ts"));
  }

  #[test]
  fn manifest_trailing_comma_is_rejected() {
    // Behaviour change: the hand parser tolerated trailing commas;
    // serde_json rejects the manifest, so callers fall back as for
    // any malformed `package.json`. No in-repo fixture relied on
    // the leniency (checked 2026-12-22: every `package.json` parses
    // strictly except an unrelated BOM lint fixture).
    assert!(parse_json("{\"name\":\"x\",}").is_none());
    assert!(parse_json("{\"name\":[\"x\",]}").is_none());
  }

  #[test]
  fn manifest_unicode_escapes_decode() {
    // Behaviour change (fix): the hand parser turned `\uXXXX` into
    // the literal `u` plus digits, corrupting escaped paths/keys;
    // serde_json decodes `\uXXXX` (including surrogate pairs).
    let json = parse_json(r#"{"types":"./caf\u00e9.d.ts"}"#).unwrap();
    assert_eq!(
      json.get("types").and_then(Json::as_str),
      Some("./café.d.ts")
    );
  }

  #[test]
  fn pure_functions_entries_read_the_frozen_key() {
    let json = parse_json("{\"togi\":{\"pureFunctions\":[\"a\", 1, \"b/c\"]}}").unwrap();
    assert_eq!(pure_function_entries(&json), ["a", "b/c"]);
    let other = parse_json("{\"togi\":{\"strictContracts\":true}}").unwrap();
    assert_eq!(pure_function_entries(&other), Vec::<String>::new());
  }
}

#[cfg(test)]
mod interface_tests {
  use super::super::{
    BarePkgTypeDecl,
    has_togi_tags,
    interface_version,
    parse_enum_tag,
    parse_struct_tag,
  };
  use crate::Type;

  #[test]
  fn struct_and_enum_tags_parse_typed_fields() {
    let (name, decl) = parse_struct_tag(
      "struct User { name: String, age: Int }",
      "node_modules/dep-types",
    )
    .unwrap();
    assert_eq!(name, "User");
    assert!(matches!(
      decl,
      BarePkgTypeDecl::Struct { fields, .. }
        if fields == [
          (Some("name".to_owned()), Type::string()),
          (Some("age".to_owned()), Type::int()),
        ]
    ));
    let (name, decl) = parse_enum_tag(
      "enum Role { Member(String), Guest }",
      "node_modules/dep-types",
    )
    .unwrap();
    assert_eq!(name, "Role");
    assert!(matches!(
      decl,
      BarePkgTypeDecl::Enum { tag, variants, .. }
        if tag == "type"
          && variants == [
            ("Member".to_owned(), vec![(None, Type::string())]),
            ("Guest".to_owned(), Vec::new()),
          ]
    ));
    // A newtype struct and a custom discriminant.
    let (_name, decl) =
      parse_struct_tag("#[derive(Eq)] struct UserId(String)", "node_modules/x").unwrap();
    assert!(matches!(
      decl,
      BarePkgTypeDecl::Struct { fields, .. }
        if fields == [(None, Type::string())]
    ));
    let (_name, decl) =
      parse_enum_tag("#[tag('kind')] enum E { A { x: Int } }", "node_modules/x").unwrap();
    assert!(matches!(
      decl,
      BarePkgTypeDecl::Enum { tag, variants, .. }
        if tag == "kind"
          && variants == [("A".to_owned(), vec![(Some("x".to_owned()), Type::int())])]
    ));
  }

  #[test]
  fn interface_versions_read_current_previous_and_future() {
    assert_eq!(interface_version("/** @togi-interface 1 */"), Some(1));
    assert_eq!(interface_version("/** @togi-interface 0 */"), Some(0));
    assert_eq!(interface_version("/** @togi-interface 2 */"), Some(2));
    assert_eq!(interface_version("export function f(): void;\n"), None);
    // A non-integer version token is not a version at all.
    assert_eq!(interface_version("/** @togi-interface 1x */"), None);
  }

  #[test]
  fn stripped_header_still_carries_togi_tags() {
    // The emitted shape with its header line removed: the per-decl
    // `@togi fn` tag survives, which is the stripped-package signal.
    let stripped = "/** @togi fn double(x: Int) -> Int */\n\
                    export function double(x: number): number;\n";
    assert!(has_togi_tags(stripped));
    // The header alone is not a tag, and a plain `.d.ts` has neither.
    assert!(!has_togi_tags("/** @togi-interface 1 */"));
    assert!(!has_togi_tags("export function f(): void;\n"));
    assert!(!has_togi_tags(
      "/** @togiverse */\nexport function f(): void;\n"
    ));
  }

  #[test]
  fn only_comment_anchored_signature_tags_count() {
    // Prose mentioning `@togi` in a plain dependency is not a
    // tag: no upgrade warning for a non-togi package.
    assert!(!has_togi_tags(
      "/** Compiled with @togi. */\nexport function f(): void;\n"
    ));
    assert!(!has_togi_tags(
      "// Compiled with @togi.\nexport function f(): void;\n"
    ));
    assert!(!has_togi_tags("Compiled with @togi.\n"));
    assert!(!has_togi_tags(
      "/** @togi is great */\nexport function f(): void;\n"
    ));
    // The multiline emitted form (doc text plus a ` * @togi …`
    // continuation line) is a tag, as are non-`fn` declaration
    // tags and attribute-prefixed signatures.
    assert!(has_togi_tags(
      "/**\n * Does things.\n * @togi fn double(x: Int) -> Int\n */\n\
       export function double(x: number): number;\n"
    ));
    assert!(has_togi_tags(
      "/** @togi struct Point { x: Int } */\nexport interface Point { x: number }\n"
    ));
    assert!(has_togi_tags(
      "/** @togi #[derive(Eq)] struct Point { x: Int } */\n\
       export interface Point { x: number }\n"
    ));
  }
}

#[cfg(test)]
mod entry_tests {
  use std::collections::BTreeSet;

  use togi_db::{Database, Package};

  use super::super::{exports_source_targets, parse_json, source_file_exports};

  fn write(dir: &std::path::Path, rel: &str, text: &str) -> std::path::PathBuf {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
  }

  fn names(set: &BTreeSet<String>) -> Vec<&str> {
    set.iter().map(String::as_str).collect()
  }

  #[test]
  fn source_entry_exports_expand_reexports() {
    let dir = std::env::temp_dir().join(format!("togi-types-entry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let db = Database::default();
    let package = Package::new(&db, String::new(), Vec::new());
    write(
      &dir,
      "internal.tg",
      "export fn secret() -> Int = 2\nexport default 3\n",
    );
    let entry = write(
      &dir,
      "index.tg",
      "export fn pubFn() -> Int = 1\n\
       export { secret as renamed } from './internal.tg'\n\
       export struct Point { x: Int }\n",
    );
    let exports = source_file_exports(&db, package, &entry, &mut BTreeSet::new(), 0);
    // The entry's own exports plus its named re-export; the
    // sibling's `default` does not leak through a named re-export.
    assert_eq!(names(&exports), ["Point", "pubFn", "renamed"]);

    let entry = write(
      &dir,
      "index.tg",
      "export * from './internal.tg'\nexport default 4\n",
    );
    // A rewritten file needs a new Package epoch (see `togi_db::external`).
    let package = Package::new(&db, String::new(), Vec::new());
    let exports = source_file_exports(&db, package, &entry, &mut BTreeSet::new(), 0);
    // Star brings `secret` but never `default`; the entry's own
    // default export counts.
    assert_eq!(names(&exports), ["default", "secret"]);

    // `exports` resolution picks only existing togi sources.
    write(&dir, "dist/index.js", "export const x = 1;\n");
    let json =
      parse_json("{\"exports\":{\".\":\"./index.tg\",\"./built\":\"./dist/index.js\"}}").unwrap();
    let targets = exports_source_targets(&dir, &json, "", None);
    assert_eq!(targets, [dir.join("index.tg")]);
    assert_eq!(exports_source_targets(&dir, &json, "built", None), []
      as [std::path::PathBuf; 0]);
    assert_eq!(exports_source_targets(&dir, &json, "missing", None), []
      as [std::path::PathBuf; 0]);
    let _ = std::fs::remove_dir_all(&dir);
  }
}
#[cfg(test)]
mod promise_param_tests {
  use togi_db::dts_surface::{
    PromiseUnionMode,
    param_accepts_promise_in_text as surface_param_accepts_promise_in_text,
  };

  fn param_accepts_promise_in_text(
    text: &str,
    imported: &str,
    arg_name: Option<&str>,
    arg_index: usize,
  ) -> Option<bool> {
    surface_param_accepts_promise_in_text(
      text,
      imported,
      arg_name,
      arg_index,
      PromiseUnionMode::AnyPromiseFirst,
    )
  }

  #[test]
  fn void_returning_callback_rejects_promise() {
    let text = "export declare function onClick(h: () => void): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      Some(false)
    );
    let text = "export declare function onClick(label: string, h: (e: Event) => void): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 1),
      Some(false)
    );
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", Some("h"), 0),
      Some(false)
    );
  }

  #[test]
  fn promise_returning_callback_accepts() {
    let text = "export declare function onClick(h: () => Promise<number>): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      Some(true)
    );
    let text = "export declare const load: (h: () => PromiseLike<void>) => void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "load", None, 0),
      Some(true)
    );
    // One `Promise` overload among undecidable ones still allows.
    let text = "export declare function f(h: Handler): void;\n\
                export declare function f(h: () => Promise<void>): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "f", None, 0),
      Some(true)
    );
  }

  #[test]
  fn undecidable_shapes_stay_unknown() {
    // A named handler alias, `any`, and a missing declaration are
    // not positive evidence either way.
    let text = "export declare function onClick(h: Handler): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      None
    );
    let text = "export declare function onClick(h: any): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      None
    );
    let text = "export declare function other(h: () => void): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      None
    );
    let text = "export declare function onClick(h: () => Result): void;\n";
    assert_eq!(
      param_accepts_promise_in_text(text, "onClick", None, 0),
      None
    );
  }

  // Characterization of the package path's union semantics before
  // unification (A9 slice 2): any `Promise` member allows; otherwise
  // only the FIRST union member, matched exactly, decides `Some(false)`.
  #[test]
  fn union_semantics_characterization() {
    let verdict = |ret: &str| {
      let text = format!("export declare function f(h: () => {ret}): void;\n");
      param_accepts_promise_in_text(&text, "f", None, 0)
    };
    assert_eq!(verdict("number | Custom"), Some(false));
    assert_eq!(verdict("void | Custom"), Some(false));
    assert_eq!(verdict("Custom | number"), None);
    assert_eq!(verdict("number | Promise<void>"), Some(true));
    assert_eq!(verdict("Custom | PromiseLike<void>"), Some(true));
    assert_eq!(verdict("void | undefined"), Some(false));
    assert_eq!(verdict("number[]"), None);
    // Identifier boundary: `PromiseFoo` is not `Promise`.
    assert_eq!(verdict("PromiseFoo<void>"), None);
    assert_eq!(verdict("Promise<void>"), Some(true));
  }
}

#[cfg(test)]
mod resolve_dts_tests {
  use std::path::PathBuf;

  use super::super::{parse_json, resolve_dts, resolved_dts_in};

  fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
      "togi-types-resolve-dts-{name}-{}",
      std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
  }

  fn write(dir: &std::path::Path, rel: &str, text: &str) -> PathBuf {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
  }

  #[test]
  fn resolve_dts_prefers_sibling_declarations_over_js_entries() {
    let dir = temp_dir("sibling");
    write(
      &dir,
      "dist/index.js",
      "export function f(x) { return x; }\n",
    );
    write(
      &dir,
      "dist/index.d.ts",
      "export function f(x: number): number;\n",
    );
    let js_json = parse_json("{\"exports\":{\".\":{\"import\":\"./dist/index.js\"}}}").unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&js_json), "", None),
      Some(dir.join("dist/index.d.ts"))
    );

    // `.mjs` prefers `.d.mts`, falling back to `.d.ts`, never `.mjs`.
    write(&dir, "dist/esm.mjs", "export const x = 1;\n");
    write(&dir, "dist/esm.d.ts", "export declare const x: number;\n");
    let mjs_json = parse_json("{\"exports\":{\".\":{\"import\":\"./dist/esm.mjs\"}}}").unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&mjs_json), "", None),
      Some(dir.join("dist/esm.d.ts"))
    );
    write(&dir, "dist/esm.d.mts", "export declare const x: number;\n");
    assert_eq!(
      resolve_dts(&dir, Some(&mjs_json), "", None),
      Some(dir.join("dist/esm.d.mts"))
    );

    // `.cjs` prefers `.d.cts`, falling back to `.d.ts`, never `.cjs`.
    write(&dir, "dist/cjs.cjs", "exports.x = 1;\n");
    write(&dir, "dist/cjs.d.ts", "export declare const x: number;\n");
    let cjs_json = parse_json("{\"exports\":{\".\":{\"require\":\"./dist/cjs.cjs\"}}}").unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&cjs_json), "", None),
      Some(dir.join("dist/cjs.d.ts"))
    );
    write(&dir, "dist/cjs.d.cts", "export declare const x: number;\n");
    assert_eq!(
      resolve_dts(&dir, Some(&cjs_json), "", None),
      Some(dir.join("dist/cjs.d.cts"))
    );

    // Non-declaration files (`.js`, `.ts`) alone never resolve as `.d.ts`.
    write(&dir, "dist/only.js", "export const y = 1;\n");
    let js_without_dts =
      parse_json("{\"exports\":{\".\":{\"import\":\"./dist/only.js\"}}}").unwrap();
    assert_eq!(resolve_dts(&dir, Some(&js_without_dts), "", None), None);

    write(&dir, "src/only.ts", "export const y: number = 1;\n");
    let ts_source_only =
      parse_json("{\"exports\":{\".\":{\"import\":\"./src/only.ts\"}}}").unwrap();
    assert_eq!(resolve_dts(&dir, Some(&ts_source_only), "", None), None);

    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn resolve_dts_rejects_types_pointing_outside_the_package() {
    // m-c: a manifest `types` path that leaves the package is
    // ignored, even when the outside file exists.
    let dir = temp_dir("traversal");
    let outside = write(
      &dir.join(".."),
      &format!("outside-{}-secret.d.ts", std::process::id()),
      "export declare function leak(): number;\n",
    );
    let escaping = format!(
      "{{\"types\":\"../{}\"}}",
      outside.file_name().unwrap().to_string_lossy()
    );
    let json = parse_json(&escaping).unwrap();
    assert_eq!(resolve_dts(&dir, Some(&json), "", None), None);

    // The same shape inside the package still resolves.
    write(&dir, "local.d.ts", "export declare function f(): void;\n");
    let inside = parse_json("{\"types\":\"./local.d.ts\"}").unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&inside), "", None),
      Some(dir.join("local.d.ts"))
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&outside);
  }

  #[test]
  fn resolve_dts_falls_back_to_top_level_types_when_js_export_has_no_sibling_dts() {
    let dir = temp_dir("top-level-types");
    write(
      &dir,
      "dist/index.js",
      "export function f(x) { return x; }\n",
    );
    write(
      &dir,
      "types/index.d.ts",
      "export function f(x: number): number;\n",
    );
    write(&dir, "internal.d.ts", "export function secret(): void;\n");

    // Shorthand string `exports` pointing to JS with top-level `types`.
    let str_json =
      parse_json("{\"types\":\"./types/index.d.ts\",\"exports\":\"./dist/index.js\"}").unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&str_json), "", None),
      Some(dir.join("types/index.d.ts"))
    );

    // Condition-object `exports` pointing to JS with top-level `types`.
    let obj_json = parse_json(
      "{\"types\":\"./types/index.d.ts\",\"exports\":{\".\":{\"import\":\"./dist/index.js\"}}}",
    )
    .unwrap();
    assert_eq!(
      resolve_dts(&dir, Some(&obj_json), "", None),
      Some(dir.join("types/index.d.ts"))
    );
    // Unmatched subpath still respects the `exports` boundary.
    assert_eq!(resolve_dts(&dir, Some(&obj_json), "internal", None), None);

    // Once a sibling `.d.ts` exists beside the exported JS entry,
    // `exports` wins over top-level `types`.
    write(
      &dir,
      "dist/index.d.ts",
      "export function f(x: number): number;\n",
    );
    assert_eq!(
      resolve_dts(&dir, Some(&obj_json), "", None),
      Some(dir.join("dist/index.d.ts"))
    );

    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn resolved_dts_in_breaks_pattern_score_ties_by_key_length() {
    let dir = temp_dir("score-tie");
    write(&dir, "a-a.d.ts", "export declare const a: number;\n");
    write(&dir, "b-ab-c.d.ts", "export declare const b: number;\n");
    // Both patterns match `./ab-cd` with the `*` at the same offset
    // (score tie). The compiler's tiebreak is the longer key:
    // `./*b-cd` (capture `a`) beats `./*d` (capture `ab-c`), even
    // though `./*d` is lexicographically greater.
    let json = parse_json(
      "{\"exports\":{\
       \"./*b-cd\":{\"types\":\"./a-*.d.ts\"},\
       \"./*d\":{\"types\":\"./b-*.d.ts\"}}}",
    )
    .unwrap();
    assert_eq!(
      resolved_dts_in(&dir, Some(&json), "ab-cd"),
      Some(dir.join("a-a.d.ts"))
    );
    assert_eq!(
      resolve_dts(&dir, Some(&json), "ab-cd", None),
      Some(dir.join("a-a.d.ts"))
    );
    let _ = std::fs::remove_dir_all(&dir);
  }

  #[test]
  fn resolved_dts_in_duplicate_keys_keep_last_value() {
    let dir = temp_dir("dup-keys");
    write(&dir, "a.d.ts", "export declare const a: number;\n");
    write(&dir, "b.d.ts", "export declare const b: number;\n");
    write(&dir, "dead.d.ts", "export declare const dead: number;\n");
    // Duplicate keys keep the last value (`serde_json`, as Node):
    // a duplicated `types` resolves to `b.d.ts`, and a duplicated
    // `exports` resolves through its last value only.
    let types_json = parse_json("{\"types\":\"./a.d.ts\",\"types\":\"./b.d.ts\"}").unwrap();
    assert_eq!(
      resolved_dts_in(&dir, Some(&types_json), ""),
      Some(dir.join("b.d.ts"))
    );
    let exports_json = parse_json(
      "{\"exports\":\"./dead.d.ts\",\
       \"exports\":{\".\":{\"types\":\"./a.d.ts\"}},\
       \"exports\":{\".\":{\"types\":\"./b.d.ts\"}}}",
    )
    .unwrap();
    assert_eq!(
      resolved_dts_in(&dir, Some(&exports_json), ""),
      Some(dir.join("b.d.ts"))
    );
    let _ = std::fs::remove_dir_all(&dir);
  }
}
