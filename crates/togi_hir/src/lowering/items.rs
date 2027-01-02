use std::{collections::BTreeMap, sync::Arc};

use super::{
  AnyTogiEffectOperation,
  AnyTogiFunctionBody,
  AnyTogiItem,
  AstNode,
  AttributePosition,
  Db,
  Diagnostic,
  EffectAliasItem,
  EffectItem,
  EffectOperation,
  EnumItem,
  EnumVariant,
  FnItem,
  Item,
  ItemId,
  ItemSourceMap,
  MethodReceiver,
  ModuleItemTree,
  ModuleItemTreeSourceMap,
  ModuleItemTreeWithSourceMap,
  SourceFile,
  StructItem,
  TogiModule,
  TopLevelItem,
  Type,
  TypeAliasItem,
  TypeBuilder,
  UnsupportedItem,
  lower_effect_terms,
  lower_export_all,
  lower_export_default,
  lower_export_named,
  lower_fields,
  lower_generic_bounds,
  lower_generic_params,
  lower_import,
  lower_opt_fields,
  lower_params,
  lower_signature_parts,
  name_range,
  name_text,
  parse_attributes,
  report_unsupported_attributes,
};

/// Lowers a module's item tree with its source map: names and kinds of
/// items, imports and exports are recorded, bodies are not (see
/// `function_body_with_source_map`).
#[salsa::tracked(returns(ref))]
pub fn module_item_tree_with_source_map(
  db: &dyn Db,
  file: SourceFile,
) -> ModuleItemTreeWithSourceMap {
  let parsed = togi_db::parse(db, file);
  if super::diagnostics::depth_truncated(parsed.diagnostics()) {
    // Truncated at the sink's depth cap: lowering would panic on the
    // missing list slots (see `depth_truncated`). The depth diagnostic
    // stands in `module_diagnostics`; the empty tree stops every
    // consumer here.
    return ModuleItemTreeWithSourceMap {
      tree: ModuleItemTree {
        items: Vec::new(),
        types: Vec::new(),
      },
      source_map: ModuleItemTreeSourceMap {
        diagnostics: Vec::new(),
        items: Vec::new(),
        type_ranges: Vec::new(),
      },
    };
  }
  let cst_items = collect_items_from_root(&parsed.syntax());
  let mut types = TypeBuilder::default();
  let mut items = Vec::new();
  let mut diagnostics = Vec::new();
  let mut item_maps = Vec::new();
  for (index, item) in cst_items.into_iter().enumerate() {
    let id = ItemId(u32::try_from(index).unwrap_or(u32::MAX));
    let range = item.range();
    let mut map = ItemSourceMap {
      range,
      ..ItemSourceMap::default()
    };
    let lowered = match &item {
      AnyTogiItem::TogiFnDeclaration(decl) =>
        lower_fn_header(decl, id, &mut types, &mut diagnostics, &mut map),
      AnyTogiItem::TogiStructDeclaration(decl) =>
        lower_struct_header(decl, id, &mut types, &mut diagnostics, &mut map),
      AnyTogiItem::TogiEnumDeclaration(decl) =>
        lower_enum_header(decl, id, &mut types, &mut diagnostics, &mut map),
      AnyTogiItem::TogiTypeAliasDeclaration(decl) =>
        lower_alias_header(decl, id, &mut types, &mut diagnostics, &mut map),
      AnyTogiItem::TogiEffectDeclaration(decl) =>
        lower_effect_header(decl, id, &mut types, &mut diagnostics, &mut map),
      AnyTogiItem::TogiEffectAliasDeclaration(decl) =>
        lower_effect_alias_header(decl, id, &mut types, &mut diagnostics, &mut map),
      AnyTogiItem::TogiImportDeclaration(decl) =>
        lower_import(decl, id, &mut diagnostics, &mut map),
      AnyTogiItem::TogiExportNamedDeclaration(decl) =>
        lower_export_named(decl, id, &mut diagnostics, &mut map),
      AnyTogiItem::TogiExportAllDeclaration(decl) =>
        lower_export_all(decl, id, &mut diagnostics, &mut map),
      AnyTogiItem::TogiExportDefaultDeclaration(decl) =>
        lower_export_default(decl, id, &mut diagnostics, &mut map),
      AnyTogiItem::TogiLetStatement(_)
      | AnyTogiItem::TogiForStatement(_)
      | AnyTogiItem::TogiWhileStatement(_)
      | AnyTogiItem::TogiReturnStatement(_)
      | AnyTogiItem::TogiBreakStatement(_)
      | AnyTogiItem::TogiContinueStatement(_)
      | AnyTogiItem::TogiAssignmentStatement(_)
      | AnyTogiItem::TogiExpressionStatement(_) => Item::TopLevel(TopLevelItem { id }),
      AnyTogiItem::TogiBogusItem(_) => Item::Unsupported(UnsupportedItem {
        id,
        kind: "bogus items".to_owned(),
      }),
    };
    items.push(lowered);
    item_maps.push(map);
  }
  diagnostics.extend(types.diagnostics);
  ModuleItemTreeWithSourceMap {
    tree: ModuleItemTree {
      items,
      types: types.types,
    },
    source_map: ModuleItemTreeSourceMap {
      diagnostics,
      items: item_maps,
      type_ranges: types.ranges,
    },
  }
}

/// The position-free projecton of [`module_item_tree_with_source_map`]:
/// this query re-executes when the source map moves, but its result is
/// unchanged by a text-only edit, so salsa backdates its consumers.
#[salsa::tracked(returns(ref))]
pub fn module_item_tree(db: &dyn Db, file: SourceFile) -> ModuleItemTree {
  module_item_tree_with_source_map(db, file).tree.clone()
}

pub(super) fn collect_items(module: &TogiModule) -> Vec<AnyTogiItem> {
  let list = module.items();
  let mut items = Vec::new();
  for item in &list {
    items.push(item);
  }
  items
}

/// Every top-level item of a syntax root: the module's item list, or —
/// when the root bogus-parsed (S21, #81) — the well-formed items the
/// bogus wrappers still hold, so they are lowered and checked instead of
/// being hidden behind the root diagnostic.
pub(super) fn collect_items_from_root(root: &togi_syntax::TogiSyntaxNode) -> Vec<AnyTogiItem> {
  TogiModule::cast(root.clone()).map_or_else(
    || togi_syntax::bogus_root_items(root),
    |module| collect_items(&module),
  )
}

/// The `index`-th top-level CST item of `root`, reached directly by
/// walking the item list to that slot instead of collecting every
/// item of the file: `function_body_with_source_map` lowers one body
/// at a time, and collecting all items per body made lowering a file
/// with N items O(N²) in allocations. (CST nodes are not `Send`, so
/// the collection cannot itself be a salsa-tracked return; the bogus
/// root fallback keeps its collecting walk, as before.)
pub(super) fn cst_item_at(root: &togi_syntax::TogiSyntaxNode, index: usize) -> Option<AnyTogiItem> {
  TogiModule::cast(root.clone()).map_or_else(
    || togi_syntax::bogus_root_items(root).into_iter().nth(index),
    |module| {
      let list = module.items();
      (&list).into_iter().nth(index)
    },
  )
}

/// The top-level CST item index of each type alias declared in `file`
/// (first declaration with a well-formed type wins), indexed once per
/// file revision: refinement lowering resolves alias chains by name
/// and fetches the alias's `ty()` in O(1) via `cst_item_at`, instead
/// of scanning the CST per reference type. Indices are plain data,
/// unlike CST nodes, so they can cross salsa's thread boundary.
#[salsa::tracked(returns(clone))]
pub(super) fn type_alias_indices(db: &dyn Db, file: SourceFile) -> Arc<BTreeMap<String, usize>> {
  let parsed = togi_db::parse(db, file);
  let mut aliases = BTreeMap::new();
  for (index, item) in collect_items_from_root(&parsed.syntax())
    .into_iter()
    .enumerate()
  {
    if let AnyTogiItem::TogiTypeAliasDeclaration(alias) = item
      && let Ok(name) = alias.name()
      && alias.ty().is_ok()
    {
      aliases.entry(name_text(&name)).or_insert(index);
    }
  }
  Arc::new(aliases)
}

pub(super) fn lower_fn_header(
  decl: &togi_syntax::TogiFnDeclaration,
  id: ItemId,
  types: &mut TypeBuilder,
  diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Item {
  map.name = decl.name().ok().map(|name| name_range(&name));
  // A method declaration (`fn Type::name(…)`): the receiver type is
  // lowered into the item tree's arena like any signature type.
  // Whether it names a `struct`/`enum` of this module is a type-level
  // question `togi_types` answers; lowering stays neutral.
  let receiver = decl
    .receiver()
    .and_then(|receiver| lower_method_receiver(&receiver, types, diagnostics, map));
  let mut is_test = false;
  let mut is_total = false;
  let mut decreases = None;
  if let Some(attributes) = decl.attributes() {
    let parsed = parse_attributes(&attributes, AttributePosition::Function, diagnostics);
    is_test = parsed.is_test;
    is_total = parsed.is_total;
    decreases = parsed.decreases;
    if parsed.others {
      diagnostics.push(Diagnostic::unsupported(
        "not supported yet: attributes",
        attributes.range(),
      ));
    }
  }
  if let Some(effects) = decl.effects() {
    map.effects = Some(effects.range());
  }
  // The missing-effects fix inserts after the return type when one is
  // written, else after the parameter list.
  map.signature_tail = Some(decl.return_type().map_or_else(
    || {
      decl
        .parameters()
        .ok()
        .map_or(map.range, |params| params.range())
    },
    |ret| ret.range(),
  ));
  let Some(name_node) = decl.name().ok() else {
    return Item::Unsupported(UnsupportedItem {
      id,
      kind: "bogus items".to_owned(),
    });
  };
  let signature = lower_signature_parts(
    decl.parameters().ok(),
    decl.return_type(),
    decl.effects(),
    decl.type_parameters(),
    types,
  );
  map.params = signature.param_ranges;
  map.generic_params = signature.generic_ranges;
  Item::Function(FnItem {
    id,
    name: name_text(&name_node),
    receiver,
    params: signature.params,
    exported: decl.export_token().is_some(),
    return_type: signature.return_type,
    is_block: matches!(decl.body(), Ok(AnyTogiFunctionBody::TogiBlockExpression(_))),
    effects: signature.effects,
    generic_params: signature.generic_params,
    generic_bounds: signature.generic_bounds,
    is_test,
    is_total,
    decreases,
  })
}

/// Lowers a method receiver (`Bag<T: Eq>::`) into the item tree's arena.
/// The receiver type lowers by hand (it is not a reference type): its
/// names are the reference's, each plain argument lowers as a type, and
/// each bounded argument (`Bag<T: Eq>`) lowers as the bare reference
/// `T` plus its bounds on `MethodReceiver::arg_bounds`. Bounds lower
/// only here, in the item tree; body lowering does not re-lower the
/// receiver, so an unknown bound is reported once.
fn lower_method_receiver(
  receiver: &togi_syntax::TogiMethodReceiver,
  types: &mut TypeBuilder,
  diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Option<MethodReceiver> {
  let ty_node = receiver.ty().ok()?;
  let mut names = Vec::new();
  let mut first_range = None;
  for segment in &ty_node.names() {
    let Ok(name) = segment else {
      continue;
    };
    if first_range.is_none() {
      first_range = Some(name_range(&name));
    }
    names.push(name_text(&name));
  }
  let mut args = Vec::new();
  let mut arg_bounds = Vec::new();
  if let Some(arguments) = ty_node.type_arguments() {
    let list = arguments.items();
    for argument in &list {
      let Ok(argument) = argument else {
        continue;
      };
      match argument {
        togi_syntax::AnyTogiMethodReceiverTypeArgument::TogiGenericParameter(parameter) => {
          let Ok(name) = parameter.name() else {
            continue;
          };
          let arg = types.push(
            Type::Reference {
              names: vec![name_text(&name)],
              args: Vec::new(),
            },
            name_range(&name),
          );
          args.push(arg);
          arg_bounds.push(lower_generic_bounds(&parameter, diagnostics));
        },
        togi_syntax::AnyTogiMethodReceiverTypeArgument::AnyTogiType(argument_ty) => {
          args.push(types.lower_type(&argument_ty));
          arg_bounds.push(Vec::new());
        },
      }
    }
  }
  let ty = types.push(
    Type::Reference {
      names: names.clone(),
      args: args.clone(),
    },
    first_range.unwrap_or_else(|| ty_node.range()),
  );
  map.receiver = types.ranges.get(ty.index()).copied();
  Some(MethodReceiver {
    ty,
    names,
    args,
    arg_bounds,
  })
}

pub(super) fn lower_struct_header(
  decl: &togi_syntax::TogiStructDeclaration,
  id: ItemId,
  types: &mut TypeBuilder,
  diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Item {
  map.name = decl.name().ok().map(|name| name_range(&name));
  let mut derives = crate::DeriveFlags::default();
  let mut invariants = Vec::new();
  if let Some(attributes) = decl.attributes() {
    let parsed = parse_attributes(&attributes, AttributePosition::Struct, diagnostics);
    derives = parsed.derives;
    invariants = parsed.invariants;
    if parsed.others {
      diagnostics.push(Diagnostic::unsupported(
        "not supported yet: attributes",
        attributes.range(),
      ));
    }
  }
  let Ok(name_node) = decl.name() else {
    return Item::Unsupported(UnsupportedItem {
      id,
      kind: "bogus items".to_owned(),
    });
  };
  let (generic_params, generic_bounds, generic_ranges) =
    lower_generic_params(decl.type_parameters(), diagnostics);
  map.generic_params = generic_ranges;
  let (fields, field_ranges) = lower_opt_fields(decl.fields(), types);
  map.field_ranges = vec![field_ranges];
  Item::Struct(StructItem {
    id,
    name: name_text(&name_node),
    exported: decl.export_token().is_some(),
    generic_params,
    generic_bounds,
    fields,
    derives,
    invariants,
  })
}

pub(super) fn lower_enum_header(
  decl: &togi_syntax::TogiEnumDeclaration,
  id: ItemId,
  types: &mut TypeBuilder,
  diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Item {
  map.name = decl.name().ok().map(|name| name_range(&name));
  // `#[tag('kind')]` (ADR-0020) and `#[derive(...)]` (ADR-0009) are
  // supported on enums; every other attribute keeps the unsupported
  // diagnostic.
  let mut tag = "type".to_owned();
  let mut derives = crate::DeriveFlags::default();
  if let Some(attributes) = decl.attributes() {
    let parsed = parse_attributes(&attributes, AttributePosition::Enum, diagnostics);
    derives = parsed.derives;
    if parsed.others {
      diagnostics.push(Diagnostic::unsupported(
        "not supported yet: attributes",
        attributes.range(),
      ));
    }
    if let Some((value, range)) = parsed.tag {
      tag = value;
      map.tag = Some(range);
    }
  }
  let Ok(name_node) = decl.name() else {
    return Item::Unsupported(UnsupportedItem {
      id,
      kind: "bogus items".to_owned(),
    });
  };
  let (generic_params, generic_bounds, generic_ranges) =
    lower_generic_params(decl.type_parameters(), diagnostics);
  map.generic_params = generic_ranges;
  let mut variants = Vec::new();
  let mut variant_ranges = Vec::new();
  let mut field_ranges = Vec::new();
  let list = decl.variants();
  for variant in &list {
    let Ok(variant) = variant else {
      continue;
    };
    if let Some(attributes) = variant.attributes() {
      report_unsupported_attributes(&attributes, diagnostics);
    }
    let name = variant
      .name()
      .ok()
      .map_or_else(String::new, |name| name_text(&name));
    variant_ranges.push(
      variant
        .name()
        .map_or_else(|_| variant.range(), |name| name_range(&name)),
    );
    let (fields, ranges) = variant.fields().map_or_else(
      || (Vec::new(), Vec::new()),
      |fields| lower_fields(&fields.fields(), types),
    );
    field_ranges.push(ranges);
    variants.push(EnumVariant { name, fields });
  }
  map.field_ranges = field_ranges;
  map.variant_ranges = variant_ranges;
  Item::Enum(EnumItem {
    id,
    name: name_text(&name_node),
    exported: decl.export_token().is_some(),
    generic_params,
    generic_bounds,
    tag,
    variants,
    derives,
  })
}

pub(super) fn lower_alias_header(
  decl: &togi_syntax::TogiTypeAliasDeclaration,
  id: ItemId,
  types: &mut TypeBuilder,
  diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Item {
  map.name = decl.name().ok().map(|name| name_range(&name));
  if let Some(attributes) = decl.attributes() {
    report_unsupported_attributes(&attributes, diagnostics);
  }
  let Ok(name_node) = decl.name() else {
    return Item::Unsupported(UnsupportedItem {
      id,
      kind: "bogus items".to_owned(),
    });
  };
  let Ok(ty_node) = decl.ty() else {
    return Item::Unsupported(UnsupportedItem {
      id,
      kind: "bogus items".to_owned(),
    });
  };
  let (generic_params, generic_bounds, generic_ranges) =
    lower_generic_params(decl.type_parameters(), diagnostics);
  map.generic_params = generic_ranges;
  let ty = types.lower_type(&ty_node);
  Item::TypeAlias(TypeAliasItem {
    id,
    name: name_text(&name_node),
    exported: decl.export_token().is_some(),
    generic_params,
    generic_bounds,
    ty,
  })
}

pub(super) fn lower_effect_header(
  decl: &togi_syntax::TogiEffectDeclaration,
  id: ItemId,
  types: &mut TypeBuilder,
  diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Item {
  map.name = decl.name().ok().map(|name| name_range(&name));
  if let Some(attributes) = decl.attributes() {
    report_unsupported_attributes(&attributes, diagnostics);
  }
  let Ok(name_node) = decl.name() else {
    return Item::Unsupported(UnsupportedItem {
      id,
      kind: "bogus items".to_owned(),
    });
  };
  let (generic_params, generic_bounds, generic_ranges) =
    lower_generic_params(decl.type_parameters(), diagnostics);
  map.generic_params = generic_ranges;
  let mut operations = Vec::new();
  // Manual child scan, not the generated list accessor: mutated CST
  // can leave the list slot holding a non-list node, and accessors
  // panic there (the robustness property forbids panics).
  let operation_nodes: Vec<_> = decl
    .syntax()
    .children()
    .find(|child| child.kind() == togi_syntax::TogiSyntaxKind::TOGI_EFFECT_OPERATION_LIST)
    .map_or_else(Vec::new, |list| list.children().collect());
  for operation_node in &operation_nodes {
    let Some(operation) = AnyTogiEffectOperation::cast(operation_node.clone()) else {
      continue;
    };
    let (ctl, name, parameters, return_type, effects) = match &operation {
      AnyTogiEffectOperation::TogiEffectFnOperation(op) => (
        false,
        op.name().ok(),
        op.parameters().ok(),
        op.return_type(),
        op.effects(),
      ),
      AnyTogiEffectOperation::TogiEffectCtlOperation(op) => (
        true,
        op.name().ok(),
        op.parameters().ok(),
        op.return_type(),
        op.effects(),
      ),
    };
    let (params, _) = parameters.map_or_else(
      || (Vec::new(), Vec::new()),
      |parameters| lower_params(&parameters, types),
    );
    let return_type = return_type
      .and_then(|ret| ret.ty().ok())
      .map(|ty| types.lower_type(&ty));
    // ADR-0016: only the native effects may be declared on an
    // operation; anything else is an error at the row term.
    if let Some(row) = &effects {
      for node in row.syntax().descendants() {
        if node.kind() != togi_syntax::TogiSyntaxKind::TOGI_EFFECT {
          continue;
        }
        let Some(term_name) = node.children().find_map(|child| {
          togi_syntax::TogiName::cast(child).and_then(|name| name.value_token().ok())
        }) else {
          continue;
        };
        let term_text = term_name.text_trimmed();
        let has_args = node
          .children()
          .any(|child| child.kind() == togi_syntax::TogiSyntaxKind::TOGI_TYPE_ARGUMENTS);
        if !matches!(term_text, "Async" | "Js") || has_args {
          let range = togi_syntax::TogiEffect::cast(node)
            .map_or_else(|| term_name.text_range(), |term| term.range());
          diagnostics.push(
            Diagnostic::new(
              togi_db::EFFECT_MISMATCH_CODE,
              format!(
                "an operation may declare only the native effects `Async` and `Js`, not `{term_text}`"
              ),
              range,
            )
            .with_hint("declare `with Async` or `with Js` on the operation, or nothing"),
          );
        }
      }
    }
    let effects = effects
      .and_then(|row| row.effects().ok())
      .map_or_else(Vec::new, |term| lower_effect_terms(&term, types));
    operations.push(EffectOperation {
      name: name.map_or_else(String::new, |name| name_text(&name)),
      ctl,
      params,
      return_type,
      effects,
    });
  }
  Item::Effect(EffectItem {
    id,
    name: name_text(&name_node),
    exported: decl.export_token().is_some(),
    generic_params,
    generic_bounds,
    operations,
  })
}

pub(super) fn lower_effect_alias_header(
  decl: &togi_syntax::TogiEffectAliasDeclaration,
  id: ItemId,
  types: &mut TypeBuilder,
  diagnostics: &mut Vec<Diagnostic>,
  map: &mut ItemSourceMap,
) -> Item {
  map.name = decl.name().ok().map(|name| name_range(&name));
  if let Some(attributes) = decl.attributes() {
    report_unsupported_attributes(&attributes, diagnostics);
  }
  let Ok(name_node) = decl.name() else {
    return Item::Unsupported(UnsupportedItem {
      id,
      kind: "bogus items".to_owned(),
    });
  };
  let (generic_params, generic_bounds, generic_ranges) =
    lower_generic_params(decl.type_parameters(), diagnostics);
  map.generic_params = generic_ranges;
  let effects = decl
    .effects()
    .ok()
    .map_or_else(Vec::new, |term| lower_effect_terms(&term, types));
  Item::EffectAlias(EffectAliasItem {
    id,
    name: name_text(&name_node),
    exported: decl.export_token().is_some(),
    generic_params,
    generic_bounds,
    effects,
  })
}
