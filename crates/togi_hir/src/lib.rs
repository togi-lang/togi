//! HIR: the lowering of a module's CST into an item tree plus per-body
//! expression/pattern/type arenas (ADR-0035: HIR stores only position-free
//! data, never tree nodes or text ranges, so it can be `Eq + Hash`, live in
//! salsa memos, and be backdated when an edit only shifts text).
//!
//! Every CST position lives in a sibling source map:
//! [`module_item_tree_with_source_map`] returns a [`ModuleItemTree`] plus a
//! [`ModuleItemTreeSourceMap`], `function_body_with_source_map` returns a
//! [`Body`] plus a [`BodySourceMap`], and the plain queries
//! (`module_item_tree`, `function_body`) project the position-free half. An
//! edit that only adds a comment above a function therefore leaves the plain
//! results equal and salsa backdates everything downstream of them; only
//! consumers of the source maps (diagnostics, codegen spans) re-run.
//!
//! The lowered subset is still growing by ticket: `fn` items (block or
//! `= expr` bodies), parameters with type annotations, closures with both
//! body forms, blocks/`let`-`else`/`for`/`while`/`break`/`continue`/
//! `return` statements, all binary/unary operators and `|>`, plain and
//! interpolated strings, all number literal forms, booleans, records,
//! arrays, tuples, `if`/`unsafe` expressions, `new`, index access, tuple/
//! record/literal patterns, top-level `let`/assignment/expression
//! statements, and the type level (`struct`/`enum`/alias declarations,
//! imports) far enough to resolve names. Struct/enum construction and
//! matching (including the built-in `Option`/`Result`), `match`, `?`,
//! `.try` and `.await` are lowered.
//! Everything else becomes a `togi/unsupported` diagnostic (in the relevant
//! source map) and an `Unsupported` HIR node, never a panic.

mod body;
mod expr;
mod item_tree;
mod items;
mod lowering;
mod pattern;
mod resolution;
mod resolved;
mod statement;
mod type_ref;

pub use crate::{
  body::{
    Body,
    BodySourceMap,
    BodyWithSourceMap,
    CastSite,
    ContractClause,
    LoopInvariant,
    RefinementGuard,
    RefinementTarget,
  },
  expr::{
    BinaryOp,
    Expr,
    HandlerClause,
    JsxAttribute,
    JsxTag,
    MatchArm,
    RecordField,
    UnaryOp,
    is_tuple_index_name,
    parse_tuple_index,
  },
  item_tree::{
    BuiltinBound,
    DeriveFlags,
    FnItem,
    Item,
    ItemSourceMap,
    MethodReceiver,
    ModuleExports,
    ModuleItemTree,
    ModuleItemTreeSourceMap,
    ModuleItemTreeWithSourceMap,
    TopLevelItem,
  },
  items::{
    EffectAliasItem,
    EffectItem,
    EffectOperation,
    EffectTermHir,
    EnumItem,
    EnumVariant,
    ExportAllItem,
    ExportDefaultItem,
    ExportNamedItem,
    ExportSpecifierItem,
    ImportBinding,
    ImportBindingKind,
    ImportItem,
    StructItem,
    TypeAliasItem,
    TypeField,
    UnsupportedItem,
  },
  lowering::{
    function_body,
    function_body_with_source_map,
    lower_expr_snippet,
    module_diagnostics,
    module_exports,
    module_item_tree,
    module_item_tree_with_source_map,
  },
  pattern::{
    ArrayPatternElement,
    CallArg,
    ConstructorKind,
    ConstructorTarget,
    LiteralPattern,
    NumberConstant,
    PathVariantField,
    Pattern,
    RecordPatternField,
    VariantPatternField,
    VariantPatternInfo,
  },
  resolution::{
    BUILTIN_TYPES,
    JS_GLOBAL_TYPES,
    JS_GLOBALS,
    STD_EFFECTS,
    is_js_global_type,
    resolve_body,
    resolve_module,
    write_root_ranges,
  },
  resolved::{
    DerivedKind,
    DerivedTarget,
    JS_RESERVED_WORDS,
    MethodTarget,
    ModuleResolution,
    NeverKind,
    OperationTarget,
    ResolvedBody,
    ResolvedExpr,
    ResolvedPattern,
    WriteCapture,
    WriteRoot,
    WriteRootKind,
    is_js_reserved_word,
    js_binding_base,
    js_binding_candidate,
  },
  statement::{ForIterable, IfCondition, Statement},
  type_ref::{Param, Type},
};

/// Index of an item within its module's item tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(
  /// The index.
  pub u32,
);

impl ItemId {
  /// The item at this ID in `tree`, if it exists.
  #[must_use]
  pub fn get<'a>(&self, tree: &'a ModuleItemTree) -> Option<&'a Item> {
    tree.items.get(self.index())
  }

  /// The numeric index.
  #[must_use]
  pub fn index(self) -> usize {
    usize::try_from(self.0).unwrap_or(usize::MAX)
  }
}

/// Index of an expression within a body's arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExprId(
  /// The index.
  pub u32,
);

impl ExprId {
  /// The numeric index.
  #[must_use]
  pub fn index(self) -> usize {
    usize::try_from(self.0).unwrap_or(usize::MAX)
  }
}

/// Index of a pattern within a body's arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PatternId(
  /// The index.
  pub u32,
);

impl PatternId {
  /// The numeric index.
  #[must_use]
  pub fn index(self) -> usize {
    usize::try_from(self.0).unwrap_or(usize::MAX)
  }
}

/// Index of a type within a type arena (the item tree's or a body's).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeId(
  /// The index.
  pub u32,
);

impl TypeId {
  /// The numeric index.
  #[must_use]
  pub fn index(self) -> usize {
    usize::try_from(self.0).unwrap_or(usize::MAX)
  }
}

/// The JavaScript spelling of a number literal: a decimal with leading
/// zeros (`0123n`, `0_0`) is a syntax error there, so they are dropped.
/// Prefixed (`0x1f`) and fractional (`0.5`) forms are unchanged.
#[must_use]
pub fn js_number_text(raw: &str) -> &str {
  let mut rest = raw;
  while let Some(next) = rest.strip_prefix('0') {
    let next = next.trim_start_matches('_');
    if !next.starts_with(|character: char| character.is_ascii_digit()) {
      break;
    }
    rest = next;
  }
  rest
}

/// Whether `specifier` names a togi module inside the package.
///
/// That is a relative path (`./…` or `../…`) ending in `.tg` or `.tgx`
/// (ADR-0031). Anything else — a bare package (`react`), a `node:` module,
/// a non-togi relative path (`./styles.css`) — passes through unchecked.
#[must_use]
pub fn is_togi_specifier(specifier: &str) -> bool {
  (specifier.starts_with("./") || specifier.starts_with("../"))
    && std::path::Path::new(specifier)
      .extension()
      .is_some_and(|ext| ext.eq_ignore_ascii_case("tg") || ext.eq_ignore_ascii_case("tgx"))
}

/// The package-relative path a relative togi `specifier` names.
///
/// `.` and `..` segments are folded lexically (`..` past the package root
/// is kept, so the result simply matches no file). `None` for a specifier
/// that is not a relative togi path (see [`is_togi_specifier`]).
#[must_use]
pub fn resolve_togi_specifier(from_path: &str, specifier: &str) -> Option<String> {
  if !is_togi_specifier(specifier) {
    return None;
  }
  let mut segments: Vec<&str> = from_path
    .rsplit_once('/')
    .map_or_else(Vec::new, |(dir, _)| dir.split('/').collect());
  for segment in specifier.split('/') {
    match segment {
      "" | "." => {},
      ".." =>
        if matches!(segments.last().copied(), Some("..") | None) {
          segments.push("..");
        } else {
          segments.pop();
        },
      segment => segments.push(segment),
    }
  }
  Some(segments.join("/"))
}

/// The JavaScript specifier for `specifier`: a relative `.tg`/`.tgx` path
/// rewritten to `.js` (ADR-0031), everything else unchanged.
#[must_use]
pub fn rewrite_specifier(specifier: &str) -> String {
  specifier
    .strip_suffix(".tgx")
    .or_else(|| specifier.strip_suffix(".tg"))
    .map_or_else(|| specifier.to_owned(), |stem| format!("{stem}.js"))
}

fn id_index(id: u32) -> usize {
  usize::try_from(id).unwrap_or(usize::MAX)
}

/// Crate name.
pub const NAME: &str = "togi_hir";

/// Returns the crate name.
#[must_use]
pub const fn name() -> &'static str {
  NAME
}

#[cfg(test)]
mod tests {
  use super::name;

  #[test]
  fn js_number_text_drops_leading_zeros_only() {
    for (raw, expected) in [
      ("0123n", "123n"),
      ("0_0n", "0n"),
      ("000", "0"),
      ("0_1_000", "1_000"),
      ("00.5", "0.5"),
      ("0", "0"),
      ("0n", "0n"),
      ("0.5", "0.5"),
      ("0x0f", "0x0f"),
      ("0e5", "0e5"),
      ("100", "100"),
    ] {
      assert_eq!(super::js_number_text(raw), expected, "{raw}");
    }
  }

  #[test]
  fn name_is_stable() {
    assert_eq!(name(), "togi_hir");
  }

  #[test]
  fn specifiers_resolve_inside_the_package() {
    use super::{is_togi_specifier, resolve_togi_specifier, rewrite_specifier};

    assert!(is_togi_specifier("./a.tg"));
    assert!(is_togi_specifier("../lib/b.tgx"));
    assert!(!is_togi_specifier("react"));
    assert!(!is_togi_specifier("node:fs"));
    assert!(!is_togi_specifier("./styles.css"));
    assert!(!is_togi_specifier("a.tg"));

    assert_eq!(
      resolve_togi_specifier("main.tg", "./a.tg").as_deref(),
      Some("a.tg")
    );
    assert_eq!(
      resolve_togi_specifier("src/main.tg", "./sub/../a.tg").as_deref(),
      Some("src/a.tg")
    );
    assert_eq!(
      resolve_togi_specifier("src/deep/main.tg", "../../a.tg").as_deref(),
      Some("a.tg")
    );
    assert_eq!(
      resolve_togi_specifier("main.tg", "../a.tg").as_deref(),
      Some("../a.tg")
    );
    assert_eq!(resolve_togi_specifier("main.tg", "react"), None);

    assert_eq!(rewrite_specifier("./a.tg"), "./a.js");
    assert_eq!(rewrite_specifier("../a.tgx"), "../a.js");
    assert_eq!(rewrite_specifier("node:fs"), "node:fs");
    assert_eq!(rewrite_specifier("./styles.css"), "./styles.css");
  }
}
