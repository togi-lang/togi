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
use crate::ir::{VBinaryOp, VClause, VContract, VExpr, VFunction, VType, lower_function};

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
  // The negated goal is strengthened with the safe-integer range
  // conjuncts (S25): the clause must hold *and* every modelled
  // `Int` value must lie within `2^53 - 1`.
  assert!(
    content.contains("(assert (not (and (> result x)"),
    "{content}"
  );
  assert!(content.contains("9007199254740991"), "{content}");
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
    loop_invariants: Vec::new(),
    callee_contracts: Vec::new(),
    callee_imports: std::collections::BTreeMap::new(),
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

  // The bare expression emitter renders plain Euclidean div/mod;
  // obligation emission above still refuses to emit any script
  // containing them, so the rendering carries no verdict.
  let neg_mod = bin(VBinaryOp::Mod, VExpr::IntLit(-5), VExpr::IntLit(2));
  assert!(contains_div_or_mod(&neg_mod));
  assert_eq!(emit_smt_expr(&neg_mod), "(mod (- 5) 2)");
  let neg_div = bin(VBinaryOp::Div, VExpr::IntLit(-5), VExpr::IntLit(2));
  assert_eq!(emit_smt_expr(&neg_div), "(div (- 5) 2)");
}

/// A `String` (opaque) parameter is declared at its own
/// `TogiOpaque_String` sort — never collapsed to `Int` — declared
/// exactly once, before its first use, and real z3 proves the
/// identity obligation over that uninterpreted sort.
#[test]
fn string_param_declared_as_own_opaque_sort_and_proves() {
  let function = manual_function(
    vec![("s".to_owned(), VType::Opaque("String".to_owned()))],
    VType::Opaque("String".to_owned()),
    var("s"),
    Vec::new(),
    vec![clause(
      "ensures",
      bin(VBinaryOp::Eq, var("result"), var("s")),
    )],
  );
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert_eq!(
    script.matches("(declare-sort TogiOpaque_String 0)").count(),
    1,
    "{script}"
  );
  assert!(
    script.contains("(declare-const s TogiOpaque_String)"),
    "{script}"
  );
  assert!(
    script.contains("(declare-const result TogiOpaque_String)"),
    "{script}"
  );
  assert!(!script.contains("(declare-const s Int)"), "{script}");
  let sort_pos = script.find("(declare-sort TogiOpaque_String 0)").unwrap();
  let const_pos = script.find("(declare-const s TogiOpaque_String)").unwrap();
  assert!(sort_pos < const_pos, "{script}");
  let solver = Z3Solver::default();
  let result = solver.check(&script);
  eprintln!("opaque_string solver_status={}", result.status_word());
  match result {
    SolverResult::Unavailable(_) | SolverResult::Unsat => {},
    other => panic!("opaque identity must prove, got {other:?}:\n{script}"),
  }

  // A call over the same opaque type keeps the opaque sorts in its
  // `declare-fun`, and the shared sort is still declared only once
  // (a duplicate `declare-sort` is a z3 error).
  let function = manual_function(
    vec![("s".to_owned(), VType::Opaque("String".to_owned()))],
    VType::Opaque("String".to_owned()),
    call("id", vec![var("s")]),
    Vec::new(),
    vec![clause(
      "ensures",
      bin(VBinaryOp::Eq, var("result"), call("id", vec![var("s")])),
    )],
  );
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert_eq!(
    script.matches("(declare-sort TogiOpaque_String 0)").count(),
    1,
    "{script}"
  );
  assert!(
    script.contains("(declare-fun id (TogiOpaque_String) TogiOpaque_String)"),
    "{script}"
  );
  let result = solver.check(&script);
  eprintln!("opaque_call solver_status={}", result.status_word());
  match result {
    SolverResult::Unavailable(_) | SolverResult::Unsat => {},
    other => panic!("opaque call identity must prove, got {other:?}:\n{script}"),
  }
}

/// Two distinct opaque types get distinct sorts (the encoding is
/// injective over `::`, spaces, and punctuation, and cannot collide
/// with a literal name or with `Int`), and comparing values of
/// different opaque sorts is a sort error for real z3 — `Unknown`,
/// never a proof.
#[test]
fn distinct_opaque_sorts_are_not_interchangeable() {
  assert_eq!(
    VType::Opaque("String".to_owned()).smt_name(),
    "TogiOpaque_String"
  );
  assert_ne!(
    VType::Int.smt_name(),
    VType::Opaque("Int".to_owned()).smt_name()
  );
  for (left, right) in [
    ("a::b", "a_b"),
    ("a b", "a_b"),
    ("a.b", "a_b"),
    ("odd free text!", "odd_free_text_"),
    ("_x2e_", "."),
  ] {
    assert_ne!(
      VType::Opaque(left.to_owned()).smt_name(),
      VType::Opaque(right.to_owned()).smt_name(),
      "{left:?} vs {right:?}"
    );
  }

  let function = manual_function(
    vec![
      ("a".to_owned(), VType::Opaque("Foo".to_owned())),
      ("b".to_owned(), VType::Opaque("Bar".to_owned())),
    ],
    VType::Bool,
    bin(VBinaryOp::Eq, var("a"), var("b")),
    Vec::new(),
    vec![clause("ensures", var("result"))],
  );
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert!(
    script.contains("(declare-sort TogiOpaque_Foo 0)"),
    "{script}"
  );
  assert!(
    script.contains("(declare-sort TogiOpaque_Bar 0)"),
    "{script}"
  );
  assert!(
    script.contains("(declare-const a TogiOpaque_Foo)"),
    "{script}"
  );
  assert!(
    script.contains("(declare-const b TogiOpaque_Bar)"),
    "{script}"
  );
  assert!(script.contains("(= a b)"), "{script}");
  let solver = Z3Solver::default();
  let result = solver.check(&script);
  eprintln!("distinct_opaques solver_status={}", result.status_word());
  match result {
    SolverResult::Unavailable(_) | SolverResult::Unknown(_) => {},
    other => panic!("cross-sort equality must not prove, got {other:?}:\n{script}"),
  }
}

/// `<` over an opaque sort has no meaning in SMT-LIB: real z3
/// rejects it (sort mismatch), so the verdict is `Unknown`
/// (runtime-guarded downstream) rather than the wrong `Int` proof
/// the old opaque→`Int` collapse produced. Fail-closed is intended.
#[test]
fn opaque_ordering_comparison_is_unknown_not_an_int_proof() {
  let function = manual_function(
    vec![
      ("s".to_owned(), VType::Opaque("String".to_owned())),
      ("t".to_owned(), VType::Opaque("String".to_owned())),
    ],
    VType::Bool,
    bin(VBinaryOp::Lt, var("s"), var("t")),
    Vec::new(),
    vec![clause("ensures", var("result"))],
  );
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert_eq!(
    script.matches("(declare-sort TogiOpaque_String 0)").count(),
    1,
    "{script}"
  );
  assert!(
    script.contains("(declare-const s TogiOpaque_String)"),
    "{script}"
  );
  assert!(script.contains("(< s t)"), "{script}");
  assert!(!script.contains("(declare-const s Int)"), "{script}");
  let solver = Z3Solver::default();
  let result = solver.check(&script);
  eprintln!("opaque_lt solver_status={}", result.status_word());
  match result {
    SolverResult::Unavailable(_) | SolverResult::Unknown(_) => {},
    other => panic!("opaque `<` must be Unknown, got {other:?}:\n{script}"),
  }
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
  // Write+sync to a sibling, then rename into place: executing a
  // just-written script can otherwise race the writer's close
  // (`Text file busy` on spawn) under parallel test load.
  {
    use std::io::Write as _;
    let tmp = dir.join(format!("{tag}.sh.tmp"));
    let mut file = std::fs::File::create(&tmp).unwrap();
    file.write_all(script.as_bytes()).unwrap();
    file.sync_all().unwrap();
    drop(file);
    std::fs::rename(&tmp, &path).unwrap();
  }
  // Some filesystems delay write-close visibility to execve
  // (`Text file busy` on spawn); give just-written scripts a
  // moment to settle before the solver spawns them.
  std::thread::sleep(std::time::Duration::from_millis(250));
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

/// SV5: the receipt identity names the resolved binary and the
/// first `--version` line, so a stub solver's verdicts are at
/// least attributable to the stub that produced them.
#[test]
#[cfg(unix)]
fn z3_identity_records_path_and_version_first_line() {
  let fake = fake_z3(
    "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'Z3 version fake-9.9 (stub solver)'; \
     echo 'second line ignored'; exit 0; fi\ncat >/dev/null; echo unsat\n",
    "identity-ok",
  );
  let solver = Z3Solver {
    bin: Some(fake),
    timeout: std::time::Duration::from_secs(5),
  };
  let identity = solver.identity().expect("z3 solver names itself");
  assert!(
    identity.binary.ends_with("identity-ok.sh"),
    "binary path recorded: {}",
    identity.binary
  );
  assert_eq!(
    identity.version.as_deref(),
    Some("Z3 version fake-9.9 (stub solver)"),
    "{identity:?}"
  );
}

/// SV5: a failed `--version` probe (non-zero exit, or the binary
/// cannot be started at all) records the path with no version —
/// honestly unknown, never a guessed version.
#[test]
#[cfg(unix)]
fn z3_identity_probe_failure_records_path_without_version() {
  let fake = fake_z3(
    "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then exit 1; fi\ncat >/dev/null; echo unsat\n",
    "identity-probe-fails",
  );
  let solver = Z3Solver {
    bin: Some(fake),
    timeout: std::time::Duration::from_secs(5),
  };
  let identity = solver.identity().expect("z3 solver names itself");
  assert!(
    identity.binary.ends_with("identity-probe-fails.sh"),
    "{identity:?}"
  );
  assert_eq!(identity.version, None, "{identity:?}");

  let missing = Z3Solver {
    bin: Some(std::path::PathBuf::from("/nonexistent-sv5/z3")),
    timeout: std::time::Duration::from_secs(5),
  };
  let identity = missing.identity().expect("z3 solver names itself");
  assert_eq!(identity.binary, "/nonexistent-sv5/z3", "{identity:?}");
  assert_eq!(identity.version, None, "{identity:?}");
}

#[test]
fn mock_solvers_have_no_identity() {
  assert_eq!(FixedSolver(SolverResult::Unsat).identity(), None);
}

#[test]
fn real_z3_proves_inc_and_accepts_helper_requires() {
  // Bounded into the safe-integer range, so the strengthened
  // obligation (S25) is exact in doubles and z3 refutes it.
  let source = "#[requires(x > 0 && x <= 9007199254740990)]\n\
                #[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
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

fn contract(name: &str, requires: Vec<VExpr>, ensures: Vec<VExpr>) -> VContract {
  contract_in("main.tg", name, requires, ensures)
}

fn contract_in(file: &str, name: &str, requires: Vec<VExpr>, ensures: Vec<VExpr>) -> VContract {
  VContract {
    names: vec![name.to_owned()],
    file: file.to_owned(),
    function: name.to_owned(),
    imports: std::collections::BTreeMap::new(),
    params: vec![("x".to_owned(), VType::Int)],
    requires,
    ensures,
    calls: std::collections::BTreeSet::new(),
  }
}

#[test]
fn modular_instantiation_asserts_ensures_under_requires() {
  // G4: a callee contract in the registry is instantiated at the
  // call site, gated on the callee's requires (caller obligation).
  let mut function = manual_function(
    vec![("x".to_owned(), VType::Int)],
    VType::Int,
    call("pos", vec![var("x")]),
    Vec::new(),
    vec![clause(
      "ensures",
      bin(VBinaryOp::Gt, var("result"), VExpr::IntLit(0)),
    )],
  );
  function.callee_contracts = vec![contract(
    "pos",
    vec![bin(VBinaryOp::Gt, var("x"), VExpr::IntLit(0))],
    vec![bin(VBinaryOp::Gt, var("result"), VExpr::IntLit(0))],
  )];
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert!(
    script.contains("(assert (=> (> x 0) (> (pos x) 0)))"),
    "{script}"
  );
  // Without requires the ensures is asserted unconditionally.
  function.callee_contracts = vec![contract("pos", Vec::new(), vec![bin(
    VBinaryOp::Ge,
    var("result"),
    VExpr::IntLit(0),
  )])];
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert!(script.contains("(assert (>= (pos x) 0))"), "{script}");
}

#[test]
fn modular_self_and_recursive_contracts_do_not_unfold() {
  // The caller's own contract is never instantiated at its own
  // call sites (no circular self-assumption, no unfolding).
  let mut function = manual_function(
    vec![("x".to_owned(), VType::Int)],
    VType::Int,
    call("spin", vec![var("x")]),
    Vec::new(),
    vec![clause(
      "ensures",
      bin(VBinaryOp::Ge, var("result"), VExpr::IntLit(0)),
    )],
  );
  function.function = "spin".to_owned();
  function.callee_contracts = vec![contract("spin", Vec::new(), vec![bin(
    VBinaryOp::Ge,
    var("result"),
    VExpr::IntLit(0),
  )])];
  let ensures = function.ensures[0].expr.clone().unwrap();
  let script = emit_proof_obligation(&function, &ensures).unwrap();
  assert!(script.contains("(declare-fun spin (Int) Int)"), "{script}");
  assert!(
    !script.contains("(assert (>= (spin x)"),
    "self-call must stay uninterpreted:\n{script}"
  );
}

/// S25 (audit #63-C3): an unbounded `Int` obligation must not
/// prove. SMT `Int` is exact mathematics, but the emitted
/// JavaScript `x + 1` rounds at `2^53`, so `result > x` is false
/// at runtime for `x = 9007199254740992` while unbounded SMT
/// arithmetic proves it for every `x`. The strengthened goal
/// (clause *and* safe-range conjuncts) is satisfiable there.
#[test]
fn unbounded_int_inc_is_not_proven_by_real_z3() {
  let source = "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let function = lower(source, "inc");
  let obligations = emit_obligations(&function);
  assert_eq!(obligations.len(), 1, "{obligations:?}");
  let solver = Z3Solver::default();
  match solver.check(&obligations[0].content) {
    SolverResult::Unavailable(_) => {},
    SolverResult::Sat(model) => {
      assert!(
        model.contains("9007199254740992"),
        "counterexample model must witness the 2^53 boundary:\n{model}\n{}",
        obligations[0].content
      );
    },
    other => panic!(
      "unbounded inc must not be unsat (proven), got {other:?}:\n{}",
      obligations[0].content
    ),
  }
}

/// S25: the same contract with the parameter bounded inside the
/// safe range (a runtime-enforced `requires`) still proves.
#[test]
fn bounded_int_inc_is_proven_by_real_z3() {
  let source = "#[requires(x > 0 && x <= 9007199254740990)]\n\
                #[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let function = lower(source, "inc");
  let obligations = emit_obligations(&function);
  assert_eq!(obligations.len(), 1, "{obligations:?}");
  let solver = Z3Solver::default();
  match solver.check(&obligations[0].content) {
    SolverResult::Unavailable(_) | SolverResult::Unsat => {},
    other => panic!(
      "bounded inc must prove, got {other:?}:\n{}",
      obligations[0].content
    ),
  }
}

/// S25: multiplication overflow is modelled too, not just `+ 1`:
/// `x * x` overflows the safe range for large `x` even though the
/// parameter is only lower-bounded, while a small bound proves.
#[test]
fn int_mul_overflow_is_not_proven_but_bounded_product_proves() {
  let solver = Z3Solver::default();
  let unbounded = "#[requires(x >= 0)]\n#[ensures(result >= 0)]\n\
                   fn sq(x: Int) -> Int = x * x\n";
  let function = lower(unbounded, "sq");
  let obligations = emit_obligations(&function);
  assert_eq!(obligations.len(), 1, "{obligations:?}");
  match solver.check(&obligations[0].content) {
    SolverResult::Unavailable(_) => return,
    SolverResult::Sat(_) => {},
    other => panic!(
      "unbounded square must not prove, got {other:?}:\n{}",
      obligations[0].content
    ),
  }

  let bounded = "#[requires(x >= 0 && x <= 10)]\n#[ensures(result == x * x)]\n\
                 fn sq(x: Int) -> Int = x * x\n";
  let function = lower(bounded, "sq");
  let obligations = emit_obligations(&function);
  assert_eq!(obligations.len(), 1, "{obligations:?}");
  match solver.check(&obligations[0].content) {
    SolverResult::Unavailable(_) | SolverResult::Unsat => {},
    other => panic!(
      "bounded square must prove, got {other:?}:\n{}",
      obligations[0].content
    ),
  }
}

/// S25/S25b script shape: the arithmetic operand `x` and the
/// arithmetic node `x + 1` each carry the `2^53 - 1` range
/// condition; `result` carries none (it is tied to the body,
/// whose node condition covers the computed value). A
/// branch-only arithmetic node is conditioned on its branch.
#[test]
fn int_range_conditions_scope_to_arithmetic_operands_and_branches() {
  let source = "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n";
  let function = lower(source, "inc");
  let script = emit_proof_obligation(&function, &function.ensures[0].expr.clone().unwrap())
    .expect("obligation emits");
  for needle in [
    "(and (>= x (- 9007199254740991)) (<= x 9007199254740991))",
    "(<= (+ x 1) 9007199254740991)",
  ] {
    assert!(script.contains(needle), "missing {needle}:\n{script}");
  }
  assert!(
    !script.contains("(>= result (- 9007199254740991))"),
    "result itself is not blanket-bounded:\n{script}"
  );

  // `x - 1` executes only on the else branch, so its range
  // condition is implied by the negated branch condition.
  let source = "#[requires(x >= -9007199254740991 && x <= 9007199254740991)]\n\
                #[ensures(result >= 0)]\n\
                fn dec(x: Int) -> Int = if x <= 0 { 0 } else { x - 1 }\n";
  let function = lower(source, "dec");
  let script = emit_proof_obligation(&function, &function.ensures[0].expr.clone().unwrap())
    .expect("obligation emits");
  assert!(
    script.contains("(=> (not (<= x 0)) (and (>= (- x 1)"),
    "branch-conditioned range for x - 1:\n{script}"
  );
  let solver = Z3Solver::default();
  match solver.check(&script) {
    SolverResult::Unavailable(_) | SolverResult::Unsat => {},
    other => panic!("bounded dec must prove, got {other:?}:\n{script}"),
  }
}

/// S25b: a variable used only in comparisons carries no
/// safe-range condition and its (JS-exact) contract still
/// proves unbounded — double comparison never rounds, unlike
/// `x + 1`. This is the class the original blanket bounds
/// refuted spuriously (e.g. loop initiation `0 <= n` at
/// `n = 2^53`, ACS14).
#[test]
fn comparison_only_int_var_is_not_bounded_and_proves() {
  let source = "#[requires(x > 0)]\n#[ensures(result > 0)]\nfn id(x: Int) -> Int = x\n";
  let function = lower(source, "id");
  let script = emit_proof_obligation(&function, &function.ensures[0].expr.clone().unwrap())
    .expect("obligation emits");
  assert!(
    !script.contains("9007199254740991"),
    "comparison-only obligation must carry no range conjunct:\n{script}"
  );
  let solver = Z3Solver::default();
  match solver.check(&script) {
    SolverResult::Unavailable(_) | SolverResult::Unsat => {},
    other => panic!("identity must prove, got {other:?}:\n{script}"),
  }
}

/// #10: an `Int` parameter that feeds arithmetic (`-x` on the
/// `x < 0` branch) is assumed in the safe range as a hypothesis,
/// so Z3 cannot refute `abs_val` with `x = -2^53`; only the
/// computed result `-x` carries a negated-goal bound.
#[test]
fn abs_val_param_range_is_a_hypothesis_and_proves() {
  let source = "#[ensures(result >= 0)]\n\
                fn abs_val(x: Int) -> Int = if x < 0 { -x } else { x }\n";
  let function = lower(source, "abs_val");
  let script = emit_proof_obligation(&function, &function.ensures[0].expr.clone().unwrap())
    .expect("obligation emits");
  assert!(
    script
      .contains("(assert (=> (< x 0) (and (>= x (- 9007199254740991)) (<= x 9007199254740991))))"),
    "param safe-range hypothesis:\n{script}"
  );
  assert!(
    script.contains("(=> (< x 0) (and (>= (- x) (- 9007199254740991))"),
    "computed -x bound stays in the negated goal:\n{script}"
  );
  let solver = Z3Solver::default();
  match solver.check(&script) {
    SolverResult::Unavailable(_) | SolverResult::Unsat => {},
    other => panic!("abs_val must prove, got {other:?}:\n{script}"),
  }
}

/// #9: `let y = abs_val(x); y + 1` — the overflow guard for
/// `y + 1` must sit inside the `let`, not reference the
/// let-bound `y` free at the top level of the negated goal.
#[test]
fn let_bound_overflow_guard_stays_inside_let_scope() {
  let function = manual_function(
    vec![("x".to_owned(), VType::Int)],
    VType::Int,
    VExpr::Let {
      name: "y".to_owned(),
      value: Box::new(call("abs_val", vec![var("x")])),
      body: Box::new(bin(VBinaryOp::Add, var("y"), VExpr::IntLit(1))),
    },
    Vec::new(),
    vec![clause(
      "ensures",
      bin(VBinaryOp::Gt, var("result"), var("x")),
    )],
  );
  let script = emit_proof_obligation(&function, &function.ensures[0].expr.clone().unwrap())
    .expect("obligation emits");
  let negated_goal = script
    .lines()
    .find(|line| line.starts_with("(assert (not"))
    .expect("negated goal line");
  assert!(
    negated_goal.contains(
      "(let ((y (abs_val x))) (and (>= (+ y 1) (- 9007199254740991)) (<= (+ y 1) 9007199254740991)))"
    ),
    "overflow guard inside the let scope:\n{script}"
  );
}

/// Item 3: a `let` shadowing an `Int` parameter must not turn the
/// let's (computed, out-of-range) value into a safe-range
/// *hypothesis* — that asserted the shadowed value in range and
/// proved even `#[ensures(false)]` vacuously. The shadowed operand
/// contributes only scoped goal conditions; the script is sat, not
/// unsat, so the false ensures must not prove.
#[test]
fn shadowed_int_param_is_not_a_safe_range_hypothesis() {
  let source = "#[ensures(false)]\n\
                fn unsound(x: Int) -> Int {\n\
                  let x = 9007199254740991 + 1\n\
                  x + 0\n\
                }\n";
  let function = lower(source, "unsound");
  let script = emit_proof_obligation(&function, &function.ensures[0].expr.clone().unwrap())
    .expect("obligation emits");
  assert!(
    !script.contains("(assert (let ((x (+ 9007199254740991 1)))"),
    "shadowed x range must not be asserted as a hypothesis:\n{script}"
  );
  let solver = Z3Solver::default();
  match solver.check(&script) {
    SolverResult::Unavailable(_) | SolverResult::Sat(_) => {},
    other => panic!("false ensures over shadowed x must not prove, got {other:?}:\n{script}"),
  }
}

/// Item 3 (context capture): a branch condition reading the outer
/// parameter `x` must stay outside an inner `let x` binder in the
/// scoped range conditions, or the binder captures it.
#[test]
fn branch_context_stays_outside_shadowing_let_binder() {
  let source = "#[ensures(result >= 0)]\n\
                fn f(x: Int) -> Int = if x > 0 {\n\
                  let x = 9007199254740991 + 1\n\
                  x + 0\n\
                } else { 0 }\n";
  let function = lower(source, "f");
  let script = emit_proof_obligation(&function, &function.ensures[0].expr.clone().unwrap())
    .expect("obligation emits");
  assert!(
    script.contains("(=> (> x 0) (let ((x (+ 9007199254740991 1)))"),
    "context outside the shadowing binder:\n{script}"
  );
  assert!(
    !script.contains("(let ((x (+ 9007199254740991 1))) (=> (> x 0)"),
    "context must not be captured by the shadowing binder:\n{script}"
  );
}

/// Item 4: arithmetic containing a call still owes its safe-range
/// goal — skipping call-containing nodes let `big(x) + 1` overflow
/// at `2^53` unproved. The call is declared (existing
/// `declare_calls` support) and the range conjunct names its term.
#[test]
fn arithmetic_containing_call_owes_safe_range_goal() {
  let function = manual_function(
    vec![("x".to_owned(), VType::Int)],
    VType::Int,
    bin(
      VBinaryOp::Add,
      call("big", vec![var("x")]),
      VExpr::IntLit(1),
    ),
    Vec::new(),
    vec![clause(
      "ensures",
      bin(VBinaryOp::Gt, var("result"), var("x")),
    )],
  );
  let script = emit_proof_obligation(&function, &function.ensures[0].expr.clone().unwrap())
    .expect("obligation emits");
  assert!(script.contains("(declare-fun big"), "{script}");
  assert!(
    script.contains("(<= (+ (big x) 1) 9007199254740991)"),
    "call arithmetic range goal:\n{script}"
  );
  let solver = Z3Solver::default();
  match solver.check(&script) {
    SolverResult::Unavailable(_) | SolverResult::Sat(_) => {},
    other => panic!("unconstrained call result must not prove, got {other:?}:\n{script}"),
  }
}

/// Item 5 (contract registry): two files declaring a same-named
/// callee keep separate contracts; a call site resolves by
/// `(file, name)` identity, never the first bare-name match.
#[test]
fn same_named_contracts_resolve_by_file_identity() {
  let mut function = manual_function(
    vec![("x".to_owned(), VType::Int)],
    VType::Int,
    call("tick", vec![var("x")]),
    Vec::new(),
    vec![clause(
      "ensures",
      bin(VBinaryOp::Gt, var("result"), var("x")),
    )],
  );
  function.file = "b.tg".to_owned();
  function.callee_contracts = vec![
    contract_in("a.tg", "tick", Vec::new(), vec![bin(
      VBinaryOp::Ge,
      var("result"),
      VExpr::IntLit(0),
    )]),
    contract_in("b.tg", "tick", Vec::new(), vec![bin(
      VBinaryOp::Gt,
      var("result"),
      VExpr::IntLit(100),
    )]),
  ];
  let script = emit_proof_obligation(&function, &function.ensures[0].expr.clone().unwrap())
    .expect("obligation emits");
  assert!(
    script.contains("(> (tick x) 100)"),
    "same-file contract must win:\n{script}"
  );
  assert!(
    !script.contains("(>= (tick x) 0)"),
    "other-file same-named contract must not be assumed:\n{script}"
  );
}
