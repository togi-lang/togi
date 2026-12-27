use std::{
  collections::{BTreeMap, BTreeSet},
  fmt::Write as _,
  path::Path,
  process::ExitCode,
};

use togi_cli::{
  json::{DiagSink, json_string, report_build_gate},
  workspace::{DiskFile, write_output},
};

use super::{
  TestOptions,
  doctest::{SkippedDoctest, collect_doctests, collect_skipped_doctests},
  node_exec::{finish_captured_run, run_node_captured_timeout, run_node_json},
  snapshots::{
    SnapshotSite,
    build_transformed_package_with,
    collect_snapshot_sites,
    run_snapshot_update,
    snapshot_channel_path,
  },
};
use crate::{
  proptest::{
    FUZZ_CASES,
    PROPERTY_CASES,
    collect_contract_tests,
    collect_property_tests,
    render_contract_tests,
    render_prop_tests,
  },
  run::{EmitRequest, emit_package_and_link, prepare_temp},
};

pub fn report_unhandled_test_effects(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  filter: Option<&str>,
) -> bool {
  let mut reported = false;
  for (disk, file_id) in files.iter().zip(file_ids) {
    let tree = togi_hir::module_item_tree(db, *file_id);
    for item in &tree.items {
      let togi_hir::Item::Function(item) = item else {
        continue;
      };
      if !item.is_test {
        continue;
      }
      if filter.is_some_and(|pattern| !item.name.contains(pattern)) {
        continue;
      }
      let row = togi_types::fn_effect_row(db, package, *file_id, item.id);
      // The `std` prelude effects (ADR-0016/0030) are supplied by the
      // runner's seeded handlers (see `render_runner`); the natives
      // need none. Only a declared custom effect stays unhandled.
      let custom: Vec<String> = row
        .sorted_effects()
        .iter()
        .filter(|app| !app.is_native() && app.decl.module != "core")
        .map(togi_types::EffectApp::display)
        .collect();
      if !custom.is_empty() {
        eprintln!(
          "error: {}: test `{}` performs unhandled effect(s) {} \
           ('sumu test' supplies no handlers; handle the effect inside the test)",
          disk.rel,
          item.name,
          custom.join(", ")
        );
        reported = true;
      }
    }
  }
  reported
}

/// The seeded `std` handlers the generated runner passes to every
/// test function (ADR-0016/0030/0032): `Random` reproducible from a
/// seed derived exactly like the property seeds (FNV-1a over
/// `<test name>#<case index>`, mixed with `--seed` when given —
/// except a `--seed` replaying a printed default case seed (the
/// `Rotate` case in `proptest`): there the default derivation for
/// the replayed case is used unchanged, so handler draws reproduce
/// the original run exactly),
/// `Net` refusing by default, `Clock`/`Task` on a virtual clock the
/// seeded scheduler advances, and `Console` captured.
/// `Task` mirrors `packages/std`'s `createTestTaskHandler`: starting
/// a task and waking a sleeper are events, one runs at a time, the
/// seed chooses among events due at the same virtual time, and
/// virtual time jumps to the next one (no timers; `setImmediate`
/// only yields until the promise jobs have drained). When the test
/// function ends, `sumuInvoke` lets the spawned tasks that are ready
/// at the current virtual time run and drops later wake-ups. The
/// failure of a spawned task does not by itself fail the test; it is
/// reported on stderr. Test functions whose rows need no evidence
/// ignore the extra argument.
const STD_HANDLERS_JS: &str = r"const sumuFinish = Symbol('sumuFinish');
async function sumuInvoke(fn, args, handlers, report) {
  const lateBefore = sumuLateFailures.length;
  let result;
  let primary = null;
  let hasPrimary = false;
  try {
    result = await fn(...args, handlers);
  } catch (error) {
    primary = error;
    hasPrimary = true;
  }
  try {
    const failures = await handlers[sumuFinish]();
    if (report) {
      for (const error of failures) {
        const message = error && error.message ? error.message : String(error);
        process.stderr.write('sumu: ' + sumuCurrentTest + ': a spawned task failed: ' + message + '\n');
      }
    }
  } catch (error) {
    if (!hasPrimary) { primary = error; hasPrimary = true; }
  }
  // A failure that arrives after the test body returns (a timer or
  // an unawaited rejection scheduled by the test) still fails this
  // invocation (audit A8): flush the real event loop briefly so
  // such callbacks run while they can still be attributed here.
  await sumuFlushLateTimers();
  const late = sumuLateFailures.splice(lateBefore);
  if (hasPrimary) { throw primary; }
  if (late.length > 0) { throw new Error(late[0].message); }
  return result;
}
function sumuRandomSource(seed) {
  let state = seed === 0 ? 0x9e3779b9 : seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
function sumuMakeStdHandlers(seedText, ignoreSeedOption) {
  const encoder = new TextEncoder();
  let hash = 0xcbf29ce484222325n;
  for (const byte of encoder.encode(seedText)) {
    hash ^= BigInt(byte);
    hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  if (!ignoreSeedOption && sumuSeedOption !== null) {
    // Hash the full decimal seed string, never a truncated numeric
    // form, so distinct u64 seeds (0 vs 2^32) do not alias in the low
    // 32 bits. The no-seed path above is untouched, keeping default
    // Random sequences byte-identical.
    for (const byte of encoder.encode(String(sumuSeedOption))) {
      hash ^= BigInt(byte);
      hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
    }
  }
  const nextRandom = sumuRandomSource(Number(hash & 0xffffffffn));
  // The scheduler draws from its own sequence, so running tasks does
  // not change what `Random` yields.
  const nextChoice = sumuRandomSource(Number(hash >> 32n));
  let virtualNow = 0;
  const consoleEntries = [];
  const events = [];
  let idle = null;
  let active = false;
  let finishing = false;
  let finished = false;
  const step = () => {
    let due = Infinity;
    for (const event of events) { due = Math.min(due, event.due); }
    if (events.length === 0 || (finishing && due > virtualNow)) {
      active = false;
      if (idle !== null) { idle(); }
      return;
    }
    const ready = events.filter(event => event.due === due);
    const chosen = ready[ready.length === 1 ? 0 : Math.floor(nextChoice() * ready.length)];
    events.splice(events.indexOf(chosen), 1);
    virtualNow = due;
    chosen.run();
    setImmediate(step);
  };
  const activate = () => {
    if (!active) { active = true; setImmediate(step); }
  };
  const addEvent = (delay, run) => {
    const event = { due: virtualNow + delay, run };
    if (!finished) { events.push(event); activate(); }
    return () => {
      const index = events.indexOf(event);
      if (index >= 0) { events.splice(index, 1); }
    };
  };
  const startTask = task => {
    let cancel;
    const promise = new Promise((resolve, reject) => {
      cancel = addEvent(0, () => { (async () => task())().then(resolve, reject); });
    });
    return { cancel, promise };
  };
  const runTasks = async (tasks, settle) => {
    const started = tasks.map(startTask);
    try {
      return await settle(started.map(entry => entry.promise));
    } finally {
      for (const entry of started) { entry.cancel(); }
    }
  };
  const spawnFailures = [];
  return {
    Clock: { now: () => virtualNow },
    Console: {
      log: message => { consoleEntries.push(message); },
      error: message => { consoleEntries.push(message); },
      warn: message => { consoleEntries.push(message); },
    },
    Random: {
      randomInt: (min, max) => {
        const lo = Math.ceil(min);
        const hi = Math.floor(max);
        if (!Number.isFinite(lo) || !Number.isFinite(hi) || hi < lo) {
          throw new RangeError('randomInt: empty range ' + min + '..' + max);
        }
        return lo + Math.floor(nextRandom() * (hi - lo + 1));
      },
    },
    Net: {
      fetch: async url => {
        throw new Error('Net effect refused: sumu test supplies no network handler (fetch not available): ' + url);
      },
    },
    Task: {
      sleep: async ms => {
        if (!Number.isFinite(ms) || ms < 0) {
          throw new RangeError('sleep: ms must be finite and >= 0, got ' + ms);
        }
        await new Promise(resolve => { addEvent(ms, resolve); });
      },
      spawn: task => {
        startTask(task).promise.catch(error => { spawnFailures.push(error); });
      },
      all: tasks => runTasks(tasks, promises => Promise.all(promises)),
      race: async tasks => {
        if (tasks.length === 0) { throw new RangeError('race: at least one task is required'); }
        return runTasks(tasks, promises => Promise.race(promises));
      },
      allMap: (items, f) => runTasks(items.map(item => () => f(item)), promises => Promise.all(promises)),
    },
    [sumuFinish]: async () => {
      finishing = true;
      if (active) { await new Promise(resolve => { idle = resolve; }); }
      finished = true;
      return spawnFailures;
    },
  };
}
function sumuPropSeed(testName, caseIndex) {
  const encoder = new TextEncoder();
  let hash = 0xcbf29ce484222325n;
  for (const byte of encoder.encode(testName + '#' + caseIndex)) {
    hash ^= BigInt(byte);
    hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return hash;
}
function sumuRotateStart(testName, caseCount) {
  if (sumuSeedOption === null) { return -1; }
  const target = Number(sumuSeedOption);
  for (let index = 0; index < caseCount; index += 1) {
    if (Number(sumuPropSeed(testName, index)) === target) { return index; }
  }
  return -1;
}
function sumuCaseHandlers(testName, caseIndex, caseCount) {
  const rotateStart = sumuRotateStart(testName, caseCount);
  if (rotateStart < 0) {
    return sumuMakeStdHandlers(testName + '#' + caseIndex, false);
  }
  const effective = caseCount > 0 ? (rotateStart + caseIndex) % caseCount : rotateStart;
  return sumuMakeStdHandlers(testName + '#' + effective, true);
}
";

/// The greedy counterexample shrinker embedded in the runner: for a
/// failing case it substitutes each parameter with smaller entries
/// from that parameter's Rust-rendered shrink pool (smallest first),
/// re-invoking the test with freshly seeded handlers each trial, and
/// keeps a substitution only while the failure reproduces (a `false`
/// return for bool property tests, a throw otherwise; for
/// contract-derived tests a case skipped by the tested function's
/// own `requires`/parameter refinement never counts as failing —
/// matched exactly against that function's name, so a callee's
/// violated precondition is a real failure, not a skip). Passes
/// repeat until no substitution is accepted, bounded by a fixed
/// trial budget, so shrinking is
/// deterministic. Seed semantics: the printed seed stays the
/// ORIGINAL failing case's seed (replaying it reruns that case and
/// re-shrinks deterministically to the same line), while the printed
/// counterexample is the shrunk one. After the pool passes, a bare
/// `Int` parameter (detected from its pool: every entry a bare
/// integer, which is exactly the `Int` pool's shape — `Number` pools
/// carry fractions and nested/`Option` pools are not bare numbers)
/// gets a numeric phase: probe a few bounds for a non-failing value
/// (`0`, the half, the toward-zero neighbour, the away neighbour,
/// `1`, `-1`), then binary-search between that passing bound and the
/// failing value to an adjacent pass/fail pair. The search assumes
/// nothing about monotonicity — on a non-monotone predicate it still
/// ends at *some* adjacent failing boundary — and the adopted value
/// is re-verified failing before it is reported, so a passing value
/// is never printed as a counterexample. Evaluations are bounded
/// twice over: the shared trial budget, plus a per-parameter cap of
/// 32 (probes + search + the final re-verification), so adversarial
/// predicates cannot make shrinking run away. All other parameter
/// shapes keep the pool-only behaviour unchanged.
const SHRINK_JS: &str = r"
function sumuValueKey(value) {
  return value === undefined ? 'undefined' : JSON.stringify(value);
}
function sumuIsPreconditionSkip(message, fnName) {
  const requiresPrefix = 'contract violation: requires in ';
  if (message.startsWith(requiresPrefix)) {
    const rest = message.slice(requiresPrefix.length);
    return rest === fnName || rest.startsWith(fnName + ' (');
  }
  const refinementPrefix = 'refinement violation: parameter ';
  if (message.startsWith(refinementPrefix)) {
    return fnName !== null && message.endsWith(' in ' + fnName);
  }
  return false;
}
async function sumuTrialOutcome(fn, args, makeHandlers, kind, fnName) {
  try {
    const result = await sumuInvoke(fn, args, makeHandlers(), false);
    return { failed: kind === 'bool' && result === false, message: null };
  } catch (error) {
    const message = error && error.message ? error.message : String(error);
    if (kind === 'contract' && sumuIsPreconditionSkip(message, fnName)) {
      return { failed: false, message: message };
    }
    return { failed: true, message: message };
  }
}
async function sumuShrinkCounterexample(fn, args, argDisplays, shrink, shrinkDisplays, makeHandlers, kind, originalMessage, fnName) {
  const pools = shrink || [];
  const displayPools = shrinkDisplays || [];
  let current = args.slice();
  let displays = (argDisplays || args.map(() => '')).slice();
  let message = originalMessage;
  let indexes = current.map((value, param) => {
    const pool = pools[param] || [];
    const key = sumuValueKey(value);
    const at = pool.findIndex(candidate => sumuValueKey(candidate) === key);
    return at < 0 ? pool.length : at;
  });
  let budget = 200;
  let improved = true;
  while (improved && budget > 0) {
    improved = false;
    for (let param = 0; param < current.length && budget > 0; param += 1) {
      const pool = pools[param] || [];
      const poolDisplays = displayPools[param] || [];
      for (let candidate = 0; candidate < indexes[param] && budget > 0; candidate += 1) {
        budget -= 1;
        const trial = current.slice();
        trial[param] = pool[candidate];
        const outcome = await sumuTrialOutcome(fn, trial, makeHandlers, kind, fnName);
        if (outcome.failed) {
          current = trial;
          if (poolDisplays[candidate] !== undefined) { displays[param] = poolDisplays[candidate]; }
          indexes[param] = candidate;
          message = outcome.message;
          improved = true;
          break;
        }
      }
    }
  }
  for (let param = 0; param < current.length && budget > 0; param += 1) {
    const pool = pools[param] || [];
    const poolDisplays = displayPools[param] || [];
    const startValue = current[param];
    const isBareIntPool = pool.length > 0 && pool.every(value => typeof value === 'number' && Number.isInteger(value));
    if (!isBareIntPool || typeof startValue !== 'number' || !Number.isSafeInteger(startValue)) {
      continue;
    }
    // Display template for a wrapped bare Int (a newtype): borrow the
    // `Wrapper(<value>)` spelling from a pool entry, else plain digits.
    let displayPrefix = '';
    let displaySuffix = '';
    for (let i = 0; i < pool.length; i += 1) {
      const display = poolDisplays[i];
      if (typeof display !== 'string') { continue; }
      const needle = '(' + String(pool[i]) + ')';
      const at = display.indexOf(needle);
      if (at >= 0) {
        displayPrefix = display.slice(0, at + 1);
        displaySuffix = display.slice(at + needle.length - 1);
        break;
      }
    }
    let failing = startValue;
    let passing = null;
    let numericBudget = 32;
    const sign = failing < 0 ? -1 : 1;
    const probes = [];
    const addProbe = value => {
      if (Number.isSafeInteger(value) && value !== startValue && !probes.includes(value)) {
        probes.push(value);
      }
    };
    addProbe(0);
    addProbe(Math.trunc(startValue / 2));
    addProbe(startValue - sign);
    addProbe(startValue + sign);
    addProbe(1);
    addProbe(-1);
    for (const probe of probes) {
      if (probe === failing || budget <= 0 || numericBudget <= 1) { continue; }
      budget -= 1;
      numericBudget -= 1;
      const trial = current.slice();
      trial[param] = probe;
      const outcome = await sumuTrialOutcome(fn, trial, makeHandlers, kind, fnName);
      if (outcome.failed) {
        if (Math.abs(probe) < Math.abs(failing)) { failing = probe; }
      } else {
        passing = probe;
        break;
      }
    }
    while (passing !== null && Math.abs(failing - passing) > 1 && budget > 0 && numericBudget > 1) {
      const mid = passing + Math.trunc((failing - passing) / 2);
      if (mid === passing || mid === failing) { break; }
      budget -= 1;
      numericBudget -= 1;
      const trial = current.slice();
      trial[param] = mid;
      const outcome = await sumuTrialOutcome(fn, trial, makeHandlers, kind, fnName);
      if (outcome.failed) {
        failing = mid;
      } else {
        passing = mid;
      }
    }
    if (failing === startValue || budget <= 0 || numericBudget <= 0) { continue; }
    budget -= 1;
    numericBudget -= 1;
    const trial = current.slice();
    trial[param] = failing;
    const outcome = await sumuTrialOutcome(fn, trial, makeHandlers, kind, fnName);
    if (!outcome.failed) { continue; }
    current[param] = failing;
    displays[param] = displayPrefix + String(failing) + displaySuffix;
    message = outcome.message;
  }
  return { displays: displays, message: message };
}
";

#[allow(
  clippy::too_many_lines,
  reason = "the runner is one generated JS program; splitting it would scatter the template"
)]
#[allow(
  clippy::too_many_arguments,
  reason = "the runner needs the package, filter/mode options, sites and snapshot channel together"
)]
pub fn render_runner(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  filter: Option<&str>,
  options: TestOptions,
  snapshot_sites: &[SnapshotSite],
  snapshot_channel: Option<&Path>,
) -> String {
  render_runner_with_doctest_skips(
    db,
    package,
    files,
    file_ids,
    filter,
    options,
    snapshot_sites,
    &[],
    snapshot_channel,
  )
}

/// The modules the generated runner must import: modules holding a
/// (filter-matching) `#[test]` or a testable contract, plus every
/// module transitively imported or re-exported by one of those.
/// Any other module is left unimported, so its top-level effects
/// never run during `sumu test`; a kept module's own static imports
/// still execute whatever they pull in. Indices are positions in
/// `files`/`file_ids`, which the runner's module list (and the
/// contract metadata's module indices) also use, so skipped modules
/// become `null` placeholders rather than being dropped.
fn executable_module_indices(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  filter: Option<&str>,
) -> BTreeSet<usize> {
  let by_rel: BTreeMap<String, usize> = files
    .iter()
    .enumerate()
    .map(|(index, file)| (normalize_module_rel(&file.rel), index))
    .collect();
  let mut kept = BTreeSet::new();
  let mut edges: Vec<Vec<usize>> = Vec::new();
  for (index, file_id) in file_ids.iter().enumerate() {
    let tree = togi_hir::module_item_tree(db, *file_id);
    let mut targets = Vec::new();
    for item in &tree.items {
      match item {
        togi_hir::Item::Function(item) => {
          let matches = filter.is_none_or(|pattern| item.name.contains(pattern));
          if matches && (item.is_test || has_testable_contract(db, package, *file_id, &tree, item))
          {
            kept.insert(index);
          }
        },
        togi_hir::Item::Import(item) =>
          if let Some(specifier) = &item.source {
            targets.push(specifier.clone());
          },
        togi_hir::Item::ExportNamed(item) =>
          if let Some(specifier) = &item.source {
            targets.push(specifier.clone());
          },
        togi_hir::Item::ExportAll(item) =>
          if let Some(specifier) = &item.source {
            targets.push(specifier.clone());
          },
        _ => {},
      }
    }
    let from_rel = files.get(index).map_or("", |file| file.rel.as_str());
    edges.push(
      targets
        .iter()
        .filter_map(|specifier| resolve_module_index(&by_rel, from_rel, specifier))
        .collect(),
    );
  }
  let mut stack: Vec<usize> = kept.iter().copied().collect();
  while let Some(index) = stack.pop() {
    if let Some(targets) = edges.get(index) {
      for &target in targets {
        if kept.insert(target) {
          stack.push(target);
        }
      }
    }
  }
  kept
}

/// Whether `item` is a function `collect_contract_tests` derives
/// cases for: a plain exported, non-test function with a
/// `requires`/`ensures` clause and an empty (pure) effect row. This
/// mirrors that collector's admission test at the runner seam; a
/// candidate whose parameter types generate no cases is still kept
/// (its skip entry is reported by the runner), never dropped.
fn has_testable_contract(
  db: &togi_db::Database,
  package: togi_db::Package,
  file_id: togi_db::SourceFile,
  tree: &togi_hir::ModuleItemTree,
  item: &togi_hir::FnItem,
) -> bool {
  if item.is_test
    || item.is_method()
    || !item.generic_params.is_empty()
    || !item.is_exported_value(tree)
  {
    return false;
  }
  let body = togi_hir::function_body_with_source_map(db, file_id, item.id).body;
  !(body.requires.is_empty() && body.ensures.is_empty())
    && togi_types::fn_effect_row(db, package, file_id, item.id).is_empty()
}

fn normalize_module_rel(rel: &str) -> String {
  rel
    .replace('\\', "/")
    .split('/')
    .filter(|segment| !matches!(*segment, "" | "."))
    .collect::<Vec<_>>()
    .join("/")
}

/// The index of the package file a relative `specifier` written in
/// `from_rel` names, trying the written path and the usual source
/// extensions / index files.
fn resolve_module_index(
  by_rel: &BTreeMap<String, usize>,
  from_rel: &str,
  specifier: &str,
) -> Option<usize> {
  if !specifier.starts_with("./") && !specifier.starts_with("../") {
    return None;
  }
  let from = normalize_module_rel(from_rel);
  let mut parts: Vec<&str> = from
    .rsplit_once('/')
    .map_or_else(Vec::new, |(dir, _)| dir.split('/').collect());
  for segment in specifier.split('/') {
    match segment {
      "" | "." => {},
      ".." => {
        parts.pop()?;
      },
      other => parts.push(other),
    }
  }
  let joined = parts.join("/");
  let mut candidates = vec![
    joined.clone(),
    format!("{joined}.tg"),
    format!("{joined}.tgx"),
    format!("{joined}/index.tg"),
    format!("{joined}/index.tgx"),
  ];
  if let Some(stem) = joined.strip_suffix(".js") {
    candidates.push(format!("{stem}.tg"));
    candidates.push(format!("{stem}.tgx"));
  }
  candidates
    .iter()
    .find_map(|candidate| by_rel.get(candidate).copied())
}

/// As [`render_runner`], additionally reporting each skipped
/// doctest spelling (S13) from inside the runner, exactly like
/// the existing contract/property skips: a `skip <name>: <reason>`
/// line in text mode, a `skipped` entry in `--json` mode, and no
/// change to the passed/failed counts.
#[allow(
  clippy::too_many_arguments,
  clippy::too_many_lines,
  reason = "the runner needs the package, the filter/mode options and both site lists; the runner is one generated JS program"
)]
pub(super) fn render_runner_with_doctest_skips(
  db: &togi_db::Database,
  package: togi_db::Package,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  filter: Option<&str>,
  options: TestOptions,
  snapshot_sites: &[SnapshotSite],
  skipped_doctests: &[SkippedDoctest],
  snapshot_channel: Option<&Path>,
) -> String {
  let executable = executable_module_indices(db, package, files, file_ids, filter);
  let mut imports = String::new();
  for (index, disk) in files.iter().enumerate() {
    // Skipped modules keep their slot as `null` so contract module
    // indices stay aligned, but are never imported.
    let entry = if executable.contains(&index) {
      let js_rel = Path::new(&disk.rel).with_extension("js");
      json_string(&format!(
        "./{}",
        js_rel.to_string_lossy().replace('\\', "/")
      ))
    } else {
      "null".to_owned()
    };
    let _ = writeln!(imports, "  {entry},");
  }
  let filter_js = filter.map_or_else(|| "null".to_owned(), json_string);
  let case_count = if options.fuzz {
    FUZZ_CASES
  } else {
    PROPERTY_CASES
  };
  let prop_js = render_prop_tests(&collect_property_tests(
    db,
    package,
    file_ids,
    filter,
    case_count,
    options.seed,
  ));
  let contract_js = render_contract_tests(&collect_contract_tests(
    db,
    package,
    file_ids,
    filter,
    options.seed,
  ));
  let fuzz_js = if options.fuzz { "true" } else { "false" };
  let snapshot_update_js = if options.update { "true" } else { "false" };
  let snapshot_expected_js = if options.update {
    // A flat watch list, not per-test: a `file:` site in a helper
    // fails under the calling test's name, so keying by the owning
    // function would miss it. `site.expected` is the decoded literal
    // (inline) or the existing snap contents — falling back to the
    // per-site sentinel when missing (file:) — computed at
    // collection, so already-matching file: snapshots pass during
    // `--update` and later sites in the same test stay reachable.
    let mut values: Vec<String> = Vec::new();
    for site in snapshot_sites {
      if !values.contains(&site.expected) {
        values.push(site.expected.clone());
      }
    }
    serde_json::to_string(&values).unwrap_or_else(|_| "[]".to_owned())
  } else {
    "[]".to_owned()
  };
  let seed_js = options
    .seed
    .map_or_else(|| "null".to_owned(), |seed| json_string(&seed.to_string()));
  let json_js = if options.json { "true" } else { "false" };
  let snapshot_channel_js = snapshot_channel.map_or_else(
    || "null".to_owned(),
    |channel| json_string(&channel.to_string_lossy()),
  );
  let doctest_skips_js = {
    let entries: Vec<String> = skipped_doctests
      .iter()
      .map(|skipped| {
        format!(
          "{{\"name\":{},\"message\":{}}}",
          json_string(&skipped.test_name),
          json_string(&skipped.reason)
        )
      })
      .collect();
    format!("[{}]", entries.join(","))
  };
  let std_js = format!("const sumuSeedOption = {seed_js};\n{STD_HANDLERS_JS}{SHRINK_JS}");
  let runner = format!(
    "import {{ appendFileSync as sumuAppendFileSync, writeSync as sumuWriteSync }} from 'node:fs';\n{prop_js}{contract_js}{std_js}const filter = {filter_js};\n\
     const fuzz = {fuzz_js};\n\
     const snapshotUpdate = {snapshot_update_js};\n\
     const sumuSnapshotChannel = {snapshot_channel_js};\n\
     const snapshotExpected = {snapshot_expected_js};\n\
     const jsonMode = {json_js};\n\
     const doctestSkips = {doctest_skips_js};\n\
     const testResults = [];\n\
     let sumuCurrentTest = 'loading test modules';\n\
     let sumuRunCompleted = false;\n\
     process.on('exit', () => {{\n\
       if (!sumuRunCompleted) {{\n\
         try {{ sumuWriteSync(2, 'sumu: test runner exited prematurely during ' + sumuCurrentTest + ' (no completion summary)\\n'); }} catch (ignored) {{}}\n\
       }}\n\
     }});\n\
     const sumuLateFailures = [];\n\
     function sumuRecordLateFailure(error) {{\n\
       const message = error && error.message ? error.message : String(error);\n\
       let name = sumuCurrentTest;\n\
       if (name.startsWith('test ')) {{ name = name.slice(5); }}\n\
       if (name.startsWith('contract test ')) {{ name = name.slice(14).split(' (')[0]; }}\n\
       sumuLateFailures.push({{ name: name, message: message }});\n\
     }}\n\
     process.on('uncaughtException', sumuRecordLateFailure);\n\
     process.on('unhandledRejection', sumuRecordLateFailure);\n\
     async function sumuFlushLateTimers() {{\n\
       for (let round = 0; round < 2; round += 1) {{\n\
         await new Promise(resolve => setTimeout(resolve, 0));\n\
         await new Promise(resolve => setImmediate(resolve));\n\
       }}\n\
     }}\n\
     const sumuRealLog = console.log.bind(console);\n\
     let sumuCapturedOutput = null;\n\
     function sumuFormatConsoleArg(arg) {{\n\
       if (typeof arg === 'string') {{ return arg; }}\n\
       try {{ const text = JSON.stringify(arg); if (text !== undefined) {{ return text; }} }} catch (ignored) {{}}\n\
       return String(arg);\n\
     }}\n\
     function sumuCaptureConsole(...args) {{\n\
       const line = args.map(sumuFormatConsoleArg).join(' ');\n\
       if (sumuCapturedOutput !== null) {{ sumuCapturedOutput.push(line); }} else {{ process.stderr.write(line + '\\n'); }}\n\
     }}\n\
     if (jsonMode) {{\n\
       console.log = sumuCaptureConsole;\n\
       console.info = sumuCaptureConsole;\n\
       console.warn = sumuCaptureConsole;\n\
       console.error = sumuCaptureConsole;\n\
       console.debug = sumuCaptureConsole;\n\
       console.dir = sumuCaptureConsole;\n\
       console.dirxml = sumuCaptureConsole;\n\
       console.table = sumuCaptureConsole;\n\
       console.count = sumuCaptureConsole;\n\
       console.countReset = sumuCaptureConsole;\n\
       console.timeLog = sumuCaptureConsole;\n\
       console.timeEnd = sumuCaptureConsole;\n\
       console.trace = sumuCaptureConsole;\n\
       console.assert = (...args) => {{ if (!args[0]) {{ sumuCaptureConsole(...(args.length > 1 ? args.slice(1) : ['Assertion failed'])); }} }};\n\
       console.group = (...args) => {{ if (args.length > 0) {{ sumuCaptureConsole(...args); }} }};\n\
       console.groupCollapsed = console.group;\n\
       console.clear = () => {{}};\n\
     }}\n\
     function sumuBeginCapture() {{ if (jsonMode) {{ sumuCapturedOutput = []; }} }}\n\
     function sumuPushResult(entry) {{\n\
       if (jsonMode && sumuCapturedOutput !== null && sumuCapturedOutput.length > 0) {{ entry.output = sumuCapturedOutput.join('\\n'); }}\n\
       sumuCapturedOutput = null;\n\
       testResults.push(entry);\n\
     }}\n\
     function emitSnapshotActual(name, message) {{\n\
       if (!snapshotUpdate || jsonMode || typeof message !== 'string' || sumuSnapshotChannel === null) {{ return; }}\n\
       const expecteds = snapshotExpected;\n\
       let best = null;\n\
       for (const expected of expecteds) {{\n\
         const prefix = 'inspect failed: expected ' + expected + ', got ';\n\
         if (message.startsWith(prefix) && (best === null || prefix.length > best.prefix.length)) {{\n\
           best = {{ expected: expected, prefix: prefix }};\n\
         }}\n\
       }}\n\
       if (best !== null) {{\n\
         try {{ sumuAppendFileSync(sumuSnapshotChannel, JSON.stringify({{ name: name, expected: best.expected, actual: message.slice(best.prefix.length) }}) + '\\n'); }} catch (ignored) {{}}\n\
       }}\n\
     }}\n\
     const modulePaths = [\n{imports}];\n\
     const modules = [];\n\
     for (const modulePath of modulePaths) {{\n\
       if (modulePath === null) {{ modules.push(null); continue; }}\n\
       sumuCurrentTest = 'loading module ' + modulePath;\n\
       modules.push(await import(modulePath));\n\
     }}\n\
     sumuCurrentTest = '(no test running)';\n\
     let passed = 0;\n\
     let failed = 0;\n\
     for (const mod of modules) {{\n\
       if (mod === null) {{ continue; }}\n\
       for (const [name, fn] of Object.entries(mod)) {{\n\
         if (!name.startsWith('$test_') || typeof fn !== 'function') {{\n\
           continue;\n\
         }}\n\
         const testName = name.slice('$test_'.length);\n\
         if (filter !== null && !testName.includes(filter)) {{\n\
           continue;\n\
         }}\n\
         const meta = Object.prototype.hasOwnProperty.call(propTests, testName) ? propTests[testName] : null;\n\
         if (meta !== null) {{\n\
           sumuCurrentTest = 'test ' + testName;\n\
           if (meta.skip !== null && meta.skip !== undefined) {{ if (jsonMode) {{ sumuPushResult({{ name: testName, status: 'skipped', message: meta.skip }}); }} else {{ console.log(`skip ${{testName}}: ${{meta.skip}}`); }} continue; }}\n\
           sumuBeginCapture();\n\
           let caseFailed = false;\n\
           for (let i = 0; i < meta.cases.length; i += 1) {{\n\
             try {{\n\
               const result = await sumuInvoke(fn, meta.cases[i], sumuCaseHandlers(testName, i, meta.cases.length), true);\n\
                if (meta.bool && result === false) {{\n\
                  failed += 1;\n\
                  caseFailed = true;\n\
                  const shrunk = await sumuShrinkCounterexample(fn, meta.cases[i], meta.argDisplays[i], meta.shrink, meta.shrinkDisplays, () => sumuCaseHandlers(testName, i, meta.cases.length), 'bool', null, null);\n\
                  const display = shrunk.displays.join(', ');\n\
                  if (jsonMode) {{\n\
                    const entry = {{ name: testName, status: 'failed', counterexample: display, seed: meta.seeds[i] }};\n\
                    if (shrunk.message !== null) {{ entry.message = shrunk.message; }}\n\
                    sumuPushResult(entry);\n\
                  }} else if (shrunk.message !== null) {{\n\
                    console.log(`FAIL ${{testName}} (counterexample: ${{display}}): ${{shrunk.message}} seed: ${{meta.seeds[i]}}`);\n\
                  }} else {{\n\
                    console.log(`FAIL ${{testName}} (counterexample: ${{display}}) seed: ${{meta.seeds[i]}}`);\n\
                  }}\n\
                  break;\n\
                }}\n\
             }} catch (error) {{\n\
               failed += 1;\n\
               caseFailed = true;\n\
                const message = error && error.message ? error.message : String(error);\n\
                const shrunk = await sumuShrinkCounterexample(fn, meta.cases[i], meta.argDisplays[i], meta.shrink, meta.shrinkDisplays, () => sumuCaseHandlers(testName, i, meta.cases.length), meta.bool ? 'bool' : 'throw', message, null);\n\
                const display = shrunk.displays.join(', ');\n\
                const failMessage = shrunk.message === null ? message : shrunk.message;\n\
                if (jsonMode) {{\n\
                  sumuPushResult({{ name: testName, status: 'failed', counterexample: display, seed: meta.seeds[i], message: failMessage }});\n\
                }} else {{\n\
                  console.log(`FAIL ${{testName}} (counterexample: ${{display}}): ${{failMessage}} seed: ${{meta.seeds[i]}}`);\n\
                }}\n\
                if (shrunk.message !== null) {{ emitSnapshotActual(testName, shrunk.message); }}\n\
               break;\n\
             }}\n\
           }}\n\
            if (!caseFailed) {{\n\
              if (jsonMode) {{\n\
                sumuPushResult({{ name: testName, status: 'passed' }});\n\
              }} else {{\n\
                console.log(fuzz ? `ok ${{testName}} (${{meta.cases.length}} cases, fuzz)` : `ok ${{testName}} (${{meta.cases.length}} cases)`);\n\
              }}\n\
              passed += 1;\n\
            }}\n\
           continue;\n\
         }}\n\
         sumuCurrentTest = 'test ' + testName;\n\
         sumuBeginCapture();\n\
         try {{\n\
           const result = await sumuInvoke(fn, [], sumuCaseHandlers(testName, 0, 1), true);\n\
           if (result === false) {{ throw new Error('test returned false'); }}\n\
            if (jsonMode) {{ sumuPushResult({{ name: testName, status: 'passed' }}); }} else {{ console.log(`ok ${{testName}}`); }}\n\
           passed += 1;\n\
         }} catch (error) {{\n\
           failed += 1;\n\
           const message = error && error.message ? error.message : String(error);\n\
            if (jsonMode) {{ sumuPushResult({{ name: testName, status: 'failed', message: message }}); }} else {{ console.log(`FAIL ${{testName}}: ${{message}}`); }}\n\
           emitSnapshotActual(testName, message);\n\
         }}\n\
       }}\n\
     }}\n\
     for (const skippedDoctest of doctestSkips) {{ if (jsonMode) {{ sumuPushResult({{ name: skippedDoctest.name, status: 'skipped', message: skippedDoctest.message }}); }} else {{ console.log(`skip ${{skippedDoctest.name}}: ${{skippedDoctest.message}}`); }} }}\n\
     for (const meta of contractTests) {{\n\
       if (filter !== null && !meta.fn.includes(filter)) {{\n\
         continue;\n\
       }}\n\
        if (meta.skip !== null) {{ if (jsonMode) {{ sumuPushResult({{ name: meta.name, status: 'skipped', message: meta.skip }}); }} else {{ console.log(`skip ${{meta.name}}: ${{meta.skip}} (no contract cases generated)`); }} continue; }}\n\
        const fn = modules[meta.module] ? modules[meta.module][meta.fn] : undefined;\n\
       if (typeof fn !== 'function') {{\n\
         continue;\n\
       }}\n\
       sumuCurrentTest = 'contract test ' + meta.name + ' (' + meta.fn + ')';\n\
       let ran = 0;\n\
       let caseFailed = false;\n\
       sumuBeginCapture();\n\
       for (let i = 0; i < meta.cases.length; i += 1) {{\n\
         try {{\n\
           await sumuInvoke(fn, meta.cases[i], sumuCaseHandlers(meta.name, i, meta.cases.length), true);\n\
           ran += 1;\n\
         }} catch (error) {{\n\
           const message = error && error.message ? error.message : String(error);\n\
           if (sumuIsPreconditionSkip(message, meta.fn)) {{\n\
             continue;\n\
           }}\n\
           failed += 1;\n\
           caseFailed = true;\n\
            const shrunk = await sumuShrinkCounterexample(fn, meta.cases[i], meta.argDisplays[i], meta.shrink, meta.shrinkDisplays, () => sumuCaseHandlers(meta.name, i, meta.cases.length), 'contract', message, meta.fn);\n\
            const display = shrunk.displays.join(', ');\n\
            const failMessage = shrunk.message === null ? message : shrunk.message;\n\
            if (jsonMode) {{ sumuPushResult({{ name: meta.name, status: 'failed', counterexample: display, seed: meta.seeds[i], message: failMessage }}); }} else {{ console.log(`FAIL ${{meta.name}} (counterexample: ${{display}}): ${{failMessage}} seed: ${{meta.seeds[i]}}`); }}\n\
            emitSnapshotActual(meta.name, failMessage);\n\
           break;\n\
         }}\n\
       }}\n\
        if (!caseFailed && ran > 0) {{\n\
          if (jsonMode) {{ sumuPushResult({{ name: meta.name, status: 'passed' }}); }} else {{ console.log(`ok ${{meta.name}} (${{ran}} cases)`); }}\n\
          passed += 1;\n\
       }} else if (!caseFailed) {{\n\
          failed += 1;\n\
          if (jsonMode) {{ sumuPushResult({{ name: meta.name, status: 'failed', message: \"0 cases ran (all generated cases were skipped by requires or parameter refinements)\" }}); }} else {{ console.log(`FAIL ${{meta.name}}: 0 cases ran (all generated cases were skipped by 'requires' or parameter refinements)`); }}\n\
       }}\n\
     }}\n\
      await sumuFlushLateTimers();\n\
      while (sumuLateFailures.length > 0) {{\n\
        const late = sumuLateFailures.shift();\n\
        failed += 1;\n\
        const existing = testResults.find(entry => entry.name === late.name && entry.status === 'passed');\n\
        if (existing !== undefined) {{\n\
          existing.status = 'failed';\n\
          existing.message = late.message;\n\
          passed -= 1;\n\
          if (!jsonMode) {{ console.log(`FAIL ${{late.name}}: ${{late.message}}`); }}\n\
        }} else if (jsonMode) {{\n\
          sumuPushResult({{ name: late.name, status: 'failed', message: late.message }});\n\
        }} else {{\n\
          console.log(`FAIL ${{late.name}}: ${{late.message}}`);\n\
        }}\n\
      }}\n\
      if (jsonMode) {{ sumuRealLog(JSON.stringify({{ tests: testResults, passed: passed, failed: failed }})); }} else {{ console.log(`${{passed}} passed, ${{failed}} failed`); }}\n\
     sumuRunCompleted = true;\n\
     process.exit(failed === 0 ? 0 : 1);\n"
  );
  runner
}

pub(super) fn run_tests(
  db: &togi_db::Database,
  files: &[DiskFile],
  file_ids: &[togi_db::SourceFile],
  origin_dir: &Path,
  filter: Option<&str>,
  options: TestOptions,
) -> ExitCode {
  if options.mutate {
    return crate::mutate::run_mutation_tests(db, files, file_ids, origin_dir, filter, options);
  }
  let original_package = togi_db::Package::new(
    db,
    origin_dir.to_string_lossy().into_owned(),
    file_ids.to_vec(),
  );
  let sites = collect_snapshot_sites(db, original_package, files, file_ids, origin_dir, filter);
  let doctests = collect_doctests(db, files, file_ids, filter);
  let skipped_doctests = collect_skipped_doctests(db, files, file_ids, filter);
  let transformed =
    build_transformed_package_with(files, &sites, origin_dir, options.update, None, &doctests);
  let (eff_db, eff_files, eff_ids): (&togi_db::Database, &[DiskFile], &[togi_db::SourceFile]) =
    transformed
      .as_ref()
      .map_or((db, files, file_ids), |transformed| {
        (&transformed.db, &transformed.files, &transformed.file_ids)
      });
  let package = togi_db::Package::new(
    eff_db,
    origin_dir.to_string_lossy().into_owned(),
    eff_ids.to_vec(),
  );
  let mut sink = DiagSink::Stderr;
  if report_build_gate(eff_db, package, eff_files, eff_ids, origin_dir, &mut sink)
    || report_unhandled_test_effects(eff_db, package, eff_files, eff_ids, filter)
  {
    return ExitCode::FAILURE;
  }
  let temp = match prepare_temp(origin_dir) {
    Ok(temp) => temp,
    Err(code) => return code,
  };
  let entry_rel = eff_files
    .first()
    .map_or("main.tg", |file| file.rel.as_str());
  if let Err(code) = emit_package_and_link(EmitRequest {
    db: eff_db,
    package,
    files: eff_files,
    file_ids: eff_ids,
    entry_rel,
    temp: temp.path(),
    test_mode: true,
    base_dir: origin_dir,
  }) {
    return code;
  }
  let snapshot_channel = options.update.then(|| snapshot_channel_path(temp.path()));
  let runner = render_runner_with_doctest_skips(
    eff_db,
    package,
    eff_files,
    eff_ids,
    filter,
    options,
    &sites,
    &skipped_doctests,
    snapshot_channel.as_deref(),
  );
  let runner_path = temp.path().join("run-tests.mjs");
  if let Err(error) = write_output(&runner_path, &runner) {
    togi_cli::report::print_error(format!("cannot write {}", runner_path.display()), error);
    return ExitCode::from(2);
  }
  if options.update {
    run_snapshot_update(
      &runner_path,
      files,
      &sites,
      origin_dir,
      filter,
      options,
      &doctests,
      snapshot_channel.as_deref(),
    )
  } else if options.json {
    run_node_json(&runner_path, Some(options.effective_timeout()))
  } else {
    // Captured, not inherited: see finish_captured_run.
    finish_captured_run(
      &run_node_captured_timeout(&runner_path, Some(options.effective_timeout())),
      false,
    )
  }
}
