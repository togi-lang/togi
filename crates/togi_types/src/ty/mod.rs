//! The interned type representation (ADR-0003, ADR-0017, ADR-0020/0021).
//!
//! A [`Type`] is a cheap handle on an interned [`TypeData`]: equal types
//! are built once per process and share storage, cloning is reference
//! counted, and equality is structural (so types from different salsa
//! queries compare equal when they are the same type). Types are
//! immutable values; inference works on the same representation plus
//! [`TypeData::Var`] / [`TypeData::RowVar`] inference variables, which
//! never survive into a finished query result (the checker prunes them:
//! an unbound variable becomes `Unknown`, an unbound row variable an
//! open record tail).
//!
//! Nominal identity is a [`DeclKey`]: the package-relative path of the
//! declaring module plus the declared name. `Option`/`Result` live in
//! the pseudo-module `core`. Two modules declaring a `Shape` therefore
//! have different types, and the same declaration reached through a
//! re-export keeps one identity.

mod data;
mod decl;
mod display;
mod handle;

pub use data::TypeData;
pub use decl::{ConcreteMode, DeclKey, EffectApp, EffectRow, EffectVar, FnConvention, RowTail};
pub use handle::Type;

#[cfg(test)]
mod tests;
