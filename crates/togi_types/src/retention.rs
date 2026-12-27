//! Which arguments a call may keep, and what its result may share with
//! them: the facts that decide where a write through a `let mut` root
//! needs a copy (ADR-0006, "Where copies happen").
//!
//! [`fn_retention`] summarises a togi function or method from its body,
//! [`imported_fn_retention`] reads the summary another togi package put
//! in its interface tag, and [`builtin_method`] is the table of the
//! collection methods. All three assume ADR-0006's rule that a callee
//! never writes through a parameter.
//!
//! # What a consumer may conclude
//!
//! Every answer errs towards more kept and more shared, so only the
//! negative ones are facts:
//!
//! * **Not kept** ([`RetentionSummary::is_kept`] is `false`): when the
//!   call returns (or, for an `Async` function, when its promise
//!   settles), nothing but the result can reach the argument or anything
//!   in it. The argument may be passed without a copy as long as the
//!   places of the result listed as sharing it are treated as aliases of
//!   it.
//! * **Kept**: the argument may be reachable from somewhere else after
//!   the call, so a later write to it needs a copy made before the call.
//!   This includes an argument whose value sits *inside* a returned
//!   container or closure, for which the shares below say where. It does
//!   not include an argument that is itself the result, or whose part is
//!   the result; only the shares say so.
//! * **No sources** ([`RetentionSummary::sources`] of a place of the
//!   result is empty): the value there was made by this call and nothing
//!   else holds it, so it may be written without a copy. This says
//!   nothing about places below it; ask for each place that is written.
//! * **[`ShareSource::Param`]**: the value there may be the value at that
//!   place of that argument, and what is below it may be what is below
//!   that place. A place of an argument that is never listed is not in
//!   the result.
//! * **[`ShareSource::Outside`]**: the value there may be held by
//!   something that is neither an argument nor the result, so it is not
//!   new, even when no parameter is listed.
//!
//! A function without a summary (a function value, an extern, a togi
//! package without one in its tag) keeps every argument, and each place
//! of its result may be any place of any argument or come from outside:
//! [`RetentionSummary::conservative`].
//!
//! Values of immutable JavaScript primitives (numbers, strings, enums
//! without data, …) are never kept or shared: nobody can write them.
//!
//! # Paths
//!
//! A [`ValuePath`] is a list of steps from a value to a place in it. All
//! indexes are one step ([`PathStep::Element`]). A path is cut to
//! "everything below here" after [`MAX_STEPS`] steps, and at the first
//! place whose declared type already occurred above it, so a recursive
//! type or function has finitely many.
//!
//! # Recursion and incrementality
//!
//! Recursive functions start from "keeps nothing, shares nothing" and
//! grow to a fixpoint. The summary holds no positions, so an edit that
//! leaves it equal re-runs nothing that depends on it (ADR-0035).

mod body;
mod builtins;
mod path;
mod shape;
mod tag;
#[cfg(test)]
mod tests;

use togi_db::{Db, Package, SourceFile};
use togi_hir::{Item, ItemId};

use self::path::Shares;
pub use self::{
  builtins::{BuiltinCallback, BuiltinMethod, BuiltinResult, builtin_method},
  path::{MAX_STEPS, PathStep, ShareSource, ValuePath},
};

/// One entry of a summary: the value at `result` may be the value at
/// `source`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ResultShare {
  /// The place in the result.
  pub result: ValuePath,
  /// Where the value there may come from.
  pub source: ShareSource,
}

/// What a call of one function may do with its arguments. The module
/// documentation says what may be concluded from it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct RetentionSummary {
  kept: Vec<bool>,
  shares: Vec<ResultShare>,
}

impl RetentionSummary {
  fn new(kept: Vec<bool>, shares: &Shares) -> Self {
    Self {
      kept,
      shares: shares
        .iter()
        .map(|share| ResultShare {
          result: share.at.clone(),
          source: share.source.clone(),
        })
        .collect(),
    }
  }

  /// The summary of a function with `params` parameters about which
  /// nothing is known: everything is kept, everything is shared.
  #[must_use]
  pub fn conservative(params: usize) -> Self {
    let mut shares = Shares::outside();
    for index in 0 .. params {
      shares.extend(&Shares::param(index, ValuePath::root()).anywhere());
    }
    Self::new(vec![true; params], &shares)
  }

  /// The number of parameters, `self` included.
  #[must_use]
  pub const fn param_count(&self) -> usize {
    self.kept.len()
  }

  /// Whether the argument for parameter `index` may be reachable after
  /// the call other than by being the result, or part of the argument
  /// being it. `true` for an index past the parameters.
  #[must_use]
  pub fn is_kept(&self, index: usize) -> bool {
    self.kept.get(index).copied().unwrap_or(true)
  }

  /// Every share of the result, in a fixed order. A place that is not
  /// listed may still share through one above it; [`Self::sources`]
  /// takes that into account.
  #[must_use]
  pub fn shares(&self) -> &[ResultShare] {
    &self.shares
  }

  /// Where the value at `place` of the result may come from; empty when
  /// it is new. For an open path, where any value at or below it may.
  #[must_use]
  pub fn sources(&self, place: &ValuePath) -> Vec<ShareSource> {
    let mut sources: Vec<ShareSource> = self
      .as_shares()
      .at(place)
      .iter()
      .filter(|share| share.at.steps.is_empty())
      .map(|share| share.source.clone())
      .collect();
    sources.sort();
    sources.dedup();
    sources
  }

  fn as_shares(&self) -> Shares {
    let mut out = Shares::default();
    for share in &self.shares {
      let value = match &share.source {
        ShareSource::Param { index, path } => Shares::param(*index, path.clone()),
        ShareSource::Outside => Shares::outside(),
      };
      out.extend(&value.stored_at(&share.result));
    }
    out
  }

  /// Everything either summary allows.
  fn union(&self, other: &Self) -> Self {
    let count = self.kept.len().max(other.kept.len());
    let kept = (0 .. count)
      .map(|index| {
        self.kept.get(index).copied().unwrap_or(false)
          || other.kept.get(index).copied().unwrap_or(false)
      })
      .collect();
    Self::new(kept, &self.as_shares().union(&other.as_shares()))
  }
}

/// The summary of the function or method `item`, inferred from its body.
/// Empty for an item that is not a function.
#[salsa::tracked(
  returns(clone),
  cycle_fn = fn_retention_cycle_fn,
  cycle_initial = fn_retention_cycle_initial
)]
pub fn fn_retention(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> RetentionSummary {
  if param_count(db, file, item).is_none() {
    return RetentionSummary::default();
  }
  body::summarize(db, package, file, item)
}

fn param_count(db: &dyn Db, file: SourceFile, item: ItemId) -> Option<usize> {
  let tree = togi_hir::module_item_tree(db, file);
  match item.get(&tree)? {
    Item::Function(item) => Some(item.params.len()),
    _ => None,
  }
}

/// A recursive call keeps and shares nothing until shown otherwise.
fn fn_retention_cycle_initial(
  db: &dyn Db,
  _id: salsa::Id,
  _last: Option<&RetentionSummary>,
  _package: Package,
  file: SourceFile,
  item: ItemId,
) -> RetentionSummary {
  RetentionSummary {
    kept: vec![false; param_count(db, file, item).unwrap_or(0)],
    shares: Vec::new(),
  }
}

/// Summaries only grow from one round to the next, so the rounds end.
#[allow(
  clippy::needless_pass_by_value,
  reason = "salsa's cycle_fn signature is fixed"
)]
fn fn_retention_cycle_fn(
  _db: &dyn Db,
  _cycle: &salsa::Cycle,
  last: &RetentionSummary,
  value: RetentionSummary,
  _package: Package,
  _file: SourceFile,
  _item: ItemId,
) -> RetentionSummary {
  last.union(&value)
}

/// The summary of the function `imported` of the bare package
/// `specifier`. A `@togi` tag without a (readable) summary gives the
/// conservative one; `None` when the package has no such togi function.
#[must_use]
pub fn imported_fn_retention(
  db: &dyn Db,
  package: Package,
  specifier: &str,
  imported: &str,
) -> Option<RetentionSummary> {
  let (signature, params) =
    crate::pkg_interface::bare_pkg_fn_tag(db, package, specifier, imported)?;
  Some(tag::read(&signature, params).unwrap_or_else(|| RetentionSummary::conservative(params)))
}

/// The attribute that carries the summary of `item` in its interface
/// tag; `None` when leaving it out says the same.
///
/// A primitive cannot be shared, so a parameter or result of primitive
/// type never makes the difference.
#[must_use]
pub fn interface_attribute(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> Option<String> {
  let summary = fn_retention(db, package, file, item);
  let signature = crate::signatures::item_signature(db, package, file, item);
  let inferred = crate::infer::infer_body(db, package, file, item);
  let shareable =
    |ty: Option<&crate::ty::Type>| ty.is_none_or(|ty| !shape::is_primitive(db, package, ty));
  let params: Vec<usize> = (0 .. summary.param_count())
    .filter(|index| {
      let written = signature
        .params
        .get(*index)
        .and_then(|param| param.ty.as_ref());
      shareable(written.or_else(|| inferred.param_types.get(*index)))
    })
    .collect();
  let result = shareable(
    signature
      .return_type
      .as_ref()
      .or(inferred.return_type.as_ref()),
  );
  let everything = summary.sources(&ValuePath::root());
  let is_default = params.iter().all(|index| {
    summary.is_kept(*index)
      && (!result
        || everything.contains(&ShareSource::Param {
          index: *index,
          path: ValuePath::everything(),
        }))
  }) && (!result || everything.contains(&ShareSource::Outside));
  (!is_default).then(|| tag::write(&summary))
}
