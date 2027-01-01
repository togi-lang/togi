/* oxlint-disable require-yield -- clauses are generator functions by protocol even when they never yield */
/* eslint-disable sonarjs/generator-without-yield, sonarjs/no-identical-functions -- clauses must be generator functions by protocol even when they never yield, and the sync/async twins intentionally mirror each other */
import type {
  CtlAsyncGenResume,
  CtlAsyncResume,
  CtlGenResume,
  CtlRequest,
  CtlResume,
} from '../src'

import { describe, expect, it } from 'vitest'

import { CtlExit, handleCtl, handleCtlAsync, handleCtlAsyncGen, handleCtlGen } from '../src'

const resumeOnce = 'togi: resume called more than once'

const messageOf = (error: unknown): string =>
  error instanceof Error ? error.message : String(error)

/** Performs two `Calc` operations and adds their answers. */
function* addCode(): Generator<CtlRequest, number, number> {
  const a: number = yield { args: [2, 3], effect: 'Calc', op: 'add' }
  const b: number = yield { args: [4, 5], effect: 'Calc', op: 'mul' }
  return a + b
}

async function* addCodeAsync(): AsyncGenerator<CtlRequest, number, number> {
  const a: number = yield { args: [2, 3], effect: 'Calc', op: 'add' }
  const b: number = yield { args: [4, 5], effect: 'Calc', op: 'mul' }
  return a + b
}

/** Performs `count` `up` operations, returning 1 for each answer. */
function* loopCode(count: number): Generator<CtlRequest, number, number> {
  let sum = 0
  for (let i = 0; i < count; i++) {
    const a: number = yield { args: [], effect: 'Calc', op: 'up' }
    sum += a
  }
  return sum
}

async function* loopCodeAsync(count: number): AsyncGenerator<CtlRequest, number, number> {
  let sum = 0
  for (let i = 0; i < count; i++) {
    const a: number = yield { args: [], effect: 'Calc', op: 'up' }
    sum += a
  }
  return sum
}

/** Drives a generator handle, answering every forwarded operation. */
const runGen = (
  gen: Generator<CtlRequest, unknown, unknown>,
  answer: (req: CtlRequest) => unknown,
): unknown => {
  let step = gen.next()
  while (!step.done) {
    step = gen.next(answer(step.value))
  }
  return step.value
}

const runGenAsync = async (
  gen: AsyncGenerator<CtlRequest, unknown, unknown>,
  answer: (req: CtlRequest) => unknown,
): Promise<unknown> => {
  let step = await gen.next()
  while (!step.done) {
    step = await gen.next(answer(step.value))
  }
  return step.value
}

describe('handleCtl', () => {
  it('resumes in the middle of a clause, with operation arguments', () => {
    const result = handleCtl(addCode(), {
      Calc: {
        * add(a: unknown, b: unknown, resume: CtlResume<number, number>) {
          const r = resume((a as number) + (b as number))
          return r * 10
        },
        * mul(a: unknown, b: unknown, resume: CtlResume<number, number>) {
          return resume((a as number) * (b as number))
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(250)
  })

  it('applies onReturn to the handled result', () => {
    const result = handleCtl(addCode(), {
      Calc: {
        * add(_a: unknown, _b: unknown, resume: CtlResume<number, number>) {
          return resume(5)
        },
        * mul(_a: unknown, _b: unknown, resume: CtlResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], function* (value) {
      return value + 100
    })
    expect(result).toBe(125)
  })

  it('never resumes: the clause value is the result and handled code stops', () => {
    let continued = false
    function* code(): Generator<CtlRequest, number, number> {
      const a: number = yield { args: [], effect: 'Calc', op: 'add' }
      continued = true
      return a
    }
    const result = handleCtl(code(), {
      Calc: {
        * add() {
          return 7
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(7)
    expect(continued).toBe(false)
  })

  it('throws when resume is called twice, and after the clause ended', () => {
    let stored: CtlResume<number, number> | undefined
    let secondMessage = ''
    const result = handleCtl(addCode(), {
      Calc: {
        * add(_a: unknown, _b: unknown, resume: CtlResume<number, number>) {
          stored = resume
          const r = resume(5)
          try {
            resume(6)
          }
          catch (error) {
            secondMessage = messageOf(error)
          }
          return r
        },
        * mul(_a: unknown, _b: unknown, resume: CtlResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(25)
    expect(secondMessage).toBe(resumeOnce)
    expect(stored).toBeDefined()
    expect(() => stored?.(1)).toThrow(resumeOnce)
  })

  it('throws when a stored resume is first called after its clause ended', () => {
    let stored: CtlResume<number, number> | undefined
    const result = handleCtl(addCode(), {
      Calc: {
        * add(_a: unknown, _b: unknown, resume: CtlResume<number, number>) {
          stored = resume
          return 3
        },
        * mul(_a: unknown, _b: unknown, resume: CtlResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(3)
    expect(() => stored?.(1)).toThrow(resumeOnce)
  })

  it('throws the unhandled-effect error for an outer operation in a clause', () => {
    expect(() => handleCtl(addCode(), {
      Calc: {
        * add() {
          yield { args: [], effect: 'Outer', op: 'bonus' }
          return 1
        },
        * mul(_a: unknown, _b: unknown, resume: CtlResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], null)).toThrow('unhandled effect Outer::bonus')
  })

  it('throws the unhandled-effect error for an outer operation in onReturn', () => {
    function* code(): Generator<CtlRequest, number, number> {
      return 5
    }
    expect(() => handleCtl(code(), {}, [], function* (value) {
      yield { args: [], effect: 'Outer', op: 'bonus' }
      return value
    })).toThrow('unhandled effect Outer::bonus')
  })

  it('throws the unhandled-effect error for an unhandled handled operation', () => {
    function* code(): Generator<CtlRequest, number, number> {
      return (yield { args: [], effect: 'Nope', op: 'x' })
    }
    expect(() => handleCtl(code(), {}, [], null)).toThrow('unhandled effect Nope::x')
  })

  it('sees an error thrown in a clause at the handle', () => {
    expect(() => handleCtl(addCode(), {
      Calc: {
        * add(): Generator<CtlRequest, number, unknown> {
          throw new Error('clause boom')
        },
        * mul(_a: unknown, _b: unknown, resume: CtlResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], null)).toThrow('clause boom')
  })

  it('sees an error thrown in handled code after resume at that resume', () => {
    function* code(): Generator<CtlRequest, number, number> {
      yield { args: [], effect: 'Calc', op: 'add' }
      throw new Error('handled boom')
    }
    const result = handleCtl(code(), {
      Calc: {
        * add(resume: CtlResume<number, number>) {
          try {
            return resume(1)
          }
          catch (error) {
            return `caught:${messageOf(error)}`
          }
        },
      },
    }, ['Calc'], null)
    expect(result).toBe('caught:handled boom')
  })

  it('passes an exit through two handlers, skipping both return clauses', () => {
    let innerReturned = false
    let outerReturned = false
    function* innerCode(): Generator<CtlRequest, CtlExit | number, number> {
      const a: number = yield { args: [], effect: 'Inner', op: 'get' }
      return new CtlExit('return', 7, a)
    }
    function* outerCode(): Generator<CtlRequest, unknown, unknown> {
      return handleCtl(innerCode(), {
        Inner: {
          * get(resume: CtlResume<number, number>) {
            return resume(41)
          },
        },
      }, ['Inner'], function* (value) {
        innerReturned = true
        return value
      })
    }
    const result = handleCtl(outerCode(), {}, [], function* (value) {
      outerReturned = true
      return value
    })
    expect(result).toBeInstanceOf(CtlExit)
    expect(result).toMatchObject({ kind: 'return', target: 7, value: 41 })
    expect(innerReturned).toBe(false)
    expect(outerReturned).toBe(false)
  })

  it('runs a clause finally when the continuation completes with an exit', () => {
    let finallyRan = false
    function* code(): Generator<CtlRequest, CtlExit | number, number> {
      const a: number = yield { args: [], effect: 'Calc', op: 'add' }
      return new CtlExit('break', 3, a)
    }
    const result = handleCtl(code(), {
      Calc: {
        * add(resume: CtlResume<number, number>) {
          try {
            return resume(9)
          }
          finally {
            finallyRan = true
          }
        },
      },
    }, ['Calc'], null)
    expect(result).toBeInstanceOf(CtlExit)
    expect(result).toMatchObject({ kind: 'break', target: 3, value: 9 })
    expect(finallyRan).toBe(true)
  })

  it('drives a few hundred tail resumes', () => {
    const result = handleCtl(loopCode(200), {
      Calc: {
        * up(resume: CtlResume<number, number>) {
          return resume(1)
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(200)
  })
})

describe('handleCtlGen', () => {
  it('resumes in the middle of a clause after an outer operation', () => {
    const seen: string[] = []
    const result = runGen(handleCtlGen(addCode(), {
      Calc: {
        * add(a: unknown, b: unknown, resume: CtlGenResume<number, number, CtlRequest>) {
          const bonus = (yield { args: [], effect: 'Outer', op: 'bonus' }) as number
          const r = yield* resume((a as number) + (b as number))
          return r + bonus
        },
        * mul(a: unknown, b: unknown, resume: CtlGenResume<number, number, CtlRequest>) {
          return yield* resume((a as number) * (b as number))
        },
      },
    }, ['Calc'], null), (req) => {
      seen.push(`${req.effect}::${req.op}`)
      return 1000
    })
    expect(result).toBe(1025)
    expect(seen).toEqual(['Outer::bonus'])
  })

  it('forwards an outer operation performed by onReturn', () => {
    function* code(): Generator<CtlRequest, number, number> {
      return 5
    }
    const result = runGen(handleCtlGen(code(), {}, [], function* (value) {
      const bonus = (yield { args: [], effect: 'Outer', op: 'bonus' }) as number
      return value + bonus
    }), () => 37)
    expect(result).toBe(42)
  })

  it('forwards unhandled operations to the enclosing generator', () => {
    function* code(): Generator<CtlRequest, number, number> {
      const a: number = yield { args: [], effect: 'Nope', op: 'x' }
      return a + 1
    }
    const seen: string[] = []
    const result = runGen(handleCtlGen(code(), {}, [], null), (req) => {
      seen.push(`${req.effect}::${req.op}`)
      return 41
    })
    expect(result).toBe(42)
    expect(seen).toEqual(['Nope::x'])
  })

  it('never resumes: the clause value is the result and handled code stops', () => {
    let continued = false
    function* code(): Generator<CtlRequest, number, number> {
      const a: number = yield { args: [], effect: 'Calc', op: 'add' }
      continued = true
      return a
    }
    const result = runGen(handleCtlGen(code(), {
      Calc: {
        * add() {
          return 7
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe(7)
    expect(continued).toBe(false)
  })

  it('throws when resume is called twice, and after the clause ended', () => {
    let stored: CtlGenResume<number, number, CtlRequest> | undefined
    let secondMessage = ''
    const result = runGen(handleCtlGen(addCode(), {
      Calc: {
        * add(_a: unknown, _b: unknown, resume: CtlGenResume<number, number, CtlRequest>) {
          stored = resume
          const r = yield* resume(5)
          try {
            yield* resume(6)
          }
          catch (error) {
            secondMessage = messageOf(error)
          }
          return r
        },
        * mul(_a: unknown, _b: unknown, resume: CtlGenResume<number, number, CtlRequest>) {
          return yield* resume(20)
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe(25)
    expect(secondMessage).toBe(resumeOnce)
    expect(stored).toBeDefined()
    expect(() => {
      stored?.(1).next()
    }).toThrow(resumeOnce)
  })

  it('throws when a stored resume is first driven after its clause ended', () => {
    let stored: CtlGenResume<number, number, CtlRequest> | undefined
    const result = runGen(handleCtlGen(addCode(), {
      Calc: {
        * add(_a: unknown, _b: unknown, resume: CtlGenResume<number, number, CtlRequest>) {
          stored = resume
          return 3
        },
        * mul(_a: unknown, _b: unknown, resume: CtlGenResume<number, number, CtlRequest>) {
          return yield* resume(20)
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe(3)
    expect(() => {
      stored?.(1).next()
    }).toThrow(resumeOnce)
  })

  it('sees an error thrown in a clause at the handle', () => {
    expect(() => runGen(handleCtlGen(addCode(), {
      Calc: {
        * add(): Generator<CtlRequest, number, unknown> {
          throw new Error('clause boom')
        },
        * mul(_a: unknown, _b: unknown, resume: CtlGenResume<number, number, CtlRequest>) {
          return yield* resume(20)
        },
      },
    }, ['Calc'], null), () => 0)).toThrow('clause boom')
  })

  it('sees an error thrown in handled code after resume at that resume', () => {
    function* code(): Generator<CtlRequest, number, number> {
      yield { args: [], effect: 'Calc', op: 'add' }
      throw new Error('handled boom')
    }
    const result = runGen(handleCtlGen(code(), {
      Calc: {
        * add(resume: CtlGenResume<number, number, CtlRequest>) {
          try {
            return yield* resume(1)
          }
          catch (error) {
            return `caught:${messageOf(error)}`
          }
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe('caught:handled boom')
  })

  it('passes an exit through two handlers, skipping both return clauses', () => {
    let innerReturned = false
    let outerReturned = false
    let finallyRan = false
    function* innerCode(): Generator<CtlRequest, CtlExit | number, number> {
      const a: number = yield { args: [], effect: 'Inner', op: 'get' }
      return new CtlExit('return', 7, a)
    }
    function* outerCode(): Generator<CtlRequest, unknown, unknown> {
      return yield* handleCtlGen(innerCode(), {
        Inner: {
          * get(resume: CtlGenResume<number, number, CtlRequest>) {
            try {
              return yield* resume(41)
            }
            finally {
              finallyRan = true
            }
          },
        },
      }, ['Inner'], function* (value) {
        innerReturned = true
        return value
      })
    }
    const result = runGen(handleCtlGen(outerCode(), {}, [], function* (value) {
      outerReturned = true
      return value
    }), () => 0)
    expect(result).toBeInstanceOf(CtlExit)
    expect(result).toMatchObject({ kind: 'return', target: 7, value: 41 })
    expect(innerReturned).toBe(false)
    expect(outerReturned).toBe(false)
    expect(finallyRan).toBe(true)
  })

  it('drives 500 operations whose clauses wait on resume', () => {
    const result = runGen(handleCtlGen(loopCode(500), {
      Calc: {
        * up(resume: CtlGenResume<number, number, CtlRequest>) {
          return yield* resume(1)
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe(500)
  })
})

describe('handleCtlAsync', () => {
  it('resumes in the middle of a clause, with operation arguments', async () => {
    const result = await handleCtlAsync(addCodeAsync(), {
      Calc: {
        async* add(a: unknown, b: unknown, resume: CtlAsyncResume<number, number>) {
          const r = await resume((a as number) + (b as number))
          return r * 10
        },
        async* mul(a: unknown, b: unknown, resume: CtlAsyncResume<number, number>) {
          return resume((a as number) * (b as number))
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(250)
  })

  it('applies onReturn to the handled result', async () => {
    const result = await handleCtlAsync(addCodeAsync(), {
      Calc: {
        async* add(_a: unknown, _b: unknown, resume: CtlAsyncResume<number, number>) {
          return resume(5)
        },
        async* mul(_a: unknown, _b: unknown, resume: CtlAsyncResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], async function* (value) {
      return value + 100
    })
    expect(result).toBe(125)
  })

  it('never resumes: the clause value is the result and handled code stops', async () => {
    let continued = false
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      const a: number = yield { args: [], effect: 'Calc', op: 'add' }
      continued = true
      return a
    }
    const result = await handleCtlAsync(code(), {
      Calc: {
        async* add() {
          return 7
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(7)
    expect(continued).toBe(false)
  })

  it('throws when resume is called twice, and after the clause ended', async () => {
    let secondMessage = ''
    let storedPlain: CtlAsyncResume<number, number> | undefined
    const result = await handleCtlAsync(addCodeAsync(), {
      Calc: {
        async* add(_a: unknown, _b: unknown, resume: CtlAsyncResume<number, number>) {
          storedPlain = resume
          const r = await resume(5)
          try {
            await resume(6)
          }
          catch (error) {
            secondMessage = messageOf(error)
          }
          return r
        },
        async* mul(_a: unknown, _b: unknown, resume: CtlAsyncResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(25)
    expect(secondMessage).toBe(resumeOnce)
    expect(storedPlain).toBeDefined()
    await expect(storedPlain?.(1)).rejects.toThrow(resumeOnce)
  })

  it('throws the unhandled-effect error for an outer operation in a clause', async () => {
    await expect(handleCtlAsync(addCodeAsync(), {
      Calc: {
        async* add() {
          yield { args: [], effect: 'Outer', op: 'bonus' }
          return 1
        },
        async* mul(_a: unknown, _b: unknown, resume: CtlAsyncResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], null)).rejects.toThrow('unhandled effect Outer::bonus')
  })

  it('throws the unhandled-effect error for an outer operation in onReturn', async () => {
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      return 5
    }
    await expect(handleCtlAsync(code(), {}, [], async function* (value) {
      yield { args: [], effect: 'Outer', op: 'bonus' }
      return value
    })).rejects.toThrow('unhandled effect Outer::bonus')
  })

  it('throws the unhandled-effect error for an unhandled handled operation', async () => {
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      return (yield { args: [], effect: 'Nope', op: 'x' })
    }
    await expect(handleCtlAsync(code(), {}, [], null))
      .rejects
      .toThrow('unhandled effect Nope::x')
  })

  it('sees an error thrown in a clause at the handle', async () => {
    await expect(handleCtlAsync(addCodeAsync(), {
      Calc: {
        async* add(): AsyncGenerator<CtlRequest, number, unknown> {
          throw new Error('clause boom')
        },
        async* mul(_a: unknown, _b: unknown, resume: CtlAsyncResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], null)).rejects.toThrow('clause boom')
  })

  it('sees an error thrown in handled code after resume at that resume', async () => {
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      yield { args: [], effect: 'Calc', op: 'add' }
      throw new Error('handled boom')
    }
    const result = await handleCtlAsync(code(), {
      Calc: {
        async* add(resume: CtlAsyncResume<number, number>) {
          try {
            return await resume(1)
          }
          catch (error) {
            return `caught:${messageOf(error)}`
          }
        },
      },
    }, ['Calc'], null)
    expect(result).toBe('caught:handled boom')
  })

  it('passes an exit through two handlers, skipping both return clauses', async () => {
    let innerReturned = false
    let outerReturned = false
    async function* innerCode(): AsyncGenerator<CtlRequest, CtlExit | number, number> {
      const a: number = yield { args: [], effect: 'Inner', op: 'get' }
      return new CtlExit('return', 7, a)
    }
    async function* outerCode(): AsyncGenerator<CtlRequest, unknown, unknown> {
      return handleCtlAsync(innerCode(), {
        Inner: {
          async* get(resume: CtlAsyncResume<number, number>) {
            return resume(41)
          },
        },
      }, ['Inner'], async function* (value) {
        innerReturned = true
        return value
      })
    }
    const result = await handleCtlAsync(outerCode(), {}, [], async function* (value) {
      outerReturned = true
      return value
    })
    expect(result).toBeInstanceOf(CtlExit)
    expect(result).toMatchObject({ kind: 'return', target: 7, value: 41 })
    expect(innerReturned).toBe(false)
    expect(outerReturned).toBe(false)
  })

  it('drives 10,000 tail resumes without growing the stack', async () => {
    const result = await handleCtlAsync(loopCodeAsync(10_000), {
      Calc: {
        async* up(resume: CtlAsyncResume<number, number>) {
          return resume(1)
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(10_000)
  })
})

describe('handleCtlAsyncGen', () => {
  it('resumes in the middle of a clause after an outer operation', async () => {
    const seen: string[] = []
    const result = await runGenAsync(handleCtlAsyncGen(addCodeAsync(), {
      Calc: {
        async* add(a: unknown, b: unknown, resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          const bonus = (yield { args: [], effect: 'Outer', op: 'bonus' }) as number
          const r = yield* resume((a as number) + (b as number))
          return r + bonus
        },
        async* mul(a: unknown, b: unknown, resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          return yield* resume((a as number) * (b as number))
        },
      },
    }, ['Calc'], null), (req) => {
      seen.push(`${req.effect}::${req.op}`)
      return 1000
    })
    expect(result).toBe(1025)
    expect(seen).toEqual(['Outer::bonus'])
  })

  it('forwards an outer operation performed by onReturn', async () => {
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      return 5
    }
    const result = await runGenAsync(handleCtlAsyncGen(code(), {}, [], async function* (value) {
      const bonus = (yield { args: [], effect: 'Outer', op: 'bonus' }) as number
      return value + bonus
    }), () => 37)
    expect(result).toBe(42)
  })

  it('forwards unhandled operations to the enclosing generator', async () => {
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      const a: number = yield { args: [], effect: 'Nope', op: 'x' }
      return a + 1
    }
    const seen: string[] = []
    const result = await runGenAsync(handleCtlAsyncGen(code(), {}, [], null), (req) => {
      seen.push(`${req.effect}::${req.op}`)
      return 41
    })
    expect(result).toBe(42)
    expect(seen).toEqual(['Nope::x'])
  })

  it('never resumes: the clause value is the result and handled code stops', async () => {
    let continued = false
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      const a: number = yield { args: [], effect: 'Calc', op: 'add' }
      continued = true
      return a
    }
    const result = await runGenAsync(handleCtlAsyncGen(code(), {
      Calc: {
        async* add() {
          return 7
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe(7)
    expect(continued).toBe(false)
  })

  it('throws when resume is called twice, and after the clause ended', async () => {
    let stored: CtlAsyncGenResume<number, number, CtlRequest> | undefined
    let secondMessage = ''
    const result = await runGenAsync(handleCtlAsyncGen(addCodeAsync(), {
      Calc: {
        async* add(_a: unknown, _b: unknown, resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          stored = resume
          const r = yield* resume(5)
          try {
            yield* resume(6)
          }
          catch (error) {
            secondMessage = messageOf(error)
          }
          return r
        },
        async* mul(_a: unknown, _b: unknown, resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          return yield* resume(20)
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe(25)
    expect(secondMessage).toBe(resumeOnce)
    expect(stored).toBeDefined()
    await expect(stored?.(1).next()).rejects.toThrow(resumeOnce)
  })

  it('throws when a stored resume is first driven after its clause ended', async () => {
    let stored: CtlAsyncGenResume<number, number, CtlRequest> | undefined
    const result = await runGenAsync(handleCtlAsyncGen(addCodeAsync(), {
      Calc: {
        async* add(_a: unknown, _b: unknown, resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          stored = resume
          return 3
        },
        async* mul(_a: unknown, _b: unknown, resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          return yield* resume(20)
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe(3)
    await expect(stored?.(1).next()).rejects.toThrow(resumeOnce)
  })

  it('sees an error thrown in a clause at the handle', async () => {
    await expect(runGenAsync(handleCtlAsyncGen(addCodeAsync(), {
      Calc: {
        async* add(): AsyncGenerator<CtlRequest, number, unknown> {
          throw new Error('clause boom')
        },
        async* mul(_a: unknown, _b: unknown, resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          return yield* resume(20)
        },
      },
    }, ['Calc'], null), () => 0)).rejects.toThrow('clause boom')
  })

  it('sees an error thrown in handled code after resume at that resume', async () => {
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      yield { args: [], effect: 'Calc', op: 'add' }
      throw new Error('handled boom')
    }
    const result = await runGenAsync(handleCtlAsyncGen(code(), {
      Calc: {
        async* add(resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          try {
            return yield* resume(1)
          }
          catch (error) {
            return `caught:${messageOf(error)}`
          }
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe('caught:handled boom')
  })

  it('passes an exit through two handlers, skipping both return clauses', async () => {
    let innerReturned = false
    let outerReturned = false
    async function* innerCode(): AsyncGenerator<CtlRequest, CtlExit | number, number> {
      const a: number = yield { args: [], effect: 'Inner', op: 'get' }
      return new CtlExit('return', 7, a)
    }
    async function* outerCode(): AsyncGenerator<CtlRequest, unknown, unknown> {
      return yield* handleCtlAsyncGen(innerCode(), {
        Inner: {
          async* get(resume: CtlAsyncGenResume<number, number, CtlRequest>) {
            return yield* resume(41)
          },
        },
      }, ['Inner'], async function* (value) {
        innerReturned = true
        return value
      })
    }
    const result = await runGenAsync(handleCtlAsyncGen(outerCode(), {}, [], async function* (value) {
      outerReturned = true
      return value
    }), () => 0)
    expect(result).toBeInstanceOf(CtlExit)
    expect(result).toMatchObject({ kind: 'return', target: 7, value: 41 })
    expect(innerReturned).toBe(false)
    expect(outerReturned).toBe(false)
  })

  it('drives 10,000 tail resumes without growing the stack', async () => {
    const result = await runGenAsync(handleCtlAsyncGen(loopCodeAsync(10_000), {
      Calc: {
        async* up(resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          return yield* resume(1)
        },
      },
    }, ['Calc'], null), () => 0)
    expect(result).toBe(10_000)
  })
})

describe('errors while another clause waits on resume', () => {
  const ask: CtlRequest = { args: [], effect: 'Ask', op: 'ask' }
  it('generator form: a later clause and onReturn throw at the waiting resume', () => {
    const body = function* (count: number): Generator<CtlRequest, string, unknown> {
      for (let index = 0; index < count; index += 1) {
        yield ask
      }
      return 'done'
    }
    const run = (count: number, failsAt: number, returnFails: boolean): string => {
      let calls = 0
      const handlers = {
        Ask: {
          * ask(resume: CtlGenResume<undefined, string, CtlRequest>): Generator<CtlRequest, string, unknown> {
            calls += 1
            if (calls === failsAt) {
              throw new Error('clause')
            }
            try {
              return yield* resume(undefined)
            }
            catch (error) {
              return `caught ${(error as Error).message}`
            }
          },
        },
      }
      const onReturn = function* (value: string): Generator<CtlRequest, string, unknown> {
        if (returnFails) {
          throw new Error('return')
        }
        return value
      }
      const step = handleCtlGen(body(count), handlers, ['Ask'], onReturn).next()
      return String(step.value)
    }
    expect(run(2, 2, false)).toBe('caught clause')
    expect(run(3, 3, false)).toBe('caught clause')
    expect(run(1, 0, true)).toBe('caught return')
    expect(() => run(1, 1, false)).toThrow('clause')
  })
})

describe('raw AsyncGenerator yields', () => {
  it('handleCtlAsync drives a sync generator yielding an AsyncGenerator with handled operations', async () => {
    async function* inner(): AsyncGenerator<CtlRequest, number, number> {
      const a: number = yield { args: [2, 3], effect: 'Calc', op: 'add' }
      return a + 1
    }
    function* syncCode(): Generator<CtlRequest, number, number> {
      const v: number = yield inner() as never
      const b: number = yield { args: [4, 5], effect: 'Calc', op: 'mul' }
      return v + b
    }
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      return yield* syncCode()
    }
    const result = await handleCtlAsync(code(), {
      Calc: {
        async* add(a: unknown, b: unknown, resume: CtlAsyncResume<number, number>) {
          return resume((a as number) + (b as number))
        },
        async* mul(_a: unknown, _b: unknown, resume: CtlAsyncResume<number, number>) {
          return resume(20)
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(26)
  })

  it('handleCtlAsyncGen drives a yielded AsyncGenerator, handling inner and forwarding outer operations', async () => {
    async function* inner(): AsyncGenerator<CtlRequest, number, number> {
      const a: number = yield { args: [], effect: 'Inner', op: 'get' }
      const b: number = yield { args: [], effect: 'Outer', op: 'bonus' }
      return a + b
    }
    function* syncCode(): Generator<CtlRequest, number, number> {
      const v: number = yield inner() as never
      const c: number = yield { args: [], effect: 'Outer', op: 'after' }
      return v + c
    }
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      return yield* syncCode()
    }
    const seen: string[] = []
    const result = await runGenAsync(handleCtlAsyncGen(code(), {
      Inner: {
        async* get(resume: CtlAsyncGenResume<number, number, CtlRequest>) {
          const extra = (yield { args: [], effect: 'Outer', op: 'clauseBonus' }) as number
          return yield* resume(10 + extra)
        },
      },
    }, ['Inner'], null), (req) => {
      seen.push(`${req.effect}::${req.op}`)
      if (req.op === 'clauseBonus') {
        return 1
      }
      if (req.op === 'bonus') {
        return 100
      }
      return 1000
    })
    expect(seen).toEqual(['Outer::clauseBonus', 'Outer::bonus', 'Outer::after'])
    expect(result).toBe(1111)
  })

  it('handleCtlAsync propagates an early CtlExit from inside the yielded AsyncGenerator', async () => {
    let continued = false
    let finallyRan = false
    let returned = false
    async function* inner(): AsyncGenerator<CtlRequest, CtlExit | number, number> {
      const a: number = yield { args: [], effect: 'Calc', op: 'add' }
      return new CtlExit('return', 7, a)
    }
    function* syncCode(): Generator<CtlRequest, number, number> {
      const v: number = yield inner() as never
      continued = true
      return v
    }
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      return yield* syncCode()
    }
    const result = await handleCtlAsync(code(), {
      Calc: {
        async* add(resume: CtlAsyncResume<number, number>) {
          try {
            return await resume(41)
          }
          finally {
            finallyRan = true
          }
        },
      },
    }, ['Calc'], async function* (value) {
      returned = true
      return value
    })
    expect(result).toBeInstanceOf(CtlExit)
    expect(result).toMatchObject({ kind: 'return', target: 7, value: 41 })
    expect(continued).toBe(false)
    expect(finallyRan).toBe(true)
    expect(returned).toBe(false)
  })

  it('handleCtlAsyncGen propagates an immediate CtlExit from the yielded AsyncGenerator', async () => {
    let continued = false
    let returned = false
    async function* inner(): AsyncGenerator<CtlRequest, CtlExit | number, number> {
      return new CtlExit('break', 3, 99)
    }
    function* syncCode(): Generator<CtlRequest, number, number> {
      const v: number = yield inner() as never
      continued = true
      return v
    }
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      return yield* syncCode()
    }
    const result = await runGenAsync(handleCtlAsyncGen(code(), {}, [], async function* (value) {
      returned = true
      return value
    }), () => 0)
    expect(result).toBeInstanceOf(CtlExit)
    expect(result).toMatchObject({ kind: 'break', target: 3, value: 99 })
    expect(continued).toBe(false)
    expect(returned).toBe(false)
  })

  it('handleCtlAsync does not misidentify a request shape or a hostile next-only object as an AsyncGenerator', async () => {
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      return yield { args: [2, 3], effect: 'Calc', op: 'add' }
    }
    const result = await handleCtlAsync(code(), {
      Calc: {
        async* add(a: unknown, b: unknown, resume: CtlAsyncResume<number, number>) {
          return resume((a as number) + (b as number))
        },
      },
    }, ['Calc'], null)
    expect(result).toBe(5)

    let nextCalled = false
    const hostile = {
      next: () => {
        nextCalled = true
        return { done: true, value: 1 }
      },
    }
    async function* hostileCode(): AsyncGenerator<CtlRequest, number, number> {
      return yield hostile as never
    }
    await expect(handleCtlAsync(hostileCode(), {}, [], null))
      .rejects
      .toThrow('unhandled effect undefined::undefined')
    expect(nextCalled).toBe(false)
  })

  it('handleCtlAsyncGen forwards a hostile next-only object instead of driving it as an AsyncGenerator', async () => {
    let nextCalled = false
    const hostile = {
      next: () => {
        nextCalled = true
        return { done: true, value: 1 }
      },
    }
    async function* code(): AsyncGenerator<CtlRequest, number, number> {
      return yield hostile as never
    }
    let forwarded: unknown
    const result = await runGenAsync(handleCtlAsyncGen(code(), {}, [], null), (req) => {
      forwarded = req
      return 42
    })
    expect(result).toBe(42)
    expect(forwarded).toBe(hostile)
    expect(nextCalled).toBe(false)
  })
})
