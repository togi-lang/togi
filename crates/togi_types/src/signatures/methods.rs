use super::{
  BTreeMap,
  Db,
  DeclOrigin,
  FnSignature,
  Item,
  ItemId,
  Package,
  SourceFile,
  Type,
  decl_key_of,
  generic_map,
  item_signature,
  local_decl,
  resolve_type_path,
  togi_hir,
};

/// The `fn` item's generic map for annotations inside its body: written
/// generic names map to rigid parameters owned by the item signature.
///
/// For a method, the receiver type's parameters are in scope too
/// (owned by the type declaration). A method generic reusing a
/// receiver type parameter's name is rejected in `item_signature`
/// (and dropped from `generic_params`), so it never shadows here.
#[must_use]
pub fn body_generics(signature: &FnSignature) -> BTreeMap<String, Type> {
  let mut generics = generic_map(&signature.type_owner, &signature.type_generic_params);
  generics.extend(generic_map(&signature.owner, &signature.generic_params));
  generics
}

/// One method declared on a nominal type, with its lowered signature.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodDecl {
  /// The module declaring the type (and the method).
  pub file: SourceFile,
  /// The method item in that module.
  pub item: ItemId,
  /// The method's lowered signature.
  pub signature: FnSignature,
  /// Whether a caller in another module may use it (the method is
  /// exported, or its type is).
  pub exported: bool,
  /// The bare specifier of the package declaring the method when it
  /// comes from a bare package's `@togi` interface (no source item:
  /// `file`/`item` then carry no meaning and the signature is
  /// complete); `None` for a method declared in this package.
  pub bare_specifier: Option<String>,
}

/// Every method declared on the type `origin` names, in declaration
/// order. Methods live in the module that declares the type, so the
/// scan is over that module's tree.
#[must_use]
pub fn methods_of_decl(db: &dyn Db, package: Package, origin: DeclOrigin) -> Vec<MethodDecl> {
  let tree = togi_hir::module_item_tree(db, origin.file);
  let declared = decl_key_of(db, origin).name;
  let mut out = Vec::new();
  for item in &tree.items {
    let Item::Function(fn_item) = item else {
      continue;
    };
    let Some(receiver) = &fn_item.receiver else {
      continue;
    };
    if receiver.base_name() != declared {
      continue;
    }
    // The receiver must name this very declaration in its module.
    if local_decl(tree, origin.file, &declared).is_none_or(|local| local.item != origin.item) {
      continue;
    }
    out.push(MethodDecl {
      file: origin.file,
      item: fn_item.id,
      signature: item_signature(db, package, origin.file, fn_item.id).clone(),
      exported: fn_item.is_exported_value(tree),
      bare_specifier: None,
    });
  }
  out
}

/// The methods of `origin` usable from `from_file`: every method from
/// the same module, and exported ones (or methods of an exported
/// type) from elsewhere.
#[must_use]
pub fn visible_methods_of_decl(
  db: &dyn Db,
  package: Package,
  origin: DeclOrigin,
  from_file: SourceFile,
) -> Vec<MethodDecl> {
  methods_of_decl(db, package, origin)
    .into_iter()
    .filter(|method| method.file == from_file || method.exported)
    .collect()
}

/// The declaring item of a struct/enum by local name in `file` (through
/// imports and namespaces): the origin a constructor in `file` refers
/// to. `segments` is the type path (`["Shape"]`, `["shapes", "Shape"]`).
#[must_use]
pub fn resolve_decl_for_path(
  db: &dyn Db,
  package: Package,
  file: SourceFile,
  segments: &[String],
) -> Option<DeclOrigin> {
  let tree = togi_hir::module_item_tree(db, file);
  resolve_type_path(db, package, tree, file, segments)
}
