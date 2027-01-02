use std::fmt::Write as _;

use togi_hir::{
  BinaryOp,
  CallArg,
  ConstructorKind,
  Expr,
  ExprId,
  JsxAttribute,
  JsxTag,
  RecordField,
  ResolvedExpr,
  UnaryOp,
};
use togi_syntax::TextRange;
use togi_types::{IntrinsicCallKind, PropagateKind, Type};

use super::{
  Builder,
  ModuleChecker,
  await_::call_arg_value,
  packages::{is_concrete, is_spellable},
  paths::{escape_template, is_ident, key_text, quote_string},
};

/// Whether `row` already carries the concrete `Async` effect.
fn row_is_async(row: &togi_types::EffectRow) -> bool {
  row
    .effects
    .iter()
    .any(|app| app.decl.module == "core" && app.decl.name == "Async")
}

/// `ty` with every effect-variable row (the rows an
/// effect-polymorphic instantiation left open) carrying `Async`:
/// the concrete variant a call that selected `Async` sees.
fn with_async_variant(ty: &Type) -> Type {
  match ty.data().clone() {
    togi_types::TypeData::Function {
      params,
      ret,
      effects,
    } => {
      let mut effects = effects;
      if !effects.vars.is_empty() && !row_is_async(&effects) {
        effects.effects.push(togi_types::EffectApp {
          decl: togi_types::DeclKey {
            module: "core".to_owned(),
            name: "Async".to_owned(),
          },
          name: "Async".to_owned(),
          args: Vec::new(),
        });
      }
      Type::function_with_effects(
        params.iter().map(with_async_variant).collect(),
        with_async_variant(&ret),
        effects,
      )
    },
    togi_types::TypeData::Array(elem) => Type::array(with_async_variant(&elem)),
    togi_types::TypeData::Map(key, value) =>
      Type::map(with_async_variant(&key), with_async_variant(&value)),
    togi_types::TypeData::Set(elem) => Type::set(with_async_variant(&elem)),
    togi_types::TypeData::Promise(inner) => Type::promise(with_async_variant(&inner)),
    togi_types::TypeData::Tuple(elems) =>
      Type::tuple(elems.iter().map(with_async_variant).collect()),
    togi_types::TypeData::Record { fields, tail } => Type::new(togi_types::TypeData::Record {
      fields: fields
        .iter()
        .map(|(name, field_ty)| (name.clone(), with_async_variant(field_ty)))
        .collect(),
      tail,
    }),
    togi_types::TypeData::Nominal { decl, name, args } =>
      Type::new(togi_types::TypeData::Nominal {
        decl,
        name,
        args: args.iter().map(with_async_variant).collect(),
      }),
    togi_types::TypeData::Union(members) => Type::new(togi_types::TypeData::Union(
      members.iter().map(with_async_variant).collect(),
    )),
    other => Type::new(other),
  }
}

/// The concrete `Async`-variant spelling of a function type whose
/// top row lacks `Async`, when it has open effect variables at
/// all; `None` when no cast is owed.
fn async_variant_text(checker: &ModuleChecker<'_>, ty: &Type) -> Option<String> {
  let togi_types::TypeData::Function { effects, .. } = ty.data() else {
    return None;
  };
  if row_is_async(effects) {
    return None;
  }
  let variant = with_async_variant(ty);
  let togi_types::TypeData::Function {
    effects: variant_row,
    ..
  } = variant.data()
  else {
    return None;
  };
  if row_is_async(variant_row) {
    Some(checker.ts_type(&variant, &[], false))
  } else {
    None
  }
}

impl Builder<'_> {
  /// The shadow type text and full source range of the outermost
  /// `as` cast on `id` (G3(a)), when one can be forwarded
  /// faithfully: a concrete resolved cast type renders through
  /// `ts_type`; a JavaScript-side name (`HTMLElement`, `THREE.Mesh`)
  /// resolves to `Extern` in togi types, so the written HIR type is
  /// rendered as-is (shadow imports/globals give it meaning).
  /// Anything else (a type variable, `unknown`) keeps the old
  /// cast-dropped behaviour rather than inventing a shadow type.
  pub(super) fn cast_type_text(&self, id: ExprId) -> Option<(String, TextRange)> {
    let cast = self
      .ctx
      .body
      .casts
      .iter()
      .filter(|cast| cast.argument == id && cast.ty.is_some())
      .max_by_key(|cast| {
        cast
          .ty
          .and_then(|ty| self.ctx.source_map.type_ranges.get(ty.index()))
          .map_or(0, |range| u32::from(range.end()))
      })?;
    let ty_id = cast.ty?;
    let resolved = self.ctx.types.cast_type(id)?;
    let ty_text = if is_concrete(resolved) {
      self.checker.ts_type(resolved, &[], false)
    } else if matches!(resolved.data(), togi_types::TypeData::Extern) {
      self.written_ts_type(ty_id, 0)?
    } else {
      return None;
    };
    let arg_range = self.ctx.range(id);
    let range = self
      .ctx
      .source_map
      .type_ranges
      .get(ty_id.index())
      .filter(|ty_range| ty_range.end() >= arg_range.start())
      .map_or(arg_range, |ty_range| {
        TextRange::new(arg_range.start(), ty_range.end())
      });
    Some((ty_text, range))
  }

  /// Renders a written HIR type as shadow TypeScript for a cast to
  /// a JavaScript-side name. `None` (the cast is dropped) for shapes
  /// with no faithful shadow spelling.
  pub(super) fn written_ts_type(&self, ty_id: togi_hir::TypeId, depth: usize) -> Option<String> {
    if depth > 32 {
      return None;
    }
    let render = |this: &Self, id: togi_hir::TypeId| this.written_ts_type(id, depth + 1);
    match self.ctx.body.types.get(ty_id.index())? {
      togi_hir::Type::Reference { names, args } => {
        let args: Option<Vec<String>> = args.iter().map(|arg| render(self, *arg)).collect();
        let args = args?;
        if names.len() == 1 {
          match names[0].as_str() {
            "Number" => return Some("number".to_owned()),
            "Int" => {
              return Some(
                if self.checker.branded {
                  "__TogiInt"
                } else {
                  "number"
                }
                .to_owned(),
              );
            },
            "BigInt" => return Some("bigint".to_owned()),
            "Bool" => return Some("boolean".to_owned()),
            "String" => return Some("string".to_owned()),
            "Never" => return Some("never".to_owned()),
            "Unknown" => return Some("unknown".to_owned()),
            "Array" | "JsArray" => {
              return Some(format!("Array<{}>", args.first()?));
            },
            "Map" | "JsMap" => {
              return Some(format!("Map<{}, {}>", args.first()?, args.get(1)?));
            },
            "Set" => return Some(format!("Set<{}>", args.first()?)),
            "Promise" => return Some(format!("Promise<{}>", args.first()?)),
            "Option" => return Some(format!("({} | undefined)", args.first()?)),
            "Result" => return None,
            _ => {},
          }
        }
        if names.is_empty() || !names.iter().all(|name| is_ident(name)) {
          return None;
        }
        let joined = names.join(".");
        if args.is_empty() {
          Some(joined)
        } else {
          Some(format!("{joined}<{}>", args.join(", ")))
        }
      },
      togi_hir::Type::Tuple(elems) => {
        if elems.is_empty() {
          return Some("void".to_owned());
        }
        let parts: Option<Vec<String>> = elems.iter().map(|elem| render(self, *elem)).collect();
        Some(format!("[{}]", parts?.join(", ")))
      },
      togi_hir::Type::Function { params, ret, .. } => {
        let parts: Option<Vec<String>> = params
          .iter()
          .enumerate()
          .map(|(index, param)| render(self, *param).map(|text| format!("arg{index}: {text}")))
          .collect();
        let ret_text = match ret {
          Some(ret) => render(self, *ret)?,
          None => "void".to_owned(),
        };
        Some(format!("({}) => {}", parts?.join(", "), ret_text))
      },
      togi_hir::Type::Union(members) => {
        if members.is_empty() {
          return None;
        }
        let parts: Option<Vec<String>> =
          members.iter().map(|member| render(self, *member)).collect();
        Some(format!("({})", parts?.join(" | ")))
      },
      togi_hir::Type::Refined(inner) => render(self, *inner),
      togi_hir::Type::Literal(text) => Some(text.trim().to_owned()),
      togi_hir::Type::Record(fields) => {
        let mut members: Vec<String> = Vec::new();
        for field in fields {
          let name = field.name.as_ref()?;
          if !is_ident(name) {
            return None;
          }
          members.push(format!("{}: {}", key_text(name), render(self, field.ty)?));
        }
        if members.is_empty() {
          Some("{}".to_owned())
        } else {
          Some(format!("{{ {} }}", members.join("; ")))
        }
      },
      togi_hir::Type::Unsupported { .. } => None,
    }
  }

  /// The written type as shadow TS, only when every name in it is
  /// spelled in the shadow program (a builtin mapping, a local
  /// shadow type declaration, or a qualified name under a real
  /// shadow import). Bare generic parameters and names the shadow
  /// never declares would read as undefined names, so they return
  /// `None` and the caller falls back to a permissive annotation.
  pub(super) fn written_ts_type_safe(&self, ty_id: togi_hir::TypeId) -> Option<String> {
    if !self.written_type_shadow_safe(ty_id, 0) {
      return None;
    }
    self.written_ts_type(ty_id, 0)
  }

  fn written_type_shadow_safe(&self, ty_id: togi_hir::TypeId, depth: usize) -> bool {
    if depth > 32 {
      return false;
    }
    let safe = |this: &Self, id: togi_hir::TypeId| this.written_type_shadow_safe(id, depth + 1);
    match self.ctx.body.types.get(ty_id.index()) {
      Some(togi_hir::Type::Reference { names, args }) => {
        let head_ok = if names.len() == 1 {
          matches!(
            names[0].as_str(),
            "Number"
              | "Int"
              | "BigInt"
              | "Bool"
              | "String"
              | "Never"
              | "Unknown"
              | "Array"
              | "JsArray"
              | "Map"
              | "JsMap"
              | "Set"
              | "Promise"
              | "Option"
          ) || self
            .checker
            .local_type_names
            .get(&names[0])
            .is_some_and(|shadow| shadow == &names[0])
            || (self.checker.imported_locals.contains(&names[0])
              && !self.checker.any_locals.contains(&names[0]))
        } else {
          !names.is_empty()
            && names.iter().all(|name| is_ident(name))
            && self.checker.imported_locals.contains(&names[0])
            && !self.checker.any_locals.contains(&names[0])
        };
        head_ok && args.iter().all(|arg| safe(self, *arg))
      },
      Some(togi_hir::Type::Tuple(elems) | togi_hir::Type::Union(elems)) =>
        elems.iter().all(|elem| safe(self, *elem)),
      Some(togi_hir::Type::Record(fields)) => fields.iter().all(|field| safe(self, field.ty)),
      Some(togi_hir::Type::Function { params, ret, .. }) =>
        params.iter().all(|param| safe(self, *param)) && ret.is_none_or(|ret| safe(self, ret)),
      Some(togi_hir::Type::Refined(inner)) => safe(self, *inner),
      Some(togi_hir::Type::Literal(_)) => true,
      _ => false,
    }
  }

  pub(super) fn emit_expr_inner(&mut self, id: ExprId) -> bool {
    let start = self.text.len();
    let Some(expr) = self.ctx.body.exprs.get(id.index()).cloned() else {
      return false;
    };
    let ok = match &expr {
      Expr::StringLiteral(text) => {
        self.text.push_str(&quote_string(text));
        true
      },
      Expr::NumberLiteral(text) => {
        self.text.push_str(togi_hir::js_number_text(text));
        true
      },
      Expr::BooleanLiteral(value) => {
        self.text.push_str(if *value { "true" } else { "false" });
        true
      },
      Expr::ImportMeta => {
        self.text.push_str("import.meta");
        true
      },
      Expr::Name(name) => self.emit_name(id, name),
      Expr::Path(segments) => self.emit_path(id, segments),
      Expr::Member { object, name } => self.emit_member(*object, name),
      Expr::Index { object, index } => {
        if !self.emit_expr(*object) {
          return false;
        }
        self.text.push('[');
        self.emit_arg(*index);
        self.text.push(']');
        // A togi array read is the element type (no out-of-range
        // `undefined`): assert it away. A TypeScript array read
        // (an extern/`JsArray` object) keeps TypeScript's rule.
        if self
          .ctx
          .expr_type(*object)
          .is_some_and(|ty| matches!(ty.data(), togi_types::TypeData::Array(_)))
        {
          self.text.push('!');
        }
        true
      },
      Expr::Call { callee, args, .. } => self.emit_call(id, *callee, args),
      Expr::New { callee, args } => self.emit_new(id, *callee, args),
      Expr::Array(elems) | Expr::Tuple(elems) => {
        self.text.push('[');
        for (i, elem) in elems.iter().enumerate() {
          if i > 0 {
            self.text.push_str(", ");
          }
          self.emit_arg(*elem);
        }
        self.text.push(']');
        true
      },
      Expr::Record { fields } => self.emit_record(fields),
      Expr::Template {
        quasis,
        raw_quasis,
        exprs,
        tag,
      } => self.emit_template(quasis, raw_quasis, exprs, *tag),
      Expr::Await(inner) => {
        self.text.push_str("(await ");
        if !self.emit_expr(*inner) {
          return false;
        }
        self.text.push(')');
        true
      },
      Expr::Try(inner) => self.emit_try(*inner),
      Expr::Unsafe(inner) => self.emit_expr(*inner),
      Expr::Propagate(inner) => self.emit_propagate(id, *inner),
      Expr::Spread(inner) => {
        self.text.push_str("...");
        self.emit_expr(*inner)
      },
      Expr::Binary { op, left, right } => self.emit_binary(*op, *left, *right),
      Expr::Unary { op, arg } => self.emit_unary(*op, *arg),
      Expr::Pipe { left, right } => self.emit_pipe(*left, *right),
      Expr::Closure { params, body, .. } => self.emit_closure(id, params, *body),
      Expr::Jsx {
        tag,
        attributes,
        children,
      } => {
        let shadow = self.checker.is_shadow_jsx(self.ctx_index, id, tag);
        shadow && self.emit_jsx(id, tag, attributes, children)
      },
      _ => false,
    };
    if ok {
      self.record(start, self.ctx.range(id));
    }
    ok
  }

  /// Binary operators translate faithfully (`==`/`!=` are strict in
  /// togi codegen too, ADR-0025), parenthesized so guard conditions
  /// like `!parsed.success` or `cur != null` narrow in shadow TS.
  /// Operands emit strictly: a failed operand fails the expression
  /// (callers fall back to a typed placeholder).
  pub(super) fn emit_binary(&mut self, op: BinaryOp, left: ExprId, right: ExprId) -> bool {
    let text = match op {
      BinaryOp::Add => "+",
      BinaryOp::Subtract => "-",
      BinaryOp::Multiply => "*",
      BinaryOp::Power => "**",
      BinaryOp::Divide => "/",
      BinaryOp::Remainder => "%",
      BinaryOp::LessThan => "<",
      BinaryOp::GreaterThan => ">",
      BinaryOp::LessOrEqual => "<=",
      BinaryOp::GreaterOrEqual => ">=",
      BinaryOp::Equal => "===",
      BinaryOp::NotEqual => "!==",
      BinaryOp::And => "&&",
      BinaryOp::Or => "||",
    };
    let cp = self.checkpoint();
    self.text.push('(');
    if !self.emit_guard_operand(left, right) {
      self.rollback(cp);
      return false;
    }
    self.text.push(' ');
    self.text.push_str(text);
    self.text.push(' ');
    if !self.emit_guard_operand(right, left) {
      self.rollback(cp);
      return false;
    }
    self.text.push(')');
    true
  }

  /// Emits one equality operand. A bare `None` compared against an
  /// `Extern`-typed value spells `null` (G3(b)): the extern union
  /// is `T | null`, so `x !== undefined` would not narrow it the
  /// way `x !== null` does; against a real `Option<T>` operand the
  /// usual `undefined` spelling (which narrows `T | undefined`)
  /// is kept.
  fn emit_guard_operand(&mut self, id: ExprId, other: ExprId) -> bool {
    let is_none = matches!(
      self.ctx.resolved.get(&id),
      Some(ResolvedExpr::Constructor(target)) if target.kind == ConstructorKind::None
    );
    if is_none && self.ctx.expr_type(other).is_some_and(|ty| ty.is_extern()) {
      let start = self.text.len();
      self.text.push_str("null");
      self.record(start, self.ctx.range(id));
      return true;
    }
    self.emit_expr(id)
  }

  pub(super) fn emit_unary(&mut self, op: UnaryOp, arg: ExprId) -> bool {
    let text = match op {
      UnaryOp::Negate => "-",
      UnaryOp::Plus => "+",
      UnaryOp::Not => "!",
    };
    let cp = self.checkpoint();
    self.text.push('(');
    self.text.push_str(text);
    if !self.emit_expr(arg) {
      self.rollback(cp);
      return false;
    }
    self.text.push(')');
    true
  }

  pub(super) fn emit_name(&mut self, id: ExprId, name: &str) -> bool {
    // Guard spellings (`cur != null`) stay literals: they cannot be
    // declared, and the literal is what narrows in shadow TS.
    if matches!(name, "null" | "undefined") && !self.ctx.declared_names.contains(name) {
      self.text.push_str(name);
      return true;
    }
    if let Some(ResolvedExpr::Constructor(target)) = self.ctx.resolved.get(&id).cloned() {
      return self.emit_bare_constructor(&target);
    }
    if self.ctx.resolved.contains_key(&id) {
      return false;
    }
    if !is_ident(name) {
      return false;
    }
    // A polymorphic function value flowing into an `Async` slot
    // (passed as a callback) is typed for that variant here.
    let slot_async = self
      .ctx
      .types
      .value_conventions
      .iter()
      .find(|(expr, _)| *expr == id)
      .is_some_and(|(_, convention)| {
        convention
          .slot
          .is_some_and(|slot| slot.is_async && !slot.enclosing)
      });
    let cast_text = if slot_async {
      self
        .ctx
        .expr_type(id)
        .and_then(|ty| async_variant_text(self.checker, &ty))
    } else {
      None
    };
    let start = self.text.len();
    let span_start = self.spans.len();
    // An arrow parameter shadows any import/global of its name.
    if let Some(shadow_name) = self.scoped_name(name) {
      let shadow_name = shadow_name.to_owned();
      self.text.push_str(&shadow_name);
      if let Some(text) = cast_text {
        self.wrap_cast(start, span_start, &text);
      }
      return true;
    }
    if self.checker.imported_locals.contains(name) {
      self.imports_used.insert(name.to_owned());
      self.text.push_str(&togi_hir::js_binding_base(name));
      if let Some(text) = cast_text {
        self.wrap_cast(start, span_start, &text);
      }
      return true;
    }
    let shadowed_global = togi_hir::JS_GLOBALS.contains(&name)
      && !self.ctx.declared_names.contains(name)
      && !self.checker.module_value_names.contains(name);
    if !shadowed_global {
      // A name inference recorded no type for says nothing.
      let ty = self.ctx.expr_type(id).unwrap_or_else(Type::extern_);
      self.declare(name, &ty, id);
    }
    let written = self
      .decl_shadow
      .get(name)
      .map_or(name, String::as_str)
      .to_owned();
    self.text.push_str(&written);
    let cast_text = cast_text.or_else(|| {
      let declared = self
        .decls
        .iter()
        .find(|decl| decl.name == name)?
        .function_ty
        .as_ref()?;
      let own = self.checker.ts_type(&self.ctx.expr_type(id)?, &[], false);
      (own != *declared).then_some(own)
    });
    if let Some(text) = cast_text {
      self.wrap_cast(start, span_start, &text);
    }
    true
  }

  pub(super) fn emit_path(&mut self, id: ExprId, segments: &[String]) -> bool {
    match self.ctx.resolved.get(&id).cloned() {
      Some(ResolvedExpr::Number(name)) => {
        self.text.push_str(&name);
        true
      },
      Some(ResolvedExpr::Constructor(target)) => self.emit_bare_constructor(&target),
      _ => segments.len() == 1 && self.emit_name(id, &segments[0]),
    }
  }

  pub(super) fn emit_bare_constructor(&mut self, target: &togi_hir::ConstructorTarget) -> bool {
    match target.kind {
      ConstructorKind::Variant if target.fields.is_empty() => {
        self.text.push_str(&quote_string(&target.name));
        true
      },
      ConstructorKind::None => {
        self.text.push_str("undefined");
        true
      },
      _ => false,
    }
  }

  /// Emits a member access: `object.name` faithfully, except
  /// `xs.toJs` as a value (ADR-0024), which is the copy arrow so a
  /// concretely typed receiver does not read as a missing `toJs`
  /// property in the shadow program.
  pub(super) fn emit_member(&mut self, object: ExprId, name: &str) -> bool {
    if name == "toJs"
      && let Some(ty) = self.ctx.expr_type(object)
      && let Some(is_map) = match ty.data() {
        togi_types::TypeData::Array(_) => Some(false),
        togi_types::TypeData::Map(..) => Some(true),
        _ => None,
      }
    {
      self.text.push_str("(() => ");
      if !self.emit_copy_of(object, is_map) {
        return false;
      }
      self.text.push(')');
      return true;
    }
    // `.0` on a one-field newtype struct is the payload itself
    // (ADR-0021): the shadow emits the object with no `[0]`.
    if togi_hir::parse_tuple_index(name) == Some(0)
      && self
        .ctx
        .expr_type(object)
        .is_some_and(|ty| self.is_newtype_ty(&ty))
    {
      return self.emit_expr(object);
    }
    if !self.emit_expr(object) {
      return false;
    }
    if togi_hir::is_tuple_index_name(name) {
      self.text.push('[');
      self.text.push_str(
        &togi_hir::parse_tuple_index(name)
          .map_or_else(|| quote_string(name), |index| index.to_string()),
      );
      self.text.push(']');
    } else if is_ident(name) {
      self.text.push('.');
      self.text.push_str(name);
    } else {
      self.text.push('[');
      self.text.push_str(&quote_string(name));
      self.text.push(']');
    }
    true
  }

  /// Emits the shallow-copy shape of `expr` (`[...expr]` or
  /// `new Map(expr)`; ADR-0024) for the shadow program. `false`
  /// (rolled back) when `expr` cannot be emitted.
  pub(super) fn emit_copy_of(&mut self, expr: ExprId, is_map: bool) -> bool {
    let cp = self.checkpoint();
    if is_map {
      self.text.push_str("new Map(");
    } else {
      self.text.push_str("[...(");
    }
    if !self.emit_expr(expr) {
      self.rollback(cp);
      return false;
    }
    self.text.push_str(if is_map { ")" } else { ")]" });
    true
  }

  /// Whether `ty` is a one-field unnamed newtype struct of this
  /// package (`struct UserId(String)`), whose runtime value is its
  /// payload.
  fn is_newtype_ty(&self, ty: &Type) -> bool {
    let togi_types::TypeData::Nominal { decl, .. } = ty.data() else {
      return false;
    };
    let Some(file) =
      togi_db::package_file(self.checker.db, self.checker.package, decl.module.clone())
    else {
      return false;
    };
    let tree = togi_hir::module_item_tree(self.checker.db, file);
    tree.items.iter().any(|item| {
      matches!(item, togi_hir::Item::Struct(s) if s.name == decl.name
        && s.fields.len() == 1 && s.fields[0].name.is_none())
    })
  }

  /// Emits an `Int.div` call (ADR-0017) as truncating division
  /// `Math.trunc((receiver) / (arg))` in the shadow program, so a
  /// `div` inside an extern call argument does not read as a
  /// missing `div` property on `number`. `false` when the callee
  /// is no `Int` `div` call (or its receiver cannot be emitted;
  /// the caller then bails out of the enclosing expression).
  pub(super) fn emit_int_div(&mut self, callee: ExprId, args: &[CallArg]) -> bool {
    let Some(Expr::Member { object, name }) = self.ctx.body.exprs.get(callee.index()).cloned()
    else {
      return false;
    };
    if name != "div" || args.len() != 1 {
      return false;
    }
    self.emit_int_div_parts(object, call_arg_value(&args[0]))
  }

  /// The `(receiver) / (arg)` emission behind [`Self::emit_int_div`],
  /// shared with the pipe forms (`value |> receiver.div`).
  pub(super) fn emit_int_div_parts(&mut self, object: ExprId, arg: ExprId) -> bool {
    let int_receiver = self.ctx.expr_type(object).is_some_and(|ty| ty.is_int())
      || self.is_int_literal_receiver(object);
    if !int_receiver {
      return false;
    }
    let cp = self.checkpoint();
    self.text.push_str("Math.trunc((");
    if !self.emit_expr(object) {
      self.rollback(cp);
      return false;
    }
    self.text.push_str(") / (");
    self.emit_arg(arg);
    self.text.push_str("))");
    true
  }

  /// Whether `object` is an integer literal (`7`, `-7`, `+7`): the
  /// literal forms `Int.div` accepts before any type is recorded.
  fn is_int_literal_receiver(&self, object: ExprId) -> bool {
    match self.ctx.body.exprs.get(object.index()) {
      Some(Expr::NumberLiteral(_)) => true,
      Some(Expr::Unary {
        op: UnaryOp::Negate | UnaryOp::Plus,
        arg,
      }) => matches!(
        self.ctx.body.exprs.get(arg.index()),
        Some(Expr::NumberLiteral(_))
      ),
      _ => false,
    }
  }

  /// Emits a built-in collection conversion call (ADR-0024;
  /// `Array::from`/`Map::from`/`…::fromJsUnchecked` paths and
  /// `toJs` member calls) as its copy shape. `false` when the
  /// callee is none of those (or its operand cannot be emitted;
  /// the caller then bails out of the enclosing expression).
  pub(super) fn emit_js_conversion(&mut self, callee: ExprId, args: &[CallArg]) -> bool {
    // `Array::from(v)` / `Map::from(v)` (and unchecked forms).
    if let Some(Expr::Path(segments)) = self.ctx.body.exprs.get(callee.index())
      && segments.len() == 2
      && matches!(segments[1].as_str(), "from" | "fromJsUnchecked")
      && let Some(is_map) = match segments[0].as_str() {
        "Array" => Some(false),
        "Map" => Some(true),
        _ => None,
      }
    {
      // `Array::from(x, f)`: the real `Array.from` call, so the
      // shadow `Array<B>` and the mapper check against each other.
      if !is_map && args.len() == 2 {
        self.text.push_str("Array.from(");
        self.emit_arg(call_arg_value(&args[0]));
        self.text.push_str(", ");
        self.emit_arg(call_arg_value(&args[1]));
        self.text.push(')');
        return true;
      }
      match args.first() {
        Some(arg) => {
          let arg = call_arg_value(arg);
          if is_map {
            self.text.push_str("new Map(");
            self.emit_arg(arg);
            self.text.push(')');
          } else {
            self.text.push_str("[...(");
            self.emit_arg(arg);
            self.text.push_str(")]");
          }
        },
        None => self.text.push_str("(undefined as any)"),
      }
      return true;
    }
    // `xs.toJs()` / `m.toJs()`.
    if let Some(Expr::Member { object, name }) = self.ctx.body.exprs.get(callee.index()).cloned()
      && name == "toJs"
    {
      return match self.ctx.expr_type(object).map(|ty| ty.data().clone()) {
        Some(togi_types::TypeData::Array(_)) => self.emit_copy_of(object, false),
        Some(togi_types::TypeData::Map(..)) => self.emit_copy_of(object, true),
        _ => {
          let cp = self.checkpoint();
          self.text.push('(');
          if !self.emit_expr(object) {
            self.rollback(cp);
            return false;
          }
          self.text.push_str(" as any)");
          true
        },
      };
    }
    false
  }

  /// The shadow spelling of `inner?`: on a `Result` shadow union
  /// the ok-value (guarded by the `ok` discriminant so tsrs
  /// narrows), on an `Option` shadow union the payload (guarded
  /// by the null test); the error/empty arm spells the typed
  /// placeholder for the propagation result type `id`. Any other
  /// receiver keeps the transparent spelling.
  /// The placeholder for a `?` error/empty arm: the propagate
  /// result type with its brand kept even in the branded pass.
  /// That arm never yields a value (it propagates out of the
  /// enclosing function), so branding it cannot launder the
  /// receiver's ok value — the ternary still takes the brand
  /// from `__r`'s own value type.
  fn placeholder_propagate(&mut self, id: ExprId) {
    self.note_hidden_assignments(id);
    let start = self.text.len();
    let text = match self.ctx.expr_type(id) {
      Some(ty) if is_spellable(&ty) => {
        let ty_text = self.checker.ts_type(&ty, &[], false);
        format!("(undefined as unknown as {ty_text})")
      },
      _ => "(undefined as any)".to_owned(),
    };
    self.text.push_str(&text);
    self.record(start, self.ctx.range(id));
  }

  /// The shadow spelling of `inner.try`: the full `Result` shadow
  /// union, so assigning (or returning) it where a `Result<T, E>`
  /// is expected type-checks for a togi call exactly as it does for
  /// an extern one, and unannotated bindings keep both arms
  /// (`parsed.error`, `parsed.ok == false`). Spelling the inner
  /// operand transparently instead made `let r: Result<Config,
  /// Unknown> = loadConfig(path).await.try` read as a bare `Config`
  /// in the shadow program (TS2322); spelling only the ok arm drops
  /// the `error` arm (TS2339/TS2367 on downstream uses). The
  /// `boolean`-typed IIFE parameter makes tsrs infer the union of
  /// both object shapes while `<inner>` is still emitted (and so
  /// type-checked) once, as the IIFE argument; spelling the
  /// condition as a literal cast instead would trip TS2873
  /// (always-falsy) on the ternary.
  pub(super) fn emit_try(&mut self, inner: ExprId) -> bool {
    let cp = self.checkpoint();
    self.text.push_str(
      "((__t, __c: boolean) => __c ? \
       { ok: true as const, value: __t } : \
       { ok: false as const, error: (undefined as unknown) })(",
    );
    if !self.emit_expr(inner) {
      self.rollback(cp);
      return false;
    }
    self.text.push_str(", undefined as unknown as boolean)");
    true
  }

  pub(super) fn emit_propagate(&mut self, id: ExprId, inner: ExprId) -> bool {
    // Inference's recorded `PropagateKind` decides the branch;
    // the operand-type re-derivation below is only the fallback
    // for a `?` with no recorded kind.
    let recorded = self
      .ctx
      .types
      .propagates
      .iter()
      .find(|(expr, _)| *expr == id)
      .map(|(_, kind)| *kind);
    let (is_result, is_option) = match recorded {
      Some(PropagateKind::Result) => (true, false),
      Some(PropagateKind::Option) => (false, true),
      Some(PropagateKind::Dynamic) => (false, false),
      None => {
        let inner_ty = self.ctx.expr_type(inner);
        (
          inner_ty
            .as_ref()
            .is_some_and(|ty| ty.result_args().is_some()),
          inner_ty
            .as_ref()
            .is_some_and(|ty| ty.option_inner().is_some()),
        )
      },
    };
    if !is_result && !is_option {
      return self.emit_expr(inner);
    }
    // One emission of the receiver, bound to `__r` by an IIFE:
    // spelling it twice (`call().ok ? call().value : …`) reads the
    // second call as a fresh, unnarrowed union in tsrs (TS2339 on
    // `value`, cascading TS2322), while the parameter narrows.
    let cp = self.checkpoint();
    self.text.push_str("((__r) => ");
    if is_result {
      self.text.push_str("__r.ok ? __r.value : ");
    } else {
      self.text.push_str("__r == null ? ");
    }
    self.placeholder_propagate(id);
    if !is_result {
      self.text.push_str(" : __r");
    }
    self.text.push_str(")(");
    if !self.emit_expr(inner) {
      self.rollback(cp);
      return false;
    }
    self.text.push(')');
    true
  }

  /// G3g: the shadow spelling of an `Option` intrinsic combinator
  /// on a G3f-refined plain-name receiver: the decode conditional
  /// runtime codegen emits (`recv == null ? … : …` over the
  /// payload), so the call type-checks against the narrowed
  /// receiver instead of reading as a missing method on `T`.
  /// `false` (rolled back to the caller's typed placeholder) for
  /// shapes with no conditional spelling.
  pub(super) fn emit_refined_option_intrinsic(
    &mut self,
    id: ExprId,
    object: ExprId,
    kind: IntrinsicCallKind,
    args: &[CallArg],
  ) -> bool {
    let cp = self.checkpoint();
    if !self.emit_refined_option_intrinsic_inner(id, object, kind, args) {
      self.rollback(cp);
      return false;
    }
    true
  }

  fn emit_refined_option_intrinsic_inner(
    &mut self,
    id: ExprId,
    object: ExprId,
    kind: IntrinsicCallKind,
    args: &[CallArg],
  ) -> bool {
    let arg = args.first().map(call_arg_value);
    self.text.push_str("((");
    if !self.emit_expr(object) {
      return false;
    }
    self.text.push_str(" == null) ? ");
    // The decoded payload in the present branch: the receiver
    // itself, narrowed by the null test.
    match kind {
      IntrinsicCallKind::Map | IntrinsicCallKind::AndThen => {
        let Some(arg) = arg else { return false };
        self.text.push_str("undefined : (");
        self.emit_arg(arg);
        self.text.push_str(")(");
        if !self.emit_expr(object) {
          return false;
        }
        self.text.push_str("))");
      },
      IntrinsicCallKind::UnwrapOr => {
        let Some(arg) = arg else { return false };
        self.text.push('(');
        self.emit_arg(arg);
        self.text.push_str(") : ");
        if !self.emit_expr(object) {
          return false;
        }
        self.text.push(')');
      },
      IntrinsicCallKind::UnwrapOrElse | IntrinsicCallKind::OrElse => {
        let Some(arg) = arg else { return false };
        self.text.push('(');
        self.emit_arg(arg);
        self.text.push_str(")() : ");
        if !self.emit_expr(object) {
          return false;
        }
        self.text.push(')');
      },
      IntrinsicCallKind::Unwrap => {
        self.placeholder(id);
        self.text.push_str(" : ");
        if !self.emit_expr(object) {
          return false;
        }
        self.text.push(')');
      },
      IntrinsicCallKind::Expect => {
        let Some(arg) = arg else { return false };
        self.text.push('(');
        self.emit_arg(arg);
        self.text.push_str(", ");
        self.placeholder(id);
        self.text.push_str(") : ");
        if !self.emit_expr(object) {
          return false;
        }
        self.text.push(')');
      },
      IntrinsicCallKind::OkOr => {
        let Some(arg) = arg else { return false };
        self.text.push_str("{ ok: false, error: (");
        self.emit_arg(arg);
        self.text.push_str(") } : { ok: true, value: ");
        if !self.emit_expr(object) {
          return false;
        }
        self.text.push_str(" })");
      },
      _ => return false,
    }
    true
  }

  /// The number of bound-evidence parameters a bare-package plain
  /// function callee declares (`choose<T: Ord>` takes one trailing
  /// `$ord_T` in its `.d.ts`), or 0 for any other callee. The shadow
  /// spelling appends placeholder evidence so tsc judges the call
  /// against the real declaration arity.
  fn bare_call_bound_count(&self, callee: ExprId) -> usize {
    let signature = |source: &str, imported: &str| {
      togi_types::bare_pkg_fn_signature(self.checker.db, self.checker.package, source, imported)
    };
    let from_import = |local: &str, imported: &str, namespace: bool| {
      self.checker.tree.items.iter().find_map(|item| {
        let togi_hir::Item::Import(import) = item else {
          return None;
        };
        let kind = if namespace {
          togi_hir::ImportBindingKind::Namespace
        } else {
          togi_hir::ImportBindingKind::Named
        };
        let binding = import
          .bindings
          .iter()
          .find(|binding| binding.local == local && binding.kind == kind)?;
        let source = import.source.as_deref()?;
        let effective = if namespace {
          imported
        } else {
          &binding.imported
        };
        signature(source, effective)
      })
    };
    let sig = match self.ctx.body.exprs.get(callee.index()) {
      Some(Expr::Name(name)) => from_import(name, name, false),
      Some(Expr::Member { object, name }) => match self.ctx.body.exprs.get(object.index()) {
        Some(Expr::Name(ns)) => from_import(ns, name, true),
        _ => None,
      },
      Some(Expr::Path(segments)) if segments.len() == 2 =>
        from_import(&segments[0], &segments[1], true),
      _ => None,
    };
    let Some(sig) = sig else {
      return 0;
    };
    let mut seen: Vec<(String, &'static str)> = Vec::new();
    for (names, all_bounds) in [
      (&sig.type_generic_params, &sig.type_generic_bounds),
      (&sig.generic_params, &sig.generic_bounds),
    ] {
      for (name, bounds) in names.iter().zip(all_bounds.iter()) {
        for bound in bounds {
          let key = (name.clone(), bound.as_str());
          if !seen.contains(&key) {
            seen.push(key);
          }
        }
      }
    }
    seen.len()
  }

  #[allow(
    clippy::too_many_lines,
    reason = "one arm per call shape, mirroring the dispatch it feeds"
  )]
  pub(super) fn emit_call(&mut self, id: ExprId, callee: ExprId, args: &[CallArg]) -> bool {
    // A constructor resolution is recorded on the callee (the
    // name/path/member), and on the call for other shapes: accept
    // either, or a constructor nested in an extern argument
    // (`Promise.resolve(Ok(1))`) degrades to an `any` placeholder
    // and its payload is never checked. Struct constructors are
    // the exception on the callee side: a struct literal whose
    // resolution sits on the callee used to fall through to the
    // ordinary call spelling, and spelling it as a concrete object
    // literal here makes tsc report TS2839 against the nominal
    // shadow type of a same-typed variable it is compared with
    // (`b == Box { value: [1, 2] }`). Struct resolutions recorded
    // on the call itself keep the full object-literal spelling.
    let ctor = self.ctx.resolved.get(&id).or_else(|| {
      self.ctx.resolved.get(&callee).filter(|resolved| {
        !matches!(
          resolved,
          ResolvedExpr::Constructor(target) if target.kind == ConstructorKind::Struct
        )
      })
    });
    if let Some(ResolvedExpr::Constructor(target)) = ctor {
      let target = target.clone();
      return self.emit_constructor_call(&target, args);
    }
    // The built-in `Ref::new(v)` path records no resolution (a
    // user-defined `Ref::new` method does): emit an inline helper
    // call implementing the shadow `Ref<T>` shape around the emitted
    // argument, so that `value` has the cell's type and not the
    // argument's literal type.
    let is_builtin_ref_new = matches!(
      self.ctx.body.exprs.get(callee.index()),
      Some(Expr::Path(segments)) if segments.len() == 2 && segments[0] == "Ref" && segments[1] == "new"
    ) && !self.ctx.resolved.contains_key(&callee);
    if is_builtin_ref_new {
      let inner_text = self
        .ctx
        .expr_type(id)
        .and_then(|ty| ty.ref_inner())
        .filter(is_concrete)
        .map_or_else(
          || "any".to_owned(),
          |inner| self.checker.ts_type(&inner, &[], true),
        );
      // A `Ref<Array<never>>` (e.g. from `Ref::new([])`) would make
      // `.get().push(1)` fail against `never`; widen the unconstrained
      // element to `any` so the cell stays permissive.
      let inner_text = if matches!(
        inner_text.as_str(),
        "Array<never>" | "Array<unknown>" | "Array<any>"
      ) {
        "any".to_owned()
      } else {
        inner_text
      };
      let _ = write!(self.text, "((__v: {inner_text}) => ({{ value: __v }}))(");
      match args.first() {
        Some(arg) => self.emit_arg(call_arg_value(arg)),
        None => self.text.push_str("(undefined as any)"),
      }
      self.text.push(')');
      return true;
    }
    // #3: `unwrapOr` on a nullable extern receiver (`string |
    // null`, `HTMLElement | undefined`, …) spells `??`, not a
    // literal `.unwrapOr(…)` call the shadow type does not have.
    // A togi `Option` receiver is not externish and keeps its
    // intrinsic handling below.
    if args.len() == 1
      && !self.ctx.resolved.contains_key(&callee)
      && let Some(Expr::Member { object, name }) = self.ctx.body.exprs.get(callee.index()).cloned()
      && IntrinsicCallKind::from_method(&name) == Some(IntrinsicCallKind::UnwrapOr)
      && self.checker.is_nullable_extern(self.ctx_index, object, id)
    {
      let cp = self.checkpoint();
      self.text.push_str("((");
      if !self.emit_expr(object) {
        self.rollback(cp);
        return false;
      }
      self.text.push_str(") ?? (");
      self.emit_arg(call_arg_value(&args[0]));
      self.text.push_str("))");
      return true;
    }
    // #6: `useRef(None)` spells `null`: the `undefined` spelling
    // infers React's `MutableRefObject<undefined>` overload,
    // whose `current` cannot flow into a `Ref<HTMLInputElement>`
    // prop; `null` takes the nullable-initial overload instead.
    if args.len() == 1
      && !self.ctx.resolved.contains_key(&callee)
      && matches!(
        self.ctx.body.exprs.get(callee.index()),
        Some(Expr::Name(name)) if name == "useRef"
      )
      && matches!(
        self.ctx.resolved.get(&call_arg_value(&args[0])),
        Some(ResolvedExpr::Constructor(target)) if target.kind == ConstructorKind::None
      )
    {
      let cp = self.checkpoint();
      if !self.emit_expr(callee) {
        self.rollback(cp);
        return false;
      }
      self.text.push_str("(null)");
      return true;
    }
    if !self.ctx.resolved.contains_key(&callee)
      && let Some(ok) = self.emit_ref_method(callee, args)
    {
      return ok;
    }
    // G3(c): an `isSome()`/`isNone()` predicate call on a nullable
    // receiver (an `Extern` value, whose shadow union is `T | null`,
    // or an `Option<T>`, whose shadow union is `T | undefined`)
    // spells the loose null test, which narrows both unions in
    // shadow TS (`el != null` in an `if`/`&&` guard or after an
    // `isNone` early exit). G3g: a recorded predicate intrinsic
    // spells the same test on a G3f-refined receiver too (its
    // recorded type is the payload, not the declared `Option`).
    // Any other intrinsic/method call still bails to the typed
    // placeholder below, except refined receivers (next block). A
    // resolved callee is a user method (e.g. a nominal struct's own
    // `fn S::isSome`): never hijack it for the null-test spelling.
    let recorded_call = self
      .ctx
      .types
      .intrinsic_calls
      .iter()
      .find(|(call, _)| *call == id)
      .map(|(_, record)| record);
    let recorded_option_intrinsic = recorded_call.is_some_and(|record| !record.is_result);
    let recorded_kind = recorded_call.map(|record| record.kind);
    if args.is_empty()
      && !self.ctx.resolved.contains_key(&callee)
      && let Some(Expr::Member { object, name }) = self.ctx.body.exprs.get(callee.index()).cloned()
      && matches!(
        recorded_kind.or_else(|| IntrinsicCallKind::from_method(&name)),
        Some(IntrinsicCallKind::IsSome | IntrinsicCallKind::IsNone)
      )
      && (recorded_option_intrinsic
        || self.checker.is_nullable_extern(self.ctx_index, object, id)
        || self
          .ctx
          .expr_type(object)
          .is_some_and(|ty| ty.is_extern() || ty.option_inner().is_some()))
    {
      let cp = self.checkpoint();
      self.text.push('(');
      if !self.emit_expr(object) {
        self.rollback(cp);
        return false;
      }
      self.text.push_str(
        if recorded_kind.or_else(|| IntrinsicCallKind::from_method(&name))
          == Some(IntrinsicCallKind::IsSome)
        {
          " != null)"
        } else {
          " == null)"
        },
      );
      return true;
    }
    // `unwrap()`/`expect(msg)` on a nullable extern receiver
    // (`Element | null` from `document.querySelector`, …) spells
    // the non-null assertion, not a literal `.unwrap()` call the
    // shadow type does not have (TS2339 on the guarded value;
    // friction-r3-web #4). Like `unwrapOr` above, this is the
    // same predicate the interaction walk uses, so an annotated
    // `Option<T>` binding over an extern initializer takes the
    // spelling too, while a genuine `Option`/`Result` receiver
    // keeps its intrinsic handling. A recorded `Result` intrinsic
    // is excluded outright: `r.unwrap()` on a `Result<Int, String>`
    // bound to an extern initializer (`let r: Result<Int, String> =
    // externResult()`) must keep its normal `Result` intrinsic
    // emission, not degrade to the non-null assertion over the
    // whole union.
    if !recorded_call.is_some_and(|record| record.is_result)
      && !self.ctx.resolved.contains_key(&callee)
      && let Some(Expr::Member { object, name }) = self.ctx.body.exprs.get(callee.index()).cloned()
      && matches!(
        recorded_kind.or_else(|| IntrinsicCallKind::from_method(&name)),
        Some(IntrinsicCallKind::Unwrap | IntrinsicCallKind::Expect)
      )
      && self.checker.is_nullable_extern(self.ctx_index, object, id)
    {
      let kind = recorded_kind.or_else(|| IntrinsicCallKind::from_method(&name));
      let arity_ok = match kind {
        Some(IntrinsicCallKind::Unwrap) => args.is_empty(),
        Some(IntrinsicCallKind::Expect) => args.len() == 1,
        _ => false,
      };
      if arity_ok {
        let cp = self.checkpoint();
        self.text.push('(');
        if kind == Some(IntrinsicCallKind::Expect)
          && let Some(arg) = args.first()
        {
          // Evaluate (and so check) the message, discarding its type.
          self.text.push_str("void (");
          self.emit_arg(call_arg_value(arg));
          self.text.push_str("), ");
        }
        self.text.push('(');
        if !self.emit_expr(object) {
          self.rollback(cp);
          return false;
        }
        self.text.push_str(")!)");
        return true;
      }
    }
    // G3g: an intrinsic combinator on a G3f-refined receiver
    // (recorded type is the payload `T`, declared type is
    // `Option<T>`) spells its runtime decode conditional, not a
    // literal `.map(…)` call on the narrowed payload type.
    if recorded_option_intrinsic
      && let Some(Expr::Member { object, name }) = self.ctx.body.exprs.get(callee.index()).cloned()
      && match self.ctx.body.exprs.get(object.index()) {
        Some(Expr::Name(_)) => true,
        Some(Expr::Path(segments)) => segments.len() == 1,
        _ => false,
      }
      && self.ctx.expr_type(object).is_some_and(|ty| {
        ty.option_inner().is_none()
          && ty.result_args().is_none()
          && !ty.is_extern()
          && !matches!(
            ty.data(),
            togi_types::TypeData::Unknown | togi_types::TypeData::Var(_)
          )
      })
    {
      let Some(kind) = recorded_kind.or_else(|| IntrinsicCallKind::from_method(&name)) else {
        return false;
      };
      return self.emit_refined_option_intrinsic(id, object, kind, args);
    }
    if self
      .ctx
      .types
      .intrinsic_calls
      .iter()
      .any(|(call, _)| *call == id)
      || self
        .ctx
        .types
        .method_calls
        .iter()
        .any(|(call, _)| *call == id)
    {
      return false;
    }
    if let Some(ResolvedExpr::BuiltinNew(name)) = self.ctx.resolved.get(&callee).cloned() {
      self.text.push_str("new ");
      self.text.push_str(&name);
      self.text.push('(');
      self.emit_positional_args(args);
      self.text.push(')');
      return true;
    }
    // The ADR-0024 collection conversions emit their copy shape
    // in the shadow program (a user method of the same path was
    // bailed out above, and a resolved path keeps the generic
    // bail below): `Array::from(v)` / `xs.toJs()` as `[...v]`,
    // `Map::from(v)` / `m.toJs()` as `new Map(v)`, and the
    // `fromJsUnchecked` forms likewise (the shadow only checks
    // types, where copy and alias agree).
    if !self.ctx.resolved.contains_key(&callee) && self.emit_js_conversion(callee, args) {
      return true;
    }
    // An `Int.div` call (ADR-0017) emits its truncating-division
    // shape in the shadow program, like the conversions above.
    if !self.ctx.resolved.contains_key(&callee) && self.emit_int_div(callee, args) {
      return true;
    }
    if self.ctx.resolved.contains_key(&callee) {
      return false;
    }
    // ADR-0007: an `Array` higher-order call whose callback
    // concretely performs `Async` lowers to an inline loop in
    // codegen, never to the native method, so the lib overloads must
    // not judge it (a callback returning a promise cannot satisfy
    // `reduce`'s accumulator, and the awaited result is the loop's
    // array, not an array of promises).
    if self.emit_array_hom_async_call(id, callee, args) {
      return true;
    }
    let cp = self.checkpoint();
    let start = self.text.len();
    if !self.emit_expr(callee) {
      self.rollback(cp);
      return false;
    }
    // A faithful call to an effect-polymorphic callee is typed
    // for the variant this call selected: cast the callee to its
    // concrete `Async` variant so its parameters and result
    // check as the `Promise`-returning instantiation.
    if self.call_selected_async(id)
      && let Some(text) = self
        .ctx
        .expr_type(callee)
        .and_then(|ty| async_variant_text(self.checker, &ty))
    {
      self.wrap_cast(start, cp.1, &text);
    }
    self.text.push('(');
    self.emit_positional_args(args);
    // A bounded bare-package plain function declares trailing
    // bound-evidence parameters in its `.d.ts` that written call
    // sites never spell: append placeholders so the shadow call
    // matches the declaration arity.
    let evidence = self.bare_call_bound_count(callee);
    for index in 0 .. evidence {
      if index > 0 || !args.is_empty() {
        self.text.push_str(", ");
      }
      self.text.push_str("(undefined as any)");
    }
    self.text.push(')');
    true
  }

  /// Emits an `Async`-callback `Array` higher-order call (ADR-0007)
  /// through `any`, with the callback's own parameter types and the
  /// call's togi result type, so its arguments still shadow-check
  /// without the lib overloads judging the native-method shape
  /// codegen never emits. `false` (nothing emitted) for any other
  /// call, or when the shape cannot be spelled.
  pub(super) fn emit_array_hom_async_call(
    &mut self,
    id: ExprId,
    callee: ExprId,
    args: &[CallArg],
  ) -> bool {
    let Some(Expr::Member { object, name }) = self.ctx.body.exprs.get(callee.index()).cloned()
    else {
      return false;
    };
    if !matches!(
      name.as_str(),
      "map" | "filter" | "forEach" | "find" | "findIndex" | "some" | "every" | "flatMap" | "reduce"
    ) {
      return false;
    }
    let Some(receiver_ty) = self.ctx.expr_type(object) else {
      return false;
    };
    if !matches!(receiver_ty.data(), togi_types::TypeData::Array(_)) && !receiver_ty.is_js_array() {
      return false;
    }
    let convention = self
      .ctx
      .types
      .call_conventions
      .iter()
      .find(|(call, _)| *call == id)
      .map(|(_, convention)| *convention);
    if !convention.is_some_and(|convention| convention.is_async) {
      return false;
    }
    let cp = self.checkpoint();
    let emitted = (|| {
      self.text.push('(');
      if !self.emit_expr(object) {
        return false;
      }
      self.text.push_str(" as any).");
      self.text.push_str(&name);
      self.text.push('(');
      for (index, arg) in args.iter().enumerate() {
        if index > 0 {
          self.text.push_str(", ");
        }
        let value = call_arg_value(arg);
        if matches!(arg, CallArg::Spread(_)) {
          self.text.push_str("...");
        }
        // A literal spread of one closure (`...[cb]`) spells the
        // callback typed, like the positional form.
        let spread_elem = if matches!(arg, CallArg::Spread(_)) {
          match self.ctx.body.exprs.get(value.index()) {
            Some(Expr::Array(elems)) if elems.len() == 1 => Some(elems[0]),
            _ => None,
          }
        } else {
          None
        };
        let spelled = index == 0
          && spread_elem.is_some_and(|elem| {
            let inner_cp = self.checkpoint();
            self.text.push('[');
            let typed = self.emit_closure_typed(elem);
            if typed {
              self.text.push(']');
            } else {
              self.rollback(inner_cp);
            }
            typed
          });
        if !spelled && (index > 0 || !self.emit_closure_typed(value)) {
          self.emit_arg(value);
        }
      }
      self.text.push(')');
      let ret_text = self.ctx.expr_type(id).filter(is_concrete).map_or_else(
        || "any".to_owned(),
        |ty| self.checker.ts_type(&ty, &[], false),
      );
      self.text.push_str(" as unknown as ");
      self.text.push_str(&ret_text);
      true
    })();
    if !emitted {
      self.rollback(cp);
    }
    emitted
  }

  /// A closure spelled with its togi parameter types (`(x: number)
  /// => …`), for contexts with no contextual type to infer bare
  /// parameters from. `false` for non-closures and unspellable
  /// parameter shapes (the caller then emits it ordinarily).
  pub(super) fn emit_closure_typed(&mut self, id: ExprId) -> bool {
    let Some(Expr::Closure { params, body, .. }) = self.ctx.body.exprs.get(id.index()).cloned()
    else {
      return false;
    };
    let Some(togi_types::TypeData::Function { params: tys, .. }) =
      self.ctx.expr_type(id).map(|ty| ty.data().clone())
    else {
      return false;
    };
    let cp = self.checkpoint();
    let mut names: Vec<&str> = Vec::new();
    for param in &params {
      if param.pattern.is_some()
        || !is_ident(&param.name)
        || param.name.starts_with('$')
        || names.contains(&param.name.as_str())
      {
        return false;
      }
      names.push(&param.name);
    }
    let scope = names
      .iter()
      .map(|name| ((*name).to_owned(), (*name).to_owned()))
      .collect();
    let outer_return_ty = self.return_ty.take();
    self.scopes.push(scope);
    if super::await_::expr_contains_await(self.ctx, body, 0) {
      self.text.push_str("async ");
    }
    self.text.push('(');
    let param_texts: Vec<String> = params
      .iter()
      .zip(&names)
      .enumerate()
      .map(|(index, (_param, name))| {
        tys.get(index).map_or_else(
          || format!("{name}: any"),
          |ty| format!("{name}: {}", self.checker.ts_type(ty, &[], false)),
        )
      })
      .collect();
    self.text.push_str(&param_texts.join(", "));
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
    self.scopes.pop();
    self.return_ty = outer_return_ty;
    if !ok {
      self.rollback(cp);
      return false;
    }
    true
  }

  /// The `Ref` inner type `id` carries through an extern
  /// call/member (the argument a generic result was inferred
  /// from), when it has one.
  fn generic_ref_inner(&self, id: ExprId, depth: usize) -> Option<Type> {
    if depth > 16 {
      return None;
    }
    if let Some(inner) = self.ctx.expr_type(id).and_then(|ty| ty.ref_inner()) {
      return Some(inner);
    }
    match self.ctx.body.exprs.get(id.index()).cloned()? {
      Expr::Call { callee, args, .. } => {
        if self.ctx.resolved.contains_key(&callee) {
          return None;
        }
        args
          .iter()
          .find_map(|arg| self.generic_ref_inner(super::await_::call_arg_value(arg), depth + 1))
      },
      Expr::New { callee, args } => {
        if self.ctx.resolved.contains_key(&callee) {
          return None;
        }
        args
          .iter()
          .find_map(|&arg| self.generic_ref_inner(arg, depth + 1))
      },
      Expr::Await(inner) => {
        if let Some(ty) = self.ctx.expr_type(inner)
          && let togi_types::TypeData::Promise(inner_ty) = ty.data()
          && let Some(ref_inner) = inner_ty.ref_inner()
        {
          return Some(ref_inner);
        }
        self.generic_ref_inner(inner, depth + 1)
      },
      Expr::Try(inner) | Expr::Propagate(inner) | Expr::Unsafe(inner) =>
        self.generic_ref_inner(inner, depth + 1),
      Expr::Member { object, name } => {
        let object_ty = self.ctx.expr_type(object)?;
        self
          .checker
          .field_ty(self.ctx_index, &object_ty, &name)
          .and_then(|field_ty| field_ty.ref_inner())
          .or_else(|| self.generic_ref_inner(object, depth + 1))
      },
      Expr::Pipe { left, right } => self
        .generic_ref_inner(left, depth + 1)
        .or_else(|| self.generic_ref_inner(right, depth + 1)),
      _ => None,
    }
  }

  /// Emits `get`/`set`/`update` on a `Ref<T>` as the `value` access
  /// they compile to. `None` when the call is not one of them.
  fn emit_ref_method(&mut self, callee: ExprId, args: &[CallArg]) -> Option<bool> {
    let Some(Expr::Member { object, name }) = self.ctx.body.exprs.get(callee.index()).cloned()
    else {
      return None;
    };
    let inner = match self.ctx.expr_type(object).and_then(|ty| ty.ref_inner()) {
      Some(inner) => inner,
      // A `Ref` that comes back through an extern call (`identity(r)`)
      // is still a `Ref` to togi: its togi type is `Extern`, but the
      // argument it was inferred from is the cell.
      None => self.generic_ref_inner(object, 0)?,
    };
    let inner = if is_spellable(&inner) {
      self.checker.ts_type(&inner, &[], true)
    } else {
      "any".to_owned()
    };
    // The argument goes through a typed parameter, so a mismatch is
    // reported on it and a closure's parameter gets its type.
    let helper = match (name.as_str(), args) {
      ("get", []) => {
        let ok = self.emit_expr(object);
        self.text.push_str(".value");
        return Some(ok);
      },
      ("set", [_]) =>
        format!("((__r: {{ value: {inner} }}, __v: {inner}) => {{ __r.value = __v; }})("),
      ("update", [_]) => format!(
        "((__r: {{ value: {inner} }}, __f: (value: {inner}) => {inner}) => {{ __r.value = __f(__r.value); }})("
      ),
      _ => return None,
    };
    let cp = self.checkpoint();
    self.text.push_str(&helper);
    if !self.emit_expr(object) {
      self.rollback(cp);
      return Some(false);
    }
    self.text.push_str(", ");
    self.emit_positional_args(args);
    self.text.push(')');
    Some(true)
  }

  pub(super) fn emit_positional_args(&mut self, args: &[CallArg]) {
    let mut first = true;
    for arg in args {
      match arg {
        CallArg::Positional(expr) | CallArg::Spread(expr) => {
          if !first {
            self.text.push_str(", ");
          }
          first = false;
          if matches!(arg, CallArg::Spread(_)) {
            self.text.push_str("...");
          }
          self.emit_arg(*expr);
        },
        CallArg::Named { value, .. } => {
          // Named arguments only occur on constructors (handled
          // separately); keep the value so arity stays honest.
          if !first {
            self.text.push_str(", ");
          }
          first = false;
          self.emit_arg(*value);
        },
      }
    }
  }

  /// The `T` for `new Promise<T>(…)` from the executor's written
  /// `resolve: fn(T) -> ()` annotation, when there is one.
  fn executor_promise_ty_text(&self, args: &[ExprId]) -> Option<String> {
    let executor = args.first()?;
    let Some(Expr::Closure { params, .. }) = self.ctx.body.exprs.get(executor.index()) else {
      return None;
    };
    let resolve_ty = params.first().and_then(|param| param.ty)?;
    let Some(togi_hir::Type::Function {
      params: fn_params, ..
    }) = self.ctx.body.types.get(resolve_ty.index())
    else {
      return None;
    };
    let value_ty = fn_params.first().copied()?;
    self.written_ts_type_safe(value_ty)
  }

  fn emit_new(&mut self, id: ExprId, callee: ExprId, args: &[ExprId]) -> bool {
    let cp = self.checkpoint();
    if !self.emit_expr(callee) {
      self.rollback(cp);
      return false;
    }
    let callee_text = self.text[cp.0 ..].to_owned();
    let callee_spans: Vec<(usize, usize, TextRange)> = self.spans[cp.1 ..]
      .iter()
      .map(|(s, e, r)| (*s + 4, *e + 4, *r))
      .collect();
    self.rollback(cp);
    self.text.push_str("new ");
    self.text.push_str(&callee_text);
    // `new Promise(executor)` has no source for its generic from
    // the executor alone (an unannotated executor infers
    // `Promise<unknown>`, so `.await` reads `unknown` at a typed
    // boundary). Spell the generic the boundary expects (seeded by
    // `specialize_promise`), else the one the executor's written
    // `resolve` annotation names, so resolve calls and the awaited
    // result are both checked against it.
    let is_promise_global = callee_text == "Promise"
      && !self.ctx.declared_names.contains("Promise")
      && !self.ctx.resolved.contains_key(&callee);
    if is_promise_global
      && let Some(ty_text) = self
        .promise_tys
        .get(&id)
        .cloned()
        .or_else(|| self.executor_promise_ty_text(args))
    {
      self.text.push('<');
      self.text.push_str(&ty_text);
      self.text.push('>');
    }
    self.spans.extend(callee_spans);
    self.text.push('(');
    for (i, arg) in args.iter().enumerate() {
      if i > 0 {
        self.text.push_str(", ");
      }
      self.emit_arg(*arg);
    }
    self.text.push(')');
    true
  }

  fn emit_record(&mut self, fields: &[RecordField]) -> bool {
    // Parenthesized like the constructor literals: a bare `{ … }`
    // at statement position parses as a block in TypeScript.
    self.text.push_str("({ ");
    let mut first = true;
    for field in fields {
      if !first {
        self.text.push_str(", ");
      }
      first = false;
      match field {
        RecordField::Field { key, value } => {
          self.text.push_str(&key_text(key));
          self.text.push_str(": ");
          self.emit_arg(*value);
        },
        RecordField::Spread(base) => {
          self.text.push_str("...");
          self.emit_arg(*base);
        },
      }
    }
    self.text.push_str(" })");
    true
  }

  fn emit_template(
    &mut self,
    quasis: &[String],
    raw_quasis: &[String],
    exprs: &[ExprId],
    tag: Option<ExprId>,
  ) -> bool {
    // A tagged template emits verbatim (`tag\`…${expr}…\``) so shadow TS
    // checks the tag's `TemplateStringsArray` and argument types
    // natively; raw quasis are preserved (`` String.raw`\d+` ``).
    if let Some(tag) = tag {
      if !self.emit_expr(tag) {
        return false;
      }
      self.text.push('`');
      for (i, raw) in raw_quasis.iter().enumerate() {
        self.text.push_str(raw);
        if let Some(expr) = exprs.get(i) {
          self.text.push_str("${");
          self.emit_arg(*expr);
          self.text.push('}');
        }
      }
      self.text.push('`');
      return true;
    }
    self.text.push('`');
    for (i, quasi) in quasis.iter().enumerate() {
      self.text.push_str(&escape_template(quasi));
      if let Some(expr) = exprs.get(i) {
        self.text.push_str("${");
        self.emit_arg(*expr);
        self.text.push('}');
      }
    }
    self.text.push('`');
    true
  }

  /// Emits a real JSX element so tsrs checks intrinsic props
  /// (`JSX.IntrinsicElements`) and extern component props. Attribute
  /// spans map the whole `key={value}` segment to the value's togi
  /// range (the HIR keeps no separate key range), which is the
  /// smallest recorded span overlapping either a wrong-value or an
  /// unknown-attribute diagnostic.
  fn emit_jsx(
    &mut self,
    id: ExprId,
    tag: &JsxTag,
    attributes: &[JsxAttribute],
    children: &[ExprId],
  ) -> bool {
    let tag_start = self.text.len();
    let closing = match tag {
      JsxTag::Intrinsic(name) => {
        if !valid_jsx_tag(name) {
          return false;
        }
        self.text.push('<');
        self.text.push_str(name);
        name.clone()
      },
      JsxTag::Component(tag_expr) => {
        self.text.push('<');
        let cp = self.checkpoint();
        if !self.emit_expr(*tag_expr) {
          self.rollback(cp);
          return false;
        }
        self.record(tag_start, self.ctx.range(*tag_expr));
        self.text[cp.0 ..].to_owned()
      },
      JsxTag::Fragment => return false,
    };
    if matches!(tag, JsxTag::Intrinsic(_)) {
      // No separate tag range exists for intrinsics; the whole
      // element range (recorded by `emit_expr_inner`) covers it.
      self.record(tag_start, self.ctx.range(id));
    }
    for attribute in attributes {
      match attribute {
        JsxAttribute::Field { key, value } => {
          if !valid_jsx_attr(key) {
            return false;
          }
          let attr_start = self.text.len();
          self.text.push(' ');
          self.text.push_str(key);
          self.text.push_str("={");
          self.emit_jsx_attr_value(*value);
          self.text.push('}');
          self.record(attr_start, self.ctx.range(*value));
        },
        JsxAttribute::Spread(value) => {
          self.text.push_str(" {...");
          self.emit_arg(*value);
          self.text.push('}');
        },
      }
    }
    let has_children_attr = attributes
      .iter()
      .any(|attr| matches!(attr, JsxAttribute::Field { key, .. } if key == "children"));
    if children.is_empty() {
      self.text.push_str(" />");
      return true;
    }
    // For extern/component tags, pass JSX children via the `children`
    // prop attribute so tsrs both satisfies required `children` props
    // (Solid `<For>`/`<Show>`, React render-props) and contextually
    // types render-prop callbacks (`item => <span>{item}</span>`).
    if matches!(tag, JsxTag::Component(_)) && !has_children_attr {
      let attr_start = self.text.len();
      self.text.push_str(" children={");
      if children.len() == 1 {
        if !self.emit_jsx_child_expr(children[0]) {
          return false;
        }
      } else {
        self.text.push('[');
        for (index, child) in children.iter().enumerate() {
          if index > 0 {
            self.text.push_str(", ");
          }
          if !self.emit_jsx_child_expr(*child) {
            return false;
          }
        }
        self.text.push(']');
      }
      self.text.push('}');
      if let Some(&first) = children.first() {
        self.record(attr_start, self.ctx.range(first));
      }
      self.text.push_str(" />");
      return true;
    }
    self.text.push('>');
    for child in children {
      if !self.emit_jsx_child(*child) {
        return false;
      }
    }
    self.text.push_str("</");
    self.text.push_str(&closing);
    self.text.push('>');
    true
  }

  fn emit_jsx_child_expr(&mut self, id: ExprId) -> bool {
    let Some(expr) = self.ctx.body.exprs.get(id.index()).cloned() else {
      return false;
    };
    match &expr {
      Expr::Jsx {
        tag: JsxTag::Fragment,
        children,
        ..
      } => {
        self.text.push('[');
        for (index, child) in children.iter().enumerate() {
          if index > 0 {
            self.text.push_str(", ");
          }
          if !self.emit_jsx_child_expr(*child) {
            return false;
          }
        }
        self.text.push(']');
        true
      },
      Expr::Jsx { tag, .. } if self.checker.is_shadow_jsx(self.ctx_index, id, tag) =>
        self.emit_expr(id),
      Expr::Jsx { .. } => {
        let start = self.text.len();
        self.text.push_str("(undefined as any)");
        self.record(start, self.ctx.range(id));
        true
      },
      _ => {
        self.emit_arg(id);
        true
      },
    }
  }

  fn emit_jsx_child(&mut self, id: ExprId) -> bool {
    let Some(expr) = self.ctx.body.exprs.get(id.index()).cloned() else {
      return false;
    };
    match &expr {
      Expr::Jsx {
        tag: JsxTag::Fragment,
        children,
        ..
      } => {
        for child in children {
          if !self.emit_jsx_child(*child) {
            return false;
          }
        }
        true
      },
      Expr::Jsx { tag, .. } if self.checker.is_shadow_jsx(self.ctx_index, id, tag) =>
        self.emit_expr(id),
      // A local togi component (or any non-shadow JSX) as a child:
      // emit a permissive placeholder so tsrs never has to resolve a
      // togi-only component type; props are checked by `togi_types`.
      Expr::Jsx { .. } => {
        let start = self.text.len();
        self.text.push_str("{(undefined as any)}");
        self.record(start, self.ctx.range(id));
        true
      },
      _ => {
        self.text.push('{');
        self.emit_arg(id);
        self.text.push('}');
        true
      },
    }
  }

  /// Emits one attribute value. Array/tuple literals whose element
  /// types are all concrete get an explicit tuple assertion: tsrs
  /// does not contextually type JSX attribute array literals as
  /// tuples (`[1, 2, 3]` against `[number, number, number]` fails),
  /// while the assertion keeps wrong-type and wrong-arity checks.
  fn emit_jsx_attr_value(&mut self, id: ExprId) {
    let elems =
      if let Some(Expr::Array(elems) | Expr::Tuple(elems)) = self.ctx.body.exprs.get(id.index()) {
        elems.clone()
      } else {
        self.emit_arg(id);
        return;
      };
    let elem_types: Option<Vec<String>> = (!elems.is_empty()
      && elems
        .iter()
        .all(|elem| self.ctx.expr_type(*elem).is_some_and(|ty| is_concrete(&ty))))
    .then(|| {
      elems
        .iter()
        .map(|elem| {
          self.checker.ts_type(
            &self.ctx.expr_type(*elem).expect("checked above"),
            &[],
            false,
          )
        })
        .collect()
    });
    let Some(elem_types) = elem_types else {
      self.emit_arg(id);
      return;
    };
    let start = self.text.len();
    self.text.push('[');
    for (index, elem) in elems.iter().enumerate() {
      if index > 0 {
        self.text.push_str(", ");
      }
      self.emit_arg(*elem);
    }
    let _ = write!(self.text, "] as [{}]", elem_types.join(", "));
    self.record(start, self.ctx.range(id));
  }

  /// Emits a single-attribute copy of an intrinsic element per
  /// field attribute, after the full element: tsrs reports only
  /// the first faulty attribute of an element, so a wrong-typed
  /// attribute would hide an unknown one (and vice versa).
  /// Duplicate findings are de-duplicated during diagnostic
  /// mapping. Intrinsic-only: a component probe missing a required
  /// prop would be a spurious error.
  pub(super) fn emit_jsx_attr_probes(&mut self, id: ExprId) {
    let Some(Expr::Jsx {
      tag: tag @ JsxTag::Intrinsic(_),
      attributes,
      ..
    }) = self.ctx.body.exprs.get(id.index()).cloned()
    else {
      return;
    };
    let fields: Vec<JsxAttribute> = attributes
      .iter()
      .filter(|attr| matches!(attr, JsxAttribute::Field { .. }))
      .cloned()
      .collect();
    if fields.len() < 2 {
      return;
    }
    for field in &fields {
      self.text.push_str(";\n");
      let _ = self.emit_jsx(id, &tag, std::slice::from_ref(field), &[]);
    }
  }
}

fn valid_jsx_tag(name: &str) -> bool {
  let mut chars = name.chars();
  chars
    .next()
    .is_some_and(|first| first.is_ascii_alphabetic())
    && name
      .chars()
      .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':'))
}

fn valid_jsx_attr(name: &str) -> bool {
  let mut chars = name.chars();
  chars
    .next()
    .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
    && name
      .chars()
      .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':' | '.'))
}
