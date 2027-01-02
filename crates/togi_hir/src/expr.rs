use crate::{CallArg, EffectTermHir, ExprId, IfCondition, Param, PatternId, Statement, TypeId};

/// A binary operator. `==`/`!=` follow ADR-0025 at codegen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryOp {
  /// `+`
  Add,
  /// `-`
  Subtract,
  /// `*`
  Multiply,
  /// `**`
  Power,
  /// `/`
  Divide,
  /// `%`
  Remainder,
  /// `<`
  LessThan,
  /// `>`
  GreaterThan,
  /// `<=`
  LessOrEqual,
  /// `>=`
  GreaterOrEqual,
  /// `==`
  Equal,
  /// `!=`
  NotEqual,
  /// `&&`
  And,
  /// `||`
  Or,
}

/// A unary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOp {
  /// `-`
  Negate,
  /// `+`
  Plus,
  /// `!`
  Not,
}

/// Whether a member name is a decimal tuple index (`.0`, `.12`).
///
/// Tuples are JS arrays, so path analyses treat it as an element step.
/// The first byte must be a digit, so `_`, `__`, `_0` are ordinary
/// identifiers, never tuple indexes.
#[must_use]
pub fn is_tuple_index_name(name: &str) -> bool {
  name.as_bytes().first().is_some_and(u8::is_ascii_digit)
    && name.bytes().all(|b| b.is_ascii_digit() || b == b'_')
}

/// The index of a decimal tuple member (`.0`, `.12`), if `name` is one
/// (see [`is_tuple_index_name`]); `None` on overflow.
#[must_use]
pub fn parse_tuple_index(name: &str) -> Option<usize> {
  if !is_tuple_index_name(name) {
    return None;
  }
  let clean: String = name.chars().filter(|character| *character != '_').collect();
  clean.parse().ok()
}

/// One member of a record expression.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RecordField {
  /// A `key: value` or shorthand field.
  Field {
    /// The field key (decoded, e.g. `Content-Type`).
    key: String,
    /// The field's value expression (a shorthand `{ name }` lowers to a
    /// [`Expr::Name`] of the same name).
    value: ExprId,
  },
  /// A `...base` spread member; later members override its fields.
  Spread(
    /// The spread argument expression.
    ExprId,
  ),
}

impl RecordField {
  /// The expression this member evaluates (its value, or its spread
  /// argument).
  #[must_use]
  pub const fn value(&self) -> ExprId {
    match self {
      Self::Field { value, .. } | Self::Spread(value) => *value,
    }
  }
}

/// One arm of a [`Expr::Match`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MatchArm {
  /// The arm's pattern.
  pub pattern: PatternId,
  /// The `if guard` expression, if any. It resolves (and binds) in a
  /// scope that includes the pattern's bindings.
  pub guard: Option<ExprId>,
  /// The arm body: a [`Expr::Block`] for a `{ … }` body, otherwise the
  /// body expression.
  pub body: ExprId,
}

/// One clause of a [`Expr::Handle`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HandlerClause {
  /// `op(params) => body`: handles one operation of one effect; name
  /// resolution and typing decide which effect the operation belongs
  /// to. The parameters bind like a closure's (their annotations
  /// index the body's type arena).
  Operation {
    /// The operation name as written.
    name: String,
    /// The clause parameters, in order.
    params: Vec<Param>,
    /// The clause body expression.
    body: ExprId,
  },
  /// `return(value) => body`: transforms the handled expression's
  /// result (identity when absent, ADR-0007).
  Return {
    /// The clause parameters (usually one), in order.
    params: Vec<Param>,
    /// The clause body expression.
    body: ExprId,
  },
}

/// The tag of a JSX element: an HTML/intrinsic name kept as a string, a
/// component reference (a `PascalCase` name or a member chain such as
/// `UI.Card`) lowered as an ordinary value expression, or a fragment.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum JsxTag {
  /// `<div>`, `<my-element>`, `<svg:path>`: the tag name as written.
  Intrinsic(String),
  /// `<Badge>`, `<UI.Card>`: the tag expression (a name or member chain).
  Component(ExprId),
  /// `<>…</>`.
  Fragment,
}

/// One attribute of a JSX element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum JsxAttribute {
  /// `name=value` (a shorthand boolean lowers to `true`).
  Field {
    /// The attribute name as written (decoded).
    key: String,
    /// The attribute value expression.
    value: ExprId,
  },
  /// `{...expr}`.
  Spread(
    /// The spread argument expression.
    ExprId,
  ),
}

impl JsxAttribute {
  /// The expression this attribute evaluates (its value, or its spread
  /// argument).
  #[must_use]
  pub const fn value(&self) -> ExprId {
    match self {
      Self::Field { value, .. } | Self::Spread(value) => *value,
    }
  }
}

/// An expression in a body arena.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Expr {
  /// `import.meta`: the JS module metadata object (e.g. `.url`).
  ImportMeta,
  /// A bare name.
  Name(String),
  /// A `::` path (`Shape::Circle`, `Number::NaN`, a namespace path):
  /// resolution classifies it as a constructor or a numeric constant, or
  /// reports it unsupported. Lowering never decides.
  Path(
    /// The path segments, in order.
    Vec<String>,
  ),
  /// A plain string literal, escapes already decoded.
  StringLiteral(String),
  /// A number literal exactly as written in source (`1_000`, `0xFF_FF`, `10n`).
  /// Codegen keeps this spelling in the output.
  NumberLiteral(String),
  /// `true` / `false`.
  BooleanLiteral(bool),
  /// `left op right`.
  Binary {
    /// The operator.
    op: BinaryOp,
    /// The left operand.
    left: ExprId,
    /// The right operand.
    right: ExprId,
  },
  /// `op argument` (`-`, `+`, `!`).
  Unary {
    /// The operator.
    op: UnaryOp,
    /// The operand.
    arg: ExprId,
  },
  /// `[a, b]`.
  Array(
    /// The element expressions, in order.
    Vec<ExprId>,
  ),
  /// `(a, b)` (and `()` / `(a,)`): tuples become JavaScript arrays.
  Tuple(
    /// The element expressions, in order.
    Vec<ExprId>,
  ),
  /// `{ key: value, pun }`.
  Record {
    /// The fields, in order.
    fields: Vec<RecordField>,
  },
  /// `` `text ${expr} more` ``: backtick template-literal parts.
  /// `quasis.len()` is always `exprs.len() + 1`; quasi text is cooked
  /// (escapes resolved) and `raw_quasis` keep the source text between the
  /// backticks verbatim (for tagged templates such as `` String.raw`…` ``).
  /// `tag` is `Some` for a tagged template, `None` for a plain template.
  Template {
    /// The literal chunks around the interpolations (cooked).
    quasis: Vec<String>,
    /// The raw literal chunks (escapes intact).
    raw_quasis: Vec<String>,
    /// The interpolated expressions, in order.
    exprs: Vec<ExprId>,
    /// The tag expression of a tagged template.
    tag: Option<ExprId>,
  },
  /// `if cond { … } else if … { … } else { … }`. Branches are
  /// [`Expr::Block`] expressions; an `else if` chain is an `If` expression.
  If {
    /// The condition.
    condition: IfCondition,
    /// The `then` block.
    then_branch: ExprId,
    /// The `else` block (or `else if`), when written.
    else_branch: Option<ExprId>,
  },
  /// `left |> right`: `right(left)` when `right` is a call (the value
  /// becomes its first argument), otherwise `right(left)`.
  Pipe {
    /// The piped value.
    left: ExprId,
    /// The receiving expression (usually a call).
    right: ExprId,
  },
  /// `start..end` / `start..=end`. In a `for` iterable a range lowers
  /// to [`ForIterable::Range`] (a counting loop); anywhere else it is
  /// a value of type `Array<Int>`.
  Range {
    /// The inclusive start bound.
    start: ExprId,
    /// The end bound (exclusive for `..`, inclusive for `..=`).
    end: ExprId,
    /// Whether the end bound is included (`..=`).
    inclusive: bool,
  },
  /// `...base`: only meaningful as an array element, where it becomes a
  /// JavaScript spread element; call and record spreads have their own
  /// forms ([`CallArg::Spread`], [`RecordField::Spread`]).
  Spread(
    /// The spread argument expression.
    ExprId,
  ),
  /// `new callee(args…)`.
  New {
    /// The constructor expression.
    callee: ExprId,
    /// The argument expressions, in order.
    args: Vec<ExprId>,
  },
  /// `object[index]`.
  Index {
    /// The object expression.
    object: ExprId,
    /// The index expression.
    index: ExprId,
  },
  /// `unsafe { … }`: emits its body unchanged (ticket 03).
  Unsafe(
    /// The block expression.
    ExprId,
  ),
  /// `match subject { pattern if guard => body, … }`.
  Match {
    /// The matched value.
    subject: ExprId,
    /// The arms, in order. A non-match at runtime falls through to a
    /// thrown `Error` (exhaustiveness needs types).
    arms: Vec<MatchArm>,
  },
  /// `expr?`: early-returns from the enclosing function on `None` /
  /// `Err` (ADR-0013's companion; inference types the operand and
  /// codegen emits only the check its type calls for).
  Propagate(
    /// The operand expression.
    ExprId,
  ),
  /// `expr.try`: catches anything thrown evaluating the operand and
  /// produces a `Result` (ADR-0013).
  Try(
    /// The operand expression.
    ExprId,
  ),
  /// `expr.await`: awaits a `Promise` (ADR-0007). A function or closure
  /// whose own body contains one is emitted `async` at codegen.
  Await(
    /// The operand expression.
    ExprId,
  ),
  /// `return` / `return value` as a `Never` expression (ADR-0008): usable
  /// as a match-arm body or an `= expr` body, and flattened to a statement
  /// in any other expression position.
  Return(
    /// The returned value, if written.
    Option<ExprId>,
  ),
  /// `break` as a `Never` expression (ADR-0008).
  Break,
  /// `continue` as a `Never` expression (ADR-0008).
  Continue,
  /// `object.name`.
  Member {
    /// The object expression.
    object: ExprId,
    /// The member name.
    name: String,
  },
  /// `callee(args…)`, with named arguments preserved neutrally.
  Call {
    /// The callee expression.
    callee: ExprId,
    /// The argument expressions, as written.
    args: Vec<CallArg>,
    /// Turbofish type arguments written on the callee
    /// (`id::<String>(…)`), indexing the body's type arena; empty when
    /// none were written. Type-checking consumes them; emission erases
    /// them.
    type_args: Vec<TypeId>,
    /// Whether the fields were written in braces (`Point { x: 1 }`)
    /// rather than parentheses (`UserId('a')`): named-field
    /// construction uses braces, a single unnamed field parentheses
    /// (ADR-0021).
    brace_fields: bool,
  },
  /// `x => expr` / `(params) => { … }` (an arrow closure). The body is an
  /// expression in the same arena: the expression body directly, a
  /// [`Expr::Block`] for a block closure.
  Closure {
    /// Parameters, in order. Their annotations index the body's type arena.
    params: Vec<Param>,
    /// The `->` return type, if any (arrows declare none; always `None`).
    return_type: Option<TypeId>,
    /// The declared effect row (`with …`), if written.
    effects: Option<Vec<EffectTermHir>>,
    /// The closure body expression.
    body: ExprId,
  },
  /// `handle expr { clauses }` (ADR-0007): runs `expr` with handlers
  /// for the effects the clauses name installed.
  Handle {
    /// The handled expression.
    expr: ExprId,
    /// The handler clauses, in order.
    clauses: Vec<HandlerClause>,
  },
  /// A JSX element or fragment (`.tgx` files only, ADR-0018): the tag,
  /// the attributes in writing order, and the children (JSX text already
  /// trimmed/collapsed per the standard JSX whitespace rules, `{expr}`
  /// children and nested elements). Emission lowers it to a call of the
  /// configured JSX runtime (`react/jsx-runtime` by default).
  Jsx {
    /// The element tag.
    tag: JsxTag,
    /// The attributes, in writing order.
    attributes: Vec<JsxAttribute>,
    /// The children, in writing order.
    children: Vec<ExprId>,
  },
  /// `{ statements; tail }` as an expression: a closure/`fn` body, an
  /// `if`/`else` branch, a loop body, or an `unsafe` body.
  Block {
    /// Statements before the tail, in order.
    statements: Vec<Statement>,
    /// The block's result expression, if any.
    tail: Option<ExprId>,
  },
  /// An expression outside the lowered subset; the diagnostic is in
  /// [`BodySourceMap::diagnostics`]. Emission is blocked while one exists
  /// anywhere in the module, so this node never reaches JavaScript output.
  Unsupported {
    /// What kind of expression it is, e.g. `if expressions`.
    message: String,
  },
}
