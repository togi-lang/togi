use std::{fs, path::Path};

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::{FixedSolver, SolverResult, name, verify_package_with_solver};

fn run_receipt(
  source: &str,
  only: Option<&str>,
  solver: &dyn super::Solver,
) -> super::VerificationReceipt {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  verify_package_with_solver(&db, package, only, solver)
}

fn unavailable() -> FixedSolver {
  FixedSolver(SolverResult::Unavailable("no solver".to_owned()))
}

#[test]
fn name_is_stable() {
  assert_eq!(name(), "togi_verify");
}

#[test]
fn clean_contracts_are_runtime_guarded_without_solver() {
  let source = "#[requires(valid: x > 0)]\n\
                #[ensures(hit: result > x)]\n\
                fn bump(x: Int) -> Int = x + 1\n";
  let receipt = run_receipt(source, None, &unavailable());
  assert_eq!(receipt.obligation_count(), 2, "{receipt:?}");
  assert_eq!(receipt.runtime_guarded, 2, "{receipt:?}");
  assert_eq!(receipt.proven, 0, "{receipt:?}");
  assert_eq!(receipt.errors, 0, "{receipt:?}");
  assert!(receipt.diagnostics.is_empty(), "{receipt:?}");
  assert!(receipt.spec_slop.is_empty(), "{receipt:?}");
  assert_eq!(receipt.obligations[0].kind, "requires");
  assert_eq!(receipt.obligations[0].name.as_deref(), Some("valid"));
  assert_eq!(receipt.obligations[0].function, "bump");
  assert_eq!(receipt.obligations[1].kind, "ensures");
  assert_eq!(receipt.obligations[1].status, "runtime-guarded");
  assert_eq!(
    receipt.obligations[1].solver_status.as_deref(),
    Some("unavailable")
  );
  assert_eq!(receipt.open_goals.len(), 1, "{receipt:?}");
  assert_eq!(receipt.open_goals[0].goal_name, "bump_hit");
}

fn obligation<'a>(
  receipt: &'a super::VerificationReceipt,
  function: &str,
  kind: &str,
) -> &'a super::ContractObligation {
  receipt
    .obligations
    .iter()
    .find(|obligation| obligation.function == function && obligation.kind == kind)
    .unwrap_or_else(|| panic!("no {kind} obligation for {function}: {receipt:?}"))
}

#[test]
fn total_obligation_is_proven_for_legit_termination() {
  // S26 (m4 receipt half): a legit `#[total]`/`#[decreases]` function
  // must appear on the receipt even though it has no contract clauses.
  let source = "#[total]\n#[decreases(n)]\n\
                fn fact(n: Int) -> Int = if n <= 0 { 1 } else { n * fact(n - 1) }\n";
  let receipt = run_receipt(source, None, &unavailable());
  let total = obligation(&receipt, "fact", "total");
  assert_eq!(total.status, "proven", "{receipt:?}");
  assert_eq!(total.name.as_deref(), Some("n"), "{receipt:?}");
  assert_eq!(receipt.obligation_count(), 1, "{receipt:?}");
  assert_eq!(receipt.proven, 1, "{receipt:?}");
  assert!(receipt.is_strictly_proven(), "{receipt:?}");
  assert!(receipt.diagnostics.is_empty(), "{receipt:?}");
}

#[test]
fn total_obligation_is_an_error_when_termination_fails() {
  let source = "#[total]\n#[decreases(n)]\nfn down(n: Int) -> Int = down(n - 1)\n";
  let receipt = run_receipt(source, None, &unavailable());
  let total = obligation(&receipt, "down", "total");
  assert_eq!(total.status, "error", "{receipt:?}");
  assert_eq!(receipt.errors, 1, "{receipt:?}");
  assert_eq!(receipt.proven, 0, "{receipt:?}");
  assert!(
    receipt
      .diagnostics
      .iter()
      .any(|d| d.code == "togi/termination" && d.severity == "error"),
    "{receipt:?}"
  );
}

#[test]
fn total_obligation_is_an_error_for_number_measure() {
  // The Number-measure diagnostic is reported at the item, not at a
  // call site; it must still be attributed to this function's total
  // obligation.
  let source = "#[total]\n#[decreases(x)]\n\
                fn frac(x: Number) -> Number = if x == 0 { 0 } else { frac(x - 1) }\n";
  let receipt = run_receipt(source, None, &unavailable());
  let total = obligation(&receipt, "frac", "total");
  assert_eq!(total.status, "error", "{receipt:?}");
  assert_eq!(receipt.errors, 1, "{receipt:?}");
}

#[test]
fn total_obligation_respects_only_prefix() {
  let source = "#[total]\n#[decreases(n)]\n\
                fn fact(n: Int) -> Int = if n <= 0 { 1 } else { n * fact(n - 1) }\n";
  let none = run_receipt(source, Some("nomatch"), &unavailable());
  assert_eq!(none.obligation_count(), 0, "{none:?}");
}

#[test]
fn param_refinement_is_a_runtime_guarded_obligation() {
  // S26 (m4 receipt half): a parameter refinement (`x: Pos`) is an
  // entry hypothesis the runtime guards at the boundary; it must be
  // listed, not silently assumed. The return refinement keeps its
  // existing `ensures` obligation below.
  let source = "type Pos = Int where self > 0\n\
                #[ensures(result == x + 1)]\n\
                fn inc(x: Pos) -> Int = x + 1\n";
  let receipt = run_receipt(source, None, &unavailable());
  let refinement = obligation(&receipt, "inc", "refinement");
  assert_eq!(refinement.name.as_deref(), Some("x"), "{receipt:?}");
  assert_eq!(refinement.status, "runtime-guarded", "{receipt:?}");
  assert_eq!(
    obligation(&receipt, "inc", "ensures").status,
    "runtime-guarded"
  );
  assert_eq!(receipt.obligation_count(), 2, "{receipt:?}");
  assert_eq!(receipt.runtime_guarded, 2, "{receipt:?}");
  assert_eq!(receipt.proven, 0, "{receipt:?}");
  assert!(!receipt.is_strictly_proven(), "{receipt:?}");
}

#[test]
fn broken_contract_is_an_error_obligation() {
  let source = "#[requires(x)]\nfn f(x: Int) -> Int = x\n";
  let receipt = run_receipt(source, None, &unavailable());
  assert_eq!(receipt.obligation_count(), 1, "{receipt:?}");
  assert_eq!(receipt.obligations[0].status, "error", "{receipt:?}");
  assert_eq!(receipt.errors, 1, "{receipt:?}");
  assert!(!receipt.diagnostics.is_empty(), "{receipt:?}");
}

#[test]
fn only_prefix_filters_obligations_by_function_name() {
  let source = "#[requires(x > 0)]\nfn bump(x: Int) -> Int = x\n\
                #[requires(x > 0)]\nfn drop(x: Int) -> Int = x\n";
  let receipt = run_receipt(source, Some("bum"), &unavailable());
  assert_eq!(receipt.obligation_count(), 1, "{receipt:?}");
  assert_eq!(receipt.obligations[0].function, "bump", "{receipt:?}");
  let none = run_receipt(source, Some("nomatch"), &unavailable());
  assert_eq!(none.obligation_count(), 0, "{none:?}");
}

#[test]
fn struct_invariant_is_a_runtime_guarded_obligation() {
  let source = "#[invariant(self.count >= 0)]\n\
                #[invariant(self.count <= 100)]\n\
                export struct Positive { count: Int }\n";
  let receipt = run_receipt(source, None, &unavailable());
  assert_eq!(receipt.obligation_count(), 2, "{receipt:?}");
  assert_eq!(receipt.runtime_guarded, 2, "{receipt:?}");
  assert!(!receipt.is_strictly_proven(), "{receipt:?}");
  assert_eq!(receipt.obligations[0].kind, "invariant");
  assert_eq!(receipt.obligations[0].function, "Positive::invariant_0");
  assert_eq!(receipt.obligations[0].status, "runtime-guarded");
  assert_eq!(
    receipt.obligations[0].name.as_deref(),
    Some("self.count >= 0")
  );
  assert_eq!(receipt.obligations[1].function, "Positive::invariant_1");
  assert_eq!(
    receipt.obligations[1].name.as_deref(),
    Some("self.count <= 100")
  );
  let filtered = run_receipt(source, Some("Positive"), &unavailable());
  assert_eq!(filtered.obligation_count(), 2, "{filtered:?}");
  let none = run_receipt(source, Some("nomatch"), &unavailable());
  assert_eq!(none.obligation_count(), 0, "{none:?}");
}

#[test]
fn unsat_solver_proves_ensures() {
  let source = "#[requires(x > 0)]\n#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let solver = super::FnSolver {
    check_fn: |smt: &str| {
      if smt.contains("(not ") {
        SolverResult::Unsat
      } else {
        SolverResult::Sat(String::new())
      }
    },
  };
  let receipt = run_receipt(source, None, &solver);
  // The sat `requires` is satisfiable, not proven: only the
  // ensures counts toward `proven`, but strict proof still holds.
  assert_eq!(receipt.proven, 1, "{receipt:?}");
  assert_eq!(receipt.obligations[0].kind, "requires", "{receipt:?}");
  assert_eq!(receipt.obligations[0].status, "satisfiable", "{receipt:?}");
  assert_eq!(
    receipt.obligations[0].solver_status.as_deref(),
    Some("sat"),
    "{receipt:?}"
  );
  assert_eq!(receipt.obligations[1].status, "proven", "{receipt:?}");
  assert!(receipt.is_strictly_proven(), "{receipt:?}");
  assert!(receipt.open_goals.is_empty(), "{receipt:?}");
  assert!(receipt.spec_slop.is_empty(), "{receipt:?}");
}

#[test]
fn mock_solver_receipt_records_no_solver_identity() {
  // SV5: a mock solver has no binary identity to attribute; the
  // receipt must say so (None) instead of inventing one.
  let source = "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let receipt = run_receipt(source, None, &unavailable());
  assert_eq!(receipt.solver_identity, None, "{receipt:?}");
}

#[test]
fn sat_solver_yields_counterexample() {
  let source = "#[requires(x > 0)]\n#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let solver = super::FnSolver {
    check_fn: |smt: &str| {
      if smt.contains("(not ") {
        SolverResult::Sat("(model (define-fun x () Int 0))".to_owned())
      } else {
        SolverResult::Sat(String::new())
      }
    },
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(receipt.counterexamples, 1, "{receipt:?}");
  assert_eq!(
    receipt.obligations[1].status, "counterexample",
    "{receipt:?}"
  );
  assert!(
    receipt.obligations[1]
      .counterexample
      .as_deref()
      .is_some_and(|model| model.contains("define-fun x")),
    "{receipt:?}"
  );
}

#[test]
fn unsatisfiable_requires_is_spec_slop() {
  let source =
    "#[requires(x > 0 && x < 0)]\n#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert!(
    receipt.spec_slop.iter().any(|d| {
      d.code == "togi/spec-slop"
        && d.function == "inc"
        && d.message.contains("unsatisfiable requires")
    }),
    "{receipt:?}"
  );
}

const LOOP_GOOD: &str = r"export fn f(n: Int) -> Int {
  let mut i = 0
  let mut s = 0
  #[invariant(i <= n)]
  while i < n {
    i = i + 1
    s = s + i
  }
  s
}
";

const LOOP_BAD: &str = r"export fn f(n: Int) -> Int {
  let mut i = 0
  let mut s = 0
  #[invariant(s < 0)]
  while i < n {
    i = i + 1
    s = s + i
  }
  s
}
";

#[test]
fn loop_invariant_proven_when_solver_refutes_both_obligations() {
  let solver = super::FnSolver {
    check_fn: |smt: &str| {
      assert!(smt.contains("(not "), "{smt}");
      SolverResult::Unsat
    },
  };
  let receipt = run_receipt(LOOP_GOOD, None, &solver);
  assert_eq!(receipt.obligation_count(), 1, "{receipt:?}");
  assert_eq!(receipt.obligations[0].kind, "invariant");
  assert_eq!(receipt.obligations[0].name.as_deref(), Some("i <= n"));
  assert_eq!(receipt.obligations[0].status, "proven", "{receipt:?}");
  assert!(receipt.diagnostics.is_empty(), "{receipt:?}");
}

#[test]
fn loop_invariant_counterexample_is_an_error_diagnostic() {
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Sat("(model)".to_owned()),
  };
  let receipt = run_receipt(LOOP_BAD, None, &solver);
  assert_eq!(
    receipt.obligations[0].status, "counterexample",
    "{receipt:?}"
  );
  assert!(
    receipt
      .diagnostics
      .iter()
      .any(|d| d.code == "togi/invariant-counterexample"
        && d.severity == "error"
        && d.message.contains("s < 0")),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_without_solver_is_runtime_guarded() {
  let receipt = run_receipt(LOOP_GOOD, None, &unavailable());
  assert_eq!(
    receipt.obligations[0].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[0].solver_status.as_deref(),
    Some("unavailable")
  );
  assert!(receipt.diagnostics.is_empty(), "{receipt:?}");
}

#[test]
fn real_z3_discharges_loop_invariant_initiation_and_preservation() {
  let solver = super::Z3Solver::new();
  // Initiation is unconditional (the runtime check runs at the loop
  // head even when the guard is false), so `i <= n` at `i = 0` needs
  // `n >= 0` from the hypotheses.
  // Exactly the ACS14 good shape (S25b): `n` is only ever
  // compared, never an arithmetic operand, so it carries no
  // safe-range condition and initiation is not refuted at
  // `n = 2^53`; the loop locals' substituted arithmetic lives
  // in the preservation target, which likewise carries none.
  let good_src = LOOP_GOOD.replace(
    "export fn f(n: Int) -> Int {",
    "#[requires(n >= 0)]\nexport fn f(n: Int) -> Int {",
  );
  let good = run_receipt(&good_src, None, &solver);
  let invariant = good
    .obligations
    .iter()
    .find(|obligation| obligation.kind == "invariant");
  if invariant.is_some_and(|obligation| obligation.solver_status.as_deref() == Some("unavailable"))
  {
    return;
  }
  assert_eq!(
    invariant.map(|obligation| obligation.status.as_str()),
    Some("proven"),
    "{good:?}"
  );
  assert!(good.diagnostics.is_empty(), "{good:?}");
  // `s < 0` already fails initiation (`s` starts at 0).
  let bad = run_receipt(LOOP_BAD, None, &solver);
  assert_eq!(bad.obligations[0].status, "counterexample", "{bad:?}");
  // An invariant that holds at entry but is not preserved: use
  // `i < n + 1` with a body that overshoots by 2 instead.
  let overshoot = good_src.replace("i = i + 1", "i = i + 2");
  let overshoot = overshoot.replace("i <= n", "i < n + 1");
  let receipt = run_receipt(&overshoot, None, &solver);
  let invariant = receipt
    .obligations
    .iter()
    .find(|obligation| obligation.kind == "invariant");
  assert_eq!(
    invariant.map(|obligation| obligation.status.as_str()),
    Some("counterexample"),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_false_is_never_proven() {
  // Runtime invariant checks run at the loop head even when the guard
  // is already false, so initiation must not be guard-conditioned:
  // `#[invariant(false)]` with `i = 10` and guard `i < 5` is refuted
  // at initiation, never proven vacuously through the guard.
  let source = r"export fn f(n: Int) -> Int {
  let mut i = 10
  #[invariant(false)]
  while i < 5 {
    i = i + 1
  }
  i
}
";
  let solver = super::Z3Solver::new();
  let receipt = run_receipt(source, None, &solver);
  if receipt.obligations[0].solver_status.as_deref() == Some("unavailable") {
    return;
  }
  assert_eq!(
    receipt.obligations[0].status, "counterexample",
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_over_effectful_callee_is_not_proven() {
  // `tick` calls the effect operation `next()` yet declares no
  // effects, so it must not be admitted as a pure callee: the two
  // `tick(0)` calls in preservation must not collapse into one
  // deterministic term proving `a == b`.
  let source = r"effect Counter { fn next() -> Int }
fn tick(seed: Int) -> Int { next() + seed }
export fn f(n: Int) -> Int with Counter {
  let mut a = 0
  let mut b = 0
  #[invariant(a == b)]
  while a < n {
    a = a + tick(0)
    b = b + tick(0)
  }
  a
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(
    receipt.obligations[0].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[0].solver_status.as_deref(),
    Some("unsupported"),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_shadowed_in_body_is_not_proven() {
  // `x = x + 1` makes the outer `x` 1, but the shadowing `let x = 0`
  // must not rebind the substituted variable: the invariant refers to
  // the outer `x` again at the next iteration.
  let source = r"export fn f(n: Int) -> Int {
  let mut x = 0
  #[invariant(x == 0)]
  while n > 0 {
    x = x + 1
    let x = 0
  }
  x
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(
    receipt.obligations[0].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[0].solver_status.as_deref(),
    Some("unsupported"),
    "{receipt:?}"
  );
  assert!(
    receipt.obligations[0]
      .unsupported_reason
      .as_deref()
      .is_some_and(|reason| reason.contains("shadow")),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_body_shadow_of_captured_name_is_not_proven() {
  // `x = i` captures the outer `i` in `x`'s substitution; the later
  // `let i = 0` shadows that captured name and must poison
  // preservation instead of rewriting `x` to 0 (the body really sets
  // `x` to the outer `i`, here 10).
  let source = r"export fn f() -> Int {
  let mut i = 10
  let mut x = 0
  #[invariant(x == 0)]
  while i > 0 {
    x = i
    let i = 0
  }
  x
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(
    receipt.obligations[0].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[0].solver_status.as_deref(),
    Some("unsupported"),
    "{receipt:?}"
  );
  assert!(
    receipt.obligations[0]
      .unsupported_reason
      .as_deref()
      .is_some_and(|reason| reason.contains("shadow")),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_prefix_shadow_of_captured_name_is_not_proven() {
  // `let a = i` captures the parameter `i`; the later `let i = 5`
  // shadows it. Initiation must not rewrite `a` to 5: `a` still holds
  // the parameter's value, so `a == 5` is not established.
  let source = r"export fn f(i: Int) -> Int {
  let a = i
  let i = 5
  #[invariant(a == 5)]
  while i > 0 {
    i = i - 1
  }
  a
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(
    receipt.obligations[0].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[0].solver_status.as_deref(),
    Some("unsupported"),
    "{receipt:?}"
  );
  assert!(
    receipt.obligations[0]
      .unsupported_reason
      .as_deref()
      .is_some_and(|reason| reason.contains("shadow")),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_preservation_does_not_assume_unsupported_sibling() {
  // The second invariant is unsupported (`let k = 0` shadows the `k`
  // it reads), so the first invariant's preservation must not assume
  // it: assuming `i == -1` would make `i + 1 <= 0` trivially follow,
  // but with only itself assumed the first invariant is refuted by
  // the body's `i = i + 1`.
  let source = r"export fn f() -> Int {
  let mut i = 0
  let mut k = 0
  #[invariant(i <= 0)]
  #[invariant(i == -1 && k == 0)]
  while i < 10 {
    i = i + 1
    let k = 0
  }
  i
}
";
  let solver = super::Z3Solver::new();
  let receipt = run_receipt(source, None, &solver);
  if receipt.obligations[0].solver_status.as_deref() == Some("unavailable") {
    return;
  }
  assert_eq!(receipt.obligations.len(), 2, "{receipt:?}");
  assert_eq!(
    receipt.obligations[0].status, "counterexample",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[1].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[1].solver_status.as_deref(),
    Some("unsupported"),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_after_preceding_loop_is_not_proven() {
  // The first loop increments `x`, so `x == 0` does not hold when the
  // second loop starts; prefix bindings from before the first loop
  // must not prove its initiation.
  let source = r"export fn f(n: Int) -> Int {
  let mut x = 0
  let mut i = 0
  while i < n {
    x = x + 1
    i = i + 1
  }
  #[invariant(x == 0)]
  while i < n {
    i = i + 1
  }
  x
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(
    receipt.obligations[0].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[0].solver_status.as_deref(),
    Some("unsupported"),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_let_capture_in_predicate_is_not_proven() {
  // `let i = n` captures the outer `n` in `i`'s substitution; the
  // invariant's inner `let n = 0` must not rebind that captured `n`
  // (which would claim `i == n` holds trivially in the then-branch):
  // the whole initiation poisons as runtime-guarded instead.
  let source = r"export fn f(n: Int, c: Bool) -> Int {
  let i = n
  #[invariant(if c {
    let n = 0
    i == n
  } else {
    i == n
  })]
  while i < n {
  }
  i
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(
    receipt.obligations[0].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[0].solver_status.as_deref(),
    Some("unsupported"),
    "{receipt:?}"
  );
  assert!(
    receipt.obligations[0]
      .unsupported_reason
      .as_deref()
      .is_some_and(|reason| reason.contains("capture")),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_after_match_prefix_is_not_proven() {
  // The `match` before the loop sets `x = 5` when `n == 0`; ignoring
  // it would leave the stale `x == 0` proving initiation. The match
  // is outside the prefix whitelist and poisons initiation.
  let source = r"export fn f(n: Int) -> Int {
  let mut x = 0
  let mut i = 0
  match n {
    0 => { x = 5 },
    _ => {}
  }
  #[invariant(x == 0)]
  while i < n {
    i = i + 1
    x = x + 0
  }
  x
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(
    receipt.obligations[0].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert_eq!(
    receipt.obligations[0].solver_status.as_deref(),
    Some("unsupported"),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_benign_prefix_rebinding_is_proven() {
  // Consecutive `let a = 1; let a = 2` rebinds a new name whose own
  // (and no other captured) value references the outer `a`, so it is
  // not a captured shadow and still proves.
  let source = r"export fn f(n: Int) -> Int {
  let a = 1
  let a = 2
  let mut i = 0
  #[invariant(a == 2 && i <= n)]
  while i < n {
    i = i + 1
  }
  a
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(receipt.obligations[0].status, "proven", "{receipt:?}");
  assert!(receipt.diagnostics.is_empty(), "{receipt:?}");
}

#[test]
fn loop_invariant_pure_prefix_rhs_is_proven() {
  // A pure arithmetic right-hand side (`let y = n + 1`) is inside the
  // prefix whitelist and still proves.
  let source = r"export fn f(n: Int) -> Int {
  let y = n + 1
  let mut i = 0
  #[invariant(i <= y && y == n + 1)]
  while i < y {
    i = i + 1
  }
  i
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(receipt.obligations[0].status, "proven", "{receipt:?}");
  assert!(receipt.diagnostics.is_empty(), "{receipt:?}");
}

#[test]
fn return_in_nested_block_is_not_proven() {
  // Both branches `return`, so the function result is 1 or 2, never
  // the trailing `10`: the ensures is false and must not prove even
  // with a solver that answers unsat to everything.
  let source = r"#[ensures(result == 10)]
export fn f(c: Bool) -> Int {
  let y = if c { return 1 } else { return 2 }
  10
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  assert_eq!(receipt.obligations[0].kind, "ensures", "{receipt:?}");
  assert_eq!(
    receipt.obligations[0].status, "runtime-guarded",
    "{receipt:?}"
  );
  assert!(
    receipt.functions[0]
      .unsupported_reason
      .as_deref()
      .is_some_and(|reason| reason.contains("nested block")),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_param_shadow_is_not_proven() {
  // `let mut n = 0` shadows the parameter `n` that `requires`
  // mentions: the loop variable starts at 0, so `ok` becomes 0 on
  // the first iteration and `ok == 1` is false.
  let source = r"#[requires(n >= 10)]
export fn f(n: Int) -> Int {
  let mut n = 0
  let mut ok = 1
  #[invariant(ok == 1)]
  while n < 5 {
    ok = if n >= 10 { 1 } else { 0 }
    n = n + 1
  }
  ok
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  let invariant = receipt
    .obligations
    .iter()
    .find(|obligation| obligation.kind == "invariant")
    .unwrap();
  assert_eq!(invariant.status, "runtime-guarded", "{receipt:?}");
  assert!(
    invariant
      .unsupported_reason
      .as_deref()
      .is_some_and(|reason| reason.contains("shadow")),
    "{receipt:?}"
  );
}

#[test]
fn loop_invariant_number_local_is_not_proven() {
  // `x` is a `Number` local (`x = h`): `x <= 0 || x >= 1` holds for
  // every integer but not for `x = -0.5`, which the loop reaches.
  let source = r"export fn f(h: Number) -> Number {
  let mut x = h
  #[invariant(x <= 0 || x >= 1)]
  while x < 0 {
    x = x + 1
  }
  x
}
";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt(source, None, &solver);
  let invariant = receipt
    .obligations
    .iter()
    .find(|obligation| obligation.kind == "invariant")
    .unwrap();
  assert_eq!(invariant.status, "runtime-guarded", "{receipt:?}");
  assert!(
    invariant
      .unsupported_reason
      .as_deref()
      .is_some_and(|reason| reason.contains("Number")),
    "{receipt:?}"
  );
}

fn write_dep(root: &Path, rel: &str, text: &str) {
  let path = root.join(rel);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

/// A one-file package importing `double` from a `node_modules`
/// dependency whose `.d.ts` is `dts`, verified and receipted.
fn run_receipt_with_dep(source: &str, dts: &str) -> super::VerificationReceipt {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  write_dep(
    root,
    "node_modules/dep-togi/package.json",
    "{\n  \"name\": \"dep-togi\",\n  \"exports\": {\n    \".\": {\n      \"types\": \"./dist/index.d.ts\",\n      \"import\": \"./dist/index.js\"\n    }\n  }\n}\n",
  );
  write_dep(root, "node_modules/dep-togi/dist/index.d.ts", dts);
  write_dep(
    root,
    "node_modules/dep-togi/dist/index.js",
    "export function double(x) { return x * 2; }\n",
  );
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, root.to_string_lossy().into_owned(), vec![file]);
  verify_package_with_solver(&db, package, None, &unavailable())
}

/// A dependency with two entrypoints — root `dist/index.d.ts` and
/// subpath `./extra` → `dist/zextra.d.ts` (sorting after `index`, so
/// a package-wide path-order scan would wrongly pick the root file)
/// — both tagging a fn named `create`.
fn run_receipt_with_two_entry_dep(source: &str) -> super::VerificationReceipt {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let tagged_create = "/** @togi-interface 1 */\n\n\
    /** @togi fn create(x: Int) -> Int */\n\
    export function create(x: number): number;\n";
  write_dep(
    root,
    "node_modules/dep-togi/package.json",
    "{\n  \"name\": \"dep-togi\",\n  \"exports\": {\n    \
     \".\": { \"types\": \"./dist/index.d.ts\", \"import\": \"./dist/index.js\" },\n    \
     \"./extra\": { \"types\": \"./dist/zextra.d.ts\", \"import\": \"./dist/zextra.js\" }\n  }\n}\n",
  );
  write_dep(root, "node_modules/dep-togi/dist/index.d.ts", tagged_create);
  write_dep(
    root,
    "node_modules/dep-togi/dist/zextra.d.ts",
    tagged_create,
  );
  write_dep(
    root,
    "node_modules/dep-togi/dist/index.js",
    "export function create(x) { return x; }\n",
  );
  write_dep(
    root,
    "node_modules/dep-togi/dist/zextra.js",
    "export function create(x) { return x; }\n",
  );
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, root.to_string_lossy().into_owned(), vec![file]);
  verify_package_with_solver(&db, package, None, &unavailable())
}

const TAGGED_DTS: &str = "/** @togi-interface 1 */\n\n\
  /** @togi fn double(x: Int) -> Int */\n\
  export function double(x: number): number;\n";

#[test]
fn tagged_dep_call_is_a_package_tag_axiom() {
  let source = "import { double } from 'dep-togi'\n\n\
                #[requires(x > 0)]\n\
                #[ensures(result > x)]\n\
                export fn bump(x: Int) -> Int = double(x) + 1\n";
  let receipt = run_receipt_with_dep(source, TAGGED_DTS);
  assert_eq!(receipt.axioms.len(), 1, "{receipt:?}");
  let axiom = &receipt.axioms[0];
  assert_eq!(axiom.callee, "double", "{receipt:?}");
  assert_eq!(axiom.function, "bump", "{receipt:?}");
  assert!(
    axiom.reason.contains("package tag")
      && axiom.reason.contains("dep-togi")
      && axiom
        .reason
        .contains("node_modules/dep-togi/dist/index.d.ts"),
    "the axiom reason must name the package and the @togi tag origin \
     file, got: {}",
    axiom.reason
  );
}

#[test]
fn plain_dep_call_keeps_the_generic_axiom() {
  // No `@togi` interface: the dependency is trusted only as plain
  // extern, so the receipt keeps the generic unverified reason.
  let source = "import { double } from 'dep-togi'\n\n\
                export fn bump(x: Int) -> Int = double(x) + 1\n";
  let receipt = run_receipt_with_dep(source, "export function double(x: number): number;\n");
  assert_eq!(receipt.axioms.len(), 1, "{receipt:?}");
  assert_eq!(
    receipt.axioms[0].reason, "call to unverified/extern function",
    "{receipt:?}"
  );
}

#[test]
fn tagged_namespace_dep_call_is_a_package_tag_axiom() {
  let source = "import * as dep from 'dep-togi'\n\n\
                export fn bump(x: Int) -> Int = dep.double(x) + 1\n";
  let receipt = run_receipt_with_dep(source, TAGGED_DTS);
  assert_eq!(receipt.axioms.len(), 1, "{receipt:?}");
  assert_eq!(receipt.axioms[0].callee, "dep.double", "{receipt:?}");
  assert!(
    receipt.axioms[0].reason.contains("package tag"),
    "{receipt:?}"
  );
}

#[test]
fn subpath_dep_call_axiom_names_the_subpath_file() {
  // Both entrypoints tag `create`; the subpath call's axiom must
  // name the file `./extra` resolved to, not the root entrypoint a
  // package-wide scan would find first in path order.
  let source = "import { create } from 'dep-togi/extra'\n\n\
                export fn bump(x: Int) -> Int = create(x) + 1\n";
  let receipt = run_receipt_with_two_entry_dep(source);
  assert_eq!(receipt.axioms.len(), 1, "{receipt:?}");
  assert_eq!(receipt.axioms[0].callee, "create", "{receipt:?}");
  assert_eq!(
    receipt.axioms[0].reason,
    "package tag from 'dep-togi' (node_modules/dep-togi/dist/zextra.d.ts): create",
    "{receipt:?}"
  );
}

#[test]
fn root_dep_call_axiom_still_names_the_root_file() {
  // Plain (root) dependency provenance is unchanged.
  let source = "import { create } from 'dep-togi'\n\n\
                export fn bump(x: Int) -> Int = create(x) + 1\n";
  let receipt = run_receipt_with_two_entry_dep(source);
  assert_eq!(receipt.axioms.len(), 1, "{receipt:?}");
  assert_eq!(
    receipt.axioms[0].reason,
    "package tag from 'dep-togi' (node_modules/dep-togi/dist/index.d.ts): create",
    "{receipt:?}"
  );
}

#[test]
fn subpath_namespace_dep_call_axiom_names_the_subpath_file() {
  let source = "import * as dep from 'dep-togi/extra'\n\n\
                export fn bump(x: Int) -> Int = dep.create(x) + 1\n";
  let receipt = run_receipt_with_two_entry_dep(source);
  assert_eq!(receipt.axioms.len(), 1, "{receipt:?}");
  assert_eq!(receipt.axioms[0].callee, "dep.create", "{receipt:?}");
  assert!(
    receipt.axioms[0]
      .reason
      .contains("node_modules/dep-togi/dist/zextra.d.ts"),
    "{receipt:?}"
  );
}

#[test]
fn js_only_exports_namespace_dep_call_axiom_names_sibling_dts() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  write_dep(
    root,
    "node_modules/dep-togi/package.json",
    "{\n  \"name\": \"dep-togi\",\n  \"exports\": {\n    \".\": {\n      \"import\": \"./dist/index.js\"\n    }\n  }\n}\n",
  );
  write_dep(root, "node_modules/dep-togi/dist/index.d.ts", TAGGED_DTS);
  write_dep(
    root,
    "node_modules/dep-togi/dist/index.js",
    "export function double(x) { return x * 2; }\n",
  );
  let source = "import * as dep from 'dep-togi'\n\n\
                export fn bump(x: Int) -> Int = dep.double(x) + 1\n";
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, root.to_string_lossy().into_owned(), vec![file]);
  let receipt = verify_package_with_solver(&db, package, None, &unavailable());
  assert_eq!(receipt.axioms.len(), 1, "{receipt:?}");
  assert_eq!(receipt.axioms[0].callee, "dep.double", "{receipt:?}");
  assert_eq!(
    receipt.axioms[0].reason,
    "package tag from 'dep-togi' (node_modules/dep-togi/dist/index.d.ts): double",
    "{receipt:?}"
  );
}

#[test]
fn spec_slop_is_filtered_by_only_and_names_function() {
  let source = "#[ensures(result >= 0)]\n\
                fn absVal(x: Int) -> Int = if x >= 0 { x } else { -x }\n\
                #[ensures(x > 0)]\n\
                fn vacuousFn(x: Int) -> Int = x\n";
  let all = run_receipt(source, None, &unavailable());
  assert!(
    all.spec_slop.iter().any(|diagnostic| {
      diagnostic.function == "vacuousFn" && diagnostic.message.contains("does not constrain result")
    }),
    "{all:?}"
  );
  let filtered = run_receipt(source, Some("absVal"), &unavailable());
  assert!(
    filtered.spec_slop.is_empty(),
    "unselected-function slop must be filtered: {filtered:?}"
  );
  let selected = run_receipt(source, Some("vacuousFn"), &unavailable());
  assert_eq!(selected.spec_slop.len(), 1, "{selected:?}");
  assert_eq!(selected.spec_slop[0].function, "vacuousFn", "{selected:?}");
}

#[test]
fn ensures_without_result_is_spec_slop_even_without_solver() {
  let source = "#[ensures(x > 0)]\nfn f(x: Int) -> Int = x\n";
  let receipt = run_receipt(source, None, &unavailable());
  assert!(
    receipt
      .spec_slop
      .iter()
      .any(|d| { d.code == "togi/spec-slop" && d.message.contains("does not constrain result") }),
    "{receipt:?}"
  );
}

fn obligation_status<'a>(receipt: &'a super::VerificationReceipt, function: &str) -> &'a str {
  receipt
    .obligations
    .iter()
    .find(|obligation| obligation.function == function && obligation.kind == "ensures")
    .map_or_else(
      || panic!("no ensures obligation for {function}: {receipt:?}"),
      |o| &o.status,
    )
}

/// G4 (Gemini #4): same-package callee `ensures` are instantiated at
/// call sites, so a caller relying on a proven callee contract is
/// proven instead of getting a fabricated counterexample from an
/// unconstrained uninterpreted callee. Chosen semantics: ASSUME ALL
/// DECLARED (lowered, pure-context) callee contracts — standard
/// modular Hoare semantics; the callee's own obligation is still
/// reported independently (see the counterexampled-callee test).
#[test]
fn modular_callee_ensures_proves_caller() {
  // Both bounded into the safe-integer range (S25) so the
  // strengthened obligations stay exact in doubles.
  let source = "#[requires(x >= -9007199254740991 && x <= 9007199254740991)]\n\
                #[ensures(result >= 0)]\n\
                fn absVal(x: Int) -> Int = if x >= 0 { x } else { -x }\n\
                #[requires(x >= -9007199254740991 && x <= 9007199254740991)]\n\
                #[ensures(result >= 0)]\n\
                fn useAbs(x: Int) -> Int = absVal(x)\n";
  let solver = super::Z3Solver::new();
  let receipt = run_receipt(source, None, &solver);
  if obligation_status(&receipt, "absVal") == "runtime-guarded"
    && receipt
      .obligations
      .iter()
      .any(|o| o.solver_status.as_deref() == Some("unavailable"))
  {
    return;
  }
  assert_eq!(
    obligation_status(&receipt, "absVal"),
    "proven",
    "{receipt:?}"
  );
  assert_eq!(
    obligation_status(&receipt, "useAbs"),
    "proven",
    "{receipt:?}"
  );
  assert_eq!(receipt.counterexamples, 0, "{receipt:?}");
  // The emitted .smt2 for the caller (the `sumu verify --emit-smt`
  // path, via `receipt.functions`) carries the instantiated contract.
  let use_abs = receipt
    .functions
    .iter()
    .find(|function| function.function == "useAbs")
    .expect("useAbs lowered");
  let obligations = super::smt::emit_obligations(use_abs);
  assert_eq!(obligations.len(), 1, "{obligations:?}");
  assert!(
    obligations[0].content.contains("(>= (absVal x) 0)"),
    "instantiated callee ensures missing from smt2:\n{}",
    obligations[0].content
  );
}

#[test]
fn modular_counterexampled_callee_is_still_reported() {
  // Both directions of assume-all-declared: the caller proves under
  // the declared contract, but the callee's own false ensures is a
  // counterexample in the same receipt (package verdict still fails).
  let source = "#[ensures(result >= 0)]\n\
                fn buggy(x: Int) -> Int = -1\n\
                #[requires(x >= -9007199254740991 && x <= 9007199254740991)]\n\
                #[ensures(result >= 0)]\n\
                fn useBuggy(x: Int) -> Int = buggy(x)\n";
  let solver = super::Z3Solver::new();
  let receipt = run_receipt(source, None, &solver);
  if receipt
    .obligations
    .iter()
    .any(|o| o.solver_status.as_deref() == Some("unavailable"))
  {
    return;
  }
  assert_eq!(
    obligation_status(&receipt, "buggy"),
    "counterexample",
    "{receipt:?}"
  );
  assert_eq!(
    obligation_status(&receipt, "useBuggy"),
    "proven",
    "{receipt:?}"
  );
  assert_eq!(receipt.counterexamples, 1, "{receipt:?}");
}

#[test]
fn modular_unsupported_callee_ensures_is_not_assumed() {
  // A callee whose ensures clause is outside the SMT fragment
  // (`/` here) stays runtime-guarded and contributes no contract:
  // the caller must not be proven through it.
  let source = "#[ensures(result / 2 >= 0)]\n\
                fn half(x: Int) -> Int = x / 2\n\
                #[ensures(result >= 0)]\n\
                fn useHalf(x: Int) -> Int = half(x)\n";
  let solver = super::Z3Solver::new();
  let receipt = run_receipt(source, None, &solver);
  if receipt
    .obligations
    .iter()
    .any(|o| o.solver_status.as_deref() == Some("unavailable"))
  {
    return;
  }
  assert_eq!(
    obligation_status(&receipt, "half"),
    "runtime-guarded",
    "{receipt:?}"
  );
  assert_ne!(
    obligation_status(&receipt, "useHalf"),
    "proven",
    "{receipt:?}"
  );
}

#[test]
fn modular_callee_requires_gate_instantiation() {
  // Callee ensures are instantiated only under the callee's
  // requires (merged with parameter refinements): a caller whose
  // own requires establishes them proves; one without does not.
  // `pos` and `usePosReq` are also bounded above into the
  // safe-integer range (S25); `usePos` stays unbounded and must
  // not prove.
  let source = "#[requires(x > 0 && x <= 9007199254740991)]\n\
                #[ensures(result > 0)]\n\
                fn pos(x: Int) -> Int = x\n\
                #[ensures(result > 0)]\n\
                fn usePos(x: Int) -> Int = pos(x)\n\
                #[requires(x > 0 && x <= 9007199254740991)]\n\
                #[ensures(result > 0)]\n\
                fn usePosReq(x: Int) -> Int = pos(x)\n";
  let solver = super::Z3Solver::new();
  let receipt = run_receipt(source, None, &solver);
  if receipt
    .obligations
    .iter()
    .any(|o| o.solver_status.as_deref() == Some("unavailable"))
  {
    return;
  }
  assert_eq!(obligation_status(&receipt, "pos"), "proven", "{receipt:?}");
  assert_eq!(
    obligation_status(&receipt, "usePosReq"),
    "proven",
    "{receipt:?}"
  );
  assert_ne!(
    obligation_status(&receipt, "usePos"),
    "proven",
    "{receipt:?}"
  );
}

#[test]
fn modular_recursive_callee_terminates_and_self_call_is_not_assumed() {
  // A recursive callee's contract may be used by a non-recursive
  // caller (emit must terminate: instantiation never unfolds the
  // callee body), but a function never assumes its own ensures at
  // its own recursive call site.
  // Bounded into the safe-integer range (S25): `x - 1` on the
  // else branch then stays in range, as does the parameter.
  let source = "#[requires(x >= -9007199254740991 && x <= 9007199254740991)]\n\
                #[ensures(result >= 0)]\n\
                fn countdown(x: Int) -> Int = if x <= 0 { 0 } else { countdown(x - 1) }\n\
                #[requires(x >= -9007199254740991 && x <= 9007199254740991)]\n\
                #[ensures(result >= 0)]\n\
                fn useCountdown(x: Int) -> Int = countdown(x)\n\
                #[ensures(result >= 0)]\n\
                fn spin(x: Int) -> Int = spin(x)\n";
  let solver = super::Z3Solver::new();
  let receipt = run_receipt(source, None, &solver);
  if receipt
    .obligations
    .iter()
    .any(|o| o.solver_status.as_deref() == Some("unavailable"))
  {
    return;
  }
  assert_eq!(
    obligation_status(&receipt, "useCountdown"),
    "proven",
    "{receipt:?}"
  );
  assert_ne!(
    obligation_status(&receipt, "spin"),
    "proven",
    "self-recursive call must not assume its own ensures: {receipt:?}"
  );
}

#[test]
fn modular_effectful_callee_is_not_instantiated() {
  // An effectful callee never appears as a pure `Call` in a pure
  // caller (lowering rejects it), so no contract is instantiated
  // and the caller stays runtime-guarded with an axiom entry.
  let source = "#[ensures(result >= 0)]\n\
                fn effAbs(x: Int) -> Int with Js = if x >= 0 { x } else { -x }\n\
                #[ensures(result >= 0)]\n\
                fn useEff(x: Int) -> Int = effAbs(x)\n";
  let receipt = run_receipt(source, None, &unavailable());
  assert_eq!(
    obligation_status(&receipt, "useEff"),
    "runtime-guarded",
    "{receipt:?}"
  );
  assert!(
    receipt.axioms.iter().any(|axiom| axiom.callee == "effAbs"),
    "effectful callee must be an axiom: {receipt:?}"
  );
}

/// S25 (audit #63-C3) at receipt level: `inc` with an unbounded
/// `Int` parameter must not prove (it is false at `2^53` in the
/// emitted JavaScript), while the same contract with the
/// parameter bounded below the safe-integer ceiling proves.
#[test]
fn unbounded_int_inc_is_not_proven_but_bounded_inc_proves() {
  let solver = super::Z3Solver::new();
  let unbounded = "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let receipt = run_receipt(unbounded, None, &solver);
  if receipt
    .obligations
    .iter()
    .any(|o| o.solver_status.as_deref() == Some("unavailable"))
  {
    return;
  }
  assert_eq!(
    obligation_status(&receipt, "inc"),
    "counterexample",
    "{receipt:?}"
  );
  assert!(
    receipt.obligations.iter().any(|o| o.function == "inc"
      && o
        .counterexample
        .as_deref()
        .is_some_and(|model| model.contains("9007199254740992"))),
    "model must witness x = 2^53: {receipt:?}"
  );

  let bounded = "#[requires(x > 0 && x <= 9007199254740990)]\n\
                 #[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let receipt = run_receipt(bounded, None, &solver);
  assert_eq!(obligation_status(&receipt, "inc"), "proven", "{receipt:?}");
  assert!(receipt.is_strictly_proven(), "{receipt:?}");
}

fn run_receipt_files(
  sources: &[(&str, &str)],
  solver: &dyn super::Solver,
) -> super::VerificationReceipt {
  let db = Database::default();
  let files: Vec<SourceFile> = sources
    .iter()
    .map(|(path, source)| {
      SourceFile::new(&db, (*path).to_owned(), (*source).to_owned(), FileKind::Tg)
    })
    .collect();
  let package = Package::new(&db, String::new(), files);
  verify_package_with_solver(&db, package, None, solver)
}

/// Item 5: a pure `tick` in one file must not admit an impure
/// same-named `tick` (effectful body, no declared row) in another
/// file's calls as a pure callable. Resolution is by
/// `(file, name)` identity, so `useTick`'s call to its own file's
/// `tick` stays unverified even though `a.tg`'s `tick` is pure.
#[test]
fn pure_same_named_callee_in_other_file_does_not_admit_impure_call() {
  let pure = "fn tick(x: Int) -> Int = x + 1\n";
  let impure = "effect Counter { fn next() -> Int }\n\
                fn tick(seed: Int) -> Int { next() + seed }\n\
                #[ensures(result >= 0)]\n\
                fn useTick(x: Int) -> Int = tick(x)\n";
  let solver = super::FnSolver {
    check_fn: |_smt: &str| SolverResult::Unsat,
  };
  let receipt = run_receipt_files(&[("a.tg", pure), ("b.tg", impure)], &solver);
  assert_eq!(
    obligation_status(&receipt, "useTick"),
    "runtime-guarded",
    "{receipt:?}"
  );
  let use_tick = receipt
    .functions
    .iter()
    .find(|function| function.function == "useTick")
    .unwrap_or_else(|| panic!("useTick lowered: {receipt:?}"));
  assert!(
    use_tick
      .unsupported_reason
      .as_deref()
      .is_some_and(|reason| reason.contains("unverified")),
    "b.tg tick call must lower as unverified: {receipt:?}"
  );
}
