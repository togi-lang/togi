use togi_db::Diagnostic;
use togi_syntax::TextRange;

use crate::{
  EffectAliasItem,
  EffectItem,
  EffectTermHir,
  EnumItem,
  ExportAllItem,
  ExportDefaultItem,
  ExportNamedItem,
  ImportItem,
  ItemId,
  Param,
  StructItem,
  Type,
  TypeAliasItem,
  TypeId,
  UnsupportedItem,
  id_index,
};

/// One item of a module, in source order. Bodies are not part of the item
/// tree: `function_body` lowers them on demand, so editing a body does not
/// touch the tree its importers depend on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Item {
  /// A top-level `fn` declaration.
  Function(FnItem),
  /// A top-level statement (`let`, assignment or expression statement).
  TopLevel(TopLevelItem),
  /// An `import` declaration. Its bindings are recorded for name resolution
  /// and checked and emitted against the target module (ADR-0031).
  Import(ImportItem),
  /// An `export { … }` declaration, exporting local names or re-exporting
  /// them from another module (`source` is set for the re-export form).
  ExportNamed(ExportNamedItem),
  /// An `export * …` declaration (`name` is set for `export * as ns`).
  ExportAll(ExportAllItem),
  /// An `export default expr` declaration (ADR-0018); the expression is
  /// its body (see `function_body`).
  ExportDefault(ExportDefaultItem),
  /// A `struct` declaration. Erased from JavaScript; construction is a
  /// neutral call/path form that name resolution classifies (see
  /// [`ResolvedBody`]).
  Struct(StructItem),
  /// An `enum` declaration. Erased from JavaScript; variants are neutral
  /// call/path forms that name resolution classifies (ADR-0020/0021).
  Enum(EnumItem),
  /// A `type` alias declaration.
  TypeAlias(TypeAliasItem),
  /// An `effect` declaration (ADR-0016): its operations are values in
  /// the module's value namespace.
  Effect(EffectItem),
  /// An `effect alias` declaration (`effect App = Async + Log`).
  EffectAlias(EffectAliasItem),
  /// Anything not lowered yet; the diagnostic lives in
  /// [`ModuleItemTreeSourceMap::diagnostics`].
  Unsupported(UnsupportedItem),
}

impl Item {
  /// This item's ID.
  #[must_use]
  pub const fn id(&self) -> ItemId {
    match self {
      Self::Function(item) => item.id,
      Self::TopLevel(item) => item.id,
      Self::Import(item) => item.id,
      Self::ExportNamed(item) => item.id,
      Self::ExportAll(item) => item.id,
      Self::ExportDefault(item) => item.id,
      Self::Struct(item) => item.id,
      Self::Enum(item) => item.id,
      Self::TypeAlias(item) => item.id,
      Self::Effect(item) => item.id,
      Self::EffectAlias(item) => item.id,
      Self::Unsupported(item) => item.id,
    }
  }
}

/// A `fn` declaration's signature: everything but the body.
#[allow(
  clippy::struct_excessive_bools,
  reason = "exported, is_test, is_total and is_block are independent declaration facts"
)]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FnItem {
  /// The item's ID.
  pub id: ItemId,
  /// The function name (the method name for a method declaration).
  pub name: String,
  /// The `Type::` receiver when this is a method or associated
  /// function declaration (`fn Type::name(…)`); `None` for a plain
  /// function.
  pub receiver: Option<MethodReceiver>,
  /// Parameters, in order. Their type annotations index the item tree's
  /// type arena.
  pub params: Vec<Param>,
  /// Whether declared `export`.
  pub exported: bool,
  /// The `->` return type, if any.
  pub return_type: Option<TypeId>,
  /// Whether the body is a block (`{ … }`) rather than an expression
  /// body (`= expr`). An exported block-body function with no `->`
  /// return type defaults to `-> ()` (see `togi_types` signatures);
  /// an exported expression-body function must still write one.
  pub is_block: bool,
  /// The declared effect row (`with …`), if written; its type
  /// arguments index the item tree's type arena.
  pub effects: Option<Vec<EffectTermHir>>,
  /// Generic parameter names (`<T, E>`), which bind in the type namespace
  /// for this item's signature and body.
  pub generic_params: Vec<String>,
  /// The built-in bounds declared on each generic parameter, parallel
  /// to [`FnItem::generic_params`] (empty for an unbounded parameter).
  pub generic_bounds: Vec<Vec<BuiltinBound>>,
  /// Whether declared `#[test]` (ADR-0032): a test function, omitted
  /// from normal emission and emitted by `togi test`.
  pub is_test: bool,
  /// Whether declared `#[total]` (ADR-0029).
  pub is_total: bool,
  /// The `#[decreases(...)]` argument text (ADR-0029), as written,
  /// when declared.
  pub decreases: Option<String>,
}

/// A built-in bound a generic parameter may declare (`<T: Eq + Ord>`).
///
/// The same four names as the corresponding derives. A type satisfies a
/// bound when it is a scalar, a collection of satisfying types, or
/// derives it (checked in `togi_types`, not here).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltinBound {
  /// `Eq`: structural `==`/`!=`.
  Eq,
  /// `Ord`: total ordering (`<`, `<=`, `>`, `>=`, sorting).
  Ord,
  /// `Hash`: usable as a hash key.
  Hash,
  /// `Inspect`: renderable as a string (`Type::inspect`).
  Inspect,
}

impl BuiltinBound {
  /// The bound named `Eq`, `Ord`, `Hash` or `Inspect`, if `name` is one.
  #[must_use]
  pub fn from_name(name: &str) -> Option<Self> {
    match name {
      "Eq" => Some(Self::Eq),
      "Ord" => Some(Self::Ord),
      "Hash" => Some(Self::Hash),
      "Inspect" => Some(Self::Inspect),
      _ => None,
    }
  }

  /// The name as written in source (`Eq`, `Ord`, `Hash` or `Inspect`).
  #[must_use]
  pub const fn as_str(self) -> &'static str {
    match self {
      Self::Eq => "Eq",
      Self::Ord => "Ord",
      Self::Hash => "Hash",
      Self::Inspect => "Inspect",
    }
  }
}

/// The built-in derives a `#[derive(...)]` attribute requested
/// (ADR-0009): a fixed set, no user-defined derives.
#[allow(
  clippy::struct_excessive_bools,
  reason = "eight independent derive traits, one flag each"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DeriveFlags {
  /// `Eq`: structural `==`/`!=`.
  pub eq: bool,
  /// `Ord`: total ordering (fields in order, variants in declaration
  /// order); recorded here, emitted by codegen.
  pub ord: bool,
  /// `Inspect`: `Type::inspect(value) -> String`.
  pub inspect: bool,
  /// `Decode`: `Type::decode(raw) -> Result<Type, String>`.
  pub decode: bool,
  /// `Encode`: `Type::encode(value) -> Unknown`.
  pub encode: bool,
  /// `Default`: `Type$default() -> Type` (ADR-0009).
  pub default: bool,
  /// `Hash`: `Type$hash(value) -> Int` (ADR-0009).
  pub hash: bool,
  /// `Arbitrary`: `sumu test` generates values of this type for
  /// property-test parameters (ADR-0009, ADR-0032). Unlike the other
  /// derives it emits no JavaScript function.
  pub arbitrary: bool,
}

impl FnItem {
  /// Whether this item is a method or associated function declaration.
  #[must_use]
  pub const fn is_method(&self) -> bool {
    self.receiver.is_some()
  }

  /// Whether the first parameter is `self` (a method, as opposed to an
  /// associated function without a receiver value).
  #[must_use]
  pub fn has_self(&self) -> bool {
    self.receiver.is_some()
      && self
        .params
        .first()
        .is_some_and(|param| param.name == "self")
  }

  /// The JavaScript name of this item: the plain name for a function,
  /// `Type$name` for a method (the provisional emission shape of ADR-0005).
  #[must_use]
  pub fn js_name(&self) -> String {
    self.receiver.as_ref().map_or_else(
      || self.name.clone(),
      |receiver| format!("{}${}", receiver.base_name(), self.name),
    )
  }

  /// Whether this item is exported from its module as a JavaScript
  /// value: a plain `export fn`, an `export fn Type::name`, or any
  /// method (exported or not) of an exported type — an exported
  /// type's methods are exported under their `Type$name` name.
  #[must_use]
  pub fn is_exported_value(&self, tree: &ModuleItemTree) -> bool {
    if self.is_method() {
      let type_exported = self.receiver.as_ref().is_some_and(|receiver| {
        let base = receiver.base_name();
        tree.items.iter().any(|item| match item {
          Item::Struct(item) => item.name == base && item.exported,
          Item::Enum(item) => item.name == base && item.exported,
          _ => false,
        })
      });
      self.exported || type_exported
    } else {
      self.exported
    }
  }
}

/// The `Type::` receiver of a method declaration (`fn Type::name(…)`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodReceiver {
  /// The receiver type as written, in the item tree's type arena
  /// (a reference type: `Pair`, `Pair<T>`, …).
  pub ty: TypeId,
  /// The receiver's name path segments as written (`["Pair"]`,
  /// `["shapes", "Shape"]`).
  pub names: Vec<String>,
  /// The receiver's written type arguments, in the item tree's arena.
  pub args: Vec<TypeId>,
  /// The bounds written on each receiver type argument
  /// (`fn Bag<T: Inspect>::describe(self)`), parallel to
  /// [`MethodReceiver::args`] (empty for an unbounded argument). These
  /// are the method's own narrowing of its receiver type's parameters;
  /// `togi_types` merges them with the type declaration's bounds.
  pub arg_bounds: Vec<Vec<BuiltinBound>>,
}

impl MethodReceiver {
  /// The receiver type's (last) name segment as written.
  #[must_use]
  pub fn base_name(&self) -> &str {
    self.names.last().map_or("", String::as_str)
  }

  /// Whether the receiver names a generic type with no written type
  /// arguments (`fn Pair::swap(…)`), in which case the type's own
  /// parameters are in scope for the method.
  #[must_use]
  pub const fn has_written_args(&self) -> bool {
    !self.args.is_empty()
  }
}

/// A top-level statement item.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TopLevelItem {
  /// The item's ID.
  pub id: ItemId,
}

/// A module's items and names, without bodies and without any CST positions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModuleItemTree {
  /// Every item in source order.
  pub items: Vec<Item>,
  /// The module's type arena; item signatures reference it by [`TypeId`].
  pub types: Vec<Type>,
}

impl ModuleItemTree {
  /// The type with this ID.
  ///
  /// # Panics
  ///
  /// If `id` was not minted by this tree's lowering.
  #[must_use]
  pub fn ty(&self, id: TypeId) -> &Type {
    &self.types[id_index(id.0)]
  }
}

/// A module item tree plus its source map: the full result of lowering a
/// module's items.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModuleItemTreeWithSourceMap {
  /// The position-free item tree.
  pub tree: ModuleItemTree,
  /// Every CST position the tree was lowered from.
  pub source_map: ModuleItemTreeSourceMap,
}

/// All CST positions for a module's items, parallel to the item tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModuleItemTreeSourceMap {
  /// `togi/unsupported` diagnostics for items (and `fn` headers) outside the
  /// subset, in source order.
  pub diagnostics: Vec<Diagnostic>,
  /// Per-item positions, parallel to [`ModuleItemTree::items`].
  pub items: Vec<ItemSourceMap>,
  /// CST ranges of the item tree's type arena, parallel to
  /// [`ModuleItemTree::types`]. A reference type's range is its first name
  /// token, which is where unresolved-type diagnostics point.
  pub type_ranges: Vec<TextRange>,
}

impl ModuleItemTreeSourceMap {
  /// The positions of the item with this ID.
  ///
  /// # Panics
  ///
  /// If `id` was not minted by this tree's lowering.
  #[must_use]
  pub fn item(&self, id: ItemId) -> &ItemSourceMap {
    &self.items[id.index()]
  }

  /// The CST range of the type with this ID.
  ///
  /// # Panics
  ///
  /// If `id` was not minted by this tree's lowering.
  #[must_use]
  pub fn type_range(&self, id: TypeId) -> TextRange {
    self.type_ranges[id_index(id.0)]
  }
}

/// The CST positions of one item.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ItemSourceMap {
  /// The whole declaration's range.
  pub range: TextRange,
  /// The declared name token's range (`fn`/`struct`/`enum`/`type` items).
  pub name: Option<TextRange>,
  /// The `Type` of a method receiver (`fn Type::name`), for receiver
  /// diagnostics; `None` for non-methods.
  pub receiver: Option<TextRange>,
  /// Parameter name ranges, parallel to the item's parameters.
  pub params: Vec<TextRange>,
  /// Generic parameter name ranges, parallel to the item's generic params.
  pub generic_params: Vec<TextRange>,
  /// Imported local-name ranges, parallel to the item's import bindings.
  pub imports: Vec<TextRange>,
  /// Exported specifier name ranges, parallel to an `export { … }` item's
  /// specifiers (the imported/local name token).
  pub specifiers: Vec<TextRange>,
  /// The module source string's range, for an import or re-export item.
  pub source: Option<TextRange>,
  /// Field-name ranges of a `struct`/`enum` item: one inner vec per
  /// variant for an enum (parallel to its variants' fields), one inner
  /// vec for a struct. A bare field's range is the whole field.
  pub field_ranges: Vec<Vec<TextRange>>,
  /// Variant-name ranges of an `enum` item, parallel to its variants.
  pub variant_ranges: Vec<TextRange>,
  /// The declared effect row's whole range (`with …`) of a `fn` item,
  /// when written.
  pub effects: Option<TextRange>,
  /// The range of the last signature element written before an effect
  /// row would go (the return type, else the parameters) of a `fn`
  /// item: the missing-effects fix inserts after it.
  pub signature_tail: Option<TextRange>,
  /// The `#[tag('…')]` string token's range, when the item is an enum
  /// with an explicit tag.
  pub tag: Option<TextRange>,
}

/// A module's exported names, fully expanded through re-exports
/// (`lowering::exports::module_exports`).
///
/// Position-free like the rest of HIR, so an edit to a body leaves it
/// equal and salsa backdates its importers.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ModuleExports {
  /// Every exported name (value and type, `default` included), in the
  /// order they were brought in, without duplicates.
  pub names: Vec<String>,
  /// The exported names that carry a JavaScript value: `fn`s, top-level
  /// `let`s, `export default` expressions, and re-exports of those.
  /// Type declarations are erased from `.js`, so they are not here.
  pub value_names: Vec<String>,
  /// The exported names that carry a type: `struct`/`enum` names and
  /// type aliases (and re-exports of those).
  pub type_names: Vec<String>,
  /// Whether an `export *` (or an unresolved target) may bring in names
  /// this table cannot list; importers then skip the missing-export
  /// check for names not found above.
  pub has_unknown_star: bool,
}

impl ModuleExports {
  /// Whether `name` is exported by this module in either namespace.
  #[must_use]
  pub fn exports(&self, name: &str) -> bool {
    self.has_unknown_star || self.names.iter().any(|exported| exported == name)
  }

  /// Whether `name` is exported as a JavaScript value.
  #[must_use]
  pub fn exports_value(&self, name: &str) -> bool {
    self.value_names.iter().any(|exported| exported == name)
  }
}
