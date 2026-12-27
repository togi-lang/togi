//! Paths, and the sharing relation the analysis computes with.

use std::collections::BTreeSet;

/// The longest path that is tracked exactly; a longer one is cut to its
/// first `MAX_STEPS` steps and everything below them.
pub const MAX_STEPS: usize = 4;

/// The most shares one value tracks before they are merged into "any
/// place of the value may be any place of these parameters". Real
/// bodies stay far below it; it bounds the work on generated ones.
const MAX_SHARES: usize = 64;

/// One step from a value to a value stored directly in it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PathStep {
  /// The field with this runtime key: a record or struct field, the
  /// field of an enum variant, or `value`/`error` of a `Result`.
  Field(String),
  /// Any element: every index of an array or tuple, every key and value
  /// of a `Map`, every member of a `Set`, the content of a `Ref`, and
  /// any field of a value whose fields are not known.
  Element,
}

impl PathStep {
  /// Whether the two steps may lead to the same place.
  fn overlaps(&self, other: &Self) -> bool {
    self == other || matches!(self, Self::Element) || matches!(other, Self::Element)
  }

  /// Whether every place `other` leads to is one this step leads to.
  fn covers(&self, other: &Self) -> bool {
    self == other || matches!(self, Self::Element)
  }
}

/// A place inside a value, relative to that value.
///
/// `Option` and one-field (newtype) structs add no step, because their
/// runtime value is the payload itself. A `Promise` adds none either: a
/// path names a place of the awaited value.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ValuePath {
  /// The steps from the root; empty for the value itself.
  pub steps: Vec<PathStep>,
  /// Whether the path also stands for every place below `steps`.
  pub below: bool,
}

impl ValuePath {
  /// The value itself.
  #[must_use]
  pub const fn root() -> Self {
    Self {
      steps: Vec::new(),
      below: false,
    }
  }

  /// The value itself and every place in it.
  #[must_use]
  pub const fn everything() -> Self {
    Self {
      steps: Vec::new(),
      below: true,
    }
  }

  /// This path followed by `step`.
  #[must_use]
  pub fn then(mut self, step: PathStep) -> Self {
    if !self.below {
      if self.steps.len() == MAX_STEPS {
        self.below = true;
      } else {
        self.steps.push(step);
      }
    }
    self
  }

  /// This path followed by every step of `rest`.
  pub(super) fn join(mut self, rest: &Self) -> Self {
    for step in &rest.steps {
      self = self.then(step.clone());
    }
    self.below |= rest.below;
    self
  }

  /// This path and everything below it.
  pub(super) const fn opened(mut self) -> Self {
    self.below = true;
    self
  }

  /// Whether every place `other` stands for is one this path stands for.
  fn covers(&self, other: &Self) -> bool {
    let length = self.steps.len();
    (if self.below {
      other.steps.len() >= length
    } else {
      other.steps.len() == length && !other.below
    }) && self
      .steps
      .iter()
      .zip(&other.steps)
      .all(|(mine, theirs)| mine.covers(theirs))
  }
}

/// Where a shared value may come from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ShareSource {
  /// A place of an argument.
  Param {
    /// The parameter's index (`self` is parameter 0 of a method).
    index: usize,
    /// The place inside the argument.
    path: ValuePath,
  },
  /// A value that existed before the call and was not reached through an
  /// argument, or that something else still holds: read from a module
  /// binding or a `Ref`, or returned by an extern, a function value or
  /// an effect operation.
  Outside,
}

/// "The value at `at` may be the very value at `source`", and so
/// whatever lies below `at` may be what lies below `source`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Share {
  pub at: ValuePath,
  pub source: ShareSource,
  /// Whether a closure at `at` holds the source, rather than the place
  /// being the source.
  pub captured: bool,
}

impl Share {
  /// Whether knowing `self` makes `other` redundant.
  fn covers(&self, other: &Self) -> bool {
    if other.captured && !self.captured {
      return false;
    }
    match (&self.source, &other.source) {
      (ShareSource::Outside, ShareSource::Outside) => self.at.covers(&other.at),
      (
        ShareSource::Param { index, path },
        ShareSource::Param {
          index: other_index,
          path: other_path,
        },
      ) => {
        if index != other_index {
          return false;
        }
        // `x` being `p` already says that `x.a` is `p.a`, so equal
        // trailing steps can be dropped.
        let mut at = other.at.clone();
        let mut source = other_path.clone();
        loop {
          if self.at.covers(&at) && path.covers(&source) {
            return true;
          }
          if at.below
            || source.below
            || at.steps.is_empty()
            || at.steps.last() != source.steps.last()
          {
            return false;
          }
          at.steps.pop();
          source.steps.pop();
        }
      },
      _ => false,
    }
  }
}

/// What one value may share: a set of [`Share`]s without redundant
/// members. The empty set is a value that is new all the way down.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Shares(BTreeSet<Share>);

impl Shares {
  /// The value at `path` of parameter `index`.
  pub fn param(index: usize, path: ValuePath) -> Self {
    let mut shares = Self::default();
    shares.insert(Share {
      at: ValuePath::root(),
      source: ShareSource::Param { index, path },
      captured: false,
    });
    shares
  }

  /// A value from outside the call.
  pub fn outside() -> Self {
    let mut shares = Self::default();
    shares.insert(Share {
      at: ValuePath::everything(),
      source: ShareSource::Outside,
      captured: false,
    });
    shares
  }

  pub fn iter(&self) -> impl Iterator<Item = &Share> {
    self.0.iter()
  }

  /// Adds one share; whether the set grew.
  pub fn insert(&mut self, mut share: Share) -> bool {
    // Everything below an outside value is outside too, so an outside
    // share has one spelling.
    if share.source == ShareSource::Outside {
      share.at.below = true;
      share.captured = false;
    }
    if self.0.iter().any(|known| known.covers(&share)) {
      return false;
    }
    self.0.retain(|known| !share.covers(known));
    self.0.insert(share);
    if self.0.len() > MAX_SHARES {
      let merged = std::mem::take(&mut self.0);
      self.0 = merged
        .into_iter()
        .map(|share| Share {
          at: ValuePath::everything(),
          captured: share.source != ShareSource::Outside,
          source: opened(share.source),
        })
        .collect();
    }
    true
  }

  /// Adds every share of `other`; whether the set grew.
  pub fn extend(&mut self, other: &Self) -> bool {
    let mut grew = false;
    for share in &other.0 {
      grew |= self.insert(share.clone());
    }
    grew
  }

  pub fn union(mut self, other: &Self) -> Self {
    self.extend(other);
    self
  }

  /// The shares of a new value that holds this one at `path`.
  pub fn stored_at(&self, path: &ValuePath) -> Self {
    self.map(|share| Share {
      at: path.clone().join(&share.at),
      ..share
    })
  }

  /// The shares of a value that holds this one somewhere, or was made
  /// from it by code that is not known.
  pub fn anywhere(&self) -> Self {
    self.map(|share| Share {
      at: ValuePath::everything(),
      source: opened(share.source),
      ..share
    })
  }

  /// The shares of a closure that holds this value.
  pub fn captured(&self) -> Self {
    let mut out = Self::default();
    for share in self.anywhere().0 {
      if share.source != ShareSource::Outside {
        out.insert(Share {
          captured: true,
          ..share
        });
      }
    }
    out
  }

  /// The shares of the value one `step` below this one.
  pub fn project(&self, step: &PathStep) -> Self {
    let mut out = Self::default();
    for share in &self.0 {
      match share.at.steps.split_first() {
        Some((first, rest)) =>
          if first.overlaps(step) {
            out.insert(Share {
              at: ValuePath {
                steps: rest.to_vec(),
                below: share.at.below,
              },
              ..share.clone()
            });
          },
        // The share sits somewhere at or below here: the source may
        // be this value (so the result is one step into it) or lie
        // deeper. Opening the source covers both.
        None if share.at.below => {
          out.insert(Share {
            source: opened(share.source.clone()),
            ..share.clone()
          });
        },
        None => {
          let source = match share.source.clone() {
            ShareSource::Param { index, path } => ShareSource::Param {
              index,
              path: path.then(step.clone()),
            },
            ShareSource::Outside => ShareSource::Outside,
          };
          out.insert(Share {
            source,
            ..share.clone()
          });
        },
      }
    }
    out
  }

  /// The shares of the value at `path`: one of the places it stands for
  /// when the path is open.
  pub fn at(&self, path: &ValuePath) -> Self {
    let mut value = self.clone();
    for step in &path.steps {
      value = value.project(step);
    }
    if path.below {
      value = value.map(|share| Share {
        // At or below a place that is the source lies the source or
        // something in it. A share further down may end up anywhere.
        at: if share.at.steps.is_empty() {
          share.at
        } else {
          ValuePath::everything()
        },
        source: opened(share.source),
        captured: share.captured,
      });
    }
    value
  }

  /// Drops what lies at or below the field `key`, which is overwritten.
  pub fn without_field(&mut self, key: &str) {
    self.0.retain(
      |share| !matches!(share.at.steps.first(), Some(PathStep::Field(name)) if name == key),
    );
  }

  pub fn map(&self, change: impl Fn(Share) -> Share) -> Self {
    let mut out = Self::default();
    for share in &self.0 {
      out.insert(change(share.clone()));
    }
    out
  }
}

/// `source` and everything below it.
fn opened(source: ShareSource) -> ShareSource {
  match source {
    ShareSource::Param { index, path } => ShareSource::Param {
      index,
      path: path.opened(),
    },
    ShareSource::Outside => ShareSource::Outside,
  }
}
