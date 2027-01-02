---
layout: home
hero:
  name: togi
  text: Statically typed, compiles to JavaScript
  tagline: One language for JavaScript interop, checked before it runs.
  actions:
    - theme: brand
      link: /getting-started
      text: Get started
    - theme: alt
      link: /cheatsheet
      text: Cheatsheet
features:
  - title: Static types without any or null
    details: Unknown values must be decoded before use. Int is a Number known to be whole, and decoding rejects values outside the safe integer range.
  - title: Value semantics
    details: Arrays, maps, and sets compare structurally. Every write needs a let mut binding, and shared mutable cells use Ref<T>.
  - title: Algebraic effects
    details: Define capabilities with effect, call them with with, and interpret them with handle. The compiler picks the calling convention from the effect row.
  - title: Exhaustive patterns and pipes
    details: Structs and enums are nominal, match is exhaustive, and |> pipes values left to right. Built-in derives cover Eq, Hash, Default, Decode, Encode, and Inspect.
  - title: Contracts checked for you
    details: requires, ensures, and invariant contracts are discharged statically by Z3 or checked at runtime.
  - title: JavaScript and TypeScript interop
    details: Call existing JS and TS packages directly, write JSX in .tgx files, and load .d.ts declarations for external libraries in process.
---
