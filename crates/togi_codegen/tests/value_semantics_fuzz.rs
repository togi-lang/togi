//! Property test for ADR-0006 value semantics: generate small typed programs, interpret them
//! with deep copies at every bind, store, pass and return (`Ref` and closures keep identity),
//! compile many programs into one Node run, and compare the log printed after each statement.
//!
//! By default a fixed set of programs runs. `TOGI_FUZZ_CASES` sets how many
//! to run and picks new ones each time.
//! Failures shrink with proptest and print the shrunk togi source, expected/actual log and seed.
mod common;
#[allow(
  clippy::cast_possible_truncation,
  clippy::cast_possible_wrap,
  clippy::cast_sign_loss,
  reason = "small generated numbers"
)]
#[allow(
  clippy::too_many_lines,
  clippy::many_single_char_names,
  clippy::match_same_arms,
  clippy::format_push_string,
  clippy::assigning_clones,
  reason = "one arm per generated form, printed piece by piece"
)]
#[allow(
  clippy::option_if_let_else,
  clippy::manual_let_else,
  clippy::unused_self,
  clippy::needless_pass_by_value,
  clippy::needless_pass_by_ref_mut,
  clippy::needless_collect,
  reason = "a test tool: plain code over the tersest form, and collected threads run in parallel"
)]
mod fuzz {
  use std::{
    cell::RefCell,
    collections::BTreeMap,
    env,
    fs,
    path::PathBuf,
    process::Command,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
  };

  use proptest::{
    prelude::*,
    test_runner::{Config as ProptestConfig, TestCaseError, TestRng, TestRunner},
  };
  use togi_db::{Database, Package, SourceFile};
  use togi_syntax::FileKind;
  // ---------- types and AST ----------
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  enum Ty {
    Int,
    Bool,
    S,
    AI,
    AS,
    Grid,
    MapOfInts,
    OptionInts,
    RefInts,
    FnS,
    FnAI,
    FnAS,
    FnGrid,
  }
  impl Ty {
    const fn togi(self) -> &'static str {
      match self {
        Self::Int => "Int",
        Self::Bool => "Bool",
        Self::S => "S",
        Self::AI => "Array<Int>",
        Self::AS => "Array<S>",
        Self::Grid => "Array<Array<Int>>",
        Self::MapOfInts => "Map<String, Array<Int>>",
        Self::OptionInts => "Option<Array<Int>>",
        Self::RefInts => "Ref<Array<Int>>",
        Self::FnS => "fn() -> S",
        Self::FnAI => "fn() -> Array<Int>",
        Self::FnAS => "fn() -> Array<S>",
        Self::FnGrid => "fn() -> Array<Array<Int>>",
      }
    }

    const fn fn_of(self) -> Option<Self> {
      match self {
        Self::FnS => Some(Self::S),
        Self::FnAI => Some(Self::AI),
        Self::FnAS => Some(Self::AS),
        Self::FnGrid => Some(Self::Grid),
        _ => None,
      }
    }

    fn fn0(inner: Self) -> Self {
      match inner {
        Self::S => Self::FnS,
        Self::AI => Self::FnAI,
        Self::AS => Self::FnAS,
        Self::Grid => Self::FnGrid,
        _ => unreachable!(),
      }
    }
  }
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  enum Field {
    N,
    Xs,
    Ys,
  }
  impl Field {
    const fn name(self) -> &'static str {
      match self {
        Self::N => "n",
        Self::Xs => "xs",
        Self::Ys => "ys",
      }
    }

    const fn ty(self) -> Ty {
      match self {
        Self::N => Ty::Int,
        Self::Xs | Self::Ys => Ty::AI,
      }
    }
  }
  #[derive(Clone, Debug)]
  struct Expr {
    ty: Ty,
    kind: ExprKind,
  }
  #[derive(Clone, Debug)]
  enum ExprKind {
    Int(i64),
    Bool(bool),
    Str(String),
    Var(String),
    Field(Box<Expr>, Field),
    Index(Box<Expr>, Box<Expr>),
    Len(Box<Expr>),
    Bin(Box<Expr>, &'static str, Box<Expr>),
    Cmp(Box<Expr>, &'static str, Box<Expr>),
    And(Vec<Expr>),
    Array(Vec<ArrayElem>),
    Struct(Box<Expr>, Box<Expr>, Box<Expr>),
    Some(Box<Expr>),
    None,
    MapGet(Box<Expr>, String),
    UnwrapOr(Box<Expr>, Box<Expr>),
    RefNew(Box<Expr>),
    Method(Box<Expr>, &'static str, Vec<Expr>),
    Closure(Vec<(String, Ty)>, Box<Block>),
    Await(Box<Expr>),
    Handle(Box<Expr>, i64),
    HandleFx {
      call: Box<Expr>,
      op: &'static str,
      mode: FxMode,
      src: Box<Expr>,
      ret: u8,
    },
    Call(String, Vec<Expr>),
    CallClosure(Box<Expr>, Vec<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
  }
  #[derive(Clone, Copy, Debug, PartialEq, Eq)]
  enum FxMode {
    Resume,
    Clause,
    Take,
    Put,
  }
  #[derive(Clone, Debug)]
  enum ArrayElem {
    Value(Expr),
    Spread(Expr),
  }
  #[derive(Clone, Debug)]
  struct Block {
    stmts: Vec<Stmt>,
    tail: Option<Expr>,
  }
  #[derive(Clone, Debug)]
  struct Stmt {
    kind: StmtKind,
    log: Vec<(String, Ty)>,
  }
  #[derive(Clone, Debug)]
  enum StmtKind {
    Let {
      name: String,
      ty: Ty,
      mutable: bool,
      init: Expr,
    },
    Assign {
      path: Path,
      op: &'static str,
      rhs: Expr,
    },
    Expr(Expr),
    If {
      cond: Expr,
      then: Block,
      else_: Option<Block>,
    },
    IfLetSome {
      name: String,
      init: Expr,
      then: Block,
    },
    IfLetArray {
      first: String,
      elem: Ty,
      rest: String,
      init: Expr,
      then: Block,
    },
    DestructureS {
      n: String,
      xs: String,
      ys: String,
      init: Expr,
    },
    ForRange {
      var: String,
      end: Box<Expr>,
      body: Block,
    },
    ForIn {
      var: String,
      iter: Expr,
      body: Block,
    },
  }
  #[derive(Clone, Debug)]
  struct Path {
    root: String,
    steps: Vec<Step>,
    ty: Ty,
  }
  #[derive(Clone, Debug)]
  enum Step {
    Field(Field),
    Index(Expr),
  }
  const fn ex(ty: Ty, kind: ExprKind) -> Expr {
    Expr { ty, kind }
  }
  const fn i(n: i64) -> Expr {
    ex(Ty::Int, ExprKind::Int(n))
  }
  const fn b(v: bool) -> Expr {
    ex(Ty::Bool, ExprKind::Bool(v))
  }
  fn s_lit(v: &str) -> Expr {
    ex(Ty::Int, ExprKind::Str(v.to_owned()))
  }
  fn var(name: &str, ty: Ty) -> Expr {
    ex(ty, ExprKind::Var(name.to_owned()))
  }
  fn field(x: Expr, f: Field) -> Expr {
    ex(f.ty(), ExprKind::Field(Box::new(x), f))
  }
  fn index(x: Expr, idx: Expr, ty: Ty) -> Expr {
    ex(ty, ExprKind::Index(Box::new(x), Box::new(idx)))
  }
  fn len(x: Expr) -> Expr {
    ex(Ty::Int, ExprKind::Len(Box::new(x)))
  }
  fn bin(a: Expr, op: &'static str, b: Expr) -> Expr {
    ex(Ty::Int, ExprKind::Bin(Box::new(a), op, Box::new(b)))
  }
  fn cmp(a: Expr, op: &'static str, b: Expr) -> Expr {
    ex(Ty::Bool, ExprKind::Cmp(Box::new(a), op, Box::new(b)))
  }
  const fn arr(ty: Ty, elems: Vec<ArrayElem>) -> Expr {
    ex(ty, ExprKind::Array(elems))
  }
  fn mk_s(n: Expr, xs: Expr, ys: Expr) -> Expr {
    ex(
      Ty::S,
      ExprKind::Struct(Box::new(n), Box::new(xs), Box::new(ys)),
    )
  }
  fn call(name: &str, args: Vec<Expr>, ty: Ty) -> Expr {
    ex(ty, ExprKind::Call(name.to_owned(), args))
  }
  fn meth(recv: Expr, name: &'static str, args: Vec<Expr>, ty: Ty) -> Expr {
    ex(ty, ExprKind::Method(Box::new(recv), name, args))
  }
  fn path(root: &str, steps: Vec<Step>, ty: Ty) -> Path {
    Path {
      root: root.to_owned(),
      steps,
      ty,
    }
  }
  fn fresh_s(n: i64) -> Expr {
    mk_s(
      i(n),
      arr(Ty::AI, vec![ArrayElem::Value(i(1))]),
      arr(Ty::AI, vec![]),
    )
  }
  fn fresh_elem(elem: Ty) -> Expr {
    match elem {
      Ty::Int => i(1),
      Ty::S => fresh_s(1),
      Ty::AI => arr(Ty::AI, vec![ArrayElem::Value(i(1))]),
      _ => unreachable!(),
    }
  }
  // ---------- shrinking input ----------
  #[derive(Clone, Debug)]
  struct UnitSpec {
    kind: u8,
    seed: u64,
  }
  #[derive(Clone, Debug)]
  struct ProgramSpec {
    seed: u64,
    units: Vec<UnitSpec>,
  }
  fn unit_strategy() -> impl Strategy<Value = UnitSpec> {
    (0u8 .. 21, any::<u64>()).prop_map(|(kind, seed)| UnitSpec { kind, seed })
  }
  fn program_strategy() -> impl Strategy<Value = ProgramSpec> {
    (
      any::<u64>(),
      prop::collection::vec(unit_strategy(), 1 ..= 6),
    )
      .prop_map(|(seed, units)| ProgramSpec { seed, units })
  }
  // ---------- shared helper module (one per package) ----------
  const HELPER_SRC: &str = r"export struct S { n: Int, xs: Array<Int>, ys: Array<Int> }

export effect Ask {
  ctl ask() -> Int
}
export effect AskAI { ctl askAI() -> Array<Int> }
export effect AskAS { ctl askAS() -> Array<S> }
export effect AskGrid { ctl askGrid() -> Array<Array<Int>> }
export effect TakeAI { ctl takeAI(p: Array<Int>) -> Int }
export effect TakeAS { ctl takeAS(p: Array<S>) -> Int }
export effect TakeGrid { ctl takeGrid(p: Array<Array<Int>>) -> Int }
export effect GiveAI { fn giveAI() -> Array<Int> }
export effect GiveAS { fn giveAS() -> Array<S> }
export effect GiveGrid { fn giveGrid() -> Array<Array<Int>> }
export effect PutAI { fn putAI(p: Array<Int>) -> Int }
export effect PutAS { fn putAS(p: Array<S>) -> Int }
export effect PutGrid { fn putGrid(p: Array<Array<Int>>) -> Int }

export fn tick(v: Int) -> Int with Async = v
export fn asyncIdS(p: S) -> S with Async = p
export fn asyncIdAI(p: Array<Int>) -> Array<Int> with Async = p
export fn asyncIdAS(p: Array<S>) -> Array<S> with Async = p
export fn askOnce() -> Int with Ask = ask()
export fn probeAI() -> Array<Int> with AskAI = askAI()
export fn probeAS() -> Array<S> with AskAS = askAS()
export fn probeGrid() -> Array<Array<Int>> with AskGrid = askGrid()
export fn probeGiveAI() -> Array<Int> with GiveAI = giveAI()
export fn probeGiveAS() -> Array<S> with GiveAS = giveAS()
export fn probeGiveGrid() -> Array<Array<Int>> with GiveGrid = giveGrid()
export fn probeTakeAI(p: Array<Int>) -> Int with TakeAI {
  let k = takeAI(p)
  if p.length > 0 { p[0] * 10 + k } else { k }
}
export fn probeTakeAS(p: Array<S>) -> Int with TakeAS {
  let k = takeAS(p)
  if p.length > 0 { p[0].xs.length * 10 + k } else { k }
}
export fn probeTakeGrid(p: Array<Array<Int>>) -> Int with TakeGrid {
  let k = takeGrid(p)
  if p.length > 0 { p[0].length * 10 + k } else { k }
}
export fn probePutAI(mut p: Array<Int>) -> Array<Int> with PutAI {
  let k = putAI(p)
  p.push(k)
  p
}
export fn probePutAS(mut p: Array<S>) -> Array<S> with PutAS {
  let k = putAS(p)
  p.push(S { n: k, xs: [], ys: [] })
  p
}
export fn probePutGrid(mut p: Array<Array<Int>>) -> Array<Array<Int>> with PutGrid {
  let k = putGrid(p)
  p.push([k])
  p
}

export fn ctlBetweenS(p: S) -> Array<S> with Ask {
  let mut q = p
  let old = q
  let k = ask()
  q.n += k
  q.xs.push(k)
  [old, q]
}

export fn asyncBetweenS(p: S) -> Array<S> with Async {
  let mut q = p
  let old = q
  let k = tick(1).await
  q.n += k
  q.xs.push(k)
  [old, q]
}

export fn mapAskAI(xs: Array<Int>) -> Array<Int> with Ask = xs.map(x => x + ask())
export fn filterAskAI(xs: Array<Int>) -> Array<Int> with Ask = xs.filter(x => x + ask() > 0)
export fn mapAwaitAI(xs: Array<Int>) -> Array<Int> with Async = xs.map(x => {
  let k = tick(x).await
  x + k
}).await
export fn filterAwaitAI(xs: Array<Int>) -> Array<Int> with Async = xs.filter(x => {
  let k = tick(x).await
  x + k > 0
}).await
export fn mapAskAS(rows: Array<S>) -> Array<S> with Ask = rows.map(r => {
  let _ = ask()
  r
})
export fn filterAskAS(rows: Array<S>) -> Array<S> with Ask = rows.filter(r => ask() > 0)
export fn mapAwaitAS(rows: Array<S>) -> Array<S> with Async = rows.map(r => {
  let k = tick(r.n).await
  S { n: r.n + k, xs: r.xs, ys: r.ys }
}).await
export fn filterAwaitAS(rows: Array<S>) -> Array<S> with Async = rows.filter(r => {
  let k = tick(r.n).await
  r.n + k > 0
}).await

export fn hIdS(p: S) -> S = p
export fn hIdAI(p: Array<Int>) -> Array<Int> = p
export fn hIdAS(p: Array<S>) -> Array<S> = p
export fn hIdAAI(p: Array<Array<Int>>) -> Array<Array<Int>> = p
export fn hWrapS(p: S) -> S = S { n: 0, xs: p.xs, ys: p.ys }
export fn hKeepS(p: S) -> Array<S> {
  let mut out = [p]
  out.push(S { n: 9, xs: [], ys: [] })
  out
}
export fn hKeepAI(p: Array<Int>) -> Array<Array<Int>> {
  let mut out: Array<Array<Int>> = []
  out.push(p)
  out
}
export fn hBumpS(mut p: S) -> S {
  p.n += 1
  p.xs.push(7)
  p
}
export fn hBumpRows(mut rows: Array<S>) -> Array<S> {
  for i in 0..rows.length {
    rows[i].n += 1
    rows[i].xs.push(3)
  }
  rows
}
export fn hEarly(p: S, flag: Bool) -> S {
  if flag {
    let mut q = p
    q.n += 10
    q.xs.push(1)
    return q
  }
  let mut r = p
  r.n += 20
  r.xs.push(2)
  r
}

export fn logInt(id: Int, label: String, v: Int) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify(v))
}
export fn logBool(id: Int, label: String, v: Bool) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify(v))
}
export fn logS(id: Int, label: String, v: S) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify([v.n, v.xs, v.ys]))
}
export fn logAI(id: Int, label: String, v: Array<Int>) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify(v))
}
export fn logAS(id: Int, label: String, v: Array<S>) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify(v.map(e => [e.n, e.xs, e.ys])))
}
export fn logAAI(id: Int, label: String, v: Array<Array<Int>>) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify(v))
}
export fn logMap(id: Int, label: String, v: Map<String, Array<Int>>) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify([v.has('a'), v.get('a').unwrapOr([]), v.has('b'), v.get('b').unwrapOr([]), v.has('c'), v.get('c').unwrapOr([])]))
}
export fn logOpt(id: Int, label: String, v: Option<Array<Int>>) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify([v.isNone(), v.unwrapOr([])]))
}
export fn logRef(id: Int, label: String, v: Ref<Array<Int>>) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify(v.get()))
}
export fn logFn(id: Int, label: String) -> () with Js {
  console.log(`CASE ${id} ${label} ` + JSON.stringify('<fn>'))
}
export fn logState(id: Int, s: S, rows: Array<S>, xs: Array<Int>, grid: Array<Array<Int>>, m: Map<String, Array<Int>>, opt: Option<Array<Int>>, r: Ref<Array<Int>>, flag: Bool, n: Int) -> () with Js {
  console.log(`CASE ${id} s ` + JSON.stringify([s.n, s.xs, s.ys]))
  console.log(`CASE ${id} rows ` + JSON.stringify(rows.map(e => [e.n, e.xs, e.ys])))
  console.log(`CASE ${id} xs ` + JSON.stringify(xs))
  console.log(`CASE ${id} grid ` + JSON.stringify(grid))
  console.log(`CASE ${id} m ` + JSON.stringify([m.has('a'), m.get('a').unwrapOr([]), m.has('b'), m.get('b').unwrapOr([]), m.has('c'), m.get('c').unwrapOr([])]))
  console.log(`CASE ${id} opt ` + JSON.stringify([opt.isNone(), opt.unwrapOr([])]))
  console.log(`CASE ${id} r ` + JSON.stringify(r.get()))
  console.log(`CASE ${id} flag ` + JSON.stringify(flag))
  console.log(`CASE ${id} n ` + JSON.stringify(n))
}
";
  // ---------- printing ----------
  const HELPER_FNS: &[&str] = &[
    "askOnce",
    "probeAI",
    "probeAS",
    "probeGrid",
    "probeGiveAI",
    "probeGiveAS",
    "probeGiveGrid",
    "probeTakeAI",
    "probeTakeAS",
    "probeTakeGrid",
    "probePutAI",
    "probePutAS",
    "probePutGrid",
    "tick",
    "asyncIdS",
    "asyncIdAI",
    "asyncIdAS",
    "ctlBetweenS",
    "asyncBetweenS",
    "mapAskAI",
    "filterAskAI",
    "mapAwaitAI",
    "filterAwaitAI",
    "mapAskAS",
    "filterAskAS",
    "mapAwaitAS",
    "filterAwaitAS",
    "hIdS",
    "hIdAI",
    "hIdAS",
    "hIdAAI",
    "hWrapS",
    "hKeepS",
    "hKeepAI",
    "hBumpS",
    "hBumpRows",
    "hEarly",
    "logInt",
    "logBool",
    "logS",
    "logAI",
    "logAS",
    "logAAI",
    "logMap",
    "logOpt",
    "logRef",
    "logFn",
    "logState",
  ];
  fn print_program(case_id: usize, stmts: &[Stmt]) -> String {
    let mut body = String::new();
    for stmt in stmts {
      print_stmt(stmt, case_id, 0, &mut body);
    }
    let mut names = vec!["S"];
    for f in HELPER_FNS {
      if body.contains(&format!("{f}(")) {
        names.push(f);
      }
    }
    if body.contains("handle ") || body.contains("ask()") {
      names.push("Ask");
      names.push("ask");
    }
    for (op, effect) in [
      ("askAI", "AskAI"),
      ("askAS", "AskAS"),
      ("askGrid", "AskGrid"),
      ("takeAI", "TakeAI"),
      ("takeAS", "TakeAS"),
      ("takeGrid", "TakeGrid"),
      ("giveAI", "GiveAI"),
      ("giveAS", "GiveAS"),
      ("giveGrid", "GiveGrid"),
      ("putAI", "PutAI"),
      ("putAS", "PutAS"),
      ("putGrid", "PutGrid"),
    ] {
      if body.contains(&format!("{op}(")) {
        names.push(effect);
        names.push(op);
      }
    }
    format!(
      "import {{ {} }} from './helper.tg'\n{body}",
      names.join(", ")
    )
  }
  fn ind(n: usize, out: &mut String) {
    for _ in 0 .. n {
      out.push_str("  ");
    }
  }
  fn print_block(block: &Block, id: usize, depth: usize, out: &mut String) {
    out.push_str("{\n");
    for stmt in &block.stmts {
      print_stmt(stmt, id, depth + 1, out);
    }
    if let Some(tail) = &block.tail {
      ind(depth + 1, out);
      out.push_str(&print_expr(tail));
      out.push('\n');
    }
    ind(depth, out);
    out.push('}');
  }
  fn print_stmt(stmt: &Stmt, id: usize, depth: usize, out: &mut String) {
    ind(depth, out);
    match &stmt.kind {
      StmtKind::Let {
        name,
        ty,
        mutable,
        init,
      } => out.push_str(&format!(
        "let {}{name}: {} = {}",
        if *mutable { "mut " } else { "" },
        ty.togi(),
        print_expr(init)
      )),
      StmtKind::Assign { path, op, rhs } =>
        out.push_str(&format!("{} {op} {}", print_path(path), print_expr(rhs))),
      StmtKind::Expr(e) => out.push_str(&print_expr(e)),
      StmtKind::If { cond, then, else_ } => {
        out.push_str(&format!("if {} ", print_expr(cond)));
        print_block(then, id, depth, out);
        if let Some(e) = else_ {
          out.push_str(" else ");
          print_block(e, id, depth, out);
        }
      },
      StmtKind::IfLetSome { name, init, then } => {
        out.push_str(&format!("if let Some(mut {name}) = {} ", print_expr(init)));
        print_block(then, id, depth, out);
      },
      StmtKind::IfLetArray {
        first,
        rest,
        init,
        then,
        ..
      } => {
        out.push_str(&format!(
          "if let [{first}, ..{rest}] = {} ",
          print_expr(init)
        ));
        print_block(then, id, depth, out);
      },
      StmtKind::DestructureS { n, xs, ys, init } => out.push_str(&format!(
        "let S {{ n: {n}, xs: mut {xs}, ys: {ys} }} = {}",
        print_expr(init)
      )),
      StmtKind::ForRange { var, end, body } => {
        out.push_str(&format!("for {var} in 0..{} ", print_expr(end)));
        print_block(body, id, depth, out);
      },
      StmtKind::ForIn { var, iter, body } => {
        out.push_str(&format!("for {var} in {} ", print_expr(iter)));
        print_block(body, id, depth, out);
      },
    }
    out.push('\n');
    let fixed = [
      ("s", Ty::S),
      ("rows", Ty::AS),
      ("xs", Ty::AI),
      ("grid", Ty::Grid),
      ("m", Ty::MapOfInts),
      ("opt", Ty::OptionInts),
      ("r", Ty::RefInts),
      ("flag", Ty::Bool),
      ("n", Ty::Int),
    ];
    let has_all = fixed
      .iter()
      .all(|(n, _)| stmt.log.iter().any(|(x, _)| x == n));
    if has_all {
      ind(depth, out);
      out.push_str(&format!(
        "logState({id}, s, rows, xs, grid, m, opt, r, flag, n)\n"
      ));
    }
    for (name, ty) in &stmt.log {
      if has_all && fixed.iter().any(|(n, _)| n == name) {
        continue;
      }
      ind(depth, out);
      let f = match ty {
        Ty::Int => "logInt",
        Ty::Bool => "logBool",
        Ty::S => "logS",
        Ty::AI => "logAI",
        Ty::AS => "logAS",
        Ty::Grid => "logAAI",
        Ty::MapOfInts => "logMap",
        Ty::OptionInts => "logOpt",
        Ty::RefInts => "logRef",
        _ => "logFn",
      };
      if ty.fn_of().is_some() {
        out.push_str(&format!("{f}({id}, '{name}')\n"));
      } else {
        out.push_str(&format!("{f}({id}, '{name}', {name})\n"));
      }
    }
  }
  fn print_path(p: &Path) -> String {
    let mut s = p.root.clone();
    for step in &p.steps {
      match step {
        Step::Field(f) => {
          s.push('.');
          s.push_str(f.name());
        },
        Step::Index(idx) => s.push_str(&format!("[{}]", print_expr(idx))),
      }
    }
    s
  }
  const fn primary(k: &ExprKind) -> bool {
    !matches!(
      k,
      ExprKind::Bin(..)
        | ExprKind::Cmp(..)
        | ExprKind::And(..)
        | ExprKind::Await(..)
        | ExprKind::RefNew(..)
        | ExprKind::Some(..)
    )
  }
  fn pp(e: &Expr) -> String {
    let t = print_expr(e);
    if primary(&e.kind) {
      t
    } else {
      format!("({t})")
    }
  }
  fn print_expr(e: &Expr) -> String {
    match &e.kind {
      ExprKind::Int(v) => v.to_string(),
      ExprKind::Bool(v) => v.to_string(),
      ExprKind::Str(v) => format!("'{v}'"),
      ExprKind::Var(n) => n.clone(),
      ExprKind::Field(o, f) => format!("{}.{}", pp(o), f.name()),
      ExprKind::Index(o, x) => format!("{}[{}]", pp(o), print_expr(x)),
      ExprKind::Len(o) => format!("{}.length", pp(o)),
      ExprKind::Bin(a, op, c) => format!("({} {op} {})", print_expr(a), print_expr(c)),
      ExprKind::Cmp(a, op, c) => format!("({} {op} {})", print_expr(a), print_expr(c)),
      ExprKind::And(xs) => format!(
        "({})",
        xs.iter().map(print_expr).collect::<Vec<_>>().join(" && ")
      ),
      ExprKind::Array(xs) => format!(
        "[{}]",
        xs.iter()
          .map(|x| match x {
            ArrayElem::Value(e) => print_expr(e),
            ArrayElem::Spread(e) => format!("...{}", print_expr(e)),
          })
          .collect::<Vec<_>>()
          .join(", ")
      ),
      ExprKind::Struct(n, xs, ys) => format!(
        "S {{ n: {}, xs: {}, ys: {} }}",
        print_expr(n),
        print_expr(xs),
        print_expr(ys)
      ),
      ExprKind::Some(x) => format!("Some({})", print_expr(x)),
      ExprKind::None => "None".to_owned(),
      ExprKind::MapGet(m, k) => format!("{}.get('{k}')", pp(m)),
      ExprKind::UnwrapOr(o, d) => format!("{}.unwrapOr({})", pp(o), print_expr(d)),
      ExprKind::RefNew(x) => format!("Ref::new({})", print_expr(x)),
      ExprKind::Method(r, n, args) => format!(
        "{}.{n}({})",
        pp(r),
        args.iter().map(print_expr).collect::<Vec<_>>().join(", ")
      ),
      ExprKind::Closure(params, body) => {
        let names: Vec<String> = params.iter().map(|(n, _)| n.clone()).collect();
        let head = if names.len() == 1 && body.stmts.is_empty() {
          format!("{} =>", names[0])
        } else {
          format!("({}) =>", names.join(", "))
        };
        if body.stmts.is_empty() {
          format!("{head} {}", print_expr(body.tail.as_ref().unwrap()))
        } else {
          let mut out = format!("{head} ");
          print_block(body, 0, 0, &mut out);
          out
        }
      },
      ExprKind::Await(x) => format!("{}.await", pp(x)),
      ExprKind::Handle(x, k) => format!("handle {} {{ ask() => resume({k}) }}", print_expr(x)),
      ExprKind::HandleFx {
        call,
        op,
        mode,
        src,
        ret,
      } => {
        let ty = src.ty;
        let fresh = match ty {
          Ty::AI => "9".to_owned(),
          Ty::AS => "S { n: 7, xs: [7], ys: [] }".to_owned(),
          _ => "[7]".to_owned(),
        };
        let ret_clause = match ret {
          1 => "\n    return(r) => r".to_owned(),
          2 => format!("\n    return(r) => {{ let mut q = r\n      q.push({fresh})\n      q }}"),
          _ => String::new(),
        };
        let head = print_expr(call);
        match mode {
          FxMode::Resume => {
            format!(
              "handle {head} {{ {op}() => resume({}){ret_clause} }}",
              print_expr(src)
            )
          },
          FxMode::Clause => {
            format!(
              "handle {head} {{ {op}() => {}{ret_clause} }}",
              print_expr(src)
            )
          },
          FxMode::Take | FxMode::Put => {
            let mutate = match ty {
              Ty::AI => "pa.push(9)".to_owned(),
              Ty::AS => "if pa.length > 0 { pa[0].xs.push(9) }".to_owned(),
              _ => "if pa.length > 0 { pa[0].push(9) }".to_owned(),
            };
            let tail = if *mode == FxMode::Take {
              "resume(pa.length)"
            } else {
              "pa.length"
            };
            format!("handle {head} {{ {op}(mut pa) => {{ {mutate}\n    {tail} }} }}")
          },
        }
      },
      ExprKind::Call(n, args) if n == "__map" => "Map::new()".to_owned(),
      ExprKind::Call(n, args) => format!(
        "{n}({})",
        args.iter().map(print_expr).collect::<Vec<_>>().join(", ")
      ),
      ExprKind::CallClosure(f, args) => format!(
        "{}({})",
        pp(f),
        args.iter().map(print_expr).collect::<Vec<_>>().join(", ")
      ),
      ExprKind::If(c, t, f) => format!(
        "if {} {{ {} }} else {{ {} }}",
        print_expr(c),
        print_expr(t),
        print_expr(f)
      ),
    }
  }
  // ---------- reference interpreter (Value.clone deep-copies every container) ----------
  #[derive(Clone, Debug)]
  struct SV {
    n: i64,
    xs: Vec<i64>,
    ys: Vec<i64>,
  }
  #[derive(Clone, Debug)]
  enum Val {
    Int(i64),
    Bool(bool),
    S(SV),
    AI(Vec<i64>),
    AS(Vec<SV>),
    Grid(Vec<Vec<i64>>),
    Map(BTreeMap<String, Vec<i64>>),
    Opt(Option<Vec<i64>>),
    Ref(Rc<RefCell<Vec<i64>>>),
    Closure {
      params: Vec<(String, Ty)>,
      body: Block,
      env: EnvRef,
    },
    Unit,
  }
  type EnvRef = Rc<EnvFrame>;
  struct EnvFrame {
    parent: Option<EnvRef>,
    vars: RefCell<BTreeMap<String, Val>>,
  }
  impl std::fmt::Debug for EnvFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
      f.write_str("EnvFrame")
    }
  }
  impl EnvFrame {
    fn new(parent: Option<EnvRef>) -> EnvRef {
      Rc::new(Self {
        parent,
        vars: RefCell::new(BTreeMap::new()),
      })
    }

    fn define(&self, n: &str, v: Val) {
      self.vars.borrow_mut().insert(n.to_owned(), v);
    }
  }
  trait EnvOps {
    fn get(&self, n: &str) -> Val;
    fn set(&self, n: &str, v: Val);
  }
  impl EnvOps for EnvRef {
    fn get(&self, n: &str) -> Val {
      let mut cur = Some(Self::clone(self));
      while let Some(f) = cur {
        if let Some(v) = f.vars.borrow().get(n) {
          return v.clone();
        }
        cur = f.parent.clone();
      }
      panic!("unbound variable {n}");
    }

    fn set(&self, n: &str, v: Val) {
      let mut cur = Some(Self::clone(self));
      while let Some(f) = cur {
        if f.vars.borrow().contains_key(n) {
          f.vars.borrow_mut().insert(n.to_owned(), v);
          return;
        }
        cur = f.parent.clone();
      }
      panic!("set unbound {n}");
    }
  }
  fn ints(xs: &[i64]) -> String {
    format!(
      "[{}]",
      xs.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
    )
  }
  fn enc_s(s: &SV) -> String {
    format!("[{},{},{}]", s.n, ints(&s.xs), ints(&s.ys))
  }
  fn enc(ty: Ty, v: &Val) -> String {
    match (ty, v) {
      (Ty::Int, Val::Int(n)) => n.to_string(),
      (Ty::Bool, Val::Bool(x)) => x.to_string(),
      (Ty::S, Val::S(s)) => enc_s(s),
      (Ty::AI, Val::AI(xs)) => ints(xs),
      (Ty::AS, Val::AS(rs)) => format!("[{}]", rs.iter().map(enc_s).collect::<Vec<_>>().join(",")),
      (Ty::Grid, Val::Grid(rs)) => format!(
        "[{}]",
        rs.iter().map(|r| ints(r)).collect::<Vec<_>>().join(",")
      ),
      (Ty::MapOfInts, Val::Map(m)) => format!(
        "[{}]",
        ["a", "b", "c"]
          .iter()
          .flat_map(|k| match m.get(*k) {
            Some(v) => [true.to_string(), ints(v)],
            None => [false.to_string(), "[]".to_owned()],
          })
          .collect::<Vec<_>>()
          .join(",")
      ),
      (Ty::OptionInts, Val::Opt(o)) => match o {
        Some(xs) => format!("[false,{}]", ints(xs)),
        None => "[true,[]]".to_owned(),
      },
      (Ty::RefInts, Val::Ref(c)) => ints(&c.borrow()),
      (Ty::FnS | Ty::FnAI | Ty::FnAS | Ty::FnGrid, Val::Closure { .. }) => "\"<fn>\"".to_owned(),
      _ => panic!("type/value mismatch {ty:?} {v:?}"),
    }
  }
  fn exp_int(v: Val) -> i64 {
    if let Val::Int(n) = v {
      n
    } else {
      panic!("expected Int")
    }
  }
  fn exp_ai(v: Val) -> Vec<i64> {
    if let Val::AI(xs) = v {
      xs
    } else {
      panic!("expected AI")
    }
  }
  struct Interp {
    lines: Vec<String>,
    asks: Vec<i64>,
    id: usize,
  }
  impl Interp {
    fn run(stmts: &[Stmt], id: usize) -> Vec<String> {
      let mut it = Self {
        lines: Vec::new(),
        asks: Vec::new(),
        id,
      };
      it.stmts(stmts, &EnvFrame::new(None));
      it.lines
    }

    fn stmts(&mut self, stmts: &[Stmt], env: &EnvRef) {
      for s in stmts {
        self.stmt(s, env);
        if s.log.is_empty() {
          continue;
        }
        let fixed = [
          ("s", Ty::S),
          ("rows", Ty::AS),
          ("xs", Ty::AI),
          ("grid", Ty::Grid),
          ("m", Ty::MapOfInts),
          ("opt", Ty::OptionInts),
          ("r", Ty::RefInts),
          ("flag", Ty::Bool),
          ("n", Ty::Int),
        ];
        let has_all = fixed.iter().all(|(n, _)| s.log.iter().any(|(x, _)| x == n));
        if has_all {
          for (n, ty) in fixed {
            self
              .lines
              .push(format!("CASE {} {n} {}", self.id, enc(ty, &env.get(n))));
          }
        }
        for (n, ty) in &s.log {
          if has_all && fixed.iter().any(|(x, _)| x == n) {
            continue;
          }
          self
            .lines
            .push(format!("CASE {} {n} {}", self.id, enc(*ty, &env.get(n))));
        }
      }
    }

    fn block(&mut self, block: &Block, parent: &EnvRef) -> Val {
      let env = EnvFrame::new(Some(Rc::clone(parent)));
      self.stmts(&block.stmts, &env);
      block
        .tail
        .as_ref()
        .map_or(Val::Unit, |t| self.eval(t, &env))
    }

    fn stmt(&mut self, s: &Stmt, env: &EnvRef) {
      match &s.kind {
        StmtKind::Let { name, init, .. } => {
          let v = self.eval(init, env);
          env.define(name, v);
        },
        StmtKind::Assign { path: p, op, rhs } => {
          let v = self.eval(rhs, env);
          let old = self.pget(env.get(&p.root), &p.steps, env);
          let new = match (*op, old, v) {
            ("=", _, x) => x,
            ("+=", Val::Int(a), Val::Int(x)) => Val::Int(a + x),
            ("-=", Val::Int(a), Val::Int(x)) => Val::Int(a - x),
            ("*=", Val::Int(a), Val::Int(x)) => Val::Int(a * x),
            _ => panic!("bad op"),
          };
          let root = env.get(&p.root);
          let new_root = self.pset(root, &p.steps, env, new);
          env.set(&p.root, new_root);
        },
        StmtKind::Expr(e) => {
          let _ = self.eval(e, env);
        },
        StmtKind::If { cond, then, else_ } =>
          if let Val::Bool(x) = self.eval(cond, env) {
            if x {
              self.block(then, env);
            } else if let Some(e) = else_ {
              self.block(e, env);
            }
          },
        StmtKind::IfLetSome { name, init, then } => {
          if let Val::Opt(Some(xs)) = self.eval(init, env) {
            let child = EnvFrame::new(Some(Rc::clone(env)));
            child.define(name, Val::AI(xs));
            self.stmts(&then.stmts, &child);
          }
        },
        StmtKind::IfLetArray {
          first,
          elem,
          rest,
          init,
          then,
        } => {
          let (a, r) = match (self.eval(init, env), *elem) {
            (Val::AI(xs), Ty::Int) if !xs.is_empty() =>
              (Val::Int(xs[0]), Val::AI(xs[1 ..].to_vec())),
            (Val::AS(xs), Ty::S) if !xs.is_empty() =>
              (Val::S(xs[0].clone()), Val::AS(xs[1 ..].to_vec())),
            (Val::Grid(xs), Ty::AI) if !xs.is_empty() =>
              (Val::AI(xs[0].clone()), Val::Grid(xs[1 ..].to_vec())),
            _ => return,
          };
          let child = EnvFrame::new(Some(Rc::clone(env)));
          child.define(first, a);
          child.define(rest, r);
          self.stmts(&then.stmts, &child);
        },
        StmtKind::DestructureS { n, xs, ys, init } =>
          if let Val::S(v) = self.eval(init, env) {
            env.define(n, Val::Int(v.n));
            env.define(xs, Val::AI(v.xs));
            env.define(ys, Val::AI(v.ys));
          },
        StmtKind::ForRange { var, end, body } =>
          if let Val::Int(end) = self.eval(end, env) {
            for k in 0 .. end {
              let child = EnvFrame::new(Some(Rc::clone(env)));
              child.define(var, Val::Int(k));
              self.stmts(&body.stmts, &child);
            }
          },
        StmtKind::ForIn { var, iter, body } => {
          let items: Vec<Val> = match self.eval(iter, env) {
            Val::AI(xs) => xs.into_iter().map(Val::Int).collect(),
            Val::AS(rs) => rs.into_iter().map(Val::S).collect(),
            Val::Grid(rs) => rs.into_iter().map(Val::AI).collect(),
            _ => panic!("for-in non-array"),
          };
          for item in items {
            let child = EnvFrame::new(Some(Rc::clone(env)));
            child.define(var, item);
            self.stmts(&body.stmts, &child);
          }
        },
      }
    }

    fn pget(&mut self, v: Val, steps: &[Step], env: &EnvRef) -> Val {
      let Some((s, rest)) = steps.split_first() else {
        return v;
      };
      match (v, s) {
        (Val::S(x), Step::Field(Field::N)) => Val::Int(x.n),
        (Val::S(x), Step::Field(Field::Xs)) => self.pget(Val::AI(x.xs), rest, env),
        (Val::S(x), Step::Field(Field::Ys)) => self.pget(Val::AI(x.ys), rest, env),
        (Val::AI(xs), Step::Index(e)) => {
          let k = exp_int(self.eval(e, env)) as usize;
          self.pget(Val::Int(xs[k]), rest, env)
        },
        (Val::AS(rs), Step::Index(e)) => {
          let k = exp_int(self.eval(e, env)) as usize;
          self.pget(Val::S(rs[k].clone()), rest, env)
        },
        (Val::Grid(rs), Step::Index(e)) => {
          let k = exp_int(self.eval(e, env)) as usize;
          self.pget(Val::AI(rs[k].clone()), rest, env)
        },
        _ => panic!("bad path get"),
      }
    }

    fn pset(&mut self, v: Val, steps: &[Step], env: &EnvRef, new: Val) -> Val {
      let Some((s, rest)) = steps.split_first() else {
        return new;
      };
      match (v, s) {
        (Val::S(mut x), Step::Field(Field::N)) => {
          x.n = exp_int(new);
          Val::S(x)
        },
        (Val::S(mut x), Step::Field(Field::Xs)) => {
          x.xs = exp_ai(self.pset(Val::AI(x.xs), rest, env, new));
          Val::S(x)
        },
        (Val::S(mut x), Step::Field(Field::Ys)) => {
          x.ys = exp_ai(self.pset(Val::AI(x.ys), rest, env, new));
          Val::S(x)
        },
        (Val::AI(mut xs), Step::Index(e)) => {
          let k = exp_int(self.eval(e, env)) as usize;
          xs[k] = exp_int(self.pset(Val::Int(xs[k]), rest, env, new));
          Val::AI(xs)
        },
        (Val::AS(mut rs), Step::Index(e)) => {
          let k = exp_int(self.eval(e, env)) as usize;
          if let Val::S(x) = self.pset(Val::S(rs[k].clone()), rest, env, new) {
            rs[k] = x;
          }
          Val::AS(rs)
        },
        (Val::Grid(mut rs), Step::Index(e)) => {
          let k = exp_int(self.eval(e, env)) as usize;
          rs[k] = exp_ai(self.pset(Val::AI(rs[k].clone()), rest, env, new));
          Val::Grid(rs)
        },
        _ => panic!("bad path set"),
      }
    }

    fn assign_place(&mut self, place: &Expr, env: &EnvRef, v: Val) {
      match &place.kind {
        ExprKind::Var(n) => env.set(n, v),
        ExprKind::Field(o, f) => {
          let mut p = self.eval(o, env);
          match (&mut p, f) {
            (Val::S(x), Field::N) => x.n = exp_int(v),
            (Val::S(x), Field::Xs) => x.xs = exp_ai(v),
            (Val::S(x), Field::Ys) => x.ys = exp_ai(v),
            _ => panic!(),
          }
          self.assign_place(o, env, p);
        },
        ExprKind::Index(o, idx) => {
          let k = exp_int(self.eval(idx, env)) as usize;
          let mut p = self.eval(o, env);
          match &mut p {
            Val::AI(xs) => xs[k] = exp_int(v),
            Val::AS(rs) =>
              if let Val::S(x) = v {
                rs[k] = x;
              },
            Val::Grid(rs) => rs[k] = exp_ai(v),
            _ => panic!(),
          }
          self.assign_place(o, env, p);
        },
        _ => panic!("not a place"),
      }
    }

    fn eval(&mut self, e: &Expr, env: &EnvRef) -> Val {
      match &e.kind {
        ExprKind::Int(n) => Val::Int(*n),
        ExprKind::Bool(x) => Val::Bool(*x),
        ExprKind::Str(_) => Val::Unit,
        ExprKind::Var(n) => env.get(n),
        ExprKind::Field(o, f) => match (self.eval(o, env), f) {
          (Val::S(x), Field::N) => Val::Int(x.n),
          (Val::S(x), Field::Xs) => Val::AI(x.xs),
          (Val::S(x), Field::Ys) => Val::AI(x.ys),
          _ => panic!(),
        },
        ExprKind::Index(o, idx) => {
          let o = self.eval(o, env);
          let k = exp_int(self.eval(idx, env)) as usize;
          match o {
            Val::AI(xs) => Val::Int(xs[k]),
            Val::AS(rs) => Val::S(rs[k].clone()),
            Val::Grid(rs) => Val::AI(rs[k].clone()),
            _ => panic!(),
          }
        },
        ExprKind::Len(o) => Val::Int(match self.eval(o, env) {
          Val::AI(xs) => xs.len() as i64,
          Val::AS(rs) => rs.len() as i64,
          Val::Grid(rs) => rs.len() as i64,
          _ => panic!(),
        }),
        ExprKind::Bin(a, op, c) => match (self.eval(a, env), self.eval(c, env)) {
          (Val::Int(x), Val::Int(y)) => Val::Int(match *op {
            "+" => x + y,
            "-" => x - y,
            _ => x * y,
          }),
          _ => panic!(),
        },
        ExprKind::Cmp(a, op, c) => match (self.eval(a, env), self.eval(c, env)) {
          (Val::Int(x), Val::Int(y)) => Val::Bool(match *op {
            "<" => x < y,
            "<=" => x <= y,
            ">" => x > y,
            ">=" => x >= y,
            "==" => x == y,
            _ => x != y,
          }),
          (Val::Bool(x), Val::Bool(y)) => Val::Bool(if *op == "==" { x == y } else { x != y }),
          _ => panic!(),
        },
        ExprKind::And(xs) => {
          for x in xs {
            if matches!(self.eval(x, env), Val::Bool(false)) {
              return Val::Bool(false);
            }
          }
          Val::Bool(true)
        },
        ExprKind::Array(xs) => {
          let mut out = Vec::new();
          for x in xs {
            match x {
              ArrayElem::Value(v) => out.push(self.eval(v, env)),
              ArrayElem::Spread(v) => match self.eval(v, env) {
                Val::AI(xs) => out.extend(xs.into_iter().map(Val::Int)),
                Val::AS(rs) => out.extend(rs.into_iter().map(Val::S)),
                Val::Grid(rs) => out.extend(rs.into_iter().map(Val::AI)),
                _ => panic!(),
              },
            }
          }
          match e.ty {
            Ty::AI => Val::AI(out.into_iter().map(exp_int).collect()),
            Ty::AS => Val::AS(
              out
                .into_iter()
                .map(|v| if let Val::S(x) = v { x } else { panic!() })
                .collect(),
            ),
            Ty::Grid => Val::Grid(out.into_iter().map(exp_ai).collect()),
            _ => panic!(),
          }
        },
        ExprKind::Struct(n, xs, ys) => Val::S(SV {
          n: exp_int(self.eval(n, env)),
          xs: exp_ai(self.eval(xs, env)),
          ys: exp_ai(self.eval(ys, env)),
        }),
        ExprKind::Some(x) => Val::Opt(Some(exp_ai(self.eval(x, env)))),
        ExprKind::None => Val::Opt(None),
        ExprKind::MapGet(m, k) => match self.eval(m, env) {
          Val::Map(m) => Val::Opt(m.get(k).cloned()),
          _ => panic!(),
        },
        ExprKind::UnwrapOr(o, d) => match self.eval(o, env) {
          Val::Opt(Some(xs)) => Val::AI(xs),
          Val::Opt(None) => self.eval(d, env),
          _ => panic!(),
        },
        ExprKind::RefNew(x) => Val::Ref(Rc::new(RefCell::new(exp_ai(self.eval(x, env))))),
        ExprKind::Method(r, n, args) => self.method(r, n, args, env),
        ExprKind::Closure(params, body) => Val::Closure {
          params: params.clone(),
          body: (**body).clone(),
          env: Rc::clone(env),
        },
        ExprKind::Await(x) => self.eval(x, env),
        ExprKind::Handle(x, k) => {
          self.asks.push(*k);
          let v = self.eval(x, env);
          self.asks.pop();
          v
        },
        ExprKind::HandleFx { src, mode, ret, .. } => {
          let ty = src.ty;
          let arg = self.eval(src, env);
          match mode {
            FxMode::Resume | FxMode::Clause => {
              let mut v = arg;
              if *ret == 2 {
                fx_push(&mut v, ty, fx_ret_fresh(ty));
              }
              v
            },
            FxMode::Take => {
              let mut pa = arg.clone();
              fx_mutate(&mut pa, ty);
              let k = fx_len(&pa) as i64;
              Val::Int(match (&arg, ty) {
                (Val::AI(xs), _) if !xs.is_empty() => xs[0] * 10 + k,
                (Val::AS(rs), _) if !rs.is_empty() => rs[0].xs.len() as i64 * 10 + k,
                (Val::Grid(rs), _) if !rs.is_empty() => rs[0].len() as i64 * 10 + k,
                _ => k,
              })
            },
            FxMode::Put => {
              let mut pa = arg.clone();
              fx_mutate(&mut pa, ty);
              let mut v = arg;
              fx_push(&mut v, ty, fx_fresh(ty, fx_len(&pa) as i64));
              v
            },
          }
        },
        ExprKind::Call(n, args) => {
          let vals: Vec<Val> = args.iter().map(|x| self.eval(x, env)).collect();
          self.call(n, vals)
        },
        ExprKind::CallClosure(f, args) => {
          let f = self.eval(f, env);
          let vals: Vec<Val> = args.iter().map(|x| self.eval(x, env)).collect();
          self.call_closure(f, vals)
        },
        ExprKind::If(c, t, f) =>
          if matches!(self.eval(c, env), Val::Bool(true)) {
            self.eval(t, env)
          } else {
            self.eval(f, env)
          },
      }
    }

    fn method(&mut self, recv: &Expr, name: &str, args: &[Expr], env: &EnvRef) -> Val {
      match recv.ty {
        Ty::RefInts => {
          let cell = if let Val::Ref(c) = self.eval(recv, env) {
            c
          } else {
            panic!()
          };
          match name {
            "get" => Val::AI(cell.borrow().clone()),
            "set" => {
              let xs = exp_ai(self.eval(&args[0], env));
              *cell.borrow_mut() = xs;
              Val::Unit
            },
            _ => {
              let old = Val::AI(cell.borrow().clone());
              let f = self.eval(&args[0], env);
              let next = self.call_closure(f, vec![old]);
              *cell.borrow_mut() = exp_ai(next);
              Val::Unit
            },
          }
        },
        Ty::MapOfInts => {
          let mut map = if let Val::Map(m) = self.eval(recv, env) {
            m
          } else {
            panic!()
          };
          let key = if let ExprKind::Str(k) = &args[0].kind {
            k.clone()
          } else {
            panic!()
          };
          let res = match name {
            "set" => {
              let v = exp_ai(self.eval(&args[1], env));
              map.insert(key, v);
              Val::Map(map.clone())
            },
            "delete" => Val::Bool(map.remove(&key).is_some()),
            _ => {
              map.clear();
              Val::Unit
            },
          };
          self.assign_place(recv, env, Val::Map(map));
          res
        },
        Ty::OptionInts => match name {
          "isNone" => Val::Bool(matches!(self.eval(recv, env), Val::Opt(None))),
          "isSome" => Val::Bool(matches!(self.eval(recv, env), Val::Opt(Some(_)))),
          _ => match self.eval(recv, env) {
            Val::Opt(Some(xs)) => Val::AI(xs),
            Val::Opt(None) => self.eval(&args[0], env),
            _ => panic!(),
          },
        },
        ty => {
          if matches!(
            name,
            "push" | "unshift" | "pop" | "shift" | "splice" | "sort" | "reverse" | "fill"
          ) {
            let mut v = self.eval(recv, env);
            let res = self.mutate(&mut v, name, args, env);
            self.assign_place(recv, env, v);
            return res;
          }
          let v = self.eval(recv, env);
          match name {
            "slice" => {
              let s = args
                .first()
                .map_or(0, |x| exp_int(self.eval(x, env)))
                .max(0) as usize;
              let e = args
                .get(1)
                .map_or(usize::MAX, |x| exp_int(self.eval(x, env)).max(0) as usize);
              match v {
                Val::AI(xs) => Val::AI(xs[s.min(xs.len()) .. e.min(xs.len())].to_vec()),
                Val::AS(rs) => Val::AS(rs[s.min(rs.len()) .. e.min(rs.len())].to_vec()),
                Val::Grid(rs) => Val::Grid(rs[s.min(rs.len()) .. e.min(rs.len())].to_vec()),
                _ => panic!(),
              }
            },
            "filter" => {
              let f = self.eval(&args[0], env);
              let elems = self.elems(&v);
              let out: Vec<Val> = elems
                .into_iter()
                .filter(|x| {
                  matches!(
                    self.call_closure(f.clone(), vec![x.clone()]),
                    Val::Bool(true)
                  )
                })
                .collect();
              self.make_arr(ty, out)
            },
            "map" => {
              let f = self.eval(&args[0], env);
              let out: Vec<Val> = self
                .elems(&v)
                .into_iter()
                .map(|x| self.call_closure(f.clone(), vec![x]))
                .collect();
              self.make_arr(ty, out)
            },
            "toSorted" => {
              let f = self.eval(&args[0], env);
              let out = self.sort(self.elems(&v), &f);
              self.make_arr(ty, out)
            },
            _ => {
              let mut out = self.elems(&v);
              for a in args {
                let x = self.eval(a, env);
                out.extend(self.elems(&x));
              }
              self.make_arr(ty, out)
            },
          }
        },
      }
    }

    fn elems(&self, v: &Val) -> Vec<Val> {
      match v {
        Val::AI(xs) => xs.iter().map(|x| Val::Int(*x)).collect(),
        Val::AS(rs) => rs.iter().map(|x| Val::S(x.clone())).collect(),
        Val::Grid(rs) => rs.iter().map(|x| Val::AI(x.clone())).collect(),
        _ => panic!(),
      }
    }

    fn make_arr(&self, ty: Ty, xs: Vec<Val>) -> Val {
      match ty {
        Ty::AI => Val::AI(xs.into_iter().map(exp_int).collect()),
        Ty::AS => Val::AS(
          xs.into_iter()
            .map(|v| if let Val::S(x) = v { x } else { panic!() })
            .collect(),
        ),
        Ty::Grid => Val::Grid(xs.into_iter().map(exp_ai).collect()),
        _ => panic!(),
      }
    }

    fn sort(&mut self, mut xs: Vec<Val>, f: &Val) -> Vec<Val> {
      let mut k = 1;
      while k < xs.len() {
        let mut j = k;
        while j > 0 {
          if exp_int(self.call_closure(f.clone(), vec![xs[j - 1].clone(), xs[j].clone()])) <= 0 {
            break;
          }
          xs.swap(j - 1, j);
          j -= 1;
        }
        k += 1;
      }
      xs
    }

    fn mutate(&mut self, recv: &mut Val, name: &str, args: &[Expr], env: &EnvRef) -> Val {
      match recv {
        Val::AI(xs) => match name {
          "push" => {
            let v = exp_int(self.eval(&args[0], env));
            xs.push(v);
            Val::Int(xs.len() as i64)
          },
          "unshift" => {
            let v = exp_int(self.eval(&args[0], env));
            xs.insert(0, v);
            Val::Unit
          },
          "pop" => Val::Opt(xs.pop().map(|x| vec![x])),
          "shift" => Val::Opt(if xs.is_empty() {
            None
          } else {
            Some(vec![xs.remove(0)])
          }),
          "splice" => {
            let s = exp_int(self.eval(&args[0], env)).max(0) as usize;
            let d = exp_int(self.eval(&args[1], env)).max(0) as usize;
            let ins: Vec<i64> = args[2 ..]
              .iter()
              .map(|a| exp_int(self.eval(a, env)))
              .collect();
            let s = s.min(xs.len());
            let e = (s + d).min(xs.len());
            Val::AI(xs.splice(s .. e, ins).collect())
          },
          "sort" => {
            let f = self.eval(&args[0], env);
            let out = self.sort(xs.iter().map(|x| Val::Int(*x)).collect(), &f);
            *xs = out.into_iter().map(exp_int).collect();
            Val::Unit
          },
          "reverse" => {
            xs.reverse();
            Val::Unit
          },
          "fill" => {
            let v = exp_int(self.eval(&args[0], env));
            xs.fill(v);
            Val::Unit
          },
          _ => panic!(),
        },
        Val::AS(rs) => match name {
          "push" => {
            if let Val::S(x) = self.eval(&args[0], env) {
              rs.push(x);
            }
            Val::Unit
          },
          "unshift" => {
            if let Val::S(x) = self.eval(&args[0], env) {
              rs.insert(0, x);
            }
            Val::Unit
          },
          "pop" => {
            let _ = rs.pop();
            Val::Unit
          },
          "shift" => {
            if !rs.is_empty() {
              rs.remove(0);
            }
            Val::Unit
          },
          "splice" => {
            let s = exp_int(self.eval(&args[0], env)).max(0) as usize;
            let d = exp_int(self.eval(&args[1], env)).max(0) as usize;
            let mut ins = Vec::new();
            for a in &args[2 ..] {
              if let Val::S(x) = self.eval(a, env) {
                ins.push(x);
              }
            }
            let s = s.min(rs.len());
            let e = (s + d).min(rs.len());
            rs.splice(s .. e, ins).for_each(drop);
            Val::Unit
          },
          "sort" => {
            let f = self.eval(&args[0], env);
            let out = self.sort(rs.iter().map(|x| Val::S(x.clone())).collect(), &f);
            *rs = out
              .into_iter()
              .map(|v| if let Val::S(x) = v { x } else { panic!() })
              .collect();
            Val::Unit
          },
          "reverse" => {
            rs.reverse();
            Val::Unit
          },
          "fill" => {
            if let Val::S(x) = self.eval(&args[0], env) {
              rs.fill(x);
            }
            Val::Unit
          },
          _ => panic!(),
        },
        Val::Grid(rs) => match name {
          "push" => {
            let v = exp_ai(self.eval(&args[0], env));
            rs.push(v);
            Val::Unit
          },
          "unshift" => {
            let v = exp_ai(self.eval(&args[0], env));
            rs.insert(0, v);
            Val::Unit
          },
          "pop" => {
            let _ = rs.pop();
            Val::Unit
          },
          "shift" => {
            if !rs.is_empty() {
              rs.remove(0);
            }
            Val::Unit
          },
          "splice" => {
            let s = exp_int(self.eval(&args[0], env)).max(0) as usize;
            let d = exp_int(self.eval(&args[1], env)).max(0) as usize;
            let ins: Vec<Vec<i64>> = args[2 ..]
              .iter()
              .map(|a| exp_ai(self.eval(a, env)))
              .collect();
            let s = s.min(rs.len());
            let e = (s + d).min(rs.len());
            rs.splice(s .. e, ins).for_each(drop);
            Val::Unit
          },
          "sort" => {
            let f = self.eval(&args[0], env);
            let out = self.sort(rs.iter().map(|x| Val::AI(x.clone())).collect(), &f);
            *rs = out.into_iter().map(exp_ai).collect();
            Val::Unit
          },
          "reverse" => {
            rs.reverse();
            Val::Unit
          },
          "fill" => {
            let v = exp_ai(self.eval(&args[0], env));
            rs.fill(v);
            Val::Unit
          },
          _ => panic!(),
        },
        _ => panic!(),
      }
    }

    fn call_closure(&mut self, f: Val, args: Vec<Val>) -> Val {
      if let Val::Closure { params, body, env } = f {
        let call_env = EnvFrame::new(Some(env));
        for ((n, _), v) in params.iter().zip(args) {
          call_env.define(n, v);
        }
        self.block(&body, &call_env)
      } else {
        panic!("call of non-closure")
      }
    }

    fn call(&mut self, name: &str, a: Vec<Val>) -> Val {
      let ask = || *self.asks.last().expect("ask outside handle");
      match name {
        "__map" => Val::Map(BTreeMap::new()),
        "tick" | "hIdS" | "hIdAI" | "hIdAS" | "hIdAAI" | "asyncIdS" | "asyncIdAI" | "asyncIdAS" =>
          a[0].clone(),
        "askOnce" => Val::Int(ask()),
        "hWrapS" =>
          if let Val::S(p) = &a[0] {
            Val::S(SV {
              n: 0,
              xs: p.xs.clone(),
              ys: p.ys.clone(),
            })
          } else {
            panic!()
          },
        "hKeepS" =>
          if let Val::S(p) = &a[0] {
            Val::AS(vec![p.clone(), SV {
              n: 9,
              xs: vec![],
              ys: vec![],
            }])
          } else {
            panic!()
          },
        "hKeepAI" => exp_ai_pack(a[0].clone()),
        "hBumpS" =>
          if let Val::S(mut p) = a[0].clone() {
            p.n += 1;
            p.xs.push(7);
            Val::S(p)
          } else {
            panic!()
          },
        "hBumpRows" =>
          if let Val::AS(mut rs) = a[0].clone() {
            for r in &mut rs {
              r.n += 1;
              r.xs.push(3);
            }
            Val::AS(rs)
          } else {
            panic!()
          },
        "hEarly" =>
          if let (Val::S(p), Val::Bool(flag)) = (&a[0], &a[1]) {
            let mut q = p.clone();
            if *flag {
              q.n += 10;
              q.xs.push(1);
            } else {
              q.n += 20;
              q.xs.push(2);
            }
            Val::S(q)
          } else {
            panic!()
          },
        "ctlBetweenS" | "asyncBetweenS" =>
          if let Val::S(p) = &a[0] {
            let mut q = p.clone();
            let old = q.clone();
            let k = if name == "asyncBetweenS" { 1 } else { ask() };
            q.n += k;
            q.xs.push(k);
            Val::AS(vec![old, q])
          } else {
            panic!()
          },
        "mapAskAI" =>
          if let Val::AI(xs) = &a[0] {
            let k = ask();
            Val::AI(xs.iter().map(|x| x + k).collect())
          } else {
            panic!()
          },
        "filterAskAI" =>
          if let Val::AI(xs) = &a[0] {
            let k = ask();
            Val::AI(xs.iter().copied().filter(|x| x + k > 0).collect())
          } else {
            panic!()
          },
        "mapAwaitAI" =>
          if let Val::AI(xs) = &a[0] {
            Val::AI(xs.iter().map(|x| x + x).collect())
          } else {
            panic!()
          },
        "filterAwaitAI" =>
          if let Val::AI(xs) = &a[0] {
            Val::AI(xs.iter().copied().filter(|x| x + x > 0).collect())
          } else {
            panic!()
          },
        "mapAskAS" =>
          if let Val::AS(rs) = &a[0] {
            let _ = ask();
            Val::AS(rs.clone())
          } else {
            panic!()
          },
        "filterAskAS" =>
          if let Val::AS(rs) = &a[0] {
            if ask() > 0 {
              Val::AS(rs.clone())
            } else {
              Val::AS(vec![])
            }
          } else {
            panic!()
          },
        "mapAwaitAS" =>
          if let Val::AS(rs) = &a[0] {
            Val::AS(
              rs.iter()
                .map(|r| SV {
                  n: r.n * 2,
                  xs: r.xs.clone(),
                  ys: r.ys.clone(),
                })
                .collect(),
            )
          } else {
            panic!()
          },
        "filterAwaitAS" =>
          if let Val::AS(rs) = &a[0] {
            Val::AS(rs.iter().filter(|r| r.n * 2 > 0).cloned().collect())
          } else {
            panic!()
          },
        _ => panic!("unknown fn {name}"),
      }
    }
  }
  fn fx_len(v: &Val) -> usize {
    match v {
      Val::AI(xs) => xs.len(),
      Val::AS(rs) => rs.len(),
      Val::Grid(rs) => rs.len(),
      _ => panic!("fx_len on non-array"),
    }
  }
  fn fx_ret_fresh(ty: Ty) -> Val {
    match ty {
      Ty::AI => Val::Int(9),
      Ty::AS => Val::S(SV {
        n: 7,
        xs: vec![7],
        ys: vec![],
      }),
      _ => Val::AI(vec![7]),
    }
  }
  fn fx_fresh(ty: Ty, k: i64) -> Val {
    match ty {
      Ty::AI => Val::Int(k),
      Ty::AS => Val::S(SV {
        n: k,
        xs: vec![],
        ys: vec![],
      }),
      _ => Val::AI(vec![k]),
    }
  }
  fn fx_push(v: &mut Val, ty: Ty, elem: Val) {
    match (v, ty, elem) {
      (Val::AI(xs), _, Val::Int(x)) => xs.push(x),
      (Val::AS(rs), _, Val::S(x)) => rs.push(x),
      (Val::Grid(rs), _, Val::AI(x)) => rs.push(x),
      _ => panic!("fx_push mismatch"),
    }
  }
  fn fx_mutate(pa: &mut Val, ty: Ty) {
    match (pa, ty) {
      (Val::AI(xs), Ty::AI) => xs.push(9),
      (Val::AS(rs), Ty::AS) =>
        if let Some(r) = rs.first_mut() {
          r.xs.push(9);
        },
      (Val::Grid(rs), Ty::Grid) =>
        if let Some(r) = rs.first_mut() {
          r.push(9);
        },
      _ => panic!("fx_mutate mismatch"),
    }
  }
  fn exp_ai_pack(v: Val) -> Val {
    Val::Grid(vec![exp_ai(v)])
  }
  // ---------- generator ----------
  #[derive(Clone)]
  struct Rng(u64);
  impl Rng {
    const fn new(seed: u64) -> Self {
      Self(seed.wrapping_add(0x9e37_79b9_7f4a_7c15) | 1)
    }

    const fn next(&mut self) -> u64 {
      let mut x = self.0;
      x ^= x >> 12;
      x ^= x << 25;
      x ^= x >> 27;
      self.0 = x;
      x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    const fn range(&mut self, hi: u64) -> u64 {
      self.next() % hi
    }

    fn picks<T: Clone>(&mut self, xs: &[T]) -> T {
      xs[self.range(xs.len() as u64) as usize].clone()
    }

    const fn chance(&mut self, p: u64) -> bool {
      self.range(100) < p
    }
  }
  #[derive(Clone)]
  struct Bind {
    name: String,
    ty: Ty,
    mutable: bool,
  }
  struct Gen {
    rng: Rng,
    env: Vec<Bind>,
    fresh: usize,
    id: usize,
  }
  impl Gen {
    const fn new(seed: u64, id: usize) -> Self {
      Self {
        rng: Rng::new(seed),
        env: Vec::new(),
        fresh: 0,
        id,
      }
    }

    fn fresh_name(&mut self, base: &str) -> String {
      self.fresh += 1;
      format!("{base}{}", self.fresh)
    }

    fn log(&self) -> Vec<(String, Ty)> {
      let mut v: Vec<_> = self.env.iter().map(|b| (b.name.clone(), b.ty)).collect();
      v.sort_by(|a, b| a.0.cmp(&b.0));
      v
    }

    fn push(&mut self, stmts: &mut Vec<Stmt>, kind: StmtKind) {
      stmts.push(Stmt {
        kind,
        log: self.log(),
      });
    }

    fn let_(&mut self, stmts: &mut Vec<Stmt>, name: String, ty: Ty, mutable: bool, init: Expr) {
      self.env.push(Bind {
        name: name.clone(),
        ty,
        mutable,
      });
      self.push(stmts, StmtKind::Let {
        name,
        ty,
        mutable,
        init,
      });
    }

    fn let_f(&mut self, stmts: &mut Vec<Stmt>, base: &str, ty: Ty, mutable: bool, init: Expr) {
      let n = self.fresh_name(base);
      self.let_(stmts, n, ty, mutable, init);
    }

    fn expr(&mut self, stmts: &mut Vec<Stmt>, e: Expr) {
      self.push(stmts, StmtKind::Expr(e));
    }

    fn assign(
      &mut self,
      stmts: &mut Vec<Stmt>,
      p: Path,
      op: &'static str,
      rhs: Expr,
      guards: Vec<Expr>,
    ) {
      let inner = Stmt {
        kind: StmtKind::Assign { path: p, op, rhs },
        log: self.log(),
      };
      self.guarded(stmts, guards, inner);
    }

    fn guarded(&mut self, stmts: &mut Vec<Stmt>, guards: Vec<Expr>, inner: Stmt) {
      if guards.is_empty() {
        stmts.push(inner);
      } else {
        let cond = if guards.len() == 1 {
          guards.into_iter().next().unwrap()
        } else {
          ex(Ty::Bool, ExprKind::And(guards))
        };
        self.push(stmts, StmtKind::If {
          cond,
          then: Block {
            stmts: vec![inner],
            tail: None,
          },
          else_: None,
        });
      }
    }

    fn find(&self, ty: Ty, mutable: bool) -> Option<Bind> {
      self
        .env
        .iter()
        .find(|b| b.ty == ty && (!mutable || b.mutable))
        .cloned()
    }

    fn v(&self, name: &str) -> Expr {
      let ty = self.env.iter().find(|b| b.name == name).unwrap().ty;
      var(name, ty)
    }

    fn gen_int(&mut self, depth: u8) -> Expr {
      if depth == 0 || self.rng.chance(40) {
        if self.rng.chance(50)
          && let Some(b) = self.find(Ty::Int, false)
        {
          return var(&b.name, Ty::Int);
        }
        return i(self.rng.range(6) as i64);
      }
      match self.rng.range(6) {
        0 => self.gen_expr(Ty::S, depth - 1).pipe_n(),
        1 => len(self.gen_expr(Ty::AI, depth - 1)),
        2 | 3 => bin(
          self.gen_int(depth - 1),
          self.rng.picks(&["+", "-", "*"]),
          self.gen_int(depth - 1),
        ),
        4 => {
          let b = self.find(Ty::AI, false);
          if let Some(b) = b {
            let a = var(&b.name, Ty::AI);
            let cond = cmp(len(a.clone()), ">", i(0));
            ex(
              Ty::Int,
              ExprKind::If(
                Box::new(cond),
                Box::new(index(a, i(0), Ty::Int)),
                Box::new(self.gen_int(depth - 1)),
              ),
            )
          } else {
            i(0)
          }
        },
        _ => i(self.rng.range(9) as i64),
      }
    }

    fn gen_bool(&mut self, depth: u8) -> Expr {
      if depth == 0 || self.rng.chance(30) {
        if self.rng.chance(50)
          && let Some(b) = self.find(Ty::Bool, false)
        {
          return var(&b.name, Ty::Bool);
        }
        return b(self.rng.chance(50));
      }
      if self.rng.chance(70) {
        let op = self.rng.picks(&["<", "<=", ">", ">=", "==", "!="]);
        cmp(self.gen_int(depth - 1), op, self.gen_int(depth - 1))
      } else if let Some(b) = self.find(Ty::AI, false) {
        let op = self.rng.picks(&["<", "<=", ">", ">="]);
        cmp(len(var(&b.name, Ty::AI)), op, i(self.rng.range(3) as i64))
      } else {
        b(self.rng.chance(50))
      }
    }

    fn predicate(&mut self, elem: Ty) -> Expr {
      let p = self.fresh_name("px");
      let v = var(&p, elem);
      let lhs = match elem {
        Ty::Int => v,
        Ty::S => field(v, Field::N),
        Ty::AI => len(v),
        _ => unreachable!(),
      };
      let pred = cmp(lhs, ">", i(1));
      let body = Block {
        stmts: Vec::new(),
        tail: Some(pred),
      };
      ex(Ty::FnS, ExprKind::Closure(vec![(p, elem)], Box::new(body)))
    }

    fn mapper(&mut self, elem: Ty) -> Expr {
      let p = self.fresh_name("mx");
      let v = var(&p, elem);
      let body = match elem {
        Ty::Int => bin(v, "+", i(1)),
        Ty::S => mk_s(
          bin(field(v.clone(), Field::N), "+", i(1)),
          field(v.clone(), Field::Xs),
          field(v, Field::Ys),
        ),
        Ty::AI => arr(Ty::AI, vec![ArrayElem::Spread(v), ArrayElem::Value(i(9))]),
        _ => unreachable!(),
      };
      let block = Block {
        stmts: Vec::new(),
        tail: Some(body),
      };
      ex(Ty::FnS, ExprKind::Closure(vec![(p, elem)], Box::new(block)))
    }

    fn comparator(&mut self, elem: Ty) -> Expr {
      let a = self.fresh_name("ca");
      let c = self.fresh_name("cb");
      let get = |n: &str| match elem {
        Ty::Int => var(n, Ty::Int),
        Ty::S => field(var(n, Ty::S), Field::N),
        Ty::AI => len(var(n, Ty::AI)),
        _ => unreachable!(),
      };
      let body = bin(get(&a), "-", get(&c));
      let block = Block {
        stmts: Vec::new(),
        tail: Some(body),
      };
      ex(
        Ty::FnS,
        ExprKind::Closure(vec![(a, elem), (c, elem)], Box::new(block)),
      )
    }

    fn gen_expr(&mut self, ty: Ty, depth: u8) -> Expr {
      if depth == 0 {
        return self.base(ty);
      }
      let ch = self.rng.range(100);
      match ty {
        Ty::Int => self.gen_int(depth),
        Ty::Bool => self.gen_bool(depth),
        Ty::S => match ch {
          0 ..= 24 =>
            if let Some(b) = self.find(Ty::AS, false) {
              let a = var(&b.name, Ty::AS);
              let cond = cmp(len(a.clone()), ">", i(0));
              ex(
                Ty::S,
                ExprKind::If(
                  Box::new(cond),
                  Box::new(index(a, i(0), Ty::S)),
                  Box::new(fresh_s(0)),
                ),
              )
            } else {
              self.gen_expr(Ty::S, 0)
            },
          25 ..= 45 => mk_s(
            self.gen_int(depth - 1),
            self.gen_expr(Ty::AI, depth - 1),
            self.gen_expr(Ty::AI, depth - 1),
          ),
          46 ..= 62 => call("hWrapS", vec![self.gen_expr(Ty::S, 0)], Ty::S),
          63 ..= 74 => call("hIdS", vec![self.gen_expr(Ty::S, 0)], Ty::S),
          75 ..= 84 => call("hBumpS", vec![self.gen_expr(Ty::S, 0)], Ty::S),
          _ => self.gen_expr(Ty::S, 0),
        },
        Ty::AI => match ch {
          0 ..= 22 => arr(
            Ty::AI,
            (0 ..= self.rng.range(2))
              .map(|_| ArrayElem::Value(self.gen_int(depth - 1)))
              .collect(),
          ),
          23 ..= 36 => self.place_ai(),
          37 ..= 43 => {
            let s = self.gen_expr(Ty::AI, 0);
            meth(s, "slice", vec![i(0), i(2)], Ty::AI)
          },
          44 ..= 50 => {
            let s = self.gen_expr(Ty::AI, 0);
            let p = self.predicate(Ty::Int);
            meth(s, "filter", vec![p], Ty::AI)
          },
          51 ..= 57 => {
            let s = self.gen_expr(Ty::AI, 0);
            let p = self.mapper(Ty::Int);
            meth(s, "map", vec![p], Ty::AI)
          },
          58 ..= 64 => {
            let s = self.gen_expr(Ty::AI, 0);
            let e = arr(Ty::AI, vec![ArrayElem::Value(self.gen_int(0))]);
            meth(s, "concat", vec![e], Ty::AI)
          },
          65 ..= 71 => {
            let s = self.gen_expr(Ty::AI, 0);
            let p = self.comparator(Ty::Int);
            meth(s, "toSorted", vec![p], Ty::AI)
          },
          72 ..= 79 => arr(Ty::AI, vec![
            ArrayElem::Spread(self.gen_expr(Ty::AI, 0)),
            ArrayElem::Value(self.gen_int(0)),
          ]),
          80 ..= 86 =>
            if let Some(m) = self.find(Ty::MapOfInts, false) {
              let get = ex(
                Ty::OptionInts,
                ExprKind::MapGet(Box::new(var(&m.name, Ty::MapOfInts)), "a".to_owned()),
              );
              ex(
                Ty::AI,
                ExprKind::UnwrapOr(Box::new(get), Box::new(arr(Ty::AI, vec![]))),
              )
            } else {
              arr(Ty::AI, vec![])
            },
          87 ..= 92 =>
            if let Some(o) = self.find(Ty::OptionInts, false) {
              ex(
                Ty::AI,
                ExprKind::UnwrapOr(
                  Box::new(var(&o.name, Ty::OptionInts)),
                  Box::new(arr(Ty::AI, vec![])),
                ),
              )
            } else {
              arr(Ty::AI, vec![])
            },
          93 ..= 97 =>
            if let Some(r) = self.find(Ty::RefInts, false) {
              meth(var(&r.name, Ty::RefInts), "get", vec![], Ty::AI)
            } else {
              arr(Ty::AI, vec![])
            },
          _ => call("hIdAI", vec![self.gen_expr(Ty::AI, 0)], Ty::AI),
        },
        Ty::AS => match ch {
          0 ..= 28 => arr(
            Ty::AS,
            (0 ..= self.rng.range(2))
              .map(|_| ArrayElem::Value(self.gen_expr(Ty::S, 0)))
              .collect(),
          ),
          29 ..= 43 => {
            let s = self.gen_expr(Ty::AS, 0);
            let p = self.predicate(Ty::S);
            meth(s, "filter", vec![p], Ty::AS)
          },
          44 ..= 58 => {
            let s = self.gen_expr(Ty::AS, 0);
            let p = self.mapper(Ty::S);
            meth(s, "map", vec![p], Ty::AS)
          },
          59 ..= 72 => {
            let s = self.gen_expr(Ty::AS, 0);
            let e = arr(Ty::AS, vec![ArrayElem::Value(self.gen_expr(Ty::S, 0))]);
            meth(s, "concat", vec![e], Ty::AS)
          },
          73 ..= 85 => {
            let s = self.gen_expr(Ty::AS, 0);
            let p = self.comparator(Ty::S);
            meth(s, "toSorted", vec![p], Ty::AS)
          },
          86 ..= 95 => arr(Ty::AS, vec![
            ArrayElem::Spread(self.gen_expr(Ty::AS, 0)),
            ArrayElem::Value(self.gen_expr(Ty::S, 0)),
          ]),
          _ => call("hKeepS", vec![self.gen_expr(Ty::S, 0)], Ty::AS),
        },
        Ty::Grid => match ch {
          0 ..= 28 => arr(
            Ty::Grid,
            (0 ..= self.rng.range(2))
              .map(|_| ArrayElem::Value(arr(Ty::AI, vec![ArrayElem::Value(self.gen_int(0))])))
              .collect(),
          ),
          29 ..= 43 => {
            let s = self.gen_expr(Ty::Grid, 0);
            let p = self.predicate(Ty::AI);
            meth(s, "filter", vec![p], Ty::Grid)
          },
          44 ..= 58 => {
            let s = self.gen_expr(Ty::Grid, 0);
            let p = self.mapper(Ty::AI);
            meth(s, "map", vec![p], Ty::Grid)
          },
          59 ..= 72 => {
            let s = self.gen_expr(Ty::Grid, 0);
            let e = arr(Ty::Grid, vec![ArrayElem::Value(arr(Ty::AI, vec![]))]);
            meth(s, "concat", vec![e], Ty::Grid)
          },
          73 ..= 85 => {
            let s = self.gen_expr(Ty::Grid, 0);
            let p = self.comparator(Ty::AI);
            meth(s, "toSorted", vec![p], Ty::Grid)
          },
          86 ..= 95 => arr(Ty::Grid, vec![
            ArrayElem::Spread(self.gen_expr(Ty::Grid, 0)),
            ArrayElem::Value(arr(Ty::AI, vec![])),
          ]),
          _ => call("hKeepAI", vec![self.gen_expr(Ty::AI, 0)], Ty::Grid),
        },
        Ty::MapOfInts =>
          if ch < 40 {
            ex(Ty::MapOfInts, ExprKind::Call("__map".to_owned(), vec![]))
          } else {
            self.base(Ty::MapOfInts)
          },
        Ty::OptionInts => match ch {
          0 ..= 25 => ex(
            Ty::OptionInts,
            ExprKind::Some(Box::new(self.gen_expr(Ty::AI, depth - 1))),
          ),
          26 ..= 45 => ex(Ty::OptionInts, ExprKind::None),
          46 ..= 80 =>
            if let Some(m) = self.find(Ty::MapOfInts, false) {
              ex(
                Ty::OptionInts,
                ExprKind::MapGet(
                  Box::new(var(&m.name, Ty::MapOfInts)),
                  self.rng.picks(&["a", "b", "c"]).to_owned(),
                ),
              )
            } else {
              ex(Ty::OptionInts, ExprKind::None)
            },
          _ => self.base(Ty::OptionInts),
        },
        Ty::RefInts => self.base(Ty::RefInts),
        _ => {
          let mut e = self.base(ty);
          if let ExprKind::Closure(_, b) = &mut e.kind {
            b.tail = Some(self.gen_expr(ty.fn_of().unwrap(), 0));
          }
          e
        },
      }
    }

    fn place_ai(&mut self) -> Expr {
      if self.rng.chance(50)
        && let Some(s) = self.find(Ty::S, false)
      {
        return field(var(&s.name, Ty::S), self.rng.picks(&[Field::Xs, Field::Ys]));
      }
      if let Some(b) = self.find(Ty::AI, false) {
        return var(&b.name, Ty::AI);
      }
      arr(Ty::AI, vec![])
    }

    fn base(&mut self, ty: Ty) -> Expr {
      let pick_var = |g: &Self, ty: Ty| {
        if g.rng.clone().chance(60) {
          g.env.iter().find(|b| b.ty == ty).map(|b| var(&b.name, ty))
        } else {
          None
        }
      };
      match ty {
        Ty::Int => pick_var(self, Ty::Int).unwrap_or_else(|| i(self.rng.range(6) as i64)),
        Ty::Bool => pick_var(self, Ty::Bool).unwrap_or_else(|| b(self.rng.chance(50))),
        Ty::S => pick_var(self, Ty::S).unwrap_or_else(|| fresh_s(self.rng.range(3) as i64)),
        Ty::AI =>
          pick_var(self, Ty::AI).unwrap_or_else(|| arr(Ty::AI, vec![ArrayElem::Value(i(1))])),
        Ty::AS => pick_var(self, Ty::AS).unwrap_or_else(|| arr(Ty::AS, vec![])),
        Ty::Grid => pick_var(self, Ty::Grid)
          .unwrap_or_else(|| arr(Ty::Grid, vec![ArrayElem::Value(arr(Ty::AI, vec![]))])),
        Ty::MapOfInts => pick_var(self, Ty::MapOfInts)
          .unwrap_or_else(|| ex(Ty::MapOfInts, ExprKind::Call("__map".to_owned(), vec![]))),
        Ty::OptionInts =>
          pick_var(self, Ty::OptionInts).unwrap_or_else(|| ex(Ty::OptionInts, ExprKind::None)),
        Ty::RefInts => pick_var(self, Ty::RefInts)
          .unwrap_or_else(|| ex(Ty::RefInts, ExprKind::RefNew(Box::new(arr(Ty::AI, vec![]))))),
        _ => ex(
          ty,
          ExprKind::Closure(
            Vec::new(),
            Box::new(Block {
              stmts: Vec::new(),
              tail: None,
            }),
          ),
        ),
      }
    }

    fn place_expr(&mut self) -> Expr {
      let cands: Vec<Bind> = self
        .env
        .iter()
        .filter(|b| {
          matches!(
            b.ty,
            Ty::Int
              | Ty::Bool
              | Ty::S
              | Ty::AI
              | Ty::AS
              | Ty::Grid
              | Ty::MapOfInts
              | Ty::OptionInts
              | Ty::RefInts
          )
        })
        .cloned()
        .collect();
      let b = self.rng.picks(&cands);
      match b.ty {
        Ty::S if self.rng.chance(50) => field(
          var(&b.name, Ty::S),
          self.rng.picks(&[Field::N, Field::Xs, Field::Ys]),
        ),
        Ty::AI | Ty::AS | Ty::Grid if self.rng.chance(40) => {
          let e = match b.ty {
            Ty::AI => Ty::Int,
            Ty::AS => Ty::S,
            _ => Ty::AI,
          };
          let a = var(&b.name, b.ty);
          let c = cmp(len(a.clone()), ">", i(0));
          ex(
            e,
            ExprKind::If(
              Box::new(c),
              Box::new(index(a, i(0), e)),
              Box::new(fresh_elem(e)),
            ),
          )
        },
        _ => var(&b.name, b.ty),
      }
    }

    fn build_path(&mut self, allow_root: bool, only_int: bool) -> Option<(Path, Vec<Expr>)> {
      let mut cands: Vec<Bind> = self
        .env
        .iter()
        .filter(|b| {
          b.mutable
            && matches!(b.ty, Ty::Int | Ty::S | Ty::AI | Ty::AS | Ty::Grid)
            && (!only_int || matches!(b.ty, Ty::Int | Ty::S | Ty::AS | Ty::Grid))
        })
        .cloned()
        .collect();
      if cands.is_empty() {
        return None;
      }
      let root = self.rng.picks(&cands);
      cands.clear();
      let (mut ty, mut roots) = (root.ty, var(&root.name, root.ty));
      let (mut steps, mut guards, mut prefix) = (Vec::new(), Vec::new(), roots.clone());
      while steps.len() < 3 {
        let next = match ty {
          Ty::S => {
            let f = self.rng.picks(&[Field::N, Field::Xs, Field::Ys]);
            roots = field(roots.clone(), f);
            Some((Step::Field(f), f.ty(), roots.clone()))
          },
          Ty::AI | Ty::AS | Ty::Grid => {
            let k = self.rng.range(2) as i64;
            guards.push(cmp(len(prefix.clone()), ">", i(k)));
            let ety = match ty {
              Ty::AI => Ty::Int,
              Ty::AS => Ty::S,
              _ => Ty::AI,
            };
            roots = index(roots.clone(), i(k), ety);
            Some((Step::Index(i(k)), ety, roots.clone()))
          },
          _ => None,
        };
        let Some((step, nty, np)) = next else { break };
        steps.push(step);
        ty = nty;
        prefix = np;
        if ty == Ty::Int && (!only_int || self.rng.chance(80)) {
          break;
        }
        if !only_int && !steps.is_empty() && self.rng.chance(45) {
          break;
        }
      }
      if (steps.is_empty() && !allow_root) || (only_int && ty != Ty::Int) {
        return None;
      }
      let _ = prefix;
      Some((path(&root.name, steps, ty), guards))
    }

    fn array_path(&mut self) -> Option<(Path, Vec<Expr>)> {
      let mut cands: Vec<Bind> = self
        .env
        .iter()
        .filter(|b| b.mutable && matches!(b.ty, Ty::S | Ty::AI | Ty::AS | Ty::Grid))
        .cloned()
        .collect();
      if cands.is_empty() {
        return None;
      }
      if self.rng.chance(50) {
        cands.sort_by_key(|b| i32::from(b.ty != Ty::S));
      }
      let root = self.rng.picks(&cands);
      let (mut ty, mut e, mut steps, mut guards) =
        (root.ty, var(&root.name, root.ty), Vec::new(), Vec::new());
      while steps.len() < 3 {
        match ty {
          Ty::AI => return Some((path(&root.name, steps, Ty::AI), guards)),
          Ty::S => {
            let f = self.rng.picks(&[Field::Xs, Field::Ys]);
            steps.push(Step::Field(f));
            e = field(e, f);
            ty = Ty::AI;
          },
          Ty::AS | Ty::Grid => {
            let k = self.rng.range(2) as i64;
            guards.push(cmp(len(e.clone()), ">", i(k)));
            steps.push(Step::Index(i(k)));
            let nty = if ty == Ty::AS { Ty::S } else { Ty::AI };
            e = index(e, i(k), nty);
            ty = nty;
          },
          _ => return None,
        }
      }
      if ty == Ty::AI {
        Some((path(&root.name, steps, Ty::AI), guards))
      } else {
        None
      }
    }

    fn path_expr(&self, p: &Path) -> Expr {
      let mut e = self.v(&p.root);
      for s in &p.steps {
        e = match s {
          Step::Field(f) => field(e, *f),
          Step::Index(x) => {
            let nty = match e.ty {
              Ty::AI => Ty::Int,
              Ty::AS => Ty::S,
              _ => Ty::AI,
            };
            index(e, x.clone(), nty)
          },
        };
      }
      e
    }

    fn touch(&mut self, stmts: &mut Vec<Stmt>, root: &str, ty: Ty, k: i64) {
      match ty {
        Ty::S => {
          self.assign(
            stmts,
            path(root, vec![Step::Field(Field::N)], Ty::Int),
            "+=",
            i(k),
            vec![],
          );
          self.expr(
            stmts,
            meth(
              field(var(root, Ty::S), Field::Xs),
              "push",
              vec![i(k)],
              Ty::Int,
            ),
          );
        },
        Ty::AI => self.expr(stmts, meth(var(root, Ty::AI), "push", vec![i(k)], Ty::Int)),
        Ty::AS => {
          let g = cmp(len(var(root, Ty::AS)), ">", i(0));
          self.assign(
            stmts,
            path(
              root,
              vec![Step::Index(i(0)), Step::Field(Field::N)],
              Ty::Int,
            ),
            "+=",
            i(k),
            vec![g],
          );
        },
        Ty::Grid => {
          let g = cmp(len(var(root, Ty::Grid)), ">", i(0));
          self.expr(
            stmts,
            meth(
              index(var(root, Ty::Grid), i(0), Ty::AI),
              "push",
              vec![i(k)],
              Ty::Int,
            ),
          );
          let _ = g;
        },
        _ => {},
      }
    }

    fn gen_program(&mut self, spec: &ProgramSpec) -> Vec<Stmt> {
      let mut st = Vec::new();
      self.let_(
        &mut st,
        "s".to_owned(),
        Ty::S,
        true,
        fresh_s(1 + (spec.seed % 3) as i64),
      );
      self.let_(
        &mut st,
        "rows".to_owned(),
        Ty::AS,
        true,
        arr(Ty::AS, vec![
          ArrayElem::Value(mk_s(
            i(2),
            arr(Ty::AI, vec![ArrayElem::Value(i(4))]),
            arr(Ty::AI, vec![]),
          )),
          ArrayElem::Value(mk_s(
            i(3),
            arr(Ty::AI, vec![ArrayElem::Value(i(5)), ArrayElem::Value(i(6))]),
            arr(Ty::AI, vec![ArrayElem::Value(i(7))]),
          )),
        ]),
      );
      self.let_(
        &mut st,
        "xs".to_owned(),
        Ty::AI,
        true,
        arr(Ty::AI, vec![
          ArrayElem::Value(i(1)),
          ArrayElem::Value(i(2)),
          ArrayElem::Value(i(3)),
        ]),
      );
      self.let_(
        &mut st,
        "grid".to_owned(),
        Ty::Grid,
        true,
        arr(Ty::Grid, vec![
          ArrayElem::Value(arr(Ty::AI, vec![
            ArrayElem::Value(i(1)),
            ArrayElem::Value(i(2)),
          ])),
          ArrayElem::Value(arr(Ty::AI, vec![ArrayElem::Value(i(3))])),
        ]),
      );
      self.let_(
        &mut st,
        "m".to_owned(),
        Ty::MapOfInts,
        true,
        ex(Ty::MapOfInts, ExprKind::Call("__map".to_owned(), vec![])),
      );
      self.let_(
        &mut st,
        "opt".to_owned(),
        Ty::OptionInts,
        false,
        ex(
          Ty::OptionInts,
          ExprKind::Some(Box::new(arr(Ty::AI, vec![ArrayElem::Value(i(8))]))),
        ),
      );
      self.let_(
        &mut st,
        "r".to_owned(),
        Ty::RefInts,
        false,
        ex(
          Ty::RefInts,
          ExprKind::RefNew(Box::new(arr(Ty::AI, vec![ArrayElem::Value(i(4))]))),
        ),
      );
      self.let_(&mut st, "flag".to_owned(), Ty::Bool, false, b(true));
      self.let_(
        &mut st,
        "n".to_owned(),
        Ty::Int,
        true,
        i((spec.seed % 5) as i64),
      );
      for s in &mut st {
        s.log.clear();
      }
      if let Some(last) = st.last_mut() {
        last.log = self.log();
      }
      for u in spec.units.clone() {
        self.rng = Rng::new(u.seed ^ spec.seed.rotate_left(17));
        self.unit(u.kind % 21, &mut st);
      }
      st
    }

    fn unit(&mut self, k: u8, st: &mut Vec<Stmt>) {
      match k {
        0 => self.u_let(st),
        1 | 2 => self.u_write(st, k == 2),
        3 => self.u_method(st),
        4 => self.u_self_write(st),
        5 => self.u_swap(st),
        6 => self.u_slice_write(st),
        7 => self.u_struct_destructure(st),
        8 => self.u_array_destructure(st),
        9 => self.u_map_entry(st),
        10 => self.u_for_range(st),
        11 => self.u_for_in(st),
        12 => self.u_loop_store(st),
        13 => self.u_imported(st),
        14 => self.u_closure(st),
        15 => self.u_ref(st),
        16 => self.u_if(st),
        17 => self.u_effect_await(st),
        18 => self.u_effect_ctl(st),
        19 => self.u_effect_map(st),
        _ => self.u_effect_array(st),
      }
    }

    fn u_let(&mut self, st: &mut Vec<Stmt>) {
      let src = self.place_expr();
      let ty = src.ty;
      let mutable = ty != Ty::FnS && self.rng.chance(60);
      let name = self.fresh_name("a");
      self.let_(st, name.clone(), ty, mutable, src);
      if ty == Ty::AI && mutable {
        let k = self.rng.range(5) as i64;
        self.expr(st, meth(var(&name, Ty::AI), "push", vec![i(k)], Ty::Int));
      }
      if let Some(b) = self
        .env
        .iter()
        .find(|b| {
          b.name != name
            && b.mutable
            && b.ty == ty
            && matches!(ty, Ty::S | Ty::AI | Ty::AS | Ty::Grid)
        })
        .cloned()
      {
        let k = self.rng.range(3) as i64 + 1;
        self.touch(st, &b.name, ty, k);
      }
    }

    fn u_write(&mut self, st: &mut Vec<Stmt>, only_int: bool) {
      for _ in 0 .. 3 {
        let Some((p, guards)) = self.build_path(!only_int, only_int) else {
          continue;
        };
        if only_int && p.ty != Ty::Int {
          continue;
        }
        let compound = p.ty == Ty::Int && (only_int || self.rng.chance(50));
        let op = if compound {
          self.rng.picks(&["+=", "-=", "*="])
        } else {
          "="
        };
        let rhs = self.gen_expr(p.ty, 1);
        self.assign(st, p, op, rhs, guards);
        return;
      }
      let k = self.rng.range(5) as i64;
      self.let_f(st, "f", Ty::Int, false, i(k));
    }

    fn u_method(&mut self, st: &mut Vec<Stmt>) {
      let Some((p, guards)) = self.array_path() else {
        return self.let_f(st, "f", Ty::Int, false, i(0));
      };
      let recv = self.path_expr(&p);
      let name = self.rng.picks(&[
        "push", "push", "unshift", "pop", "shift", "splice", "sort", "reverse", "fill", "fill",
      ]);
      let mut args = Vec::new();
      match name {
        "push" | "unshift" | "fill" => args.push(fresh_elem(Ty::Int)),
        "splice" => {
          args.push(i(1));
          args.push(i(0));
          args.push(fresh_elem(Ty::Int));
        },
        "sort" => args.push(self.comparator(Ty::Int)),
        _ => {},
      }
      let inner = Stmt {
        kind: StmtKind::Expr(meth(recv, name, args, Ty::Int)),
        log: self.log(),
      };
      self.guarded(st, guards, inner);
    }

    fn u_self_write(&mut self, st: &mut Vec<Stmt>) {
      if let Some(s) = self.find(Ty::S, true) {
        let (to, from) = if self.rng.chance(50) {
          (Field::Xs, Field::Ys)
        } else {
          (Field::Ys, Field::Xs)
        };
        self.assign(
          st,
          path(&s.name, vec![Step::Field(to)], Ty::AI),
          "=",
          field(var(&s.name, Ty::S), from),
          vec![],
        );
        let k = self.rng.range(5) as i64;
        self.expr(
          st,
          meth(field(var(&s.name, Ty::S), to), "push", vec![i(k)], Ty::Int),
        );
      }
      if self.rng.chance(50)
        && let Some(r) = self
          .find(Ty::AS, true)
          .or_else(|| self.find(Ty::Grid, true))
      {
        let (ty, g) = (r.ty, cmp(len(var(&r.name, Ty::AS)), ">", i(1)));
        let p = path(
          &r.name,
          vec![Step::Index(i(0))],
          if ty == Ty::AS { Ty::S } else { Ty::AI },
        );
        let rhs = self.path_expr(&path(
          &r.name,
          vec![Step::Index(i(1))],
          if ty == Ty::AS { Ty::S } else { Ty::AI },
        ));
        self.assign(st, p, "=", rhs, vec![g]);
      }
    }

    fn u_swap(&mut self, st: &mut Vec<Stmt>) {
      if self.rng.chance(40)
        && let Some(s) = self.find(Ty::S, true)
      {
        let n = self.fresh_name("t");
        self.let_(
          st,
          n.clone(),
          Ty::AI,
          false,
          field(var(&s.name, Ty::S), Field::Xs),
        );
        self.assign(
          st,
          path(&s.name, vec![Step::Field(Field::Xs)], Ty::AI),
          "=",
          field(var(&s.name, Ty::S), Field::Ys),
          vec![],
        );
        self.assign(
          st,
          path(&s.name, vec![Step::Field(Field::Ys)], Ty::AI),
          "=",
          var(&n, Ty::AI),
          vec![],
        );
        self.expr(
          st,
          meth(
            field(var(&s.name, Ty::S), Field::Xs),
            "push",
            vec![i(4)],
            Ty::Int,
          ),
        );
        return;
      }
      let Some(b) = self
        .find(Ty::AS, true)
        .or_else(|| self.find(Ty::Grid, true))
        .or_else(|| self.find(Ty::AI, true))
      else {
        return;
      };
      let elem = match b.ty {
        Ty::AI => Ty::Int,
        Ty::AS => Ty::S,
        _ => Ty::AI,
      };
      let tmp = self.fresh_name("t");
      self.let_(
        st,
        tmp.clone(),
        elem,
        false,
        index(var(&b.name, b.ty), i(0), elem),
      );
      let g = cmp(len(var(&b.name, b.ty)), ">", i(1));
      let p0 = path(&b.name, vec![Step::Index(i(0))], elem);
      let p1 = path(&b.name, vec![Step::Index(i(1))], elem);
      let s1 = Stmt {
        kind: StmtKind::Assign {
          path: p0,
          op: "=",
          rhs: index(var(&b.name, b.ty), i(1), elem),
        },
        log: self.log(),
      };
      let s2 = Stmt {
        kind: StmtKind::Assign {
          path: p1,
          op: "=",
          rhs: var(&tmp, elem),
        },
        log: self.log(),
      };
      self.push(st, StmtKind::If {
        cond: g,
        then: Block {
          stmts: vec![s1, s2],
          tail: None,
        },
        else_: None,
      });
    }

    fn u_slice_write(&mut self, st: &mut Vec<Stmt>) {
      let mut cands: Vec<(Expr, bool)> = Vec::new();
      for b in self.env.clone() {
        if matches!(b.ty, Ty::AI | Ty::AS | Ty::Grid) {
          cands.push((var(&b.name, b.ty), b.mutable));
        } else if b.ty == Ty::S && b.mutable {
          cands.push((
            field(var(&b.name, Ty::S), self.rng.picks(&[Field::Xs, Field::Ys])),
            true,
          ));
        }
      }
      let (src, mut src_mut) = self.rng.picks(&cands);
      let ty = src.ty;
      let elem = if ty == Ty::AI {
        Ty::Int
      } else if ty == Ty::AS {
        Ty::S
      } else {
        Ty::AI
      };
      let trans = match self.rng.range(6) {
        0 => meth(src.clone(), "slice", vec![i(0), i(2)], ty),
        1 => meth(src.clone(), "filter", vec![self.predicate(elem)], ty),
        2 => meth(src.clone(), "map", vec![self.mapper(elem)], ty),
        3 => meth(
          src.clone(),
          "concat",
          vec![arr(ty, vec![ArrayElem::Value(fresh_elem(elem))])],
          ty,
        ),
        4 => meth(src.clone(), "toSorted", vec![self.comparator(elem)], ty),
        _ => arr(ty, vec![
          ArrayElem::Spread(src.clone()),
          ArrayElem::Value(fresh_elem(elem)),
        ]),
      };
      let z = self.fresh_name("z");
      self.let_(st, z.clone(), ty, true, trans);
      let k = self.rng.range(4) as i64 + 1;
      if ty == Ty::AI {
        self.expr(st, meth(var(&z, Ty::AI), "push", vec![i(k)], Ty::Int));
      } else {
        let g = cmp(len(var(&z, ty)), ">", i(0));
        if ty == Ty::AS {
          self.assign(
            st,
            path(&z, vec![Step::Index(i(0)), Step::Field(Field::N)], Ty::Int),
            "+=",
            i(k),
            vec![g],
          );
        } else {
          let inner = Stmt {
            kind: StmtKind::Expr(meth(
              index(var(&z, Ty::Grid), i(0), Ty::AI),
              "push",
              vec![i(k)],
              Ty::Int,
            )),
            log: self.log(),
          };
          self.guarded(st, vec![g], inner);
        }
      }
      if src_mut {
        match ty {
          Ty::AI => self.expr(st, meth(src, "push", vec![i(k)], Ty::Int)),
          Ty::AS => {
            src_mut = false;
            self.expr(st, meth(src, "push", vec![fresh_elem(Ty::S)], Ty::Int));
          },
          _ => self.expr(st, meth(src, "push", vec![fresh_elem(Ty::AI)], Ty::Int)),
        }
      }
      let _ = src_mut;
    }

    fn u_struct_destructure(&mut self, st: &mut Vec<Stmt>) {
      let Some(s) = self.find(Ty::S, true) else {
        return;
      };
      let (n, xs, ys) = (
        self.fresh_name("dn"),
        self.fresh_name("dx"),
        self.fresh_name("dy"),
      );
      self.env.push(Bind {
        name: n.clone(),
        ty: Ty::Int,
        mutable: false,
      });
      self.env.push(Bind {
        name: xs.clone(),
        ty: Ty::AI,
        mutable: true,
      });
      self.env.push(Bind {
        name: ys.clone(),
        ty: Ty::AI,
        mutable: false,
      });
      self.push(st, StmtKind::DestructureS {
        n,
        xs: xs.clone(),
        ys,
        init: var(&s.name, Ty::S),
      });
      let k = self.rng.range(3) as i64 + 1;
      self.expr(st, meth(var(&xs, Ty::AI), "push", vec![i(k)], Ty::Int));
      self.expr(
        st,
        meth(
          field(var(&s.name, Ty::S), Field::Xs),
          "push",
          vec![i(k)],
          Ty::Int,
        ),
      );
    }

    fn u_array_destructure(&mut self, st: &mut Vec<Stmt>) {
      let Some(src) = self
        .find(Ty::AI, true)
        .or_else(|| self.find(Ty::AS, true))
        .or_else(|| self.find(Ty::Grid, true))
      else {
        return;
      };
      let elem = match src.ty {
        Ty::AI => Ty::Int,
        Ty::AS => Ty::S,
        _ => Ty::AI,
      };
      let (first, rest) = (self.fresh_name("df"), self.fresh_name("dr"));
      let mut inner_env = self.env.clone();
      inner_env.push(Bind {
        name: first.clone(),
        ty: elem,
        mutable: false,
      });
      inner_env.push(Bind {
        name: rest.clone(),
        ty: src.ty,
        mutable: false,
      });
      let mut names: Vec<_> = inner_env.iter().map(|b| (b.name.clone(), b.ty)).collect();
      names.sort_by(|a, b| a.0.cmp(&b.0));
      let inner = Stmt {
        kind: StmtKind::Expr(meth(
          var(&src.name, src.ty),
          "push",
          vec![fresh_elem(elem)],
          Ty::Int,
        )),
        log: names,
      };
      self.push(st, StmtKind::IfLetArray {
        first,
        elem,
        rest,
        init: var(&src.name, src.ty),
        then: Block {
          stmts: vec![inner],
          tail: None,
        },
      });
    }

    fn u_map_entry(&mut self, st: &mut Vec<Stmt>) {
      let Some(m) = self.find(Ty::MapOfInts, true) else {
        return;
      };
      match self.rng.range(3) {
        0 => {
          let k = self.rng.range(3) as i64 + 1;
          let key = self.rng.picks(&["a", "b", "c"]).to_owned();
          self.expr(
            st,
            meth(
              var(&m.name, Ty::MapOfInts),
              "set",
              vec![s_lit(&key), arr(Ty::AI, vec![ArrayElem::Value(i(k))])],
              Ty::MapOfInts,
            ),
          );
          let get = ex(
            Ty::OptionInts,
            ExprKind::MapGet(Box::new(var(&m.name, Ty::MapOfInts)), key),
          );
          let mut v = self.fresh_name("v");
          self.let_(
            st,
            v.clone(),
            Ty::AI,
            true,
            ex(
              Ty::AI,
              ExprKind::UnwrapOr(Box::new(get), Box::new(arr(Ty::AI, vec![]))),
            ),
          );
          self.expr(st, meth(var(&v, Ty::AI), "push", vec![i(k)], Ty::Int));
          v.clear();
        },
        1 => {
          let key = self.rng.picks(&["a", "b", "c"]).to_owned();
          self.expr(
            st,
            meth(
              var(&m.name, Ty::MapOfInts),
              "set",
              vec![s_lit(&key), arr(Ty::AI, vec![ArrayElem::Value(i(1))])],
              Ty::MapOfInts,
            ),
          );
          let get = ex(
            Ty::OptionInts,
            ExprKind::MapGet(Box::new(var(&m.name, Ty::MapOfInts)), key.clone()),
          );
          let v = self.fresh_name("mv");
          let log_names = {
            let mut e = self.env.clone();
            e.push(Bind {
              name: v.clone(),
              ty: Ty::AI,
              mutable: true,
            });
            let mut n: Vec<_> = e.iter().map(|b| (b.name.clone(), b.ty)).collect();
            n.sort_by(|a, b| a.0.cmp(&b.0));
            n
          };
          let s1 = Stmt {
            kind: StmtKind::Expr(meth(var(&v, Ty::AI), "push", vec![i(2)], Ty::Int)),
            log: log_names,
          };
          let s2 = Stmt {
            kind: StmtKind::Expr(meth(
              var(&m.name, Ty::MapOfInts),
              "set",
              vec![s_lit(&key), var(&v, Ty::AI)],
              Ty::MapOfInts,
            )),
            log: self.log(),
          };
          self.push(st, StmtKind::IfLetSome {
            name: v,
            init: get,
            then: Block {
              stmts: vec![s1, s2],
              tail: None,
            },
          });
        },
        _ => {
          let key = self.rng.picks(&["a", "b", "c"]).to_owned();
          if self.rng.chance(40) {
            self.expr(
              st,
              meth(
                var(&m.name, Ty::MapOfInts),
                "delete",
                vec![s_lit(&key)],
                Ty::Bool,
              ),
            );
          } else {
            let rhs = field(var("s", Ty::S), self.rng.picks(&[Field::Xs, Field::Ys]));
            self.expr(
              st,
              meth(
                var(&m.name, Ty::MapOfInts),
                "set",
                vec![s_lit(&key), rhs],
                Ty::MapOfInts,
              ),
            );
            self.expr(st, meth(var("xs", Ty::AI), "push", vec![i(2)], Ty::Int));
          }
        },
      }
    }

    fn u_for_range(&mut self, st: &mut Vec<Stmt>) {
      let Some(root) = self
        .find(Ty::AI, true)
        .or_else(|| self.find(Ty::AS, true))
        .or_else(|| self.find(Ty::Grid, true))
      else {
        return;
      };
      let var_i = self.fresh_name("i");
      let k = self.rng.range(3) as i64 + 1;
      let mut inner_env = self.env.clone();
      inner_env.push(Bind {
        name: var_i.clone(),
        ty: Ty::Int,
        mutable: false,
      });
      let log_names = {
        let mut n: Vec<_> = inner_env.iter().map(|b| (b.name.clone(), b.ty)).collect();
        n.sort_by(|a, b| a.0.cmp(&b.0));
        n
      };
      let iv = var(&var_i, Ty::Int);
      let body = match root.ty {
        Ty::AI => vec![Stmt {
          kind: StmtKind::Assign {
            path: path(&root.name, vec![Step::Index(iv)], Ty::Int),
            op: "+=",
            rhs: i(k),
          },
          log: log_names,
        }],
        Ty::AS => vec![
          Stmt {
            kind: StmtKind::Assign {
              path: path(
                &root.name,
                vec![Step::Index(iv.clone()), Step::Field(Field::N)],
                Ty::Int,
              ),
              op: "+=",
              rhs: i(k),
            },
            log: log_names.clone(),
          },
          Stmt {
            kind: StmtKind::Expr(meth(
              field(index(var(&root.name, Ty::AS), iv, Ty::S), Field::Xs),
              "push",
              vec![i(k + 1)],
              Ty::Int,
            )),
            log: log_names,
          },
        ],
        _ => vec![Stmt {
          kind: StmtKind::Expr(meth(
            index(var(&root.name, Ty::Grid), iv, Ty::AI),
            "push",
            vec![i(k)],
            Ty::Int,
          )),
          log: log_names,
        }],
      };
      self.push(st, StmtKind::ForRange {
        var: var_i,
        end: Box::new(len(var(&root.name, root.ty))),
        body: Block {
          stmts: body,
          tail: None,
        },
      });
    }

    fn u_for_in(&mut self, st: &mut Vec<Stmt>) {
      let Some(root) = self
        .find(Ty::AS, true)
        .or_else(|| self.find(Ty::AI, true))
        .or_else(|| self.find(Ty::Grid, true))
      else {
        return;
      };
      let elem = match root.ty {
        Ty::AI => Ty::Int,
        Ty::AS => Ty::S,
        _ => Ty::AI,
      };
      let (v, y) = (self.fresh_name("x"), self.fresh_name("y"));
      let mut inner_env = self.env.clone();
      inner_env.push(Bind {
        name: v.clone(),
        ty: elem,
        mutable: false,
      });
      inner_env.push(Bind {
        name: y.clone(),
        ty: elem,
        mutable: false,
      });
      let log_names = {
        let mut n: Vec<_> = inner_env.iter().map(|b| (b.name.clone(), b.ty)).collect();
        n.sort_by(|a, b| a.0.cmp(&b.0));
        n
      };
      let mut body = vec![Stmt {
        kind: StmtKind::Let {
          name: y,
          ty: elem,
          mutable: false,
          init: var(&v, elem),
        },
        log: log_names.clone(),
      }];
      let k = self.rng.range(3) as i64 + 1;
      match root.ty {
        Ty::AI => body.push(Stmt {
          kind: StmtKind::Assign {
            path: path(&root.name, vec![Step::Index(i(0))], Ty::Int),
            op: "+=",
            rhs: i(k),
          },
          log: log_names,
        }),
        Ty::AS => {
          body.push(Stmt {
            kind: StmtKind::Assign {
              path: path(
                &root.name,
                vec![Step::Index(i(0)), Step::Field(Field::N)],
                Ty::Int,
              ),
              op: "+=",
              rhs: i(k),
            },
            log: log_names.clone(),
          });
          body.push(Stmt {
            kind: StmtKind::Expr(meth(
              field(index(var(&root.name, Ty::AS), i(0), Ty::S), Field::Xs),
              "push",
              vec![i(9)],
              Ty::Int,
            )),
            log: log_names,
          });
        },
        _ => body.push(Stmt {
          kind: StmtKind::Expr(meth(
            index(var(&root.name, Ty::Grid), i(0), Ty::AI),
            "push",
            vec![i(k)],
            Ty::Int,
          )),
          log: log_names,
        }),
      }
      self.push(st, StmtKind::ForIn {
        var: v,
        iter: var(&root.name, root.ty),
        body: Block {
          stmts: body,
          tail: None,
        },
      });
    }

    fn u_loop_store(&mut self, st: &mut Vec<Stmt>) {
      let k = self.rng.range(3) as i64 + 1;
      let i_name = self.fresh_name("i");
      if self.rng.chance(50) {
        let (cur, out) = (self.fresh_name("cur"), self.fresh_name("out"));
        self.let_(
          st,
          cur.clone(),
          Ty::S,
          true,
          mk_s(
            i(k),
            arr(Ty::AI, vec![ArrayElem::Value(i(k))]),
            arr(Ty::AI, vec![]),
          ),
        );
        self.let_(st, out.clone(), Ty::AS, true, arr(Ty::AS, vec![]));
        let mut ie = self.env.clone();
        ie.push(Bind {
          name: i_name.clone(),
          ty: Ty::Int,
          mutable: false,
        });
        let log_names = {
          let mut n: Vec<_> = ie.iter().map(|b| (b.name.clone(), b.ty)).collect();
          n.sort_by(|a, b| a.0.cmp(&b.0));
          n
        };
        let body = vec![
          Stmt {
            kind: StmtKind::Assign {
              path: path(&cur, vec![Step::Field(Field::N)], Ty::Int),
              op: "+=",
              rhs: bin(var(&i_name, Ty::Int), "+", i(k)),
            },
            log: log_names.clone(),
          },
          Stmt {
            kind: StmtKind::Expr(meth(
              field(var(&cur, Ty::S), Field::Xs),
              "push",
              vec![var(&i_name, Ty::Int)],
              Ty::Int,
            )),
            log: log_names.clone(),
          },
          Stmt {
            kind: StmtKind::Expr(meth(
              var(&out, Ty::AS),
              "push",
              vec![var(&cur, Ty::S)],
              Ty::Int,
            )),
            log: log_names,
          },
        ];
        self.push(st, StmtKind::ForRange {
          var: i_name,
          end: Box::new(i(3)),
          body: Block {
            stmts: body,
            tail: None,
          },
        });
        let g = cmp(len(var(&out, Ty::AS)), ">", i(0));
        self.assign(
          st,
          path(
            &out,
            vec![Step::Index(i(0)), Step::Field(Field::N)],
            Ty::Int,
          ),
          "+=",
          i(2),
          vec![g],
        );
      } else {
        let (row, saved) = (self.fresh_name("row"), self.fresh_name("saved"));
        self.let_(
          st,
          row.clone(),
          Ty::AI,
          true,
          arr(Ty::AI, vec![ArrayElem::Value(i(k))]),
        );
        self.let_(st, saved.clone(), Ty::Grid, true, arr(Ty::Grid, vec![]));
        let mut ie = self.env.clone();
        ie.push(Bind {
          name: i_name.clone(),
          ty: Ty::Int,
          mutable: false,
        });
        let log_names = {
          let mut n: Vec<_> = ie.iter().map(|b| (b.name.clone(), b.ty)).collect();
          n.sort_by(|a, b| a.0.cmp(&b.0));
          n
        };
        let body = vec![
          Stmt {
            kind: StmtKind::Expr(meth(
              var(&row, Ty::AI),
              "push",
              vec![var(&i_name, Ty::Int)],
              Ty::Int,
            )),
            log: log_names.clone(),
          },
          Stmt {
            kind: StmtKind::Expr(meth(
              var(&saved, Ty::Grid),
              "push",
              vec![var(&row, Ty::AI)],
              Ty::Int,
            )),
            log: log_names,
          },
        ];
        self.push(st, StmtKind::ForRange {
          var: i_name,
          end: Box::new(i(3)),
          body: Block {
            stmts: body,
            tail: None,
          },
        });
        let g = cmp(len(var(&saved, Ty::Grid)), ">", i(0));
        let inner = Stmt {
          kind: StmtKind::Expr(meth(
            index(var(&saved, Ty::Grid), i(0), Ty::AI),
            "push",
            vec![i(3)],
            Ty::Int,
          )),
          log: self.log(),
        };
        self.guarded(st, vec![g], inner);
      }
    }

    fn u_imported(&mut self, st: &mut Vec<Stmt>) {
      let k = self.rng.range(3) as i64 + 1;
      let call_def = match self.rng.range(9) {
        0 => ("hIdS", vec![var("s", Ty::S)], Ty::S, "idS"),
        1 => ("hWrapS", vec![var("s", Ty::S)], Ty::S, "wrap"),
        2 => ("hKeepS", vec![var("s", Ty::S)], Ty::AS, "keep"),
        3 => ("hKeepAI", vec![var("xs", Ty::AI)], Ty::Grid, "keepAI"),
        4 => ("hBumpS", vec![var("s", Ty::S)], Ty::S, "bump"),
        5 => ("hBumpRows", vec![var("rows", Ty::AS)], Ty::AS, "brows"),
        6 | 7 => (
          "hEarly",
          vec![var("s", Ty::S), b(self.rng.chance(50))],
          Ty::S,
          "early",
        ),
        8 => ("hIdAI", vec![var("xs", Ty::AI)], Ty::AI, "idAI"),
        _ => ("hIdAAI", vec![var("grid", Ty::Grid)], Ty::Grid, "idAAI"),
      };
      let (name, args, ty, base) = call_def;
      let res = self.fresh_name(base);
      self.let_(st, res.clone(), ty, true, call(name, args, ty));
      self.touch(st, &res, ty, k);
      match name {
        "hWrapS" => {
          self.touch(st, "s", Ty::S, k);
        },
        "hKeepS" => self.expr(
          st,
          meth(
            field(var("s", Ty::S), Field::Xs),
            "push",
            vec![i(k)],
            Ty::Int,
          ),
        ),
        "hKeepAI" => self.expr(st, meth(var("xs", Ty::AI), "push", vec![i(k)], Ty::Int)),
        "hBumpS" => self.expr(
          st,
          meth(
            field(var("s", Ty::S), Field::Xs),
            "push",
            vec![i(k)],
            Ty::Int,
          ),
        ),
        "hBumpRows" => self.expr(
          st,
          meth(
            var("rows", Ty::AS),
            "push",
            vec![fresh_elem(Ty::S)],
            Ty::Int,
          ),
        ),
        "hEarly" => self.expr(
          st,
          meth(
            field(var("s", Ty::S), Field::Xs),
            "push",
            vec![i(k)],
            Ty::Int,
          ),
        ),
        "hIdAI" => self.expr(st, meth(var("xs", Ty::AI), "push", vec![i(k)], Ty::Int)),
        "hIdAAI" => self.expr(
          st,
          meth(
            var("grid", Ty::Grid),
            "push",
            vec![fresh_elem(Ty::AI)],
            Ty::Int,
          ),
        ),
        _ => {},
      }
    }

    fn u_closure(&mut self, st: &mut Vec<Stmt>) {
      let roots: Vec<Bind> = self
        .env
        .iter()
        .filter(|b| matches!(b.ty, Ty::S | Ty::AI | Ty::AS | Ty::Grid))
        .cloned()
        .collect();
      let root = self.rng.picks(&roots);
      let fn_ty = Ty::fn0(root.ty);
      let get = self.fresh_name("get");
      let closure = ex(
        fn_ty,
        ExprKind::Closure(
          Vec::new(),
          Box::new(Block {
            stmts: Vec::new(),
            tail: Some(var(&root.name, root.ty)),
          }),
        ),
      );
      self.let_(st, get.clone(), fn_ty, false, closure);
      let taken = self.fresh_name("taken");
      self.let_(
        st,
        taken.clone(),
        root.ty,
        true,
        ex(
          root.ty,
          ExprKind::CallClosure(Box::new(var(&get, fn_ty)), vec![]),
        ),
      );
      let k = self.rng.range(3) as i64 + 1;
      self.touch(st, &taken, root.ty, k);
      if root.mutable {
        self.touch(st, &root.name, root.ty, k);
      }
    }

    fn u_ref(&mut self, st: &mut Vec<Stmt>) {
      match self.rng.range(3) {
        0 => {
          let v = self.fresh_name("rg");
          self.let_(
            st,
            v.clone(),
            Ty::AI,
            true,
            meth(var("r", Ty::RefInts), "get", vec![], Ty::AI),
          );
          self.expr(st, meth(var(&v, Ty::AI), "push", vec![i(2)], Ty::Int));
        },
        1 => {
          self.expr(
            st,
            meth(
              var("r", Ty::RefInts),
              "set",
              vec![field(var("s", Ty::S), Field::Xs)],
              Ty::Int,
            ),
          );
          self.assign(
            st,
            path("s", vec![Step::Field(Field::N)], Ty::Int),
            "+=",
            i(1),
            vec![],
          );
        },
        _ => {
          let p = self.fresh_name("rv");
          let body = arr(Ty::AI, vec![
            ArrayElem::Spread(var(&p, Ty::AI)),
            ArrayElem::Value(i(2)),
          ]);
          let cl = ex(
            Ty::FnS,
            ExprKind::Closure(
              vec![(p, Ty::AI)],
              Box::new(Block {
                stmts: Vec::new(),
                tail: Some(body),
              }),
            ),
          );
          self.expr(st, meth(var("r", Ty::RefInts), "update", vec![cl], Ty::Int));
        },
      }
    }

    fn u_if(&mut self, st: &mut Vec<Stmt>) {
      let cond = self.gen_bool(1);
      let env = self.env.clone();
      let mut g = Self {
        rng: Rng::new(self.rng.next()),
        env: env.clone(),
        fresh: self.fresh,
        id: self.id,
      };
      let mut then_stmts = Vec::new();
      g.unit(self.rng.picks(&[0u8, 1, 2, 3, 6]), &mut then_stmts);
      self.fresh = g.fresh;
      let mut eg = Self {
        rng: Rng::new(self.rng.next()),
        env,
        fresh: self.fresh,
        id: self.id,
      };
      let else_block = if self.rng.chance(50) {
        let mut else_stmts = Vec::new();
        eg.unit(self.rng.picks(&[0u8, 1, 2, 3]), &mut else_stmts);
        self.fresh = eg.fresh;
        Some(Block {
          stmts: else_stmts,
          tail: None,
        })
      } else {
        None
      };
      self.push(st, StmtKind::If {
        cond,
        then: Block {
          stmts: then_stmts,
          tail: None,
        },
        else_: else_block,
      });
    }

    fn u_effect_await(&mut self, st: &mut Vec<Stmt>) {
      if let Some(s) = self.find(Ty::S, true) {
        let snap = self.fresh_name("snap");
        self.let_(st, snap, Ty::S, false, var(&s.name, Ty::S));
        let tk = self.fresh_name("tk");
        self.let_(
          st,
          tk.clone(),
          Ty::Int,
          false,
          ex(
            Ty::Int,
            ExprKind::Await(Box::new(call("tick", vec![i(2)], Ty::Int))),
          ),
        );
        self.assign(
          st,
          path(&s.name, vec![Step::Field(Field::N)], Ty::Int),
          "+=",
          var(&tk, Ty::Int),
          vec![],
        );
        self.expr(
          st,
          meth(
            field(var(&s.name, Ty::S), Field::Xs),
            "push",
            vec![var(&tk, Ty::Int)],
            Ty::Int,
          ),
        );
        if self.rng.chance(50) {
          let got = self.fresh_name("asyncs");
          self.let_(
            st,
            got.clone(),
            Ty::S,
            true,
            ex(
              Ty::S,
              ExprKind::Await(Box::new(call("asyncIdS", vec![var(&s.name, Ty::S)], Ty::S))),
            ),
          );
          self.touch(st, &got, Ty::S, 2);
          self.expr(
            st,
            meth(
              field(var(&s.name, Ty::S), Field::Xs),
              "push",
              vec![i(2)],
              Ty::Int,
            ),
          );
        }
        let _ = snap;
      }
    }

    fn u_effect_ctl(&mut self, st: &mut Vec<Stmt>) {
      let k = 1 + self.rng.range(3) as i64;
      if self.rng.chance(50)
        && let Some(s) = self.find(Ty::S, true)
      {
        let snap = self.fresh_name("snap");
        self.let_(st, snap, Ty::S, false, var(&s.name, Ty::S));
        let ak = self.fresh_name("ak");
        let inner = call("askOnce", vec![], Ty::Int);
        self.let_(
          st,
          ak.clone(),
          Ty::Int,
          false,
          ex(Ty::Int, ExprKind::Handle(Box::new(inner), k)),
        );
        self.assign(
          st,
          path(&s.name, vec![Step::Field(Field::N)], Ty::Int),
          "+=",
          var(&ak, Ty::Int),
          vec![],
        );
        self.expr(
          st,
          meth(
            field(var(&s.name, Ty::S), Field::Xs),
            "push",
            vec![var(&ak, Ty::Int)],
            Ty::Int,
          ),
        );
        let _ = snap;
        if self.rng.chance(40) {
          let res = self.fresh_name("cbt");
          self.let_(
            st,
            res.clone(),
            Ty::AS,
            true,
            ex(
              Ty::AS,
              ExprKind::Handle(
                Box::new(call("ctlBetweenS", vec![var(&s.name, Ty::S)], Ty::AS)),
                k,
              ),
            ),
          );
          let g = cmp(len(var(&res, Ty::AS)), ">", i(1));
          self.assign(
            st,
            path(
              &res,
              vec![Step::Index(i(1)), Step::Field(Field::N)],
              Ty::Int,
            ),
            "+=",
            i(2),
            vec![g],
          );
          self.expr(
            st,
            meth(
              field(var(&s.name, Ty::S), Field::Xs),
              "push",
              vec![i(3)],
              Ty::Int,
            ),
          );
        }
        return;
      }
      let ak = self.fresh_name("ak");
      let inner = call("askOnce", vec![], Ty::Int);
      self.let_(
        st,
        ak,
        Ty::Int,
        false,
        ex(Ty::Int, ExprKind::Handle(Box::new(inner), k)),
      );
    }

    fn u_effect_map(&mut self, st: &mut Vec<Stmt>) {
      let k = 1 + self.rng.range(3) as i64;
      if self.rng.chance(35) {
        let (name, ctl) = self.rng.picks(&[
          ("mapAskAS", true),
          ("filterAskAS", true),
          ("mapAwaitAS", false),
          ("filterAwaitAS", false),
        ]);
        let inner = call(name, vec![var("rows", Ty::AS)], Ty::AS);
        let init = if ctl {
          ex(Ty::AS, ExprKind::Handle(Box::new(inner), k))
        } else {
          ex(Ty::AS, ExprKind::Await(Box::new(inner)))
        };
        let res = self.fresh_name("em");
        self.let_(st, res.clone(), Ty::AS, true, init);
        let g = cmp(len(var(&res, Ty::AS)), ">", i(0));
        self.assign(
          st,
          path(
            &res,
            vec![Step::Index(i(0)), Step::Field(Field::N)],
            Ty::Int,
          ),
          "+=",
          i(k),
          vec![g],
        );
        self.expr(
          st,
          meth(
            var("rows", Ty::AS),
            "push",
            vec![fresh_elem(Ty::S)],
            Ty::Int,
          ),
        );
      } else {
        let (name, ctl) = self.rng.picks(&[
          ("mapAskAI", true),
          ("filterAskAI", true),
          ("mapAwaitAI", false),
          ("filterAwaitAI", false),
        ]);
        let inner = call(name, vec![var("xs", Ty::AI)], Ty::AI);
        let init = if ctl {
          ex(Ty::AI, ExprKind::Handle(Box::new(inner), k))
        } else {
          ex(Ty::AI, ExprKind::Await(Box::new(inner)))
        };
        let res = self.fresh_name("em");
        self.let_(st, res.clone(), Ty::AI, true, init);
        self.expr(st, meth(var(&res, Ty::AI), "push", vec![i(k)], Ty::Int));
        self.expr(st, meth(var("xs", Ty::AI), "push", vec![i(k)], Ty::Int));
      }
    }

    fn fx_touch_top(&mut self, st: &mut Vec<Stmt>, name: &str, ty: Ty, k: i64) {
      match ty {
        Ty::AI => self.expr(st, meth(var(name, Ty::AI), "push", vec![i(k)], Ty::Int)),
        Ty::AS => self.expr(
          st,
          meth(var(name, Ty::AS), "push", vec![fresh_elem(Ty::S)], Ty::Int),
        ),
        Ty::Grid => self.expr(
          st,
          meth(
            var(name, Ty::Grid),
            "push",
            vec![arr(Ty::AI, vec![ArrayElem::Value(i(k))])],
            Ty::Int,
          ),
        ),
        _ => {},
      }
    }

    fn fx_touch_nested(&mut self, st: &mut Vec<Stmt>, name: &str, ty: Ty, k: i64) {
      let g = cmp(len(var(name, ty)), ">", i(0));
      let recv = match ty {
        Ty::AS => field(index(var(name, Ty::AS), i(0), Ty::S), Field::Xs),
        Ty::Grid => index(var(name, Ty::Grid), i(0), Ty::AI),
        _ => return,
      };
      let inner = Stmt {
        kind: StmtKind::Expr(meth(recv, "push", vec![i(k)], Ty::Int)),
        log: self.log(),
      };
      self.guarded(st, vec![g], inner);
    }

    fn u_effect_array(&mut self, st: &mut Vec<Stmt>) {
      let ty = self.rng.picks(&[Ty::AI, Ty::AS, Ty::Grid]);
      let cands: Vec<Bind> = self
        .env
        .iter()
        .filter(|b| b.ty == ty && b.mutable)
        .cloned()
        .collect();
      if cands.is_empty() {
        return self.let_f(st, "f", Ty::Int, false, i(0));
      }
      let src_bind = self.rng.picks(&cands);
      let src = var(&src_bind.name, ty);
      let mode = match self.rng.range(8) {
        0 ..= 3 => FxMode::Resume,
        4 => FxMode::Clause,
        5 => FxMode::Take,
        _ => FxMode::Put,
      };
      let (probe, op) = match (mode, ty) {
        (FxMode::Resume, Ty::AI) => ("probeAI", "askAI"),
        (FxMode::Resume, Ty::AS) => ("probeAS", "askAS"),
        (FxMode::Resume, _) => ("probeGrid", "askGrid"),
        (FxMode::Clause, Ty::AI) => ("probeGiveAI", "giveAI"),
        (FxMode::Clause, Ty::AS) => ("probeGiveAS", "giveAS"),
        (FxMode::Clause, _) => ("probeGiveGrid", "giveGrid"),
        (FxMode::Take, Ty::AI) => ("probeTakeAI", "takeAI"),
        (FxMode::Take, Ty::AS) => ("probeTakeAS", "takeAS"),
        (FxMode::Take, _) => ("probeTakeGrid", "takeGrid"),
        (FxMode::Put, Ty::AI) => ("probePutAI", "putAI"),
        (FxMode::Put, Ty::AS) => ("probePutAS", "putAS"),
        (FxMode::Put, _) => ("probePutGrid", "putGrid"),
      };
      let res_ty = if mode == FxMode::Take { Ty::Int } else { ty };
      let fx_call = match mode {
        FxMode::Take | FxMode::Put => call(probe, vec![src.clone()], res_ty),
        _ => call(probe, vec![], res_ty),
      };
      let ret = if matches!(mode, FxMode::Resume | FxMode::Clause) {
        self.rng.range(3) as u8
      } else {
        0
      };
      let init = ex(res_ty, ExprKind::HandleFx {
        call: Box::new(fx_call),
        op,
        mode,
        src: Box::new(src),
        ret,
      });
      let res = self.fresh_name("fx");
      self.let_(st, res.clone(), res_ty, true, init);
      let k = self.rng.range(3) as i64 + 1;
      if res_ty == Ty::Int {
        self.assign(st, path(&res, vec![], Ty::Int), "+=", i(k), vec![]);
      }
      // No write to `res` itself: a later write to the bound variable
      // makes the compiler copy at the bind, which would mask a
      // missing copy where the value enters the handle (`resume`,
      // clause value, operation argument). Writing the source and
      // logging `res` exposes any aliasing instead.
      self.fx_touch_top(st, &src_bind.name, ty, k);
      self.fx_touch_nested(st, &src_bind.name, ty, k);
    }
  }
  trait PipeN {
    fn pipe_n(self) -> Expr;
  }
  impl PipeN for Expr {
    fn pipe_n(self) -> Expr {
      field(self, Field::N)
    }
  }
  // ---------- compile and run a batch in one Node process ----------
  static TEMP: AtomicUsize = AtomicUsize::new(0);
  fn node_path() -> PathBuf {
    if let Some(paths) = env::var_os("PATH") {
      for dir in env::split_paths(&paths) {
        let c = dir.join("node");
        if c.is_file() {
          return c;
        }
      }
    }
    panic!("node is not on PATH; run through `nix develop`");
  }
  fn build_one(spec: &ProgramSpec, id: usize) -> (String, Vec<String>) {
    let mut g = Gen::new(spec.seed, id);
    let stmts = g.gen_program(spec);
    let source = print_program(id, &stmts);
    let expected = Interp::run(&stmts, id);
    (source, expected)
  }
  fn run_batch(specs: &[ProgramSpec]) -> Result<(), String> {
    let built: Vec<(String, Vec<String>)> = specs
      .iter()
      .enumerate()
      .map(|(i, s)| build_one(s, i))
      .collect();
    let dir = env::temp_dir().join(format!(
      "togi-value-fuzz-{}-{}",
      std::process::id(),
      TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    crate::common::link_std(&dir);
    fs::write(dir.join("package.json"), "{\"type\":\"module\"}\n").map_err(|e| e.to_string())?;
    let worker = |lo: usize, hi: usize| -> Result<(), String> {
      let db = Database::default();
      let helper = SourceFile::new(
        &db,
        "helper.tg".to_owned(),
        HELPER_SRC.to_owned(),
        FileKind::Tg,
      );
      let mut srcs = vec![helper];
      for (i, (src, _)) in built.iter().enumerate().skip(lo).take(hi - lo) {
        srcs.push(SourceFile::new(
          &db,
          format!("p{i}.tg"),
          src.clone(),
          FileKind::Tg,
        ));
      }
      let package = Package::new(&db, String::new(), srcs.clone());
      for (j, i) in (lo .. hi).enumerate() {
        let file = srcs[j + 1];
        let (source, _) = &built[i];
        let Some(code) = togi_codegen::emit_js(&db, package, file).code else {
          let diags = togi_types::module_diagnostics(&db, package, file);
          let msg = diags
            .iter()
            .map(|d| d.render(&format!("p{i}.tg"), source))
            .collect::<Vec<_>>()
            .join("\n");
          return Err(format!(
            "program did not compile\nprogram seed: {:#x}\nspec: {:?}\n--- source ---\n{source}\n--- diagnostics ---\n{msg}",
            specs[i].seed, specs[i]
          ));
        };
        fs::write(dir.join(format!("p{i}.js")), code).map_err(|e| e.to_string())?;
      }
      Ok(())
    };
    let threads = std::thread::available_parallelism()
      .map_or(1, std::num::NonZero::get)
      .min(6)
      .min(built.len().max(1));
    let chunk = built.len().div_ceil(threads);
    let results: Vec<Result<(), String>> = std::thread::scope(|scope| {
      let handles: Vec<_> = (0 .. threads)
        .filter_map(|t| {
          let lo = t * chunk;
          if lo >= built.len() {
            return None;
          }
          let hi = (lo + chunk).min(built.len());
          Some(scope.spawn(move || worker(lo, hi)))
        })
        .collect();
      handles
        .into_iter()
        .map(|h| h.join().expect("compile thread"))
        .collect()
    });
    for r in results {
      if let Err(e) = r {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
      }
    }
    // helper module, compiled once
    let db = Database::default();
    let helper = SourceFile::new(
      &db,
      "helper.tg".to_owned(),
      HELPER_SRC.to_owned(),
      FileKind::Tg,
    );
    let package = Package::new(&db, String::new(), vec![helper]);
    let hjs = togi_codegen::emit_js(&db, package, helper)
      .code
      .ok_or("helper emitted no code")?;
    fs::write(dir.join("helper.js"), hjs).map_err(|e| e.to_string())?;
    let mut driver = String::new();
    for i in 0 .. built.len() {
      driver.push_str(&format!("try {{ await import('./p{i}.js') }} catch (e) {{ console.log('CASEERR {i} ' + String(e && e.stack || e).replace(/\\n/g, ' | ')) }}\n"));
    }
    fs::write(dir.join("driver.mjs"), driver).map_err(|e| e.to_string())?;
    let output = Command::new(node_path())
      .arg(dir.join("driver.mjs"))
      .current_dir(&dir)
      .output()
      .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let mut actual: Vec<Vec<String>> = vec![Vec::new(); built.len()];
    let mut errs: BTreeMap<usize, String> = BTreeMap::new();
    let mut other = Vec::new();
    for line in stdout.lines() {
      if let Some(rest) = line.strip_prefix("CASEERR ")
        && let Some((id, msg)) = rest.split_once(' ')
        && let Ok(id) = id.parse::<usize>()
      {
        errs.entry(id).or_default().push_str(msg);
        continue;
      }
      if let Some(rest) = line.strip_prefix("CASE ")
        && let Some((id, _)) = rest.split_once(' ')
        && let Ok(id) = id.parse::<usize>()
        && id < actual.len()
      {
        actual[id].push(line.to_owned());
        continue;
      }
      other.push(line.to_owned());
    }
    for (i, (source, expected)) in built.iter().enumerate() {
      if actual[i] == *expected && !errs.contains_key(&i) {
        continue;
      }
      let spec = &specs[i];
      let msg = format!(
        "value semantics mismatch\nprogram seed: {:#x}\nspec: {spec:?}\nbatch index: {i}\n--- togi source ---\n{source}\n--- expected log ---\n{}\n--- actual log ---\n{}\n--- runtime error ---\n{}\n--- stderr ---\n{stderr}\n--- other ---\n{}",
        spec.seed,
        expected.join("\n"),
        actual[i].join("\n"),
        errs.get(&i).cloned().unwrap_or_default(),
        other.join("\n")
      );
      let _ = fs::remove_dir_all(&dir);
      return Err(msg);
    }
    let _ = fs::remove_dir_all(&dir);
    if !output.status.success() {
      return Err(format!(
        "node failed: {}\n{stderr}",
        output.status.code().unwrap_or(-1)
      ));
    }
    Ok(())
  }
  fn requested_cases() -> Option<usize> {
    env::var("TOGI_FUZZ_CASES").ok()?.parse().ok()
  }
  #[test]
  fn value_semantics_fuzz() {
    let requested = requested_cases();
    let total = requested.unwrap_or(48);
    let per_case = if total <= 3000 { 12 } else { 50 };
    let cases = total.div_ceil(per_case);
    let config = ProptestConfig {
      cases: u32::try_from(cases).unwrap_or(u32::MAX),
      failure_persistence: None,
      max_shrink_iters: 40,
      ..ProptestConfig::default()
    };
    let strategy = prop::collection::vec(program_strategy(), per_case ..= per_case);
    let mut runner = if requested.is_some() {
      TestRunner::new(config)
    } else {
      let rng = TestRng::deterministic_rng(config.rng_algorithm);
      TestRunner::new_with_rng(config, rng)
    };
    if let Err(err) = runner.run(&strategy, |batch| match run_batch(&batch) {
      Ok(()) => Ok(()),
      Err(msg) => Err(TestCaseError::fail(msg)),
    }) {
      panic!("{err}");
    }
  }
}
