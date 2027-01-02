//! Language server for `.tg` / `.tgx` sources (sumu): a stdio LSP
//! server over the shared salsa database ([`togi_db`]), publishing
//! compiler (`togi_types`) and lint (`sumu_lint`) diagnostics and
//! serving formatting (`sumu_fmt`), hover, definition and document
//! symbols (ADR-0002, ADR-0035).

mod completion;
mod diagnostics;
mod framing;
mod hover;
mod json;
mod position;
mod rename;
mod server;
mod twoslash;
mod util;
mod workspace;

pub use crate::{
  server::{serve, serve_stdio},
  twoslash::{TwoslashDiagnostic, TwoslashHover, TwoslashOutput, analyze_snippet},
};

/// Crate name.
pub const NAME: &str = "sumu_lsp";

/// Returns the crate name.
#[must_use]
pub const fn name() -> &'static str {
  NAME
}

/// Returns the name of the `togi_syntax` dependency.
#[must_use]
pub const fn togi_syntax_name() -> &'static str {
  togi_syntax::name()
}

/// Returns the name of the `togi_db` dependency.
#[must_use]
pub const fn togi_db_name() -> &'static str {
  togi_db::name()
}

#[cfg(test)]
mod tests {
  use super::{NAME, name, togi_db_name, togi_syntax_name};

  #[test]
  fn name_is_stable() {
    assert_eq!(name(), "sumu_lsp");
    assert_eq!(NAME, "sumu_lsp");
    assert_eq!(togi_syntax_name(), "togi_syntax");
    assert_eq!(togi_db_name(), "togi_db");
  }
}
