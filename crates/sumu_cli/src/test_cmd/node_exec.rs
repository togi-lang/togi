use std::{
  io::{Read as _, Write as _},
  path::Path,
  process::{Command as ProcessCommand, ExitCode, Stdio},
  time::{Duration, Instant},
};

/// The outcome of one captured node run, optionally bounded by a
/// timeout (see [`run_node_captured_timeout`]).
pub struct CapturedNodeRun {
  pub code: ExitCode,
  pub stdout: String,
  pub stderr: String,
  /// Whether the run was killed because its deadline passed (the
  /// suite therefore did not pass).
  pub timed_out: bool,
}

/// Runs node capturing stdout/stderr (the `--update` path needs the
/// failure text before printing anything).
pub fn run_node_captured(path: &Path) -> (ExitCode, String, String) {
  let run = run_node_captured_timeout(path, None);
  (run.code, run.stdout, run.stderr)
}

/// Runs node capturing stdout/stderr, killing the process once
/// `timeout` elapses (when given). Stdout/stderr are drained on
/// reader threads so a process filling a pipe cannot deadlock the
/// polling loop; after a kill the readers finish at pipe close.
pub fn run_node_captured_timeout(path: &Path, timeout: Option<Duration>) -> CapturedNodeRun {
  let mut child = match ProcessCommand::new("node")
    .arg(path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
  {
    Ok(child) => child,
    Err(error) => {
      togi_cli::report::print_error("cannot run node".to_owned(), error);
      return CapturedNodeRun {
        code: ExitCode::from(2),
        stdout: String::new(),
        stderr: String::new(),
        timed_out: false,
      };
    },
  };
  let mut stdout_handle = child.stdout.take().map(|mut pipe| {
    std::thread::spawn(move || {
      let mut buf = Vec::new();
      let _ = pipe.read_to_end(&mut buf);
      buf
    })
  });
  let mut stderr_handle = child.stderr.take().map(|mut pipe| {
    std::thread::spawn(move || {
      let mut buf = Vec::new();
      let _ = pipe.read_to_end(&mut buf);
      buf
    })
  });
  let deadline = timeout.map(|limit| Instant::now() + limit);
  let mut timed_out = false;
  let status = loop {
    match child.try_wait() {
      Ok(Some(status)) => break Some(status),
      Ok(None) => {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
          timed_out = true;
          let _ = child.kill();
          break child.wait().ok();
        }
        std::thread::sleep(Duration::from_millis(10));
      },
      Err(_) => {
        let _ = child.kill();
        break child.wait().ok();
      },
    }
  };
  let stdout = stdout_handle
    .take()
    .and_then(|handle| handle.join().ok())
    .unwrap_or_default();
  let stderr = stderr_handle
    .take()
    .and_then(|handle| handle.join().ok())
    .unwrap_or_default();
  let code = if timed_out {
    ExitCode::FAILURE
  } else {
    match status.and_then(|status| status.code()) {
      Some(code) if (0 ..= 255).contains(&code) =>
        ExitCode::from(u8::try_from(code).unwrap_or(u8::MAX)),
      Some(code) => {
        togi_cli::report::print_message(&format!("node exited with code {code}"));
        ExitCode::FAILURE
      },
      None => {
        togi_cli::report::print_message("node was terminated by a signal");
        ExitCode::FAILURE
      },
    }
  };
  CapturedNodeRun {
    code,
    stdout: String::from_utf8_lossy(&stdout).into_owned(),
    stderr: String::from_utf8_lossy(&stderr).into_owned(),
    timed_out,
  }
}

/// Parses a runner summary line `<n> passed, <m> failed`.
pub fn parse_summary(line: &str) -> Option<(usize, usize)> {
  let (passed, failed) = line.trim().split_once(" passed, ")?;
  let failed = failed.strip_suffix(" failed")?;
  Some((passed.parse().ok()?, failed.parse().ok()?))
}

/// Whether captured stdout holds the human summary line.
pub(super) fn has_summary(stdout: &str) -> bool {
  stdout.lines().any(|line| parse_summary(line).is_some())
}

/// Whether captured stdout's last non-empty line is the JSON report
/// object (`{"tests":…,"passed":…,"failed":…}`).
pub(super) fn has_json_report(stdout: &str) -> bool {
  let Some(line) = stdout.lines().rev().find(|line| !line.trim().is_empty()) else {
    return false;
  };
  serde_json::from_str::<serde_json::Value>(line).is_ok_and(|value| {
    value.get("tests").is_some()
      && value
        .get("passed")
        .is_some_and(serde_json::Value::is_number)
      && value
        .get("failed")
        .is_some_and(serde_json::Value::is_number)
  })
}

/// The test or module named by the runner's premature-exit marker
/// on stderr, if present.
pub(super) fn premature_exit_during(stderr: &str) -> Option<&str> {
  stderr.lines().find_map(|line| {
    line
      .strip_prefix("sumu: test runner exited prematurely during ")
      .and_then(|rest| rest.strip_suffix(" (no completion summary)"))
  })
}

/// Reports a runner run that ended without its completion summary
/// (a test or module called `process.exit`, say) and returns the
/// failure exit code: such a run never counts as passing, whatever
/// code the child exited with.
pub(super) fn report_missing_summary(stderr: &str, json: bool) -> ExitCode {
  let what = if json {
    "JSON report"
  } else {
    "completion summary"
  };
  let during = premature_exit_during(stderr).map_or_else(
    || " (no completion summary printed)".to_owned(),
    |where_| format!(" during {where_}"),
  );
  togi_cli::report::print_message(&format!("test runner exited without a {what}{during}"));
  ExitCode::from(2)
}

/// Prints a captured runner run's output and returns its exit
/// code — unless the completion summary (human line or JSON
/// report) is missing because the child exited prematurely, which
/// always fails. `--json` keeps stdout last so it stays the single
/// report object; stderr passes through untouched.
pub(super) fn finish_captured_run(run: &CapturedNodeRun, json: bool) -> ExitCode {
  if json {
    if !run.stderr.is_empty() {
      let _ = std::io::stderr().lock().write_all(run.stderr.as_bytes());
    }
    let _ = std::io::stdout().lock().write_all(run.stdout.as_bytes());
    if !has_json_report(&run.stdout) {
      return report_missing_summary(&run.stderr, true);
    }
  } else {
    let _ = std::io::stdout().lock().write_all(run.stdout.as_bytes());
    if !run.stderr.is_empty() {
      let _ = std::io::stderr().lock().write_all(run.stderr.as_bytes());
    }
    if !has_summary(&run.stdout) {
      return report_missing_summary(&run.stderr, false);
    }
  }
  run.code
}

/// `--json` runs: capture so stdout stays the runner's single JSON
/// report object; stderr passes through untouched and the node's
/// exit code is the result — unless the report is missing (the
/// child exited prematurely), which always fails.
pub(super) fn run_node_json(runner_path: &Path) -> ExitCode {
  finish_captured_run(&run_node_captured_timeout(runner_path, None), true)
}
