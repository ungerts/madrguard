---
status: accepted
date: 2026-12-22
decision-makers: Tobias Unger
---

# Provide WebAssembly Bindings with Plain JavaScript Values

## Context and Problem Statement

[ADR 0008](0008-support-webassembly.md) kept the core compatible with
`wasm32-unknown-unknown` and deferred the bindings. Browser-based validation
and editor integrations now need them. Which JavaScript API should
`madrguard-wasm` offer, and how should it exchange data with JavaScript?

## Decision Drivers

* The bindings must not change the engine or its no-I/O boundary.
* Results should have one schema across the CLI and JavaScript.
* Configuration should be reusable from `madrguard.toml` as is.
* Runtime behavior must be tested in a WebAssembly engine, not only compiled.

## Considered Options

* Stateless functions exchanging plain JavaScript values (`serde-wasm-bindgen`)
* Exported Rust classes (`Linter`, `Workspace`) with methods
* Functions exchanging JSON strings

## Decision Outcome

Chosen option: "Stateless functions exchanging plain JavaScript values",
because they mirror the core's two-step flow with the smallest API, return
objects that need no parsing, and avoid handles to Rust memory that callers
must free.

* `checkDocument(path, text, config?)` checks one document;
  `requirements(input)` and `checkWorkspace(input, resources?)` check a
  virtual project in two steps, as the CLI does; `applyFixes(text, fixes)`,
  `rules()` and `version()` complete the API.
* Reports have the shape of `madrguard check --format json`, including
  `schema_version`. The envelope types live in the core (`output` module),
  so both front ends serialize the same structures.
* Configuration is TOML text by default; an object with the same structure
  is accepted as well. Both are validated like `madrguard.toml`.
* The bindings perform no network access. Callers check URLs themselves and
  pass the outcomes, keyed by URL, as `resources`.
* Invalid input throws a JavaScript `Error` with an English message.
* Packages for `web` and `nodejs` are built by CI and kept as workflow
  artifacts; nothing is published to npm yet.

### Consequences

* Good, because the engine is unchanged and still only compiled, never
  extended, for WebAssembly.
* Good, because the binding logic is ordinary Rust that is tested on every
  host, and `wasm-bindgen-test` runs the exported functions in Node.js.
* Neutral, because every call re-validates configuration and rebuilds the
  workspace; this is cheap compared with parsing and keeps the API stateless.
* Bad, because spans are UTF-8 byte offsets and columns count Unicode scalar
  values, while JavaScript strings use UTF-16; editors must convert, or use
  `applyFixes`, which works on the original text.

### Confirmation

CI runs `wasm-pack test --node crates/madrguard-wasm`, builds both
packages, and runs the Node.js example against `docs/decisions`.

## More Information

`parseDocument(path, text, config?)` was added later in the same style: it
returns the normalized ADR model, so that applications can display an ADR
without a parser of their own.

The crate is `crates/madrguard-wasm`; its README documents the JavaScript
API. On Windows, wasm-bindgen 0.2.130's test runner writes the current
directory unescaped into generated JavaScript, so `wasm-pack test` fails
when the path contains `\u` (for example `C:\Users\…`); run it from a path
without such sequences, or on Linux.
