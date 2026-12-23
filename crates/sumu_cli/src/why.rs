//! The `sumu why` subcommand: why a function performs an effect.

use std::{
  collections::BTreeSet,
  fmt::Write as _,
  path::{Path, PathBuf},
  process::ExitCode,
};

use clap::Args;
use serde::Serialize;
use togi_cli::{
  json::{JsonRange, line_column},
  lockfile::verify_lockfile,
  workspace::{LoadedPackage, load_package_dir, single_package},
};
use togi_db::{MISSING_EFFECTS_CODE, SourceFile, UNHANDLED_EFFECT_CODE};
use togi_hir::{Item, ItemId, STD_EFFECTS};
use togi_syntax::escape_terminal_controls as escape;
use togi_types::{
  DEFAULT_MAX_CHAINS,
  EffectExplanation,
  EffectRow,
  EffectStep,
  FnSignature,
  ty::{Type, TypeData},
};

/// The effects the language defines outside `std` and every module.
const NATIVE_EFFECTS: [&str; 2] = ["Async", "Js"];

/// The lowest Jaro-Winkler similarity of a suggested function name.
const SIMILARITY_THRESHOLD: f64 = 0.8;

/// The largest number of functions listed for an unknown symbol.
const MAX_SUGGESTIONS: usize = 10;

/// Explain why a function performs an effect.
#[derive(Args)]
pub struct WhyArgs {
  /// File or package directory that holds the function
  pub path: PathBuf,
  /// Function to explain: `name` or `Type::method`, optionally as
  /// `<file>#<symbol>`
  pub symbol: String,
  /// Explain this effect only
  #[arg(long)]
  pub effect: Option<String>,
  /// Print one chain for each distinct origin
  #[arg(long)]
  pub all: bool,
  /// Print the explanation as a JSON object on stdout
  #[arg(long)]
  pub json: bool,
}

/// One function or method of a loaded module.
#[derive(Clone)]
struct Function {
  file: SourceFile,
  /// The package-relative path of `file`.
  rel: String,
  item: ItemId,
  /// `name`, or `Type::name` with the receiver as written.
  symbol: String,
  /// The name without a receiver.
  name: String,
  is_method: bool,
  /// The byte offset of the name.
  offset: u32,
}

/// The JSON output, in wire field order.
#[derive(Serialize)]
struct Report<'a> {
  symbol: &'a str,
  file: &'a str,
  line: Option<usize>,
  column: Option<usize>,
  effects: Vec<ReportEffect<'a>>,
}

#[derive(Serialize)]
struct ReportEffect<'a> {
  effect: &'a str,
  truncated: bool,
  chains: Vec<Vec<ReportStep<'a>>>,
}

#[derive(Serialize)]
struct ReportStep<'a> {
  file: &'a str,
  line: Option<usize>,
  column: Option<usize>,
  range: JsonRange,
  kind: &'static str,
  target: &'a str,
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "clap dispatch consumes the parsed args"
)]
pub fn why_command(args: WhyArgs) -> ExitCode {
  match why(&args) {
    Ok(()) => ExitCode::SUCCESS,
    Err(code) => code,
  }
}

fn why(args: &WhyArgs) -> Result<(), ExitCode> {
  let (loaded, entry) = if args.path.is_dir() {
    (load_package_dir(&args.path, "explain")?, None)
  } else {
    let (loaded, entry) = single_package(&args.path)?;
    (loaded, Some(entry.rel))
  };
  verify_lockfile(&loaded.db, loaded.package, &loaded.file_ids)?;
  let function = find_function(&loaded, entry.as_deref(), &args.symbol)?;

  // An import can rename an effect, but chains carry the declared name.
  let imported = args
    .effect
    .as_deref()
    .and_then(|name| declared_name(&loaded, function.file, name));
  let filter = imported.as_deref().or(args.effect.as_deref());
  let explanations = togi_types::explain_effect(
    &loaded.db,
    loaded.package,
    function.file,
    function.item,
    filter,
    args.all,
  );
  // The signature matters only when there is nothing to explain.
  let signature = explanations
    .is_empty()
    .then(|| togi_types::item_signature(&loaded.db, loaded.package, function.file, function.item));
  if let Some(signature) = &signature
    && let Some(effect) = &args.effect
    && imported.is_none()
    && !is_known_effect(&loaded, signature, effect)
  {
    eprintln!("error: unknown effect `{}`", escape(effect));
    return Err(ExitCode::from(2));
  }
  let declared = signature.and_then(|signature| signature.effects);
  for module in with_imports(&loaded, function.file) {
    if has_errors(&loaded, module) {
      note_errors(module.path(&loaded.db));
    }
  }

  if args.json {
    print_json(&loaded, &function, &explanations)?;
  } else if explanations.is_empty() {
    let line = nothing_to_explain(
      &function.symbol,
      args.effect.as_deref().zip(filter),
      declared.as_ref(),
    );
    println!("{}", escape(&line));
  } else {
    print!("{}", render(&loaded, &function, &explanations));
  }
  Ok(())
}

/// Every function and method of the loaded modules.
fn functions(loaded: &LoadedPackage) -> Vec<Function> {
  let mut functions = Vec::new();
  for (disk, &file) in loaded.files.iter().zip(&loaded.file_ids) {
    let with = togi_hir::module_item_tree_with_source_map(&loaded.db, file);
    for item in &with.tree.items {
      let Item::Function(function) = item else {
        continue;
      };
      let symbol = function.receiver.as_ref().map_or_else(
        || function.name.clone(),
        |receiver| format!("{}::{}", receiver.names.join("::"), function.name),
      );
      let map = with.source_map.item(function.id);
      functions.push(Function {
        file,
        rel: disk.rel.clone(),
        item: function.id,
        symbol,
        name: function.name.clone(),
        is_method: function.receiver.is_some(),
        offset: u32::from(map.name.unwrap_or(map.range).start()),
      });
    }
  }
  functions.sort_by(|a, b| (&a.rel, a.offset).cmp(&(&b.rel, b.offset)));
  functions
}

/// The one function `query` (`[<file>#]<symbol>`) names. `entry` is the
/// path of the entry module when the input is a file.
///
/// Problems are reported on stderr.
fn find_function(
  loaded: &LoadedPackage,
  entry: Option<&str>,
  query: &str,
) -> Result<Function, ExitCode> {
  let all = functions(loaded);
  // A file name can contain `#`, but a symbol cannot.
  let (prefix, symbol) = query
    .rsplit_once('#')
    .map_or((None, query), |(prefix, symbol)| (Some(prefix), symbol));
  if symbol.is_empty() || prefix == Some("") {
    eprintln!(
      "error: `{}` is not a query; expected `<symbol>` or `<file>#<symbol>`",
      escape(query)
    );
    return Err(ExitCode::from(2));
  }

  let scope: Vec<&Function> = match prefix {
    None => all.iter().collect(),
    Some(prefix) => {
      let rel = find_module(loaded, prefix)?;
      all.iter().filter(|function| function.rel == rel).collect()
    },
  };

  // Without a file prefix, the entry module has priority.
  let in_entry = entry
    .filter(|_| prefix.is_none())
    .map_or_else(Vec::new, |entry| {
      let functions = scope
        .iter()
        .copied()
        .filter(|function| function.rel == entry);
      matching(functions, symbol)
    });
  let found = if in_entry.is_empty() {
    matching(scope.iter().copied(), symbol)
  } else {
    in_entry
  };

  match found.as_slice() {
    [function] => Ok((*function).clone()),
    [] => {
      eprintln!("error: no function `{}`", escape(symbol));
      report_suggestions(loaded, &scope, symbol);
      // A syntax error can hide the declaration that was asked for.
      if let Some(index) = loaded
        .file_ids
        .iter()
        .position(|&file| has_errors(loaded, file))
      {
        note_errors(&loaded.files[index].rel);
      }
      Err(ExitCode::from(2))
    },
    _ => {
      eprintln!(
        "error: `{}` matches more than one function:",
        escape(symbol)
      );
      for function in found {
        eprintln!("  {}", candidate(loaded, function));
      }
      Err(ExitCode::from(2))
    },
  }
}

/// The functions named exactly `symbol`, else the methods whose bare
/// name is `symbol`.
fn matching<'a>(
  functions: impl Iterator<Item = &'a Function> + Clone,
  symbol: &str,
) -> Vec<&'a Function> {
  let exact: Vec<&Function> = functions
    .clone()
    .filter(|function| function.symbol == symbol)
    .collect();
  if !exact.is_empty() {
    return exact;
  }
  functions
    .filter(|function| function.is_method && function.name == symbol)
    .collect()
}

/// The package-relative path of the loaded module that `prefix` names.
fn find_module<'a>(loaded: &'a LoadedPackage, prefix: &str) -> Result<&'a str, ExitCode> {
  let by_path = |path: &str| {
    loaded
      .files
      .iter()
      .find(|disk| disk.rel == path)
      .map(|disk| disk.rel.as_str())
  };
  let trimmed = prefix.strip_prefix("./").unwrap_or(prefix);
  let trimmed = trimmed.strip_prefix("src/").unwrap_or(trimmed);
  let by_disk = || {
    let target = std::fs::canonicalize(prefix).ok()?;
    let root = Path::new(loaded.package.root(&loaded.db));
    loaded
      .files
      .iter()
      .find(|disk| std::fs::canonicalize(root.join(&disk.rel)).is_ok_and(|path| path == target))
      .map(|disk| disk.rel.as_str())
  };
  by_path(prefix)
    .or_else(|| by_path(trimmed))
    .or_else(by_disk)
    .ok_or_else(|| {
      eprintln!(
        "error: no loaded file matches `{}`; the loaded files are:",
        escape(prefix)
      );
      for disk in &loaded.files {
        eprintln!("  {}", escape(&disk.rel));
      }
      ExitCode::from(2)
    })
}

/// Lists the functions of `scope` with a name similar to `symbol`, or
/// else the first available functions.
fn report_suggestions(loaded: &LoadedPackage, scope: &[&Function], symbol: &str) {
  let mut similar: Vec<(f64, &Function)> = scope
    .iter()
    .map(|&function| {
      let similarity = strsim::jaro_winkler(symbol, &function.symbol)
        .max(strsim::jaro_winkler(symbol, &function.name));
      (similarity, function)
    })
    .filter(|(similarity, _)| *similarity >= SIMILARITY_THRESHOLD)
    .collect();
  // The sort is stable, so equal scores keep the order of `scope`.
  similar.sort_by(|a, b| b.0.total_cmp(&a.0));
  let listed: Vec<&Function> = if similar.is_empty() {
    scope.to_vec()
  } else {
    similar.into_iter().map(|(_, function)| function).collect()
  };
  if listed.is_empty() {
    eprintln!("there are no functions to explain");
    return;
  }
  eprintln!("candidates:");
  for function in listed.iter().take(MAX_SUGGESTIONS) {
    eprintln!("  {}", candidate(loaded, function));
  }
  if listed.len() > MAX_SUGGESTIONS {
    eprintln!("  and {} more", listed.len() - MAX_SUGGESTIONS);
  }
}

/// `<file>#<symbol>` with the position of the name.
fn candidate(loaded: &LoadedPackage, function: &Function) -> String {
  format!(
    "{}#{} ({})",
    escape(&function.rel),
    escape(&function.symbol),
    location(loaded, &function.rel, function.offset)
  )
}

/// The 1-based line and column of `offset` in the module at `rel`, when
/// its source is loaded.
fn position(loaded: &LoadedPackage, rel: &str, offset: u32) -> Option<(usize, usize)> {
  loaded
    .files
    .iter()
    .find(|disk| disk.rel == rel)
    .map(|disk| line_column(&disk.text, offset))
}

/// `file:line:column`, or `file` when the source is not loaded, for text
/// output.
fn location(loaded: &LoadedPackage, rel: &str, offset: u32) -> String {
  let file = escape(rel);
  match position(loaded, rel, offset) {
    Some((line, column)) => format!("{file}:{line}:{column}"),
    None => file,
  }
}

/// The declared name of the effect that `module` declares or imports as
/// `name`.
fn declared_name(loaded: &LoadedPackage, module: SourceFile, name: &str) -> Option<String> {
  let tree = togi_hir::module_item_tree(&loaded.db, module);
  if let Some(origin) =
    togi_types::resolve_effect_origin(&loaded.db, loaded.package, &tree, module, name)
  {
    let tree = togi_hir::module_item_tree(&loaded.db, origin.file);
    return match origin.item.get(&tree) {
      Some(Item::Effect(effect)) => Some(effect.name.clone()),
      _ => None,
    };
  }
  // That lookup does not follow imports from packages.
  tree.items.iter().find_map(|item| {
    let Item::Import(import) = item else {
      return None;
    };
    let binding = import
      .bindings
      .iter()
      .find(|binding| binding.local == name)?;
    let dts =
      togi_types::bare_pkg_resolved_dts(&loaded.db, loaded.package, import.source.as_ref()?)?;
    let interface = togi_dts::parse_togi_dts_interface(&std::fs::read_to_string(dts).ok()?)?;
    interface
      .items
      .iter()
      .any(|item| {
        matches!(item, togi_dts::TogiDtsItem::Effect { .. })
          && item.name() == Some(binding.imported.as_str())
      })
      .then(|| binding.imported.clone())
  })
}

/// Whether `name` is a native or `std` effect, an effect declared in a
/// loaded module, or a term or parameter of the function's `signature`.
/// Performed effects have explanations and need no check.
fn is_known_effect(loaded: &LoadedPackage, signature: &FnSignature, name: &str) -> bool {
  NATIVE_EFFECTS.contains(&name)
    || STD_EFFECTS.iter().any(|(effect, _)| *effect == name)
    || signature
      .effects
      .as_ref()
      .is_some_and(|row| row_names(row, name))
    || signature
      .params
      .iter()
      .filter_map(|param| param.ty.as_ref())
      .chain(signature.return_type.as_ref())
      .any(|ty| type_names(ty, name))
    || loaded.file_ids.iter().any(|&file| {
      togi_hir::module_item_tree(&loaded.db, file)
        .items
        .iter()
        .any(|item| matches!(item, Item::Effect(effect) if effect.name == name))
    })
}

/// Whether `row` holds the effect or effect parameter `name`.
fn row_names(row: &EffectRow, name: &str) -> bool {
  row.effects.iter().any(|app| app.name == name)
    || row.vars.iter().any(|var| var.param_name() == Some(name))
}

/// Whether a function type inside `ty` names `name` in its effect row.
fn type_names(ty: &Type, name: &str) -> bool {
  let any = |types: &[Type]| types.iter().any(|ty| type_names(ty, name));
  match ty.data() {
    TypeData::Function {
      params,
      ret,
      effects,
    } => row_names(effects, name) || any(params) || type_names(ret, name),
    TypeData::Record { fields, .. } => fields.iter().any(|(_, ty)| type_names(ty, name)),
    TypeData::Tuple(types) | TypeData::Union(types) | TypeData::Nominal { args: types, .. } =>
      any(types),
    TypeData::Array(ty) | TypeData::Set(ty) | TypeData::Promise(ty) => type_names(ty, name),
    TypeData::Map(key, value) => type_names(key, name) || type_names(value, name),
    _ => false,
  }
}

/// The line printed when there is no chain to show. `effect` is the name
/// as written in the query, then the declared name.
fn nothing_to_explain(
  symbol: &str,
  effect: Option<(&str, &str)>,
  declared: Option<&EffectRow>,
) -> String {
  match effect {
    Some((effect, name)) if declared.is_some_and(|row| row_names(row, name)) => format!(
      "{symbol} does not perform {effect} (declared via `with {effect}`, body does not perform it)"
    ),
    Some((effect, _)) => format!("{symbol} does not perform {effect}"),
    None => declared
      .filter(|row| !row.effects.is_empty() || !row.vars.is_empty())
      .map_or_else(
        || format!("{symbol} performs no effects"),
        |row| {
          format!(
            "{symbol} performs no effects (declared via `with {}`, body performs none)",
            row.display()
          )
        },
      ),
  }
}

/// The module `file`, then every module of the package that it imports or
/// re-exports from, directly or through other modules.
fn with_imports(loaded: &LoadedPackage, file: SourceFile) -> Vec<SourceFile> {
  let mut modules = vec![file];
  let mut visited = BTreeSet::from([file.path(&loaded.db)]);
  let mut next = 0;
  while let Some(&module) = modules.get(next) {
    next += 1;
    for item in &togi_hir::module_item_tree(&loaded.db, module).items {
      let source = match item {
        Item::Import(import) => import.source.as_deref(),
        Item::ExportNamed(export) => export.source.as_deref(),
        Item::ExportAll(export) => export.source.as_deref(),
        _ => None,
      };
      let target = source
        .and_then(|source| togi_hir::resolve_togi_specifier(module.path(&loaded.db), source))
        .and_then(|path| togi_db::package_file(&loaded.db, loaded.package, path));
      if let Some(target) = target
        && visited.insert(target.path(&loaded.db))
      {
        modules.push(target);
      }
    }
  }
  modules
}

/// Whether the module `file` has errors that can change its effects.
fn has_errors(loaded: &LoadedPackage, file: SourceFile) -> bool {
  togi_types::module_diagnostics(&loaded.db, loaded.package, file)
    .iter()
    .any(|diagnostic| {
      !diagnostic.is_warning()
        && diagnostic.code() != MISSING_EFFECTS_CODE
        && diagnostic.code() != UNHANDLED_EFFECT_CODE
    })
}

fn note_errors(rel: &str) {
  eprintln!(
    "note: {} has errors, so this result can be incomplete; `sumu check` shows the errors",
    escape(rel)
  );
}

/// The text output for a function with at least one explanation.
fn render(
  loaded: &LoadedPackage,
  function: &Function,
  explanations: &[EffectExplanation],
) -> String {
  let header = location(loaded, &function.rel, function.offset);
  let blocks: Vec<String> = explanations
    .iter()
    .map(|explanation| {
      let effect = &escape(&explanation.effect);
      let chains: Vec<String> = explanation
        .chains
        .iter()
        .map(|chain| render_chain(loaded, effect, chain))
        .collect();
      let mut block = format!(
        "{} ({header}) performs {effect}:\n{}",
        escape(&function.symbol),
        chains.join("\n")
      );
      if explanation.truncated {
        let _ = writeln!(block, "  output is limited to {DEFAULT_MAX_CHAINS} chains");
      }
      block
    })
    .collect();
  blocks.join("\n")
}

/// The numbered lines of one chain, with aligned labels.
fn render_chain(loaded: &LoadedPackage, effect: &str, chain: &[EffectStep]) -> String {
  let positions: Vec<String> = chain
    .iter()
    .map(|step| location(loaded, &step.file, u32::from(step.range.start())))
    .collect();
  let width = positions
    .iter()
    .map(|position| position.chars().count())
    .max()
    .unwrap_or_default();
  let digits = chain.len().to_string().len();
  let mut lines = String::new();
  for (index, (step, position)) in chain.iter().zip(positions).enumerate() {
    let number = index + 1;
    let _ = write!(
      lines,
      "  {number:>digits$}. {position:<width$}  {}",
      escape(&step.describe())
    );
    if number == chain.len() {
      let _ = write!(lines, " [origin: {effect}]");
    }
    lines.push('\n');
  }
  lines
}

fn print_json(
  loaded: &LoadedPackage,
  function: &Function,
  explanations: &[EffectExplanation],
) -> Result<(), ExitCode> {
  let start = position(loaded, &function.rel, function.offset);
  let report = Report {
    symbol: &function.symbol,
    file: &function.rel,
    line: start.map(|(line, _)| line),
    column: start.map(|(_, column)| column),
    effects: explanations
      .iter()
      .map(|explanation| ReportEffect {
        effect: &explanation.effect,
        truncated: explanation.truncated,
        chains: explanation
          .chains
          .iter()
          .map(|chain| {
            chain
              .iter()
              .map(|step| {
                let start = position(loaded, &step.file, u32::from(step.range.start()));
                ReportStep {
                  file: &step.file,
                  line: start.map(|(line, _)| line),
                  column: start.map(|(_, column)| column),
                  range: JsonRange {
                    start: u32::from(step.range.start()),
                    end: u32::from(step.range.end()),
                  },
                  kind: step.kind.as_str(),
                  target: &step.target,
                }
              })
              .collect()
          })
          .collect(),
      })
      .collect(),
  };
  let text = serde_json::to_string(&report).map_err(|error| {
    togi_cli::report::print_message(&format!("sumu why: cannot encode JSON: {error}"));
    ExitCode::from(2)
  })?;
  println!("{text}");
  Ok(())
}
