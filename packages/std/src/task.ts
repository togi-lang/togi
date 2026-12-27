import { createSeededRandom } from './random'

/**
 * A unit of work a {@link TaskHandler} runs. It receives the task's abort
 * signal so cooperative tasks can stop early when cancelled; the argument
 * may be ignored.
 */
export type TaskFunction<T> = (signal: AbortSignal) => Promise<T> | T

/** A handle to a task started by {@link TaskHandler.spawn}. */
export interface TaskHandle<T> {
  /** Aborts the task's signal and gives up on its outcome. */
  cancel: () => void
  /** Waits for the task's outcome; the same promise as {@link promise}. */
  join: () => Promise<T>
  readonly promise: Promise<T>
  readonly signal: AbortSignal
}

/**
 * The `Task` effect operations (ADR-0030): `spawn`/`all`/`allMap`/`race`/`sleep`, plus spawn's `join` handle.
 *
 * A task closure may be plain or `async`. Every operation that waits
 * returns a promise; `spawn` starts its task and returns at once.
 */
export interface TaskHandler {
  /** Results in input order; rejects with the first failure. */
  all: <T>(tasks: readonly TaskFunction<T>[]) => Promise<T[]>
  /** As {@link TaskHandler.all} over `f(item)`. */
  allMap: <A, B>(items: readonly A[], f: (item: A) => B | Promise<B>) => Promise<B[]>
  join: <T>(handle: TaskHandle<T>) => Promise<T>
  /**
   * The first task to succeed. When every task fails it rejects with
   * the first task's error, and with a `RangeError` for no tasks.
   */
  race: <T>(tasks: readonly TaskFunction<T>[]) => Promise<T>
  sleep: (ms: number) => Promise<void>
  spawn: <T>(task: TaskFunction<T>) => TaskHandle<T>
}

const assertSleepMs = (ms: number): void => {
  if (Number.isFinite(ms) && ms >= 0) {
    return
  }
  throw new RangeError(`sleep: ms must be finite and >= 0, got ${ms}`)
}

/** Starts `task` now; a synchronous throw becomes a rejection. */
const startTask = async <T>(task: TaskFunction<T>, signal: AbortSignal): Promise<T> => task(signal)

const firstSuccess = async <T>(tasks: readonly Promise<T>[]): Promise<T> => {
  try {
    return await Promise.any(tasks)
  }
  catch (error) {
    throw error instanceof AggregateError ? error.errors[0] : error
  }
}

const assertRaceTasks = (tasks: readonly unknown[]): void => {
  if (tasks.length > 0) {
    return
  }
  throw new RangeError('race: at least one task is required')
}

/** The longest delay `setTimeout` accepts; a longer one would fire at once. */
const MAX_TIMEOUT_MS = 2_147_483_647

const waitMs = async (ms: number): Promise<void> => {
  let remaining = ms
  do {
    const step = Math.min(remaining, MAX_TIMEOUT_MS)
    await new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, step)
      void timer
    })
    remaining -= step
  } while (remaining > 0)
}

/**
 * Creates a {@link TaskHandler} over the JavaScript event loop: tasks
 * start in input order before any is awaited, and `sleep` waits in real
 * time. The rejection of a spawned task that nobody joins or cancels is
 * left unhandled on purpose, so the host reports it like any other
 * unhandled rejection (Node prints it and exits with code 1).
 *
 * `options.onSleep` links a virtual clock: when a sleep ends it receives
 * the time that sleep adds beyond the sleeps that already ended, so two
 * concurrent 50 ms sleeps move the clock by 50 ms, not 100.
 */
export const createTaskHandler = (
  options: { onSleep?: (ms: number) => void } = {},
): TaskHandler => {
  let elapsed = 0
  const start = async <T>(task: TaskFunction<T>): Promise<T> =>
    startTask(task, new AbortController().signal)
  return {
    all: async tasks => Promise.all(tasks.map(start)),
    allMap: async (items, f) => Promise.all(items.map(async item => f(item))),
    join: async handle => handle.join(),
    race: async (tasks) => {
      assertRaceTasks(tasks)
      return firstSuccess(tasks.map(start))
    },
    sleep: async (ms) => {
      assertSleepMs(ms)
      const due = elapsed + ms
      await waitMs(ms)
      if (due > elapsed) {
        const advanced = due - elapsed
        elapsed = due
        options.onSleep?.(advanced)
      }
    },
    spawn: (task) => {
      const controller = new AbortController()
      const promise = startTask(task, controller.signal)
      return {
        cancel: () => {
          controller.abort()
          void promise.catch(() => undefined)
        },
        // Not `async`: a wrapper promise nobody awaits would be a
        // second unhandled rejection for the same failure.
        // eslint-disable-next-line ts/promise-function-async
        join: () => promise,
        promise,
        signal: controller.signal,
      }
    },
  }
}

/** The default {@link TaskHandler}, on the event loop (see {@link createTaskHandler}). */
export const taskHandler: TaskHandler = createTaskHandler()

/**
 * A deterministic, cancellable {@link TaskHandler} for tests: a scheduler
 * over virtual time. Starting a task and waking a sleeper are events; the
 * scheduler runs one event at a time, lets everything it unblocked settle,
 * then takes the next. No real time passes: virtual time jumps to the
 * earliest event. A spawned task therefore has not run when `spawn`
 * returns, and starts as soon as the caller waits.
 */
export interface TestTaskHandler extends TaskHandler {
  cancelAll: () => void
  readonly handler: TaskHandler
  /** Number of tasks that have not started yet. */
  readonly pending: number
  /**
   * Runs until no event is left, then rejects with the first failure of
   * a spawned task that nobody joined or cancelled, if any.
   */
  runAll: () => Promise<void>
}

/** One thing the test scheduler can run once virtual time reaches `due`. */
interface SchedulerEvent {
  due: number
  run: () => void
}

/**
 * The event queue behind {@link createTestTaskHandler}. `setImmediate` is
 * not a timer: it only yields until the promise jobs of the last event
 * have drained.
 */
const createScheduler = (options: {
  onAdvance?: (ms: number) => void
  pick: (count: number) => number
}) => {
  const events: SchedulerEvent[] = []
  let idleWaiters: (() => void)[] = []
  let now = 0
  let active = false

  const step = (): void => {
    if (events.length === 0) {
      active = false
      const waiters = idleWaiters
      idleWaiters = []
      for (const resolve of waiters) {
        resolve()
      }
      return
    }
    const due = events.reduce((least, event) => Math.min(least, event.due), Infinity)
    const ready = events.filter(event => event.due === due)
    const chosen = ready[options.pick(ready.length)]
    events.splice(events.indexOf(chosen), 1)
    if (due > now) {
      const advanced = due - now
      now = due
      options.onAdvance?.(advanced)
    }
    chosen.run()
    setImmediate(step)
  }

  const activate = (): void => {
    if (active) {
      return
    }
    active = true
    setImmediate(step)
  }

  return {
    /** Queues `run` for `delayMs` from now; returns its removal. */
    add: (delayMs: number, run: () => void): () => void => {
      const event: SchedulerEvent = { due: now + delayMs, run }
      events.push(event)
      activate()
      return () => {
        const index = events.indexOf(event)
        if (index >= 0) {
          events.splice(index, 1)
        }
      }
    },
    idle: async (): Promise<void> => new Promise<void>((resolve) => {
      idleWaiters.push(resolve)
      activate()
    }),
  }
}

/**
 * Creates the deterministic test task handler (see {@link TestTaskHandler}).
 * `options.seed` chooses among events due at the same virtual time: one
 * seed always replays one interleaving, and different seeds try different
 * ones. Without a seed, such events run in the order they were queued.
 * `all` cancels the tasks that have not started on the first failure, and
 * `race` does so on the first success. `options.onSleep` is called with
 * each step virtual time takes (`createTestHandlers` advances its fake
 * clock with it).
 */
export const createTestTaskHandler = (
  options: { onSleep?: (ms: number) => void, seed?: number | string } = {},
): TestTaskHandler => {
  interface Entry {
    cancel: () => void
    /** A failure somebody else is responsible for. */
    observed: boolean
  }

  // Hashed with a prefix, so the scheduler does not mirror the draws of
  // a `Random` handler with the same seed.
  const random = options.seed === undefined
    ? undefined
    : createSeededRandom(`task-scheduler:${options.seed}`)
  const scheduler = createScheduler({
    onAdvance: options.onSleep,
    pick: count => random === undefined || count === 1 ? 0 : random.randomInt(0, count - 1),
  })
  const queued = new Set<Entry>()
  let failures: { entry: Entry, error: unknown }[] = []

  const enqueue = <T>(task: TaskFunction<T>, observed: boolean): TaskHandle<T> => {
    const controller = new AbortController()
    const { promise, reject, resolve } = Promise.withResolvers<T>()
    const entry: Entry = { cancel: () => controller.abort(), observed }
    const removeEvent = scheduler.add(0, () => {
      queued.delete(entry)
      startTask(task, controller.signal).then(resolve, reject)
    })
    entry.cancel = () => {
      entry.observed = true
      controller.abort()
      if (queued.delete(entry)) {
        removeEvent()
        reject(controller.signal.reason)
      }
    }
    queued.add(entry)
    // Reported by `runAll`, not as an unhandled rejection.
    promise.catch((error: unknown) => {
      failures.push({ entry, error })
    })
    return {
      cancel: entry.cancel,
      join: async () => {
        entry.observed = true
        return promise
      },
      promise,
      signal: controller.signal,
    }
  }

  const cancelHandles = (handles: readonly TaskHandle<unknown>[]): void => {
    for (const handle of handles) {
      handle.cancel()
    }
  }

  const all = async <T>(tasks: readonly TaskFunction<T>[]): Promise<T[]> => {
    const handles = tasks.map(task => enqueue(task, true))
    try {
      return await Promise.all(handles.map(async handle => handle.promise))
    }
    catch (error) {
      cancelHandles(handles)
      throw error
    }
  }

  const handler: TaskHandler = {
    all,
    allMap: async (items, f) => all(items.map(item => async () => f(item))),
    join: async handle => handle.join(),
    race: async (tasks) => {
      assertRaceTasks(tasks)
      const handles = tasks.map(task => enqueue(task, true))
      try {
        return await firstSuccess(handles.map(async handle => handle.promise))
      }
      finally {
        cancelHandles(handles)
      }
    },
    sleep: async (ms) => {
      assertSleepMs(ms)
      await new Promise<void>((resolve) => {
        scheduler.add(ms, resolve)
      })
    },
    spawn: task => enqueue(task, false),
  }

  return {
    ...handler,
    cancelAll: () => {
      for (const entry of queued) {
        entry.cancel()
      }
    },
    handler,
    get pending() {
      return queued.size
    },
    runAll: async () => {
      await scheduler.idle()
      const failure = failures.find(({ entry }) => !entry.observed)
      failures = []
      if (failure !== undefined) {
        throw failure.error
      }
    },
  }
}
