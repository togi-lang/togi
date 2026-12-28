//! `sumu run --record <trace> <file>` / `--replay <trace> <file>`
//! (ADR-0007, row 7.15): run a program with recording, resp.
//! replaying, `std` effect handlers.
//!
//! Recording wraps the production handlers (the same semantics as
//! `@togi-lang/std`'s `defaultHandlers`: the real clock, tasks on the
//! event loop, and requests that reach the network): every
//! `Random.randomInt`, `Clock.now`/`Clock.sleep`, `Net.fetch` and
//! `Task.sleep` call is appended to the trace file as one JSONL line
//! `{"args":[0,100],"effect":"Random","op":"randomInt","result":42}`
//! (keys in that order; `result` is `null` for the `void` sleeps). A
//! fetch that fails is recorded with
//! `"error":{"message":…,"name":…}` in place of `result`; any other
//! call whose live handler throws failed on its own arguments and is
//! not recorded. The program otherwise runs — and prints — normally.
//! Replaying answers those same operations from the trace in order
//! and never consults a live source: `Random`/`Clock`/`Net` values
//! are the recorded ones, a recorded failure rejects again, and
//! `Console` still writes to the real console. Compound `Task`
//! operations execute their closures through the same handler set in
//! both modes, so the calls closures perform are recorded/replayed
//! in execution order. A sleep or a fetch is recorded when it ends,
//! so a replay wakes concurrent tasks in the recorded order, without
//! waiting or reaching the network.
//!
//! A trace may be old or edited by hand, so a replay checks every
//! recorded result against its operation's result type before the
//! program runs.
//!
//! Divergence fails loudly, never fabricates a value: a replay whose
//! next call does not match the next trace entry (effect, operation,
//! arguments), which exhausts the trace early, or which leaves
//! entries unconsumed stops with a `replay divergence` error, also
//! when the program catches the rejection of the diverging call.
//!
//! Seam: top-level code may perform only the natives
//! (`togi/unhandled-effect`), and an effectful function's `$h`
//! evidence is supplied by its caller — so a recorded program cannot
//! be the plain built entry. Like `sumu test`, this module therefore
//! transforms the loaded package in memory: each file's top-level
//! statements move into a generated exported wrapper function
//! declaring exactly the effects those statements perform, and a
//! generated runner imports the modules and calls the wrappers with
//! the recording/replaying handlers. The production handler
//! definitions in `@togi-lang/std` are untouched; the generated
//! runner's inline handlers mirror `packages/std/src/record-replay.ts`
//! (the same pattern as the test runner's `STD_HANDLERS_JS`).
//!
//! Limits: only the `std` effects (`Clock`, `Console`, `Net`,
//! `Random`, `Task`) and the natives can be recorded/replayed — a
//! top-level statement performing a custom effect is refused.
//! Top-level `let` bindings captured by functions declared in the
//! same file do not survive the move into the wrapper (the
//! transform then fails the ordinary build gate, loudly). Wrappers
//! run in sorted-file order after every module is imported, so
//! multi-file programs whose top-level statements interleave across
//! modules may observe a different order than a plain run.

use std::{
  fmt::Write as _,
  fs,
  io::{self, BufRead as _},
  path::{Path, PathBuf},
  process::ExitCode,
};

use togi_cli::{
  json::{DiagSink, json_string, report_build_gate},
  workspace::{
    DiskFile,
    absolute_normalized,
    mirror_rel,
    normalize_path,
    single_package,
    sorted_package,
    write_output,
  },
};

use crate::run::{EmitRequest, emit_package_and_link, prepare_temp, run_node};

/// Whether a `sumu run` records a trace or replays one.
#[derive(Clone)]
pub enum RecordReplay {
  /// Record live `std` effect calls to this trace file (JSONL).
  Record(PathBuf),
  /// Replay recorded results from this trace file (JSONL); live
  /// `Random`/`Clock`/`Net` sources are never consulted.
  Replay(PathBuf),
}

impl RecordReplay {
  fn trace_path(&self) -> &Path {
    match self {
      Self::Record(path) | Self::Replay(path) => path,
    }
  }

  const fn is_record(&self) -> bool {
    matches!(self, Self::Record(_))
  }
}

/// The `std` effect names record/replay can intercept (ADR-0016/0030).
const STD_EFFECTS: &[&str] = &["Clock", "Console", "Net", "Random", "Task"];

/// Stem of the generated per-file wrapper function holding the
/// file's top-level statements.
const WRAPPER_STEM: &str = "sumuRecordReplayMain";

/// One file's wrapper: index into the sorted package files, and the
/// generated function's name.
struct Wrapper {
  file_index: usize,
  function: String,
}

/// The transformed package: a fresh database whose sources have
/// their top-level statements moved into wrapper functions, plus
/// the wrappers to call.
struct Transformed {
  db: togi_db::Database,
  files: Vec<DiskFile>,
  file_ids: Vec<togi_db::SourceFile>,
  wrappers: Vec<Wrapper>,
}

/// Fresh wrapper name for `text`: the stem, suffixed until absent.
fn wrapper_name(text: &str) -> String {
  let mut name = WRAPPER_STEM.to_owned();
  let mut suffix = 0_u32;
  while text.contains(&name) {
    suffix += 1;
    name = format!("{WRAPPER_STEM}{suffix}");
  }
  name
}

/// The union of effects `infer_body` reports for `item`'s top-level
/// statement, or an error when the statement performs a custom
/// effect (or a rigid row variable) record/replay cannot wrap.
fn top_level_effects(
  db: &togi_db::Database,
  package: togi_db::Package,
  file_id: togi_db::SourceFile,
  item: togi_hir::ItemId,
  rel: &str,
  into: &mut Vec<togi_types::EffectApp>,
) -> Result<(), ExitCode> {
  let row = togi_types::infer_body(db, package, file_id, item)
    .effect_row
    .clone()
    .unwrap_or_default();
  for var in &row.vars {
    if let Some(name) = var.param_name() {
      eprintln!(
        "error: {rel}: top-level code performs row variable `{name}`; \
         `sumu run --record/--replay` can only wrap concrete `std` effects"
      );
      return Err(ExitCode::from(2));
    }
  }
  for app in &row.effects {
    let wrappable =
      app.is_native() || (app.decl.module == "core" && STD_EFFECTS.contains(&app.name.as_str()));
    if !wrappable {
      eprintln!(
        "error: {rel}: top-level code performs `{}`; \
         `sumu run --record/--replay` only wraps the `std` effects \
         (Clock, Console, Net, Random, Task), so this effect cannot be recorded",
        app.display()
      );
      return Err(ExitCode::from(2));
    }
    if !into.contains(app) {
      into.push(app.clone());
    }
  }
  Ok(())
}

/// The source text of every top-level statement item in `text`, in
/// source order, with the trimmed byte range each occupies.
fn top_level_statement_texts(text: &str, kind: togi_syntax::FileKind) -> Vec<(usize, usize)> {
  use togi_syntax::AstNode as _;

  let parsed = togi_syntax::parse(text, kind);
  let mut ranges = Vec::new();
  for item in parsed.tree().items() {
    let node = match &item {
      togi_syntax::AnyTogiItem::TogiAssignmentStatement(item) => item.syntax(),
      togi_syntax::AnyTogiItem::TogiBreakStatement(item) => item.syntax(),
      togi_syntax::AnyTogiItem::TogiContinueStatement(item) => item.syntax(),
      togi_syntax::AnyTogiItem::TogiExpressionStatement(item) => item.syntax(),
      togi_syntax::AnyTogiItem::TogiForStatement(item) => item.syntax(),
      togi_syntax::AnyTogiItem::TogiLetStatement(item) => item.syntax(),
      togi_syntax::AnyTogiItem::TogiReturnStatement(item) => item.syntax(),
      togi_syntax::AnyTogiItem::TogiWhileStatement(item) => item.syntax(),
      _ => continue,
    };
    let range = node.text_trimmed_range();
    ranges.push((usize::from(range.start()), usize::from(range.end())));
  }
  ranges
}

/// Moves every file's top-level statements into a generated wrapper
/// function (see the module docs), returning the transformed
/// package in a fresh database.
fn transform_package(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
) -> Result<Transformed, ExitCode> {
  let mut texts: Vec<String> = Vec::with_capacity(files.len());
  let mut wrappers: Vec<Wrapper> = Vec::new();
  for (file_index, (disk, file_id)) in files.iter().zip(file_ids).enumerate() {
    let tree = togi_hir::module_item_tree(db, *file_id);
    let mut top_items: Vec<togi_hir::ItemId> = Vec::new();
    let mut effects: Vec<togi_types::EffectApp> = Vec::new();
    for item in &tree.items {
      if let togi_hir::Item::TopLevel(top_level) = item {
        top_level_effects(db, package, *file_id, top_level.id, &disk.rel, &mut effects)?;
        top_items.push(top_level.id);
      }
    }
    if top_items.is_empty() {
      texts.push(disk.text.clone());
      continue;
    }
    let ranges = top_level_statement_texts(&disk.text, disk.kind);
    if ranges.len() != top_items.len() {
      eprintln!(
        "error: {}: cannot move its top-level statements into a record/replay wrapper \
         (statement count mismatch); run it with plain `sumu run` instead",
        disk.rel
      );
      return Err(ExitCode::from(2));
    }
    let mut body = String::new();
    for &(start, end) in &ranges {
      let Some(statement) = disk.text.get(start .. end) else {
        eprintln!(
          "error: {}: cannot move its top-level statements into a record/replay wrapper \
           (a statement range falls outside the file); run it with plain `sumu run` instead",
          disk.rel
        );
        return Err(ExitCode::from(2));
      };
      if !body.is_empty() {
        body.push('\n');
      }
      body.push_str(statement);
    }
    let mut text = disk.text.clone();
    for &(start, end) in ranges.iter().rev() {
      text.replace_range(start .. end, "");
    }
    let function = wrapper_name(&text);
    let row = togi_types::EffectRow {
      effects,
      vars: Vec::new(),
    }
    .display();
    if !text.is_empty() && !text.ends_with('\n') {
      text.push('\n');
    }
    let _ = write!(
      text,
      "\nexport fn {function}() -> (){} {{\n{body}\n()\n}}\n",
      if row.is_empty() {
        String::new()
      } else {
        format!(" with {row}")
      },
    );
    wrappers.push(Wrapper {
      file_index,
      function,
    });
    texts.push(text);
  }
  let db = togi_db::Database::default();
  let mut out_files = Vec::with_capacity(files.len());
  let mut out_ids = Vec::with_capacity(files.len());
  for (disk, text) in files.iter().zip(texts) {
    out_ids.push(togi_db::SourceFile::new(
      &db,
      disk.rel.clone(),
      text.clone(),
      disk.kind,
    ));
    out_files.push(DiskFile {
      rel: disk.rel.clone(),
      text,
      kind: disk.kind,
    });
  }
  Ok(Transformed {
    db,
    files: out_files,
    file_ids: out_ids,
    wrappers,
  })
}

/// The `Task` handler the generated runner uses in both modes
/// (mirroring `packages/std`'s `taskHandler`): tasks run on the
/// event loop, and nothing catches the rejection of a spawned task,
/// so Node reports it and exits with code 1.
const TASK_HANDLER_JS: &str = r"
  const maxTimeoutMs = 2147483647;
  const waitMs = async ms => {
    let remaining = ms;
    do {
      const step = Math.min(remaining, maxTimeoutMs);
      await new Promise(resolve => { setTimeout(resolve, step); });
      remaining -= step;
    } while (remaining > 0);
  };
  const startTask = async task => task(new AbortController().signal);
  const liveTask = {
    sleep: async ms => {
      if (!Number.isFinite(ms) || ms < 0) {
        throw new RangeError('sleep: ms must be finite and >= 0, got ' + ms);
      }
      await waitMs(ms);
    },
    spawn: task => { void startTask(task); },
    all: async tasks => Promise.all(tasks.map(startTask)),
    race: async tasks => {
      if (tasks.length === 0) { throw new RangeError('race: at least one task is required'); }
      return Promise.race(tasks.map(startTask));
    },
    allMap: async (items, f) => Promise.all(items.map(async item => f(item))),
  };
";

/// The recording handler set for the generated runner (live sources
/// wrapped with trace appends; see the module docs). `tracePath`
/// is a JS string literal.
fn recording_handlers_js(trace_path: &str) -> String {
  format!(
    r"
const TRACE_PATH = {trace_path};
writeFileSync(TRACE_PATH, '');
const recordFailure = (effect, op, args, error) => {{
  appendFileSync(TRACE_PATH, JSON.stringify({{
    args: args,
    effect: effect,
    error: error instanceof Error
      ? {{ message: error.message, name: error.name }}
      : {{ message: String(error), name: 'Error' }},
    op: op,
  }}) + '\n');
}};
const recordCall = (effect, op, args, result) => {{
  appendFileSync(TRACE_PATH, JSON.stringify({{
    args: args,
    effect: effect,
    op: op,
    result: result === undefined ? null : result,
  }}) + '\n');
}};
const randomInt = (min, max) => {{
  const lo = Math.ceil(min);
  const hi = Math.floor(max);
  if (!Number.isFinite(lo) || !Number.isFinite(hi) || hi < lo) {{
    throw new RangeError('randomInt: empty range ' + min + '..' + max);
  }}
  const result = lo + Math.floor(Math.random() * (hi - lo + 1));
  recordCall('Random', 'randomInt', [min, max], result);
  return result;
}};
const handlers = {{
  Clock: {{
    now: () => {{
      const result = Date.now();
      recordCall('Clock', 'now', [], result);
      return result;
    }},
    sleep: async ms => {{
      if (!Number.isFinite(ms)) {{ throw new RangeError('sleep: ms must be finite, got ' + ms); }}
      await waitMs(ms);
      recordCall('Clock', 'sleep', [ms], null);
    }},
  }},
  Console: {{
    log: message => console.log(message),
    warn: message => console.warn(message),
    error: message => console.error(message),
  }},
  Net: {{
    fetch: async url => {{
      let result;
      try {{
        result = await (await fetch(url)).text();
      }} catch (error) {{
        recordFailure('Net', 'fetch', [url], error);
        throw error;
      }}
      recordCall('Net', 'fetch', [url], result);
      return result;
    }},
  }},
  Random: {{ randomInt }},
  Task: {{
    ...liveTask,
    sleep: async ms => {{
      await liveTask.sleep(ms);
      recordCall('Task', 'sleep', [ms], null);
    }},
  }},
}};
"
  )
}

/// Reads and checks a trace file (mirroring `parseTrace` and
/// `hasValidOutcome` in `packages/std/src/record-replay.ts`): a
/// malformed line, or an outcome its operation cannot have, stops the
/// run before the program starts.
const READ_TRACE_JS: &str = r"
const hasValidOutcome = ({ args, effect, error, op, result }) => {
  const call = effect + '.' + op;
  if (error !== undefined) { return call === 'Net.fetch'; }
  switch (call) {
    case 'Clock.now': return Number.isFinite(result);
    case 'Clock.sleep':
    case 'Task.sleep': return result === null;
    case 'Net.fetch': return typeof result === 'string';
    case 'Random.randomInt': return Number.isInteger(result) && result >= args[0] && result <= args[1];
    // No handler makes this call, so no program sees its result.
    default: return true;
  }
};
const readTrace = path => {
  const traceText = readFileSync(path, 'utf8');
  const traceEntries = [];
  const lines = traceText.split('\n');
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index].trim();
    if (line === '') { continue; }
    let parsed;
    try { parsed = JSON.parse(line); } catch {
      throw new Error('invalid trace line ' + (index + 1) + ': not JSON: ' + line);
    }
    if (parsed === null || typeof parsed !== 'object'
      || typeof parsed.effect !== 'string' || typeof parsed.op !== 'string'
      || !Array.isArray(parsed.args) || ('result' in parsed) === ('error' in parsed)
      || ('error' in parsed && (parsed.error === null || typeof parsed.error !== 'object'
        || typeof parsed.error.message !== 'string' || typeof parsed.error.name !== 'string'))) {
      throw new Error('invalid trace line ' + (index + 1) + ': expected an object with effect, op, args and either result or error: ' + line);
    }
    if (!hasValidOutcome(parsed)) {
      throw new Error('invalid trace line ' + (index + 1) + ': not a possible outcome of its operation: ' + line);
    }
    traceEntries.push(parsed);
  }
  return traceEntries;
};
";

/// The replaying handler set for the generated runner (trace only;
/// see the module docs). `tracePath` is a JS string literal.
fn replaying_handlers_js(trace_path: &str) -> String {
  format!(
    r"
const TRACE_PATH = {trace_path};
const traceEntries = readTrace(TRACE_PATH);
let traceCursor = 0;
let firstDivergence;
const describeCall = (effect, op, args) => effect + '.' + op + '(' + JSON.stringify(args) + ')';
const describeEntry = entry => describeCall(entry.effect, entry.op, entry.args);
const divergence = call => {{
  const entry = traceEntries[traceCursor];
  const error = new Error('replay divergence at trace index ' + traceCursor + (entry === undefined
    ? ': trace exhausted, program called ' + call + ' but no recorded call remains'
    : ': expected ' + describeEntry(entry) + ', got ' + call));
  firstDivergence ??= error;
  return error;
}};
const traceWaiting = [];
const wakeNext = () => {{
  const entry = traceEntries[traceCursor];
  const position = entry === undefined
    ? -1
    : traceWaiting.findIndex(waiter => waiter.call === describeEntry(entry));
  if (position < 0) {{ return; }}
  const [waiter] = traceWaiting.splice(position, 1);
  traceCursor += 1;
  if (entry.error === undefined) {{
    waiter.resolve(entry.result);
  }} else {{
    const error = new Error(entry.error.message);
    error.name = entry.error.name;
    waiter.reject(error);
  }}
  scheduleWake();
}};
const scheduleWake = () => {{
  if (traceWaiting.length > 0) {{ setImmediate(wakeNext); }}
}};
const takeTrace = (effect, op, args) => {{
  const call = describeCall(effect, op, args);
  const entry = traceEntries[traceCursor];
  if (entry === undefined || describeEntry(entry) !== call) {{ throw divergence(call); }}
  traceCursor += 1;
  scheduleWake();
  return entry.result;
}};
// A call that waits takes its entry once every earlier entry is
// consumed and what they unblocked has settled, so concurrent tasks
// wake in the recorded order without waiting in real time.
const takeTraceInTurn = async (effect, op, args) => {{
  const call = describeCall(effect, op, args);
  const recorded = traceEntries.slice(traceCursor).filter(entry => describeEntry(entry) === call).length;
  if (recorded <= traceWaiting.filter(waiter => waiter.call === call).length) {{ throw divergence(call); }}
  return new Promise((resolve, reject) => {{
    traceWaiting.push({{ call, reject, resolve }});
    scheduleWake();
  }});
}};
const handlers = {{
  Clock: {{
    now: () => takeTrace('Clock', 'now', []),
    sleep: async ms => {{ await takeTraceInTurn('Clock', 'sleep', [ms]); }},
  }},
  Console: {{
    log: message => console.log(message),
    warn: message => console.warn(message),
    error: message => console.error(message),
  }},
  Net: {{ fetch: url => takeTraceInTurn('Net', 'fetch', [url]) }},
  Random: {{ randomInt: (min, max) => takeTrace('Random', 'randomInt', [min, max]) }},
  Task: {{
    ...liveTask,
    sleep: async ms => {{ await takeTraceInTurn('Task', 'sleep', [ms]); }},
  }},
}};
// Checked once nothing is left to run, not when the entry returns:
// spawned tasks and the losers of a race may still be running then.
process.once('beforeExit', () => {{
  if (firstDivergence !== undefined) {{
    console.error(firstDivergence.message);
    process.exit(1);
  }}
  if (traceCursor < traceEntries.length) {{
    const next = traceEntries[traceCursor];
    console.error('replay divergence: ' + (traceEntries.length - traceCursor)
      + ' recorded call(s) unconsumed at end of replay (next: '
      + describeEntry(next)
      + (traceWaiting.length > 0 ? '; the program is waiting for ' + traceWaiting[0].call : '') + ')');
    process.exit(1);
  }}
}});
"
  )
}

/// Renders the generated runner: handlers, one import per wrapper
/// file (in sorted order), and one awaited wrapper call per file.
fn render_runner(
  wrappers: &[Wrapper],
  files: &[DiskFile],
  mode: &RecordReplay,
  trace_abs: &Path,
) -> String {
  let trace_js = json_string(&trace_abs.to_string_lossy());
  let mut runner =
    String::from("import { appendFileSync, readFileSync, writeFileSync } from 'node:fs';\n");
  runner.push_str(TASK_HANDLER_JS);
  if mode.is_record() {
    runner.push_str(&recording_handlers_js(&trace_js));
  } else {
    runner.push_str(READ_TRACE_JS);
    runner.push_str(&replaying_handlers_js(&trace_js));
  }
  let _ = writeln!(runner, "const sumuModules = [];");
  for wrapper in wrappers {
    let Some(disk) = files.get(wrapper.file_index) else {
      continue;
    };
    let js_rel = Path::new(&disk.rel).with_extension("js");
    let _ = writeln!(
      runner,
      "sumuModules.push(await import('./{}'));",
      js_rel.to_string_lossy().replace('\\', "/")
    );
  }
  for (index, wrapper) in wrappers.iter().enumerate() {
    let _ = writeln!(
      runner,
      "await sumuModules[{index}].{} (handlers);",
      wrapper.function
    );
  }
  runner
}

/// Whether recording may truncate `path`: nothing is there yet, or an
/// earlier trace is.
///
/// A togi source path is refused outright, since an empty source would
/// pass for the trace of a run that made no calls. A device such as
/// `/dev/null` has no contents to lose.
fn check_record_target(path: &Path) -> Result<(), String> {
  if !path.parent().is_some_and(Path::is_dir) {
    return Err("its directory does not exist".to_owned());
  }
  let is_source = path
    .extension()
    .and_then(|ext| ext.to_str())
    .is_some_and(|ext| togi_syntax::FileKind::from_extension(ext).is_some());
  if is_source {
    return Err("it is a togi source path".to_owned());
  }
  match fs::metadata(path) {
    Ok(metadata) if metadata.is_dir() => return Err("it is a directory".to_owned()),
    Ok(metadata) if !metadata.is_file() => return Ok(()),
    Ok(_) => {},
    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
    Err(error) => return Err(error.to_string()),
  }
  let file = fs::File::open(path).map_err(|error| error.to_string())?;
  for line in io::BufReader::new(file).lines() {
    let is_entry = match line {
      Ok(line) => line.trim().is_empty() || is_trace_entry(&line),
      Err(error) if error.kind() == io::ErrorKind::InvalidData => false,
      Err(error) => return Err(error.to_string()),
    };
    if !is_entry {
      return Err("the existing file is not a trace; move or delete it first".to_owned());
    }
  }
  Ok(())
}

/// Whether `line` has the shape the replaying runner accepts.
fn is_trace_entry(line: &str) -> bool {
  serde_json::from_str::<serde_json::Value>(line).is_ok_and(|entry| {
    entry["effect"].is_string()
      && entry["op"].is_string()
      && entry["args"].is_array()
      && entry.get("result").is_some()
  })
}

/// `sumu run --record/--replay <trace> <file>`: compiles `file`
/// with its top-level statements moved into wrapper functions and
/// runs them under the recording resp. replaying handlers.
pub fn run_file_record_replay(file: &Path, args: &[String], mode: &RecordReplay) -> ExitCode {
  let trace_abs = absolute_normalized(mode.trace_path());
  if mode.is_record() {
    if let Err(reason) = check_record_target(&trace_abs) {
      eprintln!(
        "error: cannot record trace to {}: {reason}",
        trace_abs.display()
      );
      return ExitCode::from(2);
    }
  } else if !trace_abs.is_file() {
    eprintln!(
      "error: cannot replay trace {}: no such file",
      trace_abs.display()
    );
    return ExitCode::from(2);
  }

  let (loaded, entry) = match single_package(file) {
    Ok(found) => found,
    Err(code) => return code,
  };
  let loaded_db = loaded.db;
  let loaded_files = loaded.files;
  let loaded_ids = loaded.file_ids;
  let abs_paths: Vec<PathBuf> = loaded_files
    .iter()
    .map(|f| normalize_path(&entry.dir.join(&f.rel)))
    .collect();
  let (disk_files, file_ids, common_root) = togi_cli::workspace::rebase_to_common_ancestor(
    &loaded_db,
    &loaded_files,
    &loaded_ids,
    &abs_paths,
  );
  let entry_rel = mirror_rel(&entry.abs, &common_root);
  let (sorted_files, sorted_ids) = sorted_package(&disk_files, &file_ids);
  let source_package = togi_db::Package::new(
    &loaded_db,
    common_root.to_string_lossy().into_owned(),
    sorted_ids.clone(),
  );
  let transformed = match transform_package(&loaded_db, source_package, &sorted_files, &sorted_ids)
  {
    Ok(transformed) => transformed,
    Err(code) => return code,
  };
  let package = togi_db::Package::new(
    &transformed.db,
    common_root.to_string_lossy().into_owned(),
    transformed.file_ids.clone(),
  );
  let mut sink = DiagSink::Stderr;
  if report_build_gate(
    &transformed.db,
    package,
    &transformed.files,
    &transformed.file_ids,
    &common_root,
    &mut sink,
  ) {
    return ExitCode::FAILURE;
  }
  if transformed.wrappers.is_empty() {
    eprintln!(
      "error: {} has no top-level statements to record/replay; \
       use plain `sumu run` instead",
      file.display()
    );
    return ExitCode::from(2);
  }
  let temp = match prepare_temp(&common_root) {
    Ok(temp) => temp,
    Err(code) => return code,
  };
  let _entry_js = match emit_package_and_link(EmitRequest {
    db: &transformed.db,
    package,
    files: &transformed.files,
    file_ids: &transformed.file_ids,
    entry_rel: &entry_rel,
    temp: temp.path(),
    test_mode: false,
    base_dir: &common_root,
  }) {
    Ok(path) => path,
    Err(code) => return code,
  };
  let runner = render_runner(&transformed.wrappers, &transformed.files, mode, &trace_abs);
  let runner_path = temp.path().join("__sumu_record_replay_runner.js");
  if let Err(error) = write_output(&runner_path, &runner) {
    togi_cli::report::print_error(format!("cannot write {}", runner_path.display()), error);
    return ExitCode::from(2);
  }
  run_node(&runner_path, args)
}
