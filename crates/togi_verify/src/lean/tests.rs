use std::collections::BTreeSet;

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::{
  checker::{LeanCheckResult, LeanChecker, LocalLeanChecker, try_prove_obligation},
  emit_lean_module,
  emit_lean_prop,
  emit_lean_term,
  goal_name,
  open_goal_for,
};
use crate::{
  VerificationReceipt,
  ir::{VBinaryOp, VExpr, lower_function},
};

fn lower(source: &str, function: &str) -> (crate::ir::VFunction, Vec<crate::ir::AxiomEntry>) {
  lower_with_pure(source, function, &[])
}

fn lower_with_pure(
  source: &str,
  function: &str,
  pure: &[&str],
) -> (crate::ir::VFunction, Vec<crate::ir::AxiomEntry>) {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let _package = Package::new(&db, String::new(), vec![file]);
  let tree = togi_hir::module_item_tree(&db, file);
  let mut axioms = Vec::new();
  let pure_callees: BTreeSet<String> = pure.iter().map(|name| (*name).to_owned()).collect();
  for item in &tree.items {
    if let togi_hir::Item::Function(item) = item
      && item.name == function
    {
      let with = togi_hir::function_body_with_source_map(&db, file, item.id);
      let lowered = lower_function(
        "main.tg",
        &item.name,
        &with.body,
        &pure_callees,
        &mut axioms,
      );
      return (lowered, axioms);
    }
  }
  panic!("function {function} not found");
}

#[test]
fn lean_export_def_theorem_and_open_goal() {
  let source = "#[requires(valid: x > 0)]\n\
                #[ensures(hit: result > x)]\n\
                fn inc(x: Int) -> Int = x + 1\n";
  let (function, _axioms) = lower(source, "inc");
  let receipt = VerificationReceipt::default();
  let lean = emit_lean_module(&receipt, std::slice::from_ref(&function));
  assert!(
    lean.contains("def inc (x : Int) : Int := (x + 1)"),
    "{lean}"
  );
  assert!(lean.contains("theorem inc_hit"), "{lean}");
  assert!(lean.contains("(h_valid : (x > 0))"), "{lean}");
  assert!(lean.contains(":= by sorry"), "{lean}");

  let clause = &function.ensures[0];
  let goal = open_goal_for(
    &function,
    "ensures",
    clause.name.as_deref(),
    0,
    clause.expr.as_ref().unwrap(),
  );
  assert_eq!(goal.goal_name, "inc_hit");
  assert_eq!(goal.hypotheses.len(), 1);
  assert!(goal.target.contains("(x + 1)"), "{}", goal.target);
  assert!(
    goal.lean_skeleton.contains("theorem inc_hit"),
    "{}",
    goal.lean_skeleton
  );
}

fn bin(op: VBinaryOp, left: VExpr, right: VExpr) -> VExpr {
  VExpr::Binary(op, Box::new(left), Box::new(right))
}

#[test]
fn lean_prop_vs_term_operators() {
  let expr = bin(
    VBinaryOp::And,
    bin(VBinaryOp::Ge, VExpr::Var("x".to_owned()), VExpr::IntLit(0)),
    bin(VBinaryOp::Le, VExpr::Var("x".to_owned()), VExpr::IntLit(10)),
  );
  let prop = emit_lean_prop(&expr);
  assert_eq!(prop, "((x ≥ 0) ∧ (x ≤ 10))", "{prop}");
  assert!(!prop.contains("&&"), "{prop}");
  let term = emit_lean_term(&expr);
  assert_eq!(term, "((decide (x ≥ 0)) && (decide (x ≤ 10)))", "{term}");
  assert!(!term.contains('∧'), "{term}");

  let eq = bin(VBinaryOp::Eq, VExpr::Var("x".to_owned()), VExpr::IntLit(1));
  assert_eq!(emit_lean_prop(&eq), "(x = 1)");
  assert_eq!(emit_lean_term(&eq), "(decide (x = 1))");
  let ne = bin(VBinaryOp::Ne, VExpr::Var("x".to_owned()), VExpr::IntLit(1));
  assert_eq!(emit_lean_prop(&ne), "(x ≠ 1)");
  assert_eq!(emit_lean_term(&ne), "(decide (x ≠ 1))");

  let not = VExpr::Unary(crate::ir::VUnaryOp::Not, Box::new(eq));
  assert_eq!(emit_lean_prop(&not), "(¬ (x = 1))");
  assert_eq!(emit_lean_term(&not), "(!(decide (x = 1)))");
}

#[test]
fn lean_bool_returning_def_and_prop_theorem() {
  let source = "#[requires(lo <= x && x <= hi)]\n\
                #[ensures(hit: result)]\n\
                fn in_range(x: Int, lo: Int, hi: Int) -> Bool = x >= lo && x <= hi\n";
  let (function, _axioms) = lower(source, "in_range");
  let receipt = VerificationReceipt::default();
  let lean = emit_lean_module(&receipt, std::slice::from_ref(&function));
  assert!(
    lean.contains(
      "def in_range (x : Int) (lo : Int) (hi : Int) : Bool := \
       ((decide (x ≥ lo)) && (decide (x ≤ hi)))"
    ),
    "{lean}"
  );
  assert!(lean.contains("(h_req_0 : ((lo ≤ x) ∧ (x ≤ hi)))"), "{lean}");
  assert!(lean.contains("theorem in_range_hit"), "{lean}");
  // `result` is substituted by the body, which in Prop context is
  // the conjunction of its comparisons.
  assert!(
    lean.contains(": ((x ≥ lo) ∧ (x ≤ hi)) := by sorry"),
    "{lean}"
  );
}

/// Runs a real-`lean` assertion, skipping gracefully when no
/// `lean` binary is on `PATH` (the `Unavailable` arm mirrors the
/// real-Z3 test in `smt::tests`); inside `nix develop` Lean 4.35.0
/// is present and every assertion below actually runs.
fn assert_real_lean<F>(check: F)
where
  F: FnOnce(&dyn LeanChecker),
{
  let checker = LocalLeanChecker::default();
  match checker.check_source("theorem probe_ok_true : True := by trivial\n") {
    LeanCheckResult::Unavailable(_) => {},
    _ => check(&checker),
  }
}

#[test]
fn missing_lean_binary_is_unavailable() {
  let checker = LocalLeanChecker {
    binary: std::path::PathBuf::from("/nonexistent-togi-lean-for-tests"),
    timeout: std::time::Duration::from_secs(30),
  };
  let result = checker.check_source("theorem probe_no_source : True := by trivial\n");
  assert!(
    matches!(result, LeanCheckResult::Unavailable(_)),
    "{result:?}"
  );
}

#[test]
fn real_lean_accepts_emitted_modules_with_sorry() {
  assert_real_lean(|checker| {
    let bump_source = "#[requires(x >= 0)]\n\
                       #[ensures(result >= x)]\n\
                       fn bump(x: Int) -> Int = x + 1\n";
    let (bump, _axioms) = lower(bump_source, "bump");
    let receipt = VerificationReceipt::default();
    let lean = emit_lean_module(&receipt, std::slice::from_ref(&bump));
    match checker.check_source(&lean) {
      LeanCheckResult::HasSorry(message) => {
        assert!(message.contains("sorry"), "{message}");
      },
      other => panic!("expected HasSorry for emitted bump module, got {other:?}:\n{lean}"),
    }

    let ispos_source = "#[requires(n > 0)]\n\
                        #[ensures(result == true || result == false)]\n\
                        fn isPos(n: Int) -> Bool = n > 0\n";
    let (is_pos, _axioms) = lower(ispos_source, "isPos");
    let lean = emit_lean_module(&receipt, std::slice::from_ref(&is_pos));
    match checker.check_source(&lean) {
      LeanCheckResult::HasSorry(message) => {
        assert!(message.contains("sorry"), "{message}");
      },
      other => panic!("expected HasSorry for emitted isPos module, got {other:?}:\n{lean}"),
    }
  });
}

#[test]
fn real_lean_try_prove_obligation_proves_bump_and_ispos() {
  assert_real_lean(|checker| {
    let bump_source = "#[requires(x >= 0)]\n\
                       #[ensures(result >= x)]\n\
                       fn bump(x: Int) -> Int = x + 1\n";
    let (bump, _axioms) = lower(bump_source, "bump");
    let goal = goal_name("bump", "ensures", None, 0);
    let result = try_prove_obligation(
      checker,
      std::slice::from_ref(&bump),
      &bump,
      &goal,
      bump.ensures[0].expr.as_ref().unwrap(),
    );
    assert_eq!(result, LeanCheckResult::Proven, "bump must prove cleanly");

    let ispos_source = "#[requires(n > 0)]\n\
                        #[ensures(result == true || result == false)]\n\
                        fn isPos(n: Int) -> Bool = n > 0\n";
    let (is_pos, _axioms) = lower(ispos_source, "isPos");
    let goal = goal_name("isPos", "ensures", None, 0);
    let result = try_prove_obligation(
      checker,
      std::slice::from_ref(&is_pos),
      &is_pos,
      &goal,
      is_pos.ensures[0].expr.as_ref().unwrap(),
    );
    assert_eq!(result, LeanCheckResult::Proven, "isPos must prove cleanly");
  });
}

#[test]
fn real_lean_rejects_broken_theorem() {
  assert_real_lean(|checker| {
    let bump_source = "#[requires(x >= 0)]\n\
                       #[ensures(result >= x)]\n\
                       fn bump(x: Int) -> Int = x + 1\n";
    let (bump, _axioms) = lower(bump_source, "bump");
    // Deliberately false: `x >= 0` does not prove `x < 0`.
    let broken = bin(VBinaryOp::Lt, VExpr::Var("x".to_owned()), VExpr::IntLit(0));
    let result = try_prove_obligation(
      checker,
      std::slice::from_ref(&bump),
      &bump,
      "bump_broken",
      &broken,
    );
    assert!(
      matches!(result, LeanCheckResult::Failed(_)),
      "broken theorem must be rejected, got {result:?}"
    );
  });
}

/// SV4 #64: a module function named `max` must not be captured
/// by (or ambiguous with) the Lean prelude `Max.max`. Calls are
/// emitted `_root_.`-qualified (see `lean` module docs).
#[test]
fn lean_module_qualifies_prelude_colliding_callee() {
  let source = "fn max(a: Int, b: Int) -> Int = a\n\
                #[ensures(result >= b)]\n\
                fn top(a: Int, b: Int) -> Int = max(a, b)\n";
  let (max_fn, _axioms) = lower_with_pure(source, "max", &["max"]);
  let (top, _axioms) = lower_with_pure(source, "top", &["max"]);
  let receipt = VerificationReceipt::default();
  let lean = emit_lean_module(&receipt, &[max_fn, top]);
  assert!(
    lean.contains("def max (a : Int) (b : Int) : Int := a"),
    "{lean}"
  );
  assert!(
    lean.contains(":= _root_.max a b"),
    "call must be root-qualified: {lean}"
  );
  assert!(
    lean.contains("(_root_.max a b ≥ b)"),
    "theorem target must be root-qualified: {lean}"
  );
}

#[test]
fn real_lean_emitted_max_module_is_not_ambiguous() {
  assert_real_lean(|checker| {
    let source = "fn max(a: Int, b: Int) -> Int = a\n\
                  #[ensures(result >= b)]\n\
                  fn top(a: Int, b: Int) -> Int = max(a, b)\n";
    let (max_fn, _axioms) = lower_with_pure(source, "max", &["max"]);
    let (top, _axioms) = lower_with_pure(source, "top", &["max"]);
    let receipt = VerificationReceipt::default();
    let lean = emit_lean_module(&receipt, &[max_fn, top]);
    match checker.check_source(&lean) {
      LeanCheckResult::HasSorry(message) => {
        assert!(message.contains("sorry"), "{message}");
        assert!(!message.contains("Ambiguous"), "{message}");
      },
      other => panic!(
        "expected HasSorry (not Ambiguous-max) for emitted max module, got {other:?}:\n{lean}"
      ),
    }
  });
}

/// SV4 #64 fallback path: the false `top` ensures (`max` returns
/// its first argument, so `result >= b` is refutable) must never
/// be lean-proven — neither with the module helper in scope
/// (`_root_.max` is the module def, and the goal is false) nor
/// with only `top` in scope (`_root_.max` is then unknown, so
/// Lean fails closed instead of capturing prelude `Max.max`,
/// whose `max a b ≥ b` used to prove this false goal).
#[test]
fn real_lean_false_ensures_via_max_helper_not_proven() {
  assert_real_lean(|checker| {
    let source = "fn max(a: Int, b: Int) -> Int = a\n\
                  #[ensures(result >= b)]\n\
                  fn top(a: Int, b: Int) -> Int = max(a, b)\n";
    let (max_fn, _axioms) = lower_with_pure(source, "max", &["max"]);
    let (top, _axioms) = lower_with_pure(source, "top", &["max"]);
    let goal = goal_name("top", "ensures", None, 0);
    let expr = top.ensures[0].expr.as_ref().unwrap();
    for functions in [&[max_fn, top.clone()][..], std::slice::from_ref(&top)] {
      let result = try_prove_obligation(checker, functions, &top, &goal, expr);
      assert!(
        matches!(result, LeanCheckResult::Failed(_)),
        "false ensured via max must fail, got {result:?}"
      );
    }
  });
}

/// SV4 #64 helpers: a true ensures that calls a sibling helper
/// proves when the module functions are passed as helpers.
#[test]
fn real_lean_true_ensures_via_sibling_helper_proves() {
  assert_real_lean(|checker| {
    let source = "fn inc(x: Int) -> Int = x + 1\n\
                  #[ensures(result > x)]\n\
                  fn top(x: Int) -> Int = inc(x)\n";
    let (inc, _axioms) = lower_with_pure(source, "inc", &["inc"]);
    let (top, _axioms) = lower_with_pure(source, "top", &["inc"]);
    let goal = goal_name("top", "ensures", None, 0);
    let result = try_prove_obligation(
      checker,
      &[inc, top.clone()],
      &top,
      &goal,
      top.ensures[0].expr.as_ref().unwrap(),
    );
    assert_eq!(
      result,
      LeanCheckResult::Proven,
      "true sibling ensures must prove"
    );
  });
}

#[test]
fn extern_calls_become_axioms() {
  let source = "fn f(x: Int) -> Int = external(x)\n";
  let (_function, axioms) = lower(source, "f");
  assert_eq!(axioms.len(), 1, "{axioms:?}");
  assert_eq!(axioms[0].callee, "external");
  assert_eq!(axioms[0].function, "f");
  let json = super::axioms_json(&axioms);
  assert!(json.contains("\"callee\":\"external\""), "{json}");
}

/// G11(a): an obligation the receipt marks proven must be emitted
/// with the real (Lean-checked) tactic proof, not `sorry`.
#[test]
fn proven_obligation_emits_real_proof_not_sorry() {
  assert_real_lean(|checker| {
    let source = "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
    let (inc, _axioms) = lower(source, "inc");
    let mut receipt = VerificationReceipt::default();
    receipt
      .obligations
      .push(crate::receipt::ContractObligation {
        file: "main.tg".to_owned(),
        function: "inc".to_owned(),
        kind: "ensures".to_owned(),
        name: None,
        status: "proven".to_owned(),
        counterexample: None,
        solver_status: Some("unsat".to_owned()),
        unsupported_reason: None,
      });
    let lean = emit_lean_module(&receipt, std::slice::from_ref(&inc));
    assert!(lean.contains("omega"), "real proof expected:\n{lean}");
    assert!(
      !lean.contains("sorry"),
      "proven theorem must not be sorry:\n{lean}"
    );
    assert!(lean.contains("PROVEN"), "proof must be labeled:\n{lean}");
    let result = checker.check_source(&lean);
    assert_eq!(
      result,
      LeanCheckResult::Proven,
      "emitted module must check clean:\n{lean}"
    );
  });
}

/// G11(a): an unproven obligation stays `sorry` but is labeled STUB.
#[test]
fn unproven_obligation_emits_labeled_sorry_stub() {
  let source = "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let (inc, _axioms) = lower(source, "inc");
  let receipt = VerificationReceipt::default();
  let lean = emit_lean_module(&receipt, std::slice::from_ref(&inc));
  assert!(lean.contains(":= by sorry"), "{lean}");
  assert!(lean.contains("STUB"), "stub must be labeled:\n{lean}");
}

/// G11(b): a match-bodied (unsupported, body-less) function's open
/// goal must bind `result` to the call term, never print it unbound.
#[test]
fn match_open_goal_binds_result_to_call() {
  let source = "#[ensures(result >= 0)]\n\
                fn fromMatch(x: Int) -> Int = match x {\n\
                  0 => 0\n\
                  _ => x\n\
                }\n";
  let (function, _axioms) = lower(source, "fromMatch");
  assert!(
    function.body.is_none(),
    "match body must be unsupported: {function:?}"
  );
  let clause = &function.ensures[0];
  let goal = open_goal_for(
    &function,
    "ensures",
    clause.name.as_deref(),
    0,
    clause.expr.as_ref().unwrap(),
  );
  assert!(
    goal.lean_skeleton.contains("_root_.fromMatch x"),
    "result must be bound to the call term: {}",
    goal.lean_skeleton
  );
  assert!(
    !goal.target.contains("result ≥"),
    "unbound result in target: {}",
    goal.target
  );
}

/// Item 14: negative integer literals print parenthesized, so a
/// literal after an operator or in application position cannot be
/// misparsed against Lean's unary `-`.
#[test]
fn lean_negative_int_literal_is_parenthesized() {
  assert_eq!(emit_lean_term(&VExpr::IntLit(-5)), "(-5)");
  let expr = bin(
    VBinaryOp::Add,
    VExpr::Var("x".to_owned()),
    VExpr::IntLit(-5),
  );
  assert_eq!(emit_lean_term(&expr), "(x + (-5))");
}

/// Item 14: `substitute` is capture-avoiding — substituting a term
/// referencing `y` under a `let y` alpha-renames the binder
/// instead of silently rebinding the inserted variable.
#[test]
fn lean_substitute_alpha_renames_capturing_let_binder() {
  let expr = VExpr::Let {
    name: "y".to_owned(),
    value: Box::new(VExpr::IntLit(1)),
    body: Box::new(VExpr::Var("x".to_owned())),
  };
  let substituted = expr.substitute("x", &VExpr::Var("y".to_owned()));
  let VExpr::Let { name, body, .. } = &substituted else {
    panic!("expected let: {substituted:?}");
  };
  assert_ne!(
    name, "y",
    "capturing binder must be renamed: {substituted:?}"
  );
  assert_eq!(**body, VExpr::Var("y".to_owned()));
  assert_eq!(emit_lean_term(&substituted), "(let y_0 := 1; y)");
}
