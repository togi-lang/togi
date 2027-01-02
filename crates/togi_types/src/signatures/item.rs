use super::{
  Db,
  DeclKey,
  DeclKind,
  FnSignature,
  INVALID_METHOD_RECEIVER_CODE,
  IssueAt,
  Item,
  ItemId,
  LowerCtx,
  MISSING_ANNOTATION_CODE,
  MISSING_RETURN_TYPE_CODE,
  ModuleItemTree,
  Package,
  ParamSig,
  SourceFile,
  Type,
  TypeData,
  TypeIssue,
  decl_key_of,
  dedup_issues,
  enum_variants,
  generic_map,
  owner_key,
  resolve_type_path,
  struct_fields,
  togi_hir,
};

/// Lowers the signature of the `fn` item `item` in `file`.
///
/// Position-free: reading it never touches a source map, so a body edit
/// leaves it untouched (see the module docs).
#[allow(
  clippy::too_many_lines,
  reason = "signature lowering: receiver analysis, the parameter loop (with `self`), and the return type"
)]
#[salsa::tracked(returns(ref))]
pub fn item_signature(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  item: ItemId,
) -> FnSignature {
  let tree = togi_hir::module_item_tree(db, file);
  let Some(Item::Function(fn_item)) = item.get(tree) else {
    return FnSignature::default();
  };
  let fn_item = fn_item.clone();
  let path = file.path(db).to_owned();
  let receiver = fn_item.receiver.clone();
  let display_name = receiver.as_ref().map_or_else(
    || fn_item.name.clone(),
    |receiver| format!("{}::{}", receiver.base_name(), fn_item.name),
  );
  let owner = owner_key(&path, &display_name);
  let mut issues = Vec::new();
  let (type_generic_params, type_generic_bounds, type_owner, receiver_decl) =
    receiver.as_ref().map_or_else(
      || (Vec::new(), Vec::new(), String::new(), None),
      |receiver| {
        receiver_info(
          db,
          package,
          file,
          tree,
          receiver,
          &fn_item.name,
          &mut issues,
        )
      },
    );
  // A generic receiver declares its type parameters on the receiver
  // (`fn Pair<T>::swap(self)`); omitting them (`fn Pair::swap(self)`)
  // is rejected so the one canonical spelling is unambiguous. A
  // specialized receiver (`fn Bag<Int>::sum(self)`) writes concrete
  // arguments and stays as-is.
  if let Some(receiver) = &receiver
    && !type_generic_params.is_empty()
    && receiver.args.is_empty()
    && !fn_item
      .generic_params
      .iter()
      .any(|param| type_generic_params.contains(param))
  {
    let base = receiver.base_name();
    let params = type_generic_params.join(", ");
    let example_self = if fn_item
      .params
      .first()
      .is_some_and(|param| param.name == "self")
    {
      "(self)"
    } else {
      ""
    };
    issues.push(TypeIssue::new(
      INVALID_METHOD_RECEIVER_CODE,
      format!(
        "method `{}` on generic type `{base}` must declare its type parameter{} on the \
         receiver: write `fn {base}<{params}>::{}` (e.g. `fn {base}<{params}>::{}{example_self}`), \
         or specialize the receiver with concrete types",
        fn_item.name,
        if type_generic_params.len() == 1 {
          ""
        } else {
          "s"
        },
        fn_item.name,
        fn_item.name
      ),
      IssueAt::Receiver,
    ));
  }
  let has_self = receiver.is_some()
    && fn_item
      .params
      .first()
      .is_some_and(|param| param.name == "self");
  // A method's own generic parameter may not reuse a receiver type
  // parameter's name: the two would collapse into one evidence
  // parameter by name in codegen and `.d.ts`, miscompiling calls.
  // Reject the shadowing declaration and drop it from the method's
  // parameters, so `T` keeps naming the receiver type's parameter.
  let mut method_generic_params: Vec<String> = Vec::new();
  let mut method_generic_bounds: Vec<Vec<togi_hir::BuiltinBound>> = Vec::new();
  for (index, name) in fn_item.generic_params.iter().enumerate() {
    if type_generic_params.contains(name) {
      let base = receiver
        .as_ref()
        .map_or_else(String::new, |receiver| receiver.base_name().to_owned());
      issues.push(TypeIssue::new(
        INVALID_METHOD_RECEIVER_CODE,
        format!(
          "generic parameter `{name}` is already declared on receiver type `{base}`; \
           put bounds on the receiver instead: `fn {base}<{name}: ...>::{}`",
          fn_item.name
        ),
        IssueAt::Receiver,
      ));
      continue;
    }
    method_generic_params.push(name.clone());
    method_generic_bounds.push(
      fn_item
        .generic_bounds
        .get(index)
        .cloned()
        .unwrap_or_default(),
    );
  }
  let mut generics = generic_map(&type_owner, &type_generic_params);
  generics.extend(generic_map(&owner, &method_generic_params));
  let mut ctx = LowerCtx::new(db, package, file, tree, generics);
  let mut params = Vec::new();
  for (index, param) in fn_item.params.iter().enumerate() {
    let at_param = IssueAt::Param(u16::try_from(index).unwrap_or(u16::MAX));
    if receiver.is_some() && index > 0 && param.name == "self" {
      issues.push(TypeIssue::new(
        INVALID_METHOD_RECEIVER_CODE,
        "`self` must be the first parameter of a method".to_owned(),
        at_param,
      ));
    }
    let mut ty = param.ty.map(|id| ctx.lower(tree, file, id, true));
    if has_self && index == 0 {
      // `self` takes no annotation on a method: its type is the
      // receiver type, already named by `fn Type::name(…)`.
      let pattern = self_pattern(
        db,
        &mut ctx,
        tree,
        file,
        receiver.as_ref(),
        &type_generic_params,
      );
      match (&ty, &pattern) {
        (Some(_), _) => {
          // Any `self: Type` annotation on a method is redundant: the
          // receiver type is already named by `fn Type::name(…)`.
          // (A free function whose first parameter is named `self`
          // never reaches here: `has_self` requires a receiver.)
          let plain = if param.mutable { "mut self" } else { "self" };
          let expected_note = pattern.as_ref().map_or_else(String::new, |expected| {
            format!("; the receiver type `{expected}` is implicit")
          });
          issues.push(TypeIssue::new(
            INVALID_METHOD_RECEIVER_CODE,
            format!(
              "a method's `self` takes no type annotation{expected_note}: write `{plain}` instead"
            ),
            at_param,
          ));
          ty.clone_from(&pattern);
        },
        (None, Some(pattern)) => ty = Some(pattern.clone()),
        _ => {},
      }
    }
    if ty.is_none() && param.name != "self" {
      let message = param.pattern_text.as_ref().map_or_else(
        || {
          format!(
            "parameter `{}` needs a type annotation (write `{}: <type>`)",
            param.name, param.name
          )
        },
        |pattern| {
          format!(
            "parameter pattern `{pattern}` needs a type annotation (write `{pattern}: <type>`)"
          )
        },
      );
      issues.push(TypeIssue::new(MISSING_ANNOTATION_CODE, message, at_param));
    }
    params.push(ParamSig {
      name: param.name.clone(),
      ty,
      mutable: param.mutable,
      pattern_text: param.pattern_text.clone(),
    });
  }
  // An exported block-body function with no `->` type defaults to
  // `-> ()` (its body is then checked against `()`, exactly like an
  // explicit `-> ()`); an exported expression-body function must
  // still write one.
  let mut return_type = fn_item
    .return_type
    .map(|id| ctx.lower(tree, file, id, false));
  if return_type.is_none() && fn_item.exported && fn_item.is_block {
    return_type = Some(Type::unit());
  }
  let effects = fn_item
    .effects
    .as_ref()
    .map(|terms| ctx.lower_effect_row(tree, file, terms));
  issues.extend(ctx.issues.iter().cloned());
  issues.extend(super::return_effects::check_return_effect_vars(
    &display_name,
    &params,
    effects.as_ref(),
    return_type.as_ref(),
  ));
  if fn_item.exported && return_type.is_none() {
    issues.push(TypeIssue::new(
      MISSING_RETURN_TYPE_CODE,
      format!(
        "exported function `{display_name}` needs a return type (write `-> <type>` after the parameters)"
      ),
      IssueAt::Item,
    ));
  }
  dedup_issues(&mut issues);
  FnSignature {
    name: fn_item.name.clone(),
    exported: fn_item.exported,
    receiver_type_name: receiver.as_ref().map(|receiver| {
      receiver_decl
        .as_ref()
        .map_or_else(|| receiver.base_name().to_owned(), |decl| decl.name.clone())
    }),
    has_self,
    type_generic_params,
    type_generic_bounds,
    type_owner,
    generic_params: method_generic_params,
    generic_bounds: method_generic_bounds,
    owner,
    params,
    return_type,
    effects,
    issues,
  }
}

/// Built-in type names never declared by a togi module: naming one as
/// a method receiver is the invalid-receiver error, not an unresolved
/// name.
pub(super) fn is_builtin_type_name(name: &str) -> bool {
  matches!(
    name,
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
      | "Result"
      | "Jsx"
  )
}

/// Analyzes a method receiver: the receiver type must name a
/// `struct`/`enum` declared in this module (ADR-0021; methods live
/// with their type, ADR-0005). Returns the type's generic parameter
/// names and owner key (in scope for the declaration) and its
/// declaration key, recording any invalid-receiver issue.
#[allow(
  clippy::type_complexity,
  reason = "the receiver's generic names, owner and declaration key travel together"
)]
pub(super) fn receiver_info(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  tree: &ModuleItemTree,
  receiver: &togi_hir::MethodReceiver,
  method_name: &str,
  issues: &mut Vec<TypeIssue>,
) -> (
  Vec<String>,
  Vec<Vec<togi_hir::BuiltinBound>>,
  String,
  Option<DeclKey>,
) {
  let base = receiver.base_name();
  let origin = resolve_type_path(db, package, tree, file, &receiver.names);
  match origin {
    Some(origin) if origin.file != file => {
      issues.push(TypeIssue::new(
        INVALID_METHOD_RECEIVER_CODE,
        format!(
          "method `{method_name}` for type `{base}` must be declared in the module that \
           declares `{base}` (`{}`)",
          origin.file.path(db),
        ),
        IssueAt::Receiver,
      ));
      (Vec::new(), Vec::new(), String::new(), None)
    },
    Some(origin) if origin.kind == DeclKind::Alias => {
      issues.push(TypeIssue::new(
        INVALID_METHOD_RECEIVER_CODE,
        format!("methods attach only to `struct`/`enum` types, not to the type alias `{base}`"),
        IssueAt::Receiver,
      ));
      (Vec::new(), Vec::new(), String::new(), None)
    },
    Some(origin) => {
      let decl = decl_key_of(db, origin);
      let (names, owner) = match origin.kind {
        DeclKind::Struct => {
          let fields = struct_fields(db, package, file, origin.item);
          (fields.generic_params, fields.owner)
        },
        DeclKind::Enum => {
          let variants = enum_variants(db, package, file, origin.item);
          (variants.generic_params, variants.owner)
        },
        DeclKind::Alias | DeclKind::Effect | DeclKind::EffectAlias => (Vec::new(), String::new()),
      };
      let type_bounds = match origin.item.get(tree) {
        Some(Item::Struct(item)) => item.generic_bounds.clone(),
        Some(Item::Enum(item)) => item.generic_bounds.clone(),
        _ => Vec::new(),
      };
      let merged_bounds = merged_receiver_bounds(tree, receiver, &names, &type_bounds);
      (names, merged_bounds, owner, Some(decl))
    },
    None if is_builtin_type_name(base) => {
      issues.push(TypeIssue::new(
        INVALID_METHOD_RECEIVER_CODE,
        format!("methods attach only to `struct`/`enum` types, not to `{base}`"),
        IssueAt::Receiver,
      ));
      (Vec::new(), Vec::new(), String::new(), None)
    },
    None => (Vec::new(), Vec::new(), String::new(), None),
  }
}

/// The type declaration's bounds merged with the bounds written on the
/// method's receiver (`fn Bag<T: Inspect>::describe(self)` narrows
/// `Bag`'s `T` for this method only), parallel to
/// `type_generic_params`.
///
/// A receiver bound targets a declaration parameter only when the
/// written name is that parameter's name at that position
/// (`receiver_bound_target`); bounds on concrete or swapped
/// receiver arguments target nothing. Bounds are deduplicated.
#[must_use]
pub fn merged_receiver_bounds(
  tree: &ModuleItemTree,
  receiver: &togi_hir::MethodReceiver,
  type_generic_params: &[String],
  decl_bounds: &[Vec<togi_hir::BuiltinBound>],
) -> Vec<Vec<togi_hir::BuiltinBound>> {
  let mut merged: Vec<Vec<togi_hir::BuiltinBound>> = type_generic_params
    .iter()
    .enumerate()
    .map(|(index, _)| decl_bounds.get(index).cloned().unwrap_or_default())
    .collect();
  for (position, bounds) in receiver.arg_bounds.iter().enumerate() {
    if bounds.is_empty() {
      continue;
    }
    let Some(target) = receiver_bound_target(tree, receiver, position, type_generic_params) else {
      continue;
    };
    let Some(declared) = merged.get_mut(target) else {
      continue;
    };
    for bound in bounds {
      if !declared.contains(bound) {
        declared.push(*bound);
      }
    }
  }
  merged
}

/// Which of the receiver type's parameters a bound written at receiver
/// argument `position` targets: only the parameter at that position
/// when the written name is exactly that parameter's name. A concrete
/// type (`Bag<Int: Eq>`, an imported `Opaque`, `Ref`, a JS global
/// like `Date`), a swapped name (`Pair<B: Eq>` for `Pair<A, B>`), or
/// a nested type targets nothing — call sites instantiate receiver
/// parameters positionally, so anything looser would attach the
/// bound (and its evidence) to the wrong parameter.
fn receiver_bound_target(
  tree: &ModuleItemTree,
  receiver: &togi_hir::MethodReceiver,
  position: usize,
  type_generic_params: &[String],
) -> Option<usize> {
  let arg_id = *receiver.args.get(position)?;
  let togi_hir::Type::Reference { names, args } = tree.ty(arg_id) else {
    return None;
  };
  let [name] = names.as_slice() else {
    return None;
  };
  if !args.is_empty() {
    return None;
  }
  type_generic_params
    .get(position)
    .filter(|param| *param == name)
    .map(|_| position)
}

/// The receiver type pattern of a method: the written receiver type
/// lowered in the method's generic scope, padded with the receiver
/// type's own parameters when written without arguments
/// (`fn Pair::swap(self)`, or `fn Pair<T>::swap(self)`).
pub(super) fn self_pattern(
  db: &dyn Db,
  ctx: &mut LowerCtx<'_>,
  tree: &ModuleItemTree,
  file: SourceFile,
  receiver: Option<&togi_hir::MethodReceiver>,
  type_generic_params: &[String],
) -> Option<Type> {
  let receiver = receiver?;
  ctx.receiver = true;
  let lowered = ctx.lower(tree, file, receiver.ty, false);
  ctx.receiver = false;
  let TypeData::Nominal { decl, name, args } = lowered.data().clone() else {
    return Some(lowered);
  };
  if args.len() >= type_generic_params.len() {
    return Some(lowered);
  }
  let mut padded = args;
  for (index, param_name) in type_generic_params.iter().enumerate().skip(padded.len()) {
    let fallback = ctx.generics().get(param_name).cloned().unwrap_or_else(|| {
      Type::param(
        owner_key(file.path(db), &name),
        u32::try_from(index).unwrap_or(u32::MAX),
        param_name.clone(),
      )
    });
    padded.push(fallback);
  }
  Some(Type::new(TypeData::Nominal {
    decl,
    name,
    args: padded,
  }))
}
