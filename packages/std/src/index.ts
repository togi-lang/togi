import type { ClockHandler, FakeClock } from './clock'
import type { ConsoleHandler, ConsoleLevel, MemoryConsole, MemoryConsoleEntry } from './console'
import type { NetHandler } from './net'
import type { RandomHandler, SeededRandom } from './random'
import type { TaskFunction, TaskHandle, TaskHandler, TestTaskHandler } from './task'

import { clockHandler, createFakeClock } from './clock'
import { consoleHandler, createMemoryConsole } from './console'
import { netHandler } from './net'
import { createSeededRandom, randomHandler } from './random'
import { createTaskHandler, createTestTaskHandler, taskHandler } from './task'

export {
  clockHandler,
  type ClockHandler,
  createFakeClock,
  type FakeClock,
}
export {
  consoleHandler,
  type ConsoleHandler,
  type ConsoleLevel,
  createMemoryConsole,
  type MemoryConsole,
  type MemoryConsoleEntry,
}
export {
  exploreInterleavings,
  exploreModel,
  type InterleavingSpec,
  type InterleavingStep,
  type ModelCheckFailure,
  type ModelCheckResult,
  type ModelCheckSuccess,
  type ModelSpec,
  type ModelTraceStep,
  type NamedInvariant,
} from './model-checker'
export { netHandler, type NetHandler } from './net'
export {
  createSeededRandom,
  randomHandler,
  type RandomHandler,
  type SeededRandom,
} from './random'
export {
  createTaskHandler,
  createTestTaskHandler,
  type TaskFunction,
  type TaskHandle,
  taskHandler,
  type TaskHandler,
  type TestTaskHandler,
}
export {
  createRecordingClockHandler,
  createRecordingRandomHandler,
  createReplayingClockHandler,
  createReplayingHandlers,
  createReplayingRandomHandler,
  createReplayingTaskHandler,
  createTraceCursor,
  formatTraceEntry,
  parseTrace,
  type RecordableHandlers,
  type ReplayingHandlers,
  type TraceCursor,
  type TraceEntry,
  type TraceSink,
  wrapRecordingHandlers,
  wrapRecordingTaskHandler,
} from './record-replay'

/** Version of the togi standard library. */
export const version = '0.1.0' as const

/** Returns the standard library version. */
export const stdVersion = (): string => version

/** The handler evidence for the five `std` effects, keyed by effect name. */
export interface StdHandlers {
  Clock: ClockHandler
  Console: ConsoleHandler
  Net: NetHandler
  Random: RandomHandler
  Task: TaskHandler
}

/**
 * The default `Clock`/`Task` pair: tasks run on the event loop and
 * `Task.sleep` waits in real time, while the clock is a virtual one
 * starting at the current time and advanced when a `Task.sleep` ends
 * (and by `Clock.sleep`), so elapsed time measured around a sleep
 * equals the slept amount, as in the `sumu test` runner. The standalone {@link clockHandler}/{@link taskHandler}
 * singletons remain available unlinked.
 */
const defaultClock = createFakeClock(Date.now())
const defaultTaskHandler = createTaskHandler({
  onSleep: ms => defaultClock.advance(ms),
})

/** Handler evidence using the default `std` handlers. */
export const defaultHandlers: StdHandlers = {
  Clock: {
    now: defaultClock.handler.now,
    sleep: async (ms) => {
      defaultClock.advance(ms)
    },
  },
  Console: consoleHandler,
  Net: netHandler,
  Random: randomHandler,
  Task: defaultTaskHandler,
}

/** The hermetic pieces behind {@link TestHandlers}. */
export interface TestHandlers {
  clock: FakeClock
  console: MemoryConsole
  handlers: StdHandlers
  net: NetHandler
  random: SeededRandom
  tasks: TestTaskHandler
}

/**
 * Creates a fully hermetic handler set for tests: captured console output,
 * a fake clock, a seeded random source, a refusing network handler, and a
 * seeded task scheduler over virtual time. `options.clockStartMs` sets the fake clock's
 * start time; `options.randomSeed` seeds the random source and, in a
 * separate sequence, the scheduler (default `0`;
 * a string seed keeps full decimal precision, see `createSeededRandom`).
 * `Task.sleep` waits in virtual time and advances the fake clock, matching the
 * `sumu test` runner, so elapsed-time assertions behave identically in
 * both harnesses.
 */
export const createTestHandlers = (
  options: { clockStartMs?: number, randomSeed?: number | string } = {},
): TestHandlers => {
  const memoryConsole = createMemoryConsole()
  const clock = createFakeClock(options.clockStartMs ?? 0)
  const random = createSeededRandom(options.randomSeed ?? 0)
  const tasks = createTestTaskHandler({
    onSleep: ms => clock.advance(ms),
    seed: options.randomSeed ?? 0,
  })
  return {
    clock,
    console: memoryConsole,
    handlers: {
      Clock: clock.handler,
      Console: memoryConsole.handler,
      Net: netHandler,
      Random: random.handler,
      Task: tasks.handler,
    },
    net: netHandler,
    random,
    tasks,
  }
}
