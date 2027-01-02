//! The `sumu` tooling CLI.
//!
//! Subcommands:
//!
//! - `sumu fmt [--check] <file-or-dir>...` formats `.tg`/`.tgx` sources
//!   in place (walking directories recursively, past `node_modules`,
//!   dot-entries and symbolic links). With `--check` nothing
//!   is written and the exit code is 1 when any file differs from its
//!   formatted form. Parse errors are reported and exit 1; usage and I/O
//!   errors exit 2.
//! - `sumu lint [--json] [--deny-warnings] <file-or-dir>...` lints
//!   `.tg`/`.tgx` sources (walking directories recursively) with
//!   `sumu_lint`, printing human-readable diagnostics or, with `--json`,
//!   a JSON array for CI/agents. Exit 1 when any error is reported, or
//!   (with `--deny-warnings`) when any warning is; usage and I/O errors
//!   exit 2.
//! - `sumu why <path> [<file>#]<symbol> [--effect <Name>] [--all]
//!   [--json]` prints why a function performs each effect, or the one
//!   effect given with `--effect`, as chains from the function to the
//!   origin. It also works on a program that fails with
//!   `togi/missing-effects`. Exit 0 when the question has an answer;
//!   an unknown or ambiguous symbol, an unknown effect, and usage and
//!   I/O errors exit 2.
//! - `sumu lsp` runs the stdio language server (`sumu_lsp`) until an
//!   LSP `exit` notification or EOF: exit 0 after a `shutdown`
//!   request, 1 without one, 2 on I/O errors.
//! - `sumu migrate [--list] <name> [--check] [--from <old> --to <new>] \
//!   <file-or-dir>...` applies a `sumu_migrate` codemod in place (or,
//!   with `--check`, only reports drift with exit 1). With no migration
//!   name — `sumu migrate <file-or-dir>...` — the `@deprecated`
//!   replacements declared in the targets are discovered and applied.
//! - `sumu build|check|run|test|verify ...` are the everyday compiler
//!   workflow (the `cargo` to `togi`'s `rustc`): they reuse the shared
//!   driver modules in `togi_cli` directly. `sumu run` additionally
//!   takes `--record <trace>` / `--replay <trace>` to record `std`
//!   effect calls to a JSONL trace, resp. replay them from one
//!   without consulting live sources (ADR-0007, row 7.15).

use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "sumu", version, about = "The sumu developer CLI")]
struct Cli {
  #[command(subcommand)]
  command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
  /// Compile to .js + .d.ts
  Build(compiler::BuildArgs),
  /// Type-check without emitting
  Check(compiler::CheckArgs),
  /// Compile and run with node
  Run(compiler::RunArgs),
  /// Run #[test] functions with node
  Test(compiler::TestArgs),
  /// Verify contracts
  Verify(compiler::VerifyArgs),
  /// Explain why a function performs an effect
  Why(why::WhyArgs),
  /// Format .tg/.tgx sources
  Fmt(fmt::FmtArgs),
  /// Lint .tg/.tgx sources
  Lint(lint::LintArgs),
  /// Run a codemod migration
  #[command(
    after_help = "Built-in migrations: double-quotes-to-single, rename-ident (alias: rename), remove-redundant-closure, deprecated-replacements. Or run `sumu migrate <file-or-dir>...` with no migration name to apply the `@deprecated` replacements discovered in the targets. Run `sumu migrate --list` for details."
  )]
  Migrate(migrate::MigrateArgs),
  /// Run the stdio language server
  Lsp(LspArgs),
  /// Emit Twoslash hover and diagnostic annotations as JSON from stdin
  Twoslash(TwoslashArgs),
}

#[derive(clap::Args)]
struct LspArgs {
  /// Accept (and ignore) the --stdio flag LSP clients pass by default
  #[arg(long)]
  stdio: bool,
}

#[derive(clap::Args)]
struct TwoslashArgs {
  /// Source language (`tg` or `tgx`)
  #[arg(long, default_value = "tg")]
  lang: String,
}

fn main() -> ExitCode {
  let args: Vec<String> = std::env::args().skip(1).collect();
  run(&args)
}

fn run(args: &[String]) -> ExitCode {
  let cli =
    match Cli::try_parse_from(std::iter::once("sumu".to_owned()).chain(args.iter().cloned())) {
      Ok(cli) => cli,
      Err(error) => {
        let _ = error.print();
        return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(2));
      },
    };
  match cli.command {
    None => {
      println!(
        "sumu {} (fmt: {}, lint: {}, migrate: {}, lsp: {}, db: {})",
        env!("CARGO_PKG_VERSION"),
        sumu_fmt::name(),
        sumu_lint::name(),
        sumu_migrate::name(),
        sumu_lsp::name(),
        togi_db::name()
      );
      ExitCode::SUCCESS
    },
    Some(Command::Build(args)) => compiler::build_command(args),
    Some(Command::Check(args)) => compiler::check_command(args),
    Some(Command::Run(args)) => compiler::run_command(args),
    Some(Command::Test(args)) => compiler::test_command(args),
    Some(Command::Verify(args)) => compiler::verify_command(args),
    Some(Command::Why(args)) => why::why_command(args),
    Some(Command::Fmt(args)) => fmt::fmt(args),
    Some(Command::Lint(args)) => lint::lint(args),
    Some(Command::Migrate(args)) => migrate::migrate(args),
    Some(Command::Lsp(_args)) => lsp(),
    Some(Command::Twoslash(args)) => twoslash(&args),
  }
}

/// `sumu lsp`: runs the stdio LSP server until `exit` or EOF.
fn lsp() -> ExitCode {
  match sumu_lsp::serve_stdio() {
    Ok(0) => ExitCode::SUCCESS,
    Ok(_) => ExitCode::FAILURE,
    Err(error) => {
      togi_cli::report::print_message(&format!("sumu lsp: {error}"));
      ExitCode::from(2)
    },
  }
}

/// `sumu twoslash`: reads a `.tg`/`.tgx` snippet from stdin and prints
/// hover and diagnostic annotations as JSON.
fn twoslash(args: &TwoslashArgs) -> ExitCode {
  use std::io::Read as _;

  let kind = match args.lang.as_str() {
    "tg" | "togi" => togi_syntax::FileKind::Tg,
    "tgx" | "togi-x" => togi_syntax::FileKind::Tgx,
    other => {
      togi_cli::report::print_message(&format!(
        "sumu twoslash: unknown --lang `{other}` (expected `tg` or `tgx`)"
      ));
      return ExitCode::from(2);
    },
  };
  let mut source = String::new();
  if let Err(error) = std::io::stdin().read_to_string(&mut source) {
    togi_cli::report::print_message(&format!("sumu twoslash: {error}"));
    return ExitCode::from(2);
  }
  let output = sumu_lsp::analyze_snippet(&source, kind);
  match serde_json::to_string(&output) {
    Ok(json) => {
      println!("{json}");
      ExitCode::SUCCESS
    },
    Err(error) => {
      togi_cli::report::print_message(&format!("sumu twoslash: {error}"));
      ExitCode::from(2)
    },
  }
}

mod atomic;
mod compiler;
mod fmt;
mod lint;
mod migrate;
mod mutate;
mod proptest;
mod record_replay;
mod run;
mod test_cmd;
mod verify;
mod watch;
mod why;

#[cfg(test)]
mod tests;
