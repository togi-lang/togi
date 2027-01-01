use std::collections::{BTreeMap, BTreeSet};

use togi_hir::{BinaryOp, Body, ExprId, Pattern, UnaryOp};

use super::types::{AxiomEntry, CalleeImports, VBinaryOp, VExpr, VUnaryOp, resolve_callee_key};

/// Parses a rewritten integer literal (`1_000`, `0xFF`, `-3`) to `i64`.
pub(super) fn parse_int_literal(text: &str) -> Option<i64> {
  let cleaned: String = text.chars().filter(|c| *c != '_').collect();
  let (negative, digits) = cleaned.strip_prefix('-').map_or_else(
    || (false, cleaned.strip_prefix('+').unwrap_or(&cleaned)),
    |rest| (true, rest),
  );
  let mut radix = None;
  for (prefix, base) in [
    ("0x", 16),
    ("0X", 16),
    ("0o", 8),
    ("0O", 8),
    ("0b", 2),
    ("0B", 2),
  ] {
    if let Some(rest) = digits.strip_prefix(prefix) {
      radix = Some((base, rest));
      break;
    }
  }
  let value = if let Some((radix, rest)) = radix {
    i64::from_str_radix(rest, radix).ok()?
  } else {
    digits.parse::<i64>().ok()?
  };
  Some(if negative {
    value.checked_neg()?
  } else {
    value
  })
}

pub(super) fn binary_op(op: BinaryOp) -> Result<VBinaryOp, String> {
  match op {
    BinaryOp::Add => Ok(VBinaryOp::Add),
    BinaryOp::Subtract => Ok(VBinaryOp::Sub),
    BinaryOp::Multiply => Ok(VBinaryOp::Mul),
    BinaryOp::Divide => Ok(VBinaryOp::Div),
    BinaryOp::Remainder => Ok(VBinaryOp::Mod),
    BinaryOp::Equal => Ok(VBinaryOp::Eq),
    BinaryOp::NotEqual => Ok(VBinaryOp::Ne),
    BinaryOp::LessThan => Ok(VBinaryOp::Lt),
    BinaryOp::GreaterThan => Ok(VBinaryOp::Gt),
    BinaryOp::LessOrEqual => Ok(VBinaryOp::Le),
    BinaryOp::GreaterOrEqual => Ok(VBinaryOp::Ge),
    BinaryOp::And => Ok(VBinaryOp::And),
    BinaryOp::Or => Ok(VBinaryOp::Or),
    BinaryOp::Power => Err("power operator is outside the SMT fragment".to_owned()),
  }
}

/// The dotted name of a callee expression (`foo`, `Shape::Circle`,
/// `ns.method`), when it is a plain name chain.
fn callee_name(body: &Body, id: ExprId) -> Option<String> {
  match body.expr(id) {
    togi_hir::Expr::Name(name) => Some(name.clone()),
    togi_hir::Expr::Path(segments) => Some(segments.join("::")),
    togi_hir::Expr::Member { object, name } =>
      callee_name(body, *object).map(|base| format!("{base}.{name}")),
    _ => None,
  }
}

/// Lowering context: the pure callees a call may stay a `Call`, and
/// the axioms collected along the way. Pure callees are keyed by
/// resolved `(file, name)` identity, never a bare name: a same-named
/// function in another file must not admit this file's call.
pub(super) struct Lowerer<'a> {
  pub(super) file: &'a str,
  pub(super) function: &'a str,
  pub(super) pure_callees: &'a BTreeSet<(String, String)>,
  /// The lowered file's resolved togi imports, for resolving a
  /// written callee name to its `(file, name)` identity.
  pub(super) imports: &'a CalleeImports,
  /// Callee names (as written at the call site) whose purity/typing
  /// was taken from another package's `@togi` tags (ADR-0028/0029):
  /// calls to them are axioms with a package-tag reason naming the
  /// package and the tag's origin file, instead of the generic
  /// unverified-call reason.
  pub(super) package_tags: &'a BTreeMap<String, String>,
  pub(super) axioms: &'a mut Vec<AxiomEntry>,
  pub(super) substitutions: Vec<(String, String)>,
}

impl Lowerer<'_> {
  pub(super) fn axiom(&mut self, callee: &str, reason: &str) {
    let entry = AxiomEntry {
      file: self.file.to_owned(),
      function: self.function.to_owned(),
      callee: callee.to_owned(),
      reason: reason.to_owned(),
    };
    if !self.axioms.contains(&entry) {
      self.axioms.push(entry);
    }
  }

  pub(super) fn expr(&mut self, body: &Body, id: ExprId) -> Result<VExpr, String> {
    match body.expr(id) {
      togi_hir::Expr::Name(name) => {
        let substituted = self
          .substitutions
          .iter()
          .find(|(from, _)| from == name)
          .map(|(_, to)| to.clone());
        Ok(VExpr::Var(substituted.unwrap_or_else(|| name.clone())))
      },
      togi_hir::Expr::BooleanLiteral(value) => Ok(VExpr::BoolLit(*value)),
      togi_hir::Expr::NumberLiteral(text) => {
        if text.ends_with('n') || text.ends_with('N') {
          return Err(format!(
            "bigint literal `{text}` is outside the SMT fragment"
          ));
        }
        parse_int_literal(text)
          .map(VExpr::IntLit)
          .ok_or_else(|| format!("number literal `{text}` is outside the SMT fragment"))
      },
      togi_hir::Expr::Unary { op, arg } => {
        let operand = self.expr(body, *arg)?;
        match op {
          UnaryOp::Negate => Ok(VExpr::Unary(VUnaryOp::Neg, Box::new(operand))),
          UnaryOp::Not => Ok(VExpr::Unary(VUnaryOp::Not, Box::new(operand))),
          UnaryOp::Plus => Ok(operand),
        }
      },
      togi_hir::Expr::Binary { op, left, right } => {
        let op = binary_op(*op)?;
        let left = self.expr(body, *left)?;
        let right = self.expr(body, *right)?;
        Ok(VExpr::Binary(op, Box::new(left), Box::new(right)))
      },
      togi_hir::Expr::If {
        condition,
        then_branch,
        else_branch,
      } => {
        let togi_hir::IfCondition::Expr(condition_id) = condition else {
          return Err("`if let` is outside the SMT fragment".to_owned());
        };
        let cond = self.expr(body, *condition_id)?;
        let then_branch = self.expr(body, *then_branch)?;
        let Some(else_id) = else_branch else {
          return Err("`if` without `else` is outside the SMT fragment".to_owned());
        };
        let else_branch = self.expr(body, *else_id)?;
        Ok(VExpr::If {
          cond: Box::new(cond),
          then_branch: Box::new(then_branch),
          else_branch: Box::new(else_branch),
        })
      },
      togi_hir::Expr::Block { statements, tail } => self.block(body, statements, *tail, false),
      togi_hir::Expr::Call { callee, args, .. } => {
        let Some(name) = callee_name(body, *callee) else {
          return Err("call through a computed callee is outside the SMT fragment".to_owned());
        };
        let mut lowered_args = Vec::new();
        for arg in args {
          match arg {
            togi_hir::CallArg::Positional(arg_id) => lowered_args.push(self.expr(body, *arg_id)?),
            togi_hir::CallArg::Spread(_) | togi_hir::CallArg::Named { .. } => {
              return Err("spread/named call arguments are outside the SMT fragment".to_owned());
            },
          }
        }
        if self
          .pure_callees
          .contains(&resolve_callee_key(self.file, self.imports, &name))
        {
          Ok(VExpr::Call {
            name,
            args: lowered_args,
          })
        } else {
          let reason = self
            .package_tags
            .get(&name)
            .map_or("call to unverified/extern function", String::as_str);
          self.axiom(&name, reason);
          Err(format!("call to unverified function `{name}`"))
        }
      },
      other => Err(format!(
        "expression `{}` is outside the pure SMT fragment",
        expr_kind_name(other)
      )),
    }
  }

  pub(super) fn block(
    &mut self,
    body: &Body,
    statements: &[togi_hir::Statement],
    tail: Option<ExprId>,
    top_level: bool,
  ) -> Result<VExpr, String> {
    let mut current = match tail {
      Some(tail_id) => Some(self.expr(body, tail_id)?),
      None => None,
    };
    for statement in statements.iter().rev() {
      match statement {
        togi_hir::Statement::Let {
          pattern,
          init,
          else_block: None,
          ..
        } => {
          let value = self.expr(body, *init)?;
          let rest = current.ok_or_else(|| "block has no result expression".to_owned())?;
          match body.pattern(*pattern) {
            Pattern::Identifier { name, .. } | Pattern::Bind { name, .. } => {
              current = Some(VExpr::Let {
                name: name.clone(),
                value: Box::new(value),
                body: Box::new(rest),
              });
            },
            Pattern::Wildcard => {
              current = Some(rest);
            },
            _ => return Err("destructuring `let` is outside the SMT fragment".to_owned()),
          }
        },
        togi_hir::Statement::Return(Some(value_id)) => {
          if !top_level {
            // A `return` in a nested block (an `if` branch, a
            // `let` initializer, …) exits the function, skipping
            // the enclosing continuation; lowering it to the
            // block's value would silently drop that distinction
            // and prove contracts over the wrong result.
            return Err("`return` inside a nested block is outside the SMT fragment".to_owned());
          }
          current = Some(self.expr(body, *value_id)?);
        },
        togi_hir::Statement::Return(None) => {
          return Err("bare `return` is outside the SMT fragment".to_owned());
        },
        _ => return Err("statement is outside the pure SMT fragment".to_owned()),
      }
    }
    current.ok_or_else(|| "block has no result expression".to_owned())
  }
}

const fn expr_kind_name(expr: &togi_hir::Expr) -> &'static str {
  match expr {
    togi_hir::Expr::ImportMeta => "import.meta",
    togi_hir::Expr::Name(_) => "name",
    togi_hir::Expr::Path(_) => "path",
    togi_hir::Expr::StringLiteral(_) => "string literal",
    togi_hir::Expr::NumberLiteral(_) => "number literal",
    togi_hir::Expr::BooleanLiteral(_) => "boolean literal",
    togi_hir::Expr::Binary { .. } => "binary",
    togi_hir::Expr::Unary { .. } => "unary",
    togi_hir::Expr::Array(_) => "array",
    togi_hir::Expr::Tuple(_) => "tuple",
    togi_hir::Expr::Record { .. } => "record",
    togi_hir::Expr::Template { .. } => "template",
    togi_hir::Expr::If { .. } => "if",
    togi_hir::Expr::Pipe { .. } => "pipe",
    togi_hir::Expr::Range { .. } => "range",
    togi_hir::Expr::Spread(_) => "spread",
    togi_hir::Expr::New { .. } => "new",
    togi_hir::Expr::Index { .. } => "index",
    togi_hir::Expr::Unsafe(_) => "unsafe",
    togi_hir::Expr::Match { .. } => "match",
    togi_hir::Expr::Propagate(_) => "`?`",
    togi_hir::Expr::Try(_) => "try",
    togi_hir::Expr::Await(_) => "await",
    togi_hir::Expr::Return(_) => "return",
    togi_hir::Expr::Break => "break",
    togi_hir::Expr::Continue => "continue",
    togi_hir::Expr::Member { .. } => "member access",
    togi_hir::Expr::Call { .. } => "call",
    togi_hir::Expr::Closure { .. } => "closure",
    togi_hir::Expr::Handle { .. } => "handle",
    togi_hir::Expr::Jsx { .. } => "JSX",
    togi_hir::Expr::Block { .. } => "block",
    togi_hir::Expr::Unsupported { .. } => "unsupported",
  }
}
