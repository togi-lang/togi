use std::{
  path::Path,
  sync::atomic::{AtomicU32, Ordering},
};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;
use togi_types::Type;

use super::{EXTERN_TYPE_ERROR_CODE, check_module_externs};

/// Runs the extern shadow check over a one-file module in a fresh
/// temporary project root (bundled TS libs only).
fn check(source: &str) -> Vec<togi_db::Diagnostic> {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "togi-dts-extern-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  std::fs::create_dir_all(&root).expect("create temp project root");
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = check_module_externs(&db, package, file, &root);
  let _ = std::fs::remove_dir_all(&root);
  diagnostics
}

#[test]
fn import_meta_emits_in_shadow() {
  // A7: `import.meta` emits verbatim in the shadow TS, so the
  // real `URL` signature validates the base argument.
  let diagnostics = check(
    "fn f() with Js {\n  let u = new URL('./worker.mjs', import.meta.url)\n  console.log(u.pathname)\n}\n",
  );
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn outflow_number_into_int_setter_reports() {
  // The outflow direction: a value that may have a fraction into
  // a setter whose parameter type stems from the `Int` given to
  // the generic `useState`.
  let dts = "export declare function useState<S>(s: S): [S, (next: S) => void];\n\
             export declare function num(): number;\n";
  let bad = "import { useState, num } from 'libpkg'\n\
             export fn f() -> Int with Js {\n\
             \x20 let (n, setN) = useState(0)\n\
             \x20 setN(num())\n\
             \x20 n\n\
             }\n";
  let diagnostics = check_with_libpkg_dts(bad, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostics[0].message().contains("may have a fraction"),
    "expected the fraction message, got {}",
    diagnostics[0].message()
  );
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(bad, "num()"),
    "diagnostic must point at the fractionable argument: {diagnostics:?}"
  );

  // A togi `Number` variable is fractionable too.
  let bad_number = bad
    .replace("setN(num())", "setN(m)")
    .replace("setN(m)", "let m: Number = num()\n\x20 setN(m)");
  let diagnostics = check_with_libpkg_dts(&bad_number, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("may have a fraction"),
    "expected the fraction message, got {}",
    diagnostics[0].message()
  );
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(&bad_number, "setN(m)") + u32::try_from("setN(".len()).expect("prefix length fits"),
    "diagnostic must point at the Number argument: {diagnostics:?}"
  );

  for source in [
    // The state value itself, incremented: an `Int` throughout.
    "import { useState } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let (n, setN) = useState(0)\n\
     \x20 setN(n + 1)\n\
     \x20 n\n\
     }\n",
    // `Math.floor` always returns an integer.
    "import { useState, num } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let (n, setN) = useState(0)\n\
     \x20 setN(Math.floor(num()))\n\
     \x20 n\n\
     }\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "integer source must pass: {source} got {diagnostics:?}"
    );
  }

  // The updater-callback overload: `x` is the `Int` state.
  let dts_cb =
    "export declare function useState<S>(s: S): [S, (next: S | ((s: S) => S)) => void];\n";
  let diagnostics = check_with_libpkg_dts(
    "import { useState } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let (n, setN) = useState(0)\n\
     \x20 setN(x => x + 1)\n\
     \x20 n\n\
     }\n",
    false,
    dts_cb,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "updater callback must pass, got {diagnostics:?}"
  );
}

/// The setter programs against React's real declaration shapes:
/// `useState<S>(initial: S | (() => S)): [S, Dispatch<SetStateAction<S>>]`
/// with `SetStateAction<S> = S | ((prev: S) => S)` behind the
/// `Dispatch` alias. A non-function argument must be judged
/// against the `S` member of that union, not discharged by the
/// updater member.
fn react_setter_fixtures() -> (&'static str, &'static str) {
  let dts = "export type Dispatch<A> = (value: A) => void;\n\
             export type SetStateAction<S> = S | ((prev: S) => S);\n\
             export declare function useState<S>(initial: S | (() => S)): [S, Dispatch<SetStateAction<S>>];\n\
             export declare function useRef<T>(v: T): { current: T };\n\
             export declare function useReducer<S, A>(r: (s: S, a: A) => S, s: S): [S, Dispatch<A>];\n\
             export declare function useMemo<T>(f: () => T, deps: readonly unknown[]): T;\n\
             export declare function useCallback<T extends (...a: any[]) => any>(f: T, deps: readonly unknown[]): T;\n\
             export declare function useEffect(f: () => void, deps?: readonly unknown[]): void;\n\
             export declare function num(): number;\n\
             export declare class Box<T> { constructor(v: T); set(v: T): void; get(): T }\n\
             export declare function on(name: string, cb: (x: number) => void): void;\n";
  let preamble = "import { Box, on, num, useReducer, useState } from 'libpkg'\n\
                  struct Item { id: Int, w: Number }\n\
                  fn t() -> () with Js {\n\
                  \x20 let (n, setN) = useState(0)\n\
                  \x20 let (w, setW) = useState(1.5)\n\
                  \x20 let (xs, setXs) = useState([1, 2])\n\
                  \x20 let (it, setIt) = useState(Item { id: 1, w: 2.5 })\n\
                  \x20 let (o, dispatch) = useReducer((s: Int, a: Int) => s + a, 0)\n\
                  \x20 let b = new Box(1)\n";
  (dts, preamble)
}

#[test]
fn outflow_react_setter_programs_rejected() {
  let (dts, preamble) = react_setter_fixtures();
  // `(bad line, argument needle, argument offset within the line prefix)`
  // The diagnostic must point at the argument; for the two
  // whole-argument needles the offset is the needle's own start.
  for (line, needle, prefix) in [
    ("setN(num())", "num()", 0_u32),
    ("setN(1.5)", "setN(", 5),
    ("setN(w)", "setN(", 5),
    ("setN(n / 2)", "n / 2", 0),
    ("dispatch(num())", "dispatch(", 9),
    ("b.set(num())", "b.set(", 6),
    ("setXs([num()])", "[num()]", 0),
    ("setN(x => x / 2)", "x => x / 2", 0),
    ("on('x', x => setN(x))", "setN(", 5),
  ] {
    let source = format!("{preamble}\x20 {line}\n}}\n");
    let diagnostics = check_with_libpkg_dts(&source, false, dts, &[]);
    assert_eq!(diagnostics.len(), 1, "{line}: {diagnostics:?}");
    assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE, "{line}");
    assert!(
      diagnostics[0].message().contains("may have a fraction"),
      "{line}: {}",
      diagnostics[0].message()
    );
    assert_eq!(
      u32::from(diagnostics[0].range().expect("range").start()),
      offset_of(&source, needle) + prefix,
      "{line} must point at the argument: {diagnostics:?}"
    );
  }
  // A togi `Number` value is named as such, not as a TypeScript
  // `number`; a value from JavaScript keeps the other message.
  let togi_number =
    check_with_libpkg_dts(&format!("{preamble}\x20 setN(w)\n}}\n"), false, dts, &[]);
  assert!(
    togi_number[0].message().contains("togi `Number`")
      && !togi_number[0].message().contains("TypeScript"),
    "togi Number message: {}",
    togi_number[0].message()
  );
  let ts_number =
    check_with_libpkg_dts(&format!("{preamble}\x20 setN(num())\n}}\n"), false, dts, &[
    ]);
  assert!(
    ts_number[0].message().contains("TypeScript `number`"),
    "TypeScript number message: {}",
    ts_number[0].message()
  );
}

#[test]
fn outflow_react_setter_programs_accepted() {
  let (dts, preamble) = react_setter_fixtures();
  // `Item { id: 1, w: 1 }` into `setIt`: the `Int` field holds an
  // integer literal and the `Number` field accepts `1`. Passes.
  let diagnostics = check_with_libpkg_dts(
    &format!("{preamble}\x20 setIt(Item {{ id: 1, w: 1 }})\n}}\n"),
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "correct setIt call must pass, got {diagnostics:?}"
  );
  // The whole correct program passes without a diagnostic.
  let ok = "import { Box, on, num, useCallback, useEffect, useMemo, useReducer, useRef, useState } from 'libpkg'\n\
            struct Item { id: Int, w: Number }\n\
            fn ok() -> () with Js {\n\
            \x20 let (n, setN) = useState(0)\n\
            \x20 let (w, setW) = useState(1.5)\n\
            \x20 let (s, setS) = useState('a')\n\
            \x20 let (it, setIt) = useState(Item { id: 1, w: 2.5 })\n\
            \x20 let (xs, setXs) = useState([1, 2])\n\
            \x20 let (o, dispatch) = useReducer((s: Int, a: Int) => s + a, 0)\n\
            \x20 setN(n + 1)\n\
            \x20 setN(x => x + 1)\n\
            \x20 setN(xs.length)\n\
            \x20 setN(Math.max(n, 3))\n\
            \x20 setN(Math.round(num()))\n\
            \x20 setN(if n > 3 { 0 } else { n })\n\
            \x20 setW(num())\n\
            \x20 setW(w * 2.5)\n\
            \x20 setW(n)\n\
            \x20 setS(s + 'b')\n\
            \x20 setIt(Item { ...it, w: num() })\n\
            \x20 setXs([...xs, 3])\n\
            \x20 setXs(xs.map(x => x + 1))\n\
            \x20 dispatch(2)\n\
            \x20 let r = useRef(0)\n\
            \x20 let m = useMemo(() => n * 2, [n])\n\
            \x20 setN(m)\n\
            \x20 let b = new Box(1)\n\
            \x20 b.set(4)\n\
            \x20 on('x', x => setW(x))\n\
            \x20 useEffect(() => { setN(5) }, [n])\n\
            \x20 let cb = useCallback((k: Int) => setN(k), [])\n\
            \x20 cb(4)\n\
            \x20 console.log(Math.max(num(), 1), [1, 2].indexOf(2), r, String(num()))\n\
            }\n";
  let diagnostics = check_with_libpkg_dts(ok, false, dts, &[]);
  assert!(
    diagnostics.is_empty(),
    "ok program must pass without a diagnostic, got {diagnostics:?}"
  );
}

/// Soundness regressions in the branded outflow walk: a
/// non-branded union member must not discharge the brand for a
/// value that does not fit it, a mutable binding's initializer
/// must not vouch for its later value, a generic call must
/// forward the integerish closure it is judged by, and an
/// untyped spread must not supply a branded field.
#[test]
fn outflow_soundness_regressions_rejected() {
  let (dts, _preamble) = react_setter_fixtures();
  // `Option<Int>` setter: `undefined` must not discharge the
  // brand for `num()`, while `None` and an integer still pass.
  let option_preamble = "import { num, useState } from 'libpkg'\n\
                         fn t(init: Option<Int>) -> () with Js {\n\
                         \x20 let (o, setO) = useState(init)\n";
  let source = format!("{option_preamble}\x20 setO(num())\n}}\n");
  let diagnostics = check_with_libpkg_dts(&source, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "setO(num()): {diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("may have a fraction"),
    "setO(num()): {}",
    diagnostics[0].message()
  );
  for line in ["setO(1)", "setO(None)", "setO(Some(1))"] {
    let source = format!("{option_preamble}\x20 {line}\n}}\n");
    let diagnostics = check_with_libpkg_dts(&source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "{line} into Option<Int> setter must pass, got {diagnostics:?}"
    );
  }

  // A reassigned mutable binding: its integer initializer does
  // not vouch for the fraction assigned later.
  let reassigned = "import { num, useState } from 'libpkg'\n\
                    fn t() -> () with Js {\n\
                    \x20 let (n, setN) = useState(0)\n\
                    \x20 let mut m: Number = 0\n\
                    \x20 m = 1.5\n\
                    \x20 setN(m)\n\
                    }\n";
  let diagnostics = check_with_libpkg_dts(reassigned, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "reassigned let mut: {diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("may have a fraction"),
    "reassigned let mut: {}",
    diagnostics[0].message()
  );
  // The same laundering through a mutable binding whose
  // initializer is a tracked integer (`useMemo`): the later
  // assignment of a fraction voids the initializer.
  let reassigned_memo = "import { num, useMemo, useState } from 'libpkg'\n\
                         fn t() -> () with Js {\n\
                         \x20 let (n, setN) = useState(0)\n\
                         \x20 let mut m = useMemo(() => n * 2, [n])\n\
                         \x20 m = num()\n\
                         \x20 setN(m)\n\
                         }\n";
  let diagnostics = check_with_libpkg_dts(reassigned_memo, false, dts, &[]);
  assert_eq!(
    diagnostics.len(),
    1,
    "reassigned useMemo binding: {diagnostics:?}"
  );
  assert!(
    diagnostics[0].message().contains("may have a fraction"),
    "reassigned useMemo binding: {}",
    diagnostics[0].message()
  );

  // Generic calls: only the closure the return type is inferred
  // from counts, and the call must return a number.
  let generic_dts = format!(
    "{dts}export declare function pick<T, U>(a: () => T, b: () => U): U;\n\
     export declare function measure<T>(f: () => T): number;\n"
  );
  let generic_preamble = "import { measure, num, pick, useCallback, useMemo, useState } from 'libpkg'\n\
                          fn t() -> () with Js {\n\
                          \x20 let (n, setN) = useState(0)\n";
  for line in [
    "useCallback(() => n * 2, [])",
    "pick(() => n * 2, () => num())",
    "measure(() => n * 2)",
  ] {
    let source = format!("{generic_preamble}\x20 let m = {line}\n\x20 setN(m)\n}}\n");
    let diagnostics = check_with_libpkg_dts(&source, false, &generic_dts, &[]);
    assert_eq!(
      diagnostics.len(),
      1,
      "{line} into Int setter: {diagnostics:?}"
    );
    assert!(
      diagnostics[0].message().contains("may have a fraction"),
      "{line}: {}",
      diagnostics[0].message()
    );
  }
  let source =
    format!("{generic_preamble}\x20 let m = useMemo(() => n * 2, [n])\n\x20 setN(m)\n}}\n");
  let diagnostics = check_with_libpkg_dts(&source, false, &generic_dts, &[]);
  assert!(
    diagnostics.is_empty(),
    "useMemo integer closure must pass, got {diagnostics:?}"
  );

  // An `any` value cannot supply the branded `id` field, here
  // overriding the branded spread of the current state record:
  // the later property wins, and `a` proves nothing.
  let spread_dts = format!("{dts}export declare function anyObj(): any;\n");
  let source = "import { anyObj, useState } from 'libpkg'\n\
                fn t() -> () with Js {\n\
                \x20 let (it, setIt) = useState({ id: 1, w: 2.5 })\n\
                \x20 let a = anyObj()\n\
                \x20 setIt({ ...it, id: a })\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, &spread_dts, &[]);
  assert_eq!(diagnostics.len(), 1, "any spread: {diagnostics:?}");
  assert_eq!(
    diagnostics[0].code(),
    EXTERN_TYPE_ERROR_CODE,
    "any spread: {}",
    diagnostics[0].message()
  );
}

/// A parameter declared `number` in the `.d.ts` accepts everything
/// in one shadow check; a setter candidate pays for the branded
/// second check.
#[test]
fn outflow_declared_number_param_runs_one_check() {
  // A parameter declared `number` in the `.d.ts` accepts
  // everything, and its module runs one shadow check only.
  crate::shadow::shadow_runs_reset();
  let dts_num = "export declare function takeNum(x: number): void;\n\
                 export declare function num(): number;\n";
  let diagnostics = check_with_libpkg_dts(
    "import { takeNum, num } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 takeNum(num())\n\
     \x20 0\n\
     }\n",
    false,
    dts_num,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "declared number parameter must accept all, got {diagnostics:?}"
  );
  assert_eq!(
    crate::shadow::shadow_runs(),
    1,
    "a declared-number call must not pay for the branded pass"
  );

  // The rejected setter call pays for the branded pass.
  let dts = "export declare function useState<S>(s: S): [S, (next: S) => void];\n\
             export declare function num(): number;\n";
  let bad = "import { useState, num } from 'libpkg'\n\
             export fn f() -> Int with Js {\n\
             \x20 let (n, setN) = useState(0)\n\
             \x20 setN(num())\n\
             \x20 n\n\
             }\n";
  crate::shadow::shadow_runs_reset();
  let diagnostics = check_with_libpkg_dts(bad, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(
    crate::shadow::shadow_runs(),
    2,
    "an outflow candidate must run the branded second check"
  );
}

/// Fifteen ordinary interop programs (Array/Map/Set/Promise,
/// callbacks, an `node:fs`-shaped read, generics) that were
/// accepted before outflow checking and must stay accepted.
#[test]
fn ordinary_interop_programs_pass() {
  let dts = "export declare function num(): number;\n\
             export declare function text(): string;\n\
             export declare const xs: number[];\n\
             export declare const strs: string[];\n\
             export declare const m: Map<string, number>;\n\
             export declare const s: Set<number>;\n\
             export declare function prom(): Promise<number>;\n\
             export declare function readFile(path: string): string;\n\
             export declare function onEvent(cb: (v: number) => void): void;\n\
             export declare function takeStrs(v: string[]): void;\n\
             export declare function takeObj(o: { n: number }): void;\n";
  for source in [
    // 1. Array push of an extern number (declared `number[]`).
    "import { xs, num } from 'libpkg'\nexport fn f() -> Int with Js {\n\x20 xs.push(num())\n\x20 xs.length\n}\n",
    // 2. Array map with a contextually typed callback.
    "import { xs } from 'libpkg'\nexport fn f() -> Int with Js = xs.map(x => x + 1).length\n",
    // 3. Map set + size.
    "import { m, num } from 'libpkg'\nexport fn f() -> Int with Js {\n\x20 m.set('a', num())\n\x20 m.size\n}\n",
    // 4. Map has into a branch.
    "import { m } from 'libpkg'\nexport fn f() -> Int with Js = if m.has('a') { 1 } else { 0 }\n",
    // 5. Set add + size.
    "import { s, num } from 'libpkg'\nexport fn f() -> Int with Js {\n\x20 s.add(num())\n\x20 s.size\n}\n",
    // 6. Promise then-callback, awaited.
    "import { num } from 'libpkg'\nexport fn f() -> Number with Async + Js = Promise.resolve(num()).then(v => v + 1).await\n",
    // 7. Promise.all over an extern promise.
    "import { prom } from 'libpkg'\nexport fn f() -> Int with Async + Js = Promise.all([prom(), prom()]).await.length\n",
    // 8. setTimeout callback body.
    "import { num } from 'libpkg'\nexport fn f() -> Int with Js {\n\x20 setTimeout(() => num(), 10)\n\x20 0\n}\n",
    // 9. Event callback with a contextual parameter.
    "import { onEvent, num } from 'libpkg'\nexport fn f() -> Int with Js {\n\x20 onEvent(v => { num() + v })\n\x20 0\n}\n",
    // 10. node:fs-shaped read returning a string.
    "import { readFile } from 'libpkg'\nexport fn f() -> Int with Js = readFile('/tmp/x').length\n",
    // 11. JSON.parse (`any`) taken as `Unknown`.
    "export fn f() -> Int with Js {\n  let u: Unknown = JSON.parse(`${}`)\n  0\n}\n",
    // 12. Object.values over a literal record.
    "export fn f() -> Int with Js = Object.values({ a: 1, b: 2 }).length\n",
    // 13. Generic identity (`structuredClone`) over an extern array.
    "import { xs } from 'libpkg'\nexport fn f() -> Int with Js = structuredClone(xs).length\n",
    // 14. A togi `Array<String>` into a declared `string[]` parameter.
    "import { takeStrs } from 'libpkg'\nexport fn f(v: Array<String>) -> Int with Js {\n\x20 takeStrs(v)\n\x20 v.length\n}\n",
    // 15. An object literal into a declared `{ n: number }` parameter.
    "import { takeObj, num } from 'libpkg'\nexport fn f() -> Int with Js {\n\x20 takeObj({ n: num() })\n\x20 0\n}\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "ordinary interop must pass: {source} got {diagnostics:?}"
    );
  }
}

#[test]
fn promise_then_callback_param_is_contextually_typed() {
  // `x` is inferred `number` from `Promise<number>.then`, so
  // `x.toUpperCase()` is a TS2339 extern-type-error, mapped once.
  let diagnostics = check("Promise.resolve(1).then(x => x.toUpperCase())\n");
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic.message().contains("TS2339"),
    "expected TS2339, got {}",
    diagnostic.message()
  );
  assert!(
    diagnostic.message().contains("toUpperCase"),
    "expected the member name in the message, got {}",
    diagnostic.message()
  );

  // The same body over `Promise<string>` checks cleanly.
  let diagnostics = check("Promise.resolve('hi').then(x => x.toUpperCase())\n");
  assert!(
    diagnostics.is_empty(),
    "string callback must pass, got {diagnostics:?}"
  );
}

#[test]
fn annotated_callback_params_do_not_need_contextual_type() {
  // `createServer`'s signature here gives the listener no
  // contextual type (`unknown`), so dropping the written
  // annotations read as TS7006; the annotations must reach the
  // shadow program (`http.IncomingMessage` / `http.ServerResponse`).
  let dts = "export interface IncomingMessage { url?: string }\n\
           export interface ServerResponse { end(data?: string): void }\n\
           export declare function createServer(listener: unknown): void;\n";
  let diagnostics = check_with_libpkg_dts(
    "import * as http from 'libpkg'\n\
     export fn f() -> Unknown with Js {\n\
     \x20 http.createServer((req: http.IncomingMessage, res: http.ServerResponse) => {\n\
     \x20\x20 res.end('ok')\n\
     \x20 })\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "annotated createServer handler must pass, got {diagnostics:?}"
  );

  // A wrong-typed use through the annotation still reports.
  let source = "import * as http from 'libpkg'\n\
                export fn f() -> Unknown with Js {\n\
                \x20 http.createServer((req: http.IncomingMessage, res: http.ServerResponse) => {\n\
                \x20\x20 res.end(123456)\n\
                \x20 })\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostics[0].message().contains("TS2345"),
    "expected TS2345, got {}",
    diagnostics[0].message()
  );
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(source, "123456"),
    "diagnostic must point at the wrong-typed argument: {diagnostics:?}"
  );
}

#[test]
fn new_promise_awaited_into_typed_return() {
  // Unannotated executor: the declared `String` return supplies
  // `Promise<string>` in the shadow program, so the awaited value
  // is not `unknown` at the boundary.
  let diagnostics = check(
    "export fn readBody() -> String with Async + Js {\n\
     \x20 return new Promise((resolve, reject) => {\n\
     \x20\x20 resolve('hello')\n\
     \x20 }).await\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "unannotated Promise executor must pass, got {diagnostics:?}"
  );

  // Annotated executor: the written `resolve: fn(String) -> ()`
  // annotation reaches the shadow program and names the generic.
  let diagnostics = check(
    "export fn readBody() -> String with Async + Js {\n\
     \x20 return new Promise((resolve: fn(String) -> (), reject: fn(Unknown) -> ()) => {\n\
     \x20\x20 resolve('hello')\n\
     \x20 }).await\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "annotated Promise executor must pass, got {diagnostics:?}"
  );

  // A wrong-typed resolve still reports, in both forms.
  for source in [
    "export fn readBody() -> String with Async + Js {\n\
     \x20 return new Promise((resolve, reject) => {\n\
     \x20\x20 resolve(42)\n\
     \x20 }).await\n\
     }\n",
    "export fn readBody() -> String with Async + Js {\n\
     \x20 return new Promise((resolve: fn(String) -> (), reject: fn(Unknown) -> ()) => {\n\
     \x20\x20 resolve(42)\n\
     \x20 }).await\n\
     }\n",
  ] {
    let diagnostics = check(source);
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE);
    assert!(
      diagnostics[0].message().contains("TS2345"),
      "expected TS2345, got {}",
      diagnostics[0].message()
    );
    assert_eq!(
      u32::from(diagnostics[0].range().expect("range").start()),
      offset_of(source, "42"),
      "diagnostic must point at the wrong-typed resolve argument: {diagnostics:?}"
    );
  }
}

/// Runs the shadow check over a `.tgx` file in a temp project root
/// carrying a minimal mocked JSX type environment: a `@types/react`
/// with a global `JSX.IntrinsicElements` (`mesh`/`meshStandardMaterial`
/// a la R3F), `jsx: "preserve"` in tsconfig, and a sibling
/// `external.d.ts` exporting `ExternalButton`.
fn check_tgx(source: &str) -> Vec<togi_db::Diagnostic> {
  check_tgx_in(source, true)
}

fn check_tgx_plain(source: &str) -> Vec<togi_db::Diagnostic> {
  check_tgx_in(source, false)
}

fn check_tgx_extends(source: &str) -> Vec<togi_db::Diagnostic> {
  check_tgx_mode(source, true, true)
}

fn check_tgx_in(source: &str, mock_jsx: bool) -> Vec<togi_db::Diagnostic> {
  check_tgx_mode(source, mock_jsx, false)
}

fn check_tgx_mode(source: &str, mock_jsx: bool, via_extends: bool) -> Vec<togi_db::Diagnostic> {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "togi-dts-extern-jsx-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  std::fs::create_dir_all(&root).expect("create temp project root");
  if mock_jsx {
    let types_dir = root.join("node_modules/@types/react");
    std::fs::create_dir_all(&types_dir).expect("create @types/react");
    std::fs::write(
      types_dir.join("index.d.ts"),
      "declare global {\n\
         namespace JSX {\n\
           interface Element {}\n\
           interface ElementClass {}\n\
           type ElementType = string | ((props: any) => Element);\n\
           interface IntrinsicElements {\n\
             mesh: { position?: [number, number, number]; children?: any };\n\
             meshStandardMaterial: { color?: string; children?: any };\n\
             div: { className?: string; children?: any };\n\
             span: { children?: any };\n\
           }\n\
           type LibraryManagedAttributes<C, P> = P;\n\
         }\n\
       }\n\
       export {};\n",
    )
    .expect("write jsx types");
    if via_extends {
      std::fs::write(
        root.join("tsconfig.base.json"),
        "{\"compilerOptions\":{\"jsx\":\"preserve\",\"jsxImportSource\":\"react\",\
         \"types\":[\"react\"]}}\n",
      )
      .expect("write tsconfig.base.json");
      std::fs::write(
        root.join("tsconfig.json"),
        "{\"extends\":\"./tsconfig.base.json\"}\n",
      )
      .expect("write tsconfig.json");
    } else {
      std::fs::write(
        root.join("tsconfig.json"),
        "{\"compilerOptions\":{\"jsx\":\"preserve\",\"types\":[\"react\"]}}\n",
      )
      .expect("write tsconfig");
    }
    std::fs::write(
      root.join("external.d.ts"),
      "export declare function ExternalButton(props: { label: string }): JSX.Element;\n\
       export declare function For<T>(props: { each: T[]; children: (item: T) => JSX.Element }): JSX.Element;\n",
    )
    .expect("write external.d.ts");
  }
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tgx".to_owned(), source.to_owned(), FileKind::Tgx);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = check_module_externs(&db, package, file, &root);
  let _ = std::fs::remove_dir_all(&root);
  diagnostics
}

fn offset_of(source: &str, needle: &str) -> u32 {
  u32::try_from(source.find(needle).expect("needle in source")).expect("offset fits")
}

#[test]
fn jsx_valid_intrinsic_and_extern_component_pass() {
  let diagnostics = check_tgx("export fn View() -> Jsx = <mesh position={[1, 2, 3]} />\n");
  assert!(
    diagnostics.is_empty(),
    "valid mesh must pass, got {diagnostics:?}"
  );
  let diagnostics = check_tgx(
    "import { ExternalButton } from './external.js'\n\
     export fn View() -> Jsx = <ExternalButton label=\"ok\" />\n",
  );
  assert!(
    diagnostics.is_empty(),
    "valid ExternalButton must pass, got {diagnostics:?}"
  );
}

#[test]
fn jsx_intrinsic_wrong_prop_type_maps_to_value() {
  let source = "export fn View() -> Jsx = <mesh position=\"wrong-type\" />\n";
  let diagnostics = check_tgx(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic.message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "\"wrong-type\""),
    "diagnostic must point at the attribute value: {diagnostic:?}"
  );
}

#[test]
fn jsx_intrinsic_wrong_type_and_unknown_prop_both_report() {
  let source =
    "export fn View() -> Jsx = <meshStandardMaterial color={123456} nonExistentProp=\"oops\" />\n";
  let diagnostics = check_tgx(source);
  assert_eq!(
    diagnostics.len(),
    2,
    "expected exactly 1 diagnostic for color and 1 for unknown prop (deduped by span+code), got {diagnostics:?}"
  );
  let color = diagnostics
    .iter()
    .find(|diagnostic| {
      u32::from(diagnostic.range().expect("range").start()) == offset_of(source, "123456")
    })
    .unwrap_or_else(|| panic!("color diagnostic must map to 123456: {diagnostics:?}"));
  assert!(
    color.message().contains("TS2322"),
    "expected TS2322 for color, got {}",
    color.message()
  );
  let unknown = diagnostics
    .iter()
    .find(|diagnostic| diagnostic.message().contains("nonExistentProp"))
    .unwrap_or_else(|| panic!("unknown-prop diagnostic missing: {diagnostics:?}"));
  assert_eq!(
    u32::from(unknown.range().expect("range").start()),
    offset_of(source, "\"oops\""),
    "unknown-prop diagnostic must map to the attribute value: {unknown:?}"
  );
}

#[test]
fn jsx_extern_component_wrong_prop_type_maps_to_value() {
  let source = "import { ExternalButton } from './external.js'\n\
                export fn View() -> Jsx = <ExternalButton label={42} />\n";
  let diagnostics = check_tgx(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert!(
    diagnostic.message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "42"),
    "diagnostic must point at the attribute value: {diagnostic:?}"
  );
}

#[test]
fn jsx_via_tsconfig_extends_wrong_prop_type_reports() {
  // Finding #4: a child tsconfig that only extends a base carrying
  // `jsx`/`types` must still enable JSX prop checking.
  let source = "export fn View() -> Jsx = <mesh position=\"wrong-type\" />\n";
  let diagnostics = check_tgx_extends(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic.message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "\"wrong-type\""),
    "diagnostic must point at the attribute value: {diagnostic:?}"
  );
}

#[test]
fn jsx_without_jsx_types_installed_is_silent() {
  // No tsconfig, no node_modules: plain tests must not gain spurious
  // errors from a missing JSX namespace/runtime.
  let diagnostics = check_tgx_plain("export fn View() -> Jsx = <mesh position=\"wrong-type\" />\n");
  assert!(
    diagnostics.is_empty(),
    "no JSX types installed must stay silent, got {diagnostics:?}"
  );
}

#[test]
fn jsx_render_prop_children_contextually_typed() {
  // Solid `<For>` / React render-props: children must satisfy the
  // required `children` prop and contextually type callback params.
  let source = "import { For } from './external.js'\n\
                export fn List(items: String[]) -> Jsx = <For each={items}>{item => <span>{item}</span>}</For>\n";
  let diagnostics = check_tgx(source);
  assert!(
    diagnostics.is_empty(),
    "render-prop <For> with contextual param must pass cleanly, got {diagnostics:?}"
  );
}

/// Runs the shadow check with a sibling `external.d.ts` declaring a
/// Zod-`safeParse`-style discriminated union and a nullable ref
/// cell, so guard narrowing (`if !parsed.success`, `if cur`) is
/// exercised end to end.
fn check_external(source: &str) -> Vec<togi_db::Diagnostic> {
  check_external_titled(source, "string")
}

/// Like [`check_external`], but `data.title` is a `number`, so a
/// `String`-typed return/binding over it mismatches.
fn check_external_numeric_title(source: &str) -> Vec<togi_db::Diagnostic> {
  check_external_titled(source, "number")
}

fn check_external_titled(source: &str, title_ty: &str) -> Vec<togi_db::Diagnostic> {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "togi-dts-extern-guard-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  std::fs::create_dir_all(&root).expect("create temp project root");
  std::fs::write(
    root.join("external.d.ts"),
    format!(
      "export declare const schema: {{ safeParse(raw: unknown): {{ success: true; data: {{ title: {title_ty} }} }} | {{ success: false; error: string }} }};\n\
       export declare const ref: {{ current: {{ rotation: {{ y: number }} }} | null }};\n"
    ),
  )
  .expect("write external types");
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = check_module_externs(&db, package, file, &root);
  let _ = std::fs::remove_dir_all(&root);
  diagnostics
}

#[test]
fn discriminated_union_else_branch_is_narrowed() {
  // `parsed.data` exists only on the `success: true` arm: the else
  // branch of `if !parsed.success` must narrow (no TS18048).
  let diagnostics = check_external(
    "import { schema } from './external.js'\n\
     export fn title() -> String {\n\
     \x20 let parsed = schema.safeParse('raw')\n\
     \x20 if !parsed.success { 'err' } else { parsed.data.title }\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "narrowed discriminated union must pass, got {diagnostics:?}"
  );

  // A missing property on the narrowed data still reports TS2339,
  // mapped to the whole member access.
  let source = "import { schema } from './external.js'\n\
                export fn title() -> String {\n\
                \x20 let parsed = schema.safeParse('raw')\n\
                \x20 if !parsed.success { 'err' } else { parsed.data.missingProp }\n\
                }\n";
  let diagnostics = check_external(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic.message().contains("TS2339"),
    "expected TS2339, got {}",
    diagnostic.message()
  );
  assert!(
    diagnostic.message().contains("missingProp"),
    "expected the member name in the message, got {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "parsed.data.missingProp"),
    "diagnostic must point at the member access: {diagnostic:?}"
  );
}

#[test]
fn discriminated_union_early_return_guard_narrows() {
  // `if !parsed.success { return … }` followed by a use of
  // `parsed.data` in the same block must narrow after the guard.
  let diagnostics = check_external(
    "import { schema } from './external.js'\n\
     export fn title() -> String {\n\
     \x20 let parsed = schema.safeParse('raw')\n\
     \x20 if !parsed.success { return 'err' }\n\
     \x20 parsed.data.title\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "early-return guard must narrow, got {diagnostics:?}"
  );
}

#[test]
fn guarded_sequence_wrong_typed_tail_reports_ts2322() {
  // Finding #7: `data.title` is a `number` here, so the narrowed
  // tail of a `String` function must be boundary-checked inside
  // the guard sequence instead of silently passing.
  let source = "import { schema } from './external.js'\n\
                export fn title() -> String {\n\
                \x20 let parsed = schema.safeParse('raw')\n\
                \x20 if !parsed.success { return 'err' }\n\
                \x20 parsed.data.title\n\
                }\n";
  let diagnostics = check_external_numeric_title(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic.message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "parsed.data.title"),
    "diagnostic must point at the tail: {diagnostic:?}"
  );

  // The same mismatch as an `if`/`else` tail reports once.
  let source = "import { schema } from './external.js'\n\
                export fn title() -> String {\n\
                \x20 let parsed = schema.safeParse('raw')\n\
                \x20 if !parsed.success { 'err' } else { parsed.data.title }\n\
                }\n";
  let diagnostics = check_external_numeric_title(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostics[0].message()
  );
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(source, "parsed.data.title"),
    "diagnostic must point at the branch tail: {diagnostics:?}"
  );

  // An explicit `return` of the wrong-typed value inside the
  // compound `if` is boundary-checked too.
  let source = "import { schema } from './external.js'\n\
                export fn title() -> String {\n\
                \x20 let parsed = schema.safeParse('raw')\n\
                \x20 if parsed.success { return parsed.data.title }\n\
                \x20 'err'\n\
                }\n";
  let diagnostics = check_external_numeric_title(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostics[0].message()
  );
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(source, "parsed.data.title"),
    "diagnostic must point at the returned value: {diagnostics:?}"
  );

  // A `let label: String = …` binding inside the guarded sequence
  // is boundary-checked against its annotation.
  let source = "import { schema } from './external.js'\n\
                export fn title() -> String {\n\
                \x20 let parsed = schema.safeParse('raw')\n\
                \x20 if !parsed.success { return 'err' }\n\
                \x20 let label: String = parsed.data.title\n\
                \x20 label\n\
                }\n";
  let diagnostics = check_external_numeric_title(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostics[0].message()
  );
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(source, "parsed.data.title"),
    "diagnostic must point at the initializer: {diagnostics:?}"
  );
}

#[test]
fn sibling_branches_same_let_name_pass() {
  // Finding #8: both branches declare `x`; each block scope must
  // emit its own `let x` (no dropped declaration / TS2304).
  let diagnostics = check_external(
    "import { schema } from './external.js'\n\
     fn pick() {\n\
     \x20 let parsed = schema.safeParse('raw')\n\
     \x20 if parsed.success {\n\
     \x20\x20 let x = parsed.data.title\n\
     \x20\x20 x\n\
     \x20 } else {\n\
     \x20\x20 let x = parsed.error.length\n\
     \x20\x20 x\n\
     \x20 }\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "sibling `let x` branches must pass, got {diagnostics:?}"
  );
}

#[test]
fn guarded_sequence_mut_assignment_passes() {
  // Finding #8: a `let mut` assigned after the guard is emitted
  // with `let`, not `const` (no false TS2588).
  let diagnostics = check_external(
    "import { schema } from './external.js'\n\
     export fn total() -> Int {\n\
     \x20 let parsed = schema.safeParse('raw')\n\
     \x20 if !parsed.success { return 0 }\n\
     \x20 let mut total = 0\n\
     \x20 total = parsed.data.title.length\n\
     \x20 total\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "guarded `let mut` assignment must pass, got {diagnostics:?}"
  );
}

#[test]
fn nullable_value_inside_if_is_narrowed() {
  // `cur` is `… | null`: inside `if cur { … }` the rotation write
  // must not report TS18048.
  let diagnostics = check_external(
    "import { ref } from './external.js'\n\
     export fn tick() -> Int {\n\
     \x20 let cur = ref.current\n\
     \x20 if cur { cur.rotation.y = cur.rotation.y + 1 }\n\
     \x20 0\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "narrowed nullable must pass, got {diagnostics:?}"
  );

  // A wrong-typed write inside the guard still reports TS2322,
  // mapped to the assigned value.
  let source = "import { ref } from './external.js'\n\
                export fn tick() -> Int {\n\
                \x20 let cur = ref.current\n\
                \x20 if cur { cur.rotation.y = \"bad\" }\n\
                \x20 0\n\
                }\n";
  let diagnostics = check_external(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic.message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "\"bad\""),
    "diagnostic must point at the assigned value: {diagnostic:?}"
  );
}

/// Runs the shadow check with a sibling `external.d.ts` declaring
/// Hono-like route registration and a Node `EventEmitter`-like
/// `on`, so `core::Ref<T>` uses inside those callbacks are checked
/// against the real extern signatures.
fn check_ref_extern(source: &str) -> Vec<togi_db::Diagnostic> {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "togi-dts-extern-ref-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  std::fs::create_dir_all(&root).expect("create temp project root");
  std::fs::write(
    root.join("external.d.ts"),
    "export declare const app: {\n\
       get(path: string, handler: (c: { json(value: unknown): void }) => void): void;\n\
       post(path: string, handler: (c: { json(value: unknown): void }) => void): void;\n\
     };\n\
     export declare const ee: {\n\
       on(event: string, handler: (s: string) => void): void;\n\
     };\n",
  )
  .expect("write external types");
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = check_module_externs(&db, package, file, &root);
  let _ = std::fs::remove_dir_all(&root);
  diagnostics
}

#[test]
fn ref_inside_hono_route_callback_passes() {
  // Module-level cells used inside Hono-like route callbacks:
  // `tasks.get()` must not be TS18046 (`unknown`) and
  // `set`/`update` must type-check (P0-2).
  let diagnostics = check_ref_extern(
    "import { app } from './external.js'\n\
     let tasks = Ref::new(['a'])\n\
     let nextId = Ref::new(0)\n\
     export fn routes() {\n\
     \x20 app.get('/tasks', (c) => { c.json({ items: tasks.get() }) })\n\
     \x20 app.post('/tasks', (c) => {\n\
     \x20\x20 nextId.set(nextId.get() + 1)\n\
     \x20\x20 tasks.update(xs => xs)\n\
     \x20 })\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "Ref<T> in Hono-like callbacks must pass, got {diagnostics:?}"
  );

  // The same cells declared locally in the enclosing function.
  let diagnostics = check_ref_extern(
    "import { app } from './external.js'\n\
     export fn routes() {\n\
     \x20 let tasks = Ref::new(['a'])\n\
     \x20 let nextId = Ref::new(0)\n\
     \x20 app.get('/tasks', (c) => { c.json({ items: tasks.get() }) })\n\
     \x20 app.post('/tasks', (c) => {\n\
     \x20\x20 nextId.set(nextId.get() + 1)\n\
     \x20\x20 tasks.update(xs => xs)\n\
     \x20 })\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "local Ref<T> in Hono-like callbacks must pass, got {diagnostics:?}"
  );

  // A cell declared inside the callback's own shadow block, and a
  // chained `Ref::new(...).get()`, also type cleanly.
  let diagnostics = check_ref_extern(
    "import { app } from './external.js'\n\
     export fn routes() {\n\
     \x20 app.get('/tasks', (c) => {\n\
     \x20\x20 let tasks = Ref::new(['a'])\n\
     \x20\x20 c.json({ items: tasks.get() })\n\
     \x20 })\n\
     \x20 app.get('/chained', (c) => { c.json({ items: Ref::new(['a']).get() }) })\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "Ref<T> declared in the callback must pass, got {diagnostics:?}"
  );
}

#[test]
fn ref_inside_event_emitter_callback_passes() {
  // `seen.update(...)` inside an EventEmitter-like `on` callback
  // must not degrade `seen` to `unknown` (P0-2).
  let diagnostics = check_ref_extern(
    "import { ee } from './external.js'\n\
     let seen = Ref::new(['x'])\n\
     export fn listen() {\n\
     \x20 ee.on('msg', (s) => { seen.update(xs => xs) })\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "Ref<T> in EventEmitter-like callback must pass, got {diagnostics:?}"
  );
}

#[test]
fn ref_wrong_type_inside_extern_callback_reports() {
  // `nextId` is a `Ref<Int>`: setting a string inside the callback
  // must report TS2345/TS2322 against the shadow `set(value: number)`.
  let source = "import { app } from './external.js'\n\
                let nextId = Ref::new(0)\n\
                export fn routes() {\n\
                \x20 app.post('/tasks', (c) => { nextId.set('wrong') })\n\
                }\n";
  let diagnostics = check_ref_extern(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic.message().contains("TS2345") || diagnostic.message().contains("TS2322"),
    "expected TS2345/TS2322, got {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "'wrong'"),
    "diagnostic must point at the wrong-typed argument: {diagnostic:?}"
  );

  // The chained form `Ref::new(0).set('wrong')` reports the same.
  let source = "import { ee } from './external.js'\n\
                export fn listen() {\n\
                \x20 ee.on('msg', (s) => { Ref::new(0).set('wrong') })\n\
                }\n";
  let diagnostics = check_ref_extern(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic.message().contains("TS2345") || diagnostic.message().contains("TS2322"),
    "expected TS2345/TS2322, got {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "'wrong'"),
    "diagnostic must point at the wrong-typed argument: {diagnostic:?}"
  );
}

#[test]
fn ref_new_shadow_value_and_argument_forms_pass() {
  // The non-`await` cases run inside a Hono-like extern callback
  // (via `check_ref_extern`) so the shadow check actually emits
  // them; a bare top-level `Ref` expression touches no extern and
  // would pass vacuously.
  //
  // #5: the shadow `Ref<T>` type carries the public `value` field.
  let diagnostics = check_ref_extern(
    "import { app } from './external.js'\n\
     export fn routes() {\n\
     \x20 app.get('/value', (c) => {\n\
     \x20\x20 let r = Ref::new(3)\n\
     \x20\x20 c.json({ v: r.value })\n\
     \x20 })\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`r.value` on a shadow Ref must pass, got {diagnostics:?}"
  );

  // #6: an object-literal argument is in expression position (not
  // the body block of a bare `get` arrow).
  let diagnostics = check_ref_extern(
    "import { app } from './external.js'\n\
     export fn routes() {\n\
     \x20 app.get('/obj', (c) => { c.json({ v: Ref::new({ n: 1 }).get().n }) })\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "object-literal Ref argument must pass, got {diagnostics:?}"
  );

  // #6: an `await` argument is evaluated in the enclosing async
  // scope, not inside a nested non-async arrow (no TS1308).
  let diagnostics = check(
    "export fn get() {\n\
     \x20 Ref::new(Promise.resolve(5).await).get()\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "awaited Ref argument must pass, got {diagnostics:?}"
  );

  // #6: an empty-array argument does not infer `never[]` (`push`
  // would fail with TS2345).
  let diagnostics = check_ref_extern(
    "import { app } from './external.js'\n\
     export fn routes() {\n\
     \x20 app.get('/empty', (c) => { c.json({ v: Ref::new([]).get().push(1) }) })\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "empty-array Ref argument must pass, got {diagnostics:?}"
  );
}

#[test]
fn ref_new_chained_wrong_set_reports() {
  // The typed helper keeps the concrete `Ref<Int>` check: a chained
  // `set('wrong')` inside an extern callback still reports TS2345
  // once (mirrors `ref_wrong_type_inside_extern_callback_reports`).
  let source = "import { app } from './external.js'\n\
                export fn routes() {\n\
                \x20 app.post('/tasks', (c) => { Ref::new(0).set('wrong') })\n\
                }\n";
  let diagnostics = check_ref_extern(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic.message().contains("TS2345"),
    "expected TS2345, got {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "'wrong'"),
    "diagnostic must point at the wrong-typed argument: {diagnostic:?}"
  );
}

#[test]
fn set_timeout_callback_body_is_checked() {
  let diagnostics = check("setTimeout(() => console.log(1), 100)\n");
  assert!(
    diagnostics.is_empty(),
    "setTimeout callback must pass, got {diagnostics:?}"
  );
}

/// Runs the shadow check over a module importing a mocked `libpkg`
/// (`scene.children: number[]`, `fresh(): number[]`), optionally
/// with the `"togi": { "returnArrays": "JsArray" }` package override.
fn check_with_libpkg(source: &str, return_arrays_js: bool) -> Vec<togi_db::Diagnostic> {
  check_with_libpkg_dts(
    source,
    return_arrays_js,
    "export interface Scene { children: number[] }\n\
     export declare const scene: Scene;\n\
     export declare function fresh(): number[];\n\
     export declare function freshStr(): string;\n",
    &[],
  )
}

/// Like [`check_with_libpkg`], but with a custom `index.d.ts` for
/// `libpkg` plus extra package files (`(relative path, text)`).
#[test]
fn tagged_template_checks_against_extern_tag_signature() {
  // An extern tag emits verbatim into shadow TS, so tsrs checks the
  // `TemplateStringsArray` and argument types against its signature.
  let dts =
    "export declare function sql(strings: TemplateStringsArray, ...values: number[]): string;\n";
  let good = "import { sql } from 'libpkg'\n\
              export fn q(id: Int) -> String with Js = sql`SELECT ${id}`\n";
  let diagnostics = check_with_libpkg_dts(good, false, dts, &[]);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");

  let bad = "import { sql } from 'libpkg'\n\
             export fn q(name: String) -> String with Js = sql`SELECT ${name}`\n";
  let diagnostics = check_with_libpkg_dts(bad, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE);
}

#[test]
fn statement_position_tagged_template_checks_against_extern_tag() {
  // An extern-tagged template in statement position is an extern
  // interaction root, exactly like an extern call: shadow TS
  // checks its argument types against the tag's signature even
  // though the result is discarded.
  let dts =
    "export declare function sql(strings: TemplateStringsArray, ...values: number[]): string;\n";
  let good = "import { sql } from 'libpkg'\n\
              export fn q(id: Int) -> String with Js {\n\
              \x20 sql`SELECT ${id}`\n\
              \x20 'done'\n\
              }\n";
  let diagnostics = check_with_libpkg_dts(good, false, dts, &[]);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");

  let bad = "import { sql } from 'libpkg'\n\
             export fn q(name: String) -> String with Js {\n\
             \x20 sql`SELECT ${name}`\n\
             \x20 'done'\n\
             }\n";
  let diagnostics = check_with_libpkg_dts(bad, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE);
}

fn check_with_libpkg_dts(
  source: &str,
  return_arrays_js: bool,
  dts: &str,
  extra_files: &[(&str, &str)],
) -> Vec<togi_db::Diagnostic> {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "togi-dts-extern-projection-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  let pkg_dir = root.join("node_modules/libpkg");
  std::fs::create_dir_all(&pkg_dir).expect("create libpkg dir");
  let togi_field = if return_arrays_js {
    ",\"togi\":{\"returnArrays\":\"JsArray\"}"
  } else {
    ""
  };
  std::fs::write(
    pkg_dir.join("package.json"),
    format!(
      "{{\"name\":\"libpkg\",\"type\":\"module\",\
       \"exports\":{{\".\":{{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}}{togi_field}}}"
    ),
  )
  .expect("write libpkg package.json");
  std::fs::write(
    pkg_dir.join("index.js"),
    "export const scene = { children: [] }\nexport function fresh() { return [] }\nexport function freshStr() { return '' }\n",
  )
  .expect("write libpkg index.js");
  std::fs::write(pkg_dir.join("index.d.ts"), dts).expect("write libpkg index.d.ts");
  for (rel, text) in extra_files {
    let path = pkg_dir.join(rel);
    if let Some(parent) = path.parent() {
      std::fs::create_dir_all(parent).expect("create libpkg extra dir");
    }
    std::fs::write(&path, text).expect("write libpkg extra file");
  }
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = check_module_externs(&db, package, file, &root);
  let _ = std::fs::remove_dir_all(&root);
  diagnostics
}

#[test]
fn extern_property_read_push_on_immutable_passes() {
  // ADR-0024: `scene.children` is a property read, projected to a
  // live `JsArray`, so pushing through the immutable import passes.
  let diagnostics = check_with_libpkg(
    "import { scene } from 'libpkg'\n\
     export fn good() -> Int with Js {\n\
       scene.children.push(1)\n\
       scene.children.length\n\
     }\n",
    false,
  );
  assert!(
    diagnostics.is_empty(),
    "property-read JsArray push must pass, got {diagnostics:?}"
  );
}

#[test]
fn extern_return_push_on_immutable_let_is_rejected() {
  // ADR-0024: `fresh()` returns project to a fresh `Array`, so a
  // push through an immutable `let` is assign-to-immutable.
  let source = "import { fresh } from 'libpkg'\n\
                export fn bad() -> Int with Js {\n\
                \x20 let xs = fresh()\n\
                \x20 xs.push(1)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let diagnostic = &diagnostics[0];
  assert_eq!(diagnostic.code(), "togi/assign-to-immutable");
  assert!(
    diagnostic.message().contains("not declared `mut`") && diagnostic.message().contains("let mut"),
    "message must name the fix: {}",
    diagnostic.message()
  );
  assert_eq!(
    u32::from(diagnostic.range().expect("range").start()),
    offset_of(source, "xs.push"),
    "diagnostic must point at the receiver binding: {diagnostic:?}"
  );

  assert_eq!(
    diagnostic
      .fixes()
      .first()
      .map(|fix| fix.edits[0].replacement.as_str()),
    Some("mut ")
  );

  // An index write into the same array follows the same rule.
  let index_write = source.replace("xs.push(1)", "xs[0] = 1");
  let diagnostics = check_with_libpkg(&index_write, false);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");
  let diagnostics = check_with_libpkg(&index_write.replace("let xs", "let mut xs"), false);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");

  // `let mut` binds the fresh array mutably: passes.
  let diagnostics = check_with_libpkg(&source.replace("let xs", "let mut xs"), false);
  assert!(
    diagnostics.is_empty(),
    "let mut fresh-array push must pass, got {diagnostics:?}"
  );
}

#[test]
fn extern_tuple_pattern_fresh_push_on_immutable_is_rejected() {
  // A tuple-pattern binding traces to its initializer element: the
  // fresh return in element 0 gates `xs.push` like a plain `let`.
  let source = "import { fresh } from 'libpkg'\n\
                export fn bad() -> Int with Js {\n\
                \x20 let (xs, n) = (fresh(), 1)\n\
                \x20 xs.push(3)\n\
                \x20 n + xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(source, "xs.push"),
    "diagnostic must point at the receiver binding: {diagnostics:?}"
  );

  // `mut` on the tuple element binds it mutably: passes.
  let diagnostics = check_with_libpkg(&source.replace("(xs, n)", "(mut xs, n)"), false);
  assert!(
    diagnostics.is_empty(),
    "let mut tuple-element fresh push must pass, got {diagnostics:?}"
  );
}

#[test]
fn extern_conditional_init_fresh_push_on_immutable_is_rejected() {
  // A conditional initializer combines its branch origins: every
  // branch a fresh return projects to a plain `Array`, so the push
  // through the immutable binding is rejected.
  let source = "import { fresh } from 'libpkg'\n\
                export fn bad() -> Int with Js {\n\
                \x20 let xs = if true { fresh() } else { fresh() }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");

  // Any fresh branch makes the combination fresh (a live result is
  // only possible when every branch is live): the push is gated.
  let source = "import { fresh, scene } from 'libpkg'\n\
                export fn bad() -> Int with Js {\n\
                \x20 let xs = if true { fresh() } else { scene.children }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");

  // Same verdict with the branches swapped.
  let source = "import { fresh, scene } from 'libpkg'\n\
                export fn bad() -> Int with Js {\n\
                \x20 let xs = if true { scene.children } else { fresh() }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");

  // Every branch live: the combination is live and the push passes.
  let source = "import { scene } from 'libpkg'\n\
                export fn good() -> Int with Js {\n\
                \x20 let xs = if true { scene.children } else { scene.children }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert!(
    diagnostics.is_empty(),
    "all-live conditional push must pass, got {diagnostics:?}"
  );
}

#[test]
fn extern_conditional_fresh_probe_is_order_independent() {
  // The deciding (fresh) branch is probed, not merely whichever
  // branch comes first: a fresh string return in one branch must not
  // hide the fresh array return in the other, in either order.
  for init in [
    "if true { freshStr() } else { fresh() }",
    "if true { fresh() } else { freshStr() }",
  ] {
    let source = format!(
      "import {{ fresh, freshStr }} from 'libpkg'\n\
       export fn bad() -> Int with Js {{\n\
       \x20 let xs = {init}\n\
       \x20 xs.push(3)\n\
       \x20 xs.length\n\
       }}\n"
    );
    let diagnostics = check_with_libpkg(&source, false);
    assert_eq!(diagnostics.len(), 1, "init `{init}`: {diagnostics:?}");
    assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");
  }
}

#[test]
fn extern_conditional_alias_return_gated_both_orders() {
  // MED-1: `fresh(): Nums` with `type Nums = number[]` must resolve
  // as a collection return for probe selection, in either order.
  let dts = "export type Nums = number[];\n\
             export interface Scene { children: number[] }\n\
             export declare const scene: Scene;\n\
             export declare function fresh(): Nums;\n\
             export declare function freshStr(): string;\n";
  for init in [
    "if true { freshStr() } else { fresh() }",
    "if true { fresh() } else { freshStr() }",
  ] {
    let source = format!(
      "import {{ fresh, freshStr }} from 'libpkg'\n\
       export fn bad() -> Int with Js {{\n\
       \x20 let xs = {init}\n\
       \x20 xs.push(3)\n\
       \x20 xs.length\n\
       }}\n"
    );
    let diagnostics = check_with_libpkg_dts(&source, false, dts, &[]);
    assert_eq!(diagnostics.len(), 1, "init `{init}`: {diagnostics:?}");
    assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");
    assert_eq!(
      u32::from(diagnostics[0].range().expect("range").start()),
      offset_of(&source, "xs.push"),
      "init `{init}` diagnostic must point at the receiver: {diagnostics:?}"
    );
  }

  // An imported alias resolves the same way.
  let dts = "import type { Nums } from './types.js'\n\
             export declare function fresh(): Nums;\n\
             export declare function freshStr(): string;\n";
  let source = "import { fresh, freshStr } from 'libpkg'\n\
                export fn bad() -> Int with Js {\n\
                \x20 let xs = if true { freshStr() } else { fresh() }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[(
    "types.d.ts",
    "export type Nums = number[];\n",
  )]);
  assert_eq!(diagnostics.len(), 1, "imported alias: {diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");
}

#[test]
fn extern_conditional_union_return_gated_both_orders() {
  // MED-1: `fresh(): number[] | null` counts as a collection return
  // (a union containing a collection member), gated in either order
  // against a fresh string branch and against a live branch.
  let dts = "export interface Scene { children: number[] }\n\
             export declare const scene: Scene;\n\
             export declare function fresh(): number[] | null;\n\
             export declare function freshStr(): string;\n";
  for init in [
    "if true { freshStr() } else { fresh() }",
    "if true { fresh() } else { freshStr() }",
    "if true { fresh() } else { scene.children }",
    "if true { scene.children } else { fresh() }",
  ] {
    let imports = if init.contains("scene") {
      "import { fresh, scene } from 'libpkg'"
    } else {
      "import { fresh, freshStr } from 'libpkg'"
    };
    let source = format!(
      "{imports}\n\
       export fn bad() -> Int with Js {{\n\
       \x20 let xs = {init}\n\
       \x20 xs.push(3)\n\
       \x20 xs.length\n\
       }}\n"
    );
    let diagnostics = check_with_libpkg_dts(&source, false, dts, &[]);
    assert_eq!(diagnostics.len(), 1, "init `{init}`: {diagnostics:?}");
    assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");
  }
}

#[test]
fn extern_nested_match_fresh_gated_and_all_live_passes() {
  // MED-2: a match nested in a conditional branch recurses: any
  // fresh arm makes the combination fresh.
  let source = "import { fresh, scene } from 'libpkg'\n\
                export fn bad() -> Int with Js {\n\
                \x20 let xs = if true { match true { true => fresh(), false => fresh() } } else { scene.children }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert_eq!(diagnostics.len(), 1, "nested match: {diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(source, "xs.push"),
    "nested-match diagnostic must point at the receiver: {diagnostics:?}"
  );

  // A direct match initializer with one fresh arm is gated too.
  let source = "import { fresh, scene } from 'libpkg'\n\
                export fn bad() -> Int with Js {\n\
                \x20 let xs = match true {\n\
                \x20   true => fresh()\n\
                \x20   false => scene.children\n\
                \x20 }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert_eq!(diagnostics.len(), 1, "direct match: {diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");

  // Every match arm live: the combination is live and passes.
  let source = "import { scene } from 'libpkg'\n\
                export fn good() -> Int with Js {\n\
                \x20 let xs = match true {\n\
                \x20   true => scene.children\n\
                \x20   false => scene.children\n\
                \x20 }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert!(
    diagnostics.is_empty(),
    "all-live match push must pass, got {diagnostics:?}"
  );
}

#[test]
fn extern_inner_block_shadow_does_not_gate_outer_live_push() {
  // The inner `let xs = fresh()` is scoped to the `if` block: only
  // its own push is gated, never the outer live `xs.push` after it.
  let source = "import { fresh, scene } from 'libpkg'\n\
                export fn mixed() -> Int with Js {\n\
                \x20 let xs = scene.children\n\
                \x20 if true {\n\
                \x20   let xs = fresh()\n\
                \x20   xs.push(9)\n\
                \x20 }\n\
                \x20 xs.push(1)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(source, "xs.push(9)"),
    "only the inner-block push is gated: {diagnostics:?}"
  );
}

#[test]
fn extern_conditional_unclassifiable_call_plus_live_is_gated() {
  // DeepSeek MEDIUM: a branch calling a local closure (`make()`)
  // whose callee is not externish is unclassifiable on its own; the
  // conditional with a live sibling must still gate (fail-closed),
  // in either branch order. The probe traces the closure's inner
  // fresh return.
  for init in [
    "if true { make() } else { scene.children }",
    "if true { scene.children } else { make() }",
    "match true { true => make(), false => scene.children }",
    "match true { true => scene.children, false => make() }",
  ] {
    let source = format!(
      "import {{ fresh, scene }} from 'libpkg'\n\
       export fn bad() -> Int with Js {{\n\
       \x20 let make = () => fresh()\n\
       \x20 let xs = {init}\n\
       \x20 xs.push(3)\n\
       \x20 xs.length\n\
       }}\n"
    );
    let diagnostics = check_with_libpkg(&source, false);
    assert_eq!(diagnostics.len(), 1, "init `{init}`: {diagnostics:?}");
    assert_eq!(diagnostics[0].code(), "togi/assign-to-immutable");
    assert_eq!(
      u32::from(diagnostics[0].range().expect("range").start()),
      offset_of(&source, "xs.push"),
      "init `{init}` diagnostic must point at the receiver: {diagnostics:?}"
    );
  }

  // Every branch live (through the same conditional shape) passes.
  let source = "import { scene } from 'libpkg'\n\
                export fn good() -> Int with Js {\n\
                \x20 let xs = if true { scene.children } else { scene.children }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert!(
    diagnostics.is_empty(),
    "all-live conditional push must pass, got {diagnostics:?}"
  );

  // Unclassifiable-only conditional (no classified branch at all):
  // stays unclassified — documented residual, no gate invented.
  let source = "import { fresh } from 'libpkg'\n\
                export fn bad() -> Int with Js {\n\
                \x20 let make = () => fresh()\n\
                \x20 let xs = if true { make() } else { make() }\n\
                \x20 xs.push(3)\n\
                \x20 xs.length\n\
                }\n";
  let diagnostics = check_with_libpkg(source, false);
  assert!(
    diagnostics.is_empty(),
    "unclassifiable-only conditional stays unclassified, got {diagnostics:?}"
  );
}

#[test]
fn extern_arg_as_cast_is_forwarded_to_shadow_checker() {
  // G3(a): `rootEl as HTMLElement` is a direct argument of an extern
  // call (ADR-0004 allows the cast there); the shadow program must
  // see the cast, so the nullable `getElementById` result passes
  // against `createRoot(container: HTMLElement)` instead of
  // reporting the no-cast TS2345.
  let dts = "export declare function createRoot(container: HTMLElement): void;\n";
  let source = "import { createRoot } from 'libpkg'\n\
                export fn main() -> String with Js {\n\
                \x20 let rootEl = document.getElementById('root')\n\
                \x20 createRoot(rootEl as HTMLElement)\n\
                \x20 'ok'\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  assert!(
    diagnostics.is_empty(),
    "cast extern argument must pass the shadow check, got {diagnostics:?}"
  );

  // The same call without the cast still reports TS2345.
  let source = "import { createRoot } from 'libpkg'\n\
                export fn main() -> String with Js {\n\
                \x20 let rootEl = document.getElementById('root')\n\
                \x20 createRoot(rootEl)\n\
                \x20 'ok'\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2345"),
    "expected TS2345, got {}",
    diagnostics[0].message()
  );

  // A cast to the wrong type still errors in the shadow check
  // (here `as String` against an `HTMLElement` parameter).
  let source = "import { createRoot } from 'libpkg'\n\
                export fn main() -> String with Js {\n\
                \x20 let rootEl = document.getElementById('root')\n\
                \x20 createRoot(rootEl as String)\n\
                \x20 'ok'\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE);
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(source, "rootEl as String"),
    "diagnostic must point at the whole cast: {diagnostics:?}"
  );
}

#[test]
fn extern_is_some_guard_narrows_nullable() {
  // G3(c): `el.isSome()` on an extern `HTMLElement | null` value
  // spells `(el != null)` in the shadow program, narrowing the
  // nullable union (and unlike a literal `el.isSome()` member
  // call, which TS2339s). The `!= None` spelling this replaces was
  // banned at the syntax layer by G3d.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
    \x20 let el = document.getElementById('root')\n\
    \x20 if el.isSome() { el.id } else { 'no' }\n\
    }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`isSome()` guard must narrow the nullable extern, got {diagnostics:?}"
  );

  // The `&&` chain narrows its right operand the same way.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
    \x20 let el = document.getElementById('root')\n\
    \x20 if el.isSome() && el.id == 'x' { el.id } else { 'no' }\n\
    }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`isSome() &&` guard must narrow, got {diagnostics:?}"
  );

  // `isNone()` early exit narrows the fallthrough.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
    \x20 let el = document.getElementById('root')\n\
    \x20 if el.isNone() { return 'no' }\n\
    \x20 el.id\n\
    }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`isNone()` early exit must narrow, got {diagnostics:?}"
  );

  // A narrowed extern passes a non-null parameter position.
  let dts = "export declare function createRoot(container: HTMLElement): void;\n";
  let diagnostics = check_with_libpkg_dts(
    "import { createRoot } from 'libpkg'\n\
     export fn main() -> String with Js {\n\
     \x20 let el = document.getElementById('root')\n\
     \x20 if el.isSome() { createRoot(el) }\n\
     \x20 'ok'\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "`isSome()` guard must narrow for createRoot(el), got {diagnostics:?}"
  );

  // A wrong member inside the guard still reports (the narrowing
  // is real, not a permissive placeholder).
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
    \x20 let el = document.getElementById('root')\n\
    \x20 if el.isSome() { el.missingProp } else { 'no' }\n\
    }\n",
  );
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2339"),
    "expected TS2339, got {}",
    diagnostics[0].message()
  );
}

#[test]
fn extern_intrinsic_on_refined_option_receiver() {
  // G3g: an intrinsic combinator on a G3f-refined receiver spells
  // its decode conditional in the shadow program, not a literal
  // `.map(…)` call on the narrowed payload type (TS2339), and a
  // nested predicate on the refined receiver still narrows.
  let diagnostics = check(
    "let someOpt: Option<Int> = Some(7)\n\
     console.log(someOpt.map(x => x + 1).unwrapOr(0))\n\
     let picked: Option<Int> = if someOpt.isSome() { someOpt.map(x => x + 10) } else { None }\n\
     console.log(picked.unwrapOr(0))\n",
  );
  assert!(
    diagnostics.is_empty(),
    "refined-receiver intrinsic must not TS2339, got {diagnostics:?}"
  );

  let diagnostics = check(
    "export fn f(x: Option<Int>) -> Int with Js {\n\
     \x20 let y = if x.isSome() { x.unwrapOr(0) } else { 0 }\n\
     \x20 let z = if x.isSome() && x.isSome() { x.map(v => v + 1).unwrapOr(y) } else { y }\n\
     \x20 z\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "refined-receiver combinators must not TS2339, got {diagnostics:?}"
  );

  // The conditional is real, not a permissive placeholder: a
  // wrong member on the callback parameter still reports.
  let diagnostics = check(
    "export fn f(x: Option<Int>) -> Int with Js {\n\
     \x20 if x.isSome() { x.map(v => v.toUpperCase()).unwrapOr(0) } else { 0 }\n\
     }\n",
  );
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2339"),
    "expected TS2339, got {}",
    diagnostics[0].message()
  );
}

#[test]
fn extern_return_arrays_override_flips_projection() {
  // The providing package's `togi.returnArrays: "JsArray"` flips
  // returns to live `JsArray`, so the immutable push passes.
  let diagnostics = check_with_libpkg(
    "import { fresh } from 'libpkg'\n\
     export fn bad() -> Int with Js {\n\
       let xs = fresh()\n\
       xs.push(1)\n\
       xs.length\n\
     }\n",
    true,
  );
  assert!(
    diagnostics.is_empty(),
    "overridden JsArray return push must pass, got {diagnostics:?}"
  );
}

/// S7 fake package: `str(): string`, a `string[]` sink, a
/// return-only generic, and an index-signature record.
const S7_DTS: &str = "export declare function str(): string;\n\
     export declare function takeStrs(xs: string[]): void;\n\
     export declare function genNoInfer<T>(): T;\n\
     export declare const idx: { [k: string]: number };\n";

fn check_s7(source: &str) -> Vec<togi_db::Diagnostic> {
  check_with_libpkg_dts(source, false, S7_DTS, &[])
}

#[test]
fn s7_51_unchecked_positions_report() {
  // Audit #51/#55: extern values reaching concrete togi types in
  // non-let/return/bare-arg positions must produce diagnostics.
  let source = "import { str } from 'libpkg'\n\
                struct P { n: Int }\n\
                fn takeInt(n: Int) -> Int = n + 1\n\
                fn main() -> () with Js {\n\
                \x20 let p = P { n: str() }\n\
                \x20 let mut k: Int = 0\n\
                \x20 k = str()\n\
                \x20 let mut xs: Array<Int> = []\n\
                \x20 xs.push(str())\n\
                \x20 let ys: Array<Int> = [str()]\n\
                \x20 let o: Option<Int> = Some(str())\n\
                \x20 let t: (Int, Int) = (str(), 1)\n\
                \x20 let q: { a: Int } = { a: str() }\n\
                \x20 let w = str() |> takeInt\n\
                \x20 let r: Result<Int, String> = Ok(str())\n\
                \x20 console.log(p.n + 1, k + 1, xs[0], ys, o, t, q.a + 1, w, r)\n\
                }\n\
                main()\n";
  let diagnostics = check_s7(source);
  let extern_count = diagnostics
    .iter()
    .filter(|d| d.code() == EXTERN_TYPE_ERROR_CODE)
    .count();
  assert!(
    extern_count >= 6,
    "expected >=6 boundary diagnostics across unchecked positions, got {diagnostics:?}"
  );
}

#[test]
fn s7_52_nonexistent_import_errors() {
  let source = "import { nope, str } from 'libpkg'\n\
                export fn main() -> String with Js {\n\
                \x20 nope('x')\n\
                \x20 str()\n\
                }\n";
  let diagnostics = check_s7(source);
  assert!(
    diagnostics.iter().any(|d| d.message().contains("TS2305")
      || d.message().contains("TS2614")
      || d.message().contains("nope")),
    "nonexistent import must error, got {diagnostics:?}"
  );
}

#[test]
fn s7_53_shadow_syntax_error_fails_closed() {
  let source = "import { takeStrs } from 'libpkg'\n\
                export fn main() -> () with Js {\n\
                \x20 let switch = 5\n\
                \x20 takeStrs(switch)\n\
                }\n";
  let diagnostics = check_s7(source);
  assert!(
    !diagnostics.is_empty(),
    "shadow syntax error must fail closed, got empty diagnostics"
  );
}

#[test]
fn s7_54_return_only_generic_is_not_contextually_any() {
  let source = "import { genNoInfer } from 'libpkg'\n\
                export fn main() -> Int with Js {\n\
                \x20 let n: Int = genNoInfer()\n\
                \x20 n\n\
                }\n";
  let diagnostics = check_s7(source);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.code() == EXTERN_TYPE_ERROR_CODE),
    "return-only generic into Int must error, got {diagnostics:?}"
  );
}

#[test]
fn s7_54_index_signature_read_is_undefined_checked() {
  let source = "import { idx } from 'libpkg'\n\
                export fn main() -> Int with Js {\n\
                \x20 let m: Int = idx['missing']\n\
                \x20 m\n\
                }\n";
  let diagnostics = check_s7(source);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.code() == EXTERN_TYPE_ERROR_CODE),
    "index-signature read into Int must error, got {diagnostics:?}"
  );
}

#[test]
fn unwrap_or_on_nullable_extern_value_passes() {
  // #3: `url.searchParams.get('id')` is `string | null` in TS, so
  // `.unwrapOr('none')` must lower to `??`, not a literal
  // `.unwrapOr` call (TS2339 on `string`).
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let url = new URL('http://example.com/?id=7')\n\
     \x20 url.searchParams.get('id').unwrapOr('none')\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "nullable extern unwrapOr must pass, got {diagnostics:?}"
  );

  // The bound-to-extern-init form takes the same lowering.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let url = new URL('http://example.com/?id=7')\n\
     \x20 let id = url.searchParams.get('id')\n\
     \x20 id.unwrapOr('none')\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "nullable extern variable unwrapOr must pass, got {diagnostics:?}"
  );

  // A wrong-typed default still reports (the `??` is real).
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let url = new URL('http://example.com/?id=7')\n\
     \x20 url.searchParams.get('id').unwrapOr(42)\n\
     }\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.code() == EXTERN_TYPE_ERROR_CODE && d.message().contains("TS2322")),
    "wrong-typed unwrapOr default must report TS2322, got {diagnostics:?}"
  );

  // The annotated form (`let mode: Option<String> = <extern>`)
  // stamps the binding `Option<String>` (recorded intrinsic) but
  // the initializer stays `Extern`: the call must still lower to
  // `??`, not emit the bare `mode.unwrapOr` member (TS18048 on
  // the shadow `string | undefined` binding plus TS2339).
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let mode: Option<String> = process.env['TOGI_MODE']\n\
     \x20 let m = mode.unwrapOr('dev')\n\
     \x20 m\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "annotated nullable extern unwrapOr must pass, got {diagnostics:?}"
  );

  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let mode: Option<String> = process.env['TOGI_MODE']\n\
     \x20 mode.unwrapOr('dev')\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "annotated nullable extern unwrapOr (tail) must pass, got {diagnostics:?}"
  );

  // A genuine `Option` receiver keeps the intrinsic exclusion:
  // no shadow interaction, no diagnostics.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let x: Option<String> = Some('hi')\n\
     \x20 x.unwrapOr('dev')\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "genuine Option unwrapOr must pass, got {diagnostics:?}"
  );
}

#[test]
fn awaited_result_binding_and_propagate_pass() {
  // #4: `let r: Result<..> = Promise.resolve(..).await` must keep
  // the `await` in the shadow boundary (TS2322 `Promise<..>` not
  // assignable otherwise), and `r?` must unwrap the Result shadow
  // shape (TS2365 on `r? + 1` otherwise).
  let diagnostics = check(
    "export fn f() -> Result<Int, String> with Async + Js {\n\
     \x20 let r: Result<Int, String> = Promise.resolve(Ok(1)).await\n\
     \x20 console.log(r? + 1)\n\
     \x20 Ok(0)\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "awaited Result binding with `r?` must pass, got {diagnostics:?}"
  );

  // A wrong-typed awaited payload still reports, exactly once.
  let diagnostics = check(
    "export fn f() -> Result<Int, String> with Async + Js {\n\
     \x20 let r: Result<Int, String> = Promise.resolve(Ok('wrong')).await\n\
     \x20 Ok(0)\n\
     }\n",
  );
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostics[0].message()
  );
}

#[test]
fn awaited_tuple_element_return_passes() {
  // #4: a tuple return mixing a plain extern read with an
  // `.await`ed extern call must keep the `await` per element.
  let diagnostics = check(
    "export fn f() -> (Int, String) with Async + Js {\n\
     \x20 let resp = fetch('http://example.com').await\n\
     \x20 (resp.status, resp.text().await)\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "awaited tuple element must pass, got {diagnostics:?}"
  );
}

/// Runs the shadow check with a mocked `@types/react` exporting a
/// real `ReactNode` union and ref types, plus a `libpkg` whose
/// `obj()` returns a plain object (not a `ReactNode`).
fn check_react(source: &str) -> Vec<togi_db::Diagnostic> {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "togi-dts-extern-react-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  let react_dir = root.join("node_modules/@types/react");
  std::fs::create_dir_all(&react_dir).expect("create @types/react");
  std::fs::write(
    react_dir.join("index.d.ts"),
    "export type ReactNode = JSX.Element | string | number | boolean | null | undefined;\n\
     export interface RefObject<T> { readonly current: T | null }\n\
     export interface MutableRefObject<T> { current: T }\n\
     export type RefCallback<T> = (instance: T | null) => void;\n\
     export type Ref<T> = RefCallback<T> | RefObject<T | null> | null;\n\
     export declare function useRef<T>(initialValue: T | null): RefObject<T>;\n\
     export declare function useRef<T>(initialValue: T): MutableRefObject<T>;\n\
     export interface HTMLInputElement { value: string }\n\
     declare global {\n\
       namespace JSX {\n\
         interface Element {}\n\
         interface ElementClass {}\n\
         type ElementType = string | ((props: any) => Element);\n\
         interface IntrinsicElements {\n\
           div: { children?: ReactNode };\n\
           input: { ref?: Ref<HTMLInputElement>; children?: ReactNode };\n\
         }\n\
         type LibraryManagedAttributes<C, P> = P;\n\
       }\n\
     }\n\
     export {};\n",
  )
  .expect("write react types");
  let pkg_dir = root.join("node_modules/libpkg");
  std::fs::create_dir_all(&pkg_dir).expect("create libpkg");
  std::fs::write(
    pkg_dir.join("package.json"),
    "{\"name\":\"libpkg\",\"type\":\"module\",\
     \"exports\":{\".\":{\"types\":\"./index.d.ts\",\"import\":\"./index.js\"}}}\n",
  )
  .expect("write libpkg package.json");
  std::fs::write(pkg_dir.join("index.js"), "export const obj = () => ({})\n")
    .expect("write libpkg index.js");
  std::fs::write(
    pkg_dir.join("index.d.ts"),
    "export declare function obj(): { a: number };\n",
  )
  .expect("write libpkg types");
  std::fs::write(
    root.join("tsconfig.json"),
    "{\"compilerOptions\":{\"jsx\":\"preserve\",\"types\":[\"react\"]}}\n",
  )
  .expect("write tsconfig");
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tgx".to_owned(), source.to_owned(), FileKind::Tgx);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = check_module_externs(&db, package, file, &root);
  let _ = std::fs::remove_dir_all(&root);
  diagnostics
}

#[test]
fn jsx_type_is_react_node_in_shadow() {
  // #5: `Jsx` must lower to `ReactNode`, not `unknown`: a plain
  // object crossing a `Jsx` return boundary reports TS2322
  // (`unknown` would accept anything).
  let source = "import { obj } from 'libpkg'\n\
                export fn V() -> Jsx with Js {\n\
                \x20 obj()\n\
                }\n";
  let diagnostics = check_react(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2322"),
    "expected TS2322, got {}",
    diagnostics[0].message()
  );

  // A real element still passes the `Jsx` return.
  let diagnostics = check_react("export fn V() -> Jsx = <div />\n");
  assert!(
    diagnostics.is_empty(),
    "valid Jsx element must pass, got {diagnostics:?}"
  );
}

#[test]
fn use_ref_none_passes_input_ref() {
  // #6: `useRef(None)` must not infer `MutableRefObject<undefined>`
  // in the shadow program, which breaks `<input ref={...}>`.
  let diagnostics = check_react(
    "import { useRef } from 'react'\n\
     export fn Field() -> Jsx with Js {\n\
     \x20 let inputRef = useRef(None)\n\
     \x20 <input ref={inputRef} />\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "useRef(None) input ref must pass, got {diagnostics:?}"
  );
}

/// The shadow spelling of a type, via a checker over an empty module.
fn shadow_text(ty: &Type, generics: &[String], nested: bool) -> String {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), String::new(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let checker = super::ModuleChecker::new(&db, package, file, Path::new("."));
  checker.ts_type(ty, generics, nested)
}

/// Shadow `Option` policy (pinned before the shared-renderer
/// extraction; `.d.ts` emission intentionally differs): recursion
/// only, no `symbol` part, nested unions parenthesized.
#[test]
fn shadow_option_spellings() {
  assert_eq!(
    shadow_text(&Type::option(Type::option(Type::string())), &[], false),
    "string | undefined"
  );
  assert_eq!(
    shadow_text(&Type::option(Type::unit()), &[], false),
    "void | undefined"
  );
  assert_eq!(
    shadow_text(&Type::option(Type::string()), &[], true),
    "(string | undefined)"
  );
  assert_eq!(
    shadow_text(&Type::array(Type::option(Type::string())), &[], false),
    "Array<(string | undefined)>"
  );
}

/// Runs the shadow check over `src/main.tg` in a fresh temp root
/// carrying `files` (`(relative path, text)`), for relative-import
/// and installed-package scenarios.
fn check_in_root(source: &str, files: &[(&str, &str)]) -> Vec<togi_db::Diagnostic> {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "togi-dts-extern-sibling-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  for (rel, text) in files {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
      std::fs::create_dir_all(parent).expect("create sibling test dir");
    }
    std::fs::write(&path, text).expect("write sibling test file");
  }
  let db = Database::default();
  let file = SourceFile::new(
    &db,
    "src/main.tg".to_owned(),
    source.to_owned(),
    FileKind::Tg,
  );
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = check_module_externs(&db, package, file, &root);
  let _ = std::fs::remove_dir_all(&root);
  diagnostics
}

#[test]
fn c1_any_into_concrete_type_reports_unknown_passes() {
  let dts = "export declare function anyVal(): any;\n\
             export declare function strVal(): string;\n";
  let source = "import { anyVal } from 'libpkg'\n\
                export fn f() -> Int with Js {\n\
                \x20 let n: Int = anyVal()\n\
                \x20 n\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("`any`") && diagnostics[0].message().contains("Unknown"),
    "expected the any-is-Unknown message, got {}",
    diagnostics[0].message()
  );

  // The same value taken as `Unknown` is ordinary interop.
  let diagnostics = check_with_libpkg_dts(
    "import { anyVal } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let u: Unknown = anyVal()\n\
     \x20 0\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "any as Unknown must pass: {diagnostics:?}"
  );

  // And a typed `string` into `String` still passes.
  let diagnostics = check_with_libpkg_dts(
    "import { strVal } from 'libpkg'\n\
     export fn f() -> String with Js {\n\
     \x20 let s: String = strVal()\n\
     \x20 s\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "string into String must pass: {diagnostics:?}"
  );
}

#[test]
fn c1_installed_untyped_package_reports_how_to_get_types() {
  let files: &[(&str, &str)] = &[
    (
      "node_modules/untyped/package.json",
      "{\"name\":\"untyped\",\"type\":\"module\",\
       \"exports\":{\".\":{\"import\":\"./index.js\"}}}\n",
    ),
    (
      "node_modules/untyped/index.js",
      "export function foo() { return 1 }\n",
    ),
  ];
  let source = "import { foo } from 'untyped'\n\
                export fn f() -> Int with Js {\n\
                \x20 let n: Int = foo()\n\
                \x20 n\n\
                }\n";
  let diagnostics = check_in_root(source, files);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.message().contains("has no TypeScript types")
        && d.message().contains("@types/untyped")),
    "expected the untyped-package error naming @types/untyped, got {diagnostics:?}"
  );

  // A package that is not installed at all stays silent when its
  // value is taken as `Unknown` (the `zod` never-installed case).
  let diagnostics = check_in_root(
    "import { foo } from 'ghostpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let u: Unknown = foo()\n\
     \x20 0\n\
     }\n",
    files,
  );
  assert!(
    diagnostics.is_empty(),
    "uninstalled package as Unknown must pass: {diagnostics:?}"
  );
}

#[test]
fn c3_number_into_int_reports_integer_sources_pass() {
  let dts = "export declare function num(): number;\n\
             export declare function str(): string;\n";
  let bad = "import { num } from 'libpkg'\n\
             export fn f() -> Int with Js {\n\
             \x20 let n: Int = num()\n\
             \x20 n\n\
             }\n";
  let diagnostics = check_with_libpkg_dts(bad, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("Int::from(n)"),
    "expected the Int::from suggestion, got {}",
    diagnostics[0].message()
  );

  // Nested in a `Result`: the `number` still may have a fraction.
  let nested_bad = "import { num } from 'libpkg'\n\
                    export fn f() -> Result<Int, String> with Js {\n\
                    \x20 let r: Result<Int, String> = Ok(num())\n\
                    \x20 r\n\
                    }\n";
  let diagnostics = check_with_libpkg_dts(nested_bad, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("Int::from(n)"),
    "expected the Int::from suggestion, got {}",
    diagnostics[0].message()
  );

  for source in [
    // `length` is specified to be an integer.
    "import { str } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let n: Int = str().length\n\
     \x20 n\n\
     }\n",
    // `Math.floor` always returns an integer.
    "import { num } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let n: Int = Math.floor(num())\n\
     \x20 n\n\
     }\n",
    // An integer literal nested in a `Result`.
    "export fn f() -> Result<Int, String> with Js {\n\
     \x20 let r: Result<Int, String> = Ok(1)\n\
     \x20 r\n\
     }\n",
    // The same `number` taken as `Number` is fine.
    "import { num } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let n: Number = num()\n\
     \x20 0\n\
     }\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "valid integer source must pass: {diagnostics:?}"
    );
  }
}

/// C3 by branded inference: integrality flows through generic
/// built-ins and callbacks because the TypeScript checker tracks
/// the brand, not because the shadow emission traces arguments.
#[test]
fn c3_branded_second_pass_proves_generic_flows() {
  for source in [
    // Spread arguments of a preserving built-in.
    "export fn f(xs: Array<Int>) -> Int with Js = Math.max(...xs)\n",
    // `structuredClone` is generic identity; `reduce` infers from
    // the callback and the seed.
    "export fn f(xs: Array<Int>) -> Int with Js = structuredClone(xs).reduce((a, b) => a + b, 0)\n",
    // `Promise.all` infers a tuple of branded elements.
    "export fn f(p: Promise<Int>) -> Int with Async + Js = Promise.all([p, Promise.resolve(2)]).await[1]\n",
    // `Object.values` infers the record's value type.
    "export fn f(o: { a: Int, b: Int }) -> Array<Int> with Js = Object.values(o)\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.is_empty(),
      "branded inference must pass: {source} got {diagnostics:?}"
    );
  }

  // A plain `number` from a declaration carries no brand.
  let dts = "export declare const pid: number;\n";
  let diagnostics = check_with_libpkg_dts(
    "import { pid } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let n: Int = pid\n\
     \x20 n\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("Int::from(n)"),
    "expected the Int::from suggestion, got {}",
    diagnostics[0].message()
  );
}

/// A boundary on a spread element is checked by spelling the
/// array literal (`[...operand]`) against `Array<element>`: the
/// operand must be an iterable of the element type.
#[test]
fn spread_boundary_checks_operand_as_iterable() {
  let diagnostics = check("let xs: Array<Int> = [...Set::new([1, 2]).values()]\n");
  assert!(
    diagnostics.is_empty(),
    "Set values spread into Array<Int> must pass, got {diagnostics:?}"
  );
  let diagnostics = check("let xs: Array<String> = [...Map::new([('a', 1)]).keys()]\n");
  assert!(
    diagnostics.is_empty(),
    "Map keys spread into Array<String> must pass, got {diagnostics:?}"
  );
  // `JSON.parse` is `any`: rejected as `any` into `Int`, and not
  // as a shadow syntax error.
  let diagnostics = check("let ys: Array<Int> = [...JSON.parse('[1]')]\n");
  assert!(
    !diagnostics.is_empty()
      && diagnostics
        .iter()
        .all(|diagnostic| !diagnostic.message().contains("TS1109")),
    "any spread into Array<Int> must report without TS1109, got {diagnostics:?}"
  );
  assert!(
    diagnostics[0].message().contains("any"),
    "expected an `any` report, got {}",
    diagnostics[0].message()
  );
}

/// An unsolved closure member: the closure's inferred shadow type
/// carries the brand from the literal argument.
#[test]
fn unsolved_member_closure_passes() {
  let diagnostics = check(
    "fn f() -> Int {\n\
     \x20 let g = (x) => x.a\n\
     \x20 g({ a: 1 })\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "unsolved member closure into Int must pass, got {diagnostics:?}"
  );
}

/// The branded second pass runs only when the first would report
/// C3: a clean module runs one TypeScript check, a `number` into
/// `Int` boundary runs two. Counted per thread in the shadow
/// driver (`crate::shadow::shadow_runs`).
#[test]
fn clean_module_runs_one_shadow_check() {
  crate::shadow::shadow_runs_reset();
  let diagnostics = check("export fn f() -> String with Js = String(1)\n");
  assert!(
    diagnostics.is_empty(),
    "clean module must pass, got {diagnostics:?}"
  );
  assert_eq!(
    crate::shadow::shadow_runs(),
    1,
    "a clean module must run exactly one shadow TypeScript check"
  );

  crate::shadow::shadow_runs_reset();
  let dts = "export declare const pid: number;\n";
  let diagnostics = check_with_libpkg_dts(
    "import { pid } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let n: Int = pid\n\
     \x20 n\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(
    crate::shadow::shadow_runs(),
    2,
    "a C3 boundary must run the branded second check"
  );
}

#[test]
fn m_c_unknown_generic_and_array_of_unknown_rejected_at_js_params() {
  let dts = "export declare function takeStrs(xs: string[]): void;\n\
             export declare function takeAny(x: unknown): void;\n";
  for source in [
    "import { takeStrs } from 'libpkg'\n\
     export fn f(u: Unknown) -> () with Js {\n\
     \x20 takeStrs(u)\n\
     }\n",
    "import { takeStrs } from 'libpkg'\n\
     export fn g<T>(x: T) -> () with Js {\n\
     \x20 takeStrs(x)\n\
     }\n",
    "import { takeStrs } from 'libpkg'\n\
     export fn h(xs: Array<Unknown>) -> () with Js {\n\
     \x20 takeStrs(xs)\n\
     }\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      !diagnostics.is_empty(),
      "unknown-ish into string[] must report: {source}"
    );
  }

  for source in [
    "import { takeStrs } from 'libpkg'\n\
     export fn ok(xs: Array<String>) -> () with Js {\n\
     \x20 takeStrs(xs)\n\
     }\n",
    "import { takeAny } from 'libpkg'\n\
     export fn ok(u: Unknown) -> () with Js {\n\
     \x20 takeAny(u)\n\
     }\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "valid argument must pass: {diagnostics:?}"
    );
  }
}

#[test]
fn m_e_shadowed_let_forgets_earlier_narrowing() {
  let dts = "export declare function maybe(): string | undefined;\n\
             export declare function str(): string;\n";
  let bad = "import { maybe, str } from 'libpkg'\n\
             export fn main() -> Int with Js {\n\
             \x20 let s = str()\n\
             \x20 if s == undefined { return 0 }\n\
             \x20 let s = maybe()\n\
             \x20 s.length\n\
             }\n";
  let diagnostics = check_with_libpkg_dts(bad, false, dts, &[]);
  assert!(
    !diagnostics.is_empty(),
    "shadowed maybe() length must report: {diagnostics:?}"
  );

  let good = bad.replace("let s = maybe()", "let s = str()");
  let diagnostics = check_with_libpkg_dts(&good, false, dts, &[]);
  assert!(
    diagnostics.is_empty(),
    "shadowed str() length must pass: {diagnostics:?}"
  );
}

#[test]
fn m_n_assignment_in_match_arm_forgets_narrowing() {
  let dts = "export declare function flip(): string | undefined;\n\
             export declare function str(): string;\n";
  let bad = "import { flip } from 'libpkg'\n\
             export enum Mode { A, B }\n\
             export fn run(mode: Mode) -> Int with Js {\n\
             \x20 let mut v = flip()\n\
             \x20 if v == undefined { return 0 }\n\
             \x20 match mode {\n\
             \x20\x20 A => { v = flip() },\n\
             \x20\x20 B => {},\n\
             \x20 }\n\
             \x20 v.length\n\
             }\n";
  let diagnostics = check_with_libpkg_dts(bad, false, dts, &[]);
  assert!(
    !diagnostics.is_empty(),
    "match-assigned flip() length must report: {diagnostics:?}"
  );

  let good = bad.replace("{ v = flip() }", "{ v = str() }").replace(
    "import { flip } from 'libpkg'",
    "import { flip, str } from 'libpkg'",
  );
  let diagnostics = check_with_libpkg_dts(&good, false, dts, &[]);
  assert!(
    diagnostics.is_empty(),
    "match-assigned str() length must pass: {diagnostics:?}"
  );
}

#[test]
fn m_f_ref_passed_to_getter_param_reports_cell_passes() {
  let dts = "export declare function takeGetter(s: { get(): number }): void;\n\
             export declare function takeCell(s: { value: number }): void;\n";
  let bad = "import { takeGetter } from 'libpkg'\n\
             export fn f() -> () with Js {\n\
             \x20 let r = Ref::new(1)\n\
             \x20 takeGetter(r)\n\
             }\n";
  let diagnostics = check_with_libpkg_dts(bad, false, dts, &[]);
  assert!(
    !diagnostics.is_empty(),
    "Ref to {{get()}} param must report: {diagnostics:?}"
  );

  let good = bad
    .replace("takeGetter", "takeCell")
    .replace("import { takeGetter }", "import { takeCell }");
  let diagnostics = check_with_libpkg_dts(&good, false, dts, &[]);
  assert!(
    diagnostics.is_empty(),
    "Ref to {{value}} param must pass: {diagnostics:?}"
  );
}

#[test]
fn m_g_relative_sibling_next_to_source_and_its_own_imports_resolve() {
  // `src/util.d.ts` (next to the source) says `f(): string` via an
  // imported alias; the root `util.d.ts` says `f(): number`. The
  // source-relative file must win, and its `./types.js` import must
  // resolve (otherwise `f` is `any` and both programs pass).
  let files: &[(&str, &str)] = &[
    (
      "src/util.d.ts",
      "import type { T } from './types.js';\nexport declare function f(): T;\n",
    ),
    ("src/types.d.ts", "export type T = string;\n"),
    ("util.d.ts", "export declare function f(): number;\n"),
    ("src/util.js", "export function f() { return 'x' }\n"),
  ];
  let bad = "import { f } from './util.js'\n\
             export fn g() -> Int with Js {\n\
             \x20 let n: Int = f()\n\
             \x20 n\n\
             }\n";
  let diagnostics = check_in_root(bad, files);
  assert!(
    !diagnostics.is_empty(),
    "string f() into Int must report: {diagnostics:?}"
  );

  let good = "import { f } from './util.js'\n\
              export fn g() -> String with Js {\n\
              \x20 let s: String = f()\n\
              \x20 s\n\
              }\n";
  let diagnostics = check_in_root(good, files);
  assert!(
    diagnostics.is_empty(),
    "string f() into String must pass: {diagnostics:?}"
  );
}

#[test]
fn m_l_tag_contradicting_its_declaration_is_ignored() {
  // The tag claims `honest: Int` (pure); the declaration beside it
  // honestly returns `string`. The tag must not be trusted.
  let dts = "/** @togi-interface 1 */\n\
             /** @togi fn honest(s: String) -> Int */\n\
             export declare function honest(s: string): string;\n";
  let bad = "import { honest } from 'libpkg'\n\
             export fn f(s: String) -> Int with Js {\n\
             \x20 honest(s)\n\
             }\n";
  let diagnostics = check_with_libpkg_dts(bad, false, dts, &[]);
  assert!(
    !diagnostics.is_empty(),
    "lying tag result into Int must report: {diagnostics:?}"
  );

  // The honest `string` return into a `String` binding passes.
  let good = "import { honest } from 'libpkg'\n\
              export fn f(s: String) -> Int with Js {\n\
              \x20 let out: String = honest(s)\n\
              \x20 out.length\n\
              }\n";
  let diagnostics = check_with_libpkg_dts(good, false, dts, &[]);
  assert!(
    diagnostics.is_empty(),
    "honest string into String must pass: {diagnostics:?}"
  );
}

/// Review #04 follow-up (rev041): generic TypeScript signatures
/// carry the togi type of the arguments their type parameters were
/// inferred from into the matching result positions; a position
/// the declaration writes as `number` stays `number`.
#[test]
fn rev041_generic_result_positions() {
  let dts = "export declare function identity<T>(x: T): T;\n\
             export declare function num(): number;\n\
             export declare function badGen<T>(x: T): number;\n";
  for source in [
    // `Object.values`/`entries`/`assign`, `structuredClone`: the
    // element/field type is the argument's.
    "export fn f(o: { a: Int }) -> Array<Int> with Js = Object.values(o)\n",
    "export fn f(o: { a: Int }) -> Array<(String, Int)> with Js = Object.entries(o)\n",
    "export fn f(o: { a: Int }) -> { a: Int } with Js = Object.assign({}, o)\n",
    "export fn f(o: { a: Int }) -> { a: Int } with Js = structuredClone(o)\n",
    "export fn f(xs: Array<Int>) -> Array<Int> with Js = structuredClone(xs)\n",
    "import { identity } from 'libpkg'\n\
     export fn f(o: Option<Int>) -> Option<Int> with Js = identity(o)\n",
    "import { identity } from 'libpkg'\n\
     export fn f(x: Int) -> Int with Js = identity(x)\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "generic result from Int arguments must pass: {source}\n{diagnostics:?}"
    );
  }
  for source in [
    // A `Number` argument poisons the inferred position.
    "import { identity, num } from 'libpkg'\n\
     export fn f() -> Int with Js = identity(num())\n",
    "export fn f(o: { a: Number }) -> Array<Int> with Js = Object.values(o)\n",
    "export fn f(o: { a: Number }) -> Array<(String, Int)> with Js = Object.entries(o)\n",
    // The declaration itself writes `number`: inferred-from does
    // not apply.
    "import { badGen } from 'libpkg'\n\
     export fn f(x: Int) -> Int with Js = badGen(x)\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      !diagnostics.is_empty(),
      "generic result declared/poisoned as number must report: {source}"
    );
  }
}

/// Review #04 follow-up: integer-preserving built-ins are `Int`
/// when every argument is.
#[test]
fn rev041_math_preserving_calls() {
  for source in [
    "export fn f(x: Int, y: Int) -> Int with Js = Math.min(x, y)\n",
    "export fn f(x: Int, y: Int) -> Int with Js = Math.max(x, y)\n",
    "export fn f(x: Int) -> Int with Js = Math.abs(x)\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.is_empty(),
      "integer-preserving Math call must pass: {source}\n{diagnostics:?}"
    );
  }
  let dts = "export declare function num(): number;\n";
  let diagnostics = check_with_libpkg_dts(
    "import { num } from 'libpkg'\n\
     export fn f(x: Int) -> Int with Js = Math.min(x, num())\n",
    false,
    dts,
    &[],
  );
  assert!(
    !diagnostics.is_empty(),
    "Math.min with a Number argument must report: {diagnostics:?}"
  );
}

/// Review #04 follow-up: a `Ref` that comes back through a generic
/// call is still a `Ref` to togi.
#[test]
fn rev041_ref_through_generic_call() {
  let dts = "export declare function identity<T>(x: T): T;\n";
  for source in [
    "import { identity } from 'libpkg'\n\
     export fn f(r: Ref<Int>) -> Int with Js = identity(r).get()\n",
    "import { identity } from 'libpkg'\n\
     export fn f(r: Ref<Int>) -> () with Js = identity(r).set(1)\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "Ref through identity must pass: {source}\n{diagnostics:?}"
    );
  }
}

/// Review #04 follow-up: `any` into a target whose parts are all
/// `Unknown` is fine; into any concrete part is not.
#[test]
fn rev041_any_looks_at_target_parts() {
  let dts = "export declare function anyVal(): any;\n";
  for source in [
    "export fn f(s: String) -> Result<Unknown, Unknown> with Js = JSON.parse(s).try\n",
    "import { anyVal } from 'libpkg'\n\
     export fn f() -> Array<Unknown> with Js = [anyVal()]\n",
    "import { anyVal } from 'libpkg'\n\
     export fn f() -> Result<Unknown, Unknown> with Js = Ok(anyVal())\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "any into Unknown parts must pass: {source}\n{diagnostics:?}"
    );
  }
  for source in [
    "export fn f(s: String) -> { a: Int } with Js = JSON.parse(s)\n",
    "import { anyVal } from 'libpkg'\n\
     export fn f() -> Array<Int> with Js = [anyVal()]\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      !diagnostics.is_empty(),
      "any into a concrete part must report: {source}"
    );
  }
}

/// Review #04 follow-up: the `Promise` combinators follow the
/// generic rule, tuples and `Awaited<T>` included.
#[test]
fn rev041_promise_combinators() {
  for source in [
    "export fn f() -> Int with Async + Js = Promise.race([Promise.resolve(1), Promise.resolve(2)]).await\n",
    "export fn f() -> Array<Int> with Async + Js = Promise.all([Promise.resolve(1), Promise.resolve(2)]).await\n",
    "export fn f() -> Int with Async + Js = Promise.any([Promise.resolve(1), Promise.resolve(2)]).await\n",
    "export fn f() -> Int with Async + Js = Promise.allSettled([Promise.resolve('a')]).await.length\n",
    "export fn f(x: Int) -> Int with Async + Js = Promise.resolve(x).await\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.is_empty(),
      "Promise combinator over Int must pass: {source}\n{diagnostics:?}"
    );
  }
  let dts = "export declare function num(): number;\n";
  let diagnostics = check_with_libpkg_dts(
    "import { num } from 'libpkg'\n\
     export fn f() -> Int with Async + Js = Promise.race([Promise.resolve(num())]).await\n",
    false,
    dts,
    &[],
  );
  assert!(
    !diagnostics.is_empty(),
    "Promise.race over Number must report: {diagnostics:?}"
  );
}

/// Review #04 follow-up holes: a genuine `Unknown` binding — an
/// annotated `let`, or a pattern binding out of a known type —
/// cannot flow into a typed JavaScript parameter.
#[test]
fn rev041_unknown_bindings_rejected_at_js_params() {
  let dts = "export declare function takeStr(s: string): void;\n";
  for source in [
    "import { takeStr } from 'libpkg'\n\
     export fn f() -> () with Js {\n\
     \x20 let u: Unknown = 'a'\n\
     \x20 takeStr(u)\n\
     }\n",
    "import { takeStr } from 'libpkg'\n\
     export fn f(o: Option<Unknown>) -> () with Js {\n\
     \x20 match o { Some(x) => takeStr(x), None => () }\n\
     }\n",
    "import { takeStr } from 'libpkg'\n\
     export fn f(o: Option<Unknown>) -> () with Js {\n\
     \x20 if let Some(x) = o { takeStr(x) }\n\
     }\n",
    "import { takeStr } from 'libpkg'\n\
     export fn f(xs: Array<Unknown>) -> () with Js {\n\
     \x20 for x in xs { takeStr(x) }\n\
     }\n",
    "import { takeStr } from 'libpkg'\n\
     export fn f() -> () with Js {\n\
     \x20 let g = (u: Unknown) => takeStr(u)\n\
     \x20 g('a')\n\
     }\n",
    "import { takeStr } from 'libpkg'\n\
     export fn f(o: Option<Unknown>) -> () with Js {\n\
     \x20 let Some(x) = o else { return () }\n\
     \x20 takeStr(x)\n\
     }\n",
    "import { takeStr } from 'libpkg'\n\
     export fn f(o: { a: Unknown }) -> () with Js {\n\
     \x20 let { a } = o\n\
     \x20 takeStr(a)\n\
     }\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      !diagnostics.is_empty(),
      "genuine Unknown into string param must report: {source}"
    );
  }
}

/// Review #04 follow-up holes: an unannotated local closure/`fn`
/// (or a pipe through one) cannot launder a `number`/`any` into
/// an annotated `Int`; the same flows into `Number`/from `Int`
/// bindings pass.
#[test]
fn rev041_local_wrapper_laundering_rejected() {
  let dts = "export declare function num(): number;\n\
             export declare function anyVal(): any;\n";
  for source in [
    "import { num } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let g = () => num()\n\
     \x20 let n: Int = g()\n\
     \x20 n\n\
     }\n",
    "import { anyVal } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let g = () => anyVal()\n\
     \x20 let n: Int = g()\n\
     \x20 n\n\
     }\n",
    "import { num } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 fn g() { num() }\n\
     \x20 let n: Int = g()\n\
     \x20 n\n\
     }\n",
    "import { num } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let g = () => num()\n\
     \x20 let n: Int = num() |> g\n\
     \x20 n\n\
     }\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      !diagnostics.is_empty(),
      "laundered extern value into Int must report: {source}"
    );
  }
  for source in [
    "export fn f(x: Int) -> Int with Js {\n\
     \x20 let g = () => x\n\
     \x20 let n: Int = g()\n\
     \x20 n\n\
     }\n",
    "import { num } from 'libpkg'\n\
     export fn f() -> Number with Js {\n\
     \x20 let g = () => num()\n\
     \x20 let n: Number = g()\n\
     \x20 n\n\
     }\n",
    "export fn f(x: Int) -> Int with Js {\n\
     \x20 fn g() { x }\n\
     \x20 let n: Int = g()\n\
     \x20 n\n\
     }\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "honest local wrapper must pass: {source}\n{diagnostics:?}"
    );
  }
}

/// Review #04 follow-up: ordinary interop over the built-ins and
/// collections keeps passing (the rev041 interop sweep).
#[test]
fn rev041_ordinary_interop_passes() {
  let dts = "export declare function useState<T>(init: T): [T, (v: T) => void];\n\
             export declare function strVal(): string;\n";
  for source in [
    "export fn f(xs: Array<Int>) -> Int with Js = xs.reduce((a, b) => a + b, 0)\n",
    "export fn f(m: Map<String, Int>) -> Array<Int> with Js = Array.from(m.values())\n",
    "export fn f(s: String) -> String with Js = new URL(s).hostname\n",
    "export fn f() -> Int with Js = new Date().getFullYear()\n",
    "export fn f() -> Int with Js = Date.now()\n",
    "export fn f() -> String with Js = JSON.stringify({ a: 1 })\n",
    "import { strVal } from 'libpkg'\n\
     export fn f() -> String with Js = strVal().split(',').join('-')\n",
    "import { useState } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 let (n, setN) = useState(0)\n\
     \x20 setN(1)\n\
     \x20 n\n\
     }\n",
    "export fn f(o: { a: Int }) -> Int with Js = Object.keys(o).length\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert!(
      diagnostics.is_empty(),
      "ordinary interop must pass: {source}\n{diagnostics:?}"
    );
  }
}

/// Reserved words (`package`, strict-mode only; `delete`/`enum`,
/// syntax errors in TypeScript) are renamed in the shadow file for
/// functions, parameters, locals and pattern names, while spans
/// and messages keep the togi name.
#[test]
fn reserved_names_use_renamed_shadow_bindings() {
  for source in [
    // The ticket program: function + parameter names.
    "fn package(interface: Int) -> Int = interface + 1\nconsole.log(package(11))\n",
    // Syntax-error reserved words as function, parameter and local.
    "fn delete(enum: Int) -> Int = enum + 1\nconsole.log(delete(1))\n",
    "fn f() -> Int with Js {\n  let package = 3\n  console.log(package)\n  package\n}\n",
    // A reserved closure parameter and a reserved pattern name.
    "console.log(((package: Int) => package + 1)(2))\n",
    "fn f() -> Int with Js {\n  let (delete, x) = (4, 5)\n  console.log(delete + x)\n  delete\n}\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.is_empty(),
      "reserved names must pass: {source}\n{diagnostics:?}"
    );
  }

  // A genuine mistake through a reserved name still reports, at
  // the togi name's span and without the shadow spelling.
  let dts = "export declare function takeStr(s: string): void;\n";
  let source = "import { takeStr } from 'libpkg'\n\
                fn package(interface: Int) -> Int = interface + 1\n\
                export fn f() -> Int with Js {\n\
                 \x20 takeStr(package(1))\n\
                 \x20 1\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2345"),
    "expected TS2345, got {}",
    diagnostics[0].message()
  );
  assert!(
    !diagnostics[0].message().contains("package_"),
    "message must use togi names, got {}",
    diagnostics[0].message()
  );
  assert_eq!(
    u32::from(diagnostics[0].range().expect("range").start()),
    offset_of(source, "package(1)"),
    "diagnostic must point at the togi call: {diagnostics:?}"
  );
}

/// A togi array read is the element type in the shadow (no
/// `possibly undefined`), while a TypeScript array read keeps
/// TypeScript's own rule.
#[test]
fn togi_array_index_reads_have_element_type_in_shadow() {
  let diagnostics = check(
    "export fn f(g: Array<Array<Int>>) -> Int with Js {\n\
     \x20 console.log(g[0].length + g[1][0])\n\
     \x20 1\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "togi array reads must pass, got {diagnostics:?}"
  );

  // The same read over a TypeScript `string[][]` still reports
  // TS2532: only togi arrays get the element-type rule.
  let dts = "export declare const rows: string[][];\n";
  let diagnostics = check_with_libpkg_dts(
    "import { rows } from 'libpkg'\n\
     export fn f() -> Int with Js {\n\
     \x20 console.log(rows[0].length)\n\
     \x20 1\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2532"),
    "expected TS2532, got {}",
    diagnostics[0].message()
  );
}

/// An effect-polymorphic call is typed in the shadow for the
/// variant the call selected: `Promise` results where the
/// effect variable was instantiated with `Async`, plain results
/// where it was not.
#[test]
fn effect_polymorphic_calls_use_selected_variant_in_shadow() {
  let prelude = "fn twice<e>(f: fn(Int) -> Int with e) -> fn(Int) -> Int with e = f\n\
                 fn load(x: Int) -> Int with Async = x\n\
                 fn inc(x: Int) -> Int = x + 1\n";
  for source in [
    // A plain function and a returned closure, awaited.
    format!("{prelude}console.log(twice(load)(1).await)\n"),
    // The plain instantiation needs no await.
    format!("{prelude}console.log(twice(inc)(1))\n"),
    // The polymorphic function passed as a value (local alias).
    format!("{prelude}let g = twice\nconsole.log(g(load)(1).await)\n"),
    // A non-first effect parameter selects the variant.
    format!(
      "{prelude}fn ch<e>(b: Bool, f: fn(Int) -> Int with e) -> Int with e = f(1)\n\
       console.log(ch(false, load).await)\n"
    ),
    // Two effect variables: either side may carry `Async`.
    format!(
      "{prelude}fn both<e1, e2>(f: fn(Int) -> Int with e1, g: fn(Int) -> Int with e2) -> Int with e1 + e2 = f(1) + g(2)\n\
       console.log(both(load, inc).await)\n\
       console.log(both(inc, load).await)\n"
    ),
    // A method's effect variable instantiates the same way.
    format!(
      "{prelude}struct Bx {{ v: Int }}\n\
       fn Bx::app<e>(self, f: fn(Int) -> Int with e) -> Int with e = f(self.v)\n\
       console.log(Bx {{ v: 4 }}.app(load).await)\n"
    ),
    // The returned closure flows into an `Async` slot.
    format!(
      "{prelude}fn useAsync(f: fn(Int) -> Int with Async) -> Int with Async = f(1).await\n\
       console.log(useAsync(twice(load)).await)\n"
    ),
  ] {
    let diagnostics = check(&source);
    assert!(
      diagnostics.is_empty(),
      "selected variant must pass: {source}\n{diagnostics:?}"
    );
  }

  // An un-awaited `Promise` reaching a `number` parameter is a
  // real mistake and must still report.
  let dts = "export declare function takeNum(n: number): void;\n";
  for source in [
    format!("import {{ takeNum }} from 'libpkg'\n{prelude}takeNum(twice(load)(1))\n"),
    format!("import {{ takeNum }} from 'libpkg'\n{prelude}let p = twice(load)(1)\ntakeNum(p)\n"),
  ] {
    let diagnostics = check_with_libpkg_dts(&source, false, dts, &[]);
    assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
    assert!(
      diagnostics[0].message().contains("TS2345"),
      "expected TS2345, got {}",
      diagnostics[0].message()
    );
  }
}

/// A function used at two instantiations in one statement has one
/// declaration in the shadow; each use has its own type.
#[test]
fn one_function_used_at_two_types_in_one_statement() {
  let source = "fn id<T>(x: T) -> T = x\n\
    fn load(x: Int) -> Int with Async = x\n\
    fn ch<e>(f: fn(Int) -> Int with e) -> Int with e = f(1)\n\
    console.log(id(1), id('a'))\n\
    console.log(ch(x => x), ch(load).await)\n\
    console.log(ch(load).await, ch(x => x))\n";
  let diagnostics = check(source);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let dts = "export declare function take(n: number, s: string): void;\n";
  let source = "import { take } from 'libpkg'\nfn id<T>(x: T) -> T = x\ntake(id(1), id(2))\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
}

/// F3 (friction-1): `?` on a call whose argument is extern-typed
/// (`process.argv.slice(2)`, no annotation) must not read the
/// second emission of the call as an unnarrowed `Result` union.
#[test]
fn propagate_on_extern_argument_call_passes() {
  let diagnostics = check(
    "fn parseArgs(args: Array<String>) -> Result<Int, String> = Ok(args.length)\n\
     export fn main() -> Result<Int, String> with Js {\n\
     \x20 let args = process.argv.slice(2)\n\
     \x20 let n = parseArgs(args)?\n\
     \x20 Ok(n)\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`?` over an extern-argument Result call must pass, got {diagnostics:?}"
  );

  // The `Option` arm of `?` over an extern-argument call too.
  let diagnostics = check(
    "fn maybe(args: Array<String>) -> Option<Int> = Some(args.length)\n\
     export fn main() -> Int with Js {\n\
     \x20 let args = process.argv.slice(2)\n\
     \x20 let n = maybe(args)?\n\
     \x20 n\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`?` over an extern-argument Option call must pass, got {diagnostics:?}"
  );
}

/// F2 (friction-1): `Ok(Math.trunc(n))` as a block tail after an
/// extern-tainted guard must not corrupt the shadow statements
/// around it (an object literal at statement position parses as a
/// block in TypeScript).
#[test]
fn ok_constructor_as_block_tail_passes() {
  let diagnostics = check(
    "export fn f() -> Result<Number, String> with Js {\n\
     \x20 let args = process.argv.slice(2)\n\
     \x20 if args.length == 0 { return Err('empty') }\n\
     \x20 let k = Math.trunc(Number(args[0]))\n\
     \x20 Ok(k)\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`Ok(...)` block tail must pass, got {diagnostics:?}"
  );
}

/// #2 (friction-2): a closure parameter over a destructured
/// `useState` binding keeps its contextual type in the shadow
/// program (`todos.filter(todo => …)`), without a written
/// annotation.
#[test]
fn usestate_destructured_filter_param_inferred() {
  let dts = "export type Dispatch<A> = (value: A) => void;\n\
             export type SetStateAction<S> = S | ((prev: S) => S);\n\
             export declare function useState<S>(initial: S | (() => S)): [S, Dispatch<SetStateAction<S>>];\n\
             export declare function useMemo<T>(f: () => T, deps: readonly unknown[]): T;\n\
             export declare function externArr(): { id: number; done: boolean }[];\n";
  let source = "import { externArr, useState } from 'libpkg'\n\
                struct Todo { id: Int, done: Bool }\n\
                export fn f() -> Int with Js {\n\
                \x20 let (todos, setTodos) = useState(externArr())\n\
                \x20 if todos.length == 0 { return 0 }\n\
                \x20 todos.filter(todo => !todo.done).length\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  assert!(
    diagnostics.is_empty(),
    "destructured useState filter param must be inferred, got {diagnostics:?}"
  );
}

/// friction-r3-server #4: `.await.try` on a togi async function
/// must emit a `Result`-shaped shadow value, not the bare awaited
/// payload (TS2322 against a `Result<...>` target).
#[test]
fn try_on_togi_async_call_emits_result_shape() {
  let dts = "export declare function takeResult(r: { readonly ok: true; readonly value: string } | { readonly ok: false; readonly error: unknown }): void;\n\
             export declare function readText(path: string): Promise<string>;\n";
  // The togi-call form from the friction report, handed straight
  // to a `Result`-typed extern parameter.
  let diagnostics = check_with_libpkg_dts(
    "import { takeResult } from 'libpkg'\n\
     fn loadConfig(path: String) -> String with Async + Js = path\n\
     export fn f(path: String) -> () with Async + Js {\n\
     \x20 takeResult(loadConfig(path).await.try)\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "`.await.try` on a togi async call must satisfy a Result parameter, got {diagnostics:?}"
  );

  // The annotated-binding form, returned from a `Result` function.
  let diagnostics = check_with_libpkg_dts(
    "import { takeResult } from 'libpkg'\n\
     fn loadConfig(path: String) -> String with Async + Js = path\n\
     export fn f(path: String) -> Result<String, Unknown> with Async + Js {\n\
     \x20 let loaded: Result<String, Unknown> = loadConfig(path).await.try\n\
     \x20 takeResult(loaded)\n\
     \x20 loaded\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "annotated `Result` binding from `.await.try` must pass, got {diagnostics:?}"
  );

  // The extern-call form keeps working through the same spelling.
  let diagnostics = check_with_libpkg_dts(
    "import { readText, takeResult } from 'libpkg'\n\
     export fn f(path: String) -> () with Async + Js {\n\
     \x20 takeResult(readText(path).await.try)\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "`.await.try` on an extern call must still pass, got {diagnostics:?}"
  );

  // The wrapper is real, not a cast through `any`: a wrong-typed
  // awaited payload still reports against the `Result` parameter.
  let diagnostics = check_with_libpkg_dts(
    "import { takeResult } from 'libpkg'\n\
     fn loadNum(path: String) -> Int with Async + Js = path.length\n\
     export fn f(path: String) -> () with Async + Js {\n\
     \x20 takeResult(loadNum(path).await.try)\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.code() == EXTERN_TYPE_ERROR_CODE),
    "wrong-typed `.try` payload must report, got {diagnostics:?}"
  );
}

/// friction-r3-web #4: `unwrap()`/`expect(msg)` after an
/// `isSome()` guard on a nullable extern value spell the non-null
/// assertion, not a literal `.unwrap()` call (TS2339).
#[test]
fn unwrap_on_nullable_extern_emits_non_null_assertion() {
  // The guarded form from the friction report.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let el = document.querySelector('#app')\n\
     \x20 if el.isSome() { el.unwrap().id } else { 'no' }\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`unwrap()` inside an `isSome()` guard must pass, got {diagnostics:?}"
  );

  // `expect(msg)` takes the same spelling.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let el = document.querySelector('#app')\n\
     \x20 if el.isSome() { el.expect('present').id } else { 'no' }\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`expect()` inside an `isSome()` guard must pass, got {diagnostics:?}"
  );

  // After an `isNone()` early exit, and as a direct chain.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let el = document.querySelector('#app')\n\
     \x20 if el.isNone() { return 'no' }\n\
     \x20 el.unwrap().id\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "`unwrap()` after an `isNone()` exit must pass, got {diagnostics:?}"
  );
  let diagnostics =
    check("export fn f() -> String with Js = document.querySelector('#app').unwrap().id\n");
  assert!(
    diagnostics.is_empty(),
    "direct `querySelector(...).unwrap()` chain must pass, got {diagnostics:?}"
  );

  // The assertion is real, not a permissive placeholder: a wrong
  // member on the unwrapped value still reports TS2339.
  let diagnostics = check(
    "export fn f() -> String with Js {\n\
     \x20 let el = document.querySelector('#app')\n\
     \x20 if el.isSome() { el.unwrap().missingProp } else { 'no' }\n\
     }\n",
  );
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2339") && diagnostics[0].message().contains("missingProp"),
    "expected TS2339 for missingProp, got {}",
    diagnostics[0].message()
  );
}

/// friction-r3-server #6: a TS2769 overload failure must carry
/// the nested per-overload reasons (here, which property clashed),
/// not stop at "The last overload gave the following error."
#[test]
fn overload_error_flattens_nested_message_chain() {
  let dts = "export declare function pick(o: { handler: { url: string } }): void;\n\
             export declare function pick(o: { handler: { url: number } }): void;\n";
  let source = "import { pick } from 'libpkg'\n\
                export fn f() -> () with Js {\n\
                \x20 pick({ handler: { url: true } })\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  let diagnostic = diagnostics
    .iter()
    .find(|d| d.message().contains("TS2769"))
    .unwrap_or_else(|| panic!("expected a TS2769 diagnostic, got {diagnostics:?}"));
  assert_eq!(diagnostic.code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostic
      .message()
      .contains("Type 'boolean' is not assignable to type 'number'"),
    "overload error must include the nested overload reason, got {}",
    diagnostic.message()
  );
}

/// Regression: the outer `Result<String, Unknown>` expected type of
/// an annotated `.try` binding must not be forwarded into the
/// awaited extern operand (bogus inner `Result` boundary, TS2322).
#[test]
fn try_on_extern_await_annotated_result_binding_passes() {
  let dts = "export declare function readText(path: string): Promise<string>;\n";
  let diagnostics = check_with_libpkg_dts(
    "import { readText } from 'libpkg'\n\
     export fn f(p: String) -> Result<String, Unknown> with Async + Js {\n\
     \x20 let r: Result<String, Unknown> = readText(p).await.try\n\
     \x20 r\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "`let r: Result<String, Unknown> = readText(p).await.try` must pass, got {diagnostics:?}"
  );
}

/// Regression: an unannotated `.try` binding keeps the full
/// `Result` union, so `parsed.ok` narrows and `parsed.error` is
/// reachable in the else branch (TS2339/TS2367 with an ok-only
/// spelling).
#[test]
fn try_unannotated_binding_keeps_error_arm() {
  let diagnostics = check(
    "export fn f(s: String) -> Unknown with Js {\n\
     \x20 let parsed = JSON.parse(s).try\n\
     \x20 if parsed.ok { parsed.value } else { parsed.error }\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "unannotated `.try` binding must expose both arms, got {diagnostics:?}"
  );
}

/// Regression: a recorded `Result` intrinsic `unwrap()` must not be
/// hijacked by the nullable-extern non-null-assertion spelling when
/// the `Result` binding is initialized from an extern call.
#[test]
fn result_unwrap_on_extern_initialized_binding_keeps_intrinsic() {
  // The `value` carries the shadow `Int` brand, so the annotated
  // binding itself is an integer source (a plain `number` would
  // trip the fraction check on the binding, not on `unwrap()`).
  let dts = "export type DecInt = number & { readonly __togi_int_brand: true };\n\
             export declare function externResult(): { readonly ok: true; readonly value: DecInt } | { readonly ok: false; readonly error: string };\n\
             export declare function takeNumber(n: number): void;\n";
  let diagnostics = check_with_libpkg_dts(
    "import { externResult, takeNumber } from 'libpkg'\n\
     export fn f() -> () with Js {\n\
     \x20 let r: Result<Int, String> = externResult()\n\
     \x20 takeNumber(r.unwrap())\n\
     }\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "`Result.unwrap()` on an extern-initialized binding must pass, got {diagnostics:?}"
  );
}

/// ADR-0023: a bare name colliding with a JS global (`Error`)
/// resolves to the JS global, not to an enum variant — codegen
/// emits `status === Error` / `return Error`, so the shadow must
/// NOT rewrite it to `'Error'` (that would validate a different
/// program than codegen emits). Shadow TS therefore catches the
/// mismatch against `ErrorConstructor`, matching runtime. A
/// genuine non-global type-directed variant (`Idle`, chosen by
/// inference from several enums providing it) still spells its
/// quoted tag via the `expr_ctors` merge into `ctx.resolved`.
#[test]
fn bare_error_global_is_not_rewritten_and_genuine_variant_spells_tag() {
  // Genuine type-directed variant: two enums provide `Idle`, the
  // expected `QueryStatus` type picks `QueryStatus::Idle`.
  let diagnostics = check(
    "enum OtherStatus { Idle, Busy }\n\
     enum QueryStatus { Loading, Idle, Success }\n\
     export fn f(status: QueryStatus) -> QueryStatus with Js {\n\
     \x20 console.log(status == Idle)\n\
     \x20 Idle\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "genuine bare `Idle` variant must spell `'Idle'`, got {diagnostics:?}"
  );

  // Bare `Error` is the JS global in both togi and the shadow:
  // comparing/returning it where a `QueryStatus` is expected is a
  // real mismatch, not silently rewritten to `'Error'`.
  let diagnostics = check(
    "enum OtherStatus { Error, Idle }\n\
     enum QueryStatus { Loading, Error, Success }\n\
     export fn f(status: QueryStatus) -> QueryStatus with Js {\n\
     \x20 console.log(status == Error)\n\
     \x20 Error\n\
     }\n",
  );
  assert!(
    !diagnostics.is_empty(),
    "bare `Error` global must not be silently rewritten to `'Error'`"
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.message().contains("ErrorConstructor")
        || d.message().contains("TS2322")
        || d.message().contains("TS2367")),
    "expected shadow TS to catch the `ErrorConstructor` mismatch, got {diagnostics:?}"
  );
}

/// Native `new Map`/`new Set` args are collections, not extern
/// callback slots (mirroring `togi_types`' `global_collection`
/// exclusion), so an unannotated closure inside them is not
/// treated as an extern callback: its TS7006 is not suppressed.
#[test]
fn native_new_map_arg_is_not_extern_callback_slot() {
  let diagnostics = check(
    "export fn f() -> () with Js {\n\
     \x20 console.log(new Map([['k', x => x + 1]]))\n\
     }\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.message().contains("TS7006") || d.message().contains("implicitly has an 'any'")),
    "closure in `new Map` must not be an extern slot (TS7006 not suppressed), got {diagnostics:?}"
  );
}

/// A2: an unannotated extern-callback parameter (typed `Extern` in
/// togi) must not read as TS7006 when the callee package has no types
/// installed, and must keep contextual typing when `.d.ts` is present.
#[test]
fn unannotated_extern_callback_param_without_types_is_silent() {
  let diagnostics = check(
    "import { create } from 'untyped-store'\n\
     export fn f() -> () with Js {\n\
     \x20 create(set => set(1))\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "untyped `create` callback must pass, got {diagnostics:?}"
  );

  // Closures in `if`/`block` branches of an extern argument are
  // still direct extern callback slots (matching inference).
  let diagnostics = check(
    "import { create } from 'untyped-store'\n\
     export fn f(c: Bool) -> () with Js {\n\
     \x20 create(if c { x => x + 1 } else { x => x * 2 })\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "untyped `create(if ...)` callbacks must pass, got {diagnostics:?}"
  );

  let diagnostics = check_tgx_plain(
    "export fn V() -> Jsx with Js {\n\
     \x20 <input onChange={e => console.log(e.target.value)} />\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "untyped JSX onChange must pass, got {diagnostics:?}"
  );
}

#[test]
fn unannotated_extern_callback_param_with_types_keeps_contextual_typing() {
  let dts = "export declare function onClick(cb: (e: { x: number }) => void): void;\n";
  let source = "import { onClick } from 'libpkg'\n\
                export fn f() -> () with Js {\n\
                \x20 onClick(e => console.log(e.missing))\n\
                }\n";
  let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostics[0].message().contains("TS2339"),
    "expected TS2339, got {}",
    diagnostics[0].message()
  );
}

/// A1 (friction-r7): a `-> ()` tail discards its trailing value
/// (S5), so an extern-typed tail/branch value must not be
/// boundary-checked against `void` — while errors *inside* the
/// discarded expression still report.
#[test]
fn unit_tail_discards_extern_value() {
  for source in [
    // Direct tail.
    "export fn s() -> () with Js { document.createTextNode('x') }\n",
    // `if` branch tail.
    "export fn s2(flag: Bool) -> () with Js { if flag { document.createTextNode('x') } }\n",
    // Promise-valued tail.
    "export fn s3() -> () with Js { Promise.resolve().then(() => 1) }\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.is_empty(),
      "discarded `()` tail must pass: {source} got {diagnostics:?}"
    );
  }

  // Negative control: a wrong-typed argument inside the discarded
  // tail still reports.
  let source = "export fn s() -> () with Js { document.createTextNode(123) }\n";
  let diagnostics = check(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostics[0].message().contains("TS2345"),
    "expected TS2345 for the bad argument, got {}",
    diagnostics[0].message()
  );

  // Negative control: a nonexistent member in the discarded tail
  // still reports.
  let source = "export fn s() -> () with Js { document.nonExistent() }\n";
  let diagnostics = check(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert!(
    diagnostics[0].message().contains("TS2339"),
    "expected TS2339 for the missing member, got {}",
    diagnostics[0].message()
  );
}

/// A2 (friction-r7): a closure's `return`s target the closure,
/// never the enclosing function's declared return type, in both
/// the walk and emission of compound interactions collected
/// inside the closure.
#[test]
fn closure_returns_do_not_leak_enclosing_return_type() {
  for ret in ["Int", "()"] {
    let source = format!(
      "export fn s() -> {ret} with Js {{\n\
       \x20 console.log({{ port: 3001, f: req => {{\n\
       \x20\x20 if req.url == '/a' {{ return new Response('a') }}\n\
       \x20\x20 return new Response('b')\n\
       \x20 }} }})\n\
       \x20 1\n\
       }}\n"
    );
    // The `-> ()` form discards the `1` tail; the surrounding host
    // bodies are otherwise identical.
    let diagnostics = check(&source);
    assert!(
      diagnostics.is_empty(),
      "closure returns must not check against host `-> {ret}`, got {diagnostics:?}"
    );
  }

  // Negative control: a real return mismatch in the outer
  // function itself still reports.
  let source = "export fn s() -> Int with Js {\n\
                \x20 console.log({ f: req => { return new Response('b') } })\n\
                \x20 return document.createTextNode('x')\n\
                }\n";
  let diagnostics = check(source);
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE);
  assert!(
    diagnostics[0].message().contains("TS2322"),
    "expected TS2322 for the outer return, got {}",
    diagnostics[0].message()
  );
}

/// Round 8 parity: a direct closure child of an untyped `Extern`
/// JSX component is a render-prop extern callback slot even when
/// its parameter is body-pinned (`n => n + 1` pins `n: Int`, so
/// the parameter type is not `Extern`): no TS7006. With real
/// `.d.ts` types installed the same child is still contextually
/// checked (a bad member access reports).
#[test]
fn extern_jsx_child_closure_param_without_types_is_silent() {
  let diagnostics = check_tgx_plain(
    "import { For } from 'solid-js'\n\
     export fn List(xs: Array<Int>) -> Jsx = <For each={xs}>{n => n + 1}</For>\n",
  );
  assert!(
    diagnostics.is_empty(),
    "untyped <For> render-prop child must pass, got {diagnostics:?}"
  );

  let diagnostics = check_tgx(
    "import { For } from './external.js'\n\
     export fn List(xs: Array<String>) -> Jsx = <For each={xs}>{s => <span>{s.missing}</span>}</For>\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.message().contains("TS2339")),
    "typed <For> child must still be contextually checked, got {diagnostics:?}"
  );
}

/// Runs the shadow check in a temp root carrying a fake
/// `@types/bun` declaring `Bun.file(path: string)`.
fn check_with_bun_types(source: &str) -> Vec<togi_db::Diagnostic> {
  static COUNTER: AtomicU32 = AtomicU32::new(0);
  let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
  let root = std::env::temp_dir().join(format!(
    "togi-dts-extern-bun-test-{}-{unique}",
    std::process::id()
  ));
  let _ = std::fs::remove_dir_all(&root);
  let types_dir = root.join("node_modules/@types/bun");
  std::fs::create_dir_all(&types_dir).expect("create @types/bun dir");
  std::fs::write(
    types_dir.join("index.d.ts"),
    "declare global {\n\
       const Bun: { file(path: string): { readonly size: number } };\n\
     }\n\
     export {};\n",
  )
  .expect("write @types/bun");
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = check_module_externs(&db, package, file, &root);
  let _ = std::fs::remove_dir_all(&root);
  diagnostics
}

/// Bare `Bun`/`Deno` globals (accepted via `JS_GLOBALS`) must not
/// fail shadow TS with TS2868/TS2304 when `@types/bun` is absent;
/// when it is installed the real types are checked instead of the
/// fallback `any`.
#[test]
fn bare_bun_and_deno_without_types_are_silent() {
  for source in [
    "export fn f() -> () with Js {\n\
     \x20 Bun.file('a.txt')\n\
     }\n",
    "export fn f() -> () with Js {\n\
     \x20 Bun.serve({ fetch: req => new Response('ok') })\n\
     }\n",
    "export fn f() -> () with Js {\n\
     \x20 Deno.serve(req => new Response('ok'))\n\
     }\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics.is_empty(),
      "bare runtime global without @types must pass: {source} got {diagnostics:?}"
    );
  }
}

#[test]
fn bare_bun_with_types_installed_uses_real_types() {
  let diagnostics = check_with_bun_types(
    "export fn f() -> () with Js {\n\
     \x20 Bun.file('a.txt')\n\
     }\n",
  );
  assert!(
    diagnostics.is_empty(),
    "well-typed `Bun.file` must pass, got {diagnostics:?}"
  );

  let diagnostics = check_with_bun_types(
    "export fn f() -> () with Js {\n\
     \x20 Bun.file(123)\n\
     }\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.message().contains("TS2345")),
    "real `@types/bun` must check the argument, got {diagnostics:?}"
  );

  let diagnostics = check_with_bun_types(
    "export fn f() -> () with Js {\n\
     \x20 Bun.missing()\n\
     }\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.message().contains("TS2339")),
    "real `@types/bun` must reject unknown members, got {diagnostics:?}"
  );
}

#[test]
fn bare_bun_with_custom_type_roots_uses_real_types() {
  let bun_dts = "declare namespace Bun {\n  function file(path: string): { size: number };\n}\n";
  for tsconfig in [
    r#"{"compilerOptions":{"typeRoots":["./types"],"types":["bun"]}}"#,
    r#"{"compilerOptions":{"typeRoots":["./types"]}}"#,
  ] {
    let diagnostics = check_in_root("export fn f() -> () with Js {\n  Bun.file(123)\n}\n", &[
      ("tsconfig.json", tsconfig),
      ("types/bun/index.d.ts", bun_dts),
    ]);
    assert!(
      diagnostics.iter().any(|d| d.message().contains("TS2345")),
      "custom typeRoots must load real Bun types for {tsconfig}, got {diagnostics:?}"
    );
  }
}

#[test]
fn bare_bun_with_mismatched_types_or_empty_types_falls_back_cleanly() {
  let bun_dts = "declare namespace Bun {\n  function file(path: string): { size: number };\n}\n";
  // Only `node_modules/bun-types` installed, but tsconfig names `"bun"` (does not resolve).
  let diagnostics = check_in_root(
    "export fn f() -> () with Js {\n  Bun.file('a.txt')\n}\n",
    &[
      ("tsconfig.json", r#"{"compilerOptions":{"types":["bun"]}}"#),
      ("node_modules/bun-types/index.d.ts", bun_dts),
    ],
  );
  assert!(
    diagnostics.is_empty(),
    "unresolvable `types: [\"bun\"]` with only `bun-types` must fall back cleanly, got {diagnostics:?}"
  );

  // Explicit `types: []` disables `@types/bun` loading, so fallback must apply.
  let diagnostics = check_in_root(
    "export fn f() -> () with Js {\n  Bun.file('a.txt')\n}\n",
    &[
      ("tsconfig.json", r#"{"compilerOptions":{"types":[]}}"#),
      ("node_modules/@types/bun/index.d.ts", bun_dts),
    ],
  );
  assert!(
    diagnostics.is_empty(),
    "`types: []` must fall back cleanly, got {diagnostics:?}"
  );

  // Custom `typeRoots` prevents `node_modules/bun-types` from resolving
  // `types: ["bun-types"]`, so fallback must apply instead of TS2868.
  let diagnostics = check_in_root(
    "export fn f() -> () with Js {\n  Bun.file('a.txt')\n}\n",
    &[
      (
        "tsconfig.json",
        r#"{"compilerOptions":{"typeRoots":["./types"],"types":["bun-types"]}}"#,
      ),
      ("node_modules/bun-types/index.d.ts", bun_dts),
    ],
  );
  assert!(
    diagnostics.is_empty(),
    "custom `typeRoots` with only `node_modules/bun-types` must fall back cleanly, got {diagnostics:?}"
  );
}

#[test]
fn map_new_tuple_entry_extern_number_reports() {
  // `Map::new([('a', num())])` against `Map<String, Int>`: the tuple
  // entry decomposes against `(String, Int)`, so the extern
  // `number` value reports `togi/extern-type-error` exactly like
  // `Set::new([num()])` against `Set<Int>`.
  let dts = "export declare function num(): number;\n";
  for source in [
    "import { num } from 'libpkg'\n\
     export fn f() -> Map<String, Int> with Js = Map::new([('a', num())])\n",
    "import { num } from 'libpkg'\n\
     export fn f() -> Set<Int> with Js = Set::new([num()])\n",
  ] {
    let diagnostics = check_with_libpkg_dts(source, false, dts, &[]);
    assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
    assert_eq!(diagnostics[0].code(), EXTERN_TYPE_ERROR_CODE, "{source}");
  }
  // An integer literal entry passes.
  let diagnostics = check_with_libpkg_dts(
    "import { num } from 'libpkg'\n\
     export fn f() -> Map<String, Int> with Js = Map::new([('a', 1)])\n",
    false,
    dts,
    &[],
  );
  assert!(
    diagnostics.is_empty(),
    "integer entry must pass, got {diagnostics:?}"
  );
}
