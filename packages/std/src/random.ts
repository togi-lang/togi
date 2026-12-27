/** The `Random` effect operation (ADR-0016): an integer in a range. */
export interface RandomHandler {
  randomInt: (min: number, max: number) => number
}

/**
 * A hermetic {@link RandomHandler} for tests: a seeded generator whose
 * sequence is reproducible from the seed. It is the handler itself and
 * also exposes {@link SeededRandom.next} for raw draws in `[0, 1)`.
 */
export interface SeededRandom extends RandomHandler {
  readonly handler: RandomHandler
  next: () => number
}

const intRange = (min: number, max: number): { hi: number, lo: number } => {
  const lo = Math.ceil(min)
  const hi = Math.floor(max)
  if (!Number.isFinite(lo) || !Number.isFinite(hi) || hi < lo) {
    throw new RangeError(`randomInt: empty range ${min}..${max}`)
  }
  return { hi, lo }
}

/** The default {@link RandomHandler}, backed by `Math.random`. */
export const randomHandler: RandomHandler = {
  randomInt: (min, max) => {
    const { hi, lo } = intRange(min, max)
    return lo + Math.floor(Math.random() * (hi - lo + 1))
  },
}

/**
 * Derives the 32-bit mulberry state from a whole seed string (FNV-1a
 * over its UTF-8 bytes), so distinct decimal seeds beyond 32 bits —
 * `0` versus `4294967296` — do not alias by truncation the way
 * `seed >>> 0` would make them.
 */
const stateFromSeedString = (seed: string): number => {
  let hash = 0x811C_9DC5
  for (const byte of new TextEncoder().encode(seed)) {
    hash ^= byte
    hash = Math.imul(hash, 0x0100_0193)
  }
  return hash >>> 0
}

/**
 * Creates a seeded {@link SeededRandom} (mulberry32): the same seed
 * reproduces the same sequence on every run. `randomInt(min, max)` is
 * inclusive at both ends; an empty or non-finite range is a
 * `RangeError`.
 *
 * An unsigned 32-bit integer seed is the generator's initial state, so
 * any two of them give different sequences. Every other number
 * (negative, fractional or above `0xFFFF_FFFF`) is hashed from its full
 * decimal string instead of being truncated onto one of those. Pass a string seed for exact precision
 * beyond the safe-integer range (`Number` values above `2^53` are
 * already rounded before they reach this handler).
 */
export const createSeededRandom = (seed: number | string): SeededRandom => {
  let state: number
  if (typeof seed === 'string') {
    state = stateFromSeedString(seed)
  }
  else if (!Number.isFinite(seed)) {
    throw new RangeError(`createSeededRandom: seed must be finite, got ${seed}`)
  }
  else {
    const unsigned = seed >>> 0
    state = unsigned === seed ? unsigned : stateFromSeedString(String(seed))
  }
  const next = (): number => {
    state = (state + 0x6D2B_79F5) | 0
    let t = state
    t = Math.imul(t ^ (t >>> 15), t | 1)
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61)
    return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296
  }
  const handler: RandomHandler = {
    randomInt: (min, max) => {
      const { hi, lo } = intRange(min, max)
      return lo + Math.floor(next() * (hi - lo + 1))
    },
  }
  return {
    ...handler,
    handler,
    next,
  }
}
