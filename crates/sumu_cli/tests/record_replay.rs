//! `sumu run --record/--replay <trace> <file>` (ADR-0007, row
//! 7.15): recording wraps the live `std` handlers and appends one
//! JSONL entry per intercepted `Random`/`Clock`/`Net`/`Task.sleep` call;
//! replaying answers from the trace alone and reproduces stdout
//! byte-identically. Divergence (wrong call, exhausted trace,
//! unconsumed entries) fails loudly instead of fabricating values.

use std::{
  env,
  fs,
  io::{BufRead as _, BufReader},
  path::{Path, PathBuf},
  process::{Child, Command, Stdio},
  time::{SystemTime, UNIX_EPOCH},
};

fn bin() -> PathBuf {
  PathBuf::from(env!("CARGO_BIN_EXE_sumu"))
}

fn root(name: &str) -> PathBuf {
  let dir = env::temp_dir().join(format!(
    "togi-record-replay-test-{name}-{}",
    std::process::id()
  ));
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

#[test]
fn record_then_replay_reproduces_stdout_byte_identically() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("basic");
  write(&dir, "m.tg", "console.log(randomInt(0, 100))\n");
  let trace = dir.join("trace.jsonl");
  let trace_text = trace.to_string_lossy().into_owned();
  let prog = dir.join("m.tg");
  let prog_text = prog.to_string_lossy().into_owned();

  let (status, stdout, stderr) = run_sumu(&dir, &["run", "--record", &trace_text, &prog_text]);
  assert_eq!(status, 0, "recording run failed:\n{stdout}\n{stderr}");
  assert!(!stdout.trim().is_empty(), "recorded run printed nothing");
  let recorded = fs::read_to_string(&trace).expect("trace file was written");
  assert!(
    recorded.contains("randomInt") && recorded.contains("\"effect\":\"Random\""),
    "trace does not list the recorded call:\n{recorded}"
  );
  assert!(
    recorded.contains("\"args\":[0,100]"),
    "trace entry lacks the call args:\n{recorded}"
  );

  let (status, replay_stdout, stderr) =
    run_sumu(&dir, &["run", "--replay", &trace_text, &prog_text]);
  assert_eq!(status, 0, "replay run failed:\n{replay_stdout}\n{stderr}");
  assert_eq!(
    replay_stdout, stdout,
    "replay stdout differs from the recorded run"
  );
}

#[test]
fn record_replay_covers_clock_and_task_sleep_in_order() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("clock-task");
  write(
    &dir,
    "m.tg",
    "export fn main2() -> () with Task + Random + Clock + Async + Js {\n\
     \x20 sleep(10).await\n\
     \x20 console.log(randomInt(0, 100))\n\
     \x20 console.log(now() > 0)\n\
     \x20 let xs = allMap([1, 2, 3], x => randomInt(0, x)).await\n\
     \x20 console.log(xs.length)\n\
     }\n\
     main2().await\n",
  );
  let trace = dir.join("trace.jsonl");
  let trace_text = trace.to_string_lossy().into_owned();
  let prog = dir.join("m.tg");
  let prog_text = prog.to_string_lossy().into_owned();

  let (status, stdout, stderr) = run_sumu(&dir, &["run", "--record", &trace_text, &prog_text]);
  assert_eq!(status, 0, "recording run failed:\n{stdout}\n{stderr}");
  let recorded = fs::read_to_string(&trace).expect("trace file was written");
  let lines: Vec<&str> = recorded
    .lines()
    .filter(|line| !line.trim().is_empty())
    .collect();
  assert_eq!(lines.len(), 6, "expected 6 recorded calls:\n{recorded}");
  assert!(
    lines[0].contains("\"effect\":\"Task\""),
    "first call is Task.sleep:\n{recorded}"
  );
  assert!(
    lines[2].contains("\"effect\":\"Clock\""),
    "third call is Clock.now:\n{recorded}"
  );

  let (status, replay_stdout, stderr) =
    run_sumu(&dir, &["run", "--replay", &trace_text, &prog_text]);
  assert_eq!(status, 0, "replay run failed:\n{replay_stdout}\n{stderr}");
  assert_eq!(
    replay_stdout, stdout,
    "replay stdout differs from the recorded run"
  );
}

#[test]
fn concurrent_tasks_overlap_and_replay_in_the_recorded_order() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("concurrent");
  write(
    &dir,
    "m.tg",
    "fn nap(ms: Int) -> Int with Task + Random + Async + Js {\n\
       sleep(ms).await\n\
       console.log('woke {ms}')\n\
       randomInt(0, 1000000)\n\
     }\n\
     spawn(() => nap(80).await)\n\
     let wall = performance.now()\n\
     let pair = all([() => nap(50).await, () => nap(50).await]).await\n\
     console.error(performance.now() - wall)\n\
     console.log(pair[0], pair[1])\n\
     console.log(race([() => nap(30).await, () => nap(5).await]).await)\n\
     console.log(allMap([20, 1], nap).await.length)\n",
  );
  let trace = dir.join("trace.jsonl");
  let trace_text = trace.to_string_lossy().into_owned();
  let prog_text = dir.join("m.tg").to_string_lossy().into_owned();

  // A loaded machine can delay a timer past the bound, so a slow run
  // is recorded again; tasks run one after another never pass.
  let mut stdout = String::new();
  let mut took = f64::INFINITY;
  for _ in 0 .. 3 {
    let (status, recorded_stdout, stderr) =
      run_sumu(&dir, &["run", "--record", &trace_text, &prog_text]);
    assert_eq!(
      status, 0,
      "recording run failed:\n{recorded_stdout}\n{stderr}"
    );
    stdout = recorded_stdout;
    took = stderr.trim().parse().expect("the elapsed time of `all`");
    if took < 90.0 {
      break;
    }
  }
  assert!(
    (45.0 .. 90.0).contains(&took),
    "two 50 ms tasks must overlap, took {took} ms"
  );

  let (status, replay_stdout, stderr) =
    run_sumu(&dir, &["run", "--replay", &trace_text, &prog_text]);
  assert_eq!(status, 0, "replay run failed:\n{replay_stdout}\n{stderr}");
  assert_eq!(
    replay_stdout, stdout,
    "replay stdout differs from the recorded run"
  );
}

#[test]
fn failed_spawned_task_is_an_unhandled_rejection() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("spawn-failure");
  write(
    &dir,
    "m.tg",
    "spawn(() => { sleep(5).await\n  panic('lost task') })\nconsole.log('main done')\n",
  );
  let trace_text = dir.join("trace.jsonl").to_string_lossy().into_owned();
  let prog_text = dir.join("m.tg").to_string_lossy().into_owned();
  let (status, stdout, stderr) = run_sumu(&dir, &["run", "--record", &trace_text, &prog_text]);
  assert_eq!(status, 1, "got:\n{stdout}\n{stderr}");
  assert_eq!(stdout, "main done\n");
  assert!(stderr.contains("lost task"), "got:\n{stderr}");
}

#[test]
fn replay_of_a_sleep_whose_turn_never_comes_fails_loudly() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("stuck-sleep");
  write(
    &dir,
    "m.tg",
    "console.log(randomInt(0, 100))\nsleep(1).await\n",
  );
  let trace_text = dir.join("trace.jsonl").to_string_lossy().into_owned();
  let prog_text = dir.join("m.tg").to_string_lossy().into_owned();
  let (status, _stdout, stderr) = run_sumu(&dir, &["run", "--record", &trace_text, &prog_text]);
  assert_eq!(status, 0, "recording run failed:\n{stderr}");
  write(&dir, "other.tg", "sleep(1).await\n");
  let other_text = dir.join("other.tg").to_string_lossy().into_owned();
  let (status, _stdout, stderr) = run_sumu(&dir, &["run", "--replay", &trace_text, &other_text]);
  assert_eq!(status, 1, "got:\n{stderr}");
  assert!(
    stderr.contains("replay divergence") && stderr.contains("waiting for Task.sleep([1])"),
    "got:\n{stderr}"
  );
}

#[test]
fn replay_divergence_and_leftover_entries_fail_loudly() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("divergence");
  write(
    &dir,
    "m.tg",
    "console.log(randomInt(0, 100))\nconsole.log(randomInt(0, 100))\n",
  );
  let trace = dir.join("trace.jsonl");
  let trace_text = trace.to_string_lossy().into_owned();
  let prog = dir.join("m.tg");
  let prog_text = prog.to_string_lossy().into_owned();
  let (status, _stdout, stderr) = run_sumu(&dir, &["run", "--record", &trace_text, &prog_text]);
  assert_eq!(status, 0, "recording run failed:\n{stderr}");

  // A program calling with different arguments than recorded.
  write(&dir, "other.tg", "console.log(randomInt(0, 999))\n");
  let other = dir.join("other.tg");
  let other_text = other.to_string_lossy().into_owned();
  let (status, _stdout, stderr) = run_sumu(&dir, &["run", "--replay", &trace_text, &other_text]);
  assert_ne!(status, 0, "divergent replay unexpectedly passed");
  assert!(
    stderr.contains("replay divergence"),
    "divergent replay must name the divergence, got:\n{stderr}"
  );

  // A program consuming fewer calls than recorded.
  write(&dir, "short.tg", "console.log(randomInt(0, 100))\n");
  let short = dir.join("short.tg");
  let short_text = short.to_string_lossy().into_owned();
  let (status, _stdout, stderr) = run_sumu(&dir, &["run", "--replay", &trace_text, &short_text]);
  assert_ne!(
    status, 0,
    "replay with leftover entries unexpectedly passed"
  );
  assert!(
    stderr.contains("replay divergence") && stderr.contains("unconsumed"),
    "leftover replay must report unconsumed entries, got:\n{stderr}"
  );
}

/// The `result` values of the trace's `Clock.now` entries, in order.
fn now_results(recorded: &str) -> Vec<i64> {
  recorded
    .lines()
    .filter(|line| line.contains("\"op\":\"now\""))
    .map(|line| {
      let start = line.find("\"result\":").expect("now entry has a result") + "\"result\":".len();
      let text = line[start ..].trim_end_matches('}');
      text.parse::<i64>().expect("now result is an integer")
    })
    .collect()
}

#[test]
fn record_mode_reads_the_wall_clock() {
  // `now()` moves with real time, also while no task sleeps: the loop
  // below would never end on a clock that only `sleep` advances.
  if !has_node() {
    eprintln!("skipping record/replay wall-clock test: no node on PATH");
    return;
  }
  let dir = root("wall-clock");
  write(
    &dir,
    "m.tg",
    "let start = now()\n\
     while now() - start < 5 {}\n\
     let slept = now()\n\
     sleep(50).await\n\
     console.log(now() - slept >= 45)\n",
  );
  let trace = dir.join("trace.jsonl");
  let trace_text = trace.to_string_lossy().into_owned();
  let prog_text = dir.join("m.tg").to_string_lossy().into_owned();
  let wall_millis = || {
    i64::try_from(
      SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("wall clock after epoch")
        .as_millis(),
    )
    .expect("wall millis fit in i64")
  };

  let window_start = wall_millis();
  let (status, stdout, stderr) = run_sumu(&dir, &["run", "--record", &trace_text, &prog_text]);
  let window_end = wall_millis();
  assert_eq!(status, 0, "recording run failed:\n{stdout}\n{stderr}");
  assert_eq!(stdout, "true\n");
  let recorded = fs::read_to_string(&trace).expect("trace file was written");
  let results = now_results(&recorded);
  assert!(
    results
      .iter()
      .all(|now| (window_start - 1 ..= window_end + 1).contains(now)),
    "every recorded now() must be the wall clock in [{window_start}, {window_end}]:\n{recorded}"
  );

  let (status, replay_stdout, stderr) =
    run_sumu(&dir, &["run", "--replay", &trace_text, &prog_text]);
  assert_eq!(status, 0, "replay run failed:\n{replay_stdout}\n{stderr}");
  assert_eq!(replay_stdout, stdout);
}

/// A `node:http` server answering `body of <path>`, killed on drop.
struct Server {
  child: Child,
  base: String,
}

impl Server {
  fn start() -> Self {
    let mut child = Command::new("node")
      .args([
        "-e",
        "const server = require('node:http').createServer((request, response) => {\n\
           response.end('body of ' + request.url);\n\
         });\n\
         server.listen(0, '127.0.0.1', () => console.log(server.address().port));",
      ])
      .stdout(Stdio::piped())
      .spawn()
      .unwrap();
    let mut port = String::new();
    BufReader::new(child.stdout.take().unwrap())
      .read_line(&mut port)
      .unwrap();
    Self {
      child,
      base: format!("http://127.0.0.1:{}", port.trim()),
    }
  }
}

impl Drop for Server {
  fn drop(&mut self) {
    let _ = self.child.kill();
    let _ = self.child.wait();
  }
}

#[test]
fn fetch_bodies_and_failures_replay_without_the_network() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("fetch");
  let server = Server::start();
  // Nothing may connect to port 1, so this fetch fails at once.
  write(
    &dir,
    "m.tg",
    &format!(
      "fn load(url: String) -> String with Net + Async + Js =\n\
         match fetch(url).await.try {{\n\
           Ok(body) => body\n\
           Err(error) => 'failed: {{error}}'\n\
         }}\n\
       console.log(load('{base}/one').await)\n\
       console.log(load('http://127.0.0.1:1/').await)\n\
       console.log(allMap(['{base}/two', '{base}/three'], load).await.join(', '))\n",
      base = server.base
    ),
  );
  let trace = dir.join("trace.jsonl");
  let trace_text = trace.to_string_lossy().into_owned();
  let prog_text = dir.join("m.tg").to_string_lossy().into_owned();
  let (status, stdout, stderr) = run_sumu(&dir, &["run", "--record", &trace_text, &prog_text]);
  assert_eq!(status, 0, "recording run failed:\n{stdout}\n{stderr}");
  assert_eq!(
    stdout,
    "body of /one\nfailed: TypeError: fetch failed\nbody of /two, body of /three\n"
  );
  let recorded = fs::read_to_string(&trace).expect("trace file was written");
  assert!(
    recorded.contains("\"op\":\"fetch\",\"result\":\"body of /one\"")
      && recorded.contains("\"error\":{\"message\":\"fetch failed\",\"name\":\"TypeError\"}"),
    "{recorded}"
  );

  drop(server);
  let (status, replay_stdout, stderr) =
    run_sumu(&dir, &["run", "--replay", &trace_text, &prog_text]);
  assert_eq!(status, 0, "replay run failed:\n{replay_stdout}\n{stderr}");
  assert_eq!(replay_stdout, stdout);
}

#[test]
fn a_caught_divergence_still_fails_the_replay() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("caught-divergence");
  write(&dir, "trace.jsonl", "");
  let trace_text = dir.join("trace.jsonl").to_string_lossy().into_owned();
  let prog_text = dir.join("m.tg").to_string_lossy().into_owned();
  // Top-level `fetch` is the JavaScript global, so `Net` needs a row.
  let program = "fn main() with Net + Async + Js {\n\
       match fetch('http://127.0.0.1:1/').await.try {\n\
         Ok(body) => console.log(body)\n\
         Err(_) => console.log('offline')\n\
       }\n\
     }\n\
     main().await\n";
  write(&dir, "m.tg", program);
  let (status, stdout, stderr) = run_sumu(&dir, &["run", "--replay", &trace_text, &prog_text]);
  assert_eq!(status, 1, "got:\n{stdout}\n{stderr}");
  assert!(stderr.contains("replay divergence"), "got:\n{stderr}");
}

#[test]
fn a_race_settles_with_the_first_task_and_ignores_later_failures() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("race");
  write(
    &dir,
    "m.tg",
    "fn after(ms: Int, fails: Bool) -> Int with Task + Async {\n\
       sleep(ms).await\n\
       if fails { panic('failed after {ms}') }\n\
       ms\n\
     }\n\
     fn first(fast: Bool, slow: Bool) -> String with Task + Async + Js =\n\
       match race([() => after(30, slow).await, () => after(1, fast).await]).await.try {\n\
         Ok(ms) => 'done after {ms}'\n\
         Err(error) => '{error}'\n\
       }\n\
     console.log(first(false, true).await)\n\
     console.log(first(true, false).await)\n",
  );
  let trace_text = dir.join("trace.jsonl").to_string_lossy().into_owned();
  let prog_text = dir.join("m.tg").to_string_lossy().into_owned();
  for mode in ["--record", "--replay"] {
    let (status, stdout, stderr) = run_sumu(&dir, &["run", mode, &trace_text, &prog_text]);
    assert_eq!(status, 0, "{mode}, got:\n{stdout}\n{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{mode}, got:\n{stdout}");
    assert_eq!(lines[0], "done after 1", "{mode}");
    assert!(
      lines[1].contains("failed after 1"),
      "{mode}, got:\n{stdout}"
    );
  }
}

#[test]
fn the_test_runner_race_settles_by_the_same_rule() {
  if !has_node() {
    eprintln!("skipping std-effect test-runner test: no node on PATH");
    return;
  }
  let dir = root("std-task-race");
  write(
    &dir,
    "race.tg",
    "fn after(ms: Int, fails: Bool) -> Int with Task + Async {\n\
       sleep(ms).await\n\
       if fails { panic('failed after {ms}') }\n\
       ms\n\
     }\n\n\
     #[test]\n\
     fn lateFailure() with Task + Async {\n\
       inspect(race([() => after(1, false).await, () => after(2, true).await]).await, '1')\n\
     }\n\n\
     #[test]\n\
     fn earlyFailure() with Task + Async {\n\
       let _ = race([() => after(1, true).await, () => after(2, false).await]).await\n\
     }\n",
  );
  let (status, stdout, stderr) = run_sumu(&dir, &["test", "race.tg"]);
  assert_eq!(status, 1, "got:\n{stdout}\n{stderr}");
  assert!(
    stdout.contains("ok lateFailure") && stdout.contains("1 passed"),
    "{stdout}"
  );
  assert!(
    stdout.contains("failed after 1") && !stdout.contains("failed after 2"),
    "{stdout}"
  );
}

#[test]
fn a_replayed_result_of_the_wrong_type_is_refused_before_the_program_runs() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("wrong-type");
  write(
    &dir,
    "m.tg",
    "console.log('started')\nconsole.log(randomInt(0, 2))\n",
  );
  let trace_text = dir.join("trace.jsonl").to_string_lossy().into_owned();
  let prog_text = dir.join("m.tg").to_string_lossy().into_owned();
  let replay = |line: &str| {
    write(&dir, "trace.jsonl", line);
    run_sumu(&dir, &["run", "--replay", &trace_text, &prog_text])
  };
  let (status, stdout, stderr) =
    replay(r#"{"args":[0,2],"effect":"Random","op":"randomInt","result":2}"#);
  assert_eq!((status, stdout.as_str()), (0, "started\n2\n"), "{stderr}");
  for line in [
    r#"{"args":[0,2],"effect":"Random","op":"randomInt","result":"__proto__"}"#,
    r#"{"args":[0,2],"effect":"Random","op":"randomInt","result":3}"#,
    r#"{"args":[0,2],"effect":"Random","op":"randomInt","result":0.5}"#,
    r#"{"args":[],"effect":"Clock","op":"now","result":"1"}"#,
    r#"{"args":[1],"effect":"Task","op":"sleep","result":0}"#,
    r#"{"args":["u"],"effect":"Net","op":"fetch","result":null}"#,
    r#"{"args":[],"effect":"Clock","op":"now","error":{"message":"m","name":"Error"}}"#,
  ] {
    let (status, stdout, stderr) = replay(line);
    assert_eq!(status, 1, "{line}, got:\n{stdout}\n{stderr}");
    assert_eq!(stdout, "", "{line} must stop the program from starting");
    assert!(
      stderr.contains("invalid trace line 1"),
      "{line}, got:\n{stderr}"
    );
  }
}

#[test]
fn replay_of_missing_trace_is_a_usage_error() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("missing");
  write(&dir, "m.tg", "console.log(randomInt(0, 100))\n");
  let prog = dir.join("m.tg");
  let prog_text = prog.to_string_lossy().into_owned();
  let trace = dir.join("absent.jsonl");
  let trace_text = trace.to_string_lossy().into_owned();
  let (status, _stdout, stderr) = run_sumu(&dir, &["run", "--replay", &trace_text, &prog_text]);
  assert_eq!(
    status, 2,
    "missing trace must be a usage error, got:\n{stderr}"
  );
  assert!(
    stderr.contains("no such file"),
    "stderr must name the problem:\n{stderr}"
  );
}

#[test]
fn record_refuses_an_existing_file_that_is_not_a_trace() {
  let dir = root("record-target");
  let source = "console.log(randomInt(0, 100))\n";
  write(&dir, "m.tg", source);
  write(&dir, "empty.tg", "");
  write(&dir, "notes.txt", "KEEP\n");
  write(&dir, "data.json", "{\"effect\":\"Random\"}\n");
  for (target, text) in [
    ("m.tg", source),
    ("empty.tg", ""),
    ("notes.txt", "KEEP\n"),
    ("data.json", "{\"effect\":\"Random\"}\n"),
  ] {
    let (status, stdout, stderr) = run_sumu(&dir, &["run", "--record", target, "m.tg"]);
    assert_eq!(status, 2, "{target}: {stdout}\n{stderr}");
    assert!(stderr.contains("cannot record trace"), "{stderr}");
    assert_eq!(fs::read_to_string(dir.join(target)).unwrap(), text);
  }
}

#[test]
fn record_replaces_an_earlier_trace() {
  if !has_node() {
    eprintln!("skipping record/replay test: no node on PATH");
    return;
  }
  let dir = root("record-again");
  write(&dir, "m.tg", "console.log(randomInt(0, 100))\n");
  // An empty trace is what a run that made no calls leaves.
  write(&dir, "t.jsonl", "");
  for _ in 0 .. 2 {
    let (status, stdout, stderr) = run_sumu(&dir, &["run", "--record", "t.jsonl", "m.tg"]);
    assert_eq!(status, 0, "{stdout}\n{stderr}");
    let trace = fs::read_to_string(dir.join("t.jsonl")).unwrap();
    assert_eq!(trace.lines().count(), 1, "{trace}");
  }
}
