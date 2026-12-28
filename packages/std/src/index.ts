import type { ClockHandler, FakeClock } from './clock'
import type { ConsoleHandler, ConsoleLevel, MemoryConsole, MemoryConsoleEntry } from './console'
import type { NetHandler } from './net'
import type { RandomHandler, SeededRandom } from './random'
import type { TaskFunction, TaskHandle, TaskHandler, TestTaskHandler } from './task'

import { clockHandler, createFakeClock } from './clock'
import { consoleHandler, createMemoryConsole } from './console'
import { netHandler, refusingNetHandler } from './net'
import { createSeededRandom, randomHandler } from './random'
import { createTestTaskHandler, taskHandler } from './task'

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
  type CtlAsyncClause,
  type CtlAsyncGenClause,
  type CtlAsyncGenResume,
  type CtlAsyncOnReturn,
  type CtlAsyncResume,
  type CtlClause,
  CtlExit,
  type CtlExitKind,
  type CtlGenClause,
  type CtlGenResume,
  type CtlHandlers,
  type CtlOnReturn,
  type CtlRequest,
  type CtlResume,
  handleCtl,
  handleCtlAsync,
  handleCtlAsyncGen,
  handleCtlGen,
} from './ctl'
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
export { netHandler, type NetHandler, refusingNetHandler } from './net'
export {
  createSeededRandom,
  randomHandler,
  type RandomHandler,
  type SeededRandom,
} from './random'
export {
  createTestTaskHandler,
  type TaskFunction,
  type TaskHandle,
  taskHandler,
  type TaskHandler,
  type TestTaskHandler,
}
export {
  createRecordingClockHandler,
  createRecordingNetHandler,
  createRecordingRandomHandler,
  createReplayingClockHandler,
  createReplayingHandlers,
  createReplayingNetHandler,
  createReplayingRandomHandler,
  createReplayingTaskHandler,
  createTraceCursor,
  formatTraceEntry,
  parseTrace,
  type RecordableHandlers,
  type ReplayingHandlers,
  type TraceCursor,
  type TraceEntry,
  type TraceFailure,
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
 * The handlers a program runs with (ADR-0016): each effect bound to its
 * JavaScript implementation. Time is real, tasks run on the event loop
 * and `Net` reaches the network. Tests use {@link createTestHandlers}.
 */
export const defaultHandlers: StdHandlers = {
  Clock: clockHandler,
  Console: consoleHandler,
  Net: netHandler,
  Random: randomHandler,
  Task: taskHandler,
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
      Net: refusingNetHandler,
      Random: random.handler,
      Task: tasks.handler,
    },
    net: refusingNetHandler,
    random,
    tasks,
  }
}
