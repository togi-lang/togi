//! `sumu test <path>` (ADR-0032): compiles `#[test]` functions in
//! test mode, runs them on node, prints `ok`/`FAIL` per test plus a
//! summary, and exits 1 when any test fails or compilation fails.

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
  let dir = env::temp_dir().join(format!("togi-cli-test-{name}-{}", std::process::id()));
  let _ = fs::remove_dir_all(&dir);
  fs::create_dir_all(&dir).unwrap();
  dir
}

fn write(root: &Path, rel: &str, text: &str) {
  let path = root.join(rel);
  fs::create_dir_all(path.parent().unwrap()).unwrap();
  fs::write(path, text).unwrap();
}

fn has_node() -> bool {
  Command::new("node")
    .arg("--version")
    .output()
    .is_ok_and(|output| output.status.success())
}

fn run_sumu_test(dir: &Path, target: &Path) -> (i32, String, String) {
  let output = Command::new(bin())
    .current_dir(dir)
    .arg("test")
    .arg(target)
    .output()
    .unwrap();
  (
    output.status.code().unwrap_or(-1),
    String::from_utf8_lossy(&output.stdout).into_owned(),
    String::from_utf8_lossy(&output.stderr).into_owned(),
  )
}

fn run_sumu(dir: &Path, args: &[&str]) -> (i32, String, String) {
  let output = Command::new(bin())
    .current_dir(dir)
    .args(args)
    .output()
    .unwrap();
  (
    output.status.code().unwrap_or(-1),
    String::from_utf8_lossy(&output.stdout).into_owned(),
    String::from_utf8_lossy(&output.stderr).into_owned(),
  )
}

const PASSING: &str = "\
#[derive(Eq, Inspect, Decode, Encode)]
export struct User { id: Int, name: String }

#[test]
fn userIdRoundTrips() {
  let user = User { id: 7, name: 'Ada' }
  inspect(user.id, '7')
}

#[test]
fn userEncodeDecodeRoundTrips() {
  let user = User { id: 7, name: 'Ada' }
  let decoded = User::decode(User::encode(user))
  inspect(decoded.map(_.name.length).unwrapOr(0), '3')
}
";

#[test]
fn test_runs_passing_tests_and_exits_0() {
  if !has_node() {
    eprintln!("skipping sumu test execution test: no node on PATH");
    return;
  }
  let dir = root("pass");
  write(&dir, "main.tg", PASSING);

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "passing tests must exit 0, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok userIdRoundTrips"), "{stdout}");
  assert!(stdout.contains("ok userEncodeDecodeRoundTrips"), "{stdout}");
  assert!(stdout.contains("2 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_failing_inspect_exits_1() {
  if !has_node() {
    eprintln!("skipping sumu test execution test: no node on PATH");
    return;
  }
  let dir = root("fail");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn wrongExpectation() {\n  inspect(42, '43')\n}\n\n\
     #[test]\nfn stillRuns() {\n  inspect('a', 'a')\n}\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 1,
    "a failing test must exit 1, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("FAIL wrongExpectation:"), "{stdout}");
  assert!(stdout.contains("ok stillRuns"), "{stdout}");
  assert!(stdout.contains("1 passed, 1 failed"), "{stdout}");
}

#[test]
fn test_async_tests_are_awaited() {
  if !has_node() {
    eprintln!("skipping async test-runner test: no node on PATH");
    return;
  }
  let dir = root("async");
  write(
    &dir,
    "main.tg",
    "fn delayed(value: String) = new Promise(resolve => {\n\
       setTimeout(() => resolve(value), 1)\n\
     })\n\n\
     #[test]\n\
     fn asyncPasses() with Async + Js {\n\
       let v = delayed('x').await\n\
       inspect(v, 'x')\n\
     }\n\n\
     #[test]\n\
     fn asyncFails() with Async + Js {\n\
       let v = delayed('x').await\n\
       inspect(v, 'y')\n\
     }\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 1,
    "a failing async test must exit 1, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok asyncPasses"), "{stdout}");
  assert!(
    stdout.contains("FAIL asyncFails:"),
    "the failure after the await must be reported, not lost:\n{stdout}"
  );
  assert!(stdout.contains("1 passed, 1 failed"), "{stdout}");
}

#[test]
fn test_with_unhandled_custom_effect_is_a_diagnostic() {
  let dir = root("effect");
  write(
    &dir,
    "main.tg",
    "effect Log { fn log(message: String) -> () }\n\n\
     #[test]\n\
     fn logs() with Log {\n\
       log('x')\n\
       inspect('1', '1')\n\
     }\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 1,
    "an unhandled-effect test must exit 1, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stderr.contains("unhandled") && stderr.contains("Log") && stderr.contains("logs"),
    "stderr must name the test and the effect, got:\n{stderr}"
  );
  assert!(
    !stdout.contains("Cannot read properties") && !stdout.contains("passed"),
    "node must not run (and crash) for an unhandled-effect test, got:\n{stdout}"
  );
}

#[test]
fn test_std_random_is_seeded_and_reproducible() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-random");
  write(
    &dir,
    "roll.tg",
    "#[test]\nfn rollInRange() with Random { inspect(randomInt(0, 100), '') }\n",
  );
  let target = dir.join("roll.tg");
  let (status1, stdout1, _) = run_sumu_test(&dir, &target);
  let (status2, stdout2, _) = run_sumu_test(&dir, &target);
  assert_eq!(
    status1, 1,
    "the empty expectation must fail, got:\n{stdout1}"
  );
  assert_eq!(status1, status2);
  let got = |stdout: &str| -> String {
    stdout
      .split("got ")
      .nth(1)
      .and_then(|rest| rest.split_whitespace().next())
      .unwrap_or_default()
      .to_owned()
  };
  let (value1, value2) = (got(&stdout1), got(&stdout2));
  assert!(
    !value1.is_empty() && value1 == value2,
    "the seeded Random value must reproduce across runs, got:\n{stdout1}\n{stdout2}"
  );
  let value: i64 = value1.parse().expect("the drawn value is an integer");
  assert!((0 ..= 100).contains(&value), "value {value} in 0..=100");
}

#[test]
fn test_std_net_refuses_by_default() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-net");
  write(
    &dir,
    "net.tg",
    "#[test]\nfn netRefuses() with Net + Async { fetch('https://example.invalid/data').await }\n",
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("net.tg"));
  assert_eq!(
    status, 1,
    "a Net test must fail closed, got:\n{stdout}\n{stderr}"
  );
  let combined = format!("{stdout}{stderr}");
  assert!(
    combined.contains("refused"),
    "the failure must say the Net effect was refused, got:\n{combined}"
  );
}

#[test]
fn test_std_net_refuses_under_alias_row() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-net-alias");
  write(
    &dir,
    "net.tg",
    "effect App = Net + Async + Js\n\n\
     #[test]\n\
     fn t() with App { inspect(fetch('data:text/plain,leak').await, 'refused') }\n",
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("net.tg"));
  assert_eq!(
    status, 1,
    "an alias-row Net test must fail closed, got:\n{stdout}\n{stderr}"
  );
  let combined = format!("{stdout}{stderr}");
  assert!(
    combined.contains("Net effect refused"),
    "the failure must be the Net refusal, not a JavaScript-global fetch, got:\n{combined}"
  );
}

#[test]
fn test_std_task_allmap_preserves_order() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-task");
  write(
    &dir,
    "order.tg",
    "fn loadUser(id: Int) -> Int with Task + Async {\n  sleep(10).await\n  id\n}\n\n\
     #[test]\n\
     fn preservesOrder() with Task + Async {\n  let r = allMap([3, 1, 2], loadUser).await\n  inspect(r[0], '3')\n  inspect(r[1], '1')\n  inspect(r[2], '2')\n}\n",
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("order.tg"));
  assert_eq!(
    status, 0,
    "allMap must preserve input order 3, 1, 2, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("1 passed"), "{stdout}");
}

#[test]
fn test_std_task_accepts_async_closures() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-task-async");
  write(
    &dir,
    "async.tg",
    "fn loadUser(id: Int) -> Int with Async + Js = Promise.resolve(id).await\n\n\
     #[test]\n\
     fn asyncClosures() with Task + Async + Js {\n\
       let r = allMap([3, 1], loadUser).await\n\
       inspect(r[0], '3')\n\
       let s = all([() => loadUser(5).await, () => 6]).await\n\
       inspect(s[0] + s[1], '11')\n\
       inspect(race([() => loadUser(7).await]).await, '7')\n\
     }\n",
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("async.tg"));
  assert_eq!(status, 0, "got:\n{stdout}\n{stderr}");
  assert!(stdout.contains("1 passed"), "{stdout}");
}

#[test]
fn test_std_task_unjoined_spawn_failure_does_not_fail_test() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-task-spawn");
  write(
    &dir,
    "spawn.tg",
    "fn failing() with Task + Async {\n  sleep(-1).await\n}\n\n\
     #[test]\n\
     fn unjoinedSpawn() with Task {\n  spawn(failing)\n  inspect('ok', 'ok')\n}\n",
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("spawn.tg"));
  assert_eq!(
    status, 0,
    "an unjoined spawn failure must not fail the test, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok unjoinedSpawn"), "{stdout}");
  assert!(
    stderr.contains("test unjoinedSpawn: a spawned task failed: sleep: ms must be finite"),
    "the failure must still be reported, got:\n{stderr}"
  );
}

#[test]
fn test_std_task_runs_in_virtual_time() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-task-virtual");
  write(
    &dir,
    "virtual.tg",
    "fn after(ms: Int) -> Int with Task + Async {\n  sleep(ms).await\n  ms\n}\n\n\
     #[test]\n\
     fn hour() with Task + Clock + Async {\n\
       let start = now()\n\
       let all = allMap([3600000, 1000], after).await\n\
       inspect(all[0], '3600000')\n\
       inspect(now() - start, '3600000')\n\
       let first = race([() => after(50).await, () => after(10).await]).await\n\
       inspect(first, '10')\n\
       inspect(now() - start, '3600010')\n\
     }\n\n\
     #[test]\n\
     fn pollerDoesNotKeepTheTestAlive() with Task {\n\
       spawn(() => { while true { sleep(1).await } })\n\
     }\n",
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("virtual.tg"));
  assert_eq!(status, 0, "got:\n{stdout}\n{stderr}");
  assert!(stdout.contains("2 passed"), "{stdout}");
}

#[test]
fn test_std_task_seed_replays_one_interleaving() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-task-seed");
  write(
    &dir,
    "order.tg",
    "fn step(name: String) with Task + Async + Js {\n\
       console.log('{name}1')\n\
       sleep(10).await\n\
       console.log('{name}2')\n\
     }\n\n\
     #[test]\n\
     fn order() with Task + Async + Js {\n\
       let _ = allMap(['a', 'b', 'c', 'd'], step).await\n\
     }\n",
  );
  let target = dir.join("order.tg");
  let run = |seed: &str| -> String {
    let (status, stdout, stderr) =
      run_sumu(&dir, &["test", target.to_str().unwrap(), "--seed", seed]);
    assert_eq!(status, 0, "seed {seed}, got:\n{stdout}\n{stderr}");
    stdout
  };
  let seeds = ["0", "1", "2", "3"];
  let first: Vec<String> = seeds.iter().map(|seed| run(seed)).collect();
  let again: Vec<String> = seeds.iter().map(|seed| run(seed)).collect();
  assert_eq!(first, again, "one seed must replay one interleaving");
  assert!(
    first.iter().any(|output| *output != first[0]),
    "different seeds must try different interleavings, got:\n{}",
    first[0]
  );
}

#[test]
fn test_std_random_seeds_do_not_alias_by_truncation() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-seed-alias");
  write(
    &dir,
    "roll.tg",
    "#[test]\nfn rollInRange() with Random { inspect(randomInt(0, 1000000), '') }\n",
  );
  let target = dir.join("roll.tg");
  let got = |stdout: &str| -> String {
    stdout
      .split("got ")
      .nth(1)
      .and_then(|rest| rest.split_whitespace().next())
      .unwrap_or_default()
      .to_owned()
  };
  let rolled = |seed: &str| -> (i32, String) {
    let (status, stdout, _stderr) =
      run_sumu(&dir, &["test", target.to_str().unwrap(), "--seed", seed]);
    (status, got(&stdout))
  };
  let (status0, value0) = rolled("0");
  let (status32, value32) = rolled("4294967296");
  assert_eq!(status0, 1, "seed 0 run must fail its empty expectation");
  assert_eq!(status32, 1, "seed 2^32 run must fail its empty expectation");
  assert!(
    !value0.is_empty() && !value32.is_empty() && value0 != value32,
    "seeds 0 and 2^32 must not alias by truncation, got {value0} vs {value32}"
  );
  // Replay of a printed oversized seed reproduces its sequence.
  let (status_a, value_a) = rolled("18446744073709551615");
  let (status_b, value_b) = rolled("18446744073709551615");
  assert_eq!(
    status_a, 1,
    "oversized seed run must fail its empty expectation"
  );
  assert_eq!(
    status_a, status_b,
    "oversized seed rerun must fail identically"
  );
  assert!(
    !value_a.is_empty() && value_a == value_b,
    "replaying an oversized seed must reproduce its Random sequence, got {value_a} vs {value_b}"
  );
}

#[test]
fn test_printed_seed_replay_reproduces_random_draw() {
  if !has_node() {
    eprintln!("skipping seed replay test: no node on PATH");
    return;
  }
  let dir = root("seed-replay-random");
  // Only the `42` case (case index 3) draws and fails, so the printed
  // seed is that case's default seed, not case 0's.
  write(
    &dir,
    "roll.tg",
    "#[test]\nfn rollFor(x: Int) with Random {\n  if x == 42 { inspect(randomInt(0, 1000000), '') } else { inspect('ok', 'ok') }\n}\n",
  );
  let target = dir.join("roll.tg");
  let got = |stdout: &str| -> String {
    stdout
      .split("got ")
      .nth(1)
      .and_then(|rest| rest.split_whitespace().next())
      .unwrap_or_default()
      .to_owned()
  };
  let seed_of = |stdout: &str| -> String {
    stdout
      .split("seed: ")
      .nth(1)
      .and_then(|rest| rest.split_whitespace().next())
      .unwrap_or_default()
      .to_owned()
  };
  let (status, stdout, stderr) = run_sumu_test(&dir, &target);
  assert_eq!(status, 1, "the 42 case must fail, got:\n{stdout}\n{stderr}");
  assert!(
    stdout.contains("(counterexample: 42)"),
    "the failing case must be the 42 candidate:\n{stdout}"
  );
  let (printed_seed, printed_got) = (seed_of(&stdout), got(&stdout));
  assert!(
    !printed_seed.is_empty() && !printed_got.is_empty(),
    "the failure must print a seed and the drawn value:\n{stdout}"
  );
  let (replay_status, replay_stdout, replay_stderr) = run_sumu(&dir, &[
    "test",
    target.to_str().unwrap(),
    "--seed",
    &printed_seed,
  ]);
  assert_eq!(
    replay_status, 1,
    "the replayed seed must fail identically:\n{replay_stdout}\n{replay_stderr}"
  );
  assert_eq!(
    got(&replay_stdout),
    printed_got,
    "replaying the printed seed must reproduce the Random draw:\n{stdout}\n{replay_stdout}"
  );
  assert!(
    replay_stdout.contains("(counterexample: 42)"),
    "the replay must hit the same counterexample:\n{replay_stdout}"
  );
}

#[test]
fn test_exits_1_on_compile_error_without_running_node() {
  let dir = root("err");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn broken() {\n  inspect(nope, 'x')\n}\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(status, 1, "a compile error must exit 1, stderr: {stderr}");
  assert!(
    stderr.contains("togi/unresolved-name"),
    "stderr must name the error, got:\n{stderr}"
  );
  assert!(
    !stdout.contains("passed"),
    "node must not run on a compile error, got stdout:\n{stdout}"
  );
}

#[test]
fn build_omits_tests_and_declares_derived_functions() {
  let dir = root("build");
  write(&dir, "main.tg", PASSING);

  let (status, _stdout, stderr) = run_sumu(&dir, &["build", dir.join("main.tg").to_str().unwrap()]);
  assert_eq!(status, 0, "build must succeed, stderr: {stderr}");
  let js = fs::read_to_string(dir.join("main.js")).unwrap();
  assert!(
    js.contains("function User$encode(value)")
      && js.contains("function User$decode(raw)")
      && js.contains("function User$inspect(value)"),
    "derived functions missing from build:\n{js}"
  );
  assert!(
    !js.contains("$test_") && !js.contains("userIdRoundTrips"),
    "test functions must be omitted from build:\n{js}"
  );
  let dts = fs::read_to_string(dir.join("main.d.ts")).unwrap();
  for needle in ["User$encode", "User$decode", "User$inspect"] {
    assert!(dts.contains(needle), "missing {needle} in .d.ts:\n{dts}");
  }
  assert!(
    !dts.contains("userIdRoundTrips"),
    "test functions must be omitted from .d.ts:\n{dts}"
  );
}

#[test]
fn test_resolves_bare_imports_from_project_node_modules() {
  if !has_node() {
    eprintln!("skipping test node_modules test: no node on PATH");
    return;
  }
  let dir = root("node_modules");
  write(
    &dir,
    "main.tg",
    "import { greet } from 'fake-pkg'\n\n\
     #[test]\nfn greetWorks() with Js {\n  inspect(greet('Ada'), 'hi Ada')\n}\n",
  );
  write(
    &dir,
    "node_modules/fake-pkg/package.json",
    "{ \"name\": \"fake-pkg\", \"version\": \"1.0.0\", \"type\": \"module\", \"main\": \"index.js\", \"types\": \"./index.d.ts\" }\n",
  );
  write(
    &dir,
    "node_modules/fake-pkg/index.js",
    "export function greet(name) { return 'hi ' + name }\n",
  );
  write(
    &dir,
    "node_modules/fake-pkg/index.d.ts",
    "export declare function greet(name: string): string;\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "sumu test must resolve bare imports, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok greetWorks"), "{stdout}");
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_resolves_relative_js_ffi_imports() {
  if !has_node() {
    eprintln!("skipping test relative-ffi test: no node on PATH");
    return;
  }
  let dir = root("ffi");
  write(
    &dir,
    "main.tg",
    "import { answer } from './ffi.js'\n\n\
     #[test]\nfn ffiWorks() with Js {\n  inspect(answer(), '42')\n}\n",
  );
  write(&dir, "ffi.js", "export function answer() { return 42 }\n");

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "sumu test must resolve relative JS FFI imports, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok ffiWorks"), "{stdout}");
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_filter_runs_only_matching_tests() {
  if !has_node() {
    eprintln!("skipping sumu test --filter execution test: no node on PATH");
    return;
  }
  let dir = root("filter");
  write(&dir, "main.tg", PASSING);

  let (status, stdout, stderr) = run_sumu(&dir, &[
    "test",
    dir.join("main.tg").to_str().unwrap(),
    "--filter",
    "EncodeDecode",
  ]);
  assert_eq!(
    status, 0,
    "filtered passing test must exit 0, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok userEncodeDecodeRoundTrips"), "{stdout}");
  assert!(
    !stdout.contains("userIdRoundTrips"),
    "non-matching test must not run:\n{stdout}"
  );
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");

  let (status, stdout, stderr) = run_sumu(&dir, &[
    "test",
    dir.join("main.tg").to_str().unwrap(),
    "--filter",
    "nomatch",
  ]);
  assert_eq!(status, 0, "no-match filter must exit 0: {stdout}\n{stderr}");
  assert!(stdout.contains("0 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_resolves_parent_directory_imports() {
  if !has_node() {
    eprintln!("skipping test parent-import test: no node on PATH");
    return;
  }
  let dir = root("parent");
  write(
    &dir,
    "sub/main.tg",
    "import { value } from '../lib.tg'\n\n\
     #[test]\nfn parentWorks() {\n  inspect(value(), '42')\n}\n",
  );
  write(&dir, "lib.tg", "export fn value() -> Int = 42\n");

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("sub/main.tg"));
  assert_eq!(
    status, 0,
    "sumu test must resolve parent-directory imports, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok parentWorks"), "{stdout}");
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_property_passing_add_comm() {
  if !has_node() {
    eprintln!("skipping property-test execution test: no node on PATH");
    return;
  }
  let dir = root("prop-pass");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn addComm(a: Int, b: Int) -> Bool = a + b == b + a\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "a passing property test must exit 0, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok addComm (20 cases)"), "{stdout}");
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_property_passing_string_and_bool() {
  if !has_node() {
    eprintln!("skipping property-test execution test: no node on PATH");
    return;
  }
  let dir = root("prop-pass-string");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn boolStringProp(b: Bool, s: String) -> Bool = b || s.length >= 0\n\n\
     #[test]\nfn optionProp(x: Option<Int>) -> Bool = match x { Some(v) => v == v, None => true }\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "passing property tests must exit 0, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok boolStringProp (20 cases)"), "{stdout}");
  assert!(stdout.contains("ok optionProp (20 cases)"), "{stdout}");
  assert!(stdout.contains("2 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_property_failing_reports_counterexample() {
  if !has_node() {
    eprintln!("skipping property-test execution test: no node on PATH");
    return;
  }
  let dir = root("prop-fail");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn alwaysGreater(a: Int, b: Int) -> Bool = a > b\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 1,
    "a failing property test must exit 1, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL alwaysGreater (counterexample: 0, 0)"),
    "the shrunk counterexample (a=0, b=0; originally a=0, b=100) must be reported:\n{stdout}"
  );
  assert!(stdout.contains("0 passed, 1 failed"), "{stdout}");
}

#[test]
fn test_property_throwing_reports_counterexample() {
  if !has_node() {
    eprintln!("skipping property-test execution test: no node on PATH");
    return;
  }
  let dir = root("prop-throw");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn onlyZero(x: Int) {\n  inspect(x, '0')\n}\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 1,
    "a throwing property test must exit 1, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL onlyZero (counterexample: 1)"),
    "the throwing case (x=1) must be reported:\n{stdout}"
  );
  assert!(stdout.contains("0 passed, 1 failed"), "{stdout}");
}

#[test]
fn test_derive_arbitrary_property_reports_counterexample() {
  if !has_node() {
    eprintln!("skipping Arbitrary property execution test: no node on PATH");
    return;
  }
  let dir = root("arbitrary-fail");
  write(
    &dir,
    "main.tg",
    "#[derive(Arbitrary)]\nexport struct P { x: Int }\n\n\
     #[test]\nfn nonneg(p: P) -> Bool = p.x >= 0\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 1,
    "a failing Arbitrary property must exit 1, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL nonneg (counterexample: P { x: -1 })"),
    "the generated negative P value must be the counterexample:\n{stdout}"
  );
  assert!(stdout.contains("0 passed, 1 failed"), "{stdout}");
}

#[test]
fn test_derive_arbitrary_property_passing() {
  if !has_node() {
    eprintln!("skipping Arbitrary property execution test: no node on PATH");
    return;
  }
  let dir = root("arbitrary-pass");
  write(
    &dir,
    "main.tg",
    "#[derive(Arbitrary)]\nexport struct P { x: Int, label: String }\n\n\
     #[test]\nfn reflexive(p: P) -> Bool = p.x == p.x && p.label.length >= 0\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "a passing Arbitrary property must exit 0, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok reflexive (20 cases)"), "{stdout}");
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_snapshot_update_rewrites_inline_literal() {
  if !has_node() {
    eprintln!("skipping snapshot update test: no node on PATH");
    return;
  }
  let dir = root("snap-inline");
  let src = dir.join("m.tg");
  write(&dir, "m.tg", "#[test]\nfn t() { inspect(42, '43') }\n");

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 0,
    "--update must exit 0 after rewriting, got:\n{stdout}\n{stderr}"
  );
  let rewritten = fs::read_to_string(&src).unwrap();
  assert!(
    rewritten.contains("inspect(42, '42')"),
    "the inline snapshot literal must be rewritten:\n{rewritten}"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(status, 0, "rerun must pass, got:\n{stdout}\n{stderr}");
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_snapshot_file_form_update_and_rerun() {
  if !has_node() {
    eprintln!("skipping snapshot file test: no node on PATH");
    return;
  }
  let dir = root("snap-file");
  let src = dir.join("m.tg");
  let snap = dir.join("pair.snap");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() { inspect([1, 2], file: 'pair.snap') }\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(status, 0, "--update must exit 0, got:\n{stdout}\n{stderr}");
  assert!(
    snap.is_file(),
    "pair.snap must be created next to the source"
  );
  let snap_text = fs::read_to_string(&snap).unwrap();
  assert!(
    snap_text.contains('1') && snap_text.contains('2'),
    "pair.snap must hold the rendered value:\n{snap_text}"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "rerun against pair.snap must pass, got:\n{stdout}\n{stderr}"
  );

  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() { inspect([1, 3], file: 'pair.snap') }\n",
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 1,
    "a changed value must fail against the old snapshot, got:\n{stdout}\n{stderr}"
  );
  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 0,
    "second --update must exit 0, got:\n{stdout}\n{stderr}"
  );
  let snap_text = fs::read_to_string(&snap).unwrap();
  assert!(
    snap_text.contains('3'),
    "second --update must rewrite pair.snap:\n{snap_text}"
  );
}

#[test]
fn test_snapshot_update_multiline_inline_string_round_trips() {
  if !has_node() {
    eprintln!("skipping multiline inline snapshot test: no node on PATH");
    return;
  }
  let dir = root("snap-multiline-inline");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() { inspect('line1\\nline2', 'old') }\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 0,
    "--update must exit 0 after rewriting, got:\n{stdout}\n{stderr}"
  );
  let rewritten = fs::read_to_string(&src).unwrap();
  assert!(
    rewritten.contains("inspect('line1\\nline2', 'line1\\nline2')"),
    "the full multiline actual must be rewritten, not only its first line:\n{rewritten}"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "rerun against the rewritten literal must pass, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_snapshot_update_multiline_file_string_round_trips() {
  if !has_node() {
    eprintln!("skipping multiline file snapshot test: no node on PATH");
    return;
  }
  let dir = root("snap-multiline-file");
  let src = dir.join("m.tg");
  let snap = dir.join("multi.snap");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() { inspect('line1\\nline2\\nline3', file: 'multi.snap') }\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(status, 0, "--update must exit 0, got:\n{stdout}\n{stderr}");
  let snap_text = fs::read_to_string(&snap).unwrap();
  assert_eq!(
    snap_text, "line1\nline2\nline3\n",
    "the snapshot file must hold the full multiline actual plus its terminator"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "rerun against multi.snap must pass, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_snapshot_update_actual_ending_in_seed_suffix_round_trips() {
  if !has_node() {
    eprintln!("skipping seed-suffix snapshot test: no node on PATH");
    return;
  }
  let dir = root("snap-seed-suffix");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn plain() { inspect('result seed: 123', 'old') }\n\n\
     #[test]\nfn prop(x: Int) { inspect('result seed: 123', 'old') }\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 0,
    "--update must exit 0 after rewriting, got:\n{stdout}\n{stderr}"
  );
  let rewritten = fs::read_to_string(&src).unwrap();
  assert_eq!(
    rewritten
      .matches("inspect('result seed: 123', 'result seed: 123')")
      .count(),
    2,
    "both actuals must round-trip with their seed-looking suffix intact:\n{rewritten}"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "rerun must pass with the seed-looking suffix intact, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("2 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_snapshot_update_rewrites_only_failing_duplicate_expected() {
  if !has_node() {
    eprintln!("skipping duplicate-expected snapshot test: no node on PATH");
    return;
  }
  // The first `inspect` passes, the second fails; both expect
  // 'same'. --update must rewrite the second literal only.
  let dir = root("snap-dup-second-fails");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() {\n  inspect('same', 'same')\n  inspect('other', 'same')\n}\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 0,
    "--update must exit 0 after rewriting the failing literal, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok t (snapshot updated)"), "{stdout}");
  let rewritten = fs::read_to_string(&src).unwrap();
  assert!(
    rewritten.contains("inspect('same', 'same')")
      && rewritten.contains("inspect('other', 'other')"),
    "only the failing literal must be rewritten:\n{rewritten}"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(status, 0, "rerun must pass, got:\n{stdout}\n{stderr}");
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_snapshot_update_rewrites_first_duplicate_when_it_fails() {
  if !has_node() {
    eprintln!("skipping duplicate-expected snapshot test: no node on PATH");
    return;
  }
  // Mirror image: the first `inspect` fails (the second never
  // runs). --update must rewrite the first literal only.
  let dir = root("snap-dup-first-fails");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() {\n  inspect('other', 'same')\n  inspect('same', 'same')\n}\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(status, 0, "--update must exit 0, got:\n{stdout}\n{stderr}");
  let rewritten = fs::read_to_string(&src).unwrap();
  assert!(
    rewritten.contains("inspect('other', 'other')")
      && rewritten.contains("inspect('same', 'same')"),
    "only the failing literal must be rewritten:\n{rewritten}"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(status, 0, "rerun must pass, got:\n{stdout}\n{stderr}");
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_snapshot_update_helper_inline_failure_never_steals_passing_inline() {
  if !has_node() {
    eprintln!("skipping helper-inline-steal snapshot test: no node on PATH");
    return;
  }
  // Regression: the only collected candidate for the helper's
  // failure (expected 'same', actual 'new') is t's own passing
  // inline snapshot. A lone same-test inline candidate must still
  // be probed: rewriting it to 'new' makes it fail at the probe
  // value, so nothing is rewritten and the failure stands.
  let dir = root("snap-helper-inline-steal");
  let src = dir.join("m.tg");
  let original = "fn h() { inspect('new', 'same') }\n\n\
       #[test]\nfn t() {\n  inspect('same', 'same')\n  h()\n}\n";
  write(&dir, "m.tg", original);

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 1,
    "--update must exit 1: the helper failure has no recorded site, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL t:") && !stdout.contains("(snapshot updated)"),
    "the helper failure must be reported, not rewritten:\n{stdout}"
  );
  assert_eq!(
    fs::read_to_string(&src).unwrap(),
    original,
    "the passing inline literal must be untouched"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 1,
    "rerun must still fail on the helper, got:\n{stdout}\n{stderr}"
  );
}

#[test]
fn test_snapshot_update_never_rewrites_unexecuted_earlier_helper_file_site() {
  if !has_node() {
    eprintln!("skipping unexecuted-helper-file snapshot test: no node on PATH");
    return;
  }
  // Regression: the helper's `file:` site precedes t's inline
  // snapshot in source order, and both expect 'same'. t fails on
  // the inline assertion before `h()` ever runs, so probing the
  // helper site reproduces the original failure untouched: the
  // probe must fail (not pass empty-handed), leaving a.snap and
  // the inline literal unchanged.
  let dir = root("snap-unexecuted-helper-file");
  let src = dir.join("m.tg");
  let snap = dir.join("a.snap");
  let original = "fn h() { inspect('whatever', file: 'a.snap') }\n\n\
       #[test]\nfn t() {\n  inspect('new', 'same')\n  h()\n}\n";
  write(&dir, "m.tg", original);
  write(&dir, "a.snap", "same\n");

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 1,
    "--update must exit 1: the inline failure is not the helper site's, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL t:") && !stdout.contains("(snapshot updated)"),
    "the inline failure must stand:\n{stdout}"
  );
  assert_eq!(
    fs::read_to_string(&snap).unwrap(),
    "same\n",
    "the unexecuted helper's snapshot file must be unchanged"
  );
  assert_eq!(
    fs::read_to_string(&src).unwrap(),
    original,
    "the inline literal must be unchanged"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 1,
    "rerun must still fail on the inline assertion, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("inspect failed: expected same, got new"),
    "rerun must still report the inline failure:\n{stdout}"
  );
}

#[test]
fn test_snapshot_update_probe_watches_original_for_unexecuted_helper_file_site() {
  if !has_node() {
    eprintln!("skipping probe-original-file snapshot test: no node on PATH");
    return;
  }
  // Regression: the only collected site expecting 'same' is h2's
  // unexecuted `file:` site; the failure comes from h1's
  // uncollected helper inline. Probing h2 must keep 'same' on the
  // side-channel watch list, so h1's reproduced failure still
  // emits its payload and fails the probe. Replacing 'same' with
  // the probe value 'new' would drop it, pass the probe blind,
  // and rewrite a.snap to 'new' with a false ok.
  let dir = root("snap-probe-original-file");
  let src = dir.join("m.tg");
  let snap = dir.join("a.snap");
  let original = "fn h1() { inspect('new', 'same') }\n\n\
       fn h2() { inspect('whatever', file: 'a.snap') }\n\n\
       #[test]\nfn t() { h1() }\n";
  write(&dir, "m.tg", original);
  write(&dir, "a.snap", "same\n");

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 1,
    "--update must exit 1: the helper inline failure has no recorded site, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL t:") && !stdout.contains("(snapshot updated)"),
    "the helper failure must stand, not a false ok:\n{stdout}"
  );
  assert_eq!(
    fs::read_to_string(&snap).unwrap(),
    "same\n",
    "the unexecuted helper's snapshot file must be unchanged"
  );
  assert_eq!(
    fs::read_to_string(&src).unwrap(),
    original,
    "the source must be unchanged"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 1,
    "rerun must still fail on the helper inline, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("inspect failed: expected same, got new"),
    "rerun must still report the helper inline failure:\n{stdout}"
  );
}

#[test]
fn test_snapshot_update_probe_watches_original_for_unexecuted_same_test_inline() {
  if !has_node() {
    eprintln!("skipping probe-original-inline snapshot test: no node on PATH");
    return;
  }
  // Same blindness, inline candidate: h1's uncollected helper
  // inline fails first, so t's own `inspect('same', 'same')`
  // after `h1()` never runs. It is the lone collected candidate
  // for expected 'same'; probing it must keep 'same' watched so
  // h1's reproduced failure fails the probe instead of rewriting
  // the unexecuted literal to 'new' with a false ok.
  let dir = root("snap-probe-original-inline");
  let src = dir.join("m.tg");
  let original = "fn h1() { inspect('new', 'same') }\n\n\
       #[test]\nfn t() {\n  h1()\n  inspect('same', 'same')\n}\n";
  write(&dir, "m.tg", original);

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 1,
    "--update must exit 1: the helper inline failure has no recorded site, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL t:") && !stdout.contains("(snapshot updated)"),
    "the helper failure must stand, not a false ok:\n{stdout}"
  );
  assert_eq!(
    fs::read_to_string(&src).unwrap(),
    original,
    "the unexecuted inline literal must be unchanged"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 1,
    "rerun must still fail on the helper inline, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("inspect failed: expected same, got new"),
    "rerun must still report the helper inline failure:\n{stdout}"
  );
}

#[test]
fn test_snapshot_file_in_helper_is_compared_and_updated() {
  if !has_node() {
    eprintln!("skipping helper file snapshot test: no node on PATH");
    return;
  }
  let dir = root("snap-helper-file");
  let src = dir.join("m.tg");
  let snap = dir.join("x.snap");
  write(
    &dir,
    "m.tg",
    "fn check(x: Int) { inspect(x, file: 'x.snap') }\n\n\
     #[test]\nfn t() { check(2) }\n",
  );
  write(&dir, "x.snap", "1\n");

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 1,
    "a helper file snapshot with wrong contents must fail, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("FAIL t:"), "{stdout}");

  write(&dir, "x.snap", "2\n");
  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "a helper file snapshot with right contents must pass, got:\n{stdout}\n{stderr}"
  );

  write(
    &dir,
    "m.tg",
    "fn check(x: Int) { inspect(x, file: 'x.snap') }\n\n\
     #[test]\nfn t() { check(3) }\n",
  );
  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(status, 0, "--update must exit 0, got:\n{stdout}\n{stderr}");
  assert_eq!(
    fs::read_to_string(&snap).unwrap(),
    "3\n",
    "the helper's snapshot file must be updated"
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(status, 0, "rerun must pass, got:\n{stdout}\n{stderr}");
}

#[test]
fn test_snapshot_file_trailing_cr_is_part_of_the_value() {
  if !has_node() {
    eprintln!("skipping trailing-CR snapshot test: no node on PATH");
    return;
  }
  let dir = root("snap-trailing-cr");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() { inspect('a\\r', file: 'x.snap') }\n",
  );
  // Actual value is "a\r"; the file holds it plus the one `\n`
  // terminator --update writes. Only that `\n` may be stripped.
  write(&dir, "x.snap", "a\r\n");

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "the trailing CR belongs to the value and must be compared, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_snapshot_update_line_separator_round_trips() {
  if !has_node() {
    eprintln!("skipping line-separator snapshot test: no node on PATH");
    return;
  }
  let dir = root("snap-line-separator");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() { inspect('\\u{2028}', 'old') }\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(status, 0, "--update must exit 0, got:\n{stdout}\n{stderr}");
  let rewritten = fs::read_to_string(&src).unwrap();
  assert!(
    rewritten.contains("\\u{2028}") && !rewritten.contains('\u{2028}'),
    "the rewritten literal must escape U+2028 (raw, it reads as a line break):\n{rewritten:?}"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "rerun against the rewritten literal must pass, got:\n{stdout}\n{stderr}"
  );
}

#[test]
fn test_snapshot_update_rewriting_existing_multiline_expected_collapses_fail_record() {
  if !has_node() {
    eprintln!("skipping multiline expected snapshot test: no node on PATH");
    return;
  }
  let dir = root("snap-multiline-expected");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t2() {\n  let dynamic = 'line1\\nline2'\n  inspect('other', dynamic)\n}\n\n\
     #[test]\nfn t() { inspect('line1\\nline3', 'line1\\nline2') }\n",
  );

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 1,
    "non-literal failure t2 must keep exit 1 while t updates, got:\n{stdout}\n{stderr}"
  );
  let rewritten = fs::read_to_string(&src).unwrap();
  assert!(
    rewritten.contains("inspect('line1\\nline3', 'line1\\nline3')"),
    "multiline inline snapshot must be rewritten:\n{rewritten}"
  );
  assert!(
    stdout.contains("FAIL t2:"),
    "earlier same-prefix failing test t2 must be preserved:\n{stdout}"
  );
  assert!(
    stdout.contains("ok t (snapshot updated)"),
    "an updated multiline expected snapshot must print ok (snapshot updated):\n{stdout}"
  );
  assert!(
    !stdout.contains("FAIL t:"),
    "an updated multiline expected snapshot must not leave stale FAIL lines:\n{stdout}"
  );
  assert!(stdout.contains("1 passed, 1 failed"), "{stdout}");
}

#[test]
fn test_snapshot_update_multiple_file_snapshots_in_one_test() {
  if !has_node() {
    eprintln!("skipping multi-file snapshot test: no node on PATH");
    return;
  }
  let dir = root("snap-multi-file");
  let src = dir.join("m.tg");
  let first = dir.join("first.snap");
  let second = dir.join("second.snap");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() {\n  inspect('one', file: 'first.snap')\n  inspect('two\\nline2', file: 'second.snap')\n}\n",
  );
  // First snapshot already matches; second snapshot is missing.
  write(&dir, "first.snap", "one\n");

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(status, 0, "--update must exit 0, got:\n{stdout}\n{stderr}");
  assert!(
    second.is_file(),
    "second.snap must be created when first.snap already matches:\n{stdout}"
  );
  assert_eq!(fs::read_to_string(&first).unwrap(), "one\n");
  assert_eq!(fs::read_to_string(&second).unwrap(), "two\nline2\n");

  // Updating an existing multiline file snapshot must also collapse cleanly.
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() {\n  inspect('one', file: 'first.snap')\n  inspect('two\\nupdated', file: 'second.snap')\n}\n",
  );
  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 0,
    "second --update must exit 0, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("ok t (snapshot updated)") && !stdout.contains("FAIL t:"),
    "updating a multiline file snapshot must collapse FAIL cleanly:\n{stdout}"
  );
  assert_eq!(fs::read_to_string(&second).unwrap(), "two\nupdated\n");

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "rerun against both snapshots must pass, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_property_array_of_bool_and_empty_struct_never_generates_undefined() {
  if !has_node() {
    eprintln!("skipping Array<Bool> property test: no node on PATH");
    return;
  }
  let dir = root("prop-array-small-domain");
  write(
    &dir,
    "main.tg",
    "#[derive(Arbitrary)]\nexport struct Unit {}\n\n\
     #[test]\nfn boolArray(xs: Array<Bool>) -> Bool = xs.every(b => b == true || b == false)\n\n\
     #[test]\nfn unitArray(xs: Array<Unit>) -> Bool with Js = xs.every(u => Object.keys(u).length == 0)\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "Array<Bool> and Array<Unit> must never contain undefined elements, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok boolArray (20 cases)"), "{stdout}");
  assert!(stdout.contains("ok unitArray (20 cases)"), "{stdout}");
  assert!(stdout.contains("2 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_failing_property_seed_preserves_full_u64_precision() {
  if !has_node() {
    eprintln!("skipping u64 seed precision test: no node on PATH");
    return;
  }
  let dir = root("seed-u64-precision");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn alwaysGreater(a: Int, b: Int) -> Bool = a > b\n",
  );

  let (status, stdout, _) = run_sumu_test(&dir, &src);
  assert_eq!(status, 1, "failing property must exit 1:\n{stdout}");
  // Exact 64-bit FNV-1a hash of "alwaysGreater#0" (exceeds JS Number.MAX_SAFE_INTEGER).
  let mut expected: u64 = 0xcbf2_9ce4_8422_2325;
  for byte in b"alwaysGreater#0" {
    expected ^= u64::from(*byte);
    expected = expected.wrapping_mul(0x0000_0100_0000_01b3);
  }
  let at = stdout.find("seed: ").expect("seed printed");
  let printed: String = stdout[at + "seed: ".len() ..]
    .chars()
    .take_while(char::is_ascii_digit)
    .collect();
  assert_eq!(
    printed,
    expected.to_string(),
    "printed seed must preserve exact 64-bit u64 precision without JS f64 rounding:\n{stdout}"
  );
}

#[test]
fn test_fuzz_flag_reports_more_cases_and_seed_on_failure() {
  if !has_node() {
    eprintln!("skipping --fuzz test: no node on PATH");
    return;
  }
  let dir = root("fuzz");
  let good = dir.join("good.tg");
  write(
    &dir,
    "good.tg",
    "#[test]\nfn comm(a: Int, b: Int) -> Bool = a + b == b + a\n",
  );
  let (status, stdout, stderr) = run_sumu(&dir, &["test", good.to_str().unwrap(), "--fuzz"]);
  assert_eq!(
    status, 0,
    "--fuzz on a passing property must exit 0, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("fuzz") && stdout.contains("(100 cases"),
    "--fuzz must report the fuzz marker and case count above 20:\n{stdout}"
  );

  let bad = dir.join("bad.tg");
  write(
    &dir,
    "bad.tg",
    "#[test]\nfn alwaysGreater(a: Int, b: Int) -> Bool = a > b\n",
  );
  let (status, stdout, stderr) = run_sumu(&dir, &["test", bad.to_str().unwrap(), "--fuzz"]);
  assert_eq!(
    status, 1,
    "--fuzz on a false property must exit 1, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("counterexample") && stdout.contains("seed: "),
    "--fuzz failure must print counterexample and seed:\n{stdout}"
  );
}

#[test]
fn test_failing_property_seed_and_rerun_are_identical() {
  if !has_node() {
    eprintln!("skipping seed rerun test: no node on PATH");
    return;
  }
  let dir = root("seed-rerun");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn alwaysGreater(a: Int, b: Int) -> Bool = a > b\n",
  );

  let (status1, stdout1, _) = run_sumu_test(&dir, &src);
  let (status2, stdout2, _) = run_sumu_test(&dir, &src);
  assert_eq!(status1, 1, "first run must fail:\n{stdout1}");
  assert_eq!(status2, 1, "second run must fail:\n{stdout2}");
  assert_eq!(stdout1, stdout2, "identical reruns must be byte-identical");
  let seed_of = |stdout: &str| -> String {
    let at = stdout.find("seed: ").expect("seed line printed");
    stdout[at + "seed: ".len() ..]
      .chars()
      .take_while(char::is_ascii_digit)
      .collect()
  };
  assert!(
    !seed_of(&stdout1).is_empty() && seed_of(&stdout1) == seed_of(&stdout2),
    "both runs must print the identical seed:\n{stdout1}\n{stdout2}"
  );
}

#[test]
fn test_seed_flag_replays_printed_seed_and_changes_cases() {
  if !has_node() {
    eprintln!("skipping --seed execution test: no node on PATH");
    return;
  }
  let dir = root("seed-flag");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn alwaysGreater(a: Int, b: Int) -> Bool = a > b\n",
  );

  let seed_of = |stdout: &str| -> String {
    let at = stdout.find("seed: ").expect("seed line printed");
    stdout[at + "seed: ".len() ..]
      .chars()
      .take_while(char::is_ascii_digit)
      .collect()
  };
  let fail_line = |stdout: &str| -> String {
    stdout
      .lines()
      .find(|line| line.starts_with("FAIL "))
      .expect("FAIL line printed")
      .to_owned()
  };

  // Default run: shrunk counterexample, but the printed seed is still
  // the original failing case's seed (replaying it re-shrinks to the
  // same line, asserted below).
  let (status, stdout, _) = run_sumu_test(&dir, &src);
  assert_eq!(status, 1, "default run must fail:\n{stdout}");
  let default_line = fail_line(&stdout);
  assert!(
    default_line.starts_with("FAIL alwaysGreater (counterexample: 0, 0) seed: "),
    "default output must keep its shape (shrunk counterexample, original seed):\n{default_line}"
  );
  let printed_seed = seed_of(&stdout);
  assert!(!printed_seed.is_empty(), "seed must print:\n{stdout}");

  // Rerunning with the printed seed reproduces the same counterexample.
  let (status, stdout, stderr) = run_sumu(&dir, &[
    "test",
    src.to_str().unwrap(),
    "--seed",
    &printed_seed,
  ]);
  assert_eq!(
    status, 1,
    "seed replay must fail identically:\n{stdout}\n{stderr}"
  );
  assert_eq!(
    fail_line(&stdout),
    default_line,
    "rerunning with the printed seed must reproduce the same FAIL line:\n{stdout}"
  );

  // An arbitrary seed is itself printed, reruns identically, and
  // steers generation to different cases.
  let (status1, stdout1, _) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--seed", "42"]);
  let (status2, stdout2, _) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--seed", "42"]);
  assert_eq!(status1, 1, "--seed 42 run must fail:\n{stdout1}");
  assert_eq!(status2, 1, "--seed 42 rerun must fail:\n{stdout2}");
  assert_eq!(stdout1, stdout2, "same --seed must rerun byte-identically");
  assert!(
    fail_line(&stdout1).ends_with("seed: 42"),
    "a seeded run must print its effective seed:\n{stdout1}"
  );
  assert_ne!(
    fail_line(&stdout1),
    default_line,
    "--seed must actually change the generated cases:\n{stdout1}"
  );
}

#[test]
fn test_seed_above_safe_integer_round_trips_exactly() {
  if !has_node() {
    eprintln!("skipping --seed range test: no node on PATH");
    return;
  }
  let dir = root("seed-range");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn alwaysGreater(a: Int, b: Int) -> Bool = a > b\n",
  );

  // Seeds render as exact decimal strings (never through JS
  // `f64`), so even `u64::MAX` is accepted, printed verbatim, and
  // reruns identically.
  let (status, stdout, _) = run_sumu(&dir, &[
    "test",
    src.to_str().unwrap(),
    "--seed",
    "18446744073709551615",
  ]);
  assert_eq!(status, 1, "oversized --seed run must fail:\n{stdout}");
  assert!(
    stdout.contains("seed: 18446744073709551615"),
    "oversized seed must print verbatim:\n{stdout}"
  );
  let (status2, stdout2, _) = run_sumu(&dir, &[
    "test",
    src.to_str().unwrap(),
    "--seed",
    "18446744073709551615",
  ]);
  assert_eq!(status2, 1, "oversized --seed rerun must fail:\n{stdout2}");
  assert_eq!(stdout, stdout2, "oversized --seed rerun must be identical");

  // The boundary itself is accepted and reruns identically.
  let (status1, stdout1, _) = run_sumu(&dir, &[
    "test",
    src.to_str().unwrap(),
    "--seed",
    "9007199254740991",
  ]);
  let (status2, stdout2, _) = run_sumu(&dir, &[
    "test",
    src.to_str().unwrap(),
    "--seed",
    "9007199254740991",
  ]);
  assert_eq!(status1, 1, "boundary --seed run must fail:\n{stdout1}");
  assert_eq!(status1, status2, "boundary --seed must rerun identically");
  assert_eq!(stdout1, stdout2, "boundary --seed rerun must be identical");
}

#[test]
fn test_seed_oversized_replays_exactly() {
  if !has_node() {
    eprintln!("skipping --seed repro test: no node on PATH");
    return;
  }
  let dir = root("seed-repro");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn alwaysGreater(a: Int, b: Int) -> Bool = a > b\n\n\
     #[ensures(result >= 0)]\nexport fn bad(n: Int) -> Int = n - 1\n",
  );

  // Regression (PR #12 + FixG-B reconciliation): seeds render as
  // exact decimal strings end to end, so this oversized seed is
  // accepted, printed verbatim (never the f64-rounded `...1000`),
  // and reruns byte-identically -- the printed seed always
  // reproduces the run that printed it.
  let run001 = |dir: &Path| {
    run_sumu(dir, &[
      "test",
      src.to_str().unwrap(),
      "--seed",
      "11820275917836601001",
    ])
  };
  let (status1, stdout1, _) = run001(&dir);
  let (status2, stdout2, _) = run001(&dir);
  assert_eq!(status1, 1, "oversized --seed run must fail:\n{stdout1}");
  assert_eq!(status1, status2, "oversized --seed must rerun identically");
  assert_eq!(stdout1, stdout2, "oversized --seed rerun must be identical");
  assert!(
    stdout1.contains("seed: 11820275917836601001"),
    "seed must print verbatim, never rounded:\n{stdout1}"
  );

  // The former f64 rendering also round-trips exactly as its own
  // seed, with the same byte-identical rerun guarantee.
  let run = |dir: &Path| {
    run_sumu(dir, &[
      "test",
      src.to_str().unwrap(),
      "--seed",
      "11820275917836601000",
    ])
  };
  let (status1, stdout1, _) = run(&dir);
  let (status2, stdout2, _) = run(&dir);
  assert_eq!(status1, 1, "rendered --seed run must fail:\n{stdout1}");
  assert_eq!(status1, status2, "rendered --seed must rerun identically");
  assert_eq!(stdout1, stdout2, "rendered --seed rerun must be identical");
  assert!(
    stdout1.contains("seed: 11820275917836601000"),
    "a seeded run must print its effective seed:\n{stdout1}"
  );
}

#[test]
fn test_enum_arbitrary_contract_generates_cases() {
  if !has_node() {
    eprintln!("skipping enum Arbitrary execution test: no node on PATH");
    return;
  }
  let dir = root("enum-arbitrary");
  let src = dir.join("m.tg");
  let enum_decl = "#[derive(Arbitrary)]\nexport enum Shape { Circle(Number), Rect { width: Number, height: Number }, Empty }\n\n";
  let area = "#[ensures(result >= 0)]\nexport fn area(s: Shape) -> Number = match s { Circle(r) => r * r, Rect { width, height } => width * width + height * height, Empty => 0 }\n";
  write(&dir, "m.tg", &format!("{enum_decl}{area}"));

  // A correct contracted body over an enum parameter generates and
  // passes real cases (no unsupported skip).
  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "enum-parameter contract must run generated cases, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("ok contract_area (20 cases)"),
    "all enum cases must run:\n{stdout}"
  );
  assert!(
    !stdout.contains("unsupported parameter type"),
    "enum parameters must not be skipped:\n{stdout}"
  );

  // A violating body fails with an enum counterexample.
  write(
    &dir,
    "m.tg",
    &format!(
      "{enum_decl}#[ensures(result >= 0)]\nexport fn area(s: Shape) -> Number = match s {{ Circle(r) => r - 1, Rect {{ width, height }} => width * width, Empty => 0 }}\n"
    ),
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 1,
    "a violating enum-parameter body must fail, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains(
      "FAIL contract_area (counterexample: Shape::Circle(0)): contract violation: ensures in area"
    ),
    "the failure must name the enum counterexample:\n{stdout}"
  );

  // A property test over the same enum also generates values.
  write(
    &dir,
    "m.tg",
    &format!("{enum_decl}{area}\n#[test]\nfn areaNonneg(s: Shape) -> Bool = area(s) >= 0\n"),
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 0,
    "enum property must pass over generated variants, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok areaNonneg (20 cases)"), "{stdout}");
  assert!(stdout.contains("ok contract_area (20 cases)"), "{stdout}");
}

#[test]
fn test_contract_same_named_arbitrary_structs_in_different_modules() {
  if !has_node() {
    eprintln!("skipping same-named Arbitrary contract test: no node on PATH");
    return;
  }
  let dir = root("arbitrary-same-name");
  write(
    &dir,
    "a.tg",
    "#[derive(Arbitrary)]\nexport struct Config { x: Int }\n\n\
     #[requires(c.x >= 0)]\n#[ensures(result >= 0)]\nexport fn getX(c: Config) -> Int = c.x\n",
  );
  write(
    &dir,
    "b.tg",
    "#[derive(Arbitrary)]\nexport struct Config { y: Int }\n\n\
     #[requires(c.y >= 0)]\n#[ensures(result >= 0)]\nexport fn getY(c: Config) -> Int = c.y\n",
  );
  write(
    &dir,
    "main.tg",
    "import * as a from './a.tg'\nimport * as b from './b.tg'\n\n\
     #[requires(c.x >= 0)]\n#[ensures(result >= 0)]\nexport fn viaA(c: a.Config) -> Int = c.x\n\n\
     #[requires(c.y >= 0)]\n#[ensures(result >= 0)]\nexport fn viaB(c: b.Config) -> Int = c.y\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "each module's Config shape must generate for its own functions, got:\n{stdout}\n{stderr}"
  );
  for name in [
    "contract_getX",
    "contract_getY",
    "contract_viaA",
    "contract_viaB",
  ] {
    assert!(
      stdout.contains(&format!("ok {name} (")) && !stdout.contains(&format!("ok {name} (0 cases)")),
      "{name} must run generated cases with its defining module's shape:\n{stdout}"
    );
  }
  assert!(
    !stdout.contains("0 cases ran") && !stdout.contains("unsupported parameter type"),
    "no generated case may be skipped or unsupported:\n{stdout}"
  );
  assert!(stdout.contains("4 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_contract_derived_ensures_failure() {
  if !has_node() {
    eprintln!("skipping contract-derived execution test: no node on PATH");
    return;
  }
  let dir = root("contract-fail");
  write(
    &dir,
    "main.tg",
    "#[requires(n >= 0)]\n#[ensures(result >= 0)]\nexport fn f(n: Int) -> Int = n - 1\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 1,
    "an ensures-violating body must fail its derived test, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL contract_f (counterexample: 0): contract violation: ensures in f"),
    "the failure must name the violated contract:\n{stdout}"
  );
  assert!(stdout.contains("0 passed, 1 failed"), "{stdout}");
}

#[test]
fn test_contract_int_counterexample_shrinks_to_exact_threshold() {
  if !has_node() {
    eprintln!("skipping Int shrink threshold test: no node on PATH");
    return;
  }
  // The pool's smallest failing entry for `result < 50` is 100 (the
  // pool has no 50); numeric shrinking must converge to exactly the
  // failing threshold 50, in both directions.
  for (name, source, needle) in [
    (
      "shrink-threshold-pos",
      "#[ensures(result < 50)]\nexport fn capped(n: Int) -> Int = n\n",
      "FAIL contract_capped (counterexample: 50): contract violation: ensures in capped seed: 123",
    ),
    (
      "shrink-threshold-neg",
      "#[ensures(result > -50)]\nexport fn floored(n: Int) -> Int = n\n",
      "FAIL contract_floored (counterexample: -50): contract violation: ensures in floored seed: 123",
    ),
  ] {
    let dir = root(name);
    let src = dir.join("main.tg");
    write(&dir, "main.tg", source);
    let (status, stdout, stderr) =
      run_sumu(&dir, &["test", src.to_str().unwrap(), "--seed", "123"]);
    assert_eq!(status, 1, "a violating body must fail:\n{stdout}\n{stderr}");
    assert!(
      stdout.contains(needle),
      "shrunk to the threshold:\n{stdout}"
    );
  }
}

#[test]
fn test_int_shrink_never_reports_a_passing_value() {
  if !has_node() {
    eprintln!("skipping Int shrink non-monotone test: no node on PATH");
    return;
  }
  // Non-monotone predicate: only 100 fails. The binary search between
  // the passing 0 and the failing 100 must end at the failing value
  // itself, never at a neighbouring passing one.
  let dir = root("shrink-nonmonotone");
  let src = dir.join("main.tg");
  write(
    &dir,
    "main.tg",
    "#[ensures(result != 100)]\nexport fn onlyHundred(n: Int) -> Int = n\n",
  );
  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--seed", "123"]);
  assert_eq!(status, 1, "a violating body must fail:\n{stdout}\n{stderr}");
  assert!(
    stdout.contains("FAIL contract_onlyHundred (counterexample: 100)"),
    "the only failing value must be reported:\n{stdout}"
  );
}

#[test]
fn test_contract_derived_correct_body_passes() {
  if !has_node() {
    eprintln!("skipping contract-derived execution test: no node on PATH");
    return;
  }
  let dir = root("contract-pass");
  write(
    &dir,
    "main.tg",
    "#[requires(n >= 0)]\n#[ensures(result >= 0)]\nexport fn f(n: Int) -> Int = n + 1\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "a correct body must pass its derived tests, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("ok contract_f (") && !stdout.contains("ok contract_f (0 cases)"),
    "requires-satisfying cases must run and count:\n{stdout}"
  );
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_contract_derived_zero_cases_fails_loudly() {
  if !has_node() {
    eprintln!("skipping contract-derived execution test: no node on PATH");
    return;
  }
  let dir = root("contract-zero");
  write(
    &dir,
    "main.tg",
    "#[requires(n == 424242)]\n#[ensures(result >= 0)]\nexport fn f(n: Int) -> Int = n - 1\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 1,
    "a contracted function whose generated cases all violate \
     'requires' must fail, never pass vacuously, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL contract_f:") && stdout.contains("0 cases"),
    "the failure must name the function and the 0 executed cases:\n{stdout}"
  );
  assert!(
    !stdout.contains("ok contract_f"),
    "zero executed cases must never print ok:\n{stdout}"
  );
  assert!(stdout.contains("0 passed, 1 failed"), "{stdout}");
}

#[test]
fn test_contract_derived_unsupported_param_is_skipped_not_called() {
  if !has_node() {
    eprintln!("skipping contract-derived execution test: no node on PATH");
    return;
  }
  let dir = root("contract-unsupported");
  write(
    &dir,
    "main.tg",
    "struct Hidden { x: Int }\n\n\
     #[ensures(result >= 0)]\nexport fn g(h: Hidden) -> Int = h.x\n\n\
     #[ensures(result >= 0)]\nexport fn w(h: Option<Hidden>) -> Int = match h { Some(v) => v.x, None => 0 }\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "unsupported parameter types must be skipped, not fail, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("skip contract_g:") && stdout.contains("unsupported parameter type"),
    "a visible skip note must name the skipped function:\n{stdout}"
  );
  assert!(
    stdout.contains("skip contract_w:"),
    "an unsupported type nested in Option must also be skipped:\n{stdout}"
  );
  assert!(
    !stdout.contains("FAIL contract_g") && !stdout.contains("FAIL contract_w"),
    "skipped functions must not be called (no spurious FAIL):\n{stdout}"
  );
  assert!(
    !stdout.contains("Cannot read properties of undefined"),
    "the function must never be called with undefined:\n{stdout}"
  );
  assert!(stdout.contains("0 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_contract_derived_effectful_fns_are_excluded() {
  if !has_node() {
    eprintln!("skipping contract-derived execution test: no node on PATH");
    return;
  }
  let dir = root("contract-effectful");
  write(
    &dir,
    "main.tg",
    "#[requires(n >= 0)]\n#[ensures(result >= 0)]\nexport fn f(n: Int) -> Int with Js = n + 1\n\n\
     #[requires(n >= 0)]\n#[ensures(result >= 0)]\nexport fn g(n: Int) -> Int with Async = n + 1\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "effectful contracted functions must be excluded, not fail, got:\n{stdout}\n{stderr}"
  );
  assert!(
    !stdout.contains("contract_f") && !stdout.contains("contract_g"),
    "Js/Async contracted functions must not get generated Node contract tests:\n{stdout}"
  );
  assert!(stdout.contains("0 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_prose_after_bare_example_tag_is_not_a_doctest() {
  if !has_node() {
    eprintln!("skipping prose-after-example test: no node on PATH");
    return;
  }
  // Regression: prose lines after a bare `@example` were captured
  // as a doctest body, so the generated test failed to compile and
  // broke the whole run. The inline and fenced forms on sibling
  // items must still run as doctests.
  let dir = root("doctest-prose");
  write(
    &dir,
    "main.tg",
    "/**\n * Adds two numbers.\n * @example\n * Here is how you call it:\n * just add the numbers together\n */\n\
     export fn add(a: Int, b: Int) -> Int = a + b\n\n\
     /** @example inspect(mul(2, 3), '6') */\n\
     export fn mul(a: Int, b: Int) -> Int = a * b\n\n\
     /**\n * Doubles.\n * @example\n * ```\n * inspect(double(21), '42')\n * ```\n */\n\
     export fn double(x: Int) -> Int = x * 2\n\n\
     #[test]\nfn adds() {\n  inspect(add(1, 2), '3')\n}\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "prose after a bare @example must not break the run, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok adds"), "{stdout}");
  assert!(
    stdout.contains("ok sumu_doctest_mul_0"),
    "the inline @example must still run as a doctest:\n{stdout}"
  );
  assert!(
    stdout.contains("ok sumu_doctest_double_0"),
    "the fenced @example must still run as a doctest:\n{stdout}"
  );
  assert!(
    !stdout.contains("sumu_doctest_add"),
    "no doctest may be generated from the prose:\n{stdout}"
  );
  assert!(stdout.contains("3 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_code_like_example_spellings_are_reported_as_named_skips() {
  if !has_node() {
    eprintln!("skipping doctest-spelling skip test: no node on PATH");
    return;
  }
  // S13/#71: three code-like `@example` spellings — a bare tag with
  // the code on the next line, an inline `==` expression, and an
  // inline call with trailing prose — were silently dropped from
  // the test output (neither run nor reported). Each must now
  // appear as a named skip with a reason, on both the text and
  // `--json` surfaces, without changing the pass/fail counts; the
  // fenced and inline-call forms on sibling items still run.
  let dir = root("doctest-skipped-spellings");
  write(
    &dir,
    "main.tg",
    "/**\n * @example\n * inspect(add(1, 2), '999')\n */\n\
     export fn add(a: Int, b: Int) -> Int = a + b\n\n\
     /** @example addEq(1, 2) == 999 */\n\
     export fn addEq(a: Int, b: Int) -> Int = a + b\n\n\
     /** @example inspect(addProse(1, 2), '999') — wrong on purpose */\n\
     export fn addProse(a: Int, b: Int) -> Int = a + b\n\n\
     /** @example inspect(mul(2, 3), '6') */\n\
     export fn mul(a: Int, b: Int) -> Int = a * b\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "skipped spellings must not fail the run, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("skip sumu_doctest_add_0: unfenced @example"),
    "the bare-tag next-line spelling must be a named skip:\n{stdout}"
  );
  assert!(
    stdout.contains("skip sumu_doctest_addEq_0: inline @example is not a call statement"),
    "the inline == spelling must be a named skip:\n{stdout}"
  );
  assert!(
    stdout.contains("skip sumu_doctest_addProse_0: inline @example does not parse"),
    "the inline trailing-prose spelling must be a named skip:\n{stdout}"
  );
  assert!(
    stdout.contains("ok sumu_doctest_mul_0"),
    "the inline-call example must still run:\n{stdout}"
  );
  assert!(stdout.contains("1 passed, 0 failed"), "{stdout}");

  let (status, stdout, stderr) = run_sumu(&dir, &[
    "test",
    dir.join("main.tg").to_str().unwrap(),
    "--json",
  ]);
  assert_eq!(
    status, 0,
    "skipped spellings must not fail the --json run, got:\n{stdout}\n{stderr}"
  );
  for name in [
    "sumu_doctest_add_0",
    "sumu_doctest_addEq_0",
    "sumu_doctest_addProse_0",
  ] {
    assert!(
      stdout.contains(&format!("{{\"name\":\"{name}\",\"status\":\"skipped\"")),
      "the --json report must carry a skipped entry for {name}:\n{stdout}"
    );
  }
  assert!(
    stdout.contains("\"name\":\"sumu_doctest_mul_0\",\"status\":\"passed\""),
    "the --json report must still run the inline-call example:\n{stdout}"
  );
  assert!(stdout.contains("\"passed\":1,\"failed\":0"), "{stdout}");
}

#[test]
fn test_caption_example_and_prose_then_fence() {
  if !has_node() {
    eprintln!("skipping caption/prose-then-fence test: no node on PATH");
    return;
  }
  // Regression: a caption after `@example` on the tag line itself
  // (`@example Usage: …`) was executed as a doctest body and broke
  // the whole run, and prose between a bare `@example` and its
  // fenced block silently dropped that example. The caption must
  // yield no doctest (other tests still run and count), and the
  // prose-then-fence example must run.
  let dir = root("doctest-caption-prose-fence");
  write(
    &dir,
    "main.tg",
    "/**\n * Adds two numbers.\n * @example Usage: add two numbers\n */\n\
     export fn add(a: Int, b: Int) -> Int = a + b\n\n\
     /**\n * Multiplies two numbers.\n * @example\n * Call it like this:\n * ```\n * inspect(mul(2, 3), '6')\n * ```\n */\n\
     export fn mul(a: Int, b: Int) -> Int = a * b\n\n\
     #[test]\nfn adds() {\n  inspect(add(1, 2), '3')\n}\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "a caption after @example must not break the run, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok adds"), "{stdout}");
  assert!(
    stdout.contains("ok sumu_doctest_mul_0"),
    "prose before a fence must not hide the fenced example:\n{stdout}"
  );
  assert!(
    !stdout.contains("sumu_doctest_add"),
    "no doctest may be generated from the caption prose:\n{stdout}"
  );
  assert!(stdout.contains("2 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_bare_word_example_caption_is_not_a_doctest_and_fence_still_found() {
  if !has_node() {
    eprintln!("skipping bare-word caption test: no node on PATH");
    return;
  }
  // Regression: a single-word caption (`@example Usage`) parses as a
  // bare path expression, so the parse-only gate emitted it as a
  // doctest whose unresolved name broke compilation of the whole
  // run. A bare-word caption must yield no doctest (a following
  // fence is still this tag's example), while multi-token inline
  // code on a sibling item still runs.
  let dir = root("doctest-bare-word-caption");
  write(
    &dir,
    "main.tg",
    "/**\n * Adds two numbers.\n * @example Usage\n * ```\n * inspect(add(1, 2), '3')\n * ```\n */\n\
     export fn add(a: Int, b: Int) -> Int = a + b\n\n\
     /** @example Usage */\n\
     export fn mul(a: Int, b: Int) -> Int = a * b\n\n\
     /** @example inspect(double(21), '42') */\n\
     export fn double(x: Int) -> Int = x * 2\n\n\
     #[test]\nfn adds() {\n  inspect(add(1, 2), '3')\n}\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "a bare-word caption must not break the run, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok adds"), "{stdout}");
  assert!(
    stdout.contains("ok sumu_doctest_add_0"),
    "the fence after the bare-word caption must still run:\n{stdout}"
  );
  assert!(
    stdout.contains("ok sumu_doctest_double_0"),
    "multi-token inline code must still run as a doctest:\n{stdout}"
  );
  assert!(
    !stdout.contains("sumu_doctest_mul"),
    "no doctest may be generated from the bare-word caption:\n{stdout}"
  );
  assert!(stdout.contains("3 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_hyphenated_and_arithmetic_example_captions_are_not_doctests() {
  if !has_node() {
    eprintln!("skipping hyphenated-caption test: no node on PATH");
    return;
  }
  // Regression: the bare-token gate excluded `-`, so
  // `@example read-only` parsed as the binary expression
  // `read - only` and was emitted as a doctest, breaking the
  // whole run; multi-token arithmetic prose (`Count - 1`) did
  // the same. A remainder is code only when its top-level form
  // contains a call, so both captions stay prose — and a fence
  // after the hyphenated caption is still this tag's example —
  // while a legitimate `inspect(...)` example still runs.
  let dir = root("doctest-hyphenated-caption");
  write(
    &dir,
    "main.tg",
    "/**\n * Adds two numbers.\n * @example read-only\n * ```\n * inspect(add(1, 2), '3')\n * ```\n */\n\
     export fn add(a: Int, b: Int) -> Int = a + b\n\n\
     /** @example Count - 1 */\n\
     export fn mul(a: Int, b: Int) -> Int = a * b\n\n\
     /** @example inspect(double(21), '42') */\n\
     export fn double(x: Int) -> Int = x * 2\n\n\
     #[test]\nfn adds() {\n  inspect(add(1, 2), '3')\n}\n",
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &dir.join("main.tg"));
  assert_eq!(
    status, 0,
    "hyphenated/arithmetic captions must not break the run, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok adds"), "{stdout}");
  assert!(
    stdout.contains("ok sumu_doctest_add_0"),
    "the fence after the hyphenated caption must still run:\n{stdout}"
  );
  assert!(
    stdout.contains("ok sumu_doctest_double_0"),
    "the inspect(...) example must still run as a doctest:\n{stdout}"
  );
  assert!(
    !stdout.contains("sumu_doctest_mul"),
    "no doctest may be generated from the arithmetic caption:\n{stdout}"
  );
  assert!(stdout.contains("3 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_snapshot_update_duplicate_snap_contents_rewrite_only_the_failing_site() {
  if !has_node() {
    eprintln!("skipping duplicate-snap test: no node on PATH");
    return;
  }
  let dir = root("snapshot-dup-contents");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() { inspect('same', file: 'a.snap')\n inspect('other', file: 'b.snap') }\n",
  );
  write(&dir, "a.snap", "same\n");
  write(&dir, "b.snap", "same\n");
  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(status, 0, "update must succeed:\n{stdout}\n{stderr}");
  assert_eq!(
    std::fs::read_to_string(dir.join("a.snap")).unwrap(),
    "same\n",
    "the passing snapshot must not be rewritten"
  );
  assert_eq!(
    std::fs::read_to_string(dir.join("b.snap")).unwrap(),
    "other\n",
    "the failing snapshot must be rewritten to its actual"
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(status, 0, "rerun must pass:\n{stdout}\n{stderr}");
}

#[test]
fn test_snapshot_update_inline_failing_site_not_stolen_by_file_site() {
  if !has_node() {
    eprintln!("skipping inline/file dup test: no node on PATH");
    return;
  }
  let dir = root("snapshot-inline-vs-file");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn t() { inspect('dup', file: 'x.snap')\n inspect('real', 'dup') }\n",
  );
  write(&dir, "x.snap", "dup\n");
  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(status, 0, "update must succeed:\n{stdout}\n{stderr}");
  assert_eq!(
    std::fs::read_to_string(dir.join("x.snap")).unwrap(),
    "dup\n",
    "the passing file snapshot must not be rewritten"
  );
  let updated = std::fs::read_to_string(&src).unwrap();
  assert!(
    updated.contains("inspect('real', 'real')"),
    "the failing inline literal must be rewritten:\n{updated}"
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(status, 0, "rerun must pass:\n{stdout}\n{stderr}");
}

#[test]
fn test_snapshot_update_lone_file_candidate_cannot_steal_helper_inline_failure() {
  if !has_node() {
    eprintln!("skipping helper-inline vs file snapshot test: no node on PATH");
    return;
  }
  // The failing `inspect` lives in helper `h`, whose inline sites
  // are not collected, so the payload (expected 'same', actual
  // 'new') has no collected inline candidate. The only site with
  // that expected is the unrelated passing `file:` site in `u`
  // (a.snap holds 'same'): as a lone `file:` candidate it must be
  // probed, not accepted by content alone. The probe rewrites it
  // to 'new', where it fails against its actual 'same', so no
  // snapshot is rewritten and the run must not report false ok.
  let dir = root("snapshot-helper-inline-vs-file");
  let src = dir.join("m.tg");
  let source = "fn h() { inspect('new', 'same') }\n\n\
       #[test]\nfn t() { h() }\n\n\
       #[test]\nfn u() { inspect('same', file: 'a.snap') }\n";
  write(&dir, "m.tg", source);
  write(&dir, "a.snap", "same\n");

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 1,
    "--update must not false-ok the uncollected helper failure, got:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("FAIL t:") && stdout.contains("1 passed, 1 failed"),
    "the helper failure must remain reported:\n{stdout}"
  );
  assert!(
    !stdout.contains("(snapshot updated)"),
    "nothing may be reported as updated:\n{stdout}"
  );
  assert_eq!(
    fs::read_to_string(dir.join("a.snap")).unwrap(),
    "same\n",
    "the passing file snapshot must not be rewritten"
  );
  assert_eq!(
    fs::read_to_string(&src).unwrap(),
    source,
    "the source (helper inline literal) must not be rewritten"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(
    status, 1,
    "rerun must still fail on the helper inline, got:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("FAIL t:"), "{stdout}");
}

#[test]
fn test_snapshot_update_cross_test_duplicate_snaps_rewrite_only_the_failing_test() {
  if !has_node() {
    eprintln!("skipping cross-test duplicate snap test: no node on PATH");
    return;
  }
  // `u` is declared (and runs) before `t`; both snapshots hold
  // 'old', `u` passes and `t` fails with actual 'new'. Probing
  // `u` first must not be swayed by `t`'s payload in the probe
  // run: only `t.snap` is rewritten.
  let dir = root("snapshot-dup-contents-cross-test");
  let src = dir.join("m.tg");
  write(
    &dir,
    "m.tg",
    "#[test]\nfn u() { inspect('old', file: 'u.snap') }\n\n\
     #[test]\nfn t() { inspect('new', file: 't.snap') }\n",
  );
  write(&dir, "u.snap", "old\n");
  write(&dir, "t.snap", "old\n");

  let (status, stdout, stderr) = run_sumu(&dir, &["test", src.to_str().unwrap(), "--update"]);
  assert_eq!(status, 0, "--update must succeed:\n{stdout}\n{stderr}");
  assert!(
    stdout.contains("ok t (snapshot updated)") && stdout.contains("ok u"),
    "only the failing test updates:\n{stdout}"
  );
  assert_eq!(
    fs::read_to_string(dir.join("u.snap")).unwrap(),
    "old\n",
    "the earlier passing snapshot must not be rewritten"
  );
  assert_eq!(
    fs::read_to_string(dir.join("t.snap")).unwrap(),
    "new\n",
    "the failing snapshot must be rewritten to its actual"
  );

  let (status, stdout, stderr) = run_sumu_test(&dir, &src);
  assert_eq!(status, 0, "rerun must pass:\n{stdout}\n{stderr}");
  assert!(stdout.contains("2 passed, 0 failed"), "{stdout}");
}

#[test]
fn test_property_failure_shrinks_counterexample() {
  if !has_node() {
    eprintln!("skipping shrink execution test: no node on PATH");
    return;
  }
  let dir = root("prop-shrink");
  // First failing generated case for `small` is 42; shrinking tries
  // smaller pool candidates and 10 is the first that still fails.
  // For `arrSmall` the first failing case is `[1, -1, 42]`; shrinking
  // keeps a still-failing length-3 array with smaller elements.
  write(
    &dir,
    "main.tg",
    "#[test]\nfn small(x: Int) -> Bool = x < 10\n\n\
     #[test]\nfn arrSmall(xs: Array<Int>) -> Bool = xs.length < 3\n",
  );
  let target = dir.join("main.tg");

  let (status, stdout, stderr) = run_sumu_test(&dir, &target);
  assert_eq!(
    status, 1,
    "failing properties must exit 1:\n{stdout}\n{stderr}"
  );
  assert!(
    stdout.contains("(counterexample: 10)"),
    "42 must shrink to the still-failing 10:\n{stdout}"
  );
  assert!(
    !stdout.contains("(counterexample: 42)"),
    "the unshrunk counterexample must not print:\n{stdout}"
  );
  assert!(
    stdout.contains("(counterexample: [0, 0, 0])"),
    "the array counterexample must shrink element-wise:\n{stdout}"
  );

  // The printed seed stays the original case's: replaying it reruns
  // case 42 and re-shrinks to the identical line.
  let seed_of = |text: &str| -> String {
    let at = text
      .find("(counterexample: 10)")
      .expect("small failure printed");
    let rest = &text[at ..];
    let at = rest.find("seed: ").expect("seed printed");
    rest[at + "seed: ".len() ..]
      .chars()
      .take_while(char::is_ascii_digit)
      .collect()
  };
  let fail_line = |text: &str| -> String {
    text
      .lines()
      .find(|line| line.starts_with("FAIL small"))
      .expect("FAIL line printed")
      .to_owned()
  };
  let printed_seed = seed_of(&stdout);
  let (status, replay, stderr) = run_sumu(&dir, &[
    "test",
    target.to_str().unwrap(),
    "--seed",
    &printed_seed,
    "--filter",
    "small",
  ]);
  assert_eq!(
    status, 1,
    "seed replay must fail identically:\n{replay}\n{stderr}"
  );
  assert_eq!(
    fail_line(&replay),
    fail_line(&stdout),
    "replaying the original seed must reproduce the shrunk line:\n{stdout}\n{replay}"
  );
}

#[test]
fn test_json_flag_emits_machine_readable_report() {
  if !has_node() {
    eprintln!("skipping --json execution test: no node on PATH");
    return;
  }
  let dir = root("json-report");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn good() {\n  inspect('a', 'a')\n}\n\n\
     #[test]\nfn bad() {\n  inspect('b', 'a')\n}\n\n\
     #[test]\nfn small(x: Int) -> Bool = x < 10\n\n\
     #[ensures(result >= 0)]\nexport fn neg(n: Int) -> Int = n - 1\n",
  );
  let target = dir.join("main.tg");

  let (status, stdout, stderr) = run_sumu(&dir, &["test", target.to_str().unwrap(), "--json"]);
  assert_eq!(status, 1, "failing suite must exit 1:\n{stdout}\n{stderr}");
  let report: serde_json::Value =
    serde_json::from_str(stdout.trim()).expect("--json stdout must parse as JSON");
  assert_eq!(report["passed"], 1, "{report}");
  assert_eq!(report["failed"], 3, "{report}");
  let tests = report["tests"].as_array().expect("tests array");
  let by_name = |name: &str| {
    tests
      .iter()
      .find(|test| test["name"] == name)
      .unwrap_or_else(|| panic!("{name} entry missing: {report}"))
      .clone()
  };
  assert_eq!(by_name("good")["status"], "passed");
  let bad = by_name("bad");
  assert_eq!(bad["status"], "failed");
  assert!(
    bad["message"]
      .as_str()
      .is_some_and(|message| message.contains("inspect failed")),
    "{bad}"
  );
  let small = by_name("small");
  assert_eq!(small["status"], "failed");
  assert_eq!(
    small["counterexample"], "10",
    "shrunk counterexample: {small}"
  );
  assert!(
    small["seed"].as_str().is_some_and(|seed| !seed.is_empty()),
    "seed must ride along as a decimal string: {small}"
  );
  let neg = by_name("contract_neg");
  assert_eq!(neg["status"], "failed");
  assert_eq!(neg["counterexample"], "0", "{neg}");
  assert!(
    neg["seed"].as_str().is_some_and(|seed| !seed.is_empty()),
    "{neg}"
  );
  // No human result lines leak into JSON mode.
  assert!(!stdout.contains("ok good"), "{stdout}");
  assert!(!stdout.contains(" passed, "), "{stdout}");
}

#[test]
fn test_json_noisy_test_stdout_is_single_json() {
  if !has_node() {
    eprintln!("skipping --json noisy execution test: no node on PATH");
    return;
  }
  let dir = root("json-noisy");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn noisy() with Js {\n  console.log('hello from test')\n}\n\n\
     #[test]\nfn quiet() {\n  inspect(1, '1')\n}\n",
  );
  let target = dir.join("main.tg");

  let (status, stdout, stderr) = run_sumu(&dir, &["test", target.to_str().unwrap(), "--json"]);
  assert_eq!(
    status, 0,
    "noisy passing suite must exit 0:\n{stdout}\n{stderr}"
  );
  // The whole stdout must parse as one JSON object: the test's own
  // console output must not precede or follow it.
  let report: serde_json::Value =
    serde_json::from_str(stdout.trim()).expect("--json stdout must parse as single JSON");
  assert_eq!(report["passed"], 2, "{report}");
  assert_eq!(report["failed"], 0, "{report}");
  let tests = report["tests"].as_array().expect("tests array");
  let by_name = |name: &str| {
    tests
      .iter()
      .find(|test| test["name"] == name)
      .unwrap_or_else(|| panic!("{name} entry missing: {report}"))
      .clone()
  };
  let noisy = by_name("noisy");
  assert_eq!(noisy["status"], "passed", "{noisy}");
  assert!(
    noisy["output"]
      .as_str()
      .is_some_and(|output| output.contains("hello from test")),
    "per-test console output rides in the report: {noisy}"
  );
  let quiet = by_name("quiet");
  assert_eq!(quiet["status"], "passed", "{quiet}");
  assert!(
    quiet.get("output").is_none(),
    "a silent test carries no output field: {quiet}"
  );
  assert!(
    !stdout.contains("\n{"),
    "exactly one JSON object:\n{stdout}"
  );
  let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_json_console_dir_and_table_stdout_is_single_json() {
  if !has_node() {
    eprintln!("skipping --json console.dir/table test: no node on PATH");
    return;
  }
  let dir = root("json-console-dir-table");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn noisyObjects() with Js {\n  console.dir({ a: 1 })\n  console.table([{ a: 1 }])\n}\n\n\
     #[test]\nfn quiet() {\n  inspect(1, '1')\n}\n",
  );
  let target = dir.join("main.tg");

  let (status, stdout, stderr) = run_sumu(&dir, &["test", target.to_str().unwrap(), "--json"]);
  assert_eq!(
    status, 0,
    "noisy passing suite must exit 0:\n{stdout}\n{stderr}"
  );
  // `console.dir`/`console.table` write straight to stdout in Node;
  // the whole stdout must still parse as one JSON object.
  let report: serde_json::Value =
    serde_json::from_str(stdout.trim()).expect("--json stdout must parse as single JSON");
  assert_eq!(report["passed"], 2, "{report}");
  assert_eq!(report["failed"], 0, "{report}");
  let tests = report["tests"].as_array().expect("tests array");
  let noisy = tests
    .iter()
    .find(|test| test["name"] == "noisyObjects")
    .unwrap_or_else(|| panic!("noisyObjects entry missing: {report}"));
  assert_eq!(noisy["status"], "passed", "{noisy}");
  let output = noisy["output"]
    .as_str()
    .unwrap_or_else(|| panic!("console.dir/table output must be captured: {noisy}"));
  assert!(
    output.contains('a') && output.contains('1'),
    "captured dir/table output rides in the report: {noisy}"
  );
  assert!(
    output.lines().count() >= 2,
    "dir and table each capture a line: {noisy}"
  );
  let _ = fs::remove_dir_all(&dir);
}

/// Smoke check against the usability-loop fixture, when present
/// (`.scratch/` is local-only and gitignored, so this skips instead
/// of failing on a checkout without it).
#[test]
fn test_fixture_if_present() {
  if !has_node() {
    eprintln!("skipping sumu test fixture test: no node on PATH");
    return;
  }
  let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
  let candidates = [
    env::var_os("TOGI_TEST_FIXTURE").map(PathBuf::from),
    Some(
      manifest_dir.join("../../.scratch/loops/usability-gaps/fixtures/10_derive_and_test/main.tg"),
    ),
  ];
  let Some(fixture) = candidates.into_iter().flatten().find(|path| path.is_file()) else {
    eprintln!("skipping sumu test fixture test: fixture not present");
    return;
  };
  let parent = fixture.parent().unwrap_or(&fixture).to_path_buf();
  let (status, stdout, stderr) = run_sumu_test(&parent, &fixture);
  assert_eq!(status, 0, "fixture tests failed: {stdout}\n{stderr}");
  assert!(stdout.contains("3 passed, 0 failed"), "{stdout}");
}

/// A6: a zero-parameter `-> Bool` test (and a doctest whose body
/// evaluates to `false`) fails the run instead of passing.
#[test]
fn test_zero_param_bool_false_and_doctest_false_fail() {
  if !has_node() {
    eprintln!("skipping A6 bool-false test: no node on PATH");
    return;
  }
  let dir = root("bool-false");
  write(
    &dir,
    "main.tg",
    "/**\n * @example\n * ```\n * add(1, 2) == 999\n * ```\n */\nexport fn add(a: Int, b: Int) -> Int = a + b\n\n\
     #[test]\nfn returnsFalse() -> Bool = false\n\n\
     #[test]\nfn returnsTrue() -> Bool = true\n",
  );
  let target = dir.join("main.tg");
  let (status, stdout, stderr) = run_sumu_test(&dir, &target);
  assert_eq!(
    status, 1,
    "false-returning tests must fail the run:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("FAIL returnsFalse"), "{stdout}");
  assert!(stdout.contains("FAIL sumu_doctest_add_0"), "{stdout}");
  assert!(stdout.contains("ok returnsTrue"), "{stdout}");
  assert!(stdout.contains("1 passed, 2 failed"), "{stdout}");
  let _ = fs::remove_dir_all(&dir);
}

/// A8: a failure scheduled with `setTimeout` that arrives after
/// the test body returns fails the run (and names the test).
#[test]
fn test_late_timer_failure_fails_run() {
  if !has_node() {
    eprintln!("skipping A8 late-timer test: no node on PATH");
    return;
  }
  let dir = root("late-timer");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn lateThrow() with Js {\n  setTimeout(() => panic('late failure'), 0)\n}\n\n\
     #[test]\nfn fine() {\n  inspect(1, '1')\n}\n",
  );
  let target = dir.join("main.tg");
  let (status, stdout, stderr) = run_sumu_test(&dir, &target);
  assert_eq!(
    status, 1,
    "the late timer failure must fail the run:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("FAIL lateThrow: late failure"), "{stdout}");
  assert!(stdout.contains("ok fine"), "{stdout}");
  assert!(stdout.contains("1 passed, 1 failed"), "{stdout}");
  let _ = fs::remove_dir_all(&dir);
}

/// A10: `--timeout` bounds a hanging test run in real time.
#[test]
fn test_timeout_kills_hanging_run() {
  if !has_node() {
    eprintln!("skipping A10 timeout test: no node on PATH");
    return;
  }
  let dir = root("timeout-hang");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn hangs() with Js {\n  while (true) {}\n}\n",
  );
  let target = dir.join("main.tg");
  let started = std::time::Instant::now();
  let (status, stdout, stderr) =
    run_sumu(&dir, &["test", target.to_str().unwrap(), "--timeout", "1"]);
  assert!(
    started.elapsed() < std::time::Duration::from_secs(30),
    "the timed-out run must return promptly, took {:?}",
    started.elapsed()
  );
  assert_ne!(status, 0, "a timed-out run must fail:\n{stdout}\n{stderr}");
  combined(&stdout, &stderr);
  let _ = fs::remove_dir_all(&dir);
}

/// A10: `--help` states the default time limit.
#[test]
fn test_help_states_default_timeout() {
  let output = Command::new(bin())
    .args(["test", "--help"])
    .output()
    .unwrap();
  let text = format!(
    "{}{}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(output.status.success(), "{text}");
  assert!(text.contains("--timeout"), "{text}");
  assert!(text.contains("default 120"), "{text}");
}

fn combined(stdout: &str, stderr: &str) -> String {
  let text = format!("{stdout}\n{stderr}");
  assert!(text.contains("timed out"), "{text}");
  text
}

/// P13: killing a timed-out run also kills children it started
/// (here a `sleep` inheriting stdout, which would otherwise hold
/// the captured pipe and block the host for its full duration).
#[cfg(unix)]
#[test]
fn test_timeout_kills_spawned_children() {
  if !has_node() {
    eprintln!("skipping P13 child-kill test: no node on PATH");
    return;
  }
  let dir = root("timeout-child");
  write(
    &dir,
    "main.tg",
    "import * as cp from 'node:child_process'\n\n\
     #[test]\nfn beats() with Js {\n  cp.spawn('sleep', ['20'], { stdio: 'inherit' })\n  while (true) {}\n}\n",
  );
  let target = dir.join("main.tg");
  let started = std::time::Instant::now();
  let (status, stdout, stderr) =
    run_sumu(&dir, &["test", target.to_str().unwrap(), "--timeout", "2"]);
  assert!(
    started.elapsed() < std::time::Duration::from_secs(15),
    "the run must end near its 2s timeout, not after the child's 20s: {:?}",
    started.elapsed()
  );
  assert_ne!(status, 0, "a timed-out run must fail:\n{stdout}\n{stderr}");
  combined(&stdout, &stderr);
  let _ = fs::remove_dir_all(&dir);
}

/// B1: printed output that mimics the old stdout side channel
/// cannot forge a snapshot update for an unrelated golden.
#[test]
fn test_printed_snapshot_payload_cannot_forge_update() {
  if !has_node() {
    eprintln!("skipping B1 forge test: no node on PATH");
    return;
  }
  let dir = root("snapshot-forge");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn aGolden() {\n  inspect(1 + 1, file: 'golden.snap')\n}\n\n\
     #[test]\nfn bData() {\n  let data = 'x\\n__sumu_snapshot_actual__ \\{\"name\":\"zz\",\"expected\":\"__sumu_snapshot_0__\",\"actual\":\"PWNED\"\\}'\n  inspect(data, 'old')\n}\n",
  );
  write(&dir, "golden.snap", "2\n");
  let target = dir.join("main.tg");
  let (status, stdout, stderr) = run_sumu(&dir, &["test", target.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 0,
    "its own inline snapshot may update, the golden must not:\n{stdout}\n{stderr}"
  );
  assert_eq!(
    fs::read_to_string(dir.join("golden.snap")).unwrap(),
    "2\n",
    "the passing golden must be untouched by forged printed payloads"
  );
  assert!(stdout.contains("ok aGolden"), "{stdout}");
  assert!(stdout.contains("ok bData (snapshot updated)"), "{stdout}");
  assert!(stdout.contains("2 passed, 0 failed"), "{stdout}");
  let _ = fs::remove_dir_all(&dir);
}

/// B3: a source edited while the suite ran is reported as changed
/// since it was read, and the edit survives `--update`.
#[test]
fn test_update_refuses_source_changed_since_read() {
  if !has_node() {
    eprintln!("skipping B3 changed-since-read test: no node on PATH");
    return;
  }
  let dir = root("snapshot-toctou");
  write(
    &dir,
    "main.tg",
    "import * as fs from 'node:fs'\n\n\
     #[test]\nfn edits() with Js {\n  fs.appendFileSync('main.tg', '\\n// appended during test\\n')\n  inspect(1, '')\n}\n",
  );
  let target = dir.join("main.tg");
  let (status, stdout, stderr) = run_sumu(&dir, &["test", target.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 2,
    "a changed source must be refused:\n{stdout}\n{stderr}"
  );
  let text = format!("{stdout}\n{stderr}");
  assert!(text.contains("changed since it was read"), "{text}");
  let after = fs::read_to_string(&target).unwrap();
  assert!(
    after.contains("// appended during test"),
    "the concurrent edit must survive:\n{after}"
  );
  let _ = fs::remove_dir_all(&dir);
}

/// B4: `--update` never writes a `file:` snapshot through a
/// symlink that leaves the package.
#[cfg(unix)]
#[test]
fn test_update_refuses_snapshot_symlink_leaving_package() {
  if !has_node() {
    eprintln!("skipping B4 symlink test: no node on PATH");
    return;
  }
  let dir = root("snapshot-symlink");
  let victim = env::temp_dir().join(format!(
    "togi-cli-test-symlink-victim-{}",
    std::process::id()
  ));
  fs::write(&victim, "PRECIOUS\n").unwrap();
  std::os::unix::fs::symlink(&victim, dir.join("link.snap")).unwrap();
  write(
    &dir,
    "main.tg",
    "#[test]\nfn g() {\n  inspect(42, file: 'link.snap')\n}\n",
  );
  let target = dir.join("main.tg");
  let (status, stdout, stderr) = run_sumu(&dir, &["test", target.to_str().unwrap(), "--update"]);
  assert_ne!(
    status, 0,
    "writing through an escaping symlink must fail:\n{stdout}\n{stderr}"
  );
  assert_eq!(
    fs::read_to_string(&victim).unwrap(),
    "PRECIOUS\n",
    "the symlink target outside the package must be untouched"
  );
  let _ = fs::remove_file(&victim);
  let _ = fs::remove_dir_all(&dir);
}

/// B5: a golden containing control characters (ANSI escapes) is
/// written by `--update` and then actually passes.
#[test]
fn test_control_char_golden_update_then_passes() {
  if !has_node() {
    eprintln!("skipping B5 control-char golden test: no node on PATH");
    return;
  }
  let dir = root("snapshot-control");
  write(
    &dir,
    "main.tg",
    "#[test]\nfn ansiGolden() {\n  inspect('\\u{1b}[31mred\\u{1b}[0m', file: 'ansi.snap')\n}\n",
  );
  let target = dir.join("main.tg");
  let (status, stdout, stderr) = run_sumu(&dir, &["test", target.to_str().unwrap(), "--update"]);
  assert_eq!(
    status, 0,
    "--update of the ANSI golden must succeed:\n{stdout}\n{stderr}"
  );
  let snap = fs::read(dir.join("ansi.snap")).unwrap();
  assert!(
    snap.contains(&0x1b),
    "the snapshot must hold the raw escape bytes: {snap:?}"
  );
  let (status, stdout, stderr) = run_sumu_test(&dir, &target);
  assert_eq!(
    status, 0,
    "the updated ANSI golden must pass on rerun:\n{stdout}\n{stderr}"
  );
  assert!(stdout.contains("ok ansiGolden"), "{stdout}");
  let _ = fs::remove_dir_all(&dir);
}
