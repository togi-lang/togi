/**
 * The general driver for `ctl` handles (ADR-0016): drives a generator
 * that performs operations by yielding `{ effect, op, args }` requests
 * and receiving the operation's answer as the value fed back through
 * `gen.next(value)`. Each request whose effect is in `handled` is
 * dispatched to `handlers[effect][op](...args, resume)`; the clause is
 * itself a generator (an async generator in the async forms) that may
 * yield operations for effects this handle does not handle. In the
 * generator forms those outer operations are forwarded with `yield`
 * to the enclosing generator, which answers them; in the plain forms
 * there is nowhere to forward to, so they throw the unhandled-effect
 * error.
 *
 * `resume(value)` runs the handled code from the operation under this
 * same handler and returns its result (in the generator forms the
 * clause drives it with `yield* resume(value)`). `resume` is one-shot
 * and live only while its clause is running: a second call, or a call
 * after the clause ended, throws `togi: resume called more than once`.
 * When the handled code finishes, `onReturn` (when not `null`) is
 * driven the same way and its result becomes the handle's result;
 * without a `return` clause the handled result passes through.
 *
 * Exits: a `return`, `break`, `continue` or `?` in the handled code, a
 * clause or `onReturn` that leaves the enclosing function or loop is
 * represented by one {@link CtlExit} instance, `{ kind, target, value }`:
 * `kind` is `'return'` (also used for `?`), `'break'` or `'continue'`;
 * `target` is the compiler-assigned id of the function or loop being
 * left; `value` is the exit value (`undefined` for `break`/`continue`).
 * The compiler builds these, e.g. `new CtlExit('return', 3, value)`.
 * Every driver here returns an exit unchanged as the handle's result,
 * skipping `onReturn`, and each enclosing handle passes it on; the
 * handle site in the target function or loop acts on it. Because
 * `resume` must unwind its clause when the continuation completes
 * with an exit, `resume` throws the {@link CtlExit} in that case and
 * the driver catches it back at the clause boundary; a clause may
 * equally return a {@link CtlExit} as its value.
 *
 * Raw async generators: a sync generator cannot `yield*` an async
 * generator, so the compiler yields the `AsyncGenerator` object
 * itself for the enclosing async context to drive. The async forms
 * recognize such a yielded object (an async iterator with a `next`
 * method, never a plain request shape), drive it under the same
 * handlers, and feed its return value back into the enclosing
 * generator; a {@link CtlExit} it returns passes through instead.
 *
 * Stack use: a clause that waits on `resume` keeps its frame, so in
 * `handleCtl` and `handleCtlGen` the number of operations handled this
 * way is limited by the JavaScript stack (about a thousand with Node's
 * defaults). The async forms suspend at `await` and are not limited.
 * Clauses that only end in `resume` do not reach this driver: the
 * compiler turns them into a loop.
 */

/** A clause in a plain async handle; it `await`s its `resume`. */
export type CtlAsyncClause<Outer extends CtlRequest> = (
  ...params: never[]
) => AsyncGenerator<Outer, unknown, unknown>

/** A clause in an async generator handle; it `yield*`s its `resume`. */
export type CtlAsyncGenClause<Outer extends CtlRequest> = (
  ...params: never[]
) => AsyncGenerator<Outer, unknown, unknown>

/** The one-shot continuation an async generator clause drives with `yield*`. */
export type CtlAsyncGenResume<Feed, Done, Outer extends CtlRequest> = (
  value: Feed,
) => AsyncGenerator<Outer, Done, unknown>

/** The `return` clause of an async handle. */
export type CtlAsyncOnReturn<Outer extends CtlRequest, R, Done> = (
  value: R,
) => AsyncGenerator<Outer, Done, unknown>

/** The one-shot continuation an async clause awaits. */
export type CtlAsyncResume<Feed, Done> = (value: Feed) => Promise<Done>

/**
 * A plain clause: receives the operation's `...args` then its
 * `resume`. Annotate the clause's parameters using
 * {@link CtlResume} for the last one; the driver only assumes this
 * protocol shape at runtime.
 */
export type CtlClause<Outer extends CtlRequest> = (
  ...params: never[]
) => Generator<Outer, unknown, unknown>

/** What kind of exit a {@link CtlExit} carries; `?` counts as `'return'`. */
export type CtlExitKind = 'break' | 'continue' | 'return'

/** A clause in a generator handle; it `yield*`s its `resume`. */
export type CtlGenClause<Outer extends CtlRequest> = (
  ...params: never[]
) => Generator<Outer, unknown, unknown>

/** The one-shot continuation a generator clause drives with `yield*`. */
export type CtlGenResume<Feed, Done, Outer extends CtlRequest> = (
  value: Feed,
) => Generator<Outer, Done, unknown>

/** Handlers keyed first by effect, then by operation. */
export type CtlHandlers<Clause> = Readonly<Record<string, Readonly<Record<string, Clause>>>>

/** The `return` clause of a synchronous handle. */
export type CtlOnReturn<Outer extends CtlRequest, R, Done> = (
  value: R,
) => Generator<Outer, Done, unknown>

/** A request yielded by handled code: the operation to perform. */
export interface CtlRequest<
  Effect extends string = string,
  Op extends string = string,
  Args extends readonly unknown[] = readonly unknown[],
> {
  args: Args
  effect: Effect
  op: Op
}

/** The one-shot continuation a plain clause drives to resume handled code. */
export type CtlResume<Feed, Done> = (value: Feed) => Done

type AsyncClauseShape<Feed, Done> = (
  ...params: [...readonly unknown[], CtlAsyncResume<Feed, Done>]
) => AsyncGenerator<CtlRequestShape, unknown, unknown>

type AsyncGenClauseShape<Feed, Done, Outer extends CtlRequest> = (
  ...params: [...readonly unknown[], CtlAsyncGenResume<Feed, Done, Outer>]
) => AsyncGenerator<Outer, unknown, unknown>

interface CtlRequestShape {
  args: readonly unknown[]
  effect: string
  op: string
}

type GenClauseShape<Feed, Done, Outer extends CtlRequest> = (
  ...params: [...readonly unknown[], CtlGenResume<Feed, Done, Outer>]
) => Generator<Outer, unknown, unknown>

/** The protocol shape clauses are called through at runtime. */
type PlainClauseShape<Feed, Done> = (
  ...params: [...readonly unknown[], CtlResume<Feed, Done>]
) => Generator<CtlRequestShape, unknown, unknown>

/** A generator on a raw-yield stack, whatever its result and feed types. */
type RawGenShape = AsyncGenerator<CtlRequestShape, unknown, unknown>

/**
 * An exit completion leaving the enclosing function or loop: see the
 * module documentation for how the compiler builds these and how the
 * drivers pass them through.
 */
export class CtlExit {
  readonly kind: CtlExitKind
  readonly target: number
  readonly value: unknown

  constructor(kind: CtlExitKind, target: number, value: unknown = undefined) {
    this.kind = kind
    this.target = target
    this.value = value
  }
}

const resumeError = (): Error => new Error('togi: resume called more than once')

const unhandledError = (req: CtlRequestShape): Error =>
  new Error(`unhandled effect ${req.effect}::${req.op}`)

/**
 * Whether a yielded value is a raw `AsyncGenerator` object for the
 * enclosing async context to drive: an object with both
 * `Symbol.asyncIterator` and a `next` method. A request shape or a
 * hostile plain object with only `next` is not one.
 */
const isAsyncGenerator = (
  value: unknown,
): value is AsyncGenerator<CtlRequestShape, unknown, unknown> =>
  typeof value === 'object'
  && value !== null
  && typeof (value as { [Symbol.asyncIterator]?: unknown })[Symbol.asyncIterator] === 'function'
  && typeof (value as { next?: unknown }).next === 'function'

/** The generator currently producing steps on a raw-yield stack. */
const stackTop = (stack: readonly RawGenShape[]): RawGenShape => {
  const top = stack.at(-1)
  if (top === undefined) {
    throw new Error('togi: internal generator stack is empty')
  }
  return top
}

/** The generator below the top of a raw-yield stack (which has a parent). */
const stackParent = (stack: readonly RawGenShape[]): RawGenShape => {
  const parent = stack.at(-2)
  if (parent === undefined) {
    throw new Error('togi: internal generator stack is empty')
  }
  return parent
}

/** The identity `return` clause: without one, the result already has the handle's result type. */
// eslint-disable-next-line ts/no-unnecessary-type-assertion -- `Done` defaults to `R`, which tsc cannot assume here
const identityReturn = <R, Done>(value: R): Done => value as never as Done

/** Drives a clause or `return` clause generator that may not yield. */
const drivePlain = (gen: Generator<CtlRequestShape, unknown, unknown>): unknown => {
  try {
    const step = gen.next()
    if (!step.done) {
      throw unhandledError(step.value)
    }
    return step.value
  }
  catch (error) {
    if (error instanceof CtlExit) {
      return error
    }
    throw error
  }
}

/** The async counterpart of {@link drivePlain}. */
const drivePlainAsync = async (
  gen: AsyncGenerator<CtlRequestShape, unknown, unknown>,
): Promise<unknown> => {
  try {
    const step = await gen.next()
    if (!step.done) {
      throw unhandledError(step.value)
    }
    return step.value
  }
  catch (error) {
    if (error instanceof CtlExit) {
      return error
    }
    throw error
  }
}

/**
 * Drives `gen` under `handlers` in a plain enclosing function. The
 * result is the clause's or `onReturn`'s value, or a {@link CtlExit}
 * passing through to the handle site. See the module documentation.
 */
export const handleCtl = <
  Req extends CtlRequest = CtlRequest,
  R = unknown,
  Feed = unknown,
  Outer extends CtlRequest = CtlRequest,
  Done = R,
>(
  gen: Generator<Req, R, Feed>,
  handlers: CtlHandlers<CtlClause<Outer>>,
  handled: readonly string[],
  onReturn: CtlOnReturn<Outer, R, Done> | null,
): CtlExit | Done => {
  const clauseMap = handlers as CtlHandlers<CtlClause<Outer> | undefined>
  // eslint-disable-next-line sonarjs/function-return-type -- a clause result or a passing exit: the protocol return
  const drive = (step: IteratorResult<Req, R>): CtlExit | Done => {
    if (step.done) {
      if (step.value instanceof CtlExit) {
        return step.value
      }
      if (onReturn === null) {
        return identityReturn(step.value)
      }
      const out = drivePlain(onReturn(step.value))
      if (out instanceof CtlExit) {
        return out
      }
      return out as Done
    }
    const req: CtlRequestShape = step.value
    if (!handled.includes(req.effect)) {
      throw unhandledError(req)
    }
    const handler = clauseMap[req.effect]?.[req.op]
    if (handler === undefined) {
      throw unhandledError(req)
    }
    let used = false
    let live = true
    const resume = (value: Feed): Done => {
      if (used || !live) {
        throw resumeError()
      }
      used = true
      const result = drive(gen.next(value))
      if (result instanceof CtlExit) {
        throw result
      }
      return result
    }
    const clause = handler as never as PlainClauseShape<Feed, Done>
    let out: unknown
    try {
      out = drivePlain(clause(...req.args, resume))
    }
    finally {
      live = false
    }
    if (out instanceof CtlExit) {
      return out
    }
    return out as Done
  }
  return drive(gen.next())
}

/**
 * Drives the async generator `gen` under `handlers` in a plain async
 * enclosing function. The result is the clause's or `onReturn`'s
 * value, or a {@link CtlExit} passing through to the handle site.
 */
export const handleCtlAsync = async <
  Req extends CtlRequest = CtlRequest,
  R = unknown,
  Feed = unknown,
  Outer extends CtlRequest = CtlRequest,
  Done = R,
>(
  gen: AsyncGenerator<Req, R, Feed>,
  handlers: CtlHandlers<CtlAsyncClause<Outer>>,
  handled: readonly string[],
  onReturn: CtlAsyncOnReturn<Outer, R, Done> | null,
): Promise<CtlExit | Done> => {
  const clauseMap = handlers as CtlHandlers<CtlAsyncClause<Outer> | undefined>

  const drive = async (
    step: IteratorResult<CtlRequestShape, unknown>,
    stack: readonly RawGenShape[],
  ): Promise<CtlExit | Done> => {
    if (step.done) {
      if (step.value instanceof CtlExit) {
        return step.value
      }
      if (stack.length === 1) {
        if (onReturn === null) {
          return identityReturn(step.value)
        }
        const out = await drivePlainAsync(onReturn(step.value as R))
        if (out instanceof CtlExit) {
          return out
        }
        return out as Done
      }
      return drive(await stackParent(stack).next(step.value), stack.slice(0, -1))
    }
    if (isAsyncGenerator(step.value)) {
      const inner: RawGenShape = step.value
      return drive(await inner.next(), [...stack, inner])
    }
    const req: CtlRequestShape = step.value
    if (!handled.includes(req.effect)) {
      throw unhandledError(req)
    }
    const handler = clauseMap[req.effect]?.[req.op]
    if (handler === undefined) {
      throw unhandledError(req)
    }
    const active = stackTop(stack)
    let used = false
    let live = true
    const resume = async (value: Feed): Promise<Done> => {
      if (used || !live) {
        throw resumeError()
      }
      used = true
      const result = await drive(await active.next(value), stack)
      if (result instanceof CtlExit) {
        throw result
      }
      return result
    }
    const clause = handler as never as AsyncClauseShape<Feed, Done>
    let out: unknown
    try {
      out = await drivePlainAsync(clause(...req.args, resume))
    }
    finally {
      live = false
    }
    if (out instanceof CtlExit) {
      return out
    }
    return out as Done
  }
  return drive(await gen.next(), [gen])
}

/**
 * Drives the async generator `gen` under `handlers` as an async
 * generator: unhandled operations and outer operations yielded by
 * clauses and `onReturn` are forwarded with `yield` to the enclosing
 * async generator. The result is the clause's or `onReturn`'s value,
 * or a {@link CtlExit} passing through to the handle site.
 */
export async function* handleCtlAsyncGen<
  Req extends CtlRequest = CtlRequest,
  R = unknown,
  Feed = unknown,
  Outer extends CtlRequest = CtlRequest,
  Done = R,
>(
  gen: AsyncGenerator<Req, R, Feed>,
  handlers: CtlHandlers<CtlAsyncGenClause<Outer>>,
  handled: readonly string[],
  onReturn: CtlAsyncOnReturn<Outer, R, Done> | null,
): AsyncGenerator<Outer, CtlExit | Done, unknown> {
  const clauseMap = handlers as CtlHandlers<CtlAsyncGenClause<Outer> | undefined>
  // eslint-disable-next-line sonarjs/cognitive-complexity -- the drive loop is the protocol state machine
  const drive = async function* (
    step: IteratorResult<CtlRequestShape, unknown>,
    stack: readonly RawGenShape[],
  ): AsyncGenerator<Outer, CtlExit | Done, unknown> {
    let current = step
    let activeStack = stack
    while (!current.done) {
      if (isAsyncGenerator(current.value)) {
        const inner: RawGenShape = current.value
        activeStack = [...activeStack, inner]
        current = await inner.next()
        continue
      }
      const req: CtlRequestShape = current.value
      if (!handled.includes(req.effect)) {
        const feed: unknown = yield req as Outer
        current = await stackTop(activeStack).next(feed)
        continue
      }
      const handler = clauseMap[req.effect]?.[req.op]
      if (handler === undefined) {
        throw unhandledError(req)
      }
      const active = stackTop(activeStack)
      const resumeStack = activeStack
      let used = false
      let live = true
      const resume = async function* (value: Feed): AsyncGenerator<Outer, Done, unknown> {
        if (used || !live) {
          throw resumeError()
        }
        used = true
        const result = yield* drive(await active.next(value), resumeStack)
        if (result instanceof CtlExit) {
          throw result
        }
        return result
      }
      const clause = handler as never as AsyncGenClauseShape<Feed, Done, Outer>
      let out: unknown
      try {
        out = yield* clause(...req.args, resume)
      }
      catch (error) {
        if (error instanceof CtlExit) {
          out = error
        }
        else {
          throw error
        }
      }
      finally {
        live = false
      }
      if (out instanceof CtlExit) {
        return out
      }
      return out as Done
    }
    if (current.value instanceof CtlExit) {
      return current.value
    }
    if (activeStack.length > 1) {
      return yield* drive(
        await stackParent(activeStack).next(current.value),
        activeStack.slice(0, -1),
      )
    }
    if (onReturn === null) {
      return identityReturn(current.value)
    }
    const out = yield* onReturn(current.value as R)
    if (out instanceof CtlExit) {
      return out
    }
    return out
  }
  return yield* drive(await gen.next(), [gen])
}

/**
 * Drives `gen` under `handlers` as a generator: unhandled operations and outer operations yielded by
 * clauses and `onReturn` are forwarded with `yield` to the enclosing
 * generator. The result is the clause's or `onReturn`'s value,
 * or a {@link CtlExit} passing through to the handle site.
 */
export function* handleCtlGen<
  Req extends CtlRequest = CtlRequest,
  R = unknown,
  Feed = unknown,
  Outer extends CtlRequest = CtlRequest,
  Done = R,
>(
  gen: Generator<Req, R, Feed>,
  handlers: CtlHandlers<CtlGenClause<Outer>>,
  handled: readonly string[],
  onReturn: CtlOnReturn<Outer, R, Done> | null,
): Generator<Outer, CtlExit | Done, unknown> {
  const clauseMap = handlers as CtlHandlers<CtlGenClause<Outer> | undefined>
  // eslint-disable-next-line sonarjs/cognitive-complexity -- the drive loop is the protocol state machine
  const drive = function* (
    step: IteratorResult<Req, R>,
  ): Generator<Outer, CtlExit | Done, unknown> {
    let current = step
    while (!current.done) {
      const req: CtlRequestShape = current.value
      if (!handled.includes(req.effect)) {
        const feed: unknown = yield req as Outer
        current = gen.next(feed as Feed)
        continue
      }
      const handler = clauseMap[req.effect]?.[req.op]
      if (handler === undefined) {
        throw unhandledError(req)
      }
      let used = false
      let live = true
      const resume = function* (value: Feed): Generator<Outer, Done, unknown> {
        if (used || !live) {
          throw resumeError()
        }
        used = true
        const result = yield* drive(gen.next(value))
        if (result instanceof CtlExit) {
          throw result
        }
        return result
      }
      const clause = handler as never as GenClauseShape<Feed, Done, Outer>
      let out: unknown
      try {
        out = yield* clause(...req.args, resume)
      }
      catch (error) {
        if (error instanceof CtlExit) {
          out = error
        }
        else {
          throw error
        }
      }
      finally {
        live = false
      }
      if (out instanceof CtlExit) {
        return out
      }
      return out as Done
    }
    if (current.value instanceof CtlExit) {
      return current.value
    }
    if (onReturn === null) {
      return identityReturn(current.value)
    }
    const out = yield* onReturn(current.value)
    if (out instanceof CtlExit) {
      return out
    }
    return out
  }
  return yield* drive(gen.next())
}
