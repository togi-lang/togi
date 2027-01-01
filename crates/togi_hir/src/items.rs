use crate::{BuiltinBound, DeriveFlags, ItemId, Param, TypeId};

/// One local binding an `import` introduces.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImportBinding {
  /// The exported name in the source module (`default` for a default
  /// import, `*` for a namespace import).
  pub imported: String,
  /// The local name the binding is usable under (the alias if renamed).
  pub local: String,
  /// Which import form introduced it.
  pub kind: ImportBindingKind,
}

/// Which `import` form introduced a binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImportBindingKind {
  /// `import Name from '…'`.
  Default,
  /// `import { name } from '…'`.
  Named,
  /// `import * as Name from '…'`.
  Namespace,
}

/// An `import` declaration. Imports bind in both namespaces (ADR-0023).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImportItem {
  /// The item's ID.
  pub id: ItemId,
  /// The local bindings, in source order (empty for a side-effect import).
  pub bindings: Vec<ImportBinding>,
  /// The module specifier text, decoded, e.g. `./a.tg`.
  pub source: Option<String>,
}

/// One specifier of an `export { … }` declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExportSpecifierItem {
  /// The local or the name imported from the source module for a
  /// re-export (`default` included).
  pub name: String,
  /// The exported name (`as …`), or `None` when it is `name` itself.
  pub alias: Option<String>,
}

impl ExportSpecifierItem {
  /// The exported name: the alias when written, else `name`.
  #[must_use]
  pub fn exported(&self) -> &str {
    self.alias.as_deref().unwrap_or(&self.name)
  }
}

/// An `export { … }` declaration (ADR-0018).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExportNamedItem {
  /// The item's ID.
  pub id: ItemId,
  /// The specifiers, in source order.
  pub specifiers: Vec<ExportSpecifierItem>,
  /// The re-export source, decoded, when written (`from '…'`).
  pub source: Option<String>,
}

/// An `export * …` declaration (ADR-0018).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExportAllItem {
  /// The item's ID.
  pub id: ItemId,
  /// The namespace name for `export * as ns from '…'`.
  pub name: Option<String>,
  /// The module specifier text, decoded.
  pub source: Option<String>,
}

/// An `export default expr` declaration (ADR-0018).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExportDefaultItem {
  /// The item's ID.
  pub id: ItemId,
}

/// A `struct` declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StructItem {
  /// The item's ID.
  pub id: ItemId,
  /// The struct name.
  pub name: String,
  /// Whether declared `export`.
  pub exported: bool,
  /// Generic parameter names.
  pub generic_params: Vec<String>,
  /// The built-in bounds declared on each generic parameter, parallel
  /// to `generic_params`.
  pub generic_bounds: Vec<Vec<BuiltinBound>>,
  /// Fields, in declaration order; a bare field type (newtype) has no name.
  pub fields: Vec<TypeField>,
  /// The `#[derive(...)]` traits requested on this struct.
  pub derives: DeriveFlags,
  /// `#[invariant(...)]` argument texts (ADR-0029), as written, in
  /// source order.
  pub invariants: Vec<String>,
}

/// An `enum` declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumItem {
  /// The item's ID.
  pub id: ItemId,
  /// The enum name.
  pub name: String,
  /// Whether declared `export`.
  pub exported: bool,
  /// Generic parameter names.
  pub generic_params: Vec<String>,
  /// The built-in bounds declared on each generic parameter, parallel
  /// to `generic_params`.
  pub generic_bounds: Vec<Vec<BuiltinBound>>,
  /// The discriminant key for variants with data: `type` by default, or
  /// the `#[tag('…')]` argument (ADR-0020).
  pub tag: String,
  /// Variants, in declaration order.
  pub variants: Vec<EnumVariant>,
  /// The `#[derive(...)]` traits requested on this enum.
  pub derives: DeriveFlags,
}

/// One enum variant.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumVariant {
  /// The variant name.
  pub name: String,
  /// Fields, in declaration order; a bare field type has no name.
  pub fields: Vec<TypeField>,
}

/// One named-or-bare field of a `struct` or enum variant.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeField {
  /// The field if written (`x: Number`).
  pub name: Option<String>,
  /// The field's type, in the owning arena.
  pub ty: TypeId,
}

/// A `type` alias declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeAliasItem {
  /// The item's ID.
  pub id: ItemId,
  /// The alias name.
  pub name: String,
  /// Whether declared `export`.
  pub exported: bool,
  /// Generic parameter names.
  pub generic_params: Vec<String>,
  /// The built-in bounds declared on each generic parameter, parallel
  /// to `generic_params`.
  pub generic_bounds: Vec<Vec<BuiltinBound>>,
  /// The aliased type, in the item tree's type arena.
  pub ty: TypeId,
}

/// One term of an effect row as written (`Log`, `State<String>`, or the
/// effect variable `e`): a name with type arguments in the owning
/// arena. Lowering is neutral about what the name resolves to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EffectTermHir {
  /// The effect name (or lowercase effect variable) as written.
  pub name: String,
  /// Type arguments, in the owning arena.
  pub args: Vec<TypeId>,
}

/// An `effect` declaration (ADR-0016).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EffectItem {
  /// The item's ID.
  pub id: ItemId,
  /// The effect name.
  pub name: String,
  /// Whether declared `export` (the effect and its operations are
  /// exported).
  pub exported: bool,
  /// Generic parameter names (`<S>`) if the effect is generic.
  pub generic_params: Vec<String>,
  /// The built-in bounds declared on each generic parameter, parallel
  /// to `generic_params`.
  pub generic_bounds: Vec<Vec<BuiltinBound>>,
  /// Operations, in declaration order.
  pub operations: Vec<EffectOperation>,
}

/// One operation of an [`EffectItem`]: a `fn` operation (plain handler
/// clause) or a `ctl` operation (one-shot `resume`, ADR-0016).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EffectOperation {
  /// The operation name (a value in the module's value namespace).
  pub name: String,
  /// Whether declared `ctl`.
  pub ctl: bool,
  /// Parameters, in order; their types index the item tree's arena.
  pub params: Vec<Param>,
  /// The `->` return type, if any.
  pub return_type: Option<TypeId>,
  /// The declared native-effect row (`with Async`, `with Js`, ADR-0016),
  /// in the item tree's arena; empty when none is written.
  pub effects: Vec<EffectTermHir>,
}

/// An `effect alias` declaration (`effect App = Async + Js + Log`,
/// ADR-0007), expanded where used.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EffectAliasItem {
  /// The item's ID.
  pub id: ItemId,
  /// The alias name.
  pub name: String,
  /// Whether declared `export`.
  pub exported: bool,
  /// Generic parameter names (`<S>`), if the alias is generic.
  pub generic_params: Vec<String>,
  /// The built-in bounds declared on each generic parameter, parallel
  /// to `generic_params`.
  pub generic_bounds: Vec<Vec<BuiltinBound>>,
  /// The aliased row terms, in the item tree's arena.
  pub effects: Vec<EffectTermHir>,
}

/// An item outside the lowered subset.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnsupportedItem {
  /// The item's ID.
  pub id: ItemId,
  /// What kind of item it is, e.g. `struct declarations`.
  pub kind: String,
}
