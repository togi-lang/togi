use super::check;

fn accepts(source: &str) {
  let diagnostics = check(source);
  assert!(diagnostics.is_empty(), "{source:?}: {diagnostics:?}");
}

fn rejects_with(source: &str, needle: &str) {
  let diagnostics = check(source);
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/unsatisfied-bound") && d.contains(needle)),
    "{source:?}: {diagnostics:?}"
  );
}

#[test]
fn eq_bound_admits_equality_on_generic() {
  // `contains<T: Eq>` (the proposal's motivating example).
  accepts(
    "fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)\n\
     fn useIt() -> Bool = contains([1, 2], 2)\n",
  );
  // Unbounded `T` keeps the original error.
  let diagnostics = check("fn contains<T>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("`==` cannot compare values of generic type `T`")),
    "{diagnostics:?}"
  );
}

#[test]
fn ord_bound_admits_ordering_on_generic() {
  accepts(
    "fn maxOf<T: Ord>(a: T, b: T) -> T = if a > b { a } else { b }\n\
     fn useIt() -> Int = maxOf(1, 2)\n",
  );
  let diagnostics = check("fn maxOf<T>(a: T, b: T) -> T = if a > b { a } else { b }\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn call_sites_check_instantiated_bounds() {
  // A struct without the bound, a function type and `Extern` all
  // satisfy none of the bounds.
  rejects_with(
    "struct P { x: Int }\n\
     fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)\n\
     fn useIt(ps: Array<P>, p: P) -> Bool = contains(ps, p)\n",
    "does not satisfy bound `Eq` required by parameter `T` of `contains`",
  );
  rejects_with(
    "fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)\n\
     fn useIt(f: fn(Int) -> Int) -> Bool = contains([f], f)\n",
    "does not satisfy bound `Eq`",
  );
  rejects_with(
    "fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)\n\
     fn useIt() -> Bool = contains::<Extern>([JSON.parse('1')], JSON.parse('2'))\n",
    "does not satisfy bound `Eq`",
  );
  // A deriving struct satisfies the bound, also through a turbofish.
  accepts(
    "#[derive(Eq)]\nstruct P { x: Int }\n\
     fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)\n\
     fn useIt(ps: Array<P>, p: P) -> Bool = contains::<P>(ps, p)\n",
  );
  rejects_with(
    "struct P { x: Int }\n\
     fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)\n\
     fn useIt(ps: Array<P>, p: P) -> Bool = contains::<P>(ps, p)\n",
    "does not satisfy bound `Eq` required by parameter `T` of `contains`",
  );
  // Collections of satisfying types satisfy the bound.
  accepts(
    "fn contains<T: Eq>(xs: Array<T>, x: T) -> Bool = xs.some(y => y == x)\n\
     fn useIt() -> Bool = contains([[1]], [1])\n",
  );
}

#[test]
fn derive_ord_orders_concrete_and_validates_fields() {
  accepts(
    "#[derive(Ord)]\nstruct P { x: Int, y: String }\n\
     fn f(a: P, b: P) -> Bool = a < b && a <= b && b > a && b >= a\n\
     fn g(a: P, b: P) -> Int = P::cmp(a, b)\n",
  );
  // Without the derive, ordering is rejected.
  let diagnostics = check("struct P { x: Int }\nfn f(a: P, b: P) -> Bool = a < b\n");
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
  // A field whose type does not satisfy `Ord` is rejected at the
  // declaration; a field through a bounded parameter is fine.
  let diagnostics = check("struct Q { x: Int }\n#[derive(Ord)]\nstruct P { q: Q }\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/unsupported-derive") && d.contains("derives `Ord`")),
    "{diagnostics:?}"
  );
  accepts("#[derive(Ord)]\nstruct W<T: Ord> { v: T }\n");
  let diagnostics = check("#[derive(Ord)]\nstruct W<T> { v: T }\n");
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/unsupported-derive") && d.contains("derives `Ord`")),
    "{diagnostics:?}"
  );
  accepts(
    "#[derive(Ord)]\nenum E { A, B(Int), C { items: Array<E> } }\n\
     fn f(a: E, b: E) -> Bool = a < b\n",
  );
}

#[test]
fn sort_without_comparator_needs_ord() {
  accepts("fn f(xs: Array<Int>) -> Array<Int> = xs.toSorted()\n");
  accepts(
    "#[derive(Ord)]\nstruct P { x: Int }\n\
     fn f(mut xs: Array<P>) -> Array<P> = xs.sort()\n",
  );
  // With a comparator no bound is needed.
  accepts(
    "struct P { x: Int }\n\
     fn f(mut xs: Array<P>) -> Array<P> = xs.sort((a, b) => a.x - b.x)\n",
  );
  rejects_with(
    "struct P { x: Int }\nfn f(xs: Array<P>) -> Array<P> = xs.toSorted()\n",
    "does not satisfy bound `Ord` required by `toSorted` without a comparator",
  );
  rejects_with(
    "fn f<T>(xs: Array<T>) -> Array<T> = xs.toSorted()\n",
    "does not satisfy bound `Ord` required by `toSorted` without a comparator",
  );
  accepts("fn f<T: Ord>(xs: Array<T>) -> Array<T> = xs.toSorted()\n");
}

#[test]
fn tagged_template_passes_values_without_inspect() {
  // A tagged template hands its interpolations to the tag unchecked:
  // a struct without `Inspect` is fine as a tag argument, both for an
  // extern tag (`sql`, shadow-checked by TS) and a togi function tag
  // whose remaining parameters receive the values.
  accepts(
    "import { sql } from './sql.js'\nstruct P { x: Int }\nfn f(p: P) -> Unknown with Js = sql`v=${p}`\n",
  );
  accepts(
    "struct P { x: Int }\nfn tag(parts: Array<String>, p: P) -> Int = p.x\nfn f(p: P) -> Int = tag`v=${p}`\n",
  );
  // `String.raw` is a pure built-in: no `Js` effect is performed, so a
  // function without a `Js` row accepts it.
  accepts("fn f() -> String = String.raw`\\d+`\n");
  // ...and its result is a `String`, not `Extern`: calling a string
  // member on it performs no `Js` effect either.
  accepts(
    "fn testRaw() -> Bool {\n  let raw = String.raw`line1\\n${42}\\t`\n  return raw.includes('\\n42\\t')\n}\n",
  );
}

#[test]
fn interpolation_needs_inspect() {
  accepts("fn f(x: Int) -> String = `x=${x}`\n");
  accepts("#[derive(Inspect)]\nstruct P { x: Int }\nfn f(p: P) -> String = `p=${p}`\n");
  rejects_with(
    "struct P { x: Int }\nfn f(p: P) -> String = `p=${p}`\n",
    "does not satisfy bound `Inspect` required by string interpolation",
  );
  accepts("fn f<T: Inspect>(x: T) -> String = `${x}`\n");
  rejects_with(
    "fn f<T>(x: T) -> String = `${x}`\n",
    "does not satisfy bound `Inspect` required by string interpolation",
  );
}

#[test]
fn set_in_generic_body_needs_hash() {
  rejects_with(
    "fn uniq<T>(xs: Array<T>) -> Set<T> = Set::new(xs)\n",
    "does not satisfy bound `Hash` required by parameter `T` of a `Set`",
  );
  accepts("fn uniq<T: Hash>(xs: Array<T>) -> Set<T> = Set::new(xs)\n");
  rejects_with(
    "fn f<T>() -> Set<T> = Set::new::<T>()\n",
    "does not satisfy bound `Hash` required by parameter `T` of a `Set`",
  );
  accepts("fn f<T: Hash>() -> Set<T> = Set::new::<T>()\n");
  // Concrete elements keep their existing (non-bound) verdicts.
  accepts("fn f() -> Set<Int> = Set::new([1, 2])\n");
}

#[test]
fn same_named_methods_resolve_their_own_bounds() {
  // `B::same` (unbounded, declared first) must not lend its
  // (missing) bound to `A::same<T: Eq>` inside `A::same`'s body,
  // and a call through `A` must still check `Eq`.
  accepts(
    "struct A { v: Int }\n\
     struct B { v: Int }\n\
     fn B::same<T>(self, x: T) -> Bool = true\n\
     fn A::same<T: Eq>(self, x: T) -> Bool = x == x\n\
     fn f(b: B, p: P) -> Bool = b.same(p)\n\
     struct P { x: Int }\n",
  );
  rejects_with(
    "struct P { x: Int }\n\
     struct A { v: Int }\n\
     struct B { v: Int }\n\
     fn B::same<T>(self, x: T) -> Bool = true\n\
     fn A::same<T: Eq>(self, x: T) -> Bool = x == x\n\
     fn f(a: A, p: P) -> Bool = a.same(p)\n",
    "does not satisfy bound `Eq` required by parameter `T` of `A::same`",
  );
}

#[test]
fn method_calls_check_receiver_type_bounds() {
  rejects_with(
    "struct P { x: Int }\n\
     struct Box<T: Eq> { v: T }\n\
     fn Box<T>::get(self) -> T = self.v\n\
     fn f(b: Box<P>) -> Int = b.get().x\n",
    "does not satisfy bound `Eq` required by parameter `T` of `Box::get`",
  );
  accepts(
    "struct Box<T: Eq> { v: T }\n\
     fn Box<T>::get(self) -> T = self.v\n\
     fn f(b: Box<Int>) -> Int = b.get()\n",
  );
}

#[test]
fn set_new_defers_hash_until_element_settles() {
  rejects_with(
    "fn f<T>() -> Set<T> = Set::new()\n",
    "does not satisfy bound `Hash` required by parameter `T` of a `Set`",
  );
  accepts("fn f<T: Hash>() -> Set<T> = Set::new()\n");
  rejects_with(
    "fn f<T>(t: T) -> Int {\n  let mut s = Set::new()\n  s.add(t)\n  1\n}\n",
    "does not satisfy bound `Hash` required by parameter `T` of a `Set`",
  );
}

#[test]
fn interpolation_defers_inspect_until_type_settles() {
  rejects_with(
    "struct P { x: Int }\nfn f(p: P) -> String {\n  let mut v = None\n  let s = `v=${v}`\n  v = Some(p)\n  s\n}\n",
    "does not satisfy bound `Inspect` required by string interpolation",
  );
  accepts(
    "#[derive(Inspect)]\nstruct P { x: Int }\nfn f(p: P) -> String {\n  let mut v = None\n  let s = `v=${v}`\n  v = Some(p)\n  s\n}\n",
  );
}

#[test]
fn resolved_bound_reports_despite_unresolved_sibling() {
  rejects_with(
    "struct P { x: Int }\n\
     fn both<T: Eq, U: Eq>(a: T, b: U) -> Bool = a == a && b == b\n\
     fn f(x) -> Bool = both(P { x: 1 }, x)\n",
    "`P` does not satisfy bound `Eq` required by parameter `T` of `both`",
  );
}

#[test]
fn handles_and_bool_reject_ord() {
  let ord = "fn ord<T: Ord>(a: T, b: T) -> Bool = a < b\n";
  for (ty, param) in [
    ("Promise<Int>", "p"),
    ("Ref<Int>", "r"),
    ("JsArray<Int>", "xs"),
    ("Bool", "b"),
  ] {
    rejects_with(
      &format!("{ord}fn f({param}: {ty}) -> Bool = ord({param}, {param})\n"),
      "does not satisfy bound `Ord` required by parameter `T` of `ord`",
    );
  }
  accepts("fn ord<T: Ord>(a: T, b: T) -> Bool = a < b\nfn f() -> Bool = ord(1, 2)\n");
  // `Promise`/`Ref`/`JsArray` satisfy no bound at all; `Bool`
  // still satisfies `Eq` (and `Inspect`).
  rejects_with(
    "fn eq<T: Eq>(a: T, b: T) -> Bool = a == b\nfn f(p: Promise<Int>) -> Bool = eq(p, p)\n",
    "does not satisfy bound `Eq` required by parameter `T` of `eq`",
  );
  rejects_with(
    "fn eq<T: Eq>(a: T, b: T) -> Bool = a == b\nfn f(r: Ref<Int>) -> Bool = eq(r, r)\n",
    "does not satisfy bound `Eq` required by parameter `T` of `eq`",
  );
  rejects_with(
    "fn eq<T: Eq>(a: T, b: T) -> Bool = a == b\nfn f(xs: JsArray<Int>) -> Bool = eq(xs, xs)\n",
    "does not satisfy bound `Eq` required by parameter `T` of `eq`",
  );
  accepts("fn f(b: Bool) -> String = `${b}`\n");
  accepts("fn eq<T: Eq>(a: T, b: T) -> Bool = a == b\nfn f() -> Bool = eq(true, false)\n");
}

#[test]
fn receiver_bounds_admit_bounded_operations_inside_the_body() {
  // The bound written on the receiver (`Bag<T: Inspect>`) is in scope
  // for the method body, exactly as a bound on the struct would be.
  accepts(
    "struct Bag<T> { items: Array<T> }\n\
     fn Bag<T: Inspect>::describe(self) -> String = `${self.items}`\n\
     fn f(b: Bag<Int>) -> String = b.describe()\n",
  );
  accepts(
    "struct Bag<T> { items: Array<T> }\n\
     fn Bag<T: Eq>::contains(self, x: T) -> Bool = self.items.some(y => y == x)\n\
     fn f(b: Bag<Int>) -> Bool = b.contains(1)\n",
  );
  // An associated function shares the shape: `Bag<T: Eq>::eqOf`.
  accepts(
    "struct Bag<T> { items: Array<T> }\n\
     fn Bag<T: Eq>::eqOf(a: T, b: T) -> Bool = a == b\n\
     fn f() -> Bool = Bag::eqOf(1, 2)\n",
  );
  // Without the receiver bound the same bodies are rejected.
  let diagnostics = check(
    "struct Bag<T> { items: Array<T> }\n\
     fn Bag<T>::describe(self) -> String = `${self.items}`\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("togi/unsatisfied-bound") && d.contains("`Inspect`")),
    "{diagnostics:?}"
  );
  let diagnostics = check(
    "struct Bag<T> { items: Array<T> }\n\
     fn Bag<T>::contains(self, x: T) -> Bool = self.items.some(y => y == x)\n",
  );
  assert!(
    diagnostics
      .iter()
      .any(|d| d.contains("`==` cannot compare")),
    "{diagnostics:?}"
  );
}

#[test]
fn receiver_method_calls_check_receiver_bounds() {
  // `Bag<Int>` satisfies `Inspect`; a non-deriving payload does not,
  // through both the method-call and the `Bag::describe(bag)` forms.
  accepts(
    "struct Bag<T> { items: Array<T> }\n\
     fn Bag<T: Inspect>::describe(self) -> String = `${self.items}`\n\
     fn f(b: Bag<Int>) -> String = b.describe()\n\
     fn g(b: Bag<Int>) -> String = Bag::describe(b)\n",
  );
  rejects_with(
    "struct Opaque { x: Int }\n\
     struct Bag<T> { items: Array<T> }\n\
     fn Bag<T: Inspect>::describe(self) -> String = `${self.items}`\n\
     fn f(b: Bag<Opaque>) -> String = b.describe()\n",
    "does not satisfy bound `Inspect` required by parameter `T` of `Bag::describe`",
  );
  rejects_with(
    "struct Opaque { x: Int }\n\
     struct Bag<T> { items: Array<T> }\n\
     fn Bag<T: Inspect>::describe(self) -> String = `${self.items}`\n\
     fn f(b: Bag<Opaque>) -> String = Bag::describe(b)\n",
    "does not satisfy bound `Inspect` required by parameter `T` of `Bag::describe`",
  );
}

#[test]
fn receiver_bounds_merge_with_declared_bounds() {
  // The struct declares `Eq`; the receiver adds (and repeats) `Ord`:
  // the method body may use both, and call sites must satisfy both.
  accepts(
    "struct Bag<T: Eq> { v: T }\n\
     fn Bag<T: Eq + Ord>::max(self, other: T) -> T = if self.v < other { other } else { self.v }\n\
     fn f(b: Bag<Int>) -> Int = b.max(2)\n",
  );
  rejects_with(
    "#[derive(Eq)]\nstruct E { x: Int }\n\
     struct Bag<T: Eq> { v: T }\n\
     fn Bag<T: Eq + Ord>::max(self, other: T) -> T = if self.v < other { other } else { self.v }\n\
     fn f(b: Bag<E>, e: E) -> E = b.max(e)\n",
    "does not satisfy bound `Ord` required by parameter `T` of `Bag::max`",
  );
  // A second, unbounded method on the same type does not inherit the
  // first method's receiver bound inside its own body.
  let diagnostics = check(
    "struct Bag<T> { v: T }\n\
     fn Bag<T: Ord>::max(self, other: T) -> T = if self.v < other { other } else { self.v }\n\
     fn Bag<T>::alsoMax(self, other: T) -> T = if self.v < other { other } else { self.v }\n",
  );
  assert!(
    diagnostics.iter().any(|d| d.contains("togi/type-mismatch")),
    "{diagnostics:?}"
  );
}

#[test]
fn method_calls_check_their_own_bounds() {
  accepts(
    "struct Box<T> { v: T }\n\
     fn Box<T>::hasEq<U: Eq>(self, other: U) -> Bool = other == other\n\
     fn f(b: Box<Int>) -> Bool = b.hasEq(1)\n",
  );
  rejects_with(
    "struct P { x: Int }\n\
     struct Box<T> { v: T }\n\
     fn Box<T>::hasEq<U: Eq>(self, other: U) -> Bool = other == other\n\
     fn f(b: Box<Int>, p: P) -> Bool = b.hasEq(p)\n",
    "does not satisfy bound `Eq` required by parameter `U` of `Box::hasEq`",
  );
}

#[test]
fn method_generic_cannot_shadow_receiver_type_parameter() {
  // The method's own `<T>` would shadow `Bag`'s `<T>` and collapse
  // their bound evidence by name; bounds belong on the receiver.
  for source in [
    "struct Bag<T> { v: T }\n\
     fn Bag<T: Eq>::same<T: Eq>(a: T, b: T) -> Bool = a == b\n",
    "struct Bag<T> { v: T }\n\
     fn Bag<T>::describe<T: Inspect>(self) -> String = 'x'\n",
  ] {
    let diagnostics = check(source);
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("togi/invalid-method-receiver")
          && d.contains("generic parameter `T` is already declared on receiver type `Bag`")
          && d.contains("put bounds on the receiver instead")
          && d.contains("fn Bag<T: ...>::")),
      "{source:?}: {diagnostics:?}"
    );
  }
}

#[test]
fn receiver_bounds_only_target_matching_type_parameters() {
  // A bound written on a concrete receiver argument — an imported
  // name, `Ref`, or a JS global — never attaches to `Bag`'s `T`:
  // `x == x` inside the body stays unbounded, and no `Eq` is
  // demanded of a payload at call sites.
  for concrete in ["Opaque", "Ref", "Date"] {
    let diagnostics = check(&format!(
      "struct Bag<T> {{ v: T }}\n\
       fn Bag<{concrete}: Eq>::same(self, x: T) -> Bool = x == x\n"
    ));
    assert!(
      diagnostics
        .iter()
        .any(|d| d.contains("`==` cannot compare values of generic type `T`")),
      "{concrete}: {diagnostics:?}"
    );
    let diagnostics = check(&format!(
      "struct P {{ x: Int }}\n\
       struct Bag<T> {{ v: T }}\n\
       fn Bag<{concrete}: Eq>::same(self, x: T) -> Bool = true\n\
       fn f(b: Bag<P>, p: P) -> Bool = b.same(p)\n"
    ));
    assert!(
      !diagnostics
        .iter()
        .any(|d| d.contains("togi/unsatisfied-bound")
          && d.contains("required by parameter `T`")
          && d.contains("`Eq`")),
      "{concrete}: {diagnostics:?}"
    );
  }
  // Swapped receiver parameter names target nothing either: call
  // sites instantiate receiver parameters positionally, so `B: Eq`
  // at position 0 must not bind `$eq_B` to the `A` field.
  let diagnostics = check(
    "struct P { x: Int }\n\
     struct Pair<A, B> { a: A, b: B }\n\
     fn Pair<B: Eq, A: Ord>::f(self) -> Bool = true\n\
     fn g(p: Pair<P, P>) -> Bool = p.f()\n",
  );
  assert!(
    !diagnostics
      .iter()
      .any(|d| d.contains("togi/unsatisfied-bound")),
    "{diagnostics:?}"
  );
}

#[test]
fn union_ord_and_inspect_bounds_reject_heterogeneous_or_nominal_unions() {
  // Heterogeneous (`Int | String`) and nominal (`P | Int`) unions have
  // no cross-variant total order or runtime `$inspect` dispatch.
  rejects_with(
    "#[derive(Ord, Inspect)]\n\
     struct P { x: Int }\n\
     fn f(xs: Array<P | Int>) -> Array<P | Int> = xs.toSorted()\n",
    "`Ord`",
  );
  rejects_with(
    "fn f(xs: Array<Int | String>) -> Array<Int | String> = xs.toSorted()\n",
    "`Ord`",
  );
  rejects_with(
    "#[derive(Inspect)]\n\
     struct P { x: Int }\n\
     fn show<T: Inspect>(x: T) -> String = `${x}`\n\
     fn f(v: P | Int) -> String = show(v)\n",
    "`Inspect`",
  );

  // Homogeneous scalar unions (`Number | 3`, `'a' | 'b'`, nested
  // `(Int | Never) | Int`) still satisfy `Ord` and `Inspect`, and
  // multi-scalar unions (`Int | String`) still satisfy `Inspect`.
  accepts(
    "fn sortNums(xs: Array<Number | 3>) -> Array<Number | 3> = xs.toSorted()\n\
     fn sortStrs(xs: Array<'a' | 'b'>) -> Array<'a' | 'b'> = xs.toSorted()\n\
     fn sortNestedNever(xs: Array<(Int | Never) | Int>) -> Array<(Int | Never) | Int> = xs.toSorted()\n\
     fn show<T: Inspect>(x: T) -> String = `${x}`\n\
     fn showScalarUnion(v: Int | String) -> String = show(v)\n",
  );

  // An unsolved `Var` before a non-`Ord` member must not short-circuit
  // the union check and accept `T | P`.
  let var_before_nominal = check(
    "struct P { x: Int }\n\
     #[derive(Ord)]\n\
     struct W<T: Ord> { v: T }\n\
     fn make<T: Ord>() -> T | P = P { x: 0 }\n\
     fn f() -> Bool {\n\
       let w = W { v: make() }\n\
       let w2 = w\n\
       w < w2\n\
     }\n",
  );
  assert!(
    !var_before_nominal.is_empty(),
    "T | P with unsolved Var before P must be rejected: {var_before_nominal:?}"
  );
}
