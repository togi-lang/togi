//! Ticket 04: the nine `Array` higher-order methods accept closures
//! that perform `Async` and/or `ctl` effects. Plain closures keep the
//! native JavaScript method (snapshotted byte-identical by the run
//! fixtures); effectful ones lower to an inline loop in the enclosing
//! convention. Every case compiles, runs on Node, and asserts the
//! exact stdout derived by reasoning from JavaScript's own method
//! semantics (length read once, elements read at their turn, the
//! callback receiving `(element, index, array)` as far as it declares
//! parameters, short-circuiting stopping early).

mod common;

use std::{env, fs, path::PathBuf, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn node_path() -> PathBuf {
  if let Some(paths) = env::var_os("PATH") {
    for dir in env::split_paths(&paths) {
      let candidate = dir.join("node");
      if candidate.is_file() {
        return candidate;
      }
    }
  }
  panic!("node is not on PATH: install Node.js or run through the nix dev shell (`nix develop`)");
}

fn diagnostics_of(case: &str, source: &str) -> Vec<togi_db::Diagnostic> {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let mut diagnostics = togi_types::module_diagnostics(&db, package, file);
  diagnostics.extend(togi_codegen::effect_codegen_diagnostics(&db, package, file));
  let _ = case;
  diagnostics
}

fn compile_and_run(case: &str, source: &str) -> (String, String) {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "{case} must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| format!("{}: {}", d.code(), d.message()))
      .collect::<Vec<_>>()
      .join("\n")
  );
  let emitted = togi_codegen::emit_js(&db, package, file);
  let code = emitted
    .code
    .unwrap_or_else(|| panic!("{case} must emit code"));
  let source_map = emitted.source_map.expect("emission includes a source map");

  let dir = env::temp_dir().join(format!("togi-array-hom-{case}-{}", std::process::id()));
  fs::create_dir_all(&dir).unwrap();
  common::link_std(&dir);
  fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").unwrap();
  let js_path = dir.join("main.js");
  fs::write(&js_path, &code).unwrap();
  fs::write(dir.join("main.js.map"), &source_map).unwrap();
  let output = Command::new(node_path()).arg(&js_path).output().unwrap();
  assert!(
    output.status.success(),
    "{case}: node must run the emitted JavaScript, stderr:\n{}",
    String::from_utf8_lossy(&output.stderr)
  );
  (
    code,
    String::from_utf8(output.stdout).expect("node stdout is UTF-8"),
  )
}

fn run(case: &str, source: &str, expected: &str) {
  let (_code, stdout) = compile_and_run(case, source);
  assert_eq!(stdout, expected, "{case}");
}

fn reject(case: &str, source: &str, needle: &str) {
  let diagnostics = diagnostics_of(case, source);
  let rendered = diagnostics
    .iter()
    .map(|d| format!("{}: {}", d.code(), d.message()))
    .collect::<Vec<_>>()
    .join("\n");
  assert!(
    rendered.contains(needle),
    "{case} must be rejected containing {needle:?}, got:\n{rendered}"
  );
}

const DELAYED: &str =
  "fn delayed(v: Int) = new Promise(resolve => { setTimeout(() => resolve(v), 1) })\n";
const ASK: &str = "effect Ask { ctl ask() -> Int }\n";
const RAISE: &str = "effect Raise { ctl raise(msg: String) -> Never }\n";

#[test]
fn async_map_filter_foreach() {
  run(
    "async-map",
    &format!(
      "{DELAYED}console.log(JSON.stringify([1, 2, 3].map(i => delayed(i * 2).await).await))\n"
    ),
    "[2,4,6]\n",
  );
  run(
    "async-filter",
    &format!(
      "{DELAYED}console.log(JSON.stringify([1, 2, 3, 4].filter(i => delayed(if i % 2 == 0 {{ 1 }} else {{ 0 }}).await == 1).await))\n"
    ),
    "[2,4]\n",
  );
  run(
    "async-forEach",
    &format!("{DELAYED}[1, 2, 3].forEach(i => {{ console.log(delayed(i).await) }}).await\n"),
    "1\n2\n3\n",
  );
}

#[test]
fn async_find_family() {
  run(
    "async-find",
    &format!(
      "{DELAYED}console.log([5, 12, 8].find(i => delayed(if i > 10 {{ 1 }} else {{ 0 }}).await == 1).await.unwrapOr(-1))\n"
    ),
    "12\n",
  );
  run(
    "async-findIndex",
    &format!(
      "{DELAYED}console.log([30, 1, 4, 12].findIndex(i => delayed(if i > 10 {{ 1 }} else {{ 0 }}).await == 1).await)\n"
    ),
    "0\n",
  );
  run(
    "async-some-early-stop",
    &format!(
      "{DELAYED}console.log([1, 5, 2, 9].some(i => {{\n  console.log(`some ${{i}}`)\n  delayed(if i > 3 {{ 1 }} else {{ 0 }}).await == 1\n}}).await)\n"
    ),
    "some 1\nsome 5\ntrue\n",
  );
  run(
    "async-every-early-stop",
    &format!(
      "{DELAYED}console.log([1, 5, 2, 9].every(i => {{\n  console.log(`every ${{i}}`)\n  delayed(if i < 3 {{ 1 }} else {{ 0 }}).await == 1\n}}).await)\n"
    ),
    "every 1\nevery 5\nfalse\n",
  );
}

#[test]
fn async_flatmap_reduce() {
  run(
    "async-flatMap",
    &format!(
      "{DELAYED}console.log(JSON.stringify([1, 2].flatMap(i => {{\n  let v = delayed(i).await\n  [v, v * 10]\n}}).await))\n"
    ),
    "[1,10,2,20]\n",
  );
  run(
    "async-reduce-seed",
    &format!("{DELAYED}console.log([1, 2, 3].reduce((a, b) => delayed(a + b).await, 100).await)\n"),
    "106\n",
  );
  run(
    "async-reduce-no-seed",
    &format!("{DELAYED}console.log([10, 1, 2].reduce((a, b) => delayed(a + b).await).await)\n"),
    "13\n",
  );
  run(
    "async-reduce-empty-throws",
    &format!(
      "{DELAYED}let xs: Array<Int> = []\nlet r: Result<Int, Unknown> = xs.reduce((a, b) => delayed(a + b).await).await.try\nconsole.log(r.ok)\n"
    ),
    "false\n",
  );
}

#[test]
fn async_callback_shapes() {
  // (element, index, array) as far as declared.
  run(
    "async-index-array-params",
    &format!(
      "{DELAYED}let xs = ['a', 'b', 'c']\nconsole.log(JSON.stringify(xs.map((x, i, arr) => {{\n  let v = delayed(i).await\n  `${{x}}${{v}}:${{arr.length}}`\n}}).await))\n"
    ),
    "[\"a0:3\",\"b1:3\",\"c2:3\"]\n",
  );
  // A named Async function as the callback.
  run(
    "async-named-load",
    &format!(
      "{DELAYED}fn load(n: Int) -> Int with Async + Js = delayed(n * 10).await\nconsole.log(JSON.stringify([1, 2].map(load).await))\n"
    ),
    "[10,20]\n",
  );
  // `return` inside the closure returns from the closure.
  run(
    "async-return-in-closure",
    &format!(
      "{DELAYED}console.log(JSON.stringify([1, 2, 3].map(i => {{\n  if i > 1 {{\n    return delayed(i * 100).await\n  }}\n  i\n}}).await))\n"
    ),
    "[1,200,300]\n",
  );
  // `?` inside the closure short-circuits the closure.
  run(
    "async-propagate-in-closure",
    &format!(
      "{DELAYED}console.log(JSON.stringify([1, 2, 3].map(i => {{\n  let v = if i > 1 {{ Some(delayed(i * 10).await) }} else {{ None }}\n  Some(v? + 1)\n}}).await))\n"
    ),
    "[null,21,31]\n",
  );
  // Empty array: no callback runs, native results.
  run(
    "async-empty",
    &format!(
      "{DELAYED}let xs: Array<Int> = []\nconsole.log(JSON.stringify(xs.map(i => delayed(i).await).await))\nconsole.log(xs.some(i => delayed(i).await == 1).await)\nconsole.log(xs.every(i => delayed(i).await == 1).await)\nconsole.log(xs.find(i => delayed(i).await == 1).await.unwrapOr(-1))\n"
    ),
    "[]\nfalse\ntrue\n-1\n",
  );
}

#[test]
fn async_composition() {
  // A method chain: the awaited map feeds a plain filter.
  run(
    "async-chain",
    &format!(
      "{DELAYED}fn dbl(n: Int) -> Int with Async + Js = delayed(n * 2).await\nfn big(n: Int) -> Bool = n > 4\nconsole.log(JSON.stringify([1, 2, 3, 4].map(dbl).await.filter(big)))\n"
    ),
    "[6,8]\n",
  );
  // Nested effectful maps.
  run(
    "async-nested",
    &format!(
      "{DELAYED}console.log(JSON.stringify([1, 2].map(i => [10, 20].map(j => delayed(i + j).await).await).await))\n"
    ),
    "[[11,21],[12,22]]\n",
  );
  // A pipe feeding the map.
  run(
    "async-pipe",
    &format!(
      "{DELAYED}let xs = [1, 2, 3]\nconsole.log(JSON.stringify((xs |> v => v.map(i => delayed(i * 20).await).await).await))\n"
    ),
    "[20,40,60]\n",
  );
  // The receiver expression evaluates once, in place, before the loop.
  run(
    "async-receiver-once",
    &format!(
      "{DELAYED}fn getXs() {{\n  console.log('getXs')\n  [1, 2]\n}}\nconsole.log(JSON.stringify(getXs().map(i => delayed(i).await).await))\n"
    ),
    "getXs\n[1,2]\n",
  );
  // The array mutated through a Ref during the loop: the receiver
  // temporary and its hoisted length are unaffected.
  run(
    "async-mutated-via-ref",
    &format!(
      "{DELAYED}let r = Ref::new([1, 2, 3])\nconsole.log(JSON.stringify(r.get().map(x => {{\n  r.update(a => [...a, 99])\n  delayed(x).await\n}}).await))\nconsole.log(JSON.stringify(r.get()))\n"
    ),
    "[1,2,3]\n[1,2,3,99,99,99]\n",
  );
  // The array mutated through the callback's `mut arr` copy.
  run(
    "async-mutated-via-param",
    &format!(
      "{DELAYED}let xs = [1, 2, 3]\nconsole.log(JSON.stringify(xs.map((x, i, mut arr) => {{\n  if i == 0 {{ arr.push(99) }}\n  if i == 1 {{ arr[2] = 30 }}\n  delayed(x).await\n}}).await))\nconsole.log(JSON.stringify(xs))\n"
    ),
    "[1,2,3]\n[1,2,3]\n",
  );
  // A literal-spread callback loops exactly like the positional form.
  run(
    "async-literal-spread",
    &format!(
      "{DELAYED}console.log(JSON.stringify([1, 2].map(...[i => delayed(i * 3).await]).await))\n"
    ),
    "[3,6]\n",
  );
  // A handle inside an async closure.
  run(
    "async-handle-inside",
    &format!(
      "{DELAYED}{ASK}console.log(JSON.stringify([1, 2].map(i => {{\n  let v = delayed(i).await\n  handle (v + ask()) {{ ask() => resume(100) }}\n}}).await))\n"
    ),
    "[101,102]\n",
  );
}

#[test]
fn ctl_methods() {
  run(
    "ctl-map-resume",
    &format!(
      "{ASK}console.log(JSON.stringify(handle [1, 2].map(n => n + ask()) {{ ask() => resume(10) }}))\n"
    ),
    "[11,12]\n",
  );
  run(
    "ctl-filter",
    &format!(
      "{ASK}console.log(JSON.stringify(handle [1, 2, 3].filter(n => ask() + n > 12) {{ ask() => resume(10) }}))\n"
    ),
    "[3]\n",
  );
  run(
    "ctl-forEach",
    &format!(
      "{ASK}handle [1, 2].forEach(n => console.log(n + ask())) {{ ask() => resume(100) }}\n"
    ),
    "101\n102\n",
  );
  run(
    "ctl-find",
    &format!(
      "{ASK}console.log(handle [1, 5, 2].find(n => {{\n  console.log(`find ${{n}}`)\n  ask() == n\n}}).unwrapOr(-1) {{ ask() => resume(5) }})\n"
    ),
    "find 1\nfind 5\n5\n",
  );
  run(
    "ctl-findIndex",
    &format!(
      "{ASK}console.log(handle [9, 8].findIndex(n => {{\n  console.log(`idx ${{n}}`)\n  ask() == n\n}}) {{ ask() => resume(9) }})\n"
    ),
    "idx 9\n0\n",
  );
  run(
    "ctl-some-early-stop",
    &format!(
      "{ASK}console.log(handle [1, 5, 2].some(n => {{\n  console.log(`some ${{n}}`)\n  ask() == n\n}}) {{ ask() => resume(5) }})\n"
    ),
    "some 1\nsome 5\ntrue\n",
  );
  run(
    "ctl-every-early-stop",
    &format!(
      "{ASK}console.log(handle [1, 5, 2].every(n => {{\n  console.log(`every ${{n}}`)\n  ask() > n\n}}) {{ ask() => resume(3) }})\n"
    ),
    "every 1\nevery 5\nfalse\n",
  );
  run(
    "ctl-flatMap",
    &format!(
      "{ASK}console.log(JSON.stringify(handle [1, 2].flatMap(n => [n + ask(), n]) {{ ask() => resume(10) }}))\n"
    ),
    "[11,1,12,2]\n",
  );
  run(
    "ctl-reduce-seed",
    &format!(
      "{ASK}console.log(handle [1, 2, 3].reduce((a, b) => a + b + ask(), 0) {{ ask() => resume(1) }})\n"
    ),
    "9\n",
  );
  run(
    "ctl-reduce-no-seed",
    &format!(
      "{ASK}console.log(handle [10, 1, 2].reduce((a, b) => a + b + ask()) {{ ask() => resume(0) }})\n"
    ),
    "13\n",
  );
}

#[test]
fn ctl_abort_and_nested() {
  // Abort mid-map: elements before the raise ran, the rest never do,
  // and the handler's value is the whole call's result.
  run(
    "ctl-map-abort-named",
    &format!(
      "{RAISE}fn parse(n: Int) -> Int with Raise {{\n  if n < 0 {{\n    Raise::raise(`neg ${{n}}`)\n  }} else {{\n    n * 10\n  }}\n}}\nconsole.log(JSON.stringify(handle [1, -2, 3].map(n => {{\n  console.log(`m ${{n}}`)\n  parse(n)\n}}) {{ raise(m) => {{\n  console.log(`caught ${{m}}`)\n  [-1]\n}} }}))\n"
    ),
    "m 1\nm -2\ncaught neg -2\n[-1]\n",
  );
  // A named ctl function directly as the callback.
  run(
    "ctl-map-named-abort",
    &format!(
      "{RAISE}fn check(n: Int) -> Int with Raise {{\n  if n < 0 {{\n    Raise::raise('neg')\n  }} else {{\n    n * 10\n  }}\n}}\nconsole.log(JSON.stringify(handle [1, -2, 3].map(check) {{ raise(_) => [-1] }}))\nconsole.log(JSON.stringify(handle [1, 2].map(check) {{ raise(_) => [-1] }}))\n"
    ),
    "[-1]\n[10,20]\n",
  );
  // Nested ctl maps.
  run(
    "ctl-nested",
    &format!(
      "{ASK}console.log(JSON.stringify(handle [1, 2].map(i => [10, 20].map(j => i + j + ask())) {{ ask() => resume(100) }}))\n"
    ),
    "[[111,121],[112,122]]\n",
  );
  // A handle inside a plain (native-method) closure.
  run(
    "ctl-handle-inside",
    &format!(
      "{ASK}console.log(JSON.stringify([1, 2].map(i => handle (i + ask()) {{ ask() => resume(100) }})))\n"
    ),
    "[101,102]\n",
  );
}

#[test]
fn both_async_and_ctl() {
  run(
    "both-map",
    &format!(
      "{DELAYED}{ASK}console.log(JSON.stringify(handle [1, 2].map(n => delayed(n).await + ask()).await {{ ask() => resume(10) }}))\n"
    ),
    "[11,12]\n",
  );
  run(
    "both-filter",
    &format!(
      "{DELAYED}{ASK}console.log(JSON.stringify(handle [1, 2, 3].filter(n => delayed(ask()).await + n > 12).await {{ ask() => resume(10) }}))\n"
    ),
    "[3]\n",
  );
  run(
    "both-forEach",
    &format!(
      "{DELAYED}{ASK}handle [1, 2].forEach(n => console.log(delayed(n).await + ask())).await {{ ask() => resume(100) }}\n"
    ),
    "101\n102\n",
  );
  run(
    "both-find",
    &format!(
      "{DELAYED}{ASK}console.log((handle [1, 5, 2].find(n => delayed(ask()).await == n).await {{ ask() => resume(5) }}).unwrapOr(-1))\n"
    ),
    "5\n",
  );
  run(
    "both-expr-order",
    &format!(
      "{DELAYED}{ASK}console.log(JSON.stringify(handle [1, 2].map(n => delayed(n).await + ask()).await {{ ask() => resume(10) }}) + '!')\n"
    ),
    "[11,12]!\n",
  );
}

#[test]
fn poly_variants_static() {
  // One effect-polymorphic caller, four instantiations: a loop in
  // every variant (the callback row's effect variable may stand
  // for an `fn` effect, whose evidence the native method cannot pass).
  let source = format!(
    "{DELAYED}{ASK}fn each<e>(xs: Array<Int>, f: fn(Int) -> Int with e) -> Array<Int> with e = xs.map(f)\nfn plusAsk(n: Int) -> Int with Ask = n + ask()\nconsole.log(JSON.stringify(each([1, 2], x => x + 1)))\nconsole.log(JSON.stringify(each([1, 2], x => delayed(x * 10).await).await))\nconsole.log(JSON.stringify(handle each([1, 2], plusAsk) {{ ask() => resume(10) }}))\nconsole.log(JSON.stringify(handle each([1, 2], x => delayed(x).await + ask()).await {{ ask() => resume(10) }}))\n"
  );
  let (code, stdout) = compile_and_run("poly-variants", &source);
  assert_eq!(stdout, "[2,3]\n[10,20]\n[11,12]\n[11,12]\n");
  assert!(
    code.contains("function each(xs, f, $h) {"),
    "the plain variant is a plain function, got:\n{code}"
  );
  for variant in ["each$async", "each$gen", "each$asyncGen"] {
    assert!(
      code.contains(&format!("function* {variant}"))
        || code.contains(&format!("async function {variant}"))
        || code.contains(&format!("async function* {variant}")),
      "variant {variant} must be emitted, got:\n{code}"
    );
  }
  // Every variant loops instead of calling the native method: the
  // callback's row has an effect variable, which may instantiate
  // to an `fn` effect, and the native method cannot pass `$h`.
  let plain_only = code
    .split("async function each$async")
    .next()
    .unwrap_or(&code);
  let plain_variant = &plain_only[plain_only.rfind("function each").unwrap_or(0) ..];
  assert!(
    plain_variant.contains("for (") && !plain_variant.contains(".map("),
    "plain variant must loop, passing $h:\n{plain_variant}"
  );
}

#[test]
fn rejected_shapes() {
  // `xs.map` as a method value, called with an effectful closure:
  // stays an error (the native method would collect promises).
  reject(
    "method-value",
    &format!(
      "{DELAYED}let xs = [1, 2, 3]\nlet m = xs.map\nconsole.log(JSON.stringify(m(i => delayed(i * 2).await).await))\n"
    ),
    "needless-await",
  );
  // `sort` is not one of the nine: its comparator stays JS-handed.
  reject(
    "sort-async",
    &format!(
      "{DELAYED}let mut xs = [3, 1, 2]\nconsole.log(xs.sort((a, b) => delayed(a - b).await).await)\n"
    ),
    "effect-mismatch",
  );
  // `Map`/`Set` `forEach` are not Array methods: effectful callbacks
  // are rejected, never handed to JavaScript.
  reject(
    "map-foreach-async",
    &format!(
      "{DELAYED}let mut m: Map<String, Int> = Map::new()\nm.set('a', 1)\nm.forEach((v, k) => {{ console.log(k, delayed(v).await) }}).await\n"
    ),
    "effect-mismatch",
  );
  // Optional chaining does not exist.
  reject(
    "optional-chain",
    &format!(
      "{DELAYED}let xs: Array<Int> = [1, 2]\nconsole.log(xs?.map(i => delayed(i).await).await)\n"
    ),
    "not optional chaining",
  );
  // `Option.map` is effect-polymorphic too (see
  // `option_result_effects`): an async closure without `.await` is a
  // missing-await error, not a stored promise.
  reject(
    "option-map-async",
    &format!("{DELAYED}console.log(Some(2).map(i => delayed(i * 3).await))\n"),
    "missing-await",
  );
  // `flatMap` returning a non-array is a type error.
  reject(
    "flatmap-nonarray",
    "console.log(JSON.stringify([1, 2].flatMap(i => i)))\n",
    "type-mismatch",
  );
  // An async map without `.await` is a missing-await error.
  reject(
    "missing-await",
    &format!("{DELAYED}console.log(JSON.stringify([1, 2].map(i => delayed(i).await)))\n"),
    "missing-await",
  );
}

#[test]
fn plain_closures_stay_native() {
  // The plain snapshots in the run fixtures pin this byte-for-byte;
  // here directly: no loop temporaries for a plain callback.
  let (code, stdout) = compile_and_run(
    "plain-native",
    "console.log(JSON.stringify([1, 2, 3].map(i => i * 2)))\nconsole.log(JSON.stringify([1, 2, 3].filter(i => i > 1)))\n",
  );
  assert_eq!(stdout, "[2,4,6]\n[2,3]\n");
  assert!(
    code.contains(".map(") && code.contains(".filter("),
    "plain callbacks keep the native methods, got:\n{code}"
  );
}
