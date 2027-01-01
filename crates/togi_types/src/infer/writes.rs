//! The write rule (ADR-0006): a field write, an index write or a
//! mutating method call is legal exactly when its path (fields and
//! indexes only) starts at a `mut` binding of the same body, or passes
//! through a reference value (`Ref`, `JsArray`, `JsMap`, extern).

use togi_db::{ASSIGN_TO_IMMUTABLE_CODE, MUTABLE_CAPTURE_CODE};
use togi_hir::{WriteCapture, WriteRoot, WriteRootKind};

use super::{
  BTreeMap,
  Body,
  Checker,
  Diagnostic,
  Expr,
  ExprId,
  Fix,
  FixSafety,
  IssueAt,
  Statement,
  TextEdit,
  TextRange,
  Type,
  TypeIssue,
};

/// Where a write path starts.
enum PathStart {
  /// At a name; the root expression.
  Name(ExprId),
  /// At or after a reference value, which anyone may write.
  Reference,
  /// At a call: the path ended there, and the value belongs to nobody.
  Call,
  /// At any other expression (a literal, an `if`, …).
  Temporary,
}

/// One write to check.
struct Write {
  /// The value written into.
  object: ExprId,
  /// What the diagnostic points at.
  at: ExprId,
  /// The start of the message ("cannot …").
  action: String,
}

/// The value `id` reads a field or an element of.
fn path_parent(body: &Body, id: ExprId) -> Option<ExprId> {
  match body.exprs.get(id.index()) {
    Some(Expr::Member { object, .. } | Expr::Index { object, .. }) => Some(*object),
    _ => None,
  }
}

/// The path `id` as a reader would write it, with `[…]` for an index.
fn path_text(body: &Body, id: ExprId) -> String {
  match body.exprs.get(id.index()) {
    Some(Expr::Name(name)) => name.clone(),
    Some(Expr::Member { object, name }) => format!("{}.{name}", path_text(body, *object)),
    Some(Expr::Index { object, .. }) => format!("{}[…]", path_text(body, *object)),
    Some(Expr::Call { callee, .. }) => format!("{}(…)", path_text(body, *callee)),
    _ => "(…)".to_owned(),
  }
}

/// Every statement of `body`, at any depth.
fn all_statements(body: &Body) -> impl Iterator<Item = &Statement> {
  let nested = body.exprs.iter().filter_map(|expr| match expr {
    Expr::Block { statements, .. } => Some(statements),
    _ => None,
  });
  body.statements.iter().chain(nested.flatten())
}

impl Checker<'_> {
  /// The values along the path to `object`, itself first.
  fn path_values(&self, object: ExprId) -> impl Iterator<Item = ExprId> {
    std::iter::successors(Some(object), |id| path_parent(&self.body, *id))
  }

  fn is_js_reference(&self, id: ExprId) -> bool {
    self.expr_types.get(&id).is_some_and(|ty| {
      let ty = self.resolve(ty);
      // Only a real JS reference (`Extern`, `JsArray`, `JsMap`)
      // bypasses the `mut` gate (ADR-0006). A still-unsolved `Var`
      // is NOT a JS reference: plain togi values arriving through a
      // helper (`let p = id({ x: 1 })`) or an unannotated parameter
      // (`fn g(p) { p.x = 1 }`) keep a `Var` type too, and treating
      // every `Var` as a reference would wave those writes through
      // without `let mut`. (A JS value arriving through an
      // unannotated helper prunes to `Unknown` — `Extern` fits a
      // return variable without binding it — so those writes need
      // `mut` too: conservative, never unsound.)
      ty.is_extern() || ty.is_js_array() || ty.is_js_map()
    })
  }

  /// Whether writing into `object` writes a value JavaScript holds, and
  /// so performs `Js`.
  pub(super) fn write_reaches_js(&self, object: ExprId) -> bool {
    self.path_values(object).any(|id| self.is_js_reference(id))
  }

  fn path_start(&self, object: ExprId) -> PathStart {
    let mut start = object;
    for id in self.path_values(object) {
      if self.is_js_reference(id)
        || self
          .expr_types
          .get(&id)
          .is_some_and(|ty| self.resolve(ty).is_ref())
      {
        return PathStart::Reference;
      }
      start = id;
    }
    match self.body.exprs.get(start.index()) {
      Some(Expr::Name(_)) => PathStart::Name(start),
      Some(Expr::Call { .. }) => PathStart::Call,
      _ => PathStart::Temporary,
    }
  }

  /// Checks every write of the body. Runs once inference is done, so a
  /// type that was solved after the write was visited still counts.
  pub(super) fn check_writes(&mut self) {
    let assignments = all_statements(&self.body).filter_map(|statement| {
      let Statement::Assign { target, .. } = statement else {
        return None;
      };
      Some(Write {
        object: path_parent(&self.body, *target)?,
        at: *target,
        action: format!("cannot write to `{}`", path_text(&self.body, *target)),
      })
    });
    let calls = self.body.exprs.iter().filter_map(|expr| {
      let Expr::Call { callee, .. } = expr else {
        return None;
      };
      let Some(Expr::Member { object, name }) = self.body.exprs.get(callee.index()) else {
        return None;
      };
      let receiver: &Type = self.expr_types.get(object)?;
      self
        .mutating_collection_method(receiver, name)
        .then(|| Write {
          object: *object,
          at: *object,
          action: format!(
            "cannot call mutating method `{name}` on `{}`",
            path_text(&self.body, *object)
          ),
        })
    });
    let issues: Vec<TypeIssue> = assignments
      .chain(calls)
      .filter_map(|write| self.write_issue(&write))
      .collect();
    self.issues.extend(issues);
  }

  fn write_issue(&self, write: &Write) -> Option<TypeIssue> {
    let (code, reason) = match self.path_start(write.object) {
      PathStart::Reference => return None,
      PathStart::Name(root) => {
        // An unresolved name has no entry and its own diagnostic.
        write_root_error(self.write_roots.get(&root)?)?
      },
      PathStart::Call => (
        ASSIGN_TO_IMMUTABLE_CODE,
        "because the path goes through a call, which returns a value, not a place: get the value \
         into a `let mut` name, change it there, and store it back (for a `Map` or a `Ref`: `get`, \
         change, then `set`)"
          .to_owned(),
      ),
      PathStart::Temporary => (
        ASSIGN_TO_IMMUTABLE_CODE,
        "because it does not start at a `let mut` binding; bind the value with `let mut` first"
          .to_owned(),
      ),
    };
    Some(TypeIssue::new(
      code,
      format!("{} {reason}", write.action),
      IssueAt::Expr(write.at),
    ))
  }
}

/// The code and the reason ("because …") why nothing may be written
/// through `root` and what to do instead; `None` when it may be written.
#[must_use]
pub fn write_root_error(root: &WriteRoot) -> Option<(&'static str, String)> {
  if root.mutable && root.captured.is_none() {
    return None;
  }
  let name = &root.name;
  let code = if root.mutable {
    MUTABLE_CAPTURE_CODE
  } else {
    ASSIGN_TO_IMMUTABLE_CODE
  };
  let reason = match (root.captured, root.kind) {
    (_, WriteRootKind::Item) => format!(
      "because `{name}` is not a `let mut` binding of this function; copy it into one first \
       (`let mut copy = {name}`)"
    ),
    (Some(WriteCapture::Closure), _) => format!(
      "inside a closure because `{name}` is declared outside the closure; return the new value, \
       or share the state through a `Ref::new(…)` cell and change it with `set`/`update`"
    ),
    (Some(WriteCapture::Function), _) => format!(
      "inside a function because `{name}` is a top-level binding; return the new value, or share \
       the state through a `Ref::new(…)` cell and change it with `set`/`update`"
    ),
    (Some(WriteCapture::Handler), _) => format!(
      "inside a handler clause because `{name}` is declared outside the handler clause; return \
       the new value, or share the state through a `Ref::new(…)` cell and change it with \
       `set`/`update`"
    ),
    (None, WriteRootKind::Let) =>
      format!("because `{name}` is not declared `mut`; declare it with `let mut`"),
    (None, WriteRootKind::SelfParam) =>
      "because `self` is immutable; copy it into a `let mut` name first (`let mut copy = self`) \
       and return the changed copy"
        .to_owned(),
    (None, WriteRootKind::Param) => format!(
      "because the parameter `{name}` is not declared `mut`; return the changed value, or write \
       `mut {name}` to change a local copy (the caller's value stays the same)"
    ),
    (None, WriteRootKind::For) => format!(
      "because the `for` variable `{name}` is not declared `mut`; to change the array, loop over \
       its indexes (`for i in 0..xs.length {{ xs[i].n = 1 }}`) or build a new one with `map`"
    ),
    (None, WriteRootKind::Pattern) => format!(
      "because the pattern name `{name}` is not declared `mut`; write `mut {name}` in the pattern \
       to change a local copy"
    ),
  };
  Some((code, reason))
}

/// Adds the declaration of the write's root to `diagnostic`, and for a
/// `let` of the same body the fix that makes it `mut`.
#[must_use]
pub fn with_write_root(
  diagnostic: Diagnostic,
  body: &Body,
  at: ExprId,
  roots: &[(ExprId, WriteRoot)],
  ranges: &BTreeMap<ExprId, TextRange>,
) -> Diagnostic {
  let start = std::iter::successors(Some(at), |id| path_parent(body, *id)).last();
  let Some((id, root)) = roots.iter().find(|(id, _)| Some(*id) == start) else {
    return diagnostic;
  };
  let Some(declared) = ranges.get(id) else {
    return diagnostic;
  };
  let diagnostic = diagnostic.with_related("binding declared here", *declared);
  if root.mutable || root.captured.is_some() || root.kind != WriteRootKind::Let {
    return diagnostic;
  }
  diagnostic.with_fix(Fix {
    safety: FixSafety::Exact,
    message: format!("declare `{}` mutable", root.name),
    edits: vec![TextEdit {
      range: TextRange::empty(declared.start()),
      replacement: "mut ".to_owned(),
    }],
  })
}
