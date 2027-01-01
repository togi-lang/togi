use super::{
  BTreeSet,
  Db,
  ImportBindingKind,
  Item,
  ModuleItemTree,
  Package,
  SourceFile,
  export_origin,
  module_item_tree,
  target_module,
};

/// What kind of binding a name holds, for constructor classification:
/// a plain value binding shadows any constructor of the same name,
/// while an imported struct/enum name is the constructor itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum BindingKind {
  /// A `let`, parameter, `fn` or ordinary import: a plain value.
  Value,
  /// An imported struct name: the struct constructor.
  ImportStruct,
  /// An imported enum name: usable qualified, or for bare variants.
  ImportEnum,
  /// A namespace import: a plain value, and a member namespace.
  ImportNamespace,
}

/// One effect whose operations are usable in a module, under a local
/// name (its own, or an import alias).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct EffectEntry {
  /// The name the effect is usable under here.
  pub(super) local_name: String,
  /// The declaring module.
  pub(super) file: SourceFile,
  /// The [`crate::Item::Effect`] item's index in that module.
  pub(super) item: u32,
  /// The effect's declared name.
  pub(super) effect: String,
  /// Whether the declaring effect is exported.
  pub(super) exported: bool,
  /// Operations as `(name, ctl)` pairs, in declaration order.
  pub(super) operations: Vec<(String, bool)>,
  /// Whether this is a compiler-declared `std` effect (ADR-0016/0030:
  /// `Clock`, `Console`, `Net`, `Random`, `Task`), which lives in no
  /// module: its operations target the pseudo-module `core`, like the
  /// natives, and a user effect of the same name shadows it.
  pub(super) prelude: bool,
}

impl EffectEntry {
  /// The [`crate::OperationTarget`] for `operation` of this effect.
  pub(super) fn target(
    &self,
    operation: &str,
    ctl: bool,
    module_db: &dyn Db,
  ) -> crate::OperationTarget {
    crate::OperationTarget {
      effect: self.effect.clone(),
      operation: operation.to_owned(),
      // A `std` prelude effect is declared by no module (its item
      // index is meaningless); it targets `core`, like the natives,
      // and the type checker gives its operations fixed signatures.
      module: if self.prelude {
        "core".to_owned()
      } else {
        self.file.path(module_db).to_owned()
      },
      item: self.item,
      exported: self.exported || self.prelude,
      ctl,
    }
  }
}

/// The effects in scope for one module: its own declarations and the
/// effects its imports bring in (traced to their origins).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct EffectEnv {
  pub(super) entries: Vec<EffectEntry>,
  /// Import bindings that name an operation directly (`import { log }`):
  /// `(local name, effect entry, operation, ctl)`.
  pub(super) imported_operations: Vec<(String, EffectEntry, String, bool)>,
}

impl EffectEnv {
  /// Every effect in scope providing operation `op`, deduplicated by
  /// declaring item (the same effect under two local names is one).
  pub(super) fn candidates(&self, op: &str) -> Vec<EffectEntry> {
    let mut out: Vec<EffectEntry> = Vec::new();
    for entry in &self.entries {
      if entry.operations.iter().any(|(name, _)| name == op)
        && !out
          .iter()
          .any(|seen| seen.file == entry.file && seen.item == entry.item)
      {
        out.push(entry.clone());
      }
    }
    out
  }

  /// The effect usable under `name`, if any.
  pub(super) fn by_local_name(&self, name: &str) -> Option<&EffectEntry> {
    self.entries.iter().find(|entry| entry.local_name == name)
  }
}

/// The effect entry for the `EffectItem` at `item` in `file`, usable
/// under `local_name`.
pub(super) fn effect_entry_for(
  file: SourceFile,
  item: &crate::EffectItem,
  local_name: &str,
) -> EffectEntry {
  EffectEntry {
    local_name: local_name.to_owned(),
    file,
    item: u32::try_from(item.id.index()).unwrap_or(u32::MAX),
    effect: item.name.clone(),
    exported: item.exported,
    operations: item
      .operations
      .iter()
      .map(|op| (op.name.clone(), op.ctl))
      .collect(),
    prelude: false,
  }
}

/// The `std` effect declarations.
///
/// Each entry has an effect name and its `fn` operations, in declaration
/// order. `Clock`, `Console`, `Random` and `Net` are ordinary `fn` effects
/// that `std` declares (ADR-0016). ADR-0030 adds `Task`.
///
/// They are always in scope, like the natives `Async` and `Js`, and bind to
/// the JavaScript implementations that the program entry (or `sumu test`)
/// supplies under the effect's name. A module that declares or imports an
/// effect of the same name shadows the entry here. The operation signatures
/// live with the type checker (`std_operation_type` in `togi_types`); keep
/// the names in step.
pub const STD_EFFECTS: &[(&str, &[&str])] = &[
  ("Clock", &["now"]),
  ("Console", &["error", "log", "warn"]),
  ("Net", &["fetch"]),
  ("Random", &["randomInt"]),
  ("Task", &["all", "allMap", "race", "sleep", "spawn"]),
];

/// The effect declaration `module` exports as `exported` (an effect
/// name, or one of its operation names), traced to its origin.
pub(super) fn effect_origin_decl(
  db: &dyn Db,
  package: Package,
  module: SourceFile,
  exported: &str,
) -> Option<EffectEntry> {
  let (origin_file, origin_name) =
    export_origin(db, package, module, exported, &mut BTreeSet::new())?;
  let tree = module_item_tree(db, origin_file);
  for item in &tree.items {
    if let Item::Effect(item) = item
      && (item.name == origin_name || item.operations.iter().any(|op| op.name == origin_name))
    {
      let entry = effect_entry_for(origin_file, item, exported);
      return Some(entry);
    }
  }
  None
}

/// The effects in scope in `file`: local declarations plus imported
/// effects traced to their origins.
pub(super) fn effect_env(
  db: &dyn Db,
  package: Package,
  tree: &ModuleItemTree,
  file: SourceFile,
) -> EffectEnv {
  let mut env = EffectEnv::default();
  for item in &tree.items {
    if let Item::Effect(item) = item {
      env.entries.push(effect_entry_for(file, item, &item.name));
    }
  }
  let from_path = file.path(db);
  for item in &tree.items {
    let Item::Import(import) = item else {
      continue;
    };
    let Some(source) = import.source.as_deref() else {
      continue;
    };
    let Some(target) = target_module(db, package, from_path, source) else {
      continue;
    };
    for binding in &import.bindings {
      if binding.kind == ImportBindingKind::Namespace {
        continue;
      }
      if let Some(mut entry) = effect_origin_decl(db, package, target, &binding.imported) {
        entry.local_name.clone_from(&binding.local);
        if let Some((_, ctl)) = entry
          .operations
          .iter()
          .find(|(op, _)| op == &binding.imported)
        {
          let ctl = *ctl;
          env.imported_operations.push((
            binding.local.clone(),
            entry.clone(),
            binding.imported.clone(),
            ctl,
          ));
        }
        env.entries.push(entry);
      }
    }
  }
  // The `std` prelude effects (see [`STD_EFFECTS`]), suppressed per
  // name by a local declaration or import of the same name, so a
  // module's own `effect Random` (say) replaces the `std` one whole.
  for (index, (name, operations)) in STD_EFFECTS.iter().enumerate() {
    if env.entries.iter().any(|entry| entry.local_name == *name) {
      continue;
    }
    env.entries.push(EffectEntry {
      local_name: (*name).to_owned(),
      file,
      item: u32::try_from(index).unwrap_or(u32::MAX),
      effect: (*name).to_owned(),
      exported: true,
      operations: operations
        .iter()
        .map(|operation| ((*operation).to_owned(), false))
        .collect(),
      prelude: true,
    });
  }
  env
}
