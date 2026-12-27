/** The longest delay `setTimeout` accepts; a longer one would fire at once. */
const MAX_TIMEOUT_MS = 2_147_483_647

/** Waits `ms` milliseconds of real time; `ms` must be finite. */
export const waitMs = async (ms: number): Promise<void> => {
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
