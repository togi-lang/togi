use std::{path::PathBuf, process::ExitCode};

use clap::Args;
use togi_cli::{build::build, check::check};

use crate::{
  record_replay::{RecordReplay, run_file_record_replay},
  run::run_file,
  test_cmd::test_command as run_test_command,
  verify::verify_command as run_verify_command,
  watch::build_watch,
};

/// Compile a `.tg`/`.tgx` file or package directory to JS + `.d.ts`.
#[derive(Args)]
pub struct BuildArgs {
  /// File or package directory to compile
  pub path: PathBuf,
  /// Write output here instead of next to the source (single-file
  /// builds) or `dist/` (directory builds)
  #[arg(long)]
  pub out_dir: Option<PathBuf>,
  /// Print diagnostics as a JSON array on stdout
  #[arg(long)]
  pub json: bool,
  /// Rebuild when sources change
  #[arg(long)]
  pub watch: bool,
  /// Maximum edit cycles for `--watch` rebuilds (0 = unlimited)
  #[arg(long)]
  pub max_cycles: Option<usize>,
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "clap dispatch consumes the parsed args"
)]
pub fn build_command(args: BuildArgs) -> ExitCode {
  if args.watch {
    build_watch(
      &args.path,
      args.out_dir.as_deref(),
      args.json,
      args.max_cycles,
    )
  } else {
    build(&args.path, args.out_dir.as_deref(), args.json)
  }
}

/// Type-check a file or package without emitting output.
#[derive(Args)]
pub struct CheckArgs {
  /// File or package directory to check
  pub path: PathBuf,
  /// Also dump inferred/declared types to stdout
  #[arg(long)]
  pub types: bool,
  /// Print diagnostics as a JSON array on stdout
  #[arg(long)]
  pub json: bool,
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "clap dispatch consumes the parsed args"
)]
pub fn check_command(args: CheckArgs) -> ExitCode {
  check(&args.path, args.types, args.json)
}

/// Compile and run a file with node.
#[derive(Args)]
pub struct RunArgs {
  /// Record `std` effect calls (Random/Clock/Net/Task.sleep) to
  /// this trace file (JSONL) while the program runs normally
  #[arg(long, conflicts_with = "replay")]
  pub record: Option<PathBuf>,
  /// Replay recorded effect results from this trace file; live
  /// Random/Clock/Net sources are never consulted, and a divergent
  /// program fails loudly instead of fabricating values
  #[arg(long)]
  pub replay: Option<PathBuf>,
  /// File to compile and run
  pub file: PathBuf,
  /// Arguments passed to the program
  #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
  pub args: Vec<String>,
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "clap dispatch consumes the parsed args"
)]
pub fn run_command(args: RunArgs) -> ExitCode {
  let rest: &[String] = match args.args.first().map(String::as_str) {
    Some("--") => &args.args[1 ..],
    _ => &args.args,
  };
  let mode = match (&args.record, &args.replay) {
    (Some(trace), None) => Some(RecordReplay::Record(trace.clone())),
    (None, Some(trace)) => Some(RecordReplay::Replay(trace.clone())),
    (Some(_), Some(_)) | (None, None) => None,
  };
  match mode {
    Some(mode) => run_file_record_replay(&args.file, rest, &mode),
    None => run_file(&args.file, rest),
  }
}

/// Run `#[test]` functions with node.
#[derive(Args)]
#[allow(
  clippy::struct_excessive_bools,
  reason = "each bool is one independent `sumu test` flag"
)]
pub struct TestArgs {
  /// File or package directory holding the tests
  pub path: PathBuf,
  /// Only run tests whose name contains this pattern
  #[arg(long)]
  pub filter: Option<String>,
  /// Rewrite inline snapshots and file snapshots to the actual values
  #[arg(long)]
  pub update: bool,
  /// Run property tests with more generated cases (fuzz)
  #[arg(long)]
  pub fuzz: bool,
  /// Run mutation testing over exported functions (`--mutate`)
  #[arg(long)]
  pub mutate: bool,
  /// Seed for generated property/contract cases: a failing run prints
  /// its effective seed, and rerunning with that `--seed` reproduces
  /// the same counterexample
  #[arg(long)]
  pub seed: Option<u64>,
  /// Print a single JSON report (per-test name/status, plus
  /// counterexample, seed and message on failures) instead of human
  /// result lines
  #[arg(long, conflicts_with_all = ["update", "mutate"])]
  pub json: bool,
  /// Kill a test run (and the processes it started) after this many
  /// seconds; default 120, or 5 per mutant run with `--mutate`
  #[arg(long, alias = "timeout-seconds", value_name = "SECONDS")]
  pub timeout: Option<u64>,
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "clap dispatch consumes the parsed args"
)]
pub fn test_command(args: TestArgs) -> ExitCode {
  if args.timeout == Some(0) {
    eprintln!("error: --timeout must be at least 1 second");
    return ExitCode::from(2);
  }
  run_test_command(
    &args.path,
    args.filter.as_deref(),
    crate::test_cmd::TestOptions {
      update: args.update,
      fuzz: args.fuzz,
      mutate: args.mutate,
      seed: args.seed,
      json: args.json,
      timeout: args.timeout.map(std::time::Duration::from_secs),
    },
  )
}

/// Verify contracts (SMT, contracts-as-tests, Lean export).
#[derive(Args)]
pub struct VerifyArgs {
  /// File or package directory to verify
  pub path: PathBuf,
  /// Only verify obligations whose function name starts with this prefix
  #[arg(long)]
  pub only: Option<String>,
  /// Print the verification receipt as JSON
  #[arg(long)]
  pub json: bool,
  /// Treat unproven obligations as failures
  #[arg(long)]
  pub strict: bool,
  /// Also check emitted Lean proofs with `lean`
  #[arg(long)]
  pub check_lean: bool,
  /// Write emitted SMT scripts to this directory
  #[arg(long)]
  pub emit_smt: Option<PathBuf>,
  /// Write emitted Lean proofs to this directory
  #[arg(long)]
  pub emit_lean: Option<PathBuf>,
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "clap dispatch consumes the parsed args"
)]
pub fn verify_command(args: VerifyArgs) -> ExitCode {
  run_verify_command(
    &args.path,
    args.only.as_deref(),
    args.json,
    args.strict,
    args.emit_smt.as_deref(),
    args.emit_lean.as_deref(),
    args.check_lean,
  )
}
