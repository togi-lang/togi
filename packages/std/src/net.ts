/** The `Net` effect operation (ADR-0016): fetching a URL's body. */
export interface NetHandler {
  fetch: (url: string) => Promise<string>
}

/**
 * The default {@link NetHandler}: it refuses. Network access is never
 * implicit (ADR-0032): a program or test that wants `Net` handled
 * installs its own handler, and until then every fetch rejects
 * instead of reaching the network.
 */
export const netHandler: NetHandler = {
  fetch: async (url) => {
    throw new Error(
      `Net effect refused: no network handler is installed (fetch not available): ${url}`,
    )
  },
}
