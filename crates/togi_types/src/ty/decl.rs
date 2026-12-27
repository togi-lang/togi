use super::Type;

/// The identity of a declared nominal type or alias.
///
/// The declaring module (a package-relative path, or `core`) and the
/// declared name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeclKey {
  /// Package-relative path of the declaring module (`core` for built-ins).
  pub module: String,
  /// The declared name.
  pub name: String,
}

impl DeclKey {
  /// A declaration in `module` (a package-relative path).
  #[must_use]
  pub fn new(module: impl Into<String>, name: impl Into<String>) -> Self {
    Self {
      module: module.into(),
      name: name.into(),
    }
  }

  /// A built-in core declaration (`Option`, `Result`).
  #[must_use]
  pub fn core(name: impl Into<String>) -> Self {
    Self::new("core", name)
  }
}

/// The tail of a record type.
///
/// Closed records have exactly the listed fields; an open record (a
/// parameter annotation such as `{ name: String }`) accepts further
/// fields. [`RowTail::Var`] is an inference row variable and only exists
/// while a body is being checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RowTail {
  /// Exactly the listed fields (every position but a parameter's).
  Closed,
  /// At least the listed fields (a parameter record annotation).
  Open,
  /// An inference row variable (internal to body checking).
  Var(u32),
}

/// One concrete effect in a row: an effect declaration (or a native
/// `Async`/`Js`, whose [`DeclKey`] is in the pseudo-module `core`)
/// applied to type arguments (`State<String>`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EffectApp {
  /// The effect declaration this application is of.
  pub decl: DeclKey,
  /// The declared name (for printing; the identity is `decl`).
  pub name: String,
  /// Type arguments, in declaration order.
  pub args: Vec<Type>,
}

impl EffectApp {
  /// Whether this is a native effect (`Async` or `Js`).
  #[must_use]
  pub fn is_native(&self) -> bool {
    self.decl.module == "core" && (self.name == "Async" || self.name == "Js")
  }

  /// Rendered as written in a row (`Log`, `State<String>`).
  #[must_use]
  pub fn display(&self) -> String {
    if self.args.is_empty() {
      self.name.clone()
    } else {
      let args: Vec<String> = self.args.iter().map(ToString::to_string).collect();
      format!("{}<{}>", self.name, args.join(", "))
    }
  }
}

/// A row variable of an effect row.
///
/// [`EffectVar::Var`] is an inference variable and only exists while a
/// body is being checked; [`EffectVar::Param`] is a rigid effect
/// parameter declared by the enclosing generic function (`with e`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EffectVar {
  /// An inference row variable (internal to body checking).
  Var(u32),
  /// A declared effect parameter (`<T, e>`), rigid while checking the
  /// declaring function and instantiated to a fresh variable at each
  /// use.
  Param {
    /// The declaring item's owner key.
    owner: String,
    /// The parameter's index within the declaration.
    index: u32,
    /// The written name (`e`), for printing.
    name: String,
  },
}

impl EffectVar {
  /// The written name of a declared effect parameter.
  #[must_use]
  pub fn param_name(&self) -> Option<&str> {
    match self {
      Self::Param { name, .. } => Some(name),
      Self::Var(_) => None,
    }
  }
}

/// A function's effect row (ADR-0007).
///
/// A set of concrete effects plus row variables for the open tail.
/// A written row carries at most one effect variable; an inferred
/// row may accumulate several while a body is checked, and keeps
/// them until it is pruned. Rows are unordered and duplicates
/// collapse when the checker builds them; display sorts concrete
/// effects with the natives last.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct EffectRow {
  /// Concrete effects, in the order they were added.
  pub effects: Vec<EffectApp>,
  /// Row variables (the open tail).
  pub vars: Vec<EffectVar>,
}

/// The calling convention of a function row once solved (ADR-0007).
///
/// Neither `Async` nor a `ctl` effect is a plain function
/// (`Direct`), `Async` an `async` function, `ctl` a generator
/// (`Gen`), both an async generator (`AsyncGen`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum ConcreteMode {
  /// A plain function: no `Async`, no `ctl`.
  #[default]
  Direct,
  /// An `async` function.
  Async,
  /// A generator function.
  Gen,
  /// An async generator function.
  AsyncGen,
}

impl ConcreteMode {
  /// Every mode, in emission order.
  pub const ALL: [Self; 4] = [Self::Direct, Self::Async, Self::Gen, Self::AsyncGen];

  /// Whether this convention suspends on `await` (`Async` / `AsyncGen`).
  #[must_use]
  pub const fn is_async(self) -> bool {
    matches!(self, Self::Async | Self::AsyncGen)
  }

  /// Whether this convention suspends on `yield` (`Gen` / `AsyncGen`).
  #[must_use]
  pub const fn is_ctl(self) -> bool {
    matches!(self, Self::Gen | Self::AsyncGen)
  }

  /// The join of two conventions.
  #[must_use]
  pub const fn join(self, other: Self) -> Self {
    match (
      self.is_async() || other.is_async(),
      self.is_ctl() || other.is_ctl(),
    ) {
      (true, true) => Self::AsyncGen,
      (true, false) => Self::Async,
      (false, true) => Self::Gen,
      (false, false) => Self::Direct,
    }
  }

  /// The variant-name suffix (`""`, `$async`, `$gen`, `$asyncGen`).
  #[must_use]
  pub const fn suffix(self) -> &'static str {
    match self {
      Self::Direct => "",
      Self::Async => "$async",
      Self::Gen => "$gen",
      Self::AsyncGen => "$asyncGen",
    }
  }
}

/// The convention of an effect row as recorded after solving.
///
/// The concrete `Async`/`ctl` bits, plus whether the row still
/// carries an enclosing function's effect parameter
/// (`enclosing`), whose bits come from the variant of the
/// enclosing function being emitted. An unconstrained inference
/// variable records as plain `Direct`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FnConvention {
  /// The row concretely contains `Async`.
  pub is_async: bool,
  /// The row concretely contains a `ctl` effect.
  pub is_ctl: bool,
  /// The row contains an enclosing function's effect parameter.
  pub enclosing: bool,
}

impl FnConvention {
  /// The concrete convention from the concrete bits alone.
  #[must_use]
  pub const fn concrete(self) -> ConcreteMode {
    match (self.is_async, self.is_ctl) {
      (true, true) => ConcreteMode::AsyncGen,
      (true, false) => ConcreteMode::Async,
      (false, true) => ConcreteMode::Gen,
      (false, false) => ConcreteMode::Direct,
    }
  }

  /// The effective convention inside a variant of the enclosing
  /// function: enclosing parameters take that variant's bits.
  #[must_use]
  pub const fn effective(self, variant: ConcreteMode) -> ConcreteMode {
    match (
      self.is_async || (self.enclosing && variant.is_async()),
      self.is_ctl || (self.enclosing && variant.is_ctl()),
    ) {
      (true, true) => ConcreteMode::AsyncGen,
      (true, false) => ConcreteMode::Async,
      (false, true) => ConcreteMode::Gen,
      (false, false) => ConcreteMode::Direct,
    }
  }
}

impl EffectRow {
  /// The empty (pure, closed) row.
  #[must_use]
  pub const fn empty() -> Self {
    Self {
      effects: Vec::new(),
      vars: Vec::new(),
    }
  }

  /// Whether the row is empty (pure and closed).
  #[must_use]
  pub const fn is_empty(&self) -> bool {
    self.effects.is_empty() && self.vars.is_empty()
  }

  /// The row joined with `+` as written in source, concrete effects
  /// sorted with the natives last, then the row variables in order.
  /// Empty for the pure row.
  #[must_use]
  pub fn display(&self) -> String {
    let mut parts: Vec<String> = self
      .sorted_effects()
      .iter()
      .map(EffectApp::display)
      .collect();
    for var in &self.vars {
      if let Some(name) = var.param_name() {
        parts.push(name.to_owned());
      }
      // An unbound inference variable prints as nothing: finished
      // results prune it away (see the checker's row pruning).
    }
    parts.join(" + ")
  }

  /// The concrete effects in canonical display order: non-natives
  /// first (by name), then `Async`, then `Js`.
  #[must_use]
  pub fn sorted_effects(&self) -> Vec<EffectApp> {
    let mut sorted = self.effects.clone();
    sorted.sort_by_key(|app| {
      (
        u8::from(app.is_native()),
        app.name.clone(),
        app.decl.module.clone(),
        app.display(),
      )
    });
    sorted.dedup();
    sorted
  }

  /// Whether a concrete effect with this declaration is in the row.
  #[must_use]
  pub fn contains_decl(&self, decl: &DeclKey) -> bool {
    self.effects.iter().any(|app| &app.decl == decl)
  }
}
