use rustc_hash::FxHashMap;
use togi_hir::{CallArg, ConstructorKind, Expr, ExprId, Param, Statement};

use super::{
  Builder,
  await_::{call_arg_value, expr_contains_await},
  paths::{is_ident, key_text, quote_string},
};

impl Builder<'_> {
  pub(super) fn emit_constructor_call(
    &mut self,
    target: &togi_hir::ConstructorTarget,
    args: &[CallArg],
  ) -> bool {
    match target.kind {
      ConstructorKind::Struct => self.emit_struct_constructor(target, args),
      ConstructorKind::Variant => self.emit_variant_constructor(target, args),
      ConstructorKind::Some =>
        if let Some(arg) = args.first() {
          self.emit_arg(call_arg_value(arg));
        } else {
          self.text.push_str("undefined");
        },
      ConstructorKind::None => self.text.push_str("undefined"),
      // Parenthesized: at statement position (a block tail) a bare
      // `{ … }` parses as a block in TypeScript (`{ ok: … }` reads
      // as a label), corrupting the statements around it.
      ConstructorKind::Ok => {
        self.text.push_str("({ ok: true, value: ");
        if let Some(arg) = args.first() {
          self.emit_arg(call_arg_value(arg));
        }
        self.text.push_str(" })");
      },
      ConstructorKind::Err => {
        self.text.push_str("({ ok: false, error: ");
        if let Some(arg) = args.first() {
          self.emit_arg(call_arg_value(arg));
        }
        self.text.push_str(" })");
      },
    }
    true
  }

  fn emit_struct_constructor(&mut self, target: &togi_hir::ConstructorTarget, args: &[CallArg]) {
    if target.fields.len() == 1 && target.fields[0].is_none() && args.len() == 1 {
      self.emit_arg(call_arg_value(&args[0]));
      return;
    }
    self.text.push_str("({ ");
    let mut first = true;
    for (i, arg) in args.iter().enumerate() {
      if !first {
        self.text.push_str(", ");
      }
      first = false;
      match arg {
        CallArg::Spread(base) => {
          self.text.push_str("...");
          self.emit_arg(*base);
        },
        CallArg::Named { key, value } => {
          self.text.push_str(&key_text(key));
          self.text.push_str(": ");
          self.emit_arg(*value);
        },
        CallArg::Positional(value) => {
          let key = target
            .fields
            .get(i)
            .and_then(|f| f.as_deref())
            .unwrap_or("value");
          self.text.push_str(&key_text(key));
          self.text.push_str(": ");
          self.emit_arg(*value);
        },
      }
    }
    self.text.push_str(" })");
  }

  fn emit_variant_constructor(&mut self, target: &togi_hir::ConstructorTarget, args: &[CallArg]) {
    if target.fields.is_empty() {
      self.text.push_str(&quote_string(&target.name));
      return;
    }
    self.text.push_str("({ ");
    let tag = if target.tag.is_empty() {
      "type"
    } else {
      &target.tag
    };
    self.text.push_str(&key_text(tag));
    self.text.push_str(": ");
    self.text.push_str(&quote_string(&target.name));
    for (i, arg) in args.iter().enumerate() {
      self.text.push_str(", ");
      match arg {
        CallArg::Named { key, value } => {
          self.text.push_str(&key_text(key));
          self.text.push_str(": ");
          self.emit_arg(*value);
        },
        CallArg::Positional(value) => {
          let key = target
            .fields
            .get(i)
            .and_then(|f| f.as_deref())
            .unwrap_or("value");
          self.text.push_str(&key_text(key));
          self.text.push_str(": ");
          self.emit_arg(*value);
        },
        CallArg::Spread(base) => {
          self.text.push_str("...");
          self.emit_arg(*base);
        },
      }
    }
    self.text.push_str(" })");
  }

  /// Emits a closure as a real TypeScript arrow function. A
  /// parameter the source annotated keeps its written annotation
  /// (when the shadow can spell it; otherwise `any`), so it does
  /// not depend on the enclosing extern signature for a contextual
  /// type (`http.createServer((req: http.IncomingMessage, …) => …)`
  /// must not read as implicit `any`); an unannotated parameter
  /// stays bare, so `tsrs` infers it from the enclosing signature
  /// (`Promise<number>.then` contextually types `x` as `number`).
  /// Pattern parameters and other shapes the shadow cannot spell
  /// fall back (`false`) to the caller's `(undefined as any)`
  /// placeholder.
  pub(super) fn emit_closure(&mut self, id: ExprId, params: &[Param], body: ExprId) -> bool {
    let cp = self.checkpoint();
    let mut names: Vec<&str> = Vec::new();
    for param in params {
      if param.pattern.is_some()
        || !is_ident(&param.name)
        || param.name.starts_with('$')
        || names.contains(&param.name.as_str())
      {
        return false;
      }
      names.push(&param.name);
    }
    let is_async = expr_contains_await(self.ctx, body, 0);
    // Parameters take their renamed shadow spelling (`package_`);
    // a parameter intentionally reuses the outer binding's own
    // shadow name when it shadows that same togi name.
    let mut shadows: Vec<String> = Vec::new();
    for name in &names {
      let base = togi_hir::js_binding_base(name);
      let shadow = if !self.shadow_taken(&base) && !shadows.iter().any(|prior| prior == &base)
        || self.decl_shadow.get(*name) == Some(&base)
        || self.scoped_name(name) == Some(base.as_str())
      {
        base
      } else {
        self.fresh_shadow(name)
      };
      shadows.push(shadow);
    }
    let scope: FxHashMap<String, String> = names
      .iter()
      .zip(&shadows)
      .map(|(name, shadow)| ((*name).to_owned(), shadow.clone()))
      .collect();
    // A closure body returns from the closure, not the enclosing
    // function: its `return`s must not be checked against the
    // outer declared return type.
    let outer_return_ty = self.return_ty.take();
    let outer_stale = std::mem::take(&mut self.stale);
    self.scopes.push(scope);
    // Parenthesized, so an immediately-invoked closure calls the
    // arrow, not its body.
    self.text.push('(');
    if is_async {
      self.text.push_str("async ");
    }
    self.text.push('(');
    let param_texts: Vec<String> = params
      .iter()
      .zip(&shadows)
      .map(|(param, name)| {
        param.ty.map_or_else(
          || name.clone(),
          |ty| {
            self
              .written_ts_type_safe(ty)
              .map_or_else(|| format!("{name}: any"), |text| format!("{name}: {text}"))
          },
        )
      })
      .collect();
    // Record each parameter name's shadow span against its togi
    // range, so a TS7006 on a bare parameter maps to the parameter
    // itself (the caller in `check` suppresses it only for
    // unannotated `Extern`-typed parameters; see there).
    let params_start = self.text.len();
    self.text.push_str(&param_texts.join(", "));
    let mut offset = params_start;
    for (index, (param_text, shadow)) in param_texts.iter().zip(&shadows).enumerate() {
      if let Some(range) = self
        .ctx
        .source_map
        .closure_param_ranges
        .get(id.index())
        .and_then(|ranges| ranges.get(index))
      {
        self.spans.push((offset, offset + shadow.len(), *range));
      }
      offset += param_text.len() + 2;
    }
    self.text.push_str(") => ");
    let ok = match self.ctx.body.exprs.get(body.index()).cloned() {
      Some(Expr::Block { statements, tail }) => self.emit_arrow_block(&statements, tail),
      Some(_) => {
        self.text.push('(');
        self.emit_arg(body);
        self.text.push(')');
        true
      },
      None => false,
    };
    self.text.push(')');
    self.scopes.pop();
    self.return_ty = outer_return_ty;
    self.stale.extend(outer_stale);
    if !ok {
      self.rollback(cp);
    }
    ok
  }

  /// Emits a closure block body as `{ …; return <tail>; }`.
  /// Statements outside the shadow subset fail the whole closure.
  pub(super) fn emit_arrow_block(
    &mut self,
    statements: &[Statement],
    tail: Option<ExprId>,
  ) -> bool {
    self.scopes.push(FxHashMap::default());
    self.text.push_str("{ ");
    let mut ok = true;
    for statement in statements {
      if !ok {
        break;
      }
      match statement {
        Statement::Let { pattern, init, .. } => {
          let name = match self.ctx.body.patterns.get(pattern.index()) {
            Some(
              togi_hir::Pattern::Bind { name, .. } | togi_hir::Pattern::Identifier { name, .. },
            ) if is_ident(name) && !name.starts_with('$') => name.clone(),
            _ => {
              ok = false;
              break;
            },
          };
          let (init_text, init_spans) = self.capture(|this| this.emit_arg(*init));
          let shadow_name = self.bind(&name);
          self.text.push_str("let ");
          self.text.push_str(&shadow_name);
          self.text.push_str(" = ");
          self.append(&init_text, init_spans);
          self.text.push_str("; ");
          self.end_stale_narrowing();
        },
        Statement::Assign { target, value, .. } => {
          let cp = self.checkpoint();
          if self.emit_expr(*target) {
            self.text.push_str(" = ");
            self.emit_arg(*value);
            self.text.push_str("; ");
            self.end_stale_narrowing();
          } else {
            self.rollback(cp);
            ok = false;
          }
        },
        Statement::Expr(expr) => {
          self.emit_arg(*expr);
          self.text.push_str("; ");
          self.end_stale_narrowing();
        },
        Statement::Return(Some(expr)) => {
          self.text.push_str("return ");
          self.emit_arg(*expr);
          self.text.push_str("; ");
        },
        Statement::Return(None) => self.text.push_str("return; "),
        Statement::LocalFn { name, definition } if is_ident(name) => {
          let shadow_name = self.bind(name);
          self.text.push_str("const ");
          self.text.push_str(&shadow_name);
          self.text.push_str(" = ");
          self.emit_arg(*definition);
          self.text.push_str("; ");
        },
        _ => ok = false,
      }
    }
    if ok && let Some(tail) = tail {
      self.text.push_str("return ");
      self.emit_arg(tail);
      self.text.push_str("; ");
    }
    self.text.push('}');
    self.scopes.pop();
    ok
  }

  pub(super) fn emit_pipe(&mut self, left: ExprId, right: ExprId) -> bool {
    let cp = self.checkpoint();
    self.text.push('(');
    let right_expr = self.ctx.body.exprs.get(right.index()).cloned();
    // `value |> receiver.div` / `value |> receiver.div()` (ADR-0017):
    // the piped value is the divisor argument.
    let div_handled = match &right_expr {
      Some(Expr::Member { object, name }) if name == "div" =>
        self.emit_int_div_parts(*object, left),
      Some(Expr::Call { callee, args, .. }) if args.is_empty() => {
        match self.ctx.body.exprs.get(callee.index()).cloned() {
          Some(Expr::Member { object, name }) if name == "div" =>
            self.emit_int_div_parts(object, left),
          _ => false,
        }
      },
      _ => false,
    };
    let ok = div_handled
      || match right_expr {
        Some(Expr::Call { callee, args, .. }) =>
          if self.emit_expr(callee) {
            self.text.push('(');
            self.emit_arg(left);
            for arg in &args {
              self.text.push_str(", ");
              self.emit_arg(call_arg_value(arg));
            }
            self.text.push(')');
            true
          } else {
            false
          },
        _ =>
          if self.emit_expr(right) {
            self.text.push('(');
            self.emit_arg(left);
            self.text.push(')');
            true
          } else {
            false
          },
      };
    if ok {
      self.text.push(')');
    } else {
      self.rollback(cp);
    }
    ok
  }
}
