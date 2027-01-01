use std::collections::BTreeSet;

use togi_db::Diagnostic;

use crate::{ConstructorTarget, ExprId, NumberConstant, PatternId, VariantPatternInfo};

/// The diagnostics of resolving one module: duplicate items and unresolved
/// type names in signatures and type declarations.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModuleResolution {
  /// Resolution diagnostics, in source order.
  pub diagnostics: Vec<Diagnostic>,
}

/// The words that cannot be a binding name in a JavaScript module.
///
/// The ECMAScript keywords, the future-reserved words of strict
/// mode (including `await`, reserved in modules), and the strict-mode
/// binding bans `eval`/`arguments`. Sorted (byte order). Contextual
/// words that stay legal binding names in modules (`async`, `of`,
/// `get`, `set`, …) are not in this list. Property names may still be
/// any of these words; only bindings are renamed (ticket 01 item 2).
pub const JS_RESERVED_WORDS: &[&str] = &[
  "arguments",
  "await",
  "break",
  "case",
  "catch",
  "class",
  "const",
  "continue",
  "debugger",
  "default",
  "delete",
  "do",
  "else",
  "enum",
  "eval",
  "export",
  "extends",
  "false",
  "finally",
  "for",
  "function",
  "if",
  "implements",
  "import",
  "in",
  "instanceof",
  "interface",
  "let",
  "new",
  "null",
  "package",
  "private",
  "protected",
  "public",
  "return",
  "static",
  "super",
  "switch",
  "this",
  "throw",
  "true",
  "try",
  "typeof",
  "var",
  "void",
  "while",
  "with",
  "yield",
];

/// Whether `name` cannot be a binding name in a JavaScript module.
#[must_use]
pub fn is_js_reserved_word(name: &str) -> bool {
  JS_RESERVED_WORDS.binary_search(&name).is_ok()
}

/// The first-choice JavaScript name for a binding written `name`:
/// the name itself, or `name_` when it is reserved in a module.
#[must_use]
pub fn js_binding_base(name: &str) -> String {
  if is_js_reserved_word(name) {
    format!("{name}_")
  } else {
    name.to_owned()
  }
}

/// The JavaScript name a binding written `name` takes in a scope.
///
/// The base is [`js_binding_base`] unless that name is taken, is a
/// name the user wrote (for a reserved base), or `force_rename`
/// asks for a fresh name anyway (a `let` shadowing an outer binding
/// its initializer still reads) — then the first free `name$N` (or
/// `name_$N` for a reserved word) that no user binding uses. Shared
/// by codegen's scopes and the `.d.ts` emitter so both agree on a
/// module's internal names.
#[must_use]
pub fn js_binding_candidate(
  name: &str,
  taken: &BTreeSet<String>,
  all_user_names: &BTreeSet<String>,
  force_rename: bool,
) -> String {
  let reserved = is_js_reserved_word(name);
  let base = js_binding_base(name);
  if !(force_rename || taken.contains(&base) || reserved && all_user_names.contains(&base)) {
    return base;
  }
  let mut suffix = 1_u32;
  loop {
    let candidate = if reserved {
      format!("{name}_${suffix}")
    } else {
      format!("{name}${suffix}")
    };
    if !taken.contains(&candidate) && !all_user_names.contains(&candidate) {
      break candidate;
    }
    suffix += 1;
  }
}

/// A resolved method or associated function: a `Type::name` path
/// naming a declaration in the module that declares `Type` (ADR-0005).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodTarget {
  /// The JavaScript name (`Type$name`).
  pub js_name: String,
  /// The declaring type's declared name.
  pub type_name: String,
  /// The method name.
  pub method: String,
  /// The declaring module's package-relative path (`DeclKey` module).
  pub module: String,
  /// The method item's index in its declaring module.
  pub item: u32,
  /// Whether a caller in another module may use it (the method is
  /// exported, or its type is).
  pub exported: bool,
  /// Whether the method takes `self` as its first parameter.
  pub has_self: bool,
}

/// How name resolution classified one expression.
///
/// Either a constructor (the expression is a callee, a constructor
/// value, or a nullary variant), a method/associated function path
/// (`Type::name`), or a qualified numeric constant
/// (`Number::NaN` / `Number::Infinity` as a value).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ResolvedExpr {
  /// The expression names this constructor.
  Constructor(
    /// The resolved constructor.
    ConstructorTarget,
  ),
  /// The expression names this method or associated function.
  Method(
    /// The resolved method.
    MethodTarget,
  ),
  /// `Number::NaN` / `Number::Infinity`: the JavaScript global's name.
  Number(
    /// `NaN` or `Infinity`.
    String,
  ),
  /// A call to the built-in `panic`/`unreachable` (ADR-0013): emitted as
  /// an inline `throw new Error(…)` statement, never a helper.
  Never(
    /// Which built-in.
    NeverKind,
  ),
  /// `Map::new()` / `Set::new()`: the built-in associated constructor
  /// of a native JavaScript collection (emits `new Map()` /
  /// `new Set()`). The payload is the JavaScript global's name.
  BuiltinNew(
    /// `Map` or `Set`.
    String,
  ),
  /// The expression names this effect operation (bare `log(…)` or
  /// qualified `Log::log(…)`).
  Operation(
    /// The resolved operation.
    OperationTarget,
  ),
  /// The expression names a derived associated function
  /// (`Type::encode(…)`, `Type::decode(…)`, `Type::inspect(…)`,
  /// `Type::default(…)`, `Type::hash(…)`, `Type::cmp(…)`):
  /// synthesized by the compiler from the type's `#[derive(...)]`
  /// (ADR-0009), emitted as `Type$encode` etc.
  Derived(
    /// The resolved derived function.
    DerivedTarget,
  ),
  /// The built-in `inspect(value, expected)` test assertion
  /// (ADR-0032): `inspect<T>(value: T, expected: String) -> ()`.
  InspectBuiltin,
}

/// Which derived associated function a [`DerivedTarget`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DerivedKind {
  /// `Type::encode(value: Type) -> Unknown`.
  Encode,
  /// `Type::decode(raw: Unknown) -> Result<Type, String>`.
  Decode,
  /// `Type::inspect(value: Type) -> String`.
  Inspect,
  /// `Type::default() -> Type`.
  Default,
  /// `Type::hash(value: Type) -> Int`.
  Hash,
  /// `Type::cmp(a: Type, b: Type) -> Int`.
  Ord,
}

impl DerivedKind {
  /// The associated function name as written (`encode`, …).
  #[must_use]
  pub const fn name(self) -> &'static str {
    match self {
      Self::Encode => "encode",
      Self::Decode => "decode",
      Self::Inspect => "inspect",
      Self::Default => "default",
      Self::Hash => "hash",
      Self::Ord => "cmp",
    }
  }
}

/// A derived associated function resolved on a declared type
/// (ADR-0009): no `fn` item declares it; codegen and `.d.ts` emission
/// synthesize `Type$name` from the type declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DerivedTarget {
  /// The declaring type's declared name.
  pub type_name: String,
  /// Which derived function this is.
  pub kind: DerivedKind,
  /// The declaring module's package-relative path.
  pub module: String,
  /// The type item's index in its declaring module.
  pub item: u32,
  /// Whether a caller in another module may use it (its type is
  /// exported).
  pub exported: bool,
}

impl DerivedTarget {
  /// The JavaScript name (`Type$encode`).
  #[must_use]
  pub fn js_name(&self) -> String {
    format!("{}${}", self.type_name, self.kind.name())
  }
}

/// An effect operation an expression resolves to (ADR-0016),
/// traced to its declaration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OperationTarget {
  /// The declaring effect's declared name (`Log`).
  pub effect: String,
  /// The operation name (`log`).
  pub operation: String,
  /// The declaring module's package-relative path.
  pub module: String,
  /// The [`Item::Effect`] item's index in its declaring module.
  pub item: u32,
  /// Whether a caller in another module may perform it (the effect
  /// is exported, which exports its operations).
  pub exported: bool,
  /// Whether the operation is a `ctl` operation.
  pub ctl: bool,
}

/// Which `Never`-returning built-in a name denotes (ADR-0013).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NeverKind {
  /// `panic(message)`.
  Panic,
  /// `unreachable()` / `unreachable(message)`.
  Unreachable,
}

/// How name resolution classified one pattern.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ResolvedPattern {
  /// A constructor pattern, with its field runtime keys assigned.
  Constructor(
    /// The resolved pattern: target plus written fields with keys.
    VariantPatternInfo,
  ),
  /// A qualified numeric constant pattern (ADR-0025).
  NumberConstant(
    /// Which constant.
    NumberConstant,
  ),
  /// A type-test pattern (`String(s)`, ADR-0019): the first written
  /// field's pattern is the subject pattern.
  TypeTest,
}

/// The result of resolving one body.
///
/// Resolution diagnostics plus the constructor classification side
/// tables codegen consumes, keyed by arena IDs of the neutral body
/// lowering produced; a classified expression or pattern is never
/// also a plain name/binding.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ResolvedBody {
  /// Resolution diagnostics, in source order.
  pub diagnostics: Vec<Diagnostic>,
  /// Constructor classifications by expression, in traversal order.
  pub exprs: Vec<(ExprId, ResolvedExpr)>,
  /// Constructor classifications by pattern, in traversal order.
  pub patterns: Vec<(PatternId, ResolvedPattern)>,
  /// Bare-variant candidate sets by expression, for names several
  /// enums in scope provide (ADR-0023): resolution runs before types,
  /// so it records every candidate (the `exprs` classification is the
  /// first) and type inference makes the final choice from the
  /// expected type. Only names with more than one candidate appear.
  pub expr_candidates: Vec<(ExprId, Vec<ConstructorTarget>)>,
  /// Bare-variant candidate sets by pattern, likewise.
  pub pattern_candidates: Vec<(PatternId, Vec<ConstructorTarget>)>,
  /// The binding each possible write path starts at (ADR-0006), keyed
  /// by the root name expression: the roots of member and index
  /// assignment targets and of method-call receivers. Resolution does
  /// not know types, so it records every candidate and `togi_types`
  /// decides which ones are writes. A JavaScript global has no entry.
  pub write_roots: Vec<(ExprId, WriteRoot)>,
}

/// The binding a write path starts at (ADR-0006). Position-free, so an
/// edit that only moves code does not re-run type inference.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WriteRoot {
  /// The binding's name.
  pub name: String,
  /// How the name is bound.
  pub kind: WriteRootKind,
  /// Whether the name itself is declared `mut`.
  pub mutable: bool,
  /// The boundary between the binding and the write, when the binding
  /// belongs to another body.
  pub captured: Option<WriteCapture>,
}

/// How the root of a write path is bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WriteRootKind {
  /// A `let`, plain or destructuring.
  Let,
  /// A function, closure or handler-clause parameter, or a name inside
  /// a parameter pattern.
  Param,
  /// The `self` of a method.
  SelfParam,
  /// A `for` variable.
  For,
  /// A name in a `match`, `if let` or `while let` pattern.
  Pattern,
  /// A `fn` or an import.
  Item,
}

/// The boundary a captured write crosses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WriteCapture {
  /// The write is in a closure (or local `fn`) inside the binding's body.
  Closure,
  /// The binding is a top-level `let` and the write is in a `fn`.
  Function,
  /// The write is in a handler clause inside the binding's body.
  Handler,
}
