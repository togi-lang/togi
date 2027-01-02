use super::{BTreeMap, ExprId, PatternId, Type, TypeId};

/// Where a [`TypeIssue`] happened, without any CST range (ranges live in
/// the rangeful diagnostic queries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IssueAt {
  /// An expression in a body arena.
  Expr(ExprId),
  /// A pattern in a body arena.
  Pattern(PatternId),
  /// The `index`-th parameter of the named function whose signature is
  /// being lowered.
  Param(u16),
  /// A parameter of a closure expression.
  ClosureParam {
    /// The closure expression.
    expr: ExprId,
    /// The parameter index.
    index: u16,
  },
  /// A type annotation in a body arena (a `let`/closure annotation).
  BodyType(TypeId),
  /// The `Type` of a method receiver (`fn Type::name`).
  Receiver,
  /// The item being lowered as a whole (its name range is used).
  Item,
}

/// One problem found by signature lowering or body inference, carrying a
/// position-free location (see [`IssueAt`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeIssue {
  /// The stable diagnostic code (`togi/type-mismatch`, …).
  pub code: String,
  /// The diagnostic message (without the code).
  pub message: String,
  /// Where it happened.
  pub at: IssueAt,
  /// Whether the issue is a warning (does not stop emission), rather
  /// than an error.
  pub warning: bool,
}

impl TypeIssue {
  /// Builds an issue.
  #[must_use]
  pub fn new(code: impl Into<String>, message: impl Into<String>, at: IssueAt) -> Self {
    Self {
      code: code.into(),
      message: message.into(),
      at,
      warning: false,
    }
  }

  /// Builds a warning issue.
  #[must_use]
  pub fn warning(code: impl Into<String>, message: impl Into<String>, at: IssueAt) -> Self {
    Self {
      warning: true,
      ..Self::new(code, message, at)
    }
  }
}

/// One lowered function parameter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParamSig {
  /// The parameter name (a fresh `$param<index>` placeholder for a
  /// pattern parameter; see `togi_hir::Param`).
  pub name: String,
  /// Its annotation, lowered; `None` when the parameter is unannotated
  /// (a `togi/missing-annotation` issue is recorded alongside).
  pub ty: Option<Type>,
  /// Whether declared `mut`.
  pub mutable: bool,
  /// The written pattern text for a pattern parameter (diagnostics and
  /// dumps); `None` for a plain name.
  pub pattern_text: Option<String>,
}

/// A lowered function signature.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct FnSignature {
  /// The function name (empty for a non-function item; the method
  /// name for a method).
  pub name: String,
  /// Whether declared `export`.
  pub exported: bool,
  /// The receiver type's name for a method (`Shape` in
  /// `fn Shape::area`); `None` for a plain function.
  pub receiver_type_name: Option<String>,
  /// Whether this method takes `self` as its first parameter.
  pub has_self: bool,
  /// The receiver type's generic parameter names, in scope for the
  /// whole declaration (empty for plain functions and non-generic
  /// receiver types).
  pub type_generic_params: Vec<String>,
  /// The built-in bounds declared on each of
  /// [`FnSignature::type_generic_params`], parallel to it.
  pub type_generic_bounds: Vec<Vec<togi_hir::BuiltinBound>>,
  /// The owner key the receiver type's generic parameters carry
  /// (`module path#type name`); empty for plain functions.
  pub type_owner: String,
  /// Generic parameter names, in order (the method's own `<…>`, for a
  /// method).
  pub generic_params: Vec<String>,
  /// The built-in bounds declared on each generic parameter, parallel
  /// to [`FnSignature::generic_params`] (empty for an unbounded
  /// parameter).
  pub generic_bounds: Vec<Vec<togi_hir::BuiltinBound>>,
  /// The owner key generic parameters of this function carry
  /// (`module path#function name`).
  pub owner: String,
  /// Parameters, in order.
  pub params: Vec<ParamSig>,
  /// The `->` return type, if annotated. An exported expression-body
  /// function without one records a `togi/missing-return-type` issue;
  /// an exported block-body function without one defaults to `()`; a
  /// private one has its return type inferred by `infer_body`.
  pub return_type: Option<Type>,
  /// The declared effect row (`with …`), if written. `None` means the
  /// row is inferred (private) or a missing-effects problem (exported,
  /// reported by body inference, which knows the performed row).
  pub effects: Option<crate::ty::EffectRow>,
  /// Signature problems, in source order.
  pub issues: Vec<TypeIssue>,
}

/// One lowered `struct`/variant field.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FieldSig {
  /// The field name, if written (a bare field type has none).
  pub name: Option<String>,
  /// The field's type, lowered in the declaring module.
  pub ty: Type,
}

/// A lowered `struct` declaration's fields.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct StructFields {
  /// The struct name (empty for a non-struct item).
  pub name: String,
  /// Generic parameter names, in order.
  pub generic_params: Vec<String>,
  /// The owner key for this declaration's generic parameters.
  pub owner: String,
  /// Fields, in declaration order.
  pub fields: Vec<FieldSig>,
  /// Lowering problems, in source order.
  pub issues: Vec<TypeIssue>,
}

/// One lowered enum variant.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VariantSig {
  /// The variant name.
  pub name: String,
  /// Fields, in declaration order.
  pub fields: Vec<FieldSig>,
}

/// A lowered `enum` declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct EnumVariants {
  /// The enum name (empty for a non-enum item).
  pub name: String,
  /// The discriminant key for variants with data.
  pub tag: String,
  /// Generic parameter names, in order.
  pub generic_params: Vec<String>,
  /// The owner key for this declaration's generic parameters.
  pub owner: String,
  /// Variants, in declaration order.
  pub variants: Vec<VariantSig>,
  /// Lowering problems, in source order.
  pub issues: Vec<TypeIssue>,
}

/// A lowered `type` alias declaration (target expanded).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct AliasTarget {
  /// The alias name (empty for a non-alias item).
  pub name: String,
  /// Generic parameter names, in order.
  pub generic_params: Vec<String>,
  /// The owner key for this declaration's generic parameters.
  pub owner: String,
  /// The expanded target type.
  pub ty: Option<Type>,
  /// Lowering problems, in source order.
  pub issues: Vec<TypeIssue>,
}

/// The owner key generic parameters declared by `item_name` in `module`
/// carry.
#[must_use]
pub fn owner_key(module: &str, item_name: &str) -> String {
  format!("{module}#{item_name}")
}

/// The generic-parameter map for a declaration with `owner`.
pub(super) fn generic_map(owner: &str, names: &[String]) -> BTreeMap<String, Type> {
  names
    .iter()
    .enumerate()
    .map(|(index, name)| {
      (
        name.clone(),
        Type::param(
          owner.to_owned(),
          u32::try_from(index).unwrap_or(u32::MAX),
          name.clone(),
        ),
      )
    })
    .collect()
}
