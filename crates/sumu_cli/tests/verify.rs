//! `sumu verify <path> [--only <prefix>] [--json]` (ADR-0029):
//! prints a verification receipt for `#[requires]`/`#[ensures]`
//! contracts, exits 0 when clean, 1 on diagnostics, 2 on usage/IO
//! errors.

use std::{
  env,
  fs,
  path::{Path, PathBuf},
  process::Command,
};

fn bin() -> PathBuf {
  PathBuf::from(env!("CARGO_BIN_EXE_sumu"))
}

fn root(name: &str) -> PathBuf {
  let dir = env::temp_dir().join(format!("sumu-cli-verify-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  dir
}

fn write(root: &Path, rel: &str, text: &str) {
  let path = root.join(rel);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

fn run(dir: &Path, args: &[&str]) -> (i32, String, String) {
  run_with_env(dir, args, &[
    ("TOGI_Z3_BIN", "/nonexistent-togi-z3-for-tests"),
    ("TOGI_LEAN_BIN", "/nonexistent-togi-lean-for-tests"),
  ])
}

fn lean_available() -> bool {
  Command::new("lean")
    .arg("--version")
    .output()
    .is_ok_and(|output| output.status.success())
}

fn run_with_env(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
  let mut command = Command::new(bin());
  command.current_dir(dir).arg("verify").args(args);
  for (key, value) in envs {
    command.env(key, value);
  }
  let output = command.output().unwrap();
  (
    output.status.code().unwrap_or(-1),
    String::from_utf8_lossy(&output.stdout).into_owned(),
    String::from_utf8_lossy(&output.stderr).into_owned(),
  )
}

/// A mock `z3`: `sat` for the requires-satisfiability check, `unsat`
/// for the negated-ensures proof obligation (smart) — or `unsat` for
/// everything when `mode` is `"unsat"`, `sat` + model when `"sat"`.
#[cfg(unix)]
fn mock_z3(dir: &Path, mode: &str) -> PathBuf {
  use std::os::unix::fs::PermissionsExt;

  let path = dir.join(format!("mock-z3-{mode}.sh"));
  let verdict = match mode {
    "sat" => "echo sat; echo '(model (define-fun x () Int 0))'",
    "unsat" => "echo unsat",
    _ =>
      "input=$(cat); case \"$input\" in *\"(not \"*) echo unsat;; *) echo sat; echo '(model)';; esac",
  };
  let script = format!(
    "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'Z3 version mock (test)'; exit 0; fi\n{verdict}\n"
  );
  fs::write(&path, script).unwrap();
  fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
  settle_script();
  path
}

/// A stub `z3` named `z3` in `dir/fakebin`: prints a fake
/// `--version` line and `unsat` for every script (SV5 repro).
#[cfg(unix)]
fn settle_script() {
  // Let a just-written script settle before exec (some
  // filesystems delay write-close visibility: `Text file busy`).
  std::thread::sleep(std::time::Duration::from_millis(250));
}

#[cfg(unix)]
fn fake_z3_unsat(dir: &Path, version_exit: i32) -> PathBuf {
  use std::os::unix::fs::PermissionsExt;

  let fakebin = dir.join("fakebin");
  fs::create_dir_all(&fakebin).unwrap();
  let path = fakebin.join("z3");
  let script = format!(
    "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'Z3 version fake-9.9 (stub solver)'; exit {version_exit}; fi\ncat >/dev/null; echo unsat\n"
  );
  fs::write(&path, script).unwrap();
  fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
  settle_script();
  path
}

const CONTRACTED: &str = "#[requires(valid: x > 0)]\n\
                          #[ensures(hit: result > x)]\n\
                          fn bump(x: Int) -> Int = x + 1\n\
                          #[requires(x > 0)]\n\
                          fn drop(x: Int) -> Int = x\n";

#[test]
fn verify_clean_contracts_print_receipt_and_exit_0() {
  let dir = root("clean");
  write(&dir, "main.tg", CONTRACTED);

  let (status, stdout, stderr) = run(&dir, &[dir.join("main.tg").to_str().unwrap()]);
  assert_eq!(status, 0, "clean contracts must verify: {stdout}\n{stderr}");
  assert!(stdout.contains("receipt"), "receipt heading: {stdout}");
  assert!(
    stdout.contains("verified") && stdout.contains("runtime-guarded"),
    "receipt must report verified/runtime-guarded counts: {stdout}"
  );
  assert!(
    stdout.contains("(3 runtime-guarded"),
    "receipt must count 3 obligations: {stdout}"
  );
  assert!(
    stdout.contains("bump") && stdout.contains("requires"),
    "{stdout}"
  );
}

#[test]
fn verify_receipt_lists_total_obligation() {
  // S26 (m4 receipt half): a legit `#[total]` function with no
  // contract clauses must not receipt as zero obligations.
  let dir = root("total-listed");
  write(
    &dir,
    "main.tg",
    "#[total]\n#[decreases(n)]\n\
     fn fact(n: Int) -> Int = if n <= 0 { 1 } else { n * fact(n - 1) }\n",
  );

  let (status, stdout, _) = run(&dir, &[dir.join("main.tg").to_str().unwrap()]);
  assert_eq!(status, 0, "total-only file must verify: {stdout}");
  assert!(
    stdout.contains("contract obligations: 1 (0 runtime-guarded, 1 proven"),
    "summary must count the total obligation: {stdout}"
  );
  assert!(
    stdout.contains("fact total (n) [proven]"),
    "text receipt must list the total obligation: {stdout}"
  );

  let (status, stdout, _) = run(&dir, &["--json", dir.join("main.tg").to_str().unwrap()]);
  assert_eq!(status, 0, "{stdout}");
  assert!(
    stdout.contains("\"kind\":\"total\"") && stdout.contains("\"name\":\"n\""),
    "JSON receipt must carry the total obligation: {stdout}"
  );
  assert!(
    stdout.contains("\"summary\":{\"obligations\":1,\"proven\":1"),
    "JSON summary must agree with the text receipt: {stdout}"
  );
}

#[test]
fn verify_receipt_lists_param_refinement() {
  // S26 (m4 receipt half): a `Pos`-refined parameter must appear
  // as a runtime-guarded refinement obligation, not only as a
  // hypothesis inside open goals.
  let dir = root("refinement-listed");
  write(
    &dir,
    "main.tg",
    "type Pos = Int where self > 0\n\
     #[ensures(result == x + 1)]\n\
     fn inc(x: Pos) -> Int = x + 1\n",
  );

  let (status, stdout, _) = run(&dir, &[dir.join("main.tg").to_str().unwrap()]);
  assert_eq!(status, 0, "{stdout}");
  assert!(
    stdout.contains("inc refinement (x) [runtime-guarded]"),
    "text receipt must list the refinement obligation: {stdout}"
  );
  assert!(
    stdout.contains("contract obligations: 2 (2 runtime-guarded"),
    "summary must count refinement + ensures: {stdout}"
  );

  let (status, stdout, _) = run(&dir, &["--json", dir.join("main.tg").to_str().unwrap()]);
  assert_eq!(status, 0, "{stdout}");
  assert!(
    stdout.contains("\"kind\":\"refinement\"") && stdout.contains("\"name\":\"x\""),
    "JSON receipt must carry the refinement obligation: {stdout}"
  );
  assert!(
    stdout.contains("\"summary\":{\"obligations\":2"),
    "JSON summary must agree with the text receipt: {stdout}"
  );
}

#[test]
fn verify_text_receipt_warns_when_solver_unavailable() {
  // `run` points `TOGI_Z3_BIN` at a nonexistent binary, so every
  // obligation is solver-unavailable: the text receipt must say so
  // while the non-strict exit code stays 0.
  let dir = root("solver-unavailable-text");
  write(&dir, "main.tg", CONTRACTED);

  let (status, stdout, stderr) = run(&dir, &[dir.join("main.tg").to_str().unwrap()]);
  assert_eq!(status, 0, "non-strict must stay 0: {stdout}\n{stderr}");
  assert!(
    stdout.contains("warning: solver unavailable for 1 obligation(s)"),
    "text receipt must warn: {stdout}"
  );
  assert!(
    stdout.contains("(solver unavailable)"),
    "obligation lines must name the unavailable solver: {stdout}"
  );
}

#[cfg(unix)]
#[test]
fn verify_text_receipt_no_warning_when_solver_available() {
  let dir = root("solver-available-text");
  write(
    &dir,
    "main.tg",
    "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n",
  );
  let z3 = mock_z3(&dir, "unsat");

  let (status, stdout, stderr) = run_with_env(&dir, &[dir.join("main.tg").to_str().unwrap()], &[(
    "TOGI_Z3_BIN",
    z3.to_str().unwrap(),
  )]);
  assert_eq!(status, 0, "{stdout}\n{stderr}");
  assert!(
    !stdout.contains("solver unavailable"),
    "available solver must not warn: {stdout}"
  );
  assert!(stdout.contains("[proven]"), "{stdout}");
}

#[test]
fn verify_json_prints_structured_receipt() {
  let dir = root("json");
  write(&dir, "main.tg", CONTRACTED);

  let (status, stdout, stderr) = run(&dir, &[dir.join("main.tg").to_str().unwrap(), "--json"]);
  assert_eq!(status, 0, "clean contracts must verify: {stdout}\n{stderr}");
  for needle in [
    "\"obligations\"",
    "\"kind\":\"requires\"",
    "\"kind\":\"ensures\"",
    "\"function\":\"bump\"",
    "\"name\":\"valid\"",
    "\"status\":\"runtime-guarded\"",
    "\"runtime_guarded\":3",
    "\"errors\":0",
    "\"diagnostics\":0",
  ] {
    assert!(stdout.contains(needle), "missing {needle} in: {stdout}");
  }
}

#[test]
fn verify_only_filters_obligations() {
  let dir = root("only");
  write(&dir, "main.tg", CONTRACTED);

  let (status, stdout, stderr) = run(&dir, &[
    dir.join("main.tg").to_str().unwrap(),
    "--only",
    "bum",
    "--json",
  ]);
  assert_eq!(status, 0, "filtered verify must pass: {stdout}\n{stderr}");
  assert!(
    stdout.contains("\"function\":\"bump\"") && !stdout.contains("\"function\":\"drop\""),
    "only bump obligations may be listed: {stdout}"
  );
  assert!(stdout.contains("\"runtime_guarded\":2"), "{stdout}");
}

#[test]
fn verify_broken_contract_exits_1() {
  let dir = root("broken");
  write(&dir, "main.tg", "#[requires(x)]\nfn f(x: Int) -> Int = x\n");

  let (status, stdout, stderr) = run(&dir, &[dir.join("main.tg").to_str().unwrap()]);
  assert_eq!(
    status, 1,
    "a broken contract must exit 1: {stdout}\n{stderr}"
  );
  assert!(stdout.contains("receipt"), "{stdout}");
  assert!(
    stdout.contains("\"error\"") || stdout.contains("[error]"),
    "{stdout}"
  );
}

#[test]
fn verify_missing_file_exits_2() {
  let dir = root("missing");
  let (status, _stdout, stderr) = run(&dir, &[dir.join("nope.tg").to_str().unwrap()]);
  assert_eq!(status, 2, "a missing file is a usage/IO error: {stderr}");
}

#[test]
fn verify_json_includes_proven_axioms_open_goals_and_spec_slop() {
  let dir = root("json2");
  write(&dir, "main.tg", CONTRACTED);

  let (status, stdout, stderr) = run(&dir, &[dir.join("main.tg").to_str().unwrap(), "--json"]);
  assert_eq!(status, 0, "clean contracts must verify: {stdout}\n{stderr}");
  for needle in [
    "\"proven\":0",
    "\"counterexamples\":0",
    "\"runtime_guarded\":3",
    "\"errors\":0",
    "\"axioms\":[",
    "\"open_goals\":[",
    "\"spec_slop\":[",
    "\"goal_name\":\"bump_hit\"",
    "\"solver_status\":\"unavailable\"",
  ] {
    assert!(stdout.contains(needle), "missing {needle} in: {stdout}");
  }
}

#[test]
fn verify_emit_smt_and_lean_writes_files() {
  let dir = root("emit");
  write(&dir, "main.tg", CONTRACTED);
  let smt_dir = dir.join("smt");
  let lean_dir = dir.join("lean");

  let (status, stdout, stderr) = run(&dir, &[
    dir.join("main.tg").to_str().unwrap(),
    "--emit-smt",
    smt_dir.to_str().unwrap(),
    "--emit-lean",
    lean_dir.to_str().unwrap(),
    "--json",
  ]);
  assert_eq!(status, 0, "emit verify must pass: {stdout}\n{stderr}");

  let mut smt_names: Vec<String> = fs::read_dir(&smt_dir)
    .unwrap()
    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
    .collect();
  smt_names.sort();
  assert!(
    smt_names.iter().any(|name| {
      name.contains("bump")
        && Path::new(name)
          .extension()
          .is_some_and(|ext| ext.eq_ignore_ascii_case("smt2"))
    }),
    "smt files: {smt_names:?}"
  );
  let smt_content =
    fs::read_to_string(smt_dir.join(smt_names.iter().find(|n| n.contains("bump")).unwrap()))
      .unwrap();
  assert!(smt_content.contains("(set-logic ALL)"), "{smt_content}");
  assert!(smt_content.contains("(check-sat)"), "{smt_content}");

  let lean = fs::read_to_string(lean_dir.join("main.lean")).unwrap();
  assert!(lean.contains("def bump"), "{lean}");
  assert!(lean.contains("theorem bump_hit"), "{lean}");
  assert!(lean.contains("by sorry"), "{lean}");
  let axioms = fs::read_to_string(lean_dir.join("axioms.json")).unwrap();
  assert!(axioms.starts_with('['), "{axioms}");
}

#[test]
fn verify_strict_fails_on_runtime_guarded() {
  let dir = root("strict-fail");
  write(&dir, "main.tg", CONTRACTED);

  let (status, stdout, stderr) = run(&dir, &[dir.join("main.tg").to_str().unwrap(), "--strict"]);
  assert_eq!(status, 1, "--strict must fail unproven: {stdout}\n{stderr}");
}

#[cfg(unix)]
#[test]
fn verify_strict_passes_when_solver_proves() {
  let dir = root("strict-pass");
  write(
    &dir,
    "main.tg",
    "#[requires(x > 0)]\n#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n",
  );
  let z3 = mock_z3(&dir, "smart");

  let (status, stdout, stderr) = run_with_env(
    &dir,
    &[dir.join("main.tg").to_str().unwrap(), "--strict", "--json"],
    &[("TOGI_Z3_BIN", z3.to_str().unwrap())],
  );
  assert_eq!(
    status, 0,
    "--strict must pass when proven: {stdout}\n{stderr}"
  );
  assert!(stdout.contains("\"proven\":1"), "{stdout}");
  assert!(stdout.contains("\"status\":\"satisfiable\""), "{stdout}");
}

#[cfg(unix)]
#[test]
fn verify_counterexample_fails_strict() {
  let dir = root("strict-sat");
  write(
    &dir,
    "main.tg",
    "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n",
  );
  let z3 = mock_z3(&dir, "sat");

  let (status, stdout, stderr) = run_with_env(
    &dir,
    &[dir.join("main.tg").to_str().unwrap(), "--strict", "--json"],
    &[("TOGI_Z3_BIN", z3.to_str().unwrap())],
  );
  assert_eq!(
    status, 1,
    "counterexample must fail --strict: {stdout}\n{stderr}"
  );
  assert!(stdout.contains("\"counterexamples\":1"), "{stdout}");
  assert!(stdout.contains("\"status\":\"counterexample\""), "{stdout}");
  assert!(stdout.contains("define-fun x"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn verify_counterexample_fails_non_strict() {
  let dir = root("nonstrict-sat");
  write(
    &dir,
    "main.tg",
    "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n",
  );
  let z3 = mock_z3(&dir, "sat");

  let (status, stdout, stderr) =
    run_with_env(&dir, &[dir.join("main.tg").to_str().unwrap(), "--json"], &[
      ("TOGI_Z3_BIN", z3.to_str().unwrap()),
    ]);
  assert_eq!(
    status, 1,
    "counterexample must fail non-strict: {stdout}\n{stderr}"
  );
  assert!(stdout.contains("\"counterexamples\":1"), "{stdout}");
}

#[test]
fn verify_check_lean_emitted_dir_exit_codes() {
  if !lean_available() {
    return;
  }
  let dir = root("check-lean");
  write(
    &dir,
    "main.tg",
    "#[requires(x >= 0)]\n#[ensures(result >= x)]\nfn bump(x: Int) -> Int = x + 1\n",
  );
  let lean_dir = dir.join("lean");
  let envs: &[(&str, &str)] = &[
    ("TOGI_Z3_BIN", "/nonexistent-togi-z3-for-tests"),
    ("TOGI_LEAN_BIN", "lean"),
  ];

  // Non-strict `--check-lean` over the emitted dir: the emitted
  // theorem still carries `by sorry`, which is valid Lean, so the
  // run succeeds and reports the sorry-bearing file.
  let (status, stdout, stderr) = run_with_env(
    &dir,
    &[
      dir.join("main.tg").to_str().unwrap(),
      "--emit-lean",
      lean_dir.to_str().unwrap(),
      "--check-lean",
    ],
    envs,
  );
  assert_eq!(
    status, 0,
    "--check-lean must pass non-strict: {stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("lean: 1 file(s) checked") && stdout.contains("with sorry"),
    "lean summary line: {stdout}"
  );
  assert!(
    lean_dir.join("main.lean").exists(),
    "emitted lean file kept"
  );

  // `--strict` turns a remaining `sorry` into a failure.
  let (status, stdout, stderr) = run_with_env(
    &dir,
    &[
      dir.join("main.tg").to_str().unwrap(),
      "--emit-lean",
      lean_dir.to_str().unwrap(),
      "--check-lean",
      "--strict",
    ],
    envs,
  );
  assert_eq!(
    status, 1,
    "--strict --check-lean must fail while sorry remains: {stdout}\n{stderr}"
  );
  assert!(stdout.contains("lean:"), "lean summary line: {stdout}");

  // Without `--emit-lean`, `--check-lean` emits into (and cleans
  // up) a temporary directory and still reports the summary.
  let (status, stdout, stderr) = run_with_env(
    &dir,
    &[dir.join("main.tg").to_str().unwrap(), "--check-lean"],
    envs,
  );
  assert_eq!(
    status, 0,
    "temp-dir --check-lean must pass: {stdout}\n{stderr}"
  );
  assert!(stdout.contains("lean: 1 file(s) checked"), "{stdout}");
}

/// SV4 #65: `--check-lean --emit-lean <dir>` must check only
/// the files this run emitted, and must not clobber a
/// hand-written proof already sitting at the emitted path.
#[test]
fn verify_check_lean_preserves_hand_proof_and_ignores_stray() {
  if !lean_available() {
    return;
  }
  let dir = root("check-lean-stray");
  write(
    &dir,
    "main.tg",
    "#[ensures(result > x)]\nfn inc(x: Int) -> Int = x + 1\n",
  );
  let lean_dir = dir.join("lean");
  std::fs::create_dir_all(&lean_dir).unwrap();
  let hand_proof = "theorem inc_ensures_0 (x : Int) : ((x + 1) > x) := by omega\n";
  std::fs::write(lean_dir.join("main.lean"), hand_proof).unwrap();
  std::fs::write(
    lean_dir.join("stray.lean"),
    "theorem manual_proof : 1 = 1 := rfl\n",
  )
  .unwrap();
  let envs: &[(&str, &str)] = &[
    ("TOGI_Z3_BIN", "/nonexistent-togi-z3-for-tests"),
    ("TOGI_LEAN_BIN", "lean"),
  ];
  let (status, stdout, stderr) = run_with_env(
    &dir,
    &[
      dir.join("main.tg").to_str().unwrap(),
      "--check-lean",
      "--emit-lean",
      lean_dir.to_str().unwrap(),
    ],
    envs,
  );
  assert_eq!(
    status, 0,
    "--check-lean over hand proof must pass: {stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("lean: 1 file(s) checked (1 proven"),
    "only the emitted file counts (stray ignored): {stdout}"
  );
  assert_eq!(
    std::fs::read_to_string(lean_dir.join("main.lean")).unwrap(),
    hand_proof,
    "hand-written proof must survive the check run"
  );
}

#[test]
fn verify_only_filters_and_names_spec_slop() {
  let dir = root("only-slop");
  write(
    &dir,
    "main.tg",
    "#[ensures(result >= 0)]\n\
     fn absVal(x: Int) -> Int = if x >= 0 { x } else { -x }\n\
     #[ensures(x > 0)]\n\
     fn vacuousFn(x: Int) -> Int = x\n",
  );

  let (status, stdout, stderr) = run(&dir, &[
    dir.join("main.tg").to_str().unwrap(),
    "--only",
    "absVal",
  ]);
  assert_eq!(status, 0, "{stdout}\n{stderr}");
  assert!(
    !stdout.contains("spec-slop"),
    "--only absVal must not print vacuousFn slop: {stdout}"
  );

  let (status, stdout, stderr) = run(&dir, &[
    dir.join("main.tg").to_str().unwrap(),
    "--only",
    "vacuousFn",
  ]);
  assert_eq!(status, 0, "{stdout}\n{stderr}");
  assert!(
    stdout.contains("spec-slop")
      && stdout.contains("vacuousFn")
      && stdout.contains("does not constrain result"),
    "selected-function slop must print with its name: {stdout}"
  );
}

/// SV5: a stub solver that proves a false contract is recorded
/// on the receipt by its resolved path and `--version` first line
/// (text and JSON), via both `TOGI_Z3_BIN` and `PATH`; a failing
/// probe records the path with the version honestly unavailable.
#[cfg(unix)]
#[test]
fn verify_records_solver_identity_text_and_json() {
  let dir = root("solver-identity");
  write(
    &dir,
    "false.tg",
    "#[ensures(result > x + 5)]\nfn f(x: Int) -> Int = x\n",
  );
  let target = dir.join("false.tg");
  let target = target.to_str().unwrap();
  let fake = fake_z3_unsat(&dir, 0);
  let fake_display = fs::canonicalize(&fake).unwrap().display().to_string();

  // Via TOGI_Z3_BIN: text surface.
  let (status, stdout, stderr) =
    run_with_env(&dir, &[target], &[("TOGI_Z3_BIN", fake.to_str().unwrap())]);
  assert_eq!(
    status, 0,
    "stub proves the false contract: {stdout}\n{stderr}"
  );
  assert!(stdout.contains("[proven]"), "{stdout}");
  assert!(
    stdout.contains(&format!(
      "solver: {fake_display} (Z3 version fake-9.9 (stub solver))"
    )),
    "text receipt must name the stub path+version: {stdout}"
  );

  // Via TOGI_Z3_BIN: JSON surface.
  let (status, stdout, stderr) = run_with_env(&dir, &[target, "--json"], &[(
    "TOGI_Z3_BIN",
    fake.to_str().unwrap(),
  )]);
  assert_eq!(status, 0, "{stdout}\n{stderr}");
  let needle = format!(
    "\"solver_identity\":{{\"binary\":\"{fake_display}\",\"version\":\"Z3 version fake-9.9 (stub solver)\"}}"
  );
  assert!(stdout.contains(&needle), "missing {needle} in: {stdout}");

  // Via PATH (empty TOGI_Z3_BIN means "no override"): the bare
  // name resolves to the stub's concrete path on the receipt.
  let old_path = env::var("PATH").unwrap_or_default();
  let path_var = format!("{}:{old_path}", dir.join("fakebin").display());
  let (status, stdout, stderr) =
    run_with_env(&dir, &[target], &[("TOGI_Z3_BIN", ""), ("PATH", &path_var)]);
  assert_eq!(status, 0, "{stdout}\n{stderr}");
  assert!(
    stdout.contains("fakebin") && stdout.contains("Z3 version fake-9.9 (stub solver)"),
    "PATH stub must be recorded by its fakebin path+version: {stdout}"
  );

  // Probe failure (non-zero --version exit): path recorded,
  // version honestly unavailable/null.
  let broken = fake_z3_unsat(&dir, 1);
  let (status, stdout, stderr) = run_with_env(&dir, &[target, "--json"], &[(
    "TOGI_Z3_BIN",
    broken.to_str().unwrap(),
  )]);
  assert_eq!(status, 0, "{stdout}\n{stderr}");
  assert!(
    stdout.contains("\"version\":null"),
    "failed probe must record an unknown version: {stdout}"
  );
  let broken_display = fs::canonicalize(&broken).unwrap().display().to_string();
  assert!(
    stdout.contains(&format!("\"binary\":\"{broken_display}\"")),
    "failed probe must still record the path: {stdout}"
  );
}

#[test]
fn verify_package_directory() {
  let dir = root("package");
  write(&dir, "src/main.tg", CONTRACTED);

  let (status, stdout, stderr) = run(&dir, &[dir.to_str().unwrap()]);
  assert_eq!(status, 0, "package verify must pass: {stdout}\n{stderr}");
  assert!(stdout.contains("receipt"), "{stdout}");
}

#[test]
#[cfg(unix)]
fn verify_lean_output_stays_inside_its_directory() {
  use std::os::unix::fs::PermissionsExt;

  let dir = root("lean-parent-import");
  write(
    &dir,
    "app/main.tg",
    "import { clamp } from '../lib/util.tg'\n\n\
     #[ensures(ok: result >= 0)]\nexport fn pos(value: Int) -> Int = clamp(value, 0)\n",
  );
  write(
    &dir,
    "lib/util.tg",
    "#[ensures(low: result >= min)]\nexport fn clamp(value: Int, min: Int) -> Int =\n  \
     if value < min { min } else { value }\n",
  );
  let app = dir.join("app");
  run(&app, &["main.tg", "--emit-lean", "out"]);
  assert!(app.join("out/app/main.lean").is_file());
  assert!(app.join("out/lib/util.lean").is_file());
  assert!(!app.join("lib").exists(), "nothing is written beside out/");

  // `--check-lean` alone: both files are checked, in a directory of its
  // own that is gone afterwards.
  let tmp = dir.join("tmp");
  fs::create_dir_all(&tmp).unwrap();
  let log = dir.join("lean.log");
  let lean = dir.join("lean.sh");
  fs::write(
    &lean,
    format!(
      "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in *.lean) echo \"$a\" >> '{}';; esac; done\n",
      log.display()
    ),
  )
  .unwrap();
  fs::set_permissions(&lean, fs::Permissions::from_mode(0o755)).unwrap();
  let (_status, stdout, stderr) = run_with_env(&app, &["main.tg", "--check-lean"], &[
    ("TOGI_Z3_BIN", "/nonexistent-togi-z3-for-tests"),
    ("TOGI_LEAN_BIN", lean.to_str().unwrap()),
    ("TMPDIR", tmp.to_str().unwrap()),
  ]);
  assert!(
    stdout.contains("lean: 2 file(s) checked"),
    "{stdout}\n{stderr}"
  );
  // The checker also runs probe files of its own; the emitted ones are
  // `<private dir>/<source dir>/<stem>.lean`.
  let log = fs::read_to_string(&log).unwrap();
  let mut checked: Vec<PathBuf> = log
    .lines()
    .map(|path| Path::new(path).strip_prefix(&tmp).unwrap())
    .map(|path| path.components().skip(1).collect::<PathBuf>())
    .filter(|path| !path.as_os_str().is_empty())
    .collect();
  checked.sort();
  checked.dedup();
  assert_eq!(checked, [
    Path::new("app/main.lean"),
    Path::new("lib/util.lean")
  ]);
  assert_eq!(fs::read_dir(&tmp).unwrap().count(), 0);
  let _ = fs::remove_dir_all(&dir);
}
