//! Built-in bounds end to end (`.scratch/bounds/spec.md` Decision
//! 1, Slice 3): `#[derive(Ord)]` codegen, bound evidence passing
//! for `Eq`/`Ord`/`Hash`/`Inspect`, comparator-free
//! `sort()`/`toSorted()`, and `Inspect` interpolation — compiled JS
//! run under Node.

use std::{env, fs, process::Command};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

fn emit(source: &str) -> String {
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let diagnostics = togi_types::module_diagnostics(&db, package, file);
  assert!(
    diagnostics.is_empty(),
    "source must compile cleanly, got:\n{}",
    diagnostics
      .iter()
      .map(|d| d.render("m.tg", source))
      .collect::<String>()
  );
  togi_codegen::emit_js(&db, package, file)
    .code
    .expect("emission must produce code")
}

fn has_node() -> bool {
  env::var_os("PATH")
    .is_some_and(|paths| env::split_paths(&paths).any(|dir| dir.join("node").is_file()))
}

/// Multi-file variant of `emit` + `run_node`: emits every file to
/// a temp dir (`.tg` -> `.js`) and runs `script` importing the
/// entry module by its `.js` name.
fn run_node_multi(
  name: &str,
  files: &[(&str, &str)],
  entry: &str,
  script: &str,
) -> (String, Vec<(String, String)>) {
  let db = Database::default();
  let sources: Vec<SourceFile> = files
    .iter()
    .map(|(path, source)| {
      SourceFile::new(&db, (*path).to_owned(), (*source).to_owned(), FileKind::Tg)
    })
    .collect();
  let package = Package::new(&db, String::new(), sources.clone());
  let mut emitted: Vec<(String, String)> = Vec::new();
  for file in &sources {
    let path = file.path(&db).to_owned();
    let text = file.text(&db).to_owned();
    let diagnostics = togi_types::module_diagnostics(&db, package, *file);
    assert!(
      diagnostics.is_empty(),
      "{name}: {path} must compile cleanly, got:\n{}",
      diagnostics
        .iter()
        .map(|d| d.render(&path, &text))
        .collect::<String>()
    );
    let code = togi_codegen::emit_js(&db, package, *file)
      .code
      .expect("emission must produce code");
    emitted.push((path, code));
  }
  if !has_node() {
    eprintln!("skipping node {name} test: no node on PATH");
    return (String::new(), emitted);
  }
  let dir = env::temp_dir().join(format!("togi-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  for (path, code) in &emitted {
    let js_name = path.trim_end_matches(".tg").to_owned() + ".js";
    fs::write(dir.join(js_name), code).unwrap();
  }
  fs::write(dir.join("run.mjs"), script).unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  let all_code = emitted
    .iter()
    .map(|(path, code)| format!("--- {path}\n{code}"))
    .collect::<Vec<_>>()
    .join("\n");
  assert!(
    output.status.success(),
    "node {name} test failed (entry {entry}): {stdout}\n{stderr}\n{all_code}"
  );
  (stdout, emitted)
}

fn run_node(name: &str, code: &str, script: &str) -> String {
  let dir = env::temp_dir().join(format!("togi-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{ \"type\": \"module\" }\n").unwrap();
  fs::write(dir.join("m.js"), code).unwrap();
  fs::write(dir.join("run.mjs"), script).unwrap();
  let output = Command::new("node")
    .arg(dir.join("run.mjs"))
    .output()
    .unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
  let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
  assert!(
    output.status.success(),
    "node {name} test failed: {stdout}\n{stderr}\n{code}"
  );
  stdout
}

#[test]
fn eq_bound_contains_on_scalars_structs_and_arrays() {
  if !has_node() {
    eprintln!("skipping node eq-bound test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Eq)]
export struct Point { x: Int, y: Int }

export fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)

export fn hasInt() -> Bool = contains([1, 2, 3], 2) && !contains([1, 2, 3], 9)
export fn hasPoint() -> Bool = contains([Point { x: 1, y: 2 }], Point { x: 1, y: 2 }) && !contains([Point { x: 1, y: 2 }], Point { x: 2, y: 1 })
export fn hasArray() -> Bool = contains([[1], [2]], [2]) && !contains([[1]], [9])
";
  let code = emit(source);
  assert!(
    code.contains("function contains(xs, x, $eq_T)"),
    "bound evidence parameter missing:\n{code}"
  );
  let stdout = run_node(
    "bounds-eq",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.hasInt(), m.hasPoint(), m.hasArray());\n",
  );
  assert_eq!(stdout.trim(), "true true true", "{stdout}\n{code}");
}

#[test]
fn ord_bound_max_on_scalars_structs_and_enums() {
  if !has_node() {
    eprintln!("skipping node ord-bound test: no node on PATH");
    return;
  }
  let source = "\
export fn maxOf<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }

#[derive(Ord)]
export struct Pair { first: Int, second: String }

#[derive(Eq, Ord)]
export enum Colour {
  Red,
  Green(Int),
  Blue { shade: Int },
}

export fn maxInt() -> Int = maxOf(3, 9)
export fn maxString() -> String = maxOf('apple', 'banana')
export fn maxPair() -> String = maxOf(Pair { first: 1, second: 'b' }, Pair { first: 1, second: 'a' }).second
export fn pairCmp() -> Int = Pair::cmp(Pair { first: 1, second: 'a' }, Pair { first: 1, second: 'b' })
export fn colourOrder() -> Bool = Colour::Red < Colour::Green(0) && Colour::Green(99) < Colour::Blue { shade: 0 } && Colour::Green(1) < Colour::Green(2) && !(Colour::Blue { shade: 1 } < Colour::Blue { shade: 0 })
export fn maxColour() -> Bool = maxOf(Colour::Green(5), Colour::Red) == Colour::Green(5)
";
  let code = emit(source);
  assert!(
    code.contains("function Pair$cmp(a, b)") && code.contains("function Colour$cmp(a, b)"),
    "derived $cmp helpers missing:\n{code}"
  );
  let stdout = run_node(
    "bounds-ord",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.maxInt(), m.maxString(), m.maxPair(), m.pairCmp());\n\
     console.log(m.colourOrder(), m.maxColour());\n",
  );
  assert_eq!(
    stdout.trim(),
    "9 banana b -1\ntrue true",
    "{stdout}\n{code}"
  );
}

#[test]
fn sort_without_comparator_uses_ord() {
  if !has_node() {
    eprintln!("skipping node sort test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Ord)]
export struct Rank { score: Int, name: String }

export fn sortedInts() -> Array<Int> {
  let mut xs = [10, 9, 1]
  xs.sort()
  xs
}
export fn sortedIntsCopy() -> Array<Int> = [10, 9, 1].toSorted()
export fn sortedNames() -> Array<String> = ['pear', 'apple', 'fig'].toSorted()
export fn sortedRanks() -> Array<String> = [Rank { score: 2, name: 'b' }, Rank { score: 1, name: 'z' }, Rank { score: 2, name: 'a' }].toSorted().map(r => r.name)
export fn sorted<T: Ord>(xs: Array<T>) -> Array<T> = xs.toSorted()
export fn sortedGeneric() -> Array<Int> = sorted([3, 1, 2])
export fn sortedArrays() -> Array<Array<Int>> = sorted([[2], [1, 9], [1, 2]])
";
  let code = emit(source);
  // No bare `.sort()` / `.toSorted()` may survive: JavaScript's
  // string sort is the bug this slice replaces.
  assert!(
    !code.contains(".sort()") && !code.contains(".toSorted()"),
    "bare sort survived:\n{code}"
  );
  let stdout = run_node(
    "bounds-sort",
    &code,
    "import * as m from './m.js';\n\
     console.log(JSON.stringify(m.sortedInts()));\n\
     console.log(JSON.stringify(m.sortedIntsCopy()));\n\
     console.log(JSON.stringify(m.sortedNames()));\n\
     console.log(JSON.stringify(m.sortedRanks()));\n\
     console.log(JSON.stringify(m.sortedGeneric()));\n\
     console.log(JSON.stringify(m.sortedArrays()));\n",
  );
  assert_eq!(
    stdout.trim(),
    "[1,9,10]\n[1,9,10]\n[\"apple\",\"fig\",\"pear\"]\n[\"z\",\"a\",\"b\"]\n[1,2,3]\n[[1,2],[1,9],[2]]",
    "{stdout}\n{code}"
  );
}

#[test]
fn sort_numbers_total_orders_nan_last() {
  if !has_node() {
    eprintln!("skipping node sort-numbers test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Ord)]
export struct Measure { value: Number, name: String }

export fn sortedNumbers() -> Array<Number> {
  let mut xs: Array<Number> = [3.5, 0.0 / 0.0, -1.5, 2.0, -0.0, 0.0]
  xs.sort()
  xs
}
export fn sortedNumbersCopy() -> Array<Number> = [3.5, 0.0 / 0.0, -1.5, 2.0, -0.0, 0.0].toSorted()
export fn sortedMeasures() -> Array<String> = [Measure { value: 0.0 / 0.0, name: 'nan' }, Measure { value: -1.5, name: 'neg' }, Measure { value: 2.0, name: 'pos' }].toSorted().map(m => m.name)
export fn measureCmpNan() -> Int = Measure::cmp(Measure { value: 0.0 / 0.0, name: 'a' }, Measure { value: 1.0, name: 'b' })
export fn measureCmpBothNan() -> Int = Measure::cmp(Measure { value: 0.0 / 0.0, name: 'a' }, Measure { value: 0.0 / 0.0, name: 'a' })
";
  let code = emit(source);
  assert!(
    code.contains("Number.isNaN("),
    "number comparator must total-order NaN:\n{code}"
  );
  let stdout = run_node(
    "bounds-sort-numbers",
    &code,
    "import * as m from './m.js';\n\
     const xs = m.sortedNumbers();\n\
     const ys = m.sortedNumbersCopy();\n\
     const ok = (a) => a[0] === -1.5 && Object.is(a[1], -0) && Object.is(a[2], 0) && !Object.is(a[2], -0) && a[3] === 2 && a[4] === 3.5 && Number.isNaN(a[5]);\n\
     console.log(ok(xs), ok(ys));\n\
     console.log(JSON.stringify(m.sortedMeasures()));\n\
     console.log(m.measureCmpNan(), m.measureCmpBothNan());\n",
  );
  assert_eq!(
    stdout.trim(),
    "true true\n[\"neg\",\"pos\",\"nan\"]\n1 0",
    "{stdout}\n{code}"
  );
}

#[test]
fn inspect_interpolation_on_derived_and_generic() {
  if !has_node() {
    eprintln!("skipping node inspect test: no node on PATH");
    return;
  }
  let source = "#[derive(Inspect)]\nexport struct Point { x: Int, y: String }\n\nexport fn showPoint(p: Point) -> String = `p=${p}`\nexport fn show<T: Inspect>(x: T) -> String = `val=${x}`\nexport fn showInt(x: Int) -> String = `n=${x}`\nexport fn showViaGenericInt() -> String = show(42)\nexport fn showViaGenericString() -> String = show('hi')\nexport fn showViaGenericPoint(p: Point) -> String = show(p)\n";
  let code = emit(source);
  assert!(
    code.contains("Point$inspect("),
    "interpolation must call the derived inspect:\n{code}"
  );
  let stdout = run_node(
    "bounds-inspect",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.showPoint({ x: 1, y: 'a' }));\n\
     console.log(m.showViaGenericInt());\n\
     console.log(m.showViaGenericString());\n\
     console.log(m.showViaGenericPoint({ x: 2, y: 'b' }));\n\
     console.log(m.showInt(7));\n",
  );
  assert_eq!(
    stdout.trim(),
    "p=Point { x: 1, y: a }\nval=42\nval=hi\nval=Point { x: 2, y: b }\nn=7",
    "{stdout}\n{code}"
  );
}

#[test]
fn multi_bound_forwarding_and_methods() {
  if !has_node() {
    eprintln!("skipping node multi-bound test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Eq, Ord, Hash)]
export struct Point { x: Int }

export fn both<T: Eq + Ord>(a: T, b: T) -> Bool = a == b || a < b
export fn forward<T: Eq + Ord>(a: T, b: T) -> Bool = both(a, b)
export fn forward2<T: Ord>(a: T, b: T) -> Bool = a <= b

export struct Holder { v: Int }
export fn Holder::has<T: Eq>(self, x: T) -> Bool = [x].some(y => y == x)

export struct Wrap<T: Eq> { v: T }
export fn Wrap<T>::isEq(self, other: T) -> Bool = self.v == other

export fn hashForward<T: Hash>(x: T) -> Bool = hashPass(x)
export fn hashPass<T: Hash>(x: T) -> Bool = true

export fn checkForwardInt() -> Bool = forward(1, 2)
export fn checkForwardPoint() -> Bool = forward(Point { x: 1 }, Point { x: 2 })
export fn checkForward2() -> Bool = forward2(Point { x: 2 }, Point { x: 1 })
export fn checkHolder() -> Bool = Holder { v: 0 }.has(Point { x: 5 })
export fn checkWrapEq() -> Bool = Wrap { v: Point { x: 1 } }.isEq(Point { x: 1 })
export fn checkWrapNe() -> Bool = Wrap { v: Point { x: 1 } }.isEq(Point { x: 2 })
export fn checkHash() -> Bool = hashForward(Point { x: 1 })
export fn run() -> Bool = checkForwardInt() && checkForwardPoint() && !checkForward2() && checkHolder() && checkWrapEq() && !checkWrapNe() && checkHash()
";
  let code = emit(source);
  let stdout = run_node(
    "bounds-forward",
    &code,
    "import * as m from './m.js';\nconsole.log(m.checkForwardInt(), m.checkForwardPoint(), m.checkForward2(), m.checkHolder(), m.checkWrapEq(), m.checkWrapNe(), m.checkHash());\n",
  );
  assert_eq!(
    stdout.trim(),
    "true true false true true false true",
    "{stdout}\n{code}"
  );
}

#[test]
fn generic_derived_ord_compares_through_comparators() {
  if !has_node() {
    eprintln!("skipping node generic-ord test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Ord)]
export struct Wrap<T: Ord> { v: T }

export fn wrapCmp(a: Wrap<String>, b: Wrap<String>) -> Int = Wrap::cmp(a, b)
export fn wrapLess(a: Wrap<Int>, b: Wrap<Int>) -> Bool = a < b
export fn maxWrap() -> Int = maxOf(Wrap { v: 3 }, Wrap { v: 9 }).v
export fn maxOf<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }
";
  let code = emit(source);
  assert!(
    code.contains("function Wrap$cmp(a, b, $ord_T)"),
    "generic $cmp helper missing:\n{code}"
  );
  let stdout = run_node(
    "bounds-generic-ord",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.wrapCmp({ v: 'a' }, { v: 'b' }));\n\
     console.log(m.wrapLess({ v: 1 }, { v: 2 }), m.maxWrap());\n",
  );
  assert_eq!(stdout.trim(), "-1\ntrue 9", "{stdout}\n{code}");
}

#[test]
fn bounded_generic_with_effects_evidence_before_handlers() {
  if !has_node() {
    eprintln!("skipping node bounded-effects test: no node on PATH");
    return;
  }
  let source = "\
effect Ask { fn ask() -> Int }

export fn pick<T: Ord>(a: T, b: T) -> T with Ask = if ask() > 0 { a } else { b }
export fn runPickYes() -> Int = handle pick(3, 9) { ask() => 1 }
export fn runPickNo() -> Int = handle pick(3, 9) { ask() => 0 }

export fn probe<T: Eq>(x: T) -> Bool with Js = [x].some(y => y == x)
export fn probeInt() -> Bool with Js = probe(5)
";
  let code = emit(source);
  assert!(
    code.contains("function pick(a, b, $ord_T, $h)"),
    "bound evidence must precede $h:\n{code}"
  );
  assert!(
    code.contains("function probe(x, $eq_T)"),
    "Js probe signature missing:\n{code}"
  );
  let stdout = run_node(
    "bounds-effects",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.runPickYes(), m.runPickNo());\n\
     console.log(m.probeInt());\n",
  );
  assert_eq!(stdout.trim(), "3 9\ntrue", "{stdout}\n{code}");
}

#[test]
fn option_and_tuple_ordering_evidence() {
  if !has_node() {
    eprintln!("skipping node option-ord test: no node on PATH");
    return;
  }
  // `Option`/`Array`/`Tuple` values satisfy `Ord` through their
  // parts (Slice 2), so they can be sorted and passed to bounded
  // generics even though `<` itself is gated to scalars, bounded
  // parameters and deriving nominals.
  let source = "export fn sortedOpts() -> Array<String> = [Some(2), None, Some(1)].toSorted().map(o => match o { Some(n) => `s${n}`, None => 'none' })\nexport fn sortedPairs() -> Array<Int> = [(1, 9), (1, 2), (0, 5)].toSorted().map(p => match p { (a, b) => a * 10 + b })\n";
  let code = emit(source);
  let stdout = run_node(
    "bounds-collections",
    &code,
    "import * as m from './m.js';\n\
     console.log(JSON.stringify(m.sortedOpts()));\n\
     console.log(JSON.stringify(m.sortedPairs()));\n",
  );
  // `None` (encoded `undefined`) partitions to the front even
  // though JavaScript's sort never calls the comparator with it.
  assert_eq!(
    stdout.trim(),
    "[\"none\",\"s1\",\"s2\"]\n[5,12,19]",
    "{stdout}\n{code}"
  );
}

#[test]
fn all_unit_enum_ord_uses_declaration_order() {
  if !has_node() {
    eprintln!("skipping node all-unit-ord test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Ord)]
export enum Colour {
  Red,
  Blue,
  Green,
}

export fn maxOf<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }
export fn redLessBlue() -> Bool = Colour::Red < Colour::Blue
export fn blueLessRed() -> Bool = Colour::Blue < Colour::Red
export fn ordering() -> Bool = redLessBlue() && !blueLessRed() && Colour::Blue < Colour::Green && Colour::Red < Colour::Green
export fn maxColour() -> Colour = maxOf(Colour::Red, Colour::Blue)
";
  let code = emit(source);
  let stdout = run_node(
    "bounds-all-unit",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.ordering(), m.maxColour());\n",
  );
  assert_eq!(stdout.trim(), "true Blue", "{stdout}\n{code}");
}

#[test]
fn pipe_calls_carry_bound_evidence() {
  if !has_node() {
    eprintln!("skipping node pipe-bounds test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Eq)]
export struct Point { x: Int }

export fn isSelf<T: Eq>(x: T) -> Bool = [x].some(y => y == x)
export fn find<T: Eq>(x: T, xs: Array<T>) -> Bool = xs.some(y => y == x)

export struct Holder { v: Int }
export fn Holder::find<T: Eq>(self, x: T, xs: Array<T>) -> Bool = xs.some(y => y == x)

export fn barePipe() -> Bool = Point { x: 1 } |> isSelf
export fn pipeWithCall() -> Bool = 2 |> find([1, 2, 3])
export fn pipeWithCallMissing() -> Bool = 9 |> find([1, 2, 3])
export fn pipeWithCallPoint() -> Bool = Point { x: 2 } |> find([Point { x: 1 }, Point { x: 2 }])
export fn methodPipe() -> Bool {
  let h = Holder { v: 0 }
  Point { x: 1 } |> h.find([Point { x: 1 }, Point { x: 2 }])
}
export fn methodPipeMissing() -> Bool {
  let h = Holder { v: 0 }
  Point { x: 9 } |> h.find([Point { x: 1 }, Point { x: 2 }])
}
";
  let code = emit(source);
  let stdout = run_node(
    "bounds-pipes",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.barePipe(), m.pipeWithCall(), m.pipeWithCallMissing(), m.pipeWithCallPoint(), m.methodPipe(), m.methodPipeMissing());\n",
  );
  assert_eq!(
    stdout.trim(),
    "true true false true true false",
    "{stdout}\n{code}"
  );
}

#[test]
fn option_sort_partitions_none_first() {
  if !has_node() {
    eprintln!("skipping node option-sort test: no node on PATH");
    return;
  }
  let source = "export fn sortedOptsMut() -> Array<String> {\n  let mut xs = [Some(2), None, Some(1)]\n  xs.sort()\n  xs.map(o => match o { Some(n) => `s${n}`, None => 'none' })\n}\nexport fn sortedOptsCopy() -> Array<String> = [Some(2), None, Some(1)].toSorted().map(o => match o { Some(n) => `s${n}`, None => 'none' })\nexport fn sortedOptsOriginal() -> Array<String> {\n  let xs = [Some(2), None, Some(1)]\n  let ys = xs.toSorted()\n  xs.map(o => match o { Some(n) => `s${n}`, None => 'none' })\n}\n";
  let code = emit(source);
  let stdout = run_node(
    "bounds-option-sort",
    &code,
    "import * as m from './m.js';\n\
     console.log(JSON.stringify(m.sortedOptsMut()));\n\
     console.log(JSON.stringify(m.sortedOptsCopy()));\n\
     console.log(JSON.stringify(m.sortedOptsOriginal()));\n",
  );
  assert_eq!(
    stdout.trim(),
    "[\"none\",\"s1\",\"s2\"]\n[\"none\",\"s1\",\"s2\"]\n[\"s2\",\"none\",\"s1\"]",
    "{stdout}\n{code}"
  );
}

#[test]
fn bounded_function_values_carry_evidence() {
  if !has_node() {
    eprintln!("skipping node fn-values test: no node on PATH");
    return;
  }
  let source = "#[derive(Eq, Ord, Inspect)]\nexport struct Point { x: Int }\n\n#[derive(Ord)]\nexport struct Wrap<T: Ord> { v: T }\n\nexport fn maxOf<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }\nexport fn show<T: Inspect>(x: T) -> String = `val=${x}`\n\nexport fn viaAlias() -> Int {\n  let g: fn(Int, Int) -> Int = maxOf\n  g(3, 9)\n}\nexport fn viaAliasPoint() -> Int {\n  let g: fn(Point, Point) -> Point = maxOf\n  g(Point { x: 1 }, Point { x: 9 }).x\n}\nexport fn mappedShow() -> Array<String> = [1, 2].map(show)\nexport fn mappedShowPoints() -> Array<String> = [Point { x: 1 }].map(show)\nexport fn viaCmpValue() -> Int {\n  let cmp: fn(Wrap<Int>, Wrap<Int>) -> Int = Wrap::cmp\n  cmp(Wrap { v: 1 }, Wrap { v: 2 })\n}\n";
  let code = emit(source);
  let stdout = run_node(
    "bounds-fn-values",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.viaAlias(), m.viaAliasPoint());\n\
     console.log(JSON.stringify(m.mappedShow()));\n\
     console.log(JSON.stringify(m.mappedShowPoints()));\n\
     console.log(m.viaCmpValue());\n",
  );
  assert_eq!(
    stdout.trim(),
    "9 9\n[\"val=1\",\"val=2\"]\n[\"val=Point { x: 1 }\"]\n-1",
    "{stdout}\n{code}"
  );
}

#[test]
fn unrelated_closure_shadowing_keeps_bound_evidence() {
  if !has_node() {
    eprintln!("skipping node shadowing test: no node on PATH");
    return;
  }
  let source = "\
export fn maxOf<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }

export fn shadowedElsewhere() -> Int {
  let f = (maxOf: Int) => maxOf + 1
  maxOf(1, 2) + f(10)
}
export fn shadowedOnly() -> Int {
  let maxOf = 5
  maxOf
}
";
  let code = emit(source);
  let stdout = run_node(
    "bounds-shadowing",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.shadowedElsewhere(), m.shadowedOnly());\n",
  );
  assert_eq!(stdout.trim(), "13 5", "{stdout}\n{code}");
}

#[test]
fn receiver_bounds_evidence_at_definition_and_call_sites() {
  if !has_node() {
    eprintln!("skipping node receiver-bounds test: no node on PATH");
    return;
  }
  let source = "\
export struct Bag<T> { items: Array<T>, v: T }

export fn Bag<T: Inspect>::describe(self) -> String = `${self.items}`
export fn Bag<T: Eq>::contains(self, x: T) -> Bool = self.items.some(y => y == x)
export fn Bag<T: Ord>::isMax(self, other: T) -> Bool = self.v >= other
export fn Bag<T: Hash>::hasV(self, other: T) -> Bool = Set::new([other]).has(self.v)
export fn Bag<T: Eq + Ord>::maxOf(self, other: T) -> T = if self.v < other { other } else { self.v }

export fn runDescribeInts() -> String = Bag { items: [1, 2], v: 0 }.describe()
export fn runDescribeStrings() -> String = Bag { items: ['a'], v: 'x' }.describe()
export fn runAssoc() -> String = Bag::describe(Bag { items: [7], v: 0 })
export fn runContains() -> Bool = Bag { items: [1, 2, 3], v: 0 }.contains(2) && !Bag { items: [1], v: 0 }.contains(9)
export fn runIsMax() -> Bool = Bag { items: [], v: 3 }.isMax(2) && !Bag { items: [], v: 1 }.isMax(2)
export fn runHash() -> Bool = Bag { items: [], v: 2 }.hasV(2) && !Bag { items: [], v: 2 }.hasV(3)
export fn runMaxOf() -> Int = Bag { items: [], v: 3 }.maxOf(9)
";
  let code = emit(source);
  for signature in [
    "function Bag$describe(self, $inspect_T)",
    "function Bag$contains(self, x, $eq_T)",
    "function Bag$isMax(self, other, $ord_T)",
    "function Bag$hasV(self, other, $hash_T)",
    "function Bag$maxOf(self, other, $eq_T, $ord_T)",
  ] {
    assert!(
      code.contains(signature),
      "bound evidence parameter missing ({signature}):\n{code}"
    );
  }
  let stdout = run_node(
    "bounds-receiver",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.runDescribeInts(), m.runDescribeStrings(), m.runAssoc());\n\
     console.log(m.runContains(), m.runIsMax(), m.runHash(), m.runMaxOf());\n",
  );
  assert_eq!(
    stdout.trim(),
    "[1, 2] [a] [7]\ntrue true true 9",
    "{stdout}\n{code}"
  );
}

#[test]
fn cross_module_namespace_call_and_inspect_interpolation() {
  if !has_node() {
    eprintln!("skipping node cross-module test: no node on PATH");
    return;
  }
  let lib = "\
export fn maxOf<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }

#[derive(Inspect)]
struct Secret { x: Int, y: String }

export fn makeSecret() -> Secret = Secret { x: 1, y: 'a' }
";
  let main = "import * as lib from './lib.tg'\nimport { makeSecret } from './lib.tg'\n\nexport fn picked() -> Int = lib.maxOf(1, 2)\nexport fn pickedString() -> String = lib.maxOf('apple', 'banana')\nexport fn showSecret() -> String = `s=${makeSecret()}`\n";
  let (stdout, emitted) = run_node_multi(
    "bounds-cross-module",
    &[("lib.tg", lib), ("main.tg", main)],
    "main.js",
    "import * as m from './main.js';\n\
     console.log(m.picked(), m.pickedString());\n\
     console.log(m.showSecret());\n",
  );
  if has_node() {
    assert_eq!(
      stdout.trim(),
      "2 banana\ns=Secret { x: 1, y: a }",
      "{stdout}\n{emitted:?}"
    );
  }
  let lib_code = emitted
    .iter()
    .find(|(path, _)| path == "lib.tg")
    .map(|(_, code)| code.as_str())
    .expect("lib emitted");
  assert!(
    lib_code.contains("export function Secret$inspect"),
    "private $inspect helper must be exported:\n{lib_code}"
  );
}

#[test]
fn sort_numeric_union_total_orders_nan_last_and_enum_named_inspect_spacing() {
  if !has_node() {
    eprintln!("skipping node union-ord/enum-inspect test: no node on PATH");
    return;
  }
  let source = "\
type MaybeNum = Number | 3

#[derive(Ord, Eq)]
export struct Wrap { value: MaybeNum, tag: String }

#[derive(Inspect)]
export enum Shape {
  Empty,
  Rect { w: Int, h: Int },
}

export fn sortUnion() -> Array<MaybeNum> {
  let mut xs: Array<MaybeNum> = [3.5, 0.0 / 0.0, -1.5, 2.0, 3]
  xs.sort()
  xs
}

export fn sortWraps() -> Array<String> {
  let mut ws = [
    Wrap { value: 0.0 / 0.0, tag: 'nan' },
    Wrap { value: 3, tag: 'three' },
    Wrap { value: -1.5, tag: 'neg' },
  ]
  ws.sort()
  ws.map(w => w.tag)
}

export fn showRect() -> String = `${Shape::Rect { w: 2, h: 3 }}`
";
  let code = emit(source);
  let stdout = run_node(
    "union-ord-and-enum-inspect",
    &code,
    "import * as m from './m.js';\n\
     const u = m.sortUnion();\n\
     console.log(u.slice(0, 4).join(','), Number.isNaN(u[4]));\n\
     console.log(m.sortWraps().join(','));\n\
     console.log(m.showRect());\n",
  );
  assert_eq!(
    stdout.trim(),
    "-1.5,2,3,3.5 true\nneg,three,nan\nRect { w: 2, h: 3 }",
    "{stdout}\n{code}"
  );
}

#[test]
fn unit_and_nested_option_interpolation_decode_cleanly() {
  if !has_node() {
    eprintln!("skipping node unit/nested-option inspect test: no node on PATH");
    return;
  }
  let source = "\
#[derive(Inspect)]
export struct Boxed { v: Option<Option<Int>> }

export fn showUnit() -> String {
  let u: () = ()
  `u=${u}`
}

export fn showNestedNone() -> String {
  let a: Option<Option<Int>> = None
  let b: Option<Option<Int>> = Some(None)
  let c: Option<Option<Int>> = Some(Some(42))
  `${a}|${b}|${c}`
}

export fn showDerivedNested() -> String {
  let b = Boxed { v: Some(None) }
  `${b}`
}
";
  let code = emit(source);
  let stdout = run_node(
    "unit-and-nested-option-inspect",
    &code,
    "import * as m from './m.js';\n\
     console.log(m.showUnit());\n\
     console.log(m.showNestedNone());\n\
     console.log(m.showDerivedNested());\n",
  );
  assert_eq!(
    stdout.trim(),
    "u=()\nNone|None|42\nBoxed { v: None }",
    "{stdout}\n{code}"
  );
}
