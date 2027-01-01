use std::fmt::Write as _;

use rustc_hash::{FxHashMap, FxHashSet};
use togi_hir::{BinaryOp, Expr, ExprId, ForIterable, IfCondition, PatternId, Statement};
use togi_syntax::TextRange;
use togi_types::Type;

use super::{
  Block,
  BodyCtx,
  Builder,
  Checkpoint,
  Decl,
  Interaction,
  InteractionKind,
  ModuleChecker,
  StaleVar,
  collect::{PathSeg, pattern_contains, pattern_origin_expr, pattern_path},
  packages::{discard_unit, is_checkable, is_spellable},
  paths::is_ident,
};

/// Text taken out of a [`Builder`], with spans relative to its start.
type CapturedText = (String, Vec<(usize, usize, TextRange)>);

/// Separates a shadowing binding's name from its number in the shadow
/// file; [`source_names`] removes both from messages.
const RENAME_MARK: &str = "__togi";

/// Whether `pattern` destructures (is not a plain name binding).
fn is_composite_pattern(body: &togi_hir::Body, pattern: PatternId) -> bool {
  !matches!(
    body.patterns.get(pattern.index()),
    Some(togi_hir::Pattern::Bind { .. } | togi_hir::Pattern::Identifier { .. })
  )
}

/// Whether `pattern` binds `name` anywhere inside it.
fn pattern_binds_name(
  body: &togi_hir::Body,
  pattern: togi_hir::PatternId,
  name: &str,
  depth: usize,
) -> bool {
  if depth > 32 {
    return false;
  }
  let inside = |pattern| pattern_binds_name(body, pattern, name, depth + 1);
  match body.patterns.get(pattern.index()) {
    Some(
      togi_hir::Pattern::Bind { name: bound, .. }
      | togi_hir::Pattern::Identifier { name: bound, .. },
    ) => bound == name,
    Some(togi_hir::Pattern::Tuple(elems) | togi_hir::Pattern::Or(elems)) =>
      elems.iter().any(|elem| inside(*elem)),
    Some(togi_hir::Pattern::Array(elems)) => elems.iter().any(|elem| match elem {
      togi_hir::ArrayPatternElement::Pattern(pattern)
      | togi_hir::ArrayPatternElement::Rest(Some(pattern)) => inside(*pattern),
      togi_hir::ArrayPatternElement::Rest(None) => false,
    }),
    Some(togi_hir::Pattern::Record { fields, .. }) =>
      fields.iter().any(|field| inside(field.pattern)),
    Some(togi_hir::Pattern::PathVariant { fields, .. }) =>
      fields.iter().any(|field| inside(field.pattern)),
    _ => false,
  }
}

/// `message` with the names the source has.
pub(super) fn source_names(message: &str) -> String {
  let renamed = strip_renames(message);
  // Reserved-word shadow names (`package_`, `delete_$1`) read as
  // the togi name they spell.
  let mut out = String::new();
  let mut token_start: Option<usize> = None;
  let flush = |out: &mut String, token: &str| {
    out.push_str(&source_token(token));
  };
  for (index, ch) in renamed.char_indices() {
    if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' {
      if token_start.is_none() {
        token_start = Some(index);
      }
    } else if let Some(start) = token_start.take() {
      flush(&mut out, &renamed[start .. index]);
      out.push(ch);
    } else {
      out.push(ch);
    }
  }
  if let Some(start) = token_start {
    flush(&mut out, &renamed[start ..]);
  }
  out
}

/// One identifier token of a diagnostic message with its reserved
/// shadow suffix removed (`package_` -> `package`,
/// `delete_$1` -> `delete`); any other token is unchanged.
fn source_token(token: &str) -> String {
  if let Some(stem) = token.strip_suffix('_')
    && togi_hir::is_js_reserved_word(stem)
  {
    return stem.to_owned();
  }
  if let Some((stem, suffix)) = token.rsplit_once("_$")
    && !suffix.is_empty()
    && suffix.bytes().all(|byte| byte.is_ascii_digit())
    && togi_hir::is_js_reserved_word(stem)
  {
    return stem.to_owned();
  }
  token.to_owned()
}

/// `message` with the `__togiN` shadowing suffixes removed.
fn strip_renames(message: &str) -> String {
  let mut out = String::new();
  let mut rest = message;
  while let Some(at) = rest.find(RENAME_MARK) {
    let after = &rest[at + RENAME_MARK.len() ..];
    let digits = after.len()
      - after
        .trim_start_matches(|ch: char| ch.is_ascii_digit())
        .len();
    let kept = if digits == 0 {
      at + RENAME_MARK.len()
    } else {
      at
    };
    out.push_str(&rest[.. kept]);
    rest = &after[digits ..];
  }
  out.push_str(rest);
  out
}

/// Whether `id` is an integer literal (`7`, `-7`, `1_000`).
fn integer_literal_text(id: ExprId, ctx: &BodyCtx) -> bool {
  match ctx.body.exprs.get(id.index()) {
    Some(Expr::NumberLiteral(text)) => {
      let cleaned: String = text.chars().filter(|ch| *ch != '_').collect();
      let cleaned = cleaned.strip_suffix('n').unwrap_or(&cleaned);
      if let Some(hex) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
      {
        return i64::from_str_radix(hex, 16).is_ok();
      }
      cleaned
        .parse::<f64>()
        .is_ok_and(|number| number.is_finite() && number.fract() == 0.0)
    },
    Some(Expr::Unary {
      op: togi_hir::UnaryOp::Negate | togi_hir::UnaryOp::Plus,
      arg,
    }) => integer_literal_text(*arg, ctx),
    _ => false,
  }
}

/// The variable at the root of an assignment target (`v`, `v.x`,
/// `v[0]`), as the expression that names it and its name.
fn assigned_variable(ctx: &BodyCtx, mut target: ExprId) -> Option<(ExprId, &str)> {
  loop {
    match ctx.body.exprs.get(target.index())? {
      Expr::Member { object, .. } | Expr::Index { object, .. } => target = *object,
      Expr::Name(name) => return Some((target, name)),
      Expr::Path(segments) if segments.len() == 1 => return Some((target, &segments[0])),
      _ => return None,
    }
  }
}

impl ModuleChecker<'_> {
  /// Return type checked by explicit `return` statements in a
  /// compound `Seq`/`If` interaction: the enclosing function's
  /// declared return type, or `None` for compounds collected inside
  /// a closure (whose `return`s belong to the closure, not the host).
  fn interaction_return_ty(ctx: &BodyCtx, kind: &InteractionKind) -> Option<togi_types::Type> {
    match kind {
      InteractionKind::If {
        in_closure: true, ..
      }
      | InteractionKind::Seq {
        in_closure: true, ..
      } => None,
      _ => ctx.types.return_type.clone().filter(is_checkable),
    }
  }

  /// Emits one interaction as an async immediately-invoked block
  /// (async so `.await` translates), with spans relative to its start.
  pub(super) fn emit_interaction(&self, interaction: &Interaction, index: usize) -> Block {
    let ctx = &self.contexts[interaction.ctx];
    let mut builder = Builder {
      return_ty: Self::interaction_return_ty(ctx, &interaction.kind),
      ..Builder::new(self, interaction.ctx)
    };
    let ok = match &interaction.kind {
      InteractionKind::Expr(id) => builder.emit_expr(*id),
      InteractionKind::Assign { target, value } => {
        let target_start = builder.text.len();
        let target_ok = builder.emit_expr(*target);
        if target_ok {
          let target_end = builder.text.len();
          builder.text.push_str(" = ");
          builder.emit_arg(*value);
          // tsrs points TS2322 at the target; record that shadow
          // range against the value so it maps to the value span.
          let range = builder.ctx.range(*value);
          builder.spans.push((target_start, target_end, range));
        }
        target_ok
      },
      // Its value is in the compound statement's block.
      InteractionKind::Boundary { compound: true, .. } => false,
      InteractionKind::Boundary { value, ty, .. } => {
        builder.emit_boundary(*value, ty, index);
        true
      },
      InteractionKind::Jsx(id) => {
        let ok = builder.emit_expr(*id);
        if ok {
          builder.emit_jsx_attr_probes(*id);
        }
        ok
      },
      InteractionKind::If { id, return_ty, .. } => {
        let cp = builder.checkpoint();
        if builder.emit_if_statement_ret(*id, return_ty.clone().filter(is_checkable)) {
          true
        } else {
          // The condition could not be spelled after all: fall back
          // to the old detached branch emission inside this block.
          builder.rollback(cp);
          builder.emit_if_branches_detached(*id)
        }
      },
      InteractionKind::Seq {
        statements,
        tail,
        return_ty,
        ..
      } => {
        let cp = builder.checkpoint();
        // The braces keep the sequence's own `let`s apart from the
        // declarations hoisted above it.
        builder.text.push_str("{\n");
        if builder.emit_statements_ret(statements, *tail, return_ty.clone().filter(is_checkable)) {
          builder.text.push('}');
        } else {
          builder.rollback(cp);
          for statement in statements {
            builder.emit_statement_fallback(statement);
          }
          if let Some(tail) = tail {
            builder.emit_arg(*tail);
          }
        }
        true
      },
    };
    let imports_used = builder.imports_used;
    if !ok {
      return Block {
        text: String::new(),
        spans: Vec::new(),
        imports_used,
      };
    }
    let mut block = String::from("(async () => {\n");
    let mut spans: Vec<(usize, usize, TextRange)> = Vec::new();
    for decl in &builder.decls {
      let line_start = block.len();
      for &(start, end, range) in &decl.spans {
        spans.push((line_start + start, line_start + end, range));
      }
      block.push_str(&decl.line);
      block.push('\n');
    }
    let body_offset = block.len();
    block.push_str(&builder.text);
    block.push_str(";\n})();\n");
    for (start, end, range) in builder.spans {
      spans.push((body_offset + start, body_offset + end, range));
    }
    Block {
      text: block,
      spans,
      imports_used,
    }
  }
}

impl<'m> Builder<'m> {
  pub(super) fn new(checker: &'m ModuleChecker<'m>, ctx_index: usize) -> Self {
    Self {
      checker,
      ctx: &checker.contexts[ctx_index],
      ctx_index,
      text: String::new(),
      spans: Vec::new(),
      decls: Vec::new(),
      decl_names: FxHashSet::default(),
      decl_shadow: FxHashMap::default(),
      depth: 0,
      scopes: Vec::new(),
      renamed: 0,
      stale: Vec::new(),
      imports_used: FxHashSet::default(),
      return_ty: None,
      bound_counter: 0,
      promise_tys: FxHashMap::default(),
      branded: checker.branded,
    }
  }
}

impl Builder<'_> {
  pub(super) const fn checkpoint(&self) -> Checkpoint {
    (self.text.len(), self.spans.len(), self.decls.len())
  }

  pub(super) fn rollback(&mut self, cp: Checkpoint) {
    self.text.truncate(cp.0);
    self.spans.truncate(cp.1);
    for decl in self.decls.drain(cp.2 ..) {
      self.decl_names.remove(&decl.name);
      self.decl_shadow.remove(&decl.name);
    }
  }

  pub(super) fn record(&mut self, start: usize, range: TextRange) {
    let end = self.text.len();
    self.spans.push((start, end, range));
  }

  /// The shadow name of the innermost arrow parameter or block local
  /// that binds `name`.
  pub(super) fn scoped_name(&self, name: &str) -> Option<&str> {
    self
      .scopes
      .iter()
      .rev()
      .find_map(|scope| scope.get(name))
      .map(String::as_str)
  }

  /// Whether some other shadow binding already spells `shadow`.
  pub(super) fn shadow_taken(&self, shadow: &str) -> bool {
    self.decl_shadow.values().any(|taken| taken == shadow)
      || self
        .scopes
        .iter()
        .any(|scope| scope.values().any(|taken| taken == shadow))
      || self
        .checker
        .imported_locals
        .iter()
        .any(|name| togi_hir::js_binding_base(name) == shadow)
      || self
        .checker
        .any_locals
        .iter()
        .any(|name| togi_hir::js_binding_base(name) == shadow)
  }

  /// A shadow name no live binding spells: reserved words take
  /// their `$`-free renamed form (`package__togi1`); messages map
  /// it back through [`source_names`].
  pub(super) fn fresh_shadow(&mut self, name: &str) -> String {
    loop {
      self.renamed += 1;
      let candidate = format!("{name}{RENAME_MARK}{}", self.renamed);
      if !self.shadow_taken(&candidate) {
        return candidate;
      }
    }
  }

  /// The shadow name of a hoisted declaration of `name`: the
  /// renamed binding (`package_`), or a fresh name when that
  /// spelling is another binding's.
  pub(super) fn decl_shadow_name(&mut self, name: &str) -> String {
    let base = togi_hir::js_binding_base(name);
    if self.shadow_taken(&base) {
      self.fresh_shadow(name)
    } else {
      base
    }
  }

  /// Whether `name` is declared `mut` by any pattern in context
  /// `ctx_index`: the shadow spells such bindings `let` and
  /// immutable ones `const`, so the branded walk can tell a
  /// binding whose initializer still vouches for its value from
  /// one a later assignment may have replaced.
  fn pattern_is_mutable(&self, ctx_index: usize, name: &str) -> bool {
    self.checker.contexts[ctx_index]
      .body
      .patterns
      .iter()
      .any(|pattern| {
        matches!(
          pattern,
          togi_hir::Pattern::Bind { name: bound, mutable: true }
            | togi_hir::Pattern::Identifier { name: bound, mutable: true }
          if bound == name
        )
      })
  }

  /// Binds `name` in the innermost scope and returns its shadow name.
  /// A binding that shadows another gets a name of its own, so it has
  /// neither the other's type nor its narrowing. Call it after the
  /// initializer is emitted: that still sees the shadowed binding.
  pub(super) fn bind(&mut self, name: &str) -> String {
    let shadowed = self.decl_shadow.contains_key(name)
      || self.decl_names.contains(name)
      || self.scoped_name(name).is_some()
      || self.checker.imported_locals.contains(name);
    let base = togi_hir::js_binding_base(name);
    let shadow_name = if !shadowed && !self.shadow_taken(&base) {
      base
    } else {
      self.fresh_shadow(name)
    };
    if let Some(scope) = self.scopes.last_mut() {
      scope.insert(name.to_owned(), shadow_name.clone());
    }
    shadow_name
  }

  /// Runs `emit` and takes back what it appended, with spans relative
  /// to the start of the text.
  pub(super) fn capture(&mut self, emit: impl FnOnce(&mut Self)) -> CapturedText {
    let (text_start, span_start, _) = self.checkpoint();
    emit(self);
    let text = self.text.split_off(text_start);
    let spans = self
      .spans
      .drain(span_start ..)
      .map(|(start, end, range)| (start - text_start, end - text_start, range))
      .collect();
    (text, spans)
  }

  /// Appends captured text.
  pub(super) fn append(&mut self, text: &str, spans: Vec<(usize, usize, TextRange)>) {
    let offset = self.text.len();
    self.text.push_str(text);
    self.spans.extend(
      spans
        .into_iter()
        .map(|(start, end, range)| (start + offset, end + offset, range)),
    );
  }

  /// Ends the narrowing of every variable assigned inside an
  /// expression the last statement replaced with a placeholder. A
  /// closure sees a variable that is assigned later at its declared
  /// type, so reading it through one forgets what was narrowed.
  pub(super) fn end_stale_narrowing(&mut self) {
    for var in std::mem::take(&mut self.stale) {
      let StaleVar {
        name,
        values,
        compound,
      } = &var;
      if *compound || values.is_empty() {
        let _ = writeln!(
          self.text,
          "{{ const __togi_widen = () => {name}; {name} = __togi_widen(); }}"
        );
        continue;
      }
      // Replay each hidden assignment through a generic join: the
      // inferred `T` is the union of the narrowed type and every
      // assigned value's type, so a nullable assignment re-widens
      // while a `string` assignment keeps the narrowing.
      for value in values {
        let (text, spans) = self.capture(|this| {
          this.emit_arg(*value);
        });
        // A `const` keeps the narrowed type a closure would lose.
        let _ = write!(
          self.text,
          "{{ const __togi_narrowed = {name}; {name} = (<T>(__f: () => T, __g: () => T) => __g())(() => __togi_narrowed, () => "
        );
        self.append(&text, spans);
        self.text.push_str("); }\n");
      }
    }
  }

  /// Notes the variables assigned inside `id`, which the shadow file
  /// does not contain.
  pub(super) fn note_hidden_assignments(&mut self, id: ExprId) {
    let hidden = self.ctx.range(id);
    for expr in &self.ctx.body.exprs {
      let Expr::Block { statements, .. } = expr else {
        continue;
      };
      for statement in statements {
        let Statement::Assign {
          target,
          value,
          operator,
        } = statement
        else {
          continue;
        };
        if !hidden.contains_range(self.ctx.range(*target)) {
          continue;
        }
        let Some((root, name)) = assigned_variable(self.ctx, *target) else {
          continue;
        };
        let declared_inside = self
          .checker
          .find_binding(self.ctx_index, name, root)
          .is_some_and(|(ctx, pattern, _)| {
            ctx == self.ctx_index
              && hidden.contains_range(self.ctx.source_map.pattern_range(pattern))
          });
        if declared_inside {
          continue;
        }
        let shadow_name = match self.scoped_name(name) {
          Some(shadow_name) => shadow_name.to_owned(),
          None if self.decl_shadow.contains_key(name) =>
            self.decl_shadow.get(name).expect("checked above").clone(),
          None => continue,
        };
        let entry = self
          .stale
          .iter_mut()
          .find(|entry| entry.name == shadow_name);
        if let Some(entry) = entry {
          entry.note(*value, operator.is_some());
        } else {
          let mut entry = StaleVar {
            name: shadow_name,
            values: Vec::new(),
            compound: false,
          };
          entry.note(*value, operator.is_some());
          self.stale.push(entry);
        }
      }
    }
  }

  /// Whether `name`'s `Unknown` binding is a genuine togi
  /// `Unknown` (an annotation, or a pattern/subject chain over a
  /// known togi type: a match arm, an `if let`, a `for` element, a
  /// destructuring, a closure parameter), as opposed to an
  /// `Unknown` inference arrived at from an extern value. Genuine
  /// `Unknown` declares `unknown` in the shadow file, so it cannot
  /// flow into a typed JavaScript parameter; an inferred one keeps
  /// the `any` placeholder ordinary interop reads members off.
  #[allow(
    clippy::too_many_lines,
    reason = "one scan per binding construct (let/param/match/if-let/for/closure)"
  )]
  fn annotated_binding(&self, name: &str, use_id: ExprId) -> bool {
    // A known subject type: spellable (no `Extern`/variable hole)
    // and not itself extern.
    let subject_known =
      |ty: Option<Type>| ty.is_some_and(|ty| is_spellable(&ty) && !ty.is_extern());
    let any_known_pattern = |checker: &ModuleChecker<'_>| {
      checker.contexts.iter().any(|ctx| {
        let body = &ctx.body;
        if body
          .params
          .iter()
          .any(|param| param.name == name && param.ty.is_some())
        {
          return true;
        }
        let statements: Vec<&Statement> = body
          .statements
          .iter()
          .chain(body.exprs.iter().flat_map(|expr| match expr {
            Expr::Block { statements, .. } => statements.iter(),
            _ => [].iter(),
          }))
          .collect();
        let let_known = statements.iter().any(|statement| {
          let Statement::Let {
            pattern: let_pattern,
            init,
            ty,
            ..
          } = statement
          else {
            return false;
          };
          pattern_binds_name(body, *let_pattern, name, 0)
            && (ty.is_some()
              || (is_composite_pattern(body, *let_pattern) && subject_known(ctx.expr_type(*init))))
        });
        if let_known {
          return true;
        }
        let pattern_known = |pattern: PatternId, subject: Option<Type>| {
          pattern_binds_name(body, pattern, name, 0) && subject_known(subject)
        };
        statements.iter().any(|statement| match statement {
          Statement::For {
            pattern,
            iterable: ForIterable::Expr(subject),
            ..
          } => pattern_known(*pattern, ctx.expr_type(*subject)),
          Statement::While {
            condition: IfCondition::Let { pattern, value },
            ..
          } => pattern_known(*pattern, ctx.expr_type(*value)),
          _ => false,
        }) || body.exprs.iter().any(|expr| match expr {
          Expr::Match { subject, arms } => {
            let subject_ty = ctx.expr_type(*subject);
            arms
              .iter()
              .any(|arm| pattern_known(arm.pattern, subject_ty.clone()))
          },
          Expr::If {
            condition: IfCondition::Let { pattern, value },
            ..
          } => pattern_known(*pattern, ctx.expr_type(*value)),
          Expr::Closure { params, .. } => params.iter().any(|param| {
            param.name == name
              && (param.ty.is_some()
                || ctx.types.bindings.iter().any(|binding| {
                  binding.name == name && matches!(binding.ty.data(), togi_types::TypeData::Unknown)
                }))
          }),
          _ => false,
        })
      })
    };
    if let Some((binding_ctx, pattern, _)) = self.checker.find_binding(self.ctx_index, name, use_id)
    {
      let body = &self.checker.contexts[binding_ctx].body;
      if body
        .params
        .iter()
        .any(|param| param.name == name && param.ty.is_some())
      {
        return true;
      }
      // The visible `let` (in the body statements or a block): an
      // annotation or a known subject type makes its `Unknown`
      // genuine; an extern initializer does not.
      let ctx = &self.checker.contexts[binding_ctx];
      let statements: Vec<&Statement> = body
        .statements
        .iter()
        .chain(body.exprs.iter().flat_map(|expr| match expr {
          Expr::Block { statements, .. } => statements.iter(),
          _ => [].iter(),
        }))
        .collect();
      for statement in statements {
        let Statement::Let {
          pattern: let_pattern,
          init,
          ty,
          ..
        } = statement
        else {
          continue;
        };
        if pattern_contains(body, *let_pattern, pattern, 0) {
          return ty.is_some()
            || (is_composite_pattern(body, *let_pattern) && subject_known(ctx.expr_type(*init)));
        }
      }
      return any_known_pattern(self.checker);
    }
    any_known_pattern(self.checker)
  }

  fn binding_keyword(&self, ctx_index: usize, name: &str) -> &'static str {
    if self.pattern_is_mutable(ctx_index, name) {
      "let"
    } else {
      "const"
    }
  }

  pub(super) fn declare(&mut self, name: &str, ty: &Type, use_id: ExprId) {
    if self.decl_names.contains(name) || !is_ident(name) || self.scoped_name(name).is_some() {
      return;
    }
    self.decl_names.insert(name.to_owned());
    let shadow = self.decl_shadow_name(name);
    self.decl_shadow.insert(name.to_owned(), shadow.clone());
    // Variable-mediated extern flows (ADR-0019 slice C): a local
    // bound to an `Extern` initializer (`let m = Math.max`,
    // `let s = z.string()`, `let u = new URL(…)`) is declared from
    // its defining shadow expression, so it keeps the real
    // TypeScript type instead of degrading to `any`.
    if (!is_spellable(ty) || matches!(ty.data(), togi_types::TypeData::Unknown))
      && let Some((init_ctx, init)) = self.checker.find_init(self.ctx_index, name, use_id)
      && self.checker.contexts[init_ctx]
        .expr_type(init)
        .is_some_and(|init_ty| init_ty.is_extern())
    {
      if init_ctx == self.ctx_index {
        let cp = self.checkpoint();
        // The declaration stands above the block, where the block's
        // own names do not exist.
        let scopes = std::mem::take(&mut self.scopes);
        let ok = self.emit_expr(init);
        self.scopes = scopes;
        if ok {
          let keyword = self.binding_keyword(self.ctx_index, name);
          let prefix_len = format!("{keyword} {shadow} = ").len();
          let init_text = self.text[cp.0 ..].to_owned();
          let init_spans: Vec<(usize, usize, TextRange)> = self.spans[cp.1 ..]
            .iter()
            .map(|&(start, end, range)| (start - cp.0 + prefix_len, end - cp.0 + prefix_len, range))
            .collect();
          let dep_decls: Vec<Decl> = self.decls.drain(cp.2 ..).collect();
          self.text.truncate(cp.0);
          self.spans.truncate(cp.1);
          self.decls.extend(dep_decls);
          self.decls.push(Decl {
            name: name.to_owned(),
            line: format!("{keyword} {shadow} = {init_text};"),
            function_ty: None,
            spans: init_spans,
          });
          return;
        }
        self.rollback(cp);
        // `rollback` dropped the dependency names; this name stays
        // inserted as the cycle guard for the fallback below.
      } else if self.declare_from_other_ctx(name, init_ctx, init, "") {
        return;
      }
    }
    // Destructured bindings over a computed extern initializer
    // (`let (n, setN) = useState(0)`): declare from the initializer
    // indexed along the pattern path, so the binding keeps the
    // type shadow inference gives it (a generic setter's parameter
    // stems from the branded argument; a callback argument is
    // contextually typed).
    if self.declare_composite(name, use_id, ty) {
      return;
    }
    // A genuine `Unknown` (annotation or known-subject pattern,
    // see `annotated_binding`) declares `unknown`, so the value
    // cannot flow into a typed JavaScript parameter (M-C); an
    // inferred `Unknown` keeps the `any` placeholder, since
    // ordinary interop reads members off it freely.
    let annotated_unknown =
      matches!(ty.data(), togi_types::TypeData::Unknown) && self.annotated_binding(name, use_id);
    let mut function_ty = None;
    let line = if is_spellable(ty)
      && (!matches!(ty.data(), togi_types::TypeData::Unknown) || annotated_unknown)
    {
      // An asserted placeholder for a value an extern reaches
      // (the initializer, or a local closure body over one) must
      // not carry the brand in the branded pass: that would
      // launder the boundary it is later judged at. Parameters
      // and togi-proved bindings keep it.
      let tainted = self.branded
        && (self
          .checker
          .find_init(self.ctx_index, name, use_id)
          .is_some_and(|(init_ctx, init)| {
            self.checker.extern_tainted(init_ctx, init)
              || matches!(
                self.checker.contexts[init_ctx].body.exprs.get(init.index()),
                Some(Expr::Closure { body, .. })
                  if self.checker.closure_body_reaches_extern(init_ctx, *body)
              )
          })
          || self
            .checker
            .local_definition_reaches_extern(self.ctx_index, name, use_id));
      // A binding initialized by an un-awaited call that selected
      // the `Async` variant holds a `Promise` at runtime, whatever
      // its togi type: declare it so, so flowing it into a
      // `number` parameter reports instead of passing silently
      // (a function-valued result is exempt: its `Async` rides in
      // the returned function's own row, already rendered).
      let promised = self.init_is_async_call(name, use_id)
        && !matches!(
          ty.data(),
          togi_types::TypeData::Promise(_) | togi_types::TypeData::Function { .. }
        );
      let (render, plain) = if promised {
        let inner = Type::promise(ty.clone());
        (
          self.checker.ts_type(&inner, &[], false),
          self.checker.ts_type_plain(&inner, &[], false),
        )
      } else {
        (
          self.checker.ts_type(ty, &[], false),
          self.checker.ts_type_plain(ty, &[], false),
        )
      };
      if !tainted && matches!(ty.data(), togi_types::TypeData::Function { .. }) {
        function_ty = Some(render.clone());
      }
      let ty_text = if tainted { plain } else { render };
      format!("let {shadow}: {ty_text} = undefined as unknown as {ty_text};")
    } else {
      format!("let {shadow}: any = undefined as any;")
    };
    self.decls.push(Decl {
      name: name.to_owned(),
      line,
      function_ty,
      spans: Vec::new(),
    });
  }

  /// Declares `name` from an initializer living in another body
  /// context (a top-level `let` used inside a later item), emitting
  /// the initializer with a sub-builder over that context and
  /// merging any hoisted dependency declarations.
  pub(super) fn declare_from_other_ctx(
    &mut self,
    name: &str,
    init_ctx: usize,
    init: ExprId,
    suffix: &str,
  ) -> bool {
    let shadow = self
      .decl_shadow
      .get(name)
      .cloned()
      .unwrap_or_else(|| togi_hir::js_binding_base(name));
    let mut sub = Builder {
      decl_names: self.decl_names.clone(),
      decl_shadow: self.decl_shadow.clone(),
      depth: self.depth,
      bound_counter: self.bound_counter,
      ..Builder::new(self.checker, init_ctx)
    };
    if !sub.emit_expr(init) {
      return false;
    }
    self.imports_used.extend(sub.imports_used);
    let keyword = if self.pattern_is_mutable(init_ctx, name) {
      "let"
    } else {
      "const"
    };
    let prefix_len = format!("{keyword} {shadow} = ").len();
    let init_spans: Vec<(usize, usize, TextRange)> = sub
      .spans
      .iter()
      .map(|&(start, end, range)| (start + prefix_len, end + prefix_len, range))
      .collect();
    for decl in sub.decls {
      if !self.decl_names.contains(&decl.name) {
        self.decl_names.insert(decl.name.clone());
        if let Some(decl_shadow) = sub.decl_shadow.get(&decl.name) {
          self
            .decl_shadow
            .insert(decl.name.clone(), decl_shadow.clone());
        }
        self.decls.push(decl);
      }
    }
    self.decls.push(Decl {
      name: name.to_owned(),
      line: format!("{keyword} {shadow} = ({}){suffix};", sub.text),
      function_ty: None,
      spans: init_spans,
    });
    true
  }

  /// Declares a destructured binding from its computed extern
  /// initializer, indexed along its pattern path (see the call
  /// site in [`Self::declare`]). `false` leaves the placeholder.
  /// Only unspellable/`Unknown` bindings reach the reconstruction:
  /// a spellable togi type keeps its asserted placeholder, so the
  /// branded pass still judges the value it vouches for.
  fn declare_composite(&mut self, name: &str, use_id: ExprId, ty: &Type) -> bool {
    if is_spellable(ty) && !matches!(ty.data(), togi_types::TypeData::Unknown) {
      return false;
    }
    let Some((init_ctx, pattern, init)) = self.checker.find_binding(self.ctx_index, name, use_id)
    else {
      return false;
    };
    let Some(path) = pattern_path(&self.checker.contexts[init_ctx].body, pattern, name, 0) else {
      return false;
    };
    if path.is_empty()
      || (!self.branded && path.iter().any(|seg| matches!(seg, PathSeg::ArrayIndex(_))))
      || !self.checker.contexts[init_ctx]
        .expr_type(init)
        .is_some_and(|init_ty| init_ty.is_extern())
    {
      return false;
    }
    let suffix = render_path_suffix(&path);
    let shadow = self
      .decl_shadow
      .get(name)
      .cloned()
      .unwrap_or_else(|| togi_hir::js_binding_base(name));
    if init_ctx != self.ctx_index {
      return self.declare_from_other_ctx(name, init_ctx, init, &suffix);
    }
    let cp = self.checkpoint();
    let scopes = std::mem::take(&mut self.scopes);
    let ok = self.emit_expr(init);
    self.scopes = scopes;
    if !ok {
      self.rollback(cp);
      return false;
    }
    let keyword = if self.pattern_is_mutable(init_ctx, name) {
      "let"
    } else {
      "const"
    };
    let prefix_len = format!("{keyword} {shadow} = (").len();
    let init_text = self.text[cp.0 ..].to_owned();
    let init_spans: Vec<(usize, usize, TextRange)> = self.spans[cp.1 ..]
      .iter()
      .map(|&(start, end, range)| (start - cp.0 + prefix_len, end - cp.0 + prefix_len, range))
      .collect();
    let dep_decls: Vec<Decl> = self.decls.drain(cp.2 ..).collect();
    self.text.truncate(cp.0);
    self.spans.truncate(cp.1);
    self.decls.extend(dep_decls);
    self.decls.push(Decl {
      name: name.to_owned(),
      line: format!("{keyword} {shadow} = ({init_text}){suffix};"),
      function_ty: None,
      spans: init_spans,
    });
    true
  }

  /// Emits `const __togi_bound_N: <T> = <value>;` for a boundary
  /// interaction (ADR-0019 slice C). An `.await`ed value keeps its
  /// `await` (the boundary type is already the awaited type:
  /// dropping the `await` would check the `Promise<..>` against
  /// it); the shadow block is async, so the `await` spells there.
  /// Seeds the `Promise<T>` spelling for a `new Promise(…)` (under
  /// `.await`/`.try`/`unsafe`/`return` wrappers) whose result must
  /// satisfy the concrete boundary type `ty`: the generic is `ty`
  /// itself, or its inner type when `ty` is a `Promise<…>`.
  pub(super) fn specialize_promise(&mut self, value: ExprId, ty: &Type) {
    let mut id = value;
    let new_id = loop {
      match self.ctx.body.exprs.get(id.index()).cloned() {
        Some(
          Expr::Await(inner) | Expr::Try(inner) | Expr::Unsafe(inner) | Expr::Return(Some(inner)),
        ) => id = inner,
        Some(Expr::New { .. }) => break Some(id),
        _ => break None,
      }
    };
    let Some(new_id) = new_id else { return };
    let inner_ty = match ty.data() {
      togi_types::TypeData::Promise(inner) => (**inner).clone(),
      _ => ty.clone(),
    };
    if is_checkable(&inner_ty) {
      let text = self.checker.ts_type(&inner_ty, &[], false);
      self.promise_tys.insert(new_id, text);
    }
  }

  pub(super) fn emit_boundary(&mut self, value: ExprId, ty: &Type, index: usize) {
    self.specialize_promise(value, ty);
    // A boundary on a spread element (`[...operand]` at element
    // type `ty`) cannot spell `...operand` standalone (TS1109):
    // check the operand as an iterable by spelling the array
    // literal the source implies, against `Array<ty>`.
    let spread_inner = match self.ctx.body.exprs.get(value.index()) {
      Some(Expr::Spread(inner)) => Some(*inner),
      _ => None,
    };
    let (emit_id, target_ty) = spread_inner.map_or_else(
      || (value, ty.clone()),
      |inner| (inner, Type::array(ty.clone())),
    );
    let target_text = self.checker.ts_type(&target_ty, &[], false);
    // Audit #54: `const bound: T = <expr>` alone lets tsrs infer
    // a return-only type parameter (`genNoInfer<T>(): T`) from
    // `T`, checking vacuously. Emit an independent probe const
    // (`__togi_bprobe_N`, read back after the shadow run) beside
    // the contextual bound const: when the probe type is
    // top-level `unknown`, no inference site pinned the generic,
    // so the boundary is diagnosed in `run()` instead. Structured
    // probe types (e.g. `Promise<unknown>` from `new Promise`)
    // keep the contextual check, which still propagates `T` into
    // callback inference sites.
    let spell = |this: &mut Self| {
      if spread_inner.is_some() {
        this.text.push_str("[...(");
      }
      let cp = this.checkpoint();
      if !this.emit_expr(emit_id) {
        this.rollback(cp);
        this.emit_arg(emit_id);
      }
      if spread_inner.is_some() {
        this.text.push_str(")]");
      }
    };
    let _ = write!(self.text, "const __togi_bprobe_{index} = ");
    spell(self);
    self.text.push_str("; ");
    let bound_start = self.text.len();
    let _ = write!(self.text, "const __togi_bound_{index}: {target_text} = ");
    spell(self);
    self.record(bound_start, self.ctx.range(value));
  }

  /// The concrete enclosing-function return type `value` must be
  /// boundary-checked against, when `value` is extern-typed (the
  /// same gate as detached boundary interactions).
  fn boundary_return_ty(&self, value: ExprId) -> Option<Type> {
    let ty = self.return_ty.clone()?;
    if is_checkable(&ty) && self.checker.extern_tainted(self.ctx_index, value) {
      Some(ty)
    } else {
      None
    }
  }

  /// Emits `const __togi_ret_N: <T> = <value>;\n`, covering the
  /// declaration with a span mapped to `value` so tsrs's `TS2322`
  /// (pointed at the declaration name) lands on the value.
  fn emit_typed_const(&mut self, value: ExprId, ty: &Type) {
    let index = self.bound_counter;
    self.bound_counter += 1;
    let ty_text = self.checker.ts_type(ty, &[], false);
    let start = self.text.len();
    let _ = write!(self.text, "const __togi_ret_{index}: {ty_text} = ");
    self.specialize_promise(value, ty);
    self.emit_arg(value);
    self.record(start, self.ctx.range(value));
    self.text.push_str(";\n");
  }

  /// Emits a `return` statement, through a typed boundary const
  /// when the enclosing function's declared return type applies.
  fn emit_return_statement(&mut self, value: ExprId) {
    if let Some(ty) = self.boundary_return_ty(value) {
      self.emit_typed_const(value, &ty);
      let index = self.bound_counter - 1;
      let _ = writeln!(self.text, "return __togi_ret_{index};");
    } else {
      self.text.push_str("return ");
      self.emit_arg(value);
      self.text.push_str(";\n");
    }
  }

  /// Appends an argument: its translation when possible, else a
  /// typed placeholder cast (or `any` for opaque types/closures).
  pub(super) fn emit_arg(&mut self, id: ExprId) {
    let cp = self.checkpoint();
    if !self.emit_expr(id) {
      self.rollback(cp);
      self.placeholder(id);
    }
  }

  /// Whether the call at `id` (in this builder's context) selected
  /// a concrete `Async` variant: inference recorded it in
  /// `call_conventions` with no enclosing effect parameter.
  /// Wraps the text just emitted at `start` in
  /// `(… as unknown as <ty_text>)`, shifting the spans recorded
  /// for it (the span starting at `start` grows over the cast).
  pub(super) fn wrap_cast(&mut self, start: usize, span_start: usize, ty_text: &str) {
    let inner = self.text.split_off(start);
    self.text.push('(');
    self.text.push_str(&inner);
    let suffix = format!(" as unknown as {ty_text})");
    self.text.push_str(&suffix);
    for span in &mut self.spans[span_start ..] {
      span.0 += 1;
      span.1 += 1;
      if span.0 == start + 1 {
        span.1 += suffix.len();
      }
    }
  }

  pub(super) fn call_selected_async(&self, id: ExprId) -> bool {
    self
      .ctx
      .types
      .call_conventions
      .iter()
      .find(|(call, _)| *call == id)
      .is_some_and(|(_, convention)| convention.is_async && !convention.enclosing)
  }

  /// Whether `name`'s initializer is an un-awaited call that
  /// selected the `Async` variant (in whichever context — a
  /// top-level `let` and its use are separate contexts).
  pub(super) fn init_is_async_call(&self, name: &str, use_id: ExprId) -> bool {
    self
      .checker
      .find_init(self.ctx_index, name, use_id)
      .is_some_and(|(init_ctx, init)| {
        let ctx = &self.checker.contexts[init_ctx];
        matches!(ctx.body.exprs.get(init.index()), Some(Expr::Call { .. }))
          && ctx
            .types
            .call_conventions
            .iter()
            .find(|(call, _)| *call == init)
            .is_some_and(|(_, convention)| convention.is_async && !convention.enclosing)
      })
  }

  pub(super) fn placeholder(&mut self, id: ExprId) {
    self.note_hidden_assignments(id);
    let start = self.text.len();
    let is_closure = matches!(
      self.ctx.body.exprs.get(id.index()),
      Some(Expr::Closure { .. })
    );
    let text = match self.ctx.expr_type(id) {
      Some(ty) if !is_closure && is_spellable(&ty) => {
        // As in `declare`: no brand on an asserted type for a
        // value an extern reaches.
        // A call that selected the `Async` variant of an
        // effect-polymorphic callee holds a `Promise` at runtime:
        // type the placeholder so, so `.await` unwraps it and an
        // un-awaited use in a `number` position still reports.
        // A function-valued result carries its `Async` in its own
        // row (already rendered) and is not wrapped.
        let promised = matches!(self.ctx.body.exprs.get(id.index()), Some(Expr::Call { .. }))
          && self.call_selected_async(id)
          && !matches!(
            ty.data(),
            togi_types::TypeData::Promise(_) | togi_types::TypeData::Function { .. }
          );
        let eff_ty = if promised { Type::promise(ty) } else { ty };
        let ty_text = if self.branded && self.checker.extern_tainted(self.ctx_index, id) {
          self.checker.ts_type_plain(&eff_ty, &[], false)
        } else {
          self.checker.ts_type(&eff_ty, &[], false)
        };
        format!("(undefined as unknown as {ty_text})")
      },
      _ => "(undefined as any)".to_owned(),
    };
    self.text.push_str(&text);
    self.record(start, self.ctx.range(id));
  }

  /// Whether the branded pass casts this expression to
  /// `__TogiInt`: its togi type is `Int` (or it is an integer
  /// literal) and no extern value reaches it, so togi itself
  /// already proved the value integral. Extern-tainted values
  /// are never cast: that would launder the very boundary the
  /// branded pass exists to judge.
  fn brand_wrap(&self, id: ExprId) -> bool {
    if !self.branded {
      return false;
    }
    let is_int = matches!(
      self.ctx.expr_type(id).as_ref().map(togi_types::Type::data),
      Some(togi_types::TypeData::Int)
    ) || integer_literal_text(id, self.ctx);
    is_int && !self.checker.extern_tainted(self.ctx_index, id)
  }

  pub(super) fn emit_expr(&mut self, id: ExprId) -> bool {
    if self.depth > 256 {
      return false;
    }
    self.depth += 1;
    let wrap_start = self.text.len();
    let wrap_spans = self.spans.len();
    let wrap = self.brand_wrap(id);
    // An `as` cast lowers to its argument (ADR-0004), so the cast
    // is forwarded here instead of in the expression match: the
    // shadow program sees `(argument as unknown as T)` with the
    // cast's asserted type (G3(a)). The `unknown` hop keeps a
    // user-asserted cast from tripping TS2352's overlap test,
    // while a wrong asserted type still fails assignability.
    let casted = self.cast_type_text(id).is_some();
    let result = if let Some((ty_text, range)) = self.cast_type_text(id) {
      let cp = self.checkpoint();
      let start = self.text.len();
      self.text.push('(');
      if self.emit_expr_inner(id) {
        let _ = write!(self.text, " as unknown as {ty_text})");
        self.record(start, range);
        true
      } else {
        self.rollback(cp);
        false
      }
    } else {
      self.emit_expr_inner(id)
    };
    if result && wrap && !casted {
      let inner = self.text.split_off(wrap_start);
      self.text.push('(');
      self.text.push_str(&inner);
      self.text.push_str(" as __TogiInt)");
      let suffix = " as __TogiInt)".len();
      for span in &mut self.spans[wrap_spans ..] {
        span.0 += 1;
        span.1 += 1;
        if span.0 == wrap_start + 1 {
          span.1 += suffix;
        }
      }
    }
    self.depth -= 1;
    result
  }

  /// Emits `if (<cond>) { … } else { … }` as one statement so tsrs
  /// narrows discriminated unions / nullable values inside the
  /// branches exactly as in the source. The condition must emit
  /// strictly; branch contents fall back per-statement via
  /// [`Self::emit_arg`] where possible.
  /// With the return-position type applied to branch tails (see
  /// [`InteractionKind::If`](super::InteractionKind)).
  pub(super) fn emit_if_statement_ret(&mut self, id: ExprId, ret: Option<Type>) -> bool {
    // A `-> ()` branch tail is discarded (S5), not checked
    // against `void`; explicit `return`s inside keep their check
    // via `emit_return_statement`/`self.return_ty`.
    let ret = discard_unit(ret);
    let Some(Expr::If {
      condition,
      then_branch,
      else_branch,
    }) = self.ctx.body.exprs.get(id.index()).cloned()
    else {
      return false;
    };
    let condition_expr = match condition {
      IfCondition::Expr(expr) => expr,
      IfCondition::Let { .. } => return false,
    };
    let cp = self.checkpoint();
    self.text.push_str("if (");
    if !self.emit_expr(condition_expr) {
      self.rollback(cp);
      return false;
    }
    self.text.push_str(") ");
    if !self.emit_branch_ret(then_branch, ret.clone()) {
      self.rollback(cp);
      return false;
    }
    if let Some(else_branch) = else_branch {
      self.text.push_str(" else ");
      if !self.emit_branch_ret(else_branch, ret) {
        self.rollback(cp);
        return false;
      }
    }
    true
  }

  /// Detached fallback for an `if` whose condition cannot be
  /// spelled: emits both branches' contents without the guard.
  pub(super) fn emit_if_branches_detached(&mut self, id: ExprId) -> bool {
    let Some(Expr::If {
      then_branch,
      else_branch,
      ..
    }) = self.ctx.body.exprs.get(id.index()).cloned()
    else {
      return false;
    };
    let then_ok = self.emit_branch(then_branch);
    let else_ok = else_branch.is_none_or(|branch| self.emit_branch(branch));
    then_ok && else_ok
  }

  /// Emits one branch body: a block becomes `{ statements }`, a
  /// nested `if` stays bare, anything else becomes a one-statement
  /// block (its tail value discarded, as shadow bodies are).
  pub(super) fn emit_branch(&mut self, id: ExprId) -> bool {
    self.emit_branch_ret(id, None)
  }

  /// `emit_branch` with the return-position type applied to the
  /// branch tail.
  pub(super) fn emit_branch_ret(&mut self, id: ExprId, ret: Option<Type>) -> bool {
    let ret = discard_unit(ret);
    match self.ctx.body.exprs.get(id.index()).cloned() {
      Some(Expr::Block { statements, tail }) => {
        self.text.push_str("{ ");
        let ok = self.emit_statements_ret(&statements, tail, ret);
        self.text.push_str(" }");
        ok
      },
      Some(Expr::If { .. }) => self.emit_if_statement_ret(id, ret),
      Some(_) => {
        self.text.push_str("{ ");
        let ok = match ret.filter(is_checkable) {
          Some(ty)
            if self.checker.extern_tainted(self.ctx_index, id)
              && !matches!(self.ctx.body.exprs.get(id.index()), Some(Expr::Return(_))) =>
          {
            self.emit_typed_const(id, &ty);
            true
          },
          _ => self.emit_expr_statement(id),
        };
        self.text.push_str(" }");
        ok
      },
      None => false,
    }
  }

  /// Emits a statement sequence (plus the block tail as a final
  /// expression statement) inside a fresh scope for `let`s.
  /// `emit_statements` with a return-position tail: the tail is
  /// emitted through a typed boundary const when it is extern-typed
  /// and `ret` is concrete (control-flow tails keep their shape and
  /// inherit `ret` instead).
  pub(super) fn emit_statements_ret(
    &mut self,
    statements: &[Statement],
    tail: Option<ExprId>,
    ret: Option<Type>,
  ) -> bool {
    // A discarded `()` block tail (S5) is emitted plainly, not
    // through a `void` typed const.
    let ret = discard_unit(ret);
    self.scopes.push(FxHashMap::default());
    let mut ok = true;
    for statement in statements {
      if !self.emit_statement(statement) {
        ok = false;
        break;
      }
    }
    if ok && let Some(tail) = tail {
      let control_flow = matches!(
        self.ctx.body.exprs.get(tail.index()),
        Some(Expr::If { .. } | Expr::Block { .. } | Expr::Return(_))
      );
      match ret.clone().filter(is_checkable) {
        Some(ty) if !control_flow && self.checker.extern_tainted(self.ctx_index, tail) => {
          self.emit_typed_const(tail, &ty);
        },
        _ => ok = self.emit_expr_statement_ret(tail, ret),
      }
    }
    self.scopes.pop();
    ok
  }

  pub(super) fn emit_statement(&mut self, statement: &Statement) -> bool {
    match statement {
      Statement::Let {
        pattern,
        init,
        else_block,
        ..
      } => self.emit_let_statement(*pattern, *init, else_block.is_some()),
      Statement::Assign {
        target,
        operator,
        value,
      } => {
        let cp = self.checkpoint();
        let target_start = self.text.len();
        if !self.emit_expr(*target) {
          self.rollback(cp);
          return false;
        }
        let target_end = self.text.len();
        let op = match operator {
          None
          | Some(
            BinaryOp::LessThan
            | BinaryOp::GreaterThan
            | BinaryOp::LessOrEqual
            | BinaryOp::GreaterOrEqual
            | BinaryOp::Equal
            | BinaryOp::NotEqual
            | BinaryOp::And
            | BinaryOp::Or,
          ) => "=",
          Some(BinaryOp::Add) => "+=",
          Some(BinaryOp::Subtract) => "-=",
          Some(BinaryOp::Multiply) => "*=",
          Some(BinaryOp::Divide) => "/=",
          Some(BinaryOp::Remainder) => "%=",
          Some(BinaryOp::Power) => "**=",
        };
        self.text.push(' ');
        self.text.push_str(op);
        self.text.push(' ');
        self.emit_arg(*value);
        // As in the detached assign interaction: map the target's
        // shadow range (where tsrs points TS2322) to the value.
        let range = self.ctx.range(*value);
        self.spans.push((target_start, target_end, range));
        self.text.push_str(";\n");
        self.end_stale_narrowing();
        true
      },
      Statement::Expr(expr) => self.emit_expr_statement(*expr),
      Statement::Return(Some(expr)) => {
        self.emit_return_statement(*expr);
        true
      },
      Statement::Return(None) => {
        self.text.push_str("return;\n");
        true
      },
      Statement::Break => {
        self.text.push_str("break;\n");
        true
      },
      Statement::Continue => {
        self.text.push_str("continue;\n");
        true
      },
      Statement::LocalFn { name, definition } if is_ident(name) => {
        let shadow_name = self.bind(name);
        self.text.push_str("const ");
        self.text.push_str(&shadow_name);
        self.text.push_str(" = ");
        self.emit_arg(*definition);
        self.text.push_str(";\n");
        self.end_stale_narrowing();
        true
      },
      Statement::For {
        pattern,
        iterable,
        body,
      } => self.emit_for_statement(*pattern, iterable, *body),
      Statement::While { condition, body } => {
        self.text.push_str("while (");
        match condition {
          IfCondition::Expr(expr) =>
            if !self.emit_expr(*expr) {
              return false;
            },
          IfCondition::Let { .. } => self.text.push_str("true"),
        }
        self.text.push_str(") ");
        self.emit_branch(*body)
      },
      Statement::LocalFn { .. } | Statement::Unsupported { .. } => {
        self.text.push_str(";\n");
        true
      },
    }
  }

  fn emit_let_statement(&mut self, pattern: PatternId, init: ExprId, has_else: bool) -> bool {
    if has_else {
      return false;
    }
    let (name, mutable) = match self.ctx.body.patterns.get(pattern.index()) {
      Some(
        togi_hir::Pattern::Bind { name, mutable } | togi_hir::Pattern::Identifier { name, mutable },
      ) if is_ident(name) && !name.starts_with('$') => (name.clone(), *mutable),
      _ => {
        self.emit_arg(init);
        self.text.push_str(";\n");
        self.emit_pattern_names(pattern, Some(init));
        self.end_stale_narrowing();
        return true;
      },
    };
    // Typed boundary for `let name: T = <extern init>`: annotate
    // with the binding's concrete type so tsrs checks the binding
    // (`let`, not `const`, so `let mut` assignments stay legal).
    let binding_ty = self
      .ctx
      .types
      .bindings
      .iter()
      .find(|binding| binding.pattern == pattern)
      .filter(|binding| {
        is_checkable(&binding.ty) && self.checker.extern_tainted(self.ctx_index, init)
      })
      .map(|binding| binding.ty.clone());
    let annotation = binding_ty
      .as_ref()
      .map(|ty| self.checker.ts_type(ty, &[], false));
    if let Some(ty) = &binding_ty {
      self.specialize_promise(init, ty);
    }
    let (init_text, init_spans) = self.capture(|this| this.emit_arg(init));
    let shadow_name = self.bind(&name);
    let start = self.text.len();
    // Immutable bindings spell `const` (a mutable `let` keeps
    // `let` so its assignments stay legal), matching the
    // mutability the branded walk reads back from the shadow.
    self.text.push_str(if mutable { "let " } else { "const " });
    self.text.push_str(&shadow_name);
    if let Some(annotation) = &annotation {
      self.text.push_str(": ");
      self.text.push_str(annotation);
    }
    self.text.push_str(" = ");
    self.append(&init_text, init_spans);
    if annotation.is_some() {
      self.record(start, self.ctx.range(init));
    }
    self.text.push_str(";\n");
    self.end_stale_narrowing();
    true
  }

  /// Declares every name a composite `pattern` binds: from the part of
  /// `init` it takes when that is written out, else by its type.
  fn emit_pattern_names(&mut self, pattern: PatternId, init: Option<ExprId>) {
    let names: Vec<(String, Type)> = self
      .ctx
      .types
      .bindings
      .iter()
      .filter(|binding| {
        is_ident(&binding.name) && pattern_contains(&self.ctx.body, pattern, binding.pattern, 0)
      })
      .map(|binding| (binding.name.clone(), binding.ty.clone()))
      .collect();
    let subject_tainted =
      self.branded && init.is_some_and(|init| self.checker.extern_tainted(self.ctx_index, init));
    let mut declared: Vec<(String, CapturedText)> = Vec::new();
    for (name, ty) in names {
      let origin =
        init.and_then(|init| pattern_origin_expr(&self.ctx.body, pattern, init, &name, 0));
      // A destructured binding over a computed initializer
      // (`let (todos, setTodos) = useState(…)`): its part of the
      // initializer, indexed along the pattern path, keeps the
      // real TypeScript type where a placeholder would read `any`
      // (and closure parameters over it as implicit `any`).
      let path_suffix: Option<String> = init
        .and_then(|init| {
          if self.checker.extern_tainted(self.ctx_index, init) {
            pattern_path(&self.ctx.body, pattern, &name, 0)
          } else {
            None
          }
        })
        .filter(|path| {
          !path.is_empty()
            && (self.branded || !path.iter().any(|seg| matches!(seg, PathSeg::ArrayIndex(_))))
        })
        .map(|path| render_path_suffix(&path));
      let value = self.capture(|this| match origin {
        Some(origin) if !is_spellable(&ty) => this.emit_arg(origin),
        _ if is_spellable(&ty) => {
          let ty_text = if subject_tainted {
            this.checker.ts_type_plain(&ty, &[], true)
          } else {
            this.checker.ts_type(&ty, &[], true)
          };
          let _ = write!(this.text, "(undefined as unknown as {ty_text})");
        },
        _ => match (init, &path_suffix) {
          (Some(init), Some(suffix)) => {
            this.text.push('(');
            this.emit_arg(init);
            this.text.push(')');
            this.text.push_str(suffix);
          },
          _ => this.text.push_str("(undefined as any)"),
        },
      });
      declared.push((name, value));
    }
    for (name, (text, spans)) in declared {
      let shadow_name = self.bind(&name);
      let keyword = if self.pattern_is_mutable(self.ctx_index, &name) {
        "let"
      } else {
        "const"
      };
      let _ = write!(self.text, "{keyword} {shadow_name} = ");
      self.append(&text, spans);
      self.text.push_str(";\n");
    }
  }

  fn emit_for_statement(
    &mut self,
    pattern: PatternId,
    iterable: &ForIterable,
    body: ExprId,
  ) -> bool {
    let name = match self.ctx.body.patterns.get(pattern.index()) {
      Some(togi_hir::Pattern::Bind { name, .. } | togi_hir::Pattern::Identifier { name, .. })
        if is_ident(name) =>
        Some(name.clone()),
      _ => None,
    };
    let (iterable_text, iterable_spans) = self.capture(|this| match iterable {
      ForIterable::Expr(expr) => this.emit_arg(*expr),
      ForIterable::Range { .. } => this.text.push_str(if this.branded {
        "(undefined as unknown as __TogiInt[])"
      } else {
        "(undefined as unknown as number[])"
      }),
    });
    self.scopes.push(FxHashMap::default());
    let shadow_name = name
      .as_ref()
      .map_or_else(|| "__togi_item".to_owned(), |name| self.bind(name));
    let _ = write!(self.text, "for (let {shadow_name} of ");
    self.append(&iterable_text, iterable_spans);
    self.text.push_str(") { ");
    if name.is_none() {
      self.emit_pattern_names(pattern, None);
    }
    let ok = self.emit_branch(body);
    self.text.push_str(" }\n");
    self.scopes.pop();
    ok
  }

  /// One expression as a statement: control-flow expressions keep
  /// their shape, everything else is an argument-style emission
  /// (typed placeholder on failure) discarded with `;`.
  pub(super) fn emit_expr_statement(&mut self, id: ExprId) -> bool {
    self.emit_expr_statement_ret(id, None)
  }

  /// `emit_expr_statement` with a return-position type inherited
  /// by nested `if`/block tails.
  pub(super) fn emit_expr_statement_ret(&mut self, id: ExprId, ret: Option<Type>) -> bool {
    match self.ctx.body.exprs.get(id.index()).cloned() {
      Some(Expr::If { .. }) => self.emit_if_statement_ret(id, ret),
      Some(Expr::Block { statements, tail }) => {
        self.text.push_str("{ ");
        let ok = self.emit_statements_ret(&statements, tail, ret);
        self.text.push_str(" }\n");
        ok
      },
      Some(Expr::Return(Some(inner))) => {
        self.emit_return_statement(inner);
        true
      },
      Some(Expr::Return(None)) => {
        self.text.push_str("return;\n");
        true
      },
      Some(Expr::Break) => {
        self.text.push_str("break;\n");
        true
      },
      Some(Expr::Continue) => {
        self.text.push_str("continue;\n");
        true
      },
      _ => {
        self.emit_arg(id);
        self.text.push_str(";\n");
        self.end_stale_narrowing();
        true
      },
    }
  }

  /// Best-effort detached emission used when a sequence cannot be
  /// spelled as a whole: each statement's main expressions are
  /// still type-checked, just without enclosing control flow.
  pub(super) fn emit_statement_fallback(&mut self, statement: &Statement) {
    match statement {
      Statement::Let { init, .. } | Statement::Expr(init) => self.emit_arg(*init),
      Statement::Assign { target, value, .. } => {
        self.emit_arg(*target);
        self.text.push_str(" = ");
        self.emit_arg(*value);
      },
      Statement::Return(Some(expr)) => {
        self.text.push_str("return ");
        self.emit_arg(*expr);
      },
      Statement::Return(None) | Statement::Break | Statement::Continue => {
        self.text.push_str("return");
      },
      Statement::LocalFn { definition, .. } => self.emit_arg(*definition),
      Statement::For { iterable, body, .. } => {
        if let togi_hir::ForIterable::Expr(expr) = iterable {
          self.emit_arg(*expr);
        }
        self.emit_arg(*body);
      },
      Statement::While { condition, body } => {
        if let IfCondition::Expr(expr) = condition {
          self.emit_arg(*expr);
        }
        self.emit_arg(*body);
      },
      Statement::Unsupported { .. } => {},
    }
    self.text.push_str(";\n");
  }
}

fn render_path_suffix(path: &[PathSeg]) -> String {
  path
    .iter()
    .map(|seg| match seg {
      PathSeg::TupleIndex(position) | PathSeg::ArrayIndex(position) => format!("[{position}]"),
      PathSeg::Key(key) if is_ident(key) => format!(".{key}"),
      PathSeg::Key(key) => format!("[{key:?}]"),
    })
    .collect()
}
