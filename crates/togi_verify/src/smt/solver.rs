use std::{
  io::Write as _,
  path::PathBuf,
  process::{Command, Stdio},
  time::{Duration, Instant},
};

/// The outcome of one solver invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SolverResult {
  /// The solver said `unsat` (the obligation is proven).
  Unsat,
  /// The solver said `sat`; the payload is the model text.
  Sat(String),
  /// The solver said `unknown` (or produced unparseable output).
  Unknown(String),
  /// The solver binary could not be started.
  Unavailable(String),
}

impl SolverResult {
  /// The stable status word recorded on the receipt (`unsat`, `sat`,
  /// `unknown`, `unavailable`).
  #[must_use]
  pub const fn status_word(&self) -> &'static str {
    match self {
      Self::Unsat => "unsat",
      Self::Sat(_) => "sat",
      Self::Unknown(_) => "unknown",
      Self::Unavailable(_) => "unavailable",
    }
  }
}

/// A solver backend: anything that can check one SMT-LIB 2 script.
pub trait Solver {
  /// Checks `smt` and returns the solver's verdict.
  fn check(&self, smt: &str) -> SolverResult;
}

/// The `z3` process driver: resolves the binary from `TOGI_Z3_BIN` or
/// `z3` on `PATH`, feeds the script on stdin (`z3 -in -smt2`), and
/// kills the process after a timeout.
#[derive(Debug, Clone)]
pub struct Z3Solver {
  /// The solver binary (overrides `TOGI_Z3_BIN` / `PATH` lookup).
  pub bin: Option<PathBuf>,
  /// How long one invocation may run before it is killed.
  pub timeout: Duration,
}

impl Default for Z3Solver {
  fn default() -> Self {
    Self {
      bin: None,
      timeout: Duration::from_secs(5),
    }
  }
}

impl Z3Solver {
  /// A solver with the default 5s timeout.
  #[must_use]
  pub const fn new() -> Self {
    Self {
      bin: None,
      timeout: Duration::from_secs(5),
    }
  }

  /// A solver allowing `timeout` per invocation.
  #[must_use]
  pub const fn with_timeout(timeout: Duration) -> Self {
    Self { bin: None, timeout }
  }

  /// The binary this solver will run: the explicit override, else
  /// `TOGI_Z3_BIN`, else `z3`.
  #[must_use]
  pub fn binary(&self) -> PathBuf {
    if let Some(bin) = &self.bin {
      return bin.clone();
    }
    match std::env::var_os("TOGI_Z3_BIN") {
      Some(value) if !value.is_empty() => PathBuf::from(value),
      _ => PathBuf::from("z3"),
    }
  }
}

/// The `-T:<secs>` argument for `timeout`: ceiling seconds, at least 1.
#[must_use]
pub fn z3_timeout_arg(timeout: Duration) -> String {
  let secs = timeout.as_secs() + u64::from(timeout.subsec_nanos() > 0);
  format!("-T:{}", secs.max(1))
}

fn trimmed(bytes: &[u8]) -> String {
  String::from_utf8_lossy(bytes).trim().to_owned()
}

/// Drains one pipe on a background thread so a large solver
/// stdout/stderr can never fill the pipe buffer (and deadlock the
/// child) while the main thread polls for exit.
fn spawn_reader<R>(mut pipe: R) -> std::thread::JoinHandle<Vec<u8>>
where
  R: std::io::Read + Send + 'static,
{
  std::thread::spawn(move || {
    let mut buf = Vec::new();
    let _ = pipe.read_to_end(&mut buf);
    buf
  })
}

fn join_reader(handle: Option<std::thread::JoinHandle<Vec<u8>>>) -> Vec<u8> {
  handle.map_or_else(Vec::new, |handle| handle.join().unwrap_or_default())
}

fn unknown_with_stderr(message: &str, stderr: &str) -> SolverResult {
  let stderr = stderr.trim();
  if stderr.is_empty() {
    SolverResult::Unknown(message.to_owned())
  } else if message.is_empty() {
    SolverResult::Unknown(stderr.to_owned())
  } else {
    SolverResult::Unknown(format!("{message}: {stderr}"))
  }
}

impl Solver for Z3Solver {
  fn check(&self, smt: &str) -> SolverResult {
    let bin = self.binary();
    let timeout_arg = z3_timeout_arg(self.timeout);
    let mut child = match Command::new(&bin)
      .args(["-in", "-smt2", &timeout_arg])
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
    {
      Ok(child) => child,
      Err(error) =>
        return SolverResult::Unavailable(format!("cannot run {}: {error}", bin.display())),
    };
    // Drain stdout/stderr concurrently from the start: polling
    // `try_wait` while a large output filled the pipe buffer would
    // deadlock the child (it blocks writing, never exits).
    let stdout_reader = child.stdout.take().map(spawn_reader);
    let stderr_reader = child.stderr.take().map(spawn_reader);
    // A solver may answer and exit before it has read the whole
    // script (an early error, or a verdict that needs no more input).
    // Writing to it then fails with a broken pipe; its output is still
    // the answer, so only other write errors make it unavailable.
    if let Some(stdin) = child.stdin.as_mut()
      && let Err(error) = stdin.write_all(smt.as_bytes())
      && error.kind() != std::io::ErrorKind::BrokenPipe
    {
      let _ = child.kill();
      let _ = child.wait();
      drop(join_reader(stdout_reader));
      drop(join_reader(stderr_reader));
      return SolverResult::Unavailable(format!("cannot write to {}: {error}", bin.display()));
    }
    drop(child.stdin.take());
    let deadline = Instant::now() + self.timeout;
    loop {
      match child.try_wait() {
        Ok(Some(_)) => break,
        Ok(None) => {
          if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let stderr = trimmed(&join_reader(stderr_reader));
            drop(join_reader(stdout_reader));
            return unknown_with_stderr("solver timed out", &stderr);
          }
          std::thread::sleep(Duration::from_millis(10));
        },
        Err(error) => {
          let _ = child.kill();
          let _ = child.wait();
          drop(join_reader(stdout_reader));
          drop(join_reader(stderr_reader));
          return SolverResult::Unavailable(format!("cannot wait on {}: {error}", bin.display()));
        },
      }
    }
    let _ = child.wait();
    let stderr = trimmed(&join_reader(stderr_reader));
    let stdout = String::from_utf8_lossy(&join_reader(stdout_reader)).into_owned();
    // A nonzero exit with a parseable verdict on stdout (e.g.
    // `unsat` followed by `(get-model)` reporting no model) keeps
    // the verdict; anything else is `Unknown` carrying stderr.
    match parse_solver_output(&stdout) {
      SolverResult::Unknown(message) => unknown_with_stderr(&message, &stderr),
      result => result,
    }
  }
}

/// Parses `z3` stdout (`unsat` / `sat` + model / `unknown`).
#[must_use]
pub fn parse_solver_output(text: &str) -> SolverResult {
  let trimmed = text.trim();
  if trimmed == "unsat" || trimmed.starts_with("unsat\n") || trimmed.starts_with("unsat\r") {
    SolverResult::Unsat
  } else if trimmed == "sat" || trimmed.starts_with("sat\n") || trimmed.starts_with("sat\r") {
    let model = trimmed
      .strip_prefix("sat")
      .unwrap_or(trimmed)
      .trim()
      .to_owned();
    SolverResult::Sat(model)
  } else {
    SolverResult::Unknown(trimmed.to_owned())
  }
}

/// A test/mock solver wrapping a closure over the SMT script.
pub struct FnSolver<F>
where
  F: Fn(&str) -> SolverResult,
{
  /// The closure to run for each script.
  pub check_fn: F,
}

impl<F> Solver for FnSolver<F>
where
  F: Fn(&str) -> SolverResult,
{
  fn check(&self, smt: &str) -> SolverResult {
    (self.check_fn)(smt)
  }
}

/// A mock solver that always returns the same verdict.
#[derive(Debug, Clone)]
pub struct FixedSolver(pub SolverResult);

impl Solver for FixedSolver {
  fn check(&self, _smt: &str) -> SolverResult {
    self.0.clone()
  }
}
