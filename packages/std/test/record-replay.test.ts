import type { RecordableHandlers, TraceEntry } from '../src'

import { describe, expect, it } from 'vitest'

import {
  createFakeClock,
  createRecordingClockHandler,
  createRecordingNetHandler,
  createRecordingRandomHandler,
  createReplayingHandlers,
  createSeededRandom,
  createTestTaskHandler,
  createTraceCursor,
  defaultHandlers,
  formatTraceEntry,
  parseTrace,
  wrapRecordingHandlers,
  wrapRecordingTaskHandler,
} from '../src'

describe('recording wrappers', () => {
  it('records Random calls with args and the live result, in order', () => {
    const entries: TraceEntry[] = []
    const random = createRecordingRandomHandler(createSeededRandom(42).handler, entry => entries.push(entry))
    const first = random.randomInt(0, 100)
    const second = random.randomInt(5, 9)
    expect(entries).toEqual([
      { args: [0, 100], effect: 'Random', op: 'randomInt', result: first },
      { args: [5, 9], effect: 'Random', op: 'randomInt', result: second },
    ])
    expect(entries.map(formatTraceEntry).join('\n')).toContain('"effect":"Random"')
  })

  it('records Clock.now and Task.sleep against a linked fake clock', async () => {
    const entries: TraceEntry[] = []
    const clock = createFakeClock(1000)
    const recordingClock = createRecordingClockHandler(clock.handler, entry => entries.push(entry))
    const recordingTask = wrapRecordingTaskHandler(
      createTestTaskHandler({ onSleep: ms => clock.advance(ms) }),
      entry => entries.push(entry),
    )
    expect(recordingClock.now()).toBe(1000)
    await recordingTask.sleep(25)
    await recordingClock.sleep(0)
    expect(recordingClock.now()).toBe(1025)
    expect(entries).toEqual([
      { args: [], effect: 'Clock', op: 'now', result: 1000 },
      { args: [25], effect: 'Task', op: 'sleep', result: null },
      { args: [0], effect: 'Clock', op: 'sleep', result: null },
      { args: [], effect: 'Clock', op: 'now', result: 1025 },
    ])
  })

  it('does not record a call whose live handler throws', () => {
    const entries: TraceEntry[] = []
    const random = createRecordingRandomHandler(createSeededRandom(1).handler, entry => entries.push(entry))
    expect(() => random.randomInt(10, 1)).toThrow(RangeError)
    expect(entries).toEqual([])
  })

  it('records a fetch when it ends, with its body or its failure', async () => {
    const entries: TraceEntry[] = []
    const net = createRecordingNetHandler({
      fetch: async (url) => {
        if (url === 'bad') {
          throw new TypeError('fetch failed')
        }
        return `body of ${url}`
      },
    }, entry => entries.push(entry))
    expect(await net.fetch('good')).toBe('body of good')
    await expect(net.fetch('bad')).rejects.toThrow('fetch failed')
    expect(entries.map(formatTraceEntry)).toEqual([
      '{"args":["good"],"effect":"Net","op":"fetch","result":"body of good"}',
      '{"args":["bad"],"effect":"Net","error":{"message":"fetch failed","name":"TypeError"},"op":"fetch"}',
    ])
    const replay = createReplayingHandlers(parseTrace(entries.map(formatTraceEntry).join('\n')))
    expect(await replay.handlers.Net.fetch('good')).toBe('body of good')
    expect(await replay.handlers.Net.fetch('bad').catch(String)).toBe('TypeError: fetch failed')
    expect(() => replay.assertExhausted()).not.toThrow()
  })

  it('wrapRecordingHandlers passes Console and compound Task ops through', async () => {
    const entries: TraceEntry[] = []
    const clock = createFakeClock(7)
    const handlers = wrapRecordingHandlers(
      {
        Clock: clock.handler,
        Console: { error: () => undefined, log: () => undefined, warn: () => undefined },
        Net: { fetch: async () => { throw new Error('refused') } },
        Random: createSeededRandom(3).handler,
        Task: createTestTaskHandler({ onSleep: ms => clock.advance(ms) }),
      },
      entry => entries.push(entry),
    )
    const results = await handlers.Task.allMap([1, 2], value => handlers.Random.randomInt(0, value))
    expect(results).toHaveLength(2)
    // Only the Random calls the closures performed are recorded.
    expect(entries.map(entry => `${entry.effect}.${entry.op}`)).toEqual([
      'Random.randomInt',
      'Random.randomInt',
    ])
    await expect(handlers.Net.fetch('https://example.invalid/')).rejects.toThrow(/refused/)
  })
})

describe('trace format', () => {
  it('round-trips JSONL through formatTraceEntry and parseTrace', () => {
    const entries: TraceEntry[] = [
      { args: [0, 100], effect: 'Random', op: 'randomInt', result: 42 },
      { args: [], effect: 'Clock', op: 'now', result: 1712 },
      { args: [10], effect: 'Task', op: 'sleep', result: null },
    ]
    const text = `${entries.map(formatTraceEntry).join('\n')}\n\n`
    expect(parseTrace(text)).toEqual(entries)
    expect(formatTraceEntry(entries[0])).toBe(
      '{"args":[0,100],"effect":"Random","op":"randomInt","result":42}',
    )
  })

  it('rejects malformed lines by number', () => {
    expect(() => parseTrace('{"effect":"Random"}\n')).toThrow(/line 1/)
    expect(() => parseTrace('not json\n')).toThrow(/line 1/)
    expect(() => parseTrace('{"args":[],"effect":"Net","op":"fetch","error":"x"}')).toThrow(/line 1/)
  })

  it('refuses a result its operation cannot return, before any call', () => {
    const entry = (call: string, args: unknown[], result: unknown): TraceEntry => {
      const [effect, op] = call.split('.')
      return { args, effect, op, result }
    }
    const valid = [
      entry('Random.randomInt', [0, 2], 2),
      entry('Clock.now', [], 1.5),
      entry('Task.sleep', [1], null),
      entry('Net.fetch', ['u'], ''),
    ]
    expect(() => createReplayingHandlers(valid)).not.toThrow()
    const invalid = [
      entry('Random.randomInt', [0, 2], '__proto__'),
      entry('Random.randomInt', [0, 2], 3),
      entry('Random.randomInt', [0, 2], 0.5),
      entry('Clock.now', [], '1'),
      entry('Task.sleep', [1], 0),
      entry('Net.fetch', ['u'], null),
      { args: [], effect: 'Clock', error: { message: 'm', name: 'Error' }, op: 'now' },
    ]
    for (const bad of invalid) {
      expect(() => createReplayingHandlers([...valid, bad])).toThrow(/invalid trace entry 5/)
    }
  })
})

describe('replaying handlers', () => {
  const recordedRun = async (): Promise<{ entries: TraceEntry[], outputs: number[] }> => {
    const entries: TraceEntry[] = []
    const clock = createFakeClock(500)
    const sink = (entry: TraceEntry): void => {
      entries.push(entry)
    }
    const random = createRecordingRandomHandler(createSeededRandom(9).handler, sink)
    const recordingClock = createRecordingClockHandler(clock.handler, sink)
    const task = wrapRecordingTaskHandler(
      createTestTaskHandler({ onSleep: ms => clock.advance(ms) }),
      sink,
    )
    const program = async (): Promise<number[]> => [
      random.randomInt(0, 100),
      await task.sleep(30) === undefined ? recordingClock.now() : -1,
      random.randomInt(0, 100),
    ]
    return { entries, outputs: await program() }
  }

  it('reproduces a recorded run from the trace alone', async () => {
    const { entries, outputs } = await recordedRun()
    const replay = createReplayingHandlers(parseTrace(entries.map(formatTraceEntry).join('\n')))
    const replayed = [
      replay.handlers.Random.randomInt(0, 100),
      await replay.handlers.Task.sleep(30) === undefined ? replay.handlers.Clock.now() : -1,
      replay.handlers.Random.randomInt(0, 100),
    ]
    expect(replayed).toEqual(outputs)
    expect(replay.cursor.consumed).toBe(entries.length)
    expect(() => replay.assertExhausted()).not.toThrow()
  })

  it('fails loudly on a divergent call instead of fabricating a value', async () => {
    const { entries } = await recordedRun()
    const replay = createReplayingHandlers(entries)
    expect(() => replay.handlers.Random.randomInt(0, 999)).toThrow(/replay divergence/)
    expect(() => replay.handlers.Clock.now()).toThrow(/replay divergence/)
  })

  it('fails loudly when the trace runs out or is left over', () => {
    const cursor = createTraceCursor([{ args: [], effect: 'Clock', op: 'now', result: 1 }])
    expect(cursor.take('Clock', 'now', [])).toBe(1)
    expect(() => cursor.take('Random', 'randomInt', [0, 1])).toThrow(/trace exhausted/)
    const leftover = createTraceCursor([{ args: [], effect: 'Clock', op: 'now', result: 1 }])
    expect(() => leftover.assertExhausted()).toThrow(/unconsumed/)
  })

  it('runs Task closures against the cursor so inner calls replay in order', async () => {
    const { entries, outputs } = await recordedRun()
    const replay = createReplayingHandlers(entries.filter(entry => entry.effect !== 'Task'))
    // Without the recorded Task.sleep the sequence diverges at index 1.
    await expect(replay.handlers.Task.allMap([0], () => replay.handlers.Random.randomInt(0, 100)))
      .resolves
      .toEqual([outputs[0]])
    expect(outputs).toHaveLength(3)
  })

  it('wakes concurrent sleepers in the recorded order', async () => {
    const entries: TraceEntry[] = []
    const program = async (handlers: RecordableHandlers): Promise<[number[], string[]]> => {
      const woke: string[] = []
      const nap = (name: string, ms: number) => async (): Promise<number> => {
        await handlers.Task.sleep(ms)
        woke.push(name)
        return handlers.Random.randomInt(0, 1_000_000)
      }
      const draws = await handlers.Task.all([nap('slow', 30), nap('fast', 1), nap('slow too', 30)])
      return [draws, woke]
    }
    const live = await program(wrapRecordingHandlers(defaultHandlers, entry => entries.push(entry)))
    expect(live[1]).toEqual(['fast', 'slow', 'slow too'])
    const replay = createReplayingHandlers(entries)
    expect(await program(replay.handlers)).toEqual(live)
    expect(() => replay.assertExhausted()).not.toThrow()
  })

  it('rejects a sleep the trace does not hold', async () => {
    const { entries } = await recordedRun()
    const replay = createReplayingHandlers(entries)
    await expect(replay.handlers.Task.sleep(31)).rejects.toThrow(/replay divergence/)
    const first = replay.handlers.Task.sleep(30)
    await expect(replay.handlers.Task.sleep(30)).rejects.toThrow(/replay divergence/)
    replay.handlers.Random.randomInt(0, 100)
    await expect(first).resolves.toBeUndefined()
  })
})
