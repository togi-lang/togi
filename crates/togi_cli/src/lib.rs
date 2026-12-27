//! Shared compiler driver behind the `togi` and `sumu` CLIs.
//!
//! `togi` is the lean compiler (`parse`/`check`/`build`, like `rustc`);
//! `sumu` is the everyday developer CLI (`build`/`check`/`run`/`test`/
//! `verify`/`why`/`fmt`/`lint`/`lsp`/`migrate`, like `cargo`). Both call into
//! these modules directly, so compiler-driver logic lives in exactly
//! one place.

/// Compile `.tg`/`.tgx` sources to JavaScript and declarations.
pub mod build;
/// Type-check sources without emitting anything.
pub mod check;
/// Diagnostic collection and JSON rendering.
pub mod json;
/// `togi.lock` pinning of `@togi` dependency inputs (ADR-0033).
pub mod lockfile;
/// Which existing output files togi wrote.
mod ownership;
/// Path normalization helpers.
pub mod paths;
/// Operational failures printed as miette reports.
pub mod report;
/// Package loading and single-file module discovery.
pub mod workspace;
