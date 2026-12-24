//! JSON reading for `package.json` rule loading, via `serde_json`.
//!
//! Delegates to the single manifest loader in `togi_db::manifest`
//! (behavior identical, including parse-error strings).

/// A parsed JSON value.
pub use serde_json::Value as Json;

/// Parses JSON text; `None` when invalid (or trailing content follows).
///
/// A leading byte-order mark is accepted and stripped: editors that
/// write one produce a readable `package.json`, so its rules are
/// honoured rather than silently dropped.
#[must_use]
pub fn parse_json(text: &str) -> Option<Json> {
  togi_db::manifest::parse_json(text)
}

/// Parses JSON text, reporting the parse error on failure.
pub fn parse_json_strict(text: &str) -> Result<Json, String> {
  togi_db::manifest::parse_json_strict(text)
}
