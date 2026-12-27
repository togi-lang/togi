import type { ClockHandler } from './clock'
import type { ConsoleHandler } from './console'
import type { NetHandler } from './net'
import type { RandomHandler } from './random'
import type { TaskHandler } from './task'

import { consoleHandler } from './console'
import { netHandler } from './net'
import { createTaskHandler } from './task'

/**
 * Record/replay effect handlers (ADR-0007, row 7.15): a recording
 * wrapper delegates to live handlers and appends one trace entry per
 * intercepted effect call; a replaying handler set answers from the
 * trace instead of any live source, so a recorded run reproduces
 * byte-identically (for `Random`/`Clock` results) with live handlers
 * absent. Record/replay covers the `Random`, `Clock`, and
 * `Task.sleep` operations; `Console` passes through to the live
 * console in both modes (its output is the program's stdout, never
 * recorded) and `Net` refuses in both modes (see `netHandler`), so
 * neither is ever fabricated. Compound `Task` operations
 * (`spawn`/`all`/`allMap`/`race`/`join`) execute their closures
 * through the same handler set in both modes — only the effect calls
 * the closures perform are recorded/replayed, in execution order. A
 * sleep is recorded when it ends, so the trace holds the order in
 * which concurrent tasks woke, and a replay wakes them in that order
 * without waiting in real time.
 *
 * Divergence fails loudly, never fabricates a value: when the
 * program's next intercepted call does not match the next trace
 * entry (effect, operation, and arguments), when the trace is
 * exhausted early, or when recorded calls remain unconsumed at the
 * end of a replay, the replaying handlers throw an `Error` whose
 * message starts with `replay divergence`. A sleep the trace can no
 * longer match rejects at once; one whose turn never comes (the
 * program stopped making the calls recorded before it) stays pending,
 * so call `assertExhausted` when the program is done or stuck.
 *
 * Trace format (JSONL, one object per line, keys in this order):
 *
 * ```json
 * {"args":[0,100],"effect":"Random","op":"randomInt","result":42}
 * {"args":[],"effect":"Clock","op":"now","result":1712345678901}
 * {"args":[10],"effect":"Task","op":"sleep","result":null}
 * ```
 *
 * `result` is the JSON value the live handler returned (`null` for
 * the `void` operations). Calls whose live handler throws are not
 * recorded: there is no result to replay.
 */

/** One recorded effect call: the JSONL trace line's object shape. */
export interface TraceEntry {
  args: readonly unknown[]
  effect: string
  op: string
  result: unknown
}

/**
 * Serializes one trace entry as its JSONL line (no trailing newline;
 * the recording sink owns line termination).
 */
export const formatTraceEntry = (entry: TraceEntry): string =>
  JSON.stringify({
    args: entry.args,
    effect: entry.effect,
    op: entry.op,
    result: entry.result === undefined ? null : entry.result,
  })

/**
 * Parses JSONL trace text into entries, skipping blank lines. A
 * malformed line (not JSON, or missing `effect`/`op`/`args`) throws
 * an `Error` naming the 1-based line number — a corrupt trace must
 * fail before the program runs, not halfway through a replay.
 */
export const parseTrace = (text: string): TraceEntry[] => {
  const entries: TraceEntry[] = []
  const lines = text.split('\n')
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index]?.trim() ?? ''
    if (line === '') {
      continue
    }
    let parsed: unknown
    try {
      parsed = JSON.parse(line) as unknown
    }
    catch {
      throw new Error(`invalid trace line ${index + 1}: not JSON: ${line}`)
    }
    if (
      typeof parsed !== 'object'
      || parsed === null
      || !('effect' in parsed) || typeof parsed.effect !== 'string'
      || !('op' in parsed) || typeof parsed.op !== 'string'
      || !('args' in parsed) || !Array.isArray(parsed.args)
      || !('result' in parsed)
    ) {
      throw new Error(
        `invalid trace line ${index + 1}: expected {"effect","op","args","result"}: ${line}`,
      )
    }
    const candidate = parsed as { args: unknown[], effect: string, op: string, result: unknown }
    entries.push({
      args: candidate.args,
      effect: candidate.effect,
      op: candidate.op,
      result: candidate.result,
    })
  }
  return entries
}

/** Where a recording wrapper appends each intercepted call. */
export type TraceSink = (entry: TraceEntry) => void

const describeCall = (effect: string, op: string, args: readonly unknown[]): string =>
  `${effect}.${op}(${JSON.stringify(args)})`

const describeEntry = (entry: TraceEntry): string =>
  describeCall(entry.effect, entry.op, entry.args)

/**
 * Wraps a live `Random` handler: each call delegates, then appends
 * `{effect: 'Random', op: 'randomInt', args, result}` to `sink`
 * before returning the live result.
 */
export const createRecordingRandomHandler = (
  base: RandomHandler,
  sink: TraceSink,
): RandomHandler => ({
  randomInt: (min, max) => {
    const result = base.randomInt(min, max)
    sink({ args: [min, max], effect: 'Random', op: 'randomInt', result })
    return result
  },
})

/**
 * Wraps a live `Clock` handler: `now` and `sleep` delegate, then
 * append their trace entry (`sleep`'s recorded result is `null`).
 */
export const createRecordingClockHandler = (
  base: ClockHandler,
  sink: TraceSink,
): ClockHandler => ({
  now: () => {
    const result = base.now()
    sink({ args: [], effect: 'Clock', op: 'now', result })
    return result
  },
  sleep: async (ms) => {
    await base.sleep(ms)
    sink({ args: [ms], effect: 'Clock', op: 'sleep', result: null })
  },
})

/**
 * Wraps a live `Task` handler's `sleep` only: compound operations
 * delegate unchanged, so the effect calls spawned closures perform
 * are intercepted by their own recording wrappers, in execution
 * order. `sleep` waits for the base sleep to end, then records.
 */
export const wrapRecordingTaskHandler = (
  base: TaskHandler,
  sink: TraceSink,
): TaskHandler => ({
  ...base,
  sleep: async (ms) => {
    await base.sleep(ms)
    sink({ args: [ms], effect: 'Task', op: 'sleep', result: null })
  },
})

/**
 * The handler evidence for the five `std` effects, keyed by effect
 * name. Declared here (rather than imported from `./index`) so the
 * record/replay wrappers stay usable without the cycle; `index.ts`
 * re-exports this shape as its `StdHandlers`.
 */
export interface RecordableHandlers {
  Clock: ClockHandler
  Console: ConsoleHandler
  Net: NetHandler
  Random: RandomHandler
  Task: TaskHandler
}

/**
 * Wraps a live handler set for recording: `Random`/`Clock`/
 * `Task.sleep` calls append to `sink` in execution order; every
 * other operation (including `Console` output and `Net`) behaves
 * exactly as the base handlers do.
 */
export const wrapRecordingHandlers = (
  base: RecordableHandlers,
  sink: TraceSink,
): RecordableHandlers => ({
  Clock: createRecordingClockHandler(base.Clock, sink),
  Console: base.Console,
  Net: base.Net,
  Random: createRecordingRandomHandler(base.Random, sink),
  Task: wrapRecordingTaskHandler(base.Task, sink),
})

/**
 * The shared read position over a trace for one replay: every
 * replaying handler consumes entries in trace order through the
 * same cursor, so cross-effect interleaving is checked exactly.
 */
export interface TraceCursor {
  /** Throws a `replay divergence` error if entries remain. */
  assertExhausted: () => void
  /** Number of entries consumed so far. */
  readonly consumed: number
  /** Number of entries not yet consumed. */
  readonly remaining: number
  /**
   * Consumes the next entry, requiring it to match the call about
   * to be answered (effect, operation, and arguments). Returns the
   * recorded result. Throws a `replay divergence` error on mismatch
   * or exhaustion — never a fabricated value.
   */
  take: (effect: string, op: string, args: readonly unknown[]) => unknown
  /**
   * As {@link TraceCursor.take} for a call that waits: resolves once
   * the entries before its own are consumed and everything they
   * unblocked has settled. Equal waiting calls resolve in call order.
   * Rejects when no unclaimed entry matches the call.
   */
  takeInTurn: (effect: string, op: string, args: readonly unknown[]) => Promise<unknown>
}

/** Creates a {@link TraceCursor} over a parsed trace. */
export const createTraceCursor = (trace: readonly TraceEntry[]): TraceCursor => {
  let index = 0
  const waiting: { call: string, resolve: (result: unknown) => void }[] = []

  const wakeNext = (): void => {
    const entry = trace.at(index)
    const position = entry === undefined
      ? -1
      : waiting.findIndex(({ call }) => call === describeEntry(entry))
    if (entry === undefined || position < 0) {
      return
    }
    const [waiter] = waiting.splice(position, 1)
    index += 1
    waiter.resolve(entry.result)
    if (waiting.length > 0) {
      setImmediate(wakeNext)
    }
  }
  // Yields until the promise jobs of the last call have drained; not a
  // timer.
  const scheduleWake = (): void => {
    if (waiting.length === 0) {
      return
    }
    setImmediate(wakeNext)
  }
  const divergence = (call: string): Error => {
    const entry = trace.at(index)
    return new Error(entry === undefined
      ? `replay divergence at trace index ${index}: trace exhausted, program called ${call} `
      + 'but no recorded call remains'
      : `replay divergence at trace index ${index}: expected ${describeEntry(entry)}, got ${call}`)
  }

  return ({
    assertExhausted: () => {
      if (index >= trace.length)
        return
      const next = trace.at(index)
      throw new Error(
        `replay divergence: ${trace.length - index} recorded call(s) unconsumed at end of replay `
        + `(next: ${next === undefined ? '?' : describeEntry(next)})`,
      )
    },
    get consumed() {
      return index
    },
    get remaining() {
      return trace.length - index
    },
    take: (effect, op, args) => {
      const call = describeCall(effect, op, args)
      const entry = trace.at(index)
      if (entry === undefined || describeEntry(entry) !== call) {
        throw divergence(call)
      }
      index += 1
      scheduleWake()
      return entry.result
    },
    takeInTurn: async (effect, op, args) => {
      const call = describeCall(effect, op, args)
      const recorded = trace.slice(index).filter(entry => describeEntry(entry) === call).length
      if (recorded <= waiting.filter(waiter => waiter.call === call).length) {
        throw divergence(call)
      }
      return new Promise<unknown>((resolve) => {
        waiting.push({ call, resolve })
        scheduleWake()
      })
    },
  })
}

/** A `Random` handler answering solely from the trace cursor. */
export const createReplayingRandomHandler = (cursor: TraceCursor): RandomHandler => ({
  randomInt: (min, max) => cursor.take('Random', 'randomInt', [min, max]) as number,
})

/** A `Clock` handler answering solely from the trace cursor. */
export const createReplayingClockHandler = (cursor: TraceCursor): ClockHandler => ({
  now: () => cursor.take('Clock', 'now', []) as number,
  sleep: async (ms) => {
    await cursor.takeInTurn('Clock', 'sleep', [ms])
  },
})

/**
 * A `Task` handler for replay: `sleep` consumes its trace entry in
 * its turn, without waiting in real time (advancing no live clock — `Clock.now()` answers come from the
 * trace), while the compound operations delegate to `base`
 * (default: a fresh {@link createTaskHandler}), so
 * closures run and their own effect calls consume trace entries.
 */
export const createReplayingTaskHandler = (
  cursor: TraceCursor,
  base: TaskHandler = createTaskHandler(),
): TaskHandler => ({
  ...base,
  sleep: async (ms) => {
    await cursor.takeInTurn('Task', 'sleep', [ms])
  },
})

/** A replaying handler set plus its trace cursor. */
export interface ReplayingHandlers {
  /** Throws when recorded calls remain unconsumed (see {@link TraceCursor.assertExhausted}). */
  assertExhausted: () => void
  readonly cursor: TraceCursor
  handlers: RecordableHandlers
}

/**
 * Creates a full replaying handler set over `trace`: `Random`,
 * `Clock`, and `Task.sleep` answer from the trace in order (live
 * sources are never consulted); `Console` writes to the real
 * console; `Net` refuses exactly as in a live run.
 */
export const createReplayingHandlers = (
  trace: readonly TraceEntry[],
): ReplayingHandlers => {
  const cursor = createTraceCursor(trace)
  return {
    assertExhausted: () => cursor.assertExhausted(),
    cursor,
    handlers: {
      Clock: createReplayingClockHandler(cursor),
      Console: consoleHandler,
      Net: netHandler,
      Random: createReplayingRandomHandler(cursor),
      Task: createReplayingTaskHandler(cursor),
    },
  }
}
