use std::{
  io::{Read, Write as _},
  path::Path,
  process::{Command as ProcessCommand, ExitCode, Stdio},
  sync::mpsc,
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

/// Drains one captured pipe on a reader thread, forwarding chunks
/// over a channel. Reading via a channel (instead of joining the
/// thread) lets the caller stop waiting when the deadline passes
/// even if a grandchild inherited the pipe and holds it open.
fn spawn_reader<R>(mut pipe: R) -> mpsc::Receiver<Vec<u8>>
where
  R: Read + Send + 'static,
{
  let (sender, receiver) = mpsc::channel();
  std::thread::spawn(move || {
    let mut buf = [0u8; 8192];
    loop {
      match pipe.read(&mut buf) {
        Ok(0) | Err(_) => break,
        Ok(count) =>
          if sender.send(buf[.. count].to_vec()).is_err() {
            break;
          },
      }
    }
  });
  receiver
}

/// Moves every already-sent chunk into `sink`; sets `open` false
/// once the reader thread has hit EOF (channel disconnected).
fn drain_available(receiver: &mpsc::Receiver<Vec<u8>>, sink: &mut Vec<u8>, open: &mut bool) {
  if !*open {
    return;
  }
  loop {
    match receiver.try_recv() {
      Ok(chunk) => sink.extend_from_slice(&chunk),
      Err(mpsc::TryRecvError::Empty) => break,
      Err(mpsc::TryRecvError::Disconnected) => {
        *open = false;
        break;
      },
    }
  }
}

/// Waits until both pipes reach EOF or `until` passes, collecting
/// what arrives. Returns whether both reached EOF.
fn collect_until(
  stdout_rx: &mpsc::Receiver<Vec<u8>>,
  stdout: &mut Vec<u8>,
  stdout_open: &mut bool,
  stderr_rx: &mpsc::Receiver<Vec<u8>>,
  stderr: &mut Vec<u8>,
  stderr_open: &mut bool,
  until: Instant,
) -> bool {
  loop {
    drain_available(stdout_rx, stdout, stdout_open);
    drain_available(stderr_rx, stderr, stderr_open);
    if !*stdout_open && !*stderr_open {
      return true;
    }
    if Instant::now() >= until {
      return false;
    }
    std::thread::sleep(Duration::from_millis(5));
  }
}

/// Kills the child's whole process group (node plus anything it
/// spawned that stayed in the group), so a timed-out test cannot
/// leave children behind holding inherited stdio (audit P13).
/// Node is spawned as its own group leader on Unix; elsewhere this
/// is a no-op and the caller falls back to killing the child.
#[cfg(unix)]
fn kill_process_group(pid: u32) {
  let _ = ProcessCommand::new("kill")
    .args(["-KILL", &format!("-{pid}")])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .status();
}

/// Non-Unix fallback: no process-group kill (see Unix impl).
#[cfg(not(unix))]
fn kill_process_group(_pid: u32) {}

/// Runs node capturing stdout/stderr, killing the whole process
/// group once `timeout` elapses (when given). Stdout/stderr are
/// drained on reader threads feeding channels, so a process
/// filling a pipe cannot deadlock the polling loop, and after a
/// kill the caller never blocks forever on pipe EOF: a bounded
/// grace period follows the kill, then any still-open pipe (a
/// detached grandchild holding inherited stdio) is abandoned.
pub fn run_node_captured_timeout(path: &Path, timeout: Option<Duration>) -> CapturedNodeRun {
  let mut command = ProcessCommand::new("node");
  command
    .arg(path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
  #[cfg(unix)]
  {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0);
  }
  let mut child = match command.spawn() {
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
  let child_pid = child.id();
  let stdout_rx = child
    .stdout
    .take()
    .map_or_else(|| mpsc::channel().1, spawn_reader);
  let stderr_rx = child
    .stderr
    .take()
    .map_or_else(|| mpsc::channel().1, spawn_reader);
  let mut stdout: Vec<u8> = Vec::new();
  let mut stderr: Vec<u8> = Vec::new();
  let mut stdout_open = true;
  let mut stderr_open = true;
  let deadline = timeout.map(|limit| Instant::now() + limit);
  let mut timed_out = false;
  let status = loop {
    drain_available(&stdout_rx, &mut stdout, &mut stdout_open);
    drain_available(&stderr_rx, &mut stderr, &mut stderr_open);
    match child.try_wait() {
      Ok(Some(status)) => break Some(status),
      Ok(None) => {
        if deadline.is_some_and(|limit| Instant::now() >= limit) {
          timed_out = true;
          kill_process_group(child_pid);
          let _ = child.kill();
          break child.wait().ok();
        }
        std::thread::sleep(Duration::from_millis(10));
      },
      Err(_) => {
        kill_process_group(child_pid);
        let _ = child.kill();
        break child.wait().ok();
      },
    }
  };
  // The child is gone, but a grandchild may still hold a pipe open
  // (inherited stdio): give EOF a brief grace period — longer
  // after a timeout kill, whose group kill should close every
  // inherited pipe promptly — then kill the group and stop waiting
  // rather than blocking on a pipe that will never close.
  let grace = Duration::from_millis(500);
  let drained = collect_until(
    &stdout_rx,
    &mut stdout,
    &mut stdout_open,
    &stderr_rx,
    &mut stderr,
    &mut stderr_open,
    Instant::now() + grace,
  );
  if !drained {
    kill_process_group(child_pid);
    let _ = collect_until(
      &stdout_rx,
      &mut stdout,
      &mut stdout_open,
      &stderr_rx,
      &mut stderr,
      &mut stderr_open,
      Instant::now() + grace,
    );
  }
  let code = exit_code_for(status, timed_out);
  CapturedNodeRun {
    code,
    stdout: String::from_utf8_lossy(&stdout).into_owned(),
    stderr: String::from_utf8_lossy(&stderr).into_owned(),
    timed_out,
  }
}

/// Maps a finished child's status to the run's exit code: a
/// timeout always fails; otherwise the child's own code, with
/// out-of-range codes and signal deaths reported and failed.
fn exit_code_for(status: Option<std::process::ExitStatus>, timed_out: bool) -> ExitCode {
  if timed_out {
    return ExitCode::FAILURE;
  }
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
    if run.timed_out {
      togi_cli::report::print_message("test runner timed out and was killed");
    }
    if !has_json_report(&run.stdout) {
      return report_missing_summary(&run.stderr, true);
    }
  } else {
    let _ = std::io::stdout().lock().write_all(run.stdout.as_bytes());
    if !run.stderr.is_empty() {
      let _ = std::io::stderr().lock().write_all(run.stderr.as_bytes());
    }
    if run.timed_out {
      togi_cli::report::print_message("test runner timed out and was killed");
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
pub(super) fn run_node_json(runner_path: &Path, timeout: Option<Duration>) -> ExitCode {
  finish_captured_run(&run_node_captured_timeout(runner_path, timeout), true)
}
