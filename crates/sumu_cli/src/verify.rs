use std::{fmt::Write as _, fs, path::Path, process::ExitCode};

use togi_cli::{
  json::json_string,
  paths::{normalize_path, output_layout_prefix},
  workspace::{LoadedPackage, load_package_dir, single_package, write_output, write_output_below},
};

pub fn verify_command(
  path: &Path,
  only: Option<&str>,
  json: bool,
  strict: bool,
  emit_smt: Option<&Path>,
  emit_lean: Option<&Path>,
  check_lean: bool,
) -> ExitCode {
  let Some(loaded) = verify_package_inputs(path) else {
    return ExitCode::from(2);
  };
  let LoadedPackage {
    db, package, files, ..
  } = &loaded;
  let lean_layout = output_layout_prefix(
    Path::new(package.root(db)),
    files.iter().map(|file| file.rel.as_str()),
  );
  let receipt = togi_verify::verify_package(db, *package, only);
  if let Some(dir) = emit_smt
    && let Err(code) = emit_smt_files(&receipt, dir)
  {
    return code;
  }
  // SV4 #65: `--check-lean` checks exactly the paths this run
  // emitted (or skipped as pre-existing, see `emit_lean_files`),
  // never a directory walk, so stray `.lean` files in the emit
  // dir cannot inflate the proven count.
  let mut emitted_lean: Vec<std::path::PathBuf> = Vec::new();
  if let Some(dir) = emit_lean {
    match emit_lean_files(&receipt, &lean_layout, dir) {
      Ok(paths) => emitted_lean = paths,
      Err(code) => return code,
    }
  }
  let lean_summary = if check_lean {
    match check_lean_files(&receipt, &lean_layout, &emitted_lean, emit_lean.is_some()) {
      Ok(summary) => Some(summary),
      Err(code) => return code,
    }
  } else {
    None
  };
  if json {
    println!("{}", render_receipt_json(&receipt));
  } else {
    print_receipt(&receipt);
    if let Some(summary) = &lean_summary {
      println!(
        "  lean: {} file(s) checked ({} proven, {} with sorry, {} failed)",
        summary.files,
        summary.proven,
        summary.sorry,
        summary.failed + summary.unavailable,
      );
    }
  }
  let has_error_diagnostic = receipt
    .diagnostics
    .iter()
    .any(|diagnostic| diagnostic.severity == "error");
  let lean_bad = lean_summary.as_ref().is_some_and(|summary| {
    summary.failed > 0 || summary.unavailable > 0 || (strict && summary.sorry > 0)
  });
  if lean_bad {
    return ExitCode::FAILURE;
  }
  if strict {
    if receipt.is_strictly_proven() && !has_error_diagnostic {
      ExitCode::SUCCESS
    } else {
      ExitCode::FAILURE
    }
  } else if receipt.diagnostics.is_empty() && receipt.errors == 0 && receipt.counterexamples == 0 {
    ExitCode::SUCCESS
  } else {
    ExitCode::FAILURE
  }
}

struct LeanSummary {
  files: usize,
  proven: usize,
  sorry: usize,
  failed: usize,
  unavailable: usize,
}

/// Runs the local Lean checker over the exact `.lean` paths
/// emitted by this run. When `--emit-lean` was given those are
/// `emitted` (already produced by the caller, hand proofs
/// preserved); otherwise the files are emitted into a freshly
/// created temporary directory, cleaned up afterwards, and only
/// those paths are checked. The emit directory is never walked
/// (SV4 #65), so unrelated `.lean` files cannot be counted.
fn check_lean_files(
  receipt: &togi_verify::VerificationReceipt,
  layout: &Path,
  emitted: &[std::path::PathBuf],
  emit_lean_given: bool,
) -> Result<LeanSummary, ExitCode> {
  use togi_verify::lean::{LeanCheckResult, LeanChecker, LocalLeanChecker};

  let temp_dir = if emit_lean_given {
    None
  } else {
    let dir = match tempfile::tempdir() {
      Ok(dir) => dir,
      Err(error) => {
        togi_cli::report::print_error("cannot create temporary directory".to_owned(), error);
        return Err(ExitCode::from(2));
      },
    };
    Some(dir)
  };
  let lean_files: Vec<std::path::PathBuf> = if emit_lean_given {
    emitted.to_vec()
  } else {
    match &temp_dir {
      Some(dir) => emit_lean_files(receipt, layout, dir.path())?,
      None => Vec::new(),
    }
  };
  let checker = LocalLeanChecker::default();
  let mut summary = LeanSummary {
    files: 0,
    proven: 0,
    sorry: 0,
    failed: 0,
    unavailable: 0,
  };
  for file in &lean_files {
    summary.files += 1;
    match checker.check_file(file) {
      LeanCheckResult::Proven => summary.proven += 1,
      LeanCheckResult::HasSorry(message) => {
        summary.sorry += 1;
        eprintln!("  lean {}: with sorry: {message}", file.display());
      },
      LeanCheckResult::Failed(message) => {
        summary.failed += 1;
        eprintln!("  lean {}: failed: {message}", file.display());
      },
      LeanCheckResult::Unavailable(message) => {
        summary.unavailable += 1;
        eprintln!("  lean {}: unavailable: {message}", file.display());
      },
    }
  }
  Ok(summary)
}

fn verify_package_inputs(path: &Path) -> Option<LoadedPackage> {
  if path.is_dir() {
    load_package_dir(path, "verify").ok()
  } else {
    single_package(path).ok().map(|(loaded, _entry)| loaded)
  }
}

fn emit_smt_files(receipt: &togi_verify::VerificationReceipt, dir: &Path) -> Result<(), ExitCode> {
  if let Err(error) = fs::create_dir_all(dir) {
    togi_cli::report::print_error(format!("cannot create {}", dir.display()), error);
    return Err(ExitCode::from(2));
  }
  for function in &receipt.functions {
    for obligation in togi_verify::smt::emit_obligations(function) {
      let filename = togi_verify::smt::obligation_filename(
        &function.file,
        &function.function,
        &obligation.kind,
        obligation.name.as_deref(),
        obligation.index,
      );
      let path = dir.join(filename);
      if let Err(error) = write_output(&path, &obligation.content) {
        togi_cli::report::print_error(format!("cannot write {}", path.display()), error);
        return Err(ExitCode::from(2));
      }
    }
  }
  Ok(())
}

/// Emits one `.lean` file per receipt source file under `dir`
/// and returns the exact paths handled this run, in source-file
/// order. A path that already exists is never overwritten (SV4
/// #65): it is typically a hand-written completed proof at the
/// emitted location, which the caller then checks as-is; delete
/// it manually to regenerate the `sorry` skeleton. `axioms.json`
/// is a generated manifest and is always rewritten.
///
/// `layout` is where the entry directory's files go below `dir`, so
/// that a module reached through `../` stays inside `dir` (see
/// [`output_layout_prefix`]).
fn emit_lean_files(
  receipt: &togi_verify::VerificationReceipt,
  layout: &Path,
  dir: &Path,
) -> Result<Vec<std::path::PathBuf>, ExitCode> {
  if let Err(error) = fs::create_dir_all(dir) {
    togi_cli::report::print_error(format!("cannot create {}", dir.display()), error);
    return Err(ExitCode::from(2));
  }
  let mut files: Vec<String> = Vec::new();
  for function in &receipt.functions {
    if !files.contains(&function.file) {
      files.push(function.file.clone());
    }
  }
  let mut emitted = Vec::new();
  for file in &files {
    let lean_path = dir.join(normalize_path(
      &layout.join(Path::new(file).with_extension("lean")),
    ));
    if lean_path.exists() {
      emitted.push(lean_path);
      continue;
    }
    let content = togi_verify::lean::emit_lean_for_file(receipt, &receipt.functions, file);
    if let Err(error) = write_output_below(dir, &lean_path, &content) {
      togi_cli::report::print_error(format!("cannot write {}", lean_path.display()), error);
      return Err(ExitCode::from(2));
    }
    emitted.push(lean_path);
  }
  let axioms_path = dir.join("axioms.json");
  if let Err(error) = write_output_below(
    dir,
    &axioms_path,
    &togi_verify::lean::axioms_json(&receipt.axioms),
  ) {
    togi_cli::report::print_error(format!("cannot write {}", axioms_path.display()), error);
    return Err(ExitCode::from(2));
  }
  Ok(emitted)
}

fn print_receipt(receipt: &togi_verify::VerificationReceipt) {
  println!("verification receipt");
  println!(
    "  contract obligations: {} ({} runtime-guarded, {} proven, {} counterexample, {} errors)",
    receipt.obligation_count(),
    receipt.runtime_guarded,
    receipt.proven,
    receipt.counterexamples,
    receipt.errors,
  );
  println!(
    "  verified: {} proven, {} runtime-guarded contract(s)",
    receipt.proven, receipt.runtime_guarded
  );
  println!("  diagnostics: {}", receipt.diagnostic_count());
  if let Some(identity) = &receipt.solver_identity {
    match &identity.version {
      Some(version) => println!("  solver: {} ({version})", identity.binary),
      None => println!("  solver: {} (version unavailable)", identity.binary),
    }
  }
  // A missing solver must be visible in the text receipt, not only
  // in JSON `solver_status`: without this line a bare (non-strict)
  // run is indistinguishable from solver-checked obligations.
  let unavailable = receipt
    .obligations
    .iter()
    .filter(|obligation| obligation.solver_status.as_deref() == Some("unavailable"))
    .count();
  if unavailable > 0 {
    println!(
      "  warning: solver unavailable for {unavailable} obligation(s); they were not solver-checked"
    );
  }
  if !receipt.axioms.is_empty() {
    println!("  axioms: {}", receipt.axioms.len());
    for axiom in &receipt.axioms {
      println!(
        "  axiom {}: {} ({})",
        axiom.function, axiom.callee, axiom.reason
      );
    }
  }
  for obligation in &receipt.obligations {
    let name = obligation
      .name
      .as_ref()
      .map_or_else(String::new, |name| format!(" ({name})"));
    let solver_suffix = if obligation.solver_status.as_deref() == Some("unavailable") {
      " (solver unavailable)"
    } else {
      ""
    };
    println!(
      "  {}: {} {}{} [{}]{}",
      obligation.file, obligation.function, obligation.kind, name, obligation.status, solver_suffix,
    );
    if let Some(model) = &obligation.counterexample {
      println!(
        "  counterexample for {} {}{}: {}",
        obligation.function, obligation.kind, name, model
      );
    }
  }
  for diagnostic in &receipt.spec_slop {
    let function = if diagnostic.function.is_empty() {
      String::new()
    } else {
      format!("{}: ", diagnostic.function)
    };
    println!(
      "  spec-slop {} {}{} ({})",
      diagnostic.file, function, diagnostic.message, diagnostic.code
    );
  }
  if !receipt.open_goals.is_empty() {
    println!("  open goals:");
    for goal in &receipt.open_goals {
      println!("  open goal {}:", goal.goal_name);
      println!("{}", goal.lean_skeleton);
    }
  }
  for diagnostic in &receipt.diagnostics {
    println!(
      "  {} {}: {} ({})",
      diagnostic.severity, diagnostic.file, diagnostic.message, diagnostic.code,
    );
  }
}

fn render_diagnostics_json_items(diagnostics: &[togi_verify::VerificationDiagnostic]) -> String {
  let mut out = String::from("[");
  for (index, diagnostic) in diagnostics.iter().enumerate() {
    if index > 0 {
      out.push(',');
    }
    let _ = write!(
      out,
      "{{\"file\":{},\"function\":{},\"code\":{},\"severity\":{},\"message\":{},\"range\":{{\"start\":{},\"end\":{}}}}}",
      json_string(&diagnostic.file),
      json_string(&diagnostic.function),
      json_string(&diagnostic.code),
      json_string(&diagnostic.severity),
      json_string(&diagnostic.message),
      diagnostic.start,
      diagnostic.end,
    );
  }
  out.push(']');
  out
}

pub fn render_receipt_json(receipt: &togi_verify::VerificationReceipt) -> String {
  let mut obligations = String::from("[");
  for (index, obligation) in receipt.obligations.iter().enumerate() {
    if index > 0 {
      obligations.push(',');
    }
    let name = obligation
      .name
      .as_ref()
      .map_or_else(|| "null".to_owned(), |name| json_string(name));
    let counterexample = obligation
      .counterexample
      .as_ref()
      .map_or_else(|| "null".to_owned(), |model| json_string(model));
    let solver_status = obligation
      .solver_status
      .as_ref()
      .map_or_else(|| "null".to_owned(), |status| json_string(status));
    let unsupported = obligation
      .unsupported_reason
      .as_ref()
      .map_or_else(|| "null".to_owned(), |reason| json_string(reason));
    let _ = write!(
      obligations,
      "{{\"file\":{},\"function\":{},\"kind\":{},\"name\":{name},\"status\":{},\"counterexample\":{counterexample},\"solver_status\":{solver_status},\"unsupported_reason\":{unsupported}}}",
      json_string(&obligation.file),
      json_string(&obligation.function),
      json_string(&obligation.kind),
      json_string(&obligation.status),
    );
  }
  obligations.push(']');
  let mut axioms = String::from("[");
  for (index, axiom) in receipt.axioms.iter().enumerate() {
    if index > 0 {
      axioms.push(',');
    }
    let _ = write!(
      axioms,
      "{{\"file\":{},\"function\":{},\"callee\":{},\"reason\":{}}}",
      json_string(&axiom.file),
      json_string(&axiom.function),
      json_string(&axiom.callee),
      json_string(&axiom.reason),
    );
  }
  axioms.push(']');
  let mut open_goals = String::from("[");
  for (index, goal) in receipt.open_goals.iter().enumerate() {
    if index > 0 {
      open_goals.push(',');
    }
    let hypotheses: Vec<String> = goal
      .hypotheses
      .iter()
      .map(|hypothesis| json_string(hypothesis))
      .collect();
    let _ = write!(
      open_goals,
      "{{\"file\":{},\"function\":{},\"goal_name\":{},\"hypotheses\":[{}],\"target\":{},\"lean_skeleton\":{}}}",
      json_string(&goal.file),
      json_string(&goal.function),
      json_string(&goal.goal_name),
      hypotheses.join(","),
      json_string(&goal.target),
      json_string(&goal.lean_skeleton),
    );
  }
  open_goals.push(']');
  let diagnostics = render_diagnostics_json_items(&receipt.diagnostics);
  let spec_slop = render_diagnostics_json_items(&receipt.spec_slop);
  let solver_identity = receipt.solver_identity.as_ref().map_or_else(
    || "null".to_owned(),
    |identity| {
      let version = identity
        .version
        .as_ref()
        .map_or_else(|| "null".to_owned(), |version| json_string(version));
      format!(
        "{{\"binary\":{},\"version\":{version}}}",
        json_string(&identity.binary)
      )
    },
  );
  format!(
    "{{\"solver_identity\":{solver_identity},\"obligations\":{obligations},\"proven\":{},\"counterexamples\":{},\"runtime_guarded\":{},\"errors\":{},\"summary\":{{\"obligations\":{},\"proven\":{},\"counterexamples\":{},\"runtime_guarded\":{},\"errors\":{},\"diagnostics\":{}}},\"diagnostics\":{diagnostics},\"axioms\":{axioms},\"open_goals\":{open_goals},\"spec_slop\":{spec_slop}}}",
    receipt.proven,
    receipt.counterexamples,
    receipt.runtime_guarded,
    receipt.errors,
    receipt.obligation_count(),
    receipt.proven,
    receipt.counterexamples,
    receipt.runtime_guarded,
    receipt.errors,
    receipt.diagnostic_count(),
  )
}
