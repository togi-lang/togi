use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::{super::dump_types, check};

#[test]
fn iterator_members_return_extern_not_array() {
  // `Array`/`Set` `keys`/`values`/`entries` return JavaScript
  // iterators at runtime, so they must not be typed `Array<…>`
  // (the `Map` precedent): honestly `Extern`.
  let source = "\
let xs = [1, 2]\n\
let ks = xs.keys()\n\
let vs = xs.values()\n\
let es = xs.entries()\n\
let seen: Set<Int> = Set::new()\n\
let sk = seen.keys()\n\
let sv = seen.values()\n\
let se = seen.entries()\n";
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let dump = dump_types(&db, package, file);
  for name in ["ks", "vs", "es", "sk", "sv", "se"] {
    assert!(
      dump.contains(&format!("let {name}: Extern")),
      "{name} must be Extern (a JS iterator), got:\n{dump}"
    );
    assert!(
      !dump.contains(&format!("let {name}: Array")),
      "{name} must not be typed Array, got:\n{dump}"
    );
  }
}

#[test]
fn native_collection_members_type_without_extern() {
  // The expanded `Array`/`String`/`Map`/`Set` member table, the
  // `Map::new()`/`Set::new()` constructors (turbofish included),
  // `new Map()`/`new Set()`, and ranges as values: none of these
  // may leak `Extern` (which would also perform a spurious `Js`).
  let source = r"
fn collections(xs: Array<Int>, words: Array<Array<Int>>, text: String) -> String {
let a = xs.flatMap(x => [x, x])
let b = words.flat()
let c = xs.findIndex(x => x > 2)
let d = xs.findLast(x => x > 2)
let e = xs.reduce((acc, x) => acc + x, 0)
let f = xs.reduceRight((acc, x) => acc + x, 0)
let g = xs.slice(1)
let h = xs.slice()
let i = xs.join()
let j = xs.some(x => x > 0)
let k = xs.every(x => x > 0)
let mut mxs = xs
let l = mxs.sort((p, q) => p - q)
let m = mxs.sort()
let n = xs.toSorted((p, q) => p - q)
let o = xs.concat([9])
let p = xs.includes(2)
let q = xs.indexOf(2)
let r = mxs.reverse()
let s = xs.toReversed()
let t = xs.at(0)
let u = text.replaceAll('a', 'A')
let v = text.replace('a', 'A')
let w = text.trimStart()
let x1 = text.trimEnd()
let x2 = text.repeat(2)
let x3 = text.substring(0, 2)
let x4 = text.slice(1)
let x5 = text.charAt(0)
let x6 = text.charCodeAt(0)
let x7 = text.split(',')
let x8 = text.startsWith('a')
let x9 = text.endsWith('a')
let x10 = text.includes('a')
let x11 = text.indexOf('a')
let x12 = text.toLowerCase()
let x13 = text.toUpperCase()
let x14 = text.padStart(5, '0')
let x15 = text.padEnd(5, '0')
'{a.length} {b.length} {c} {d.unwrapOr(0)} {e} {f} {g.length} {h.length} {i} {j} {k} {l.length} {m.length} {n.length} {o.length} {p} {q} {r.length} {s.length} {t.unwrapOr(0)} {u} {v} {w} {x1} {x2} {x3} {x4} {x5} {x6} {x7.length} {x8} {x9} {x10} {x11} {x12} {x13} {x14} {x15}'
}

fn maps() -> String {
let mut counts: Map<String, Int> = Map::new()
counts.set('a', 1)
let hasA = counts.has('a')
let size1 = counts.size
let gone = counts.delete('a')
counts.clear()
let mut seen: Set<String> = Set::new()
seen.add('x')
let hasX = seen.has('x')
let size2 = seen.size
let gone2 = seen.delete('x')
seen.clear()
let mut turbo: Map<String, Int> = Map::new::<String, Int>()
turbo.set('x', 2)
let mut turboSet: Set<Int> = Set::new::<Int>()
turboSet.add(3)
let mut freshMap = Map::new()
freshMap.set(1, 'one')
let mut freshSet = Set::new()
freshSet.add('y')
`${hasA} ${size1} ${gone} ${counts.size} ${hasX} ${size2} ${gone2} ${seen.size} ${turbo.get('x').unwrapOr(0)} ${turboSet.has(3)} ${freshMap.get(1).unwrapOr('?')} ${freshSet.has('y')}`
}

fn ranges(n: Int) -> Array<Int> {
let asc = 0..n
let inc = (1..=n).filter(x => x % 2 == 0)
let total = asc.reduce((acc, x) => acc + x, 0)
let piped = (0..3) |> xs => xs.map(x => x + total)
if (5..2).length == 0 { piped } else { inc }
}
";
  let diagnostics = check(source);
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
  let db = Database::default();
  let file = SourceFile::new(&db, "m.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let dump = dump_types(&db, package, file);
  assert!(!dump.contains("Extern"), "{dump}");
  assert!(dump.contains("let freshMap: Map<Int, String>"), "{dump}");
  assert!(dump.contains("let asc: Array<Int>"), "{dump}");
  assert!(dump.contains("let l: Array<Int>"), "{dump}");
  assert!(dump.contains("let b: Array<Int>"), "{dump}");
}

#[test]
fn range_value_needs_int_bounds() {
  let diagnostics = check("let r = 'a'..3\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/int-expected")),
    "{diagnostics:?}"
  );
}

#[test]
fn builtin_new_accepts_initial_entries_and_items() {
  // `Map::new(entries)` / `Set::new(items)` with one argument, and
  // the empty forms, all type the native collections.
  for source in [
    "fn f() -> Map<String, Int> = Map::new([('a', 1), ('b', 2)])\n",
    "fn f() -> Set<Int> = Set::new([1, 2, 3])\n",
    "fn f(entries: Array<(String, Int)>) -> Map<String, Int> = Map::new(entries)\n",
    "fn f(items: Array<Int>) -> Set<Int> = Set::new(items)\n",
    "let m: Map<String, Int> = Map::new([('a', 1)])\nlet v = m.get('a').unwrapOr(0)\n",
    "let s: Set<Int> = Set::new([1, 2, 3])\nlet b = s.has(2)\n",
    "fn f() -> Map<String, Int> = Map::new()\n",
    "fn f() -> Set<Int> = Set::new()\n",
    "fn f() -> Map<String, Int> = Map::new::<String, Int>([('a', 1)])\n",
    "fn f() -> Set<Int> = Set::new::<Int>([1, 2])\n",
  ] {
    let diagnostics = check(source);
    assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
  }
  // More than one argument is an error.
  let diagnostics = check("let m = Map::new([('a', 1)], [('b', 2)])\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("expected at most 1 argument, found 2")),
    "{diagnostics:?}"
  );
  // A wrongly-typed argument is an error against the expected type.
  let diagnostics = check("fn f() -> Map<String, Int> = Map::new::<String, Int>([(1, 'a')])\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
  let diagnostics = check("let s = Set::new(1)\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
  // JavaScript `Array<Array<_>>` entry pairs are not accepted by
  // `Map::new`: it strictly requires `Array<(K, V)>` tuple pairs, so
  // binding `1` as a `String` here must error.
  let diagnostics = check("fn f() -> Map<String, String> = Map::new([['a', 1]])\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn builtin_new_entries_check_set_hash_bound() {
  // Generic elements need `Hash`, exactly as with `new Set` /
  // `Set::new()` (asserted in `bounds` for the empty forms).
  let diagnostics = check("fn uniq<T>(xs: Array<T>) -> Set<T> = Set::new(xs)\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("does not satisfy bound `Hash` required by parameter `T` of a `Set`")),
    "{diagnostics:?}"
  );
  let diagnostics = check("fn uniq<T: Hash>(xs: Array<T>) -> Set<T> = Set::new(xs)\n");
  assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn builtin_new_entries_check_reference_keys() {
  // A concrete reference key is rejected, exactly as with
  // `new Map` / `new Set`.
  let diagnostics = check("let s = Set::new([(1, 2)])\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/reference-key")),
    "{diagnostics:?}"
  );
  let diagnostics = check("let m = Map::new([((1, 2), 'a')])\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/reference-key")),
    "{diagnostics:?}"
  );
}

#[test]
fn builtin_new_turbofish_arity_is_checked() {
  let diagnostics = check("let m: Map<String, Int> = Map::new::<String>()\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/type-mismatch") && d.contains("expected 2 type arguments")),
    "{diagnostics:?}"
  );
}
