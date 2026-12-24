//! Core Verification IR (ADR-0029): a small, pure expression language.
//!
//! `#[requires]` / `#[ensures]` clauses, refinement guards
//! (`T where predicate`), and pure function bodies lower into it. The
//! SMT checker and the Lean exporter both start from this IR, so
//! neither has to know about HIR details. Constructs outside the pure
//! fragment lower to an `unsupported_reason` instead of an
//! expression, so the obligation falls back to `runtime-guarded`
//! without an ICE.

mod function;
mod lower;
mod references;
mod types;

pub use function::{lower_function, lower_function_with_package_tags, lower_type};
pub use references::hir_references;
pub use types::{
  AxiomEntry,
  CalleeImports,
  VBinaryOp,
  VClause,
  VContract,
  VExpr,
  VFunction,
  VLoopInvariant,
  VRefinement,
  VType,
  VUnaryOp,
  resolve_callee_key,
};
