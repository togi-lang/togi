//! The single classification of `Option`/`Result` intrinsic method
//! names (ADR-0024): inference records the [`super::IntrinsicCallKind`]
//! alongside each settled intrinsic call, and codegen / the extern
//! shadow checker match on it instead of re-matching the written
//! method name as a string.

/// One intrinsic `Option`/`Result` method, by its written
/// camelCase name.
///
/// The name tables partition by owner: some methods exist only on
/// `Result`, some only on `Option`, and the rest are shared
/// (dispatched by the receiver's settled kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IntrinsicCallKind {
  /// `.unwrapOr(default)`
  UnwrapOr,
  /// `.unwrapOrElse(f)`
  UnwrapOrElse,
  /// `.expect(message)`
  Expect,
  /// `.map(f)`
  Map,
  /// `.andThen(f)`
  AndThen,
  /// `.orElse(f)`
  OrElse,
  /// `.okOr(error)` (`Option` only)
  OkOr,
  /// `.mapErr(f)` (`Result` only)
  MapErr,
  /// `.ok()` (`Result` only)
  Ok,
  /// `.err()` (`Result` only)
  Err,
  /// `.isSome()` (`Option` only)
  IsSome,
  /// `.isNone()` (`Option` only)
  IsNone,
  /// `.isOk()` (`Result` only)
  IsOk,
  /// `.isErr()` (`Result` only)
  IsErr,
  /// `.unwrap()`
  Unwrap,
}

impl IntrinsicCallKind {
  /// The kind a written method `name` denotes, if it is an
  /// intrinsic name at all.
  #[must_use]
  pub fn from_method(name: &str) -> Option<Self> {
    Some(match name {
      "unwrapOr" => Self::UnwrapOr,
      "unwrapOrElse" => Self::UnwrapOrElse,
      "expect" => Self::Expect,
      "map" => Self::Map,
      "andThen" => Self::AndThen,
      "orElse" => Self::OrElse,
      "okOr" => Self::OkOr,
      "mapErr" => Self::MapErr,
      "ok" => Self::Ok,
      "err" => Self::Err,
      "isSome" => Self::IsSome,
      "isNone" => Self::IsNone,
      "isOk" => Self::IsOk,
      "isErr" => Self::IsErr,
      "unwrap" => Self::Unwrap,
      _ => return None,
    })
  }

  /// The written camelCase name of this kind.
  #[must_use]
  pub const fn name(self) -> &'static str {
    match self {
      Self::UnwrapOr => "unwrapOr",
      Self::UnwrapOrElse => "unwrapOrElse",
      Self::Expect => "expect",
      Self::Map => "map",
      Self::AndThen => "andThen",
      Self::OrElse => "orElse",
      Self::OkOr => "okOr",
      Self::MapErr => "mapErr",
      Self::Ok => "ok",
      Self::Err => "err",
      Self::IsSome => "isSome",
      Self::IsNone => "isNone",
      Self::IsOk => "isOk",
      Self::IsErr => "isErr",
      Self::Unwrap => "unwrap",
    }
  }

  /// Whether this method exists only on `Result` receivers.
  #[must_use]
  pub const fn is_result_only(self) -> bool {
    matches!(
      self,
      Self::IsOk | Self::IsErr | Self::Ok | Self::Err | Self::MapErr
    )
  }

  /// Whether this method exists only on `Option` receivers.
  #[must_use]
  pub const fn is_option_only(self) -> bool {
    matches!(self, Self::IsSome | Self::IsNone | Self::OkOr)
  }

  /// Whether this method takes no arguments.
  #[must_use]
  pub const fn is_zero_arg(self) -> bool {
    // The predicates, the `Result`-to-`Option` projections, and
    // `unwrap`.
    matches!(
      self,
      Self::IsSome | Self::IsNone | Self::IsOk | Self::IsErr | Self::Ok | Self::Err | Self::Unwrap
    )
  }

  /// The argument count this method takes (zero or one).
  #[must_use]
  pub const fn arity(self) -> usize {
    if self.is_zero_arg() { 0 } else { 1 }
  }

  /// Whether an `Extern` receiver takes this method as the
  /// nullable-domain guard (`Option<Extern>`): the `isSome`/`isNone`
  /// predicates and `unwrapOr`.
  #[must_use]
  pub const fn is_extern_guard(self) -> bool {
    matches!(self, Self::IsSome | Self::IsNone | Self::UnwrapOr)
  }
}

#[cfg(test)]
mod tests {
  use super::IntrinsicCallKind;

  const ALL: [IntrinsicCallKind; 15] = [
    IntrinsicCallKind::UnwrapOr,
    IntrinsicCallKind::UnwrapOrElse,
    IntrinsicCallKind::Expect,
    IntrinsicCallKind::Map,
    IntrinsicCallKind::AndThen,
    IntrinsicCallKind::OrElse,
    IntrinsicCallKind::OkOr,
    IntrinsicCallKind::MapErr,
    IntrinsicCallKind::Ok,
    IntrinsicCallKind::Err,
    IntrinsicCallKind::IsSome,
    IntrinsicCallKind::IsNone,
    IntrinsicCallKind::IsOk,
    IntrinsicCallKind::IsErr,
    IntrinsicCallKind::Unwrap,
  ];

  #[test]
  fn name_round_trips_through_from_method() {
    for kind in ALL {
      assert_eq!(IntrinsicCallKind::from_method(kind.name()), Some(kind));
    }
    assert_eq!(IntrinsicCallKind::from_method("push"), None);
    assert_eq!(IntrinsicCallKind::from_method(""), None);
  }

  #[test]
  fn owner_partitions_and_arity_match_the_method_tables() {
    for kind in ALL {
      assert!(!(kind.is_result_only() && kind.is_option_only()));
      assert_eq!(kind.arity(), usize::from(!kind.is_zero_arg()));
    }
    assert_eq!(ALL.iter().filter(|kind| kind.is_result_only()).count(), 5);
    assert_eq!(ALL.iter().filter(|kind| kind.is_option_only()).count(), 3);
    assert_eq!(ALL.iter().filter(|kind| kind.is_zero_arg()).count(), 7);
    assert!(IntrinsicCallKind::IsSome.is_extern_guard());
    assert!(IntrinsicCallKind::IsNone.is_extern_guard());
    assert!(IntrinsicCallKind::UnwrapOr.is_extern_guard());
    assert!(!IntrinsicCallKind::Map.is_extern_guard());
  }
}
