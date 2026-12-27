import { waitMs } from './wait'

/** The `Clock` effect operations: reading the time and sleeping. */
export interface ClockHandler {
  now: () => number
  sleep: (ms: number) => Promise<void>
}

/**
 * A hermetic {@link ClockHandler} for tests. Time stands still until
 * {@link FakeClock.advance} moves it, and sleepers wake deterministically.
 */
export interface FakeClock extends ClockHandler {
  advance: (ms: number) => void
  readonly handler: ClockHandler
  /** Number of sleepers still waiting for time to advance past their deadline. */
  readonly pending: number
}

const sleepRangeError = (ms: number): RangeError =>
  new RangeError(`sleep: ms must be finite, got ${ms}`)

/**
 * The default {@link ClockHandler}, backed by `Date.now()` and timers.
 * `sleep` rejects a non-finite duration with a `RangeError`.
 */
export const clockHandler: ClockHandler = {
  now: () => Date.now(),
  sleep: async (ms) => {
    if (!Number.isFinite(ms)) {
      throw sleepRangeError(ms)
    }
    await waitMs(ms)
  },
}

/**
 * Creates a fake clock starting at `initialMs` (default `0`, the epoch).
 * `sleep(ms)` resolves only once `advance` has moved time to or past the
 * deadline; a non-positive sleep resolves immediately and a non-finite
 * one rejects with a `RangeError`. `advance` throws a `RangeError` for
 * negative or non-finite amounts.
 */
export const createFakeClock = (initialMs: number = 0): FakeClock => {
  if (!Number.isFinite(initialMs)) {
    throw new RangeError(`createFakeClock: initialMs must be finite, got ${initialMs}`)
  }
  let current = initialMs
  let sequence = 0
  const waiters: { due: number, resolve: () => void, sequence: number }[] = []
  const handler: ClockHandler = {
    now: () => current,
    // Not `async`: wrapping the waiter promise in an async function would
    // reorder wakeups to registration order (promise assimilation), losing
    // the deadline order `advance` resolved them in.
    // eslint-disable-next-line ts/promise-function-async
    sleep: (ms) => {
      if (!Number.isFinite(ms)) {
        return Promise.reject(sleepRangeError(ms))
      }
      const due = ms > 0 ? current + ms : current
      if (due <= current) {
        return Promise.resolve()
      }
      return new Promise<void>((resolve) => {
        waiters.push({ due, resolve, sequence: sequence++ })
      })
    },
  }
  return {
    advance: (ms) => {
      if (!Number.isFinite(ms) || ms < 0) {
        throw new RangeError(`FakeClock.advance: ms must be finite and >= 0, got ${ms}`)
      }
      current += ms
      waiters.sort((a, b) => a.due - b.due || a.sequence - b.sequence)
      let dueCount = 0
      while (dueCount < waiters.length && (waiters[dueCount]?.due ?? Infinity) <= current) {
        dueCount++
      }
      for (const waiter of waiters.splice(0, dueCount)) {
        waiter.resolve()
      }
    },
    ...handler,
    handler,
    get pending() {
      return waiters.length
    },
  }
}
