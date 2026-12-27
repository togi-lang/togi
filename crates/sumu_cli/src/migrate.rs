//! The `sumu migrate` subcommand.

use std::{
  fs,
  path::{Path, PathBuf},
  process::ExitCode,
};

use crate::fmt::{collect_files, file_kind_for, package_context_files};

/// Run a codemod migration (built-in name or ast-grep `.yaml` / `.yml` rule file).
#[derive(clap::Args)]
pub struct MigrateArgs {
  /// Only report files that would change (exit 1)
  #[arg(long)]
  pub check: bool,
  /// List built-in migrations and exit
  #[arg(long)]
  pub list: bool,
  /// Old name (`rename-ident` only)
  #[arg(long)]
  pub from: Option<String>,
  /// New name (`rename-ident` only)
  #[arg(long)]
  pub to: Option<String>,
  /// Migration name or ast-grep rule file (`.yaml` / `.yml`); a `.tg`/`.tgx` file or an
  /// existing directory here instead discovers `@deprecated`
  /// replacements in the targets (bare `sumu migrate <path>`)
  pub name: Option<String>,
  /// Files or directories to migrate
  #[arg(value_name = "FILE_OR_DIR")]
  pub files: Vec<PathBuf>,
}

#[allow(
  clippy::needless_pass_by_value,
  reason = "clap dispatch consumes the parsed args"
)]
/// Loads the ast-grep rule named by `name` when it is a `.yaml`/`.yml`
/// file and not a built-in migration; `None` otherwise.
fn load_ast_grep_rule(
  canonical: &str,
  name: &str,
) -> Result<Option<sumu_migrate::AstGrepRule>, ExitCode> {
  let is_rule_file = Path::new(name)
    .extension()
    .is_some_and(|ext| ext.eq_ignore_ascii_case("yaml") || ext.eq_ignore_ascii_case("yml"));
  if sumu_migrate::migration_by_name(canonical).is_some() || !is_rule_file {
    return Ok(None);
  }
  let rule_text = match fs::read_to_string(name) {
    Ok(text) => text,
    Err(error) => {
      togi_cli::report::print_error(format!("cannot read ast-grep rule {name}"), error);
      return Err(ExitCode::from(2));
    },
  };
  match sumu_migrate::parse_astgrep_rule(&rule_text) {
    Ok(rule) => Ok(Some(rule)),
    Err(error) => {
      togi_cli::report::print_message(&format!("cannot parse ast-grep rule {name}: {error}"));
      Err(ExitCode::from(2))
    },
  }
}

/// A `sumu migrate` ast-grep rule must be usable as a rewrite: it
/// needs a `fix:` template (a diagnose-only rule would silently
/// leave every file unchanged; lint rules legitimately omit it),
/// and it must compile for every target file's kind (a JSX pattern
/// over `.tg` files must fail loudly, not silently match nothing).
fn validate_migration_rule(
  rule: Option<&sumu_migrate::AstGrepRule>,
  name: &str,
  paths: &[PathBuf],
) -> Result<(), ExitCode> {
  let Some(rule) = rule else {
    return Ok(());
  };
  if !rule.has_fix() {
    togi_cli::report::print_message(&format!(
      "ast-grep rule {name} is missing a `fix:` template; `sumu migrate` requires a fix"
    ));
    return Err(ExitCode::from(2));
  }
  let mut kinds: Vec<sumu_migrate::MigrationFileKind> = Vec::new();
  for file in paths {
    if let Some(kind) = file_kind_for(file)
      && !kinds.contains(&kind)
    {
      kinds.push(kind);
    }
  }
  for kind in kinds {
    if let Some(error) = rule.compile_error(kind) {
      let ext = match kind {
        sumu_migrate::MigrationFileKind::Tg => ".tg",
        sumu_migrate::MigrationFileKind::Tgx => ".tgx",
      };
      togi_cli::report::print_message(&format!(
        "ast-grep rule {name} does not compile for {ext} files: {error}"
      ));
      return Err(ExitCode::from(2));
    }
  }
  Ok(())
}

pub fn migrate(args: MigrateArgs) -> ExitCode {
  let MigrateArgs {
    check,
    list,
    from,
    to,
    name,
    files: paths,
  } = args;
  if list {
    for migration in sumu_migrate::available_migrations() {
      println!("{}  {}", migration.name, migration.description);
    }
    println!("rename  alias for rename-ident");
    return ExitCode::SUCCESS;
  }
  let Some(name) = name else {
    eprintln!("error: no migration given");
    return ExitCode::from(2);
  };
  // Bare `sumu migrate <path>...`: when the first positional is a
  // `.tg`/`.tgx` path or an existing directory rather than a migration
  // name or ast-grep rule file, there is no migration to name — the
  // `@deprecated` replacements declared in the targets themselves are
  // discovered and applied. Built-in names (and the `rename` alias)
  // keep their meaning even if a same-named path exists, and ast-grep
  // rule files are never source targets, so the named and rule-file
  // invocations are unchanged.
  let (name, paths) = if is_bare_migrate_target(&name) {
    let mut discovered = Vec::with_capacity(paths.len() + 1);
    discovered.push(PathBuf::from(&name));
    discovered.extend(paths);
    (
      sumu_migrate::DEPRECATED_REPLACEMENTS_NAME.to_owned(),
      discovered,
    )
  } else {
    (name, paths)
  };
  let name = &name;
  let canonical = if name == "rename" {
    "rename-ident"
  } else {
    name.as_str()
  };
  let ast_grep_rule = match load_ast_grep_rule(canonical, name) {
    Ok(rule) => rule,
    Err(code) => return code,
  };
  if ast_grep_rule.is_none() && sumu_migrate::migration_by_name(canonical).is_none() {
    eprintln!("error: unknown migration '{name}' (run `sumu migrate --list`)");
    return ExitCode::from(2);
  }
  if let Err(code) = validate_migration_rule(ast_grep_rule.as_ref(), name, &paths) {
    return code;
  }
  if canonical == "rename-ident" && (from.is_none() || to.is_none()) {
    eprintln!("error: rename-ident needs --from <old> --to <new>");
    return ExitCode::from(2);
  }
  if paths.is_empty() {
    eprintln!("error: no files given");
    return ExitCode::from(2);
  }
  let Ok(files) = collect_files(&paths) else {
    return ExitCode::from(2);
  };
  if files.is_empty() {
    eprintln!("error: no .tg or .tgx files found");
    return ExitCode::from(2);
  }
  let options = sumu_migrate::MigrationOptions { from, to };
  // `@deprecated` replacements resolve across same-package modules:
  // an imported deprecated name rewrites in the importing file, so
  // the migration runs over each target's package source set (the
  // nearest `package.json` root, else the file's directory) instead
  // of file by file. Only targets are written; sibling modules are
  // read-only context for resolving the declaring module.
  if ast_grep_rule.is_none() && canonical == sumu_migrate::DEPRECATED_REPLACEMENTS_NAME {
    return migrate_package(&files, canonical, check);
  }
  let mut io_error = false;
  let mut differs = false;
  for file in &files {
    match migrate_file(
      file,
      canonical,
      name,
      &options,
      ast_grep_rule.as_ref(),
      check,
    ) {
      Ok(MigrateOutcome::Clean) => {},
      Ok(MigrateOutcome::Differs | MigrateOutcome::Refused) => differs = true,
      Ok(MigrateOutcome::IoError) => io_error = true,
      Err(code) => return code,
    }
  }
  if io_error {
    ExitCode::from(2)
  } else if differs {
    ExitCode::FAILURE
  } else {
    ExitCode::SUCCESS
  }
}

/// Whether the first positional already names a migration target — a
/// `.tg`/`.tgx` file path or an existing directory — rather than a
/// built-in migration name, its `rename` alias, or an ast-grep rule
/// file, so `sumu migrate <path>` runs in bare discovery mode.
fn is_bare_migrate_target(name: &str) -> bool {
  if sumu_migrate::migration_by_name(name).is_some() {
    return false;
  }
  let path = Path::new(name);
  path.extension().is_some_and(|extension| {
    extension.eq_ignore_ascii_case("tg") || extension.eq_ignore_ascii_case("tgx")
  }) || path.is_dir()
}

enum MigrateOutcome {
  Clean,
  Differs,
  /// The rewrite would not parse; the file was left as it was.
  Refused,
  IoError,
}

fn migrate_file(
  file: &Path,
  canonical: &str,
  name: &str,
  options: &sumu_migrate::MigrationOptions,
  ast_grep_rule: Option<&sumu_migrate::AstGrepRule>,
  check: bool,
) -> Result<MigrateOutcome, ExitCode> {
  let source = match fs::read_to_string(file) {
    Ok(source) => source,
    Err(error) => {
      togi_cli::report::print_error(format!("cannot read {}", file.display()), error);
      return Ok(MigrateOutcome::IoError);
    },
  };
  let Some(kind) = file_kind_for(file) else {
    eprintln!("error: {} is not a .tg or .tgx file", file.display());
    return Ok(MigrateOutcome::IoError);
  };
  let result = if let Some(rule) = ast_grep_rule {
    rule.apply(&source, kind)
  } else if let Some(result) =
    sumu_migrate::apply_migration_with_options(canonical, &source, kind, options)
  {
    result
  } else {
    eprintln!("error: unknown migration '{name}'");
    return Err(ExitCode::from(2));
  };
  Ok(report_result(
    file, canonical, &source, &result, kind, check,
  ))
}

/// Runs the `deprecated-replacements` migration over each target's
/// same-package source set and reports/writes only the targets.
fn migrate_package(files: &[PathBuf], canonical: &str, check: bool) -> ExitCode {
  use std::collections::BTreeMap;
  let mut groups: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
  for file in files {
    groups
      .entry(package_root_for(file))
      .or_default()
      .push(file.clone());
  }
  let mut io_error = false;
  let mut differs = false;
  for (root, targets) in &groups {
    // Source set: every `.tg`/`.tgx` under the package root (hidden
    // directories and `node_modules` skipped), unioned with the
    // targets themselves. Unreadable context files are skipped; an
    // unreadable target is an I/O error below.
    let mut context: Vec<PathBuf> = package_context_files(root);
    for target in targets {
      let canonical_target = fs::canonicalize(target).unwrap_or_else(|_| target.clone());
      if !context.contains(&canonical_target) {
        context.push(canonical_target);
      }
    }
    context.sort();
    context.dedup();
    let mut sources: Vec<(String, String, sumu_migrate::MigrationFileKind)> =
      Vec::with_capacity(context.len());
    let mut index_by_path: BTreeMap<PathBuf, usize> = BTreeMap::new();
    for path in &context {
      let Some(kind) = file_kind_for(path) else {
        continue;
      };
      let Ok(text) = fs::read_to_string(path) else {
        continue;
      };
      let rel = path
        .strip_prefix(root)
        .unwrap_or(path.as_path())
        .to_string_lossy()
        .replace('\\', "/");
      index_by_path.insert(path.clone(), sources.len());
      sources.push((rel, text, kind));
    }
    let results = sumu_migrate::apply_deprecated_replacements_package(&sources);
    for target in targets {
      let canonical_target = fs::canonicalize(target).unwrap_or_else(|_| target.clone());
      let source = match fs::read_to_string(target) {
        Ok(source) => source,
        Err(error) => {
          togi_cli::report::print_error(format!("cannot read {}", target.display()), error);
          io_error = true;
          continue;
        },
      };
      let Some(index) = index_by_path.get(&canonical_target) else {
        // The target was readable above but missing from the set
        // (e.g. its kind is unknown): fall back to no change.
        continue;
      };
      let Some(kind) = file_kind_for(target) else {
        io_error = true;
        continue;
      };
      match report_result(target, canonical, &source, &results[*index], kind, check) {
        MigrateOutcome::Clean => {},
        MigrateOutcome::Differs | MigrateOutcome::Refused => differs = true,
        MigrateOutcome::IoError => io_error = true,
      }
    }
  }
  if io_error {
    ExitCode::from(2)
  } else if differs {
    ExitCode::FAILURE
  } else {
    ExitCode::SUCCESS
  }
}

/// The package root for `file`: the nearest ancestor directory
/// holding a `package.json`, else the file's own directory.
fn package_root_for(file: &Path) -> PathBuf {
  let absolute = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
  let mut dir = absolute.parent().map(Path::to_path_buf);
  while let Some(current) = dir {
    if current.join("package.json").is_file() {
      return current;
    }
    dir = current.parent().map(Path::to_path_buf);
  }
  absolute
    .parent()
    .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Reports (or writes) one file's migration result, refusing a
/// rewrite that would no longer parse.
fn report_result(
  file: &Path,
  canonical: &str,
  source: &str,
  result: &sumu_migrate::MigrationResult,
  kind: sumu_migrate::MigrationFileKind,
  check: bool,
) -> MigrateOutcome {
  if !result.changed {
    MigrateOutcome::Clean
  } else if let Some(diagnostic) =
    sumu_migrate::syntax_regression(&file.to_string_lossy(), source, &result.output, kind)
  {
    eprintln!(
      "error: {}: migration '{canonical}' would produce code that does not parse; file left \
       unchanged. The first syntax error in the rewritten text:",
      file.display()
    );
    eprintln!("{diagnostic}");
    MigrateOutcome::Refused
  } else if check {
    eprintln!(
      "error: {} needs migration '{}' ({} edit(s))",
      file.display(),
      canonical,
      result.edits
    );
    MigrateOutcome::Differs
  } else if let Err(error) = crate::atomic::replace_file(file, &result.output) {
    togi_cli::report::print_error(format!("cannot write {}", file.display()), error);
    MigrateOutcome::IoError
  } else {
    println!(
      "{}: migrated ({canonical}, {} edit(s))",
      file.display(),
      result.edits
    );
    MigrateOutcome::Clean
  }
}
