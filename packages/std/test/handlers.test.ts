import type { AddressInfo } from 'node:net'

import { createServer } from 'node:http'

import { afterEach, describe, expect, it, vi } from 'vitest'

import {
  clockHandler,
  consoleHandler,
  createFakeClock,
  createMemoryConsole,
  createSeededRandom,
  createTestHandlers,
  createTestTaskHandler,
  defaultHandlers,
  netHandler,
  randomHandler,
  refusingNetHandler,
  stdVersion,
  taskHandler,
  version,
} from '../src'

const tick = async (): Promise<void> => {
  await new Promise<void>((resolve) => {
    setTimeout(resolve, 0)
  })
}

describe('@togi-lang/std', () => {
  it('exports its version', () => {
    expect(version).toBe('0.1.0')
    expect(stdVersion()).toBe(version)
  })

  it('binds each effect to its real implementation under defaultHandlers', () => {
    expect(defaultHandlers).toEqual({
      Clock: clockHandler,
      Console: consoleHandler,
      Net: netHandler,
      Random: randomHandler,
      Task: taskHandler,
    })
  })

  it('defaultHandlers.Clock follows the wall clock', async () => {
    const resumeAt = performance.now() + 20
    const before = Date.now()
    const started = defaultHandlers.Clock.now()
    expect(started).toBeGreaterThanOrEqual(before)
    // Time passes with no `Task.sleep` to advance it.
    while (performance.now() < resumeAt) {
      await tick()
    }
    expect(defaultHandlers.Clock.now() - started).toBeGreaterThanOrEqual(15)
    expect(defaultHandlers.Clock.now()).toBeLessThanOrEqual(Date.now())
  })
})

describe('consoleHandler', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('writes through console.log/warn/error', () => {
    const log = vi.spyOn(console, 'log').mockImplementation(() => undefined)
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined)
    const error = vi.spyOn(console, 'error').mockImplementation(() => undefined)
    consoleHandler.log('a')
    consoleHandler.warn('b')
    consoleHandler.error('c')
    expect(log).toHaveBeenCalledWith('a')
    expect(warn).toHaveBeenCalledWith('b')
    expect(error).toHaveBeenCalledWith('c')
  })
})

describe('createMemoryConsole', () => {
  it('captures entries in write order without touching console', () => {
    const spy = vi.spyOn(console, 'log').mockImplementation(() => undefined)
    const memory = createMemoryConsole()
    memory.log('hello')
    memory.warn('careful')
    memory.error('boom')
    memory.handler.log('again')
    expect(spy).not.toHaveBeenCalled()
    expect(memory.entries).toEqual([
      { level: 'log', message: 'hello' },
      { level: 'warn', message: 'careful' },
      { level: 'error', message: 'boom' },
      { level: 'log', message: 'again' },
    ])
    spy.mockRestore()
  })

  it('clears entries and keeps instances independent', () => {
    const first = createMemoryConsole()
    const second = createMemoryConsole()
    first.log('one')
    second.log('two')
    first.clear()
    expect(first.entries).toEqual([])
    expect(second.entries).toEqual([{ level: 'log', message: 'two' }])
  })
})

describe('clockHandler', () => {
  it('reads the current time', () => {
    const before = Date.now()
    const now = clockHandler.now()
    const after = Date.now()
    expect(now).toBeGreaterThanOrEqual(before)
    expect(now).toBeLessThanOrEqual(after)
  })

  it('sleep waits in real time and refuses a non-finite duration', async () => {
    const started = performance.now()
    await expect(clockHandler.sleep(20)).resolves.toBeUndefined()
    expect(performance.now() - started).toBeGreaterThanOrEqual(15)
    await expect(clockHandler.sleep(0)).resolves.toBeUndefined()
    await expect(clockHandler.sleep(Number.NaN)).rejects.toThrow(RangeError)
    await expect(clockHandler.sleep(Number.POSITIVE_INFINITY)).rejects.toThrow(RangeError)
  })
})

describe('createFakeClock', () => {
  it('starts at the given time and only moves on advance', () => {
    expect(createFakeClock().now()).toBe(0)
    const clock = createFakeClock(1000)
    expect(clock.now()).toBe(1000)
    clock.advance(50)
    expect(clock.now()).toBe(1050)
    expect(clock.handler.now()).toBe(1050)
  })

  it('rejects invalid start times and advances', () => {
    expect(() => createFakeClock(Number.NaN)).toThrow(RangeError)
    const clock = createFakeClock()
    expect(() => clock.advance(-1)).toThrow(RangeError)
    expect(() => clock.advance(Number.POSITIVE_INFINITY)).toThrow(RangeError)
    expect(clock.now()).toBe(0)
  })

  it('resolves sleepers only once their deadline is reached', async () => {
    const clock = createFakeClock()
    let resolved = false
    void clock.sleep(100).then(() => {
      resolved = true
    })
    await tick()
    expect(resolved).toBe(false)
    expect(clock.pending).toBe(1)
    clock.advance(99)
    await tick()
    expect(resolved).toBe(false)
    clock.advance(1)
    await tick()
    expect(resolved).toBe(true)
    expect(clock.pending).toBe(0)
  })

  it('wakes sleepers in deadline order, not registration order', async () => {
    const clock = createFakeClock()
    const order: string[] = []
    void clock.sleep(30).then(() => {
      order.push('late')
    })
    void clock.sleep(10).then(() => {
      order.push('early')
    })
    void clock.sleep(20).then(() => {
      order.push('middle')
    })
    clock.advance(30)
    await tick()
    expect(order).toEqual(['early', 'middle', 'late'])
  })

  it('resolves non-positive sleeps immediately', async () => {
    const clock = createFakeClock(5)
    await clock.sleep(0)
    await clock.sleep(-10)
    expect(clock.pending).toBe(0)
  })

  it('refuses a non-finite sleep', async () => {
    const clock = createFakeClock()
    await expect(clock.sleep(Number.NaN)).rejects.toThrow(RangeError)
    await expect(clock.sleep(Number.POSITIVE_INFINITY)).rejects.toThrow(RangeError)
    expect(clock.pending).toBe(0)
  })
})

/** Runs `task` and waits, capturing the process's unhandled rejections. */
const unhandledRejectionsOf = async (task: () => void, waitMs = 0): Promise<unknown[]> => {
  const reasons: unknown[] = []
  const record = (reason: unknown): void => {
    reasons.push(reason)
  }
  const previous = process.listeners('unhandledRejection')
  process.removeAllListeners('unhandledRejection')
  process.on('unhandledRejection', record)
  try {
    task()
    await tick()
    await taskHandler.sleep(waitMs)
    await tick()
  }
  finally {
    process.removeListener('unhandledRejection', record)
    for (const listener of previous) {
      process.on('unhandledRejection', listener)
    }
  }
  return reasons
}

describe('taskHandler', () => {
  it('all returns a real array of results in input order', async () => {
    const results = await taskHandler.all([
      async () => {
        await taskHandler.sleep(5)
        return 'slow'
      },
      () => 'fast',
    ])
    expect(Array.isArray(results)).toBe(true)
    expect(results).toEqual(['slow', 'fast'])
    expect(await taskHandler.all([])).toEqual([])
  })

  // Retried: a loaded machine can delay a timer past the bound.
  it('all runs its tasks concurrently', { retry: 2 }, async () => {
    const started = performance.now()
    await taskHandler.all([
      async () => taskHandler.sleep(50),
      async () => taskHandler.sleep(50),
    ])
    const took = performance.now() - started
    expect(took).toBeGreaterThanOrEqual(45)
    expect(took).toBeLessThan(90)
  })

  it('all rejects with the failure of an async or a plain task', async () => {
    await expect(taskHandler.all([
      () => 1,
      async () => {
        throw new Error('async')
      },
    ])).rejects.toThrow('async')
    await expect(taskHandler.all([
      () => {
        throw new Error('plain')
      },
    ])).rejects.toThrow('plain')
  })

  it('race settles as the first task to settle, and ignores later failures', async () => {
    const after = (ms: number, end: () => string) => async (): Promise<string> => {
      await taskHandler.sleep(ms)
      return end()
    }
    const fail = (message: string) => (): string => {
      throw new Error(message)
    }
    await expect(taskHandler.race([after(20, () => 'slow'), fail('first failed')]))
      .rejects
      .toThrow('first failed')
    let outcome: Promise<string> | undefined
    const unhandled = await unhandledRejectionsOf(() => {
      outcome = taskHandler.race([after(0, () => 'fast'), after(1, fail('late'))])
    }, 10)
    await expect(outcome).resolves.toBe('fast')
    expect(unhandled).toEqual([])
    await expect(taskHandler.race([])).rejects.toThrow(RangeError)
  })

  it('spawn starts the task immediately and join returns its result', async () => {
    let ran = false
    const handle = taskHandler.spawn(() => {
      ran = true
      return 42
    })
    expect(ran).toBe(true)
    expect(await handle.join()).toBe(42)
    expect(await taskHandler.join(handle)).toBe(42)
    await expect(handle.promise).resolves.toBe(42)
  })

  it('spawn returns before an async task ends', async () => {
    let done = false
    const handle = taskHandler.spawn(async () => {
      await taskHandler.sleep(1)
      done = true
    })
    expect(done).toBe(false)
    await handle.join()
    expect(done).toBe(true)
  })

  it('spawn captures synchronous throws on the handle', async () => {
    const handle = taskHandler.spawn(() => {
      throw new Error('boom')
    })
    await expect(handle.join()).rejects.toThrow('boom')
    await expect(taskHandler.join(handle)).rejects.toThrow('boom')
  })

  it('reports the failure of an unjoined spawned task as an unhandled rejection', async () => {
    const plain = new Error('plain')
    const late = new Error('async')
    expect(await unhandledRejectionsOf(() => {
      taskHandler.spawn(() => {
        throw plain
      })
      taskHandler.spawn(async () => {
        await Promise.resolve()
        throw late
      })
    })).toEqual([plain, late])
  })

  it('does not report a joined or cancelled task as unhandled', async () => {
    expect(await unhandledRejectionsOf(() => {
      taskHandler.spawn(async () => {
        throw new Error('joined')
      }).join().catch(() => undefined)
      taskHandler.spawn(async () => {
        throw new Error('cancelled')
      }).cancel()
    })).toEqual([])
  })

  it('cancel aborts the signal given to the task', async () => {
    let seenSignal: AbortSignal | undefined
    const handle = taskHandler.spawn((signal) => {
      seenSignal = signal
      return 'done'
    })
    handle.cancel()
    expect(seenSignal).toBeDefined()
    expect(seenSignal?.aborted).toBe(true)
    await expect(handle.promise).resolves.toBe('done')
  })

  it('accepts async closures in every operation', async () => {
    const asyncTask = async (): Promise<string> => 'late'
    expect(await taskHandler.all([asyncTask])).toEqual(['late'])
    expect(await taskHandler.race([asyncTask])).toBe('late')
    expect(await taskHandler.allMap([1], async id => id + 1)).toEqual([2])
    expect(await taskHandler.spawn(asyncTask).join()).toBe('late')
  })

  it('sleep waits and validates its duration', async () => {
    const started = performance.now()
    expect(await taskHandler.sleep(20)).toBeUndefined()
    expect(performance.now() - started).toBeGreaterThanOrEqual(15)
    await expect(taskHandler.sleep(-1)).rejects.toThrow(RangeError)
    await expect(taskHandler.sleep(Number.NaN)).rejects.toThrow(RangeError)
  })
})

describe('createTestTaskHandler', () => {
  it('does not run spawned tasks until joined', async () => {
    const tasks = createTestTaskHandler()
    const ran: string[] = []
    const handle = tasks.spawn(() => {
      ran.push('ran')
      return 7
    })
    expect(ran).toEqual([])
    expect(tasks.pending).toBe(1)
    expect(await tasks.join(handle)).toBe(7)
    expect(ran).toEqual(['ran'])
    expect(tasks.pending).toBe(0)
    await expect(handle.promise).resolves.toBe(7)
  })

  it('runAll runs queued tasks in spawn order', async () => {
    const tasks = createTestTaskHandler()
    const order: number[] = []
    tasks.spawn(() => {
      order.push(1)
    })
    tasks.spawn(() => {
      order.push(2)
    })
    tasks.spawn(() => {
      order.push(3)
    })
    await tasks.runAll()
    expect(order).toEqual([1, 2, 3])
    expect(tasks.pending).toBe(0)
  })

  it('runAll runs every task, then throws the first error', async () => {
    const tasks = createTestTaskHandler()
    const order: string[] = []
    tasks.spawn(() => {
      order.push('first')
      throw new Error('first failed')
    })
    tasks.spawn(() => {
      order.push('second')
    })
    await expect(tasks.runAll()).rejects.toThrow('first failed')
    expect(order).toEqual(['first', 'second'])
  })

  it('cancelling a queued task prevents it from running', async () => {
    const tasks = createTestTaskHandler()
    let ran = false
    const handle = tasks.spawn(() => {
      ran = true
      return 1
    })
    handle.cancel()
    expect(handle.signal.aborted).toBe(true)
    await expect(handle.promise).rejects.toThrow()
    await tasks.runAll()
    expect(ran).toBe(false)
    expect(tasks.pending).toBe(0)
  })

  it('cancelAll cancels every queued task', async () => {
    const tasks = createTestTaskHandler()
    const first = tasks.spawn(() => 1)
    const second = tasks.spawn(() => 2)
    tasks.cancelAll()
    await expect(first.promise).rejects.toThrow()
    await expect(second.promise).rejects.toThrow()
    expect(tasks.pending).toBe(0)
  })

  it('all runs tasks in order and collects results', async () => {
    const tasks = createTestTaskHandler()
    const order: string[] = []
    const results = await tasks.all([
      () => {
        order.push('a')
        return 'a'
      },
      () => {
        order.push('b')
        return 'b'
      },
    ])
    expect(results).toEqual(['a', 'b'])
    expect(order).toEqual(['a', 'b'])
    expect(await tasks.all([])).toEqual([])
  })

  it('all cancels the remaining tasks on the first failure', async () => {
    const tasks = createTestTaskHandler()
    let ran = false
    await expect(
      tasks.all([
        () => {
          throw new Error('nope')
        },
        () => {
          ran = true
          return 'never'
        },
      ]),
    ).rejects.toThrow('nope')
    expect(ran).toBe(false)
    expect(tasks.pending).toBe(0)
  })

  it('race settles as the first task to settle and cancels the unstarted ones', async () => {
    const run = async (first: () => string): Promise<{ order: string[], outcome: string }> => {
      const tasks = createTestTaskHandler()
      const order: string[] = []
      const outcome = await tasks.race([
        () => {
          order.push('first')
          return first()
        },
        () => {
          order.push('second')
          return 'lost'
        },
      ]).catch((error: unknown) => String(error))
      expect(tasks.pending).toBe(0)
      await tasks.runAll()
      return { order, outcome }
    }
    expect(await run(() => 'won')).toEqual({ order: ['first'], outcome: 'won' })
    expect(await run(() => {
      throw new Error('first failed')
    })).toEqual({ order: ['first'], outcome: 'Error: first failed' })
  })

  it('race ignores a failure after the first task settled', async () => {
    const tasks = createTestTaskHandler()
    expect(await tasks.race([
      async () => {
        await tasks.sleep(1)
        return 'won'
      },
      async () => {
        await tasks.sleep(2)
        throw new Error('late')
      },
    ])).toBe('won')
    await expect(tasks.runAll()).resolves.toBeUndefined()
  })

  it('race requires at least one task', async () => {
    const tasks = createTestTaskHandler()
    await expect(tasks.race([])).rejects.toThrow(RangeError)
  })

  it('accepts async closures in every operation', async () => {
    const tasks = createTestTaskHandler()
    const late = async (): Promise<string> => 'late'
    expect(await tasks.join(tasks.spawn(late))).toBe('late')
    expect(await tasks.all([late])).toEqual(['late'])
    expect(await tasks.race([late])).toBe('late')
    expect(await tasks.allMap([1], async id => id + 1)).toEqual([2])
  })

  it('runs in virtual time, waking sleepers by deadline', async () => {
    let elapsed = 0
    const tasks = createTestTaskHandler({
      onSleep: (ms) => {
        elapsed += ms
      },
    })
    const woke: number[] = []
    const started = performance.now()
    await tasks.allMap([60_000, 1000, 30_000], async (ms) => {
      await tasks.sleep(ms)
      woke.push(ms)
    })
    expect(woke).toEqual([1000, 30_000, 60_000])
    expect(elapsed).toBe(60_000)
    expect(performance.now() - started).toBeLessThan(1000)
  })

  it('race returns the task with the earliest virtual deadline', async () => {
    const tasks = createTestTaskHandler({ seed: 1 })
    const after = (ms: number) => async (): Promise<number> => {
      await tasks.sleep(ms)
      return ms
    }
    expect(await tasks.race([after(50), after(10), after(30)])).toBe(10)
  })

  it('replays one seed identically and varies the order across seeds', async () => {
    const run = async (seed: number | string): Promise<string> => {
      const tasks = createTestTaskHandler({ seed })
      const log: string[] = []
      await tasks.allMap(['a', 'b', 'c', 'd'], async (name) => {
        log.push(`${name}1`)
        await tasks.sleep(10)
        log.push(`${name}2`)
        await tasks.sleep(0)
        log.push(`${name}3`)
      })
      return log.join(' ')
    }
    const seeds = Array.from({ length: 10 }, (_, seed) => seed)
    const first = await Promise.all(seeds.map(run))
    const again = await Promise.all(seeds.map(run))
    expect(again).toEqual(first)
    expect(new Set(first).size).toBeGreaterThan(1)
    expect(await run('7')).toBe(await run(7))
  })

  it('uses no timer and no Math.random', async () => {
    const timer = vi.spyOn(globalThis, 'setTimeout')
    const random = vi.spyOn(Math, 'random')
    const tasks = createTestTaskHandler({ seed: 3 })
    await tasks.all([async () => tasks.sleep(5), async () => tasks.sleep(5)])
    expect(timer).not.toHaveBeenCalled()
    expect(random).not.toHaveBeenCalled()
    timer.mockRestore()
    random.mockRestore()
  })

  it('runAll skips failures that were joined or cancelled', async () => {
    const tasks = createTestTaskHandler()
    const joined = tasks.spawn(async () => {
      throw new Error('joined')
    })
    await expect(joined.join()).rejects.toThrow('joined')
    await expect(tasks.all([async () => {
      throw new Error('in all')
    }])).rejects.toThrow('in all')
    await expect(tasks.runAll()).resolves.toBeUndefined()
  })
})

describe('randomHandler', () => {
  it('draws integers inside the inclusive range', () => {
    for (let i = 0; i < 50; i++) {
      const value = randomHandler.randomInt(2, 5)
      expect(Number.isInteger(value)).toBe(true)
      expect(value).toBeGreaterThanOrEqual(2)
      expect(value).toBeLessThanOrEqual(5)
    }
    expect(randomHandler.randomInt(7, 7)).toBe(7)
  })

  it('rejects an empty range', () => {
    expect(() => randomHandler.randomInt(6, 5)).toThrow(RangeError)
    expect(() => randomHandler.randomInt(Number.NaN, 5)).toThrow(RangeError)
  })
})

describe('createSeededRandom', () => {
  it('reproduces the same sequence from the same seed', () => {
    const first = createSeededRandom(42)
    const second = createSeededRandom(42)
    const draws = { first: [first.randomInt(0, 100), first.randomInt(0, 100), first.next()], second: [second.randomInt(0, 100), second.randomInt(0, 100), second.next()] }
    expect(draws.second).toEqual(draws.first)
    const other = createSeededRandom(43)
    expect([other.randomInt(0, 100), other.randomInt(0, 100)]).not.toEqual([
      draws.first[0],
      draws.first[1],
    ])
  })

  it('rejects a non-finite seed', () => {
    expect(() => createSeededRandom(Number.POSITIVE_INFINITY)).toThrow(RangeError)
  })

  it('gives every distinct numeric seed its own sequence', () => {
    const seeds = [0, 0.5, -1, 1, 1.9, 2_654_435_769, 4_294_967_295]
    const sequences = seeds.map((seed) => {
      const random = createSeededRandom(seed)
      return [random.next(), random.next()].join(' ')
    })
    expect(new Set(sequences).size).toBe(seeds.length)
  })

  it('does not alias seeds 0 and 2^32 by 32-bit truncation', () => {
    const sequence = (seed: number | string): number[] => {
      const random = createSeededRandom(seed)
      return [random.randomInt(0, 1_000_000), random.randomInt(0, 1_000_000), random.next()]
    }
    // String seeds hash every digit, so oversized u64 seeds that
    // would collide under `seed >>> 0` now diverge.
    expect(sequence('4294967296')).not.toEqual(sequence('0'))
    expect(sequence(4_294_967_296)).not.toEqual(sequence(0))
    // The same printed decimal seed still replays its sequence.
    expect(sequence('18446744073709551615')).toEqual(sequence('18446744073709551615'))
    expect(sequence('18446744073709551615')).not.toEqual(sequence('18446744073709551614'))
  })
})

describe('netHandler', () => {
  it('fetches the body text, whatever the status, and rejects without a response', async () => {
    const server = createServer((request, response) => {
      response.statusCode = request.url === '/missing' ? 404 : 200
      response.end(`body of ${request.url}`)
    })
    await new Promise<void>((resolve) => {
      server.listen(0, '127.0.0.1', resolve)
    })
    const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`
    try {
      await expect(defaultHandlers.Net.fetch(`${base}/page`)).resolves.toBe('body of /page')
      await expect(netHandler.fetch(`${base}/missing`)).resolves.toBe('body of /missing')
    }
    finally {
      await new Promise<void>((resolve) => {
        server.close(() => resolve())
        server.closeAllConnections()
      })
    }
    await expect(netHandler.fetch(base)).rejects.toThrow(TypeError)
  })

  it('refusingNetHandler refuses', async () => {
    await expect(refusingNetHandler.fetch('https://example.invalid/')).rejects.toThrow(/refused/)
  })
})

describe('task allMap and sleep', () => {
  it('taskHandler.allMap preserves input order and returns a real array', async () => {
    const results = await taskHandler.allMap([3, 1, 2], id => id * 10)
    expect(Array.isArray(results)).toBe(true)
    expect(results).toEqual([30, 10, 20])
  })

  it('the seeded scheduler runs allMap in input order', async () => {
    const tasks = createTestTaskHandler()
    const seen: number[] = []
    const results = await tasks.allMap([3, 1, 2], (id) => {
      seen.push(id)
      return id
    })
    expect(results).toEqual([3, 1, 2])
    expect(seen).toEqual([3, 1, 2])
  })

  it('sleep resolves on both handlers and rejects bad durations', async () => {
    expect(await taskHandler.sleep(1)).toBeUndefined()
    expect(await createTestTaskHandler().sleep(1)).toBeUndefined()
    await expect(taskHandler.sleep(-1)).rejects.toThrow(RangeError)
    await expect(createTestTaskHandler().sleep(Number.NaN)).rejects.toThrow(RangeError)
  })
})

describe('createTestHandlers', () => {
  it('wires the hermetic handlers together', async () => {
    const test = createTestHandlers({ clockStartMs: 500 })
    test.handlers.Console.log('captured')
    expect(test.console.entries).toEqual([{ level: 'log', message: 'captured' }])
    expect(test.handlers.Clock.now()).toBe(500)
    let slept = false
    void test.handlers.Clock.sleep(10).then(() => {
      slept = true
    })
    test.clock.advance(10)
    await tick()
    expect(slept).toBe(true)
    expect(await test.handlers.Task.all([() => 1, () => 2])).toEqual([1, 2])
    expect(test.handlers.Net).toBe(refusingNetHandler)
    await expect(test.handlers.Net.fetch('https://example.invalid/')).rejects.toThrow(/refused/)
    const roll = test.handlers.Random.randomInt(0, 100)
    expect(roll).toBeGreaterThanOrEqual(0)
    expect(roll).toBeLessThanOrEqual(100)
    expect(createTestHandlers().handlers.Random.randomInt(0, 100)).toBe(roll)
  })

  it('advances the fake clock on Task.sleep, like the sumu test runner', async () => {
    const test = createTestHandlers({ clockStartMs: 500 })
    const started = test.handlers.Clock.now()
    await test.handlers.Task.sleep(50)
    expect(test.handlers.Clock.now() - started).toBe(50)
    expect(test.clock.now()).toBe(550)
    // The exposed test task handler shares the same wiring.
    await test.tasks.sleep(10)
    expect(test.clock.now()).toBe(560)
    // An invalid sleep is refused without moving time.
    await expect(test.handlers.Task.sleep(-1)).rejects.toThrow(RangeError)
    expect(test.clock.now()).toBe(560)
  })
})
