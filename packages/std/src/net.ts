/** The `Net` effect operation (ADR-0016): fetching a URL's body. */
export interface NetHandler {
  fetch: (url: string) => Promise<string>
}

/**
 * The default {@link NetHandler}: performs the request with the global
 * `fetch` and returns the body as text. As with `fetch` itself, only a
 * request that gets no response rejects; an HTTP error status does not.
 */
export const netHandler: NetHandler = {
  fetch: async url => (await fetch(url)).text(),
}

/**
 * The {@link NetHandler} of the test handlers: every fetch rejects, so
 * a test that performs `Net` never reaches the network unless it
 * installs its own handler (ADR-0032).
 */
export const refusingNetHandler: NetHandler = {
  fetch: async (url) => {
    throw new Error(
      `Net effect refused: no network handler is installed (fetch not available): ${url}`,
    )
  },
}
