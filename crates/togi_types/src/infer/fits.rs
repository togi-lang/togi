//! Whether a pattern fits the value it takes apart, and whether a type
//! has the member a program reads.

use super::{
  ARRAY_PATTERN_ON_TUPLE_CODE,
  Checker,
  ConstructorKind,
  ConstructorTarget,
  Expr,
  ExprId,
  IntrinsicCallKind,
  IssueAt,
  LitKey,
  Pattern,
  PatternId,
  ResolvedPattern,
  RowTail,
  TYPE_MISMATCH_CODE,
  Type,
  TypeData,
  TypeIssue,
  UNRESOLVED_NAME_CODE,
  enum_variants,
  lit_key_from_type_text,
  lit_key_number,
  method_suggestion,
  number_literal_type,
  qualified_variant_name,
  visible_methods_of_decl,
};

/// JavaScript classes a type-test pattern may name beside the global
/// classes that are also togi types.
const TYPE_TEST_BUILTINS: &[&str] = &[
  "Array", "BigInt", "Bool", "Function", "Int", "Map", "Number", "Promise", "Set", "String",
];

impl Checker<'_> {
  /// Checks the pattern `id` against its subject and returns the type
  /// its parts bind from: the subject, or `Extern` after an error.
  /// `nested` says the pattern sits inside another pattern, which
  /// matters for a literal pattern (see [`Self::literal_fits`]).
  pub(super) fn fitted_subject(&mut self, id: PatternId, subject: &Type, nested: bool) -> Type {
    let resolved = self.resolve(subject);
    if matches!(resolved.data(), TypeData::Var(_)) {
      // A tuple or record pattern gives an unsolved subject its shape.
      if !matches!(
        self.body.patterns.get(id.index()),
        Some(Pattern::Tuple(_) | Pattern::Record { .. })
      ) {
        self.check_solved(super::DeferredCheck::Pattern {
          at: id,
          subject: resolved,
          nested,
        });
      }
      return subject.clone();
    }
    if self.pattern_fits(id, &resolved, nested) {
      subject.clone()
    } else {
      Type::extern_()
    }
  }

  /// Whether the pattern `id` can match a value of the solved type
  /// `subject`; reports it when it cannot. Sub-patterns are not looked
  /// at: they are checked where they bind.
  #[allow(clippy::too_many_lines, reason = "one arm per pattern kind")]
  pub(super) fn pattern_fits(&mut self, id: PatternId, subject: &Type, nested: bool) -> bool {
    if matches!(
      subject.data(),
      TypeData::Extern | TypeData::Unknown | TypeData::Never | TypeData::Var(_)
    ) {
      return true;
    }
    // A numeric constant is a literal, not a constructor, even where
    // a constructor choice was recorded for it.
    let is_number_constant = matches!(
      self.resolved_patterns.get(&id),
      Some(ResolvedPattern::NumberConstant(_))
    );
    if !is_number_constant && let Some(info) = self.effective_pattern_info(id) {
      return self.constructor_fits(id, &info.target, subject);
    }
    let Some(pattern) = self.body.patterns.get(id.index()).cloned() else {
      return true;
    };
    let shown = self.prune(subject).print_abbreviated();
    let message = match &pattern {
      Pattern::Literal(literal) => {
        let (key, base) = literal_key(literal);
        if self.literal_fits(&key, &base, subject, nested) {
          return true;
        }
        let found = match (subject.data(), literal) {
          (TypeData::Union(_) | TypeData::Literal(_), togi_hir::LiteralPattern::String(value)) =>
            format!("'{value}'"),
          _ => base.print_abbreviated(),
        };
        format!("expected {shown}, found {found}")
      },
      Pattern::Range { .. } => {
        if matches!(subject.data(), TypeData::Param { .. })
          || matches!(Self::ordering_class(subject), Some("Number" | "BigInt"))
        {
          return true;
        }
        format!("expected {shown}, found a range of numbers")
      },
      Pattern::PathVariant { .. } => {
        if !matches!(
          self.resolved_patterns.get(&id),
          Some(ResolvedPattern::NumberConstant(_))
        ) || matches!(subject.data(), TypeData::Param { .. })
          || Self::ordering_class(subject) == Some("Number")
        {
          return true;
        }
        format!("expected {shown}, found Number")
      },
      Pattern::Tuple(elems) => {
        let has_rest = elems
          .iter()
          .any(|elem| matches!(self.body.patterns.get(elem.index()), Some(Pattern::Rest)));
        if self.tuple_pattern_fits(subject, elems.len(), has_rest) {
          return true;
        }
        match subject.data() {
          TypeData::Tuple(found) => format!(
            "expected {shown}, found a tuple pattern with {} elements; the value has {}",
            elems.len(),
            found.len()
          ),
          _ => format!("expected {shown}, found a tuple pattern"),
        }
      },
      Pattern::Array(elems) => {
        // An array pattern never destructures a tuple: a `Map`
        // entry is a `(K, V)` tuple, taken apart with `(k, v)`.
        if matches!(subject.data(), TypeData::Tuple(_)) {
          self.issues.push(TypeIssue::new(
            ARRAY_PATTERN_ON_TUPLE_CODE,
            format!(
              "array pattern cannot destructure a tuple `{shown}`: write a tuple pattern `(a, b)` \
               instead of an array pattern `[a, b]` (for example `for (k, v) in map`)"
            ),
            IssueAt::Pattern(id),
          ));
          return false;
        }
        let fixed = elems
          .iter()
          .filter(|elem| matches!(elem, togi_hir::ArrayPatternElement::Pattern(_)))
          .count();
        if self.array_pattern_fits(subject, fixed) {
          return true;
        }
        match subject.data() {
          TypeData::Tuple(found) => format!(
            "expected {shown}, found an array pattern with {fixed} elements; the value has {}",
            found.len()
          ),
          _ => format!("expected {shown}, found an array pattern"),
        }
      },
      Pattern::Record { .. } if matches!(subject.data(), TypeData::Param { .. }) =>
        format!("expected {shown}, found a record pattern; a generic type has no known fields"),
      _ => return true,
    };
    self.issues.push(TypeIssue::new(
      TYPE_MISMATCH_CODE,
      message,
      IssueAt::Pattern(id),
    ));
    false
  }

  /// Whether a tuple pattern with `count` parts (and maybe a rest)
  /// can take apart a value of the type `subject`: a union only
  /// when every member does.
  fn tuple_pattern_fits(&mut self, subject: &Type, count: usize, has_rest: bool) -> bool {
    let subject = self.resolve(subject);
    match subject.data() {
      TypeData::Union(members) => {
        let members = members.clone();
        members
          .iter()
          .all(|member| self.tuple_pattern_fits(member, count, has_rest))
      },
      TypeData::Var(_)
      | TypeData::Extern
      | TypeData::Unknown
      | TypeData::Never
      | TypeData::Array(_) => true,
      TypeData::Unit => count == 0,
      // Each part has the array's element type, as with `[a, b]`.
      TypeData::Tuple(found) => found.len() == count || has_rest && count <= found.len() + 1,
      _ => subject.is_js_array(),
    }
  }

  /// Whether an array pattern with `fixed` fixed elements can take
  /// apart a value of the type `subject`: a union only when every
  /// member does, and a literal type never (it is not a container
  /// type, whatever its base kind).
  fn array_pattern_fits(&mut self, subject: &Type, fixed: usize) -> bool {
    let subject = self.resolve(subject);
    match subject.data() {
      TypeData::Union(members) => {
        let members = members.clone();
        members
          .iter()
          .all(|member| self.array_pattern_fits(member, fixed))
      },
      TypeData::Var(_)
      | TypeData::Extern
      | TypeData::Unknown
      | TypeData::Never
      | TypeData::Array(_)
      | TypeData::Set(_)
      | TypeData::Map(..)
      | TypeData::Str => true,
      // A literal type is not an iterable container type for a
      // pattern, whatever its base kind (`[x]` on `'a' | 'b'` does
      // not fit, though `[x]` on `String` does).
      TypeData::Literal(_) => false,
      TypeData::Tuple(found) => fixed <= found.len(),
      _ => subject.is_js_array() || subject.is_js_map(),
    }
  }

  fn literal_fits(&mut self, key: &LitKey, base: &Type, subject: &Type, nested: bool) -> bool {
    // A literal pattern never matches a struct, record, array or
    // tuple value, so none of those types fit one at the top level
    // (a union still fits when any member does, below). Nested
    // inside another pattern the subject is an element type, which
    // may hide an `Extern` value (`[point, JSON.parse(s)]`): a
    // literal there can match at runtime, and binds nothing.
    if nested
      && (matches!(
        subject.data(),
        TypeData::Array(_) | TypeData::Record { .. } | TypeData::Tuple(_)
      ) || matches!(subject.data(), TypeData::Nominal { decl, .. } if decl.module != "core"))
    {
      return true;
    }
    match subject.data() {
      TypeData::Extern | TypeData::Unknown | TypeData::Param { .. } => true,
      TypeData::Union(members) => members
        .iter()
        .any(|member| self.literal_fits(key, base, member, nested)),
      TypeData::Literal(text) => lit_key_from_type_text(text) == *key,
      _ => self.assignable_snapshot(subject, base),
    }
  }

  /// Whether a constructor pattern belongs to the subject's own type
  /// (ADR-0021: a variant of another enum never matches).
  fn constructor_fits(
    &mut self,
    id: PatternId,
    target: &ConstructorTarget,
    subject: &Type,
  ) -> bool {
    let Some(decl) = self.candidate_decl(target) else {
      return true;
    };
    let fits = |ty: &Type| ty.is_extern() || ty.is_unknown() || ty.nominal_decl() == Some(&decl);
    if fits(subject)
      || matches!(subject.data(), TypeData::Union(members) if members.iter().any(fits))
    {
      return true;
    }
    let shown = self.prune(subject).print_abbreviated();
    let written = match target.kind {
      ConstructorKind::Struct => format!("struct `{}`", target.name),
      _ => format!("a variant of `{}`", decl.name),
    };
    let own_variant = (target.kind != ConstructorKind::Struct)
      .then(|| self.enum_of(subject))
      .flatten()
      .filter(|variants| {
        variants
          .variants
          .iter()
          .any(|variant| variant.name == target.name)
      })
      .map_or_else(String::new, |variants| {
        format!("; write `{}::{}`", variants.name, target.name)
      });
    let spelled = if target.kind == ConstructorKind::Struct {
      target.name.clone()
    } else {
      qualified_variant_name(target)
    };
    self.issues.push(TypeIssue::new(
      TYPE_MISMATCH_CODE,
      format!(
        "expected {shown}, found {} (`{spelled}` is {written}){own_variant}",
        decl.name
      ),
      IssueAt::Pattern(id),
    ));
    false
  }

  /// Reports a type-test pattern (`Name(x)`) that names no JavaScript
  /// class: it would compile to `instanceof` on an unbound name.
  pub(super) fn check_type_test(&mut self, id: PatternId, name: &str) {
    if self.is_type_test_name(name) {
      return;
    }
    let message = format!(
      "`{name}` is no variant, struct or type test in scope; a type test is `String(…)`, `Number(…)`, `Int(…)`, `Bool(…)`, `Array(…)` or a JavaScript class"
    );
    self.issues.push(TypeIssue::new(
      UNRESOLVED_NAME_CODE,
      message,
      IssueAt::Pattern(id),
    ));
  }

  fn is_type_test_name(&mut self, name: &str) -> bool {
    if TYPE_TEST_BUILTINS.contains(&name) {
      return true;
    }
    let imported = self.tree.items.iter().any(|item| {
      matches!(item, togi_hir::Item::Import(import)
        if import.bindings.iter().any(|binding| binding.local == name))
    });
    if imported {
      // An imported togi type (an alias) has no class at runtime.
      return super::resolve_decl_for_path(self.db, self.package, self.file, &[name.to_owned()])
        .is_none();
    }
    if let Some(ty) = self.lookup(name) {
      // An extern lookup also covers plain JavaScript globals such as
      // `Math`, which `instanceof` cannot take; only a class counts.
      return is_js_global_class(name)
        && matches!(
          self.resolve(&ty).data(),
          TypeData::Extern | TypeData::Var(_)
        );
    }
    is_js_global_class(name)
  }

  /// The subject a pattern on `value` takes apart. Inside an
  /// `isSome()` guard a name has its payload's type, but it still holds
  /// the `Option` a `Some`/`None` pattern asks for.
  pub(super) fn pattern_subject(
    &self,
    value: ExprId,
    subject: Type,
    patterns: impl IntoIterator<Item = PatternId>,
  ) -> Type {
    let resolved = self.resolve(&subject);
    if resolved.option_inner().is_none()
      && patterns
        .into_iter()
        .any(|pattern| self.is_option_pattern(pattern, 0))
      && let Some(inner) = self.declared_option_inner(value)
    {
      return Type::option(inner);
    }
    subject
  }

  fn is_option_pattern(&self, id: PatternId, depth: usize) -> bool {
    if depth > 64 {
      return false;
    }
    if let Some(Pattern::Or(alternatives)) = self.body.patterns.get(id.index()) {
      return alternatives
        .iter()
        .any(|alternative| self.is_option_pattern(*alternative, depth + 1));
    }
    matches!(
      self.resolved_patterns.get(&id),
      Some(ResolvedPattern::Constructor(info))
        if matches!(info.target.kind, ConstructorKind::Some | ConstructorKind::None)
    )
  }

  /// Gives an unsolved record subject the fields a pattern names.
  pub(super) fn open_record_subject(&mut self, subject: &Type, keys: &[String]) {
    let resolved = self.resolve(subject);
    let (row, missing): (u32, Vec<&String>) = match resolved.data() {
      TypeData::Var(id) => (*id, keys.iter().collect()),
      TypeData::Record {
        fields,
        tail: RowTail::Var(id),
      } => (
        *id,
        keys
          .iter()
          .filter(|key| !fields.iter().any(|(name, _)| name == *key))
          .collect(),
      ),
      _ => return,
    };
    if missing.is_empty() {
      return;
    }
    let fields: Vec<(String, Type)> = missing
      .into_iter()
      .map(|key| (key.clone(), self.fresh()))
      .collect();
    let tail = match self.fresh().data() {
      TypeData::Var(id) => RowTail::Var(*id),
      _ => RowTail::Open,
    };
    let _ = self.bind_var(row, &Type::new(TypeData::Record { fields, tail }));
  }

  /// The variants of a user enum type.
  fn enum_of(&self, ty: &Type) -> Option<crate::signatures::EnumVariants> {
    let origin = self.nominal_origin(ty)?;
    (origin.kind == crate::signatures::DeclKind::Enum)
      .then(|| enum_variants(self.db, self.package, origin.file, origin.item))
  }

  /// Why reading `name` on a value of the solved type `object` is an
  /// error, if it is. `known` is `Some(true)` for a `Result` a guard
  /// showed to be `Ok`, `Some(false)` for `Err`. JavaScript members of
  /// `Array`, `String`, `Map`, `Set` and extern values are left to the
  /// shadow check (ADR-0019).
  pub(super) fn member_problem(
    &mut self,
    object: &Type,
    name: &str,
    known: Option<bool>,
  ) -> Option<String> {
    let object = self.resolve(object);
    let shown = self.prune(&object).print_abbreviated();
    if let Some((ok, err)) = object.result_args() {
      let (payload, is_ok, guard) = match name {
        "ok" => return None,
        "value" => (ok, true, "isOk"),
        "error" => (err, false, "isErr"),
        _ => return Some(wrapper_member_problem(&shown, name)),
      };
      // An unchecked payload may be `undefined`, which `Unknown` and
      // `Extern` already allow for.
      let payload = self.resolve(&payload);
      if known == Some(is_ok) || payload.is_unknown() || payload.is_extern() {
        return None;
      }
      return Some(format!(
        "`{name}` of {shown} may be absent; check `{guard}()` first, or take the value apart with `match`"
      ));
    }
    if object.option_inner().is_some() {
      return Some(wrapper_member_problem(&shown, name));
    }
    if object.is_ref() {
      return (!matches!(name, "get" | "set" | "update"))
        .then(|| format!("{shown} has no field `{name}`; read the value with `get()`"));
    }
    if let Some(variants) = self.enum_of(&object) {
      return self.enum_member_problem(&object, &variants, name);
    }
    if let Some((display, fields)) = self.known_field_names(&object) {
      if fields.iter().any(|field| field == name) {
        return None;
      }
      if self.has_visible_method(&object, name) {
        return Some(format!(
          "{display} has no field `{name}`; to call its method here, annotate the value with its type"
        ));
      }
      return Some(no_field_message(&display, name, &fields));
    }
    let members: &[&str] = match object.data() {
      TypeData::Unit => &[],
      TypeData::Bool => &["toString", "valueOf"],
      TypeData::Int | TypeData::Number => &[
        "ceil",
        "div",
        "floor",
        "ieeeEquals",
        "round",
        "toExponential",
        "toFixed",
        "toLocaleString",
        "toPrecision",
        "toString",
        "trunc",
        "valueOf",
      ],
      TypeData::BigInt => &["toLocaleString", "toString", "valueOf"],
      TypeData::Function { .. } => &["apply", "bind", "call", "length", "name", "toString"],
      _ => return None,
    };
    (!members.contains(&name)).then(|| format!("{shown} has no member `{name}`"))
  }

  /// Why destructuring field `key` from a value of type `subject`
  /// is an error, if it is: a method is not a field, and a union
  /// type provides the field only when every member does (a
  /// literal member counts as its base type, so `{length}` on a
  /// string-literal union stays valid). `at` is the field's
  /// pattern, for member lookups that report there.
  pub(super) fn pattern_field_problem(
    &mut self,
    subject: &Type,
    key: &str,
    at: PatternId,
  ) -> Option<String> {
    let resolved = self.resolve(subject);
    let members: Vec<Type> = match resolved.data() {
      TypeData::Union(members) => members.clone(),
      _ => vec![resolved],
    };
    for member in members {
      let member = self.resolve(&member);
      let member = match member.data() {
        TypeData::Literal(text) => match Self::literal_kind(&member) {
          Some("String") => Type::string(),
          Some("Bool") => Type::bool_(),
          Some(_) => number_literal_type(text),
          None => member.clone(),
        },
        _ => member.clone(),
      };
      if matches!(
        member.data(),
        TypeData::Extern
          | TypeData::Unknown
          | TypeData::Never
          | TypeData::Var(_)
          | TypeData::Param { .. }
      ) {
        continue;
      }
      if let Some(message) = self.member_problem(&member, key, None) {
        return Some(message);
      }
      if self.is_method_member(&member, key) {
        let shown = self.prune(&member).print_abbreviated();
        return Some(format!(
          "{shown} has no field `{key}`; `{key}` is a method, not a field — call it on the value instead"
        ));
      }
      if matches!(
        member.data(),
        TypeData::Array(_)
          | TypeData::Str
          | TypeData::Map(..)
          | TypeData::Set(_)
          | TypeData::Tuple(_)
          | TypeData::Promise(_)
      ) && self
        .member_result(&member, key, IssueAt::Pattern(at))
        .is_extern()
      {
        let shown = self.prune(&member).print_abbreviated();
        return Some(format!("{shown} has no field `{key}`"));
      }
    }
    None
  }

  /// Whether `key` on a value of type `member` only exists as a
  /// method (a built-in or primitive member), never as a field to
  /// destructure. The sized properties `length`/`size` are fields.
  fn is_method_member(&mut self, member: &Type, key: &str) -> bool {
    match member.data() {
      TypeData::Int | TypeData::Number => matches!(
        key,
        "ceil"
          | "div"
          | "floor"
          | "ieeeEquals"
          | "round"
          | "toExponential"
          | "toFixed"
          | "toLocaleString"
          | "toPrecision"
          | "toString"
          | "trunc"
          | "valueOf"
      ),
      TypeData::BigInt => matches!(key, "toLocaleString" | "toString" | "valueOf"),
      TypeData::Bool => matches!(key, "toString" | "valueOf"),
      TypeData::Function { .. } => matches!(key, "apply" | "bind" | "call" | "toString"),
      TypeData::Array(_) | TypeData::Str if key == "length" => false,
      TypeData::Map(..) | TypeData::Set(_) if key == "size" => false,
      TypeData::Array(_)
      | TypeData::Str
      | TypeData::Map(..)
      | TypeData::Set(_)
      | TypeData::Nominal { .. } => self.builtin_member_function_type(member, key).is_some(),
      _ => false,
    }
  }

  /// A field of an enum value is readable only when every variant has
  /// it with one type; the tag always is.
  fn enum_member_problem(
    &mut self,
    object: &Type,
    variants: &crate::signatures::EnumVariants,
    name: &str,
  ) -> Option<String> {
    if variants.tag == name {
      return None;
    }
    // Field types are compared with the object's type arguments in
    // place: `E<T>` with `A { v: T }` and `B { v: Int }` agrees at
    // `E<Int>`.
    let args = match object.data() {
      TypeData::Nominal { args, .. } => args.clone(),
      _ => Vec::new(),
    };
    let subst = self.instantiate_fields(&variants.owner, &variants.generic_params, &args);
    let field_of = |variant: &crate::signatures::VariantSig| {
      variant
        .fields
        .iter()
        .find(|field| {
          field.name.as_deref() == Some(name)
            || field.name.is_none() && variant.fields.len() == 1 && name == "value"
        })
        .map(|field| Self::subst_params(&subst, &field.ty))
    };
    let found: Vec<(&str, Type)> = variants
      .variants
      .iter()
      .filter_map(|variant| field_of(variant).map(|ty| (variant.name.as_str(), ty)))
      .collect();
    let Some((_, first)) = found.first() else {
      if self.has_visible_method(object, name) {
        return Some(format!(
          "`{}` has no field `{name}`; to call its method here, annotate the value with its type",
          variants.name
        ));
      }
      return Some(format!(
        "`{}` has no field `{name}`; take the value apart with `match`",
        variants.name
      ));
    };
    if found.len() == variants.variants.len() && found.iter().all(|(_, ty)| ty == first) {
      return None;
    }
    let owners = found
      .iter()
      .map(|(variant, _)| format!("`{variant}`"))
      .collect::<Vec<_>>()
      .join(", ");
    Some(if found.len() == variants.variants.len() {
      format!(
        "field `{name}` of `{}` has a different type in each variant; take the value apart with `match`",
        variants.name
      )
    } else {
      format!(
        "only {owners} of `{}` has the field `{name}`; take the value apart with `match`",
        variants.name
      )
    })
  }

  fn has_visible_method(&self, object: &Type, name: &str) -> bool {
    self.nominal_origin(object).is_some_and(|origin| {
      visible_methods_of_decl(self.db, self.package, origin, self.file)
        .iter()
        .any(|method| method.signature.name == name)
    })
  }

  /// What the guards around the current expression established about
  /// the `Result` bound to the plain name `object`: `Some(true)` for
  /// `Ok`, `Some(false)` for `Err`.
  pub(super) fn known_result(&self, object: ExprId) -> Option<bool> {
    let name = match self.body.exprs.get(object.index())? {
      Expr::Name(name) => name,
      Expr::Path(segments) if segments.len() == 1 => segments.first()?,
      _ => return None,
    };
    for scope in self.scopes.iter().rev() {
      if let Some(ok) = scope.known_result(name) {
        return Some(ok);
      }
      if scope.contains_key(name) {
        return None;
      }
    }
    None
  }
}

/// Whether `name` is a JavaScript-global class `instanceof` can take.
/// `Proxy` has no `prototype`, so `instanceof Proxy` throws.
fn is_js_global_class(name: &str) -> bool {
  togi_hir::is_js_global_type(name) && name != "Proxy"
}

/// The key a literal pattern matches and the type it has.
fn literal_key(literal: &togi_hir::LiteralPattern) -> (LitKey, Type) {
  use togi_hir::LiteralPattern;
  match literal {
    LiteralPattern::Bool(value) => (LitKey::Bool(*value), Type::bool_()),
    LiteralPattern::String(value) => (LitKey::Str(value.clone()), Type::string()),
    LiteralPattern::Number(text) => (lit_key_number(text), number_literal_type(text)),
  }
}

/// The message for a member an `Option` or `Result` does not have.
fn wrapper_member_problem(shown: &str, name: &str) -> String {
  if IntrinsicCallKind::from_method(name).is_some() {
    format!("`{name}` is a method of {shown}; call it as `{name}(…)`")
  } else {
    format!(
      "{shown} has no field `{name}`; take the value out with `match` or a method such as `unwrapOr`"
    )
  }
}

/// `togi/no-field` for a type whose fields are known, with the closest
/// name or the whole list when it is short.
fn no_field_message(display: &str, name: &str, fields: &[String]) -> String {
  let suffix = match method_suggestion(name, fields) {
    Some(suggestion) => format!("; did you mean `{suggestion}`?"),
    // No close field: name the fields that do exist, when the
    // list is short enough to read at a glance.
    None if fields.len() <= 8 => format!(
      "; its fields are {}",
      fields
        .iter()
        .map(|field| format!("`{field}`"))
        .collect::<Vec<_>>()
        .join(", ")
    ),
    None => String::new(),
  };
  format!("{display} has no field `{name}`{suffix}")
}
