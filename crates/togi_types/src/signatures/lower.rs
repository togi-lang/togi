use super::{
  BTreeMap,
  CYCLIC_ALIAS_CODE,
  Db,
  DeclKey,
  DeclKind,
  DeclOrigin,
  EffectApp,
  EffectRow,
  EffectVar,
  HirType,
  IssueAt,
  Item,
  ModuleItemTree,
  Package,
  RowTail,
  SourceFile,
  TYPE_MISMATCH_CODE,
  Type,
  TypeAliasItem,
  TypeData,
  TypeField,
  TypeId,
  TypeIssue,
  decl_key_of,
  owner_key,
  resolve_type_path,
  togi_hir,
};

/// Lowers HIR types in one module's context. Generic parameters are the
/// `generics` map (name → rigid [`TypeData::Param`]); expanding an
/// alias swaps in the alias's own map with the call's arguments
/// substituted.
pub struct LowerCtx<'a> {
  db: &'a dyn Db,
  package: Package,
  /// The module whose tree `lower` is reading by default.
  file: SourceFile,
  generics: BTreeMap<String, Type>,
  /// Problems found (cycles), in discovery order.
  pub issues: Vec<TypeIssue>,
  /// Where cycle issues are attributed (the item, or a body annotation).
  root_at: IssueAt,
  pub(super) visited: Vec<DeclKey>,
  depth: usize,
  /// How many aliases are being expanded: a mistake inside an alias is
  /// reported where the alias is declared, not at every use.
  expanding: usize,
  /// Whether a missing type argument list is allowed, for a method
  /// receiver (`fn Pair::swap(self)`).
  pub(super) receiver: bool,
}

impl<'a> LowerCtx<'a> {
  /// A lowering context for `file` (whose tree is `tree`) with the given
  /// generic-parameter map; issues are attributed to the item.
  #[must_use]
  pub fn new(
    db: &'a dyn Db,
    package: Package,
    file: SourceFile,
    _tree: &ModuleItemTree,
    generics: BTreeMap<String, Type>,
  ) -> Self {
    Self {
      db,
      package,
      file,
      generics,
      issues: Vec::new(),
      root_at: IssueAt::Item,
      visited: Vec::new(),
      depth: 0,
      expanding: 0,
      receiver: false,
    }
  }

  /// A lowering context for annotations inside a body; issues are
  /// attributed to the body type at `root`.
  #[must_use]
  pub fn for_body(
    db: &'a dyn Db,
    package: Package,
    file: SourceFile,
    generics: BTreeMap<String, Type>,
    root_at: IssueAt,
  ) -> Self {
    Self {
      db,
      package,
      file,
      generics,
      issues: Vec::new(),
      root_at,
      visited: Vec::new(),
      depth: 0,
      expanding: 0,
      receiver: false,
    }
  }

  /// The generic-parameter map this context lowers with.
  #[must_use]
  pub const fn generics(&self) -> &BTreeMap<String, Type> {
    &self.generics
  }

  /// Lowers the HIR type `id` of `tree` (which belongs to `file`).
  ///
  /// `top_param` is true only for a function parameter's own annotation:
  /// a record there is open, every nested record closed.
  pub fn lower(
    &mut self,
    tree: &ModuleItemTree,
    file: SourceFile,
    id: TypeId,
    top_param: bool,
  ) -> Type {
    if self.depth > 64 {
      return Type::unknown();
    }
    self.depth += 1;
    let result = self.lower_inner(tree, file, id, top_param);
    self.depth -= 1;
    result
  }

  fn lower_inner(
    &mut self,
    tree: &ModuleItemTree,
    file: SourceFile,
    id: TypeId,
    top_param: bool,
  ) -> Type {
    let Some(hir) = tree.types.get(id.index()) else {
      return Type::unknown();
    };
    match hir.clone() {
      HirType::Reference { names, args } => self.lower_reference(tree, file, &names, &args),
      HirType::Tuple(elems) => {
        let lowered: Vec<Type> = elems
          .iter()
          .map(|elem| self.lower(tree, file, *elem, false))
          .collect();
        Type::tuple(lowered)
      },
      HirType::Record(fields) => {
        let lowered = fields
          .iter()
          .map(|field: &TypeField| {
            (
              field.name.clone().unwrap_or_default(),
              self.lower(tree, file, field.ty, false),
            )
          })
          .collect();
        Type::new(TypeData::Record {
          fields: lowered,
          tail: if top_param {
            RowTail::Open
          } else {
            RowTail::Closed
          },
        })
      },
      HirType::Literal(text) => Type::new(TypeData::Literal(text)),
      HirType::Function {
        params,
        ret,
        effects,
      } => {
        let lowered_params: Vec<Type> = params
          .iter()
          .map(|param| self.lower(tree, file, *param, false))
          .collect();
        let lowered_ret = ret.map_or_else(Type::unit, |ret| self.lower(tree, file, ret, false));
        let row = self.lower_effect_row(tree, file, &effects);
        Type::function_with_effects(lowered_params, lowered_ret, row)
      },
      HirType::Union(members) => {
        let lowered: Vec<Type> = members
          .iter()
          .map(|member| self.lower(tree, file, *member, false))
          .collect();
        Type::new(TypeData::Union(lowered))
      },
      HirType::Refined(inner) => self.lower(tree, file, inner, top_param),
      HirType::Unsupported { .. } => Type::unknown(),
    }
  }

  fn lower_reference(
    &mut self,
    tree: &ModuleItemTree,
    file: SourceFile,
    names: &[String],
    args: &[TypeId],
  ) -> Type {
    // A generic parameter of the owning item shadows every other name.
    if names.len() == 1
      && let Some(ty) = self.generics.get(&names[0])
    {
      return ty.clone();
    }
    let mut lowered_args: Vec<Type> = args
      .iter()
      .map(|arg| self.lower(tree, file, *arg, false))
      .collect();
    if let Some(origin) = resolve_type_path(self.db, self.package, tree, file, names) {
      if let Some(params) = self.declared_type_params(origin) {
        self.check_type_args(&names.join("."), &params, &mut lowered_args);
      }
      return match origin.kind {
        DeclKind::Struct | DeclKind::Enum =>
          Type::nominal(decl_key_of(self.db, origin), lowered_args),
        DeclKind::Alias => self.expand_alias(origin, &lowered_args),
        // An effect name in type position is not a type (resolution
        // keeps it in the type namespace for rows); the interim hole.
        DeclKind::Effect | DeclKind::EffectAlias => Type::extern_(),
      };
    }
    if names.len() != 1 {
      // A dotted name that is no togi declaration (`THREE.Mesh`) is a
      // JavaScript-side type: `Extern` for now.
      return Type::extern_();
    }
    // An imported binding used as a type (`import { Hono } from
    // 'hono'`, then `-> Hono`): a bare package whose `@togi`
    // interface declares it a struct/enum gives the nominal type
    // under the package module key; any other imported (JS/npm)
    // binding is the extern class, `Extern` for now — never an
    // unresolved-type error. (Dotted names already returned above;
    // this covers the single-segment case explicitly.)
    if names.len() == 1 {
      for item in &tree.items {
        let Item::Import(import) = item else {
          continue;
        };
        let Some(binding) = import
          .bindings
          .iter()
          .find(|binding| binding.local == names[0])
        else {
          continue;
        };
        if let Some(source) = import.source.as_deref()
          && let Some(module) = crate::pkg_interface::bare_pkg_module_key(source)
          && let Some(decl) = crate::pkg_interface::bare_pkg_type_decl(
            self.db,
            self.package,
            source,
            &binding.imported,
          )
        {
          let (crate::pkg_interface::BarePkgTypeDecl::Struct { generics, .. }
          | crate::pkg_interface::BarePkgTypeDecl::Enum { generics, .. }) = decl;
          self.check_type_args(&names[0], &generics, &mut lowered_args);
          return Type::nominal(DeclKey::new(module, binding.imported.clone()), lowered_args);
        }
        return Type::extern_();
      }
    }
    if let Some(params) = builtin_type_params(&names[0]) {
      let params: Vec<String> = params.iter().map(|param| (*param).to_owned()).collect();
      self.check_type_args(&names[0], &params, &mut lowered_args);
    }
    let arg = |index: usize| {
      lowered_args
        .get(index)
        .cloned()
        .unwrap_or_else(Type::unknown)
    };
    match names[0].as_str() {
      "Number" => Type::number(),
      "Int" => Type::int(),
      "BigInt" => Type::big_int(),
      "Bool" => Type::bool_(),
      "String" => Type::string(),
      "Never" => Type::never(),
      "Unknown" => Type::unknown(),
      "Array" => Type::array(arg(0)),
      // ADR-0024: `JsArray`/`JsMap` are distinct live-reference types,
      // never the value-semantics `Array`/`Map` (no copy on alias).
      "JsArray" => Type::js_array(arg(0)),
      "Map" => Type::map(arg(0), arg(1)),
      "JsMap" => Type::js_map(arg(0), arg(1)),
      "Set" => Type::set(arg(0)),
      "Promise" => Type::promise(arg(0)),
      "Ref" => Type::ref_(arg(0)),
      "Option" => Type::option(arg(0)),
      "Result" => Type::result(arg(0), arg(1)),
      "Jsx" => Type::jsx(),
      // #7: a JavaScript-global class name (`Request`, `URL`, …) with
      // no user declaration above (which would have won) is an extern
      // type, like a dotted or imported JS type.
      _ if togi_hir::is_js_global_type(&names[0]) => Type::extern_(),
      // Any other built-in name without a togi meaning yet.
      _ => Type::extern_(),
    }
  }

  /// The type parameter names of a `struct`, `enum` or alias.
  fn declared_type_params(&self, origin: DeclOrigin) -> Option<Vec<String>> {
    let tree = togi_hir::module_item_tree(self.db, origin.file);
    match origin.item.get(&tree)? {
      Item::Struct(item) => Some(item.generic_params.clone()),
      Item::Enum(item) => Some(item.generic_params.clone()),
      Item::TypeAlias(item) => Some(item.generic_params.clone()),
      _ => None,
    }
  }

  /// Reports a type written with the wrong number of type arguments and
  /// makes the count right, with `Extern` for a missing one so that it
  /// causes no second error.
  fn check_type_args(&mut self, name: &str, params: &[String], args: &mut Vec<Type>) {
    if args.len() == params.len() || self.receiver && args.is_empty() {
      return;
    }
    if self.expanding == 0 {
      let written = if params.is_empty() {
        name.to_owned()
      } else {
        format!("{name}<{}>", params.join(", "))
      };
      self.issues.push(TypeIssue::new(
        TYPE_MISMATCH_CODE,
        format!(
          "`{name}` takes {} type argument{}, found {}; write `{written}`",
          params.len(),
          if params.len() == 1 { "" } else { "s" },
          args.len()
        ),
        self.root_at,
      ));
    }
    args.resize(params.len(), Type::extern_());
  }

  /// Lowers an effect row as written (`with …` terms, in `tree`'s
  /// arena): aliases expand where used, a lowercase term is the rigid
  /// effect parameter of that name in the current generic map (or an
  /// undeclared one, which resolution already reported), and the
  /// natives `Async`/`Js` are always in scope.
  pub fn lower_effect_row(
    &mut self,
    tree: &ModuleItemTree,
    file: SourceFile,
    terms: &[togi_hir::EffectTermHir],
  ) -> EffectRow {
    let mut row = EffectRow::empty();
    for term in terms {
      let lowered = self.lower_effect_term(tree, file, term);
      for app in lowered.effects {
        if !row.effects.contains(&app) {
          row.effects.push(app);
        }
      }
      for var in lowered.vars {
        if !row.vars.contains(&var) {
          row.vars.push(var);
        }
      }
    }
    row
  }

  fn lower_effect_term(
    &mut self,
    tree: &ModuleItemTree,
    file: SourceFile,
    term: &togi_hir::EffectTermHir,
  ) -> EffectRow {
    let name = term.name.as_str();
    if name
      .chars()
      .next()
      .is_some_and(|first| first.is_lowercase() || first == '_')
    {
      let var = match self.generics.get(name).map(|ty| ty.data().clone()) {
        Some(TypeData::Param { owner, index, .. }) => EffectVar::Param {
          owner,
          index,
          name: name.to_owned(),
        },
        _ => EffectVar::Param {
          owner: owner_key(file.path(self.db), ""),
          index: 0,
          name: name.to_owned(),
        },
      };
      return EffectRow {
        effects: Vec::new(),
        vars: vec![var],
      };
    }
    let args: Vec<Type> = term
      .args
      .iter()
      .map(|arg| self.lower(tree, file, *arg, false))
      .collect();
    let args_ref = &args;
    let app = |decl: DeclKey, display: String| EffectRow {
      effects: vec![EffectApp {
        decl,
        name: display,
        args: args_ref.clone(),
      }],
      vars: Vec::new(),
    };
    match resolve_type_path(self.db, self.package, tree, file, &[name.to_owned()]) {
      Some(origin) if origin.kind == DeclKind::EffectAlias =>
        self.expand_effect_alias(origin, &args),
      Some(origin) => {
        let decl = decl_key_of(self.db, origin);
        let display = decl.name.clone();
        app(decl, display)
      },
      // The natives and the `std` prelude effects (ADR-0016/0030;
      // the name list mirrors `STD_EFFECTS` in `togi_hir` resolution)
      // are always in scope and declared by no module.
      None
        if name == "Async"
          || name == "Js"
          || matches!(name, "Clock" | "Console" | "Net" | "Random" | "Task") =>
        app(DeclKey::core(name), name.to_owned()),
      None => app(
        DeclKey::new(file.path(self.db).to_owned(), name),
        name.to_owned(),
      ),
    }
  }

  /// Expands an effect alias (`effect App = Async + Log`) at a use
  /// site, substituting the alias's generic parameters.
  fn expand_effect_alias(&mut self, origin: DeclOrigin, args: &[Type]) -> EffectRow {
    let key = decl_key_of(self.db, origin);
    if self.visited.contains(&key) {
      self.issues.push(TypeIssue::new(
        CYCLIC_ALIAS_CODE,
        format!("cyclic effect alias `{}`", key.name),
        self.root_at,
      ));
      return EffectRow::empty();
    }
    let tree = togi_hir::module_item_tree(self.db, origin.file);
    let Some(Item::EffectAlias(alias_item)) = origin.item.get(&tree) else {
      return EffectRow::empty();
    };
    let alias_item = alias_item.clone();
    let mut generics: BTreeMap<String, Type> = BTreeMap::new();
    for (index, name) in alias_item.generic_params.iter().enumerate() {
      generics.insert(
        name.clone(),
        args.get(index).cloned().unwrap_or_else(Type::unknown),
      );
    }
    let saved = std::mem::replace(&mut self.generics, generics);
    let saved_file = self.file;
    self.file = origin.file;
    self.visited.push(key);
    let lowered = self.lower_effect_row(&tree, origin.file, &alias_item.effects);
    self.visited.pop();
    self.file = saved_file;
    self.generics = saved;
    lowered
  }

  fn expand_alias(&mut self, origin: DeclOrigin, args: &[Type]) -> Type {
    let key = decl_key_of(self.db, origin);
    if self.visited.contains(&key) {
      self.issues.push(TypeIssue::new(
        CYCLIC_ALIAS_CODE,
        format!("cyclic type alias `{}`", key.name),
        self.root_at,
      ));
      return Type::unknown();
    }
    let tree = togi_hir::module_item_tree(self.db, origin.file);
    let Some(Item::TypeAlias(alias_item)) = origin.item.get(&tree) else {
      return Type::unknown();
    };
    let alias_item: &TypeAliasItem = alias_item;
    let mut generics: BTreeMap<String, Type> = BTreeMap::new();
    for (index, name) in alias_item.generic_params.iter().enumerate() {
      generics.insert(
        name.clone(),
        args.get(index).cloned().unwrap_or_else(Type::unknown),
      );
    }
    let saved = std::mem::replace(&mut self.generics, generics);
    let saved_file = self.file;
    self.file = origin.file;
    self.visited.push(key);
    self.expanding += 1;
    let lowered = self.lower(&tree, origin.file, alias_item.ty, false);
    self.expanding -= 1;
    self.visited.pop();
    self.file = saved_file;
    self.generics = saved;
    lowered
  }
}

/// The type parameters of a built-in type, or `None` for a name that is
/// not one (a JavaScript class has no known parameters).
fn builtin_type_params(name: &str) -> Option<&'static [&'static str]> {
  Some(match name {
    "Number" | "Int" | "BigInt" | "Bool" | "String" | "Never" | "Unknown" | "Jsx" => &[],
    "Array" | "JsArray" | "Set" | "Promise" | "Ref" | "Option" => &["T"],
    "Map" | "JsMap" => &["K", "V"],
    "Result" => &["T", "E"],
    _ => return None,
  })
}
