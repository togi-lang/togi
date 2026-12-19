use std::collections::BTreeSet;

use togi_db::{Database, Package, SourceFile};
use togi_syntax::FileKind;

use super::{
  FixedSolver,
  Solver,
  SolverResult,
  Z3Solver,
  contains_div_or_mod,
  emit_obligations,
  emit_proof_obligation,
  emit_requires_satisfiability,
  emit_smt_expr,
  z3_timeout_arg,
};
use crate::ir::{VBinaryOp, VClause, VExpr, VFunction, VType, lower_function};

fn lower(source: &str, function: &str) -> crate::ir::VFunction {
  let db = Database::default();
  let file = SourceFile::new(&db, "main.tg".to_owned(), source.to_owned(), FileKind::Tg);
  let package = Package::new(&db, String::new(), vec![file]);
  let _ = package;
  let tree = togi_hir::module_item_tree(&db, file);
  let mut axioms = Vec::new();
  for item in &tree.items {
    if let togi_hir::Item::Function(item) = item
      && item.name == function
    {
      let with = togi_hir::function_body_with_source_map(&db, file, item.id);
      return lower_function(
        "main.tg",
        &item.name,
        &with.body,
        &BTreeSet::new(),
        &mut axioms,
      );
    }
  }
  panic!("function {function} not found");
}

#[test]
fn emits_proof_obligation_for_inc() {
  let source = "#[requires(x > 0)]\n#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let function = lower(source, "inc");
  let obligations = emit_obligations(&function);
  assert_eq!(obligations.len(), 1, "{obligations:?}");
  let content = &obligations[0].content;
  assert!(content.contains("(set-logic ALL)"), "{content}");
  assert!(content.contains("(declare-const x Int)"), "{content}");
  assert!(content.contains("(declare-const result Int)"), "{content}");
  assert!(content.contains("(assert (= result (+ x 1)))"), "{content}");
  assert!(content.contains("(assert (> x 0))"), "{content}");
  assert!(content.contains("(assert (not (> result x)))"), "{content}");
  assert!(content.contains("(check-sat)"), "{content}");
  assert!(content.contains("(get-model)"), "{content}");
}

#[test]
fn emits_if_else_for_clamp() {
  let source = "#[ensures(result >= 0)]\n\
                fn clamp(x: Int) -> Int = if x < 0 { 0 } else { x }\n";
  let function = lower(source, "clamp");
  let obligations = emit_obligations(&function);
  assert_eq!(obligations.len(), 1, "{function:?}");
  let content = &obligations[0].content;
  assert!(content.contains("(ite (< x 0) 0 x)"), "{content}");
}

fn var(name: &str) -> VExpr {
  VExpr::Var(name.to_owned())
}

fn bin(op: VBinaryOp, left: VExpr, right: VExpr) -> VExpr {
  VExpr::Binary(op, Box::new(left), Box::new(right))
}

fn call(name: &str, args: Vec<VExpr>) -> VExpr {
  VExpr::Call {
    name: name.to_owned(),
    args,
  }
}

fn clause(kind: &str, expr: VExpr) -> VClause {
  VClause {
    kind: kind.to_owned(),
    name: None,
    expr: Some(expr),
    unsupported_reason: None,
  }
}

fn manual_function(
  params: Vec<(String, VType)>,
  return_type: VType,
  body: VExpr,
  requires: Vec<VClause>,
  ensures: Vec<VClause>,
) -> VFunction {
  VFunction {
    file: "main.tg".to_owned(),
    function: "f".to_owned(),
    params,
    return_type,
    body: Some(body),
    unsupported_reason: None,
    requires,
    ensures,
    refinements: Vec::new(),
  }
}

#[test]
fn bool_helper_call_declares_real_signature() {
  // `ready(flag, n) : Bool` used as the whole body.
  let function = manual_function(
    vec![
      ("flag".to_owned(), VType::Bool),
      ("n".to_owned(), VType::Int),
    ],
    VType::Bool,
    call("ready", vec![var("flag"), var("n")]),
    Vec::new(),
    vec![clause(
      "ensures",
      bin(VBinaryOp::Eq, var("result"), VExpr::BoolLit(true)),
    )],
  );
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert!(
    script.contains("(declare-fun ready (Bool Int) Bool)"),
    "{script}"
  );
  assert!(
    !script.contains("(declare-fun ready (Int Int) Int)"),
    "{script}"
  );

  // `score(x) : Int` used under a comparison.
  let function = manual_function(
    vec![("x".to_owned(), VType::Int)],
    VType::Bool,
    bin(
      VBinaryOp::Gt,
      call("score", vec![var("x")]),
      VExpr::IntLit(0),
    ),
    Vec::new(),
    vec![clause("ensures", var("result"))],
  );
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert!(script.contains("(declare-fun score (Int) Int)"), "{script}");
}

#[test]
fn let_bound_call_infers_return_sort_from_uses() {
  // `let y = f(flag); y` with a `Bool` return: `f` must be declared
  // `(Bool) -> Bool`, not defaulted to `Int`.
  let function = manual_function(
    vec![("flag".to_owned(), VType::Bool)],
    VType::Bool,
    VExpr::Let {
      name: "y".to_owned(),
      value: Box::new(call("f", vec![var("flag")])),
      body: Box::new(var("y")),
    },
    Vec::new(),
    vec![clause("ensures", var("result"))],
  );
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert!(script.contains("(declare-fun f (Bool) Bool)"), "{script}");
  assert!(!script.contains("(declare-fun f (Bool) Int)"), "{script}");

  // The bound name used under `&&` (not at the head) also types it.
  let function = manual_function(
    vec![("flag".to_owned(), VType::Bool)],
    VType::Bool,
    VExpr::Let {
      name: "y".to_owned(),
      value: Box::new(call("f", vec![var("flag")])),
      body: Box::new(bin(VBinaryOp::And, var("y"), VExpr::BoolLit(true))),
    },
    Vec::new(),
    vec![clause("ensures", var("result"))],
  );
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert!(script.contains("(declare-fun f (Bool) Bool)"), "{script}");
}

#[test]
fn helper_call_in_requires_is_declared() {
  let function = manual_function(
    vec![("flag".to_owned(), VType::Bool)],
    VType::Bool,
    var("flag"),
    vec![clause("requires", call("ready", vec![var("flag")]))],
    vec![clause("ensures", var("result"))],
  );
  let script = emit_requires_satisfiability(&function).unwrap();
  assert!(
    script.contains("(declare-fun ready (Bool) Bool)"),
    "{script}"
  );
  assert!(script.contains("(assert (ready flag))"), "{script}");
}

#[test]
fn div_and_mod_are_not_emitted_as_obligations() {
  // JS `%` truncates toward zero and `/` is floating-point; neither
  // matches SMT-LIB Euclidean div/mod, so obligations stay
  // runtime-guarded (no script) rather than risk an unsound verdict.
  for op in [VBinaryOp::Div, VBinaryOp::Mod] {
    let function = manual_function(
      vec![("x".to_owned(), VType::Int)],
      VType::Int,
      bin(op, var("x"), VExpr::IntLit(2)),
      Vec::new(),
      vec![clause(
        "ensures",
        bin(VBinaryOp::Ge, var("result"), VExpr::IntLit(0)),
      )],
    );
    let ensures = function.ensures[0].expr.clone().unwrap();
    assert!(
      emit_proof_obligation(&function, &ensures).is_none(),
      "{function:?}"
    );
    assert!(emit_obligations(&function).is_empty(), "{function:?}");
  }

  // Negative operands via source lowering agree.
  let source = "#[ensures(result >= 0)]\nfn half(x: Int) -> Int = x / 2\n";
  let function = lower(source, "half");
  assert!(emit_obligations(&function).is_empty(), "{function:?}");

  // A `requires` mentioning `%` yields no satisfiability script.
  let function = manual_function(
    vec![("x".to_owned(), VType::Int)],
    VType::Int,
    var("x"),
    vec![clause(
      "requires",
      bin(
        VBinaryOp::Eq,
        bin(VBinaryOp::Mod, var("x"), VExpr::IntLit(2)),
        VExpr::IntLit(0),
      ),
    )],
    Vec::new(),
  );
  assert!(emit_requires_satisfiability(&function).is_none());

  // The bare expression emitter models truncating semantics instead
  // of bare Euclidean div/mod with a signed divisor.
  let neg_mod = bin(VBinaryOp::Mod, VExpr::IntLit(-5), VExpr::IntLit(2));
  assert!(contains_div_or_mod(&neg_mod));
  let smt = emit_smt_expr(&neg_mod);
  assert!(smt.contains("(mod (- 5) (abs 2))"), "{smt}");
  assert!(!smt.starts_with("(mod (- 5) 2)"), "{smt}");
  let neg_div = bin(VBinaryOp::Div, VExpr::IntLit(-5), VExpr::IntLit(2));
  let smt = emit_smt_expr(&neg_div);
  assert!(smt.contains("(div (- 5) (abs 2))"), "{smt}");
}

#[test]
fn z3_timeout_arg_ceilings_and_floors() {
  assert_eq!(z3_timeout_arg(std::time::Duration::from_secs(5)), "-T:5");
  assert_eq!(
    z3_timeout_arg(std::time::Duration::from_millis(1500)),
    "-T:2"
  );
  assert_eq!(z3_timeout_arg(std::time::Duration::ZERO), "-T:1");
}

#[cfg(unix)]
fn fake_z3(script: &str, tag: &str) -> std::path::PathBuf {
  use std::os::unix::fs::PermissionsExt as _;
  let dir = std::env::temp_dir().join(format!("togi-verify-test-{}-{tag}", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let path = dir.join(format!("{tag}.sh"));
  std::fs::write(&path, script).unwrap();
  let mut permissions = std::fs::metadata(&path).unwrap().permissions();
  permissions.set_mode(0o755);
  std::fs::set_permissions(&path, permissions).unwrap();
  path
}

#[test]
#[cfg(unix)]
fn z3_captures_stderr_and_passes_timeout() {
  let dir = std::env::temp_dir().join(format!("togi-verify-test-{}-args", std::process::id()));
  std::fs::create_dir_all(&dir).unwrap();
  let args_file = dir.join("args.txt");
  let script = format!(
    "#!/bin/sh\ncat >/dev/null\nprintf '%s' \"$@\" > '{}'\n\
     echo 'fake z3 error: unknown sort' >&2\nexit 1\n",
    args_file.display()
  );
  let bin = fake_z3(&script, "stderr");
  let solver = Z3Solver {
    bin: Some(bin),
    timeout: std::time::Duration::from_millis(1500),
  };
  match solver.check("(check-sat)\n") {
    SolverResult::Unknown(message) => assert!(message.contains("fake z3 error"), "{message}"),
    other => panic!("expected Unknown with stderr, got {other:?}"),
  }
  let args = std::fs::read_to_string(&args_file).unwrap();
  assert!(args.contains("-smt2"), "{args}");
  assert!(args.contains("-T:2"), "{args}");
}

/// A solver that answers and exits without reading its input closes the
/// pipe the script is written to. Its answer still counts: only a
/// solver that cannot be started is `Unavailable`.
#[test]
#[cfg(unix)]
fn z3_that_exits_without_reading_stdin_keeps_its_answer() {
  // Larger than a pipe buffer, so the write is still in flight when the
  // solver exits and fails with a broken pipe every time.
  let script = "; padding\n".repeat(200_000);
  let fake = fake_z3(
    "#!/bin/sh\necho sat\necho '(model (define-fun x () Int 0))'\n",
    "no-stdin",
  );
  let solver = Z3Solver {
    bin: Some(fake),
    timeout: std::time::Duration::from_secs(5),
  };
  match solver.check(&script) {
    SolverResult::Sat(model) => assert!(model.contains("define-fun x"), "{model}"),
    other => panic!("expected Sat from a solver that ignores stdin, got {other:?}"),
  }
}

#[test]
fn real_z3_proves_inc_and_accepts_helper_requires() {
  let source = "#[requires(x > 0)]\n#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let function = lower(source, "inc");
  let obligations = emit_obligations(&function);
  assert_eq!(obligations.len(), 1, "{obligations:?}");
  let solver = Z3Solver::default();
  match solver.check(&obligations[0].content) {
    SolverResult::Unavailable(_) => return,
    SolverResult::Unsat => {},
    other => panic!("expected Unsat from real z3, got {other:?}"),
  }

  let function = manual_function(
    vec![("flag".to_owned(), VType::Bool)],
    VType::Bool,
    var("flag"),
    vec![clause("requires", call("ready", vec![var("flag")]))],
    vec![clause("ensures", var("result"))],
  );
  let script = emit_requires_satisfiability(&function).unwrap();
  match solver.check(&script) {
    SolverResult::Unavailable(_) => (),
    result => assert!(
      matches!(result, SolverResult::Sat(_)),
      "helper requires must be declared for real z3, got {result:?}:\n{script}"
    ),
  }
}

#[test]
fn requires_satisfiability_script_and_mock_verdicts() {
  let source = "#[requires(x > 0)]\n#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let function = lower(source, "inc");
  let script = emit_requires_satisfiability(&function).unwrap();
  assert!(script.contains("(assert (> x 0))"), "{script}");
  assert!(script.contains("(check-sat)"), "{script}");

  let unsat = FixedSolver(SolverResult::Unsat);
  assert_eq!(unsat.check(&script), SolverResult::Unsat);
  let sat = FixedSolver(SolverResult::Sat(
    "(model (define-fun x () Int 0))".to_owned(),
  ));
  assert!(matches!(sat.check(&script), SolverResult::Sat(_)));
  let unavailable = FixedSolver(SolverResult::Unavailable("no z3".to_owned()));
  assert!(matches!(
    unavailable.check(&script),
    SolverResult::Unavailable(_)
  ));
}
