use togi_db::dts_surface;

/// A parsed ADR-0028 `@togi` `.d.ts` interface: the interface-format
/// version from the `/** @togi-interface <n> */` header and every
/// exported declaration's `@togi` tag, in source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TogiDtsInterface {
  /// Interface-format version (the `<n>` in `@togi-interface <n>`).
  pub version: u32,
  /// Every `@togi …` declaration tag, in source order.
  pub items: Vec<TogiDtsItem>,
}

/// One declaration recovered from an `@togi` tag: the exact togi
/// signature text after `@togi`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TogiDtsItem {
  /// An exported function or method (`fn name(…) -> …`).
  Fn {
    /// Exact togi signature.
    signature: String,
  },
  /// An exported struct (`struct Name …`).
  Struct {
    /// Exact togi signature.
    signature: String,
  },
  /// An exported enum (`enum Name …`).
  Enum {
    /// Exact togi signature.
    signature: String,
  },
  /// An exported effect (`effect Name …`).
  Effect {
    /// Exact togi signature.
    signature: String,
  },
  /// An exported type alias (`type Name = …`).
  TypeAlias {
    /// Exact togi signature.
    signature: String,
  },
}

impl TogiDtsItem {
  /// The exact togi signature text of this declaration.
  #[must_use]
  pub fn signature(&self) -> &str {
    match self {
      Self::Fn { signature }
      | Self::Struct { signature }
      | Self::Enum { signature }
      | Self::Effect { signature }
      | Self::TypeAlias { signature } => signature,
    }
  }

  /// The declaration's name (the identifier after its keyword,
  /// skipping any leading `#[…]` attributes), if parseable.
  #[must_use]
  pub fn name(&self) -> Option<&str> {
    dts_surface::decl_name(self.signature())
  }

  /// The effect names in a function's `with …` row (generic
  /// arguments dropped), in written order. Empty for non-function
  /// items and for functions without a row.
  #[must_use]
  pub fn effects(&self) -> Vec<String> {
    if !matches!(self, Self::Fn { .. }) {
      return Vec::new();
    }
    let Some(row) = fn_effect_row_text(self.signature()) else {
      return Vec::new();
    };
    dts_surface::split_top_level_plain(row, '+')
      .into_iter()
      .filter_map(|part| {
        let part = part.trim_start();
        let end = part
          .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
          .unwrap_or(part.len());
        let name = &part[.. end];
        if name.is_empty() {
          None
        } else {
          Some(name.to_owned())
        }
      })
      .collect()
  }
}

/// Parses an emitted `.d.ts` back into structured declarations.
///
/// Returns `None` without an `@togi-interface <n>` header;
/// otherwise every `@togi …` tag in source order. Unknown tag
/// shapes (not `fn`/`struct`/`enum`/`effect`/`type`) are skipped.
#[must_use]
pub fn parse_togi_dts_interface(dts: &str) -> Option<TogiDtsInterface> {
  let version = dts_surface::interface_version(dts, false)?;
  let items = dts_surface::togi_tag_bodies(dts)
    .into_iter()
    .filter_map(classify_togi_signature)
    .collect();
  Some(TogiDtsInterface { version, items })
}

/// Classifies one `@togi` tag body by its leading keyword (after any
/// `#[derive(…)]`/`#[tag(…)]` attributes).
fn classify_togi_signature(signature: &str) -> Option<TogiDtsItem> {
  let body = dts_surface::strip_attrs(signature);
  let signature = signature.trim().to_owned();
  if dts_surface::starts_with_keyword(body, "fn") {
    Some(TogiDtsItem::Fn { signature })
  } else if dts_surface::starts_with_keyword(body, "struct") {
    Some(TogiDtsItem::Struct { signature })
  } else if dts_surface::starts_with_keyword(body, "enum") {
    Some(TogiDtsItem::Enum { signature })
  } else if dts_surface::starts_with_keyword(body, "effect") {
    Some(TogiDtsItem::Effect { signature })
  } else if dts_surface::starts_with_keyword(body, "type") {
    Some(TogiDtsItem::TypeAlias { signature })
  } else {
    None
  }
}

/// The `with …` row text of a `fn` signature: the text after the
/// top-level ` with ` following the return type, if any.
fn fn_effect_row_text(signature: &str) -> Option<&str> {
  let body = dts_surface::strip_attrs(signature);
  // Skip the parameter list so a nested function type's row in a
  // parameter is not mistaken for this function's row.
  let open = body.find('(')?;
  let close = dts_surface::matching(body, open, '(', ')')?;
  let after_params = &body[close + 1 ..];
  let arrow = after_params.find("->")?;
  let ret = &after_params[arrow + "->".len() ..];
  let with = dts_surface::find_top_level_str(ret, " with ")?;
  Some(ret[with + " with ".len() ..].trim())
}
