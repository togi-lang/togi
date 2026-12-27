# A togi package's interface travels as `@togi` tags in its `.d.ts`

A togi package consumed by another togi package needs more than its `.d.ts` says: effects, nominal `enum`/`struct` types, refinements such as `Int`, `Option` versus `T | undefined`, `Array` versus `JsArray`, derives and contracts. Instead of a separate interface file, the emitted `.d.ts` carries it in comments, the way bundlers read `/* @__PURE__ */`: each exported declaration's TSDoc block ends with a `@togi` tag holding its exact togi signature in togi syntax (`@togi fn area(self: Shape) -> Number`), and the file starts with `/** @togi-interface 1 */` giving the format version. togi reads these tags through tsrs when it loads the `.d.ts` and parses them with its own parser, so there is no second format to define. Tags use `/** */` because declaration bundlers (api-extractor, rollup-plugin-dts, tsup) keep JSDoc on declarations but may drop other comments.

A function's tag may start with a `#[retention(...)]` attribute, the summary ADR-0006 uses to leave out copies: which parameters may outlive the call and which parameter paths each result path may share. It is left out when it equals the default (every parameter is kept and may be shared), and a reader that does not know the attribute ignores it.

If the tags are missing, stripped by a tool or in a format version the compiler no longer reads (it reads the current one and the one before, ADR-0027), the package falls back to ordinary `.d.ts` projection: it stays usable like any TypeScript library, only less precisely typed, and sumu warns that upgrading the dependency restores its togi types.

## Considered Options

- **A separate interface file in the package** (OCaml `.cmi`, a JSON manifest): rejected; one more artifact to publish, version and keep in sync, and one more format to design.

## Consequences

- TypeScript users see the `@togi` tag in hover documentation; it doubles as a readable togi signature.
- Tags are trusted the same way `.d.ts` files are. The verifier lists properties it took from another package's tags (purity, contracts) as assumptions in its receipt (ADR-0029).
