---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Use Rust as Implementation Language

## Context and Problem Statement

madrguard is a linter that runs in developer terminals, CI pipelines and, in
the future, browsers and editors. Which language should it be written in?

## Decision Drivers

* Single, dependency-free native binaries for Windows, Linux and macOS
* A path to WebAssembly without a second implementation
* Fast startup, so that the linter is cheap in pre-commit hooks and CI
* Strong typing for a long-lived rule engine
* Mature Markdown and YAML parsers with source positions

## Considered Options

* Rust
* Java (as madrlint)
* TypeScript on Node.js
* Go

## Decision Outcome

Chosen option: "Rust", because it is the only option that yields small native
binaries and a first-class WebAssembly target from the same code, while
offering the parsers we need (`pulldown-cmark`, `saphyr-parser`).

### Consequences

* Good, because distribution is a single executable without a runtime.
* Good, because the core library can be compiled to `wasm32-unknown-unknown`.
* Good, because the type system enforces the separation of core and I/O.
* Bad, because contributors need a Rust toolchain.
* Bad, because compile times are longer than for interpreted languages.

### Confirmation

CI builds and tests on Windows, Linux and macOS and compiles the core for
`wasm32-unknown-unknown`.

## Pros and Cons of the Options

### Rust

* Good, because of native binaries and WebAssembly support.
* Good, because `pulldown-cmark` reports source offsets.
* Neutral, because the ecosystem for YAML with positions is still young.
* Bad, because of the learning curve.

### Java (as madrlint)

* Good, because madrlint's structure could be reused.
* Bad, because madrlint needs a JVM or a native-image build, and its link
  checking relies on a native Rust library loaded through FFI (madrlint
  issue 27).

### TypeScript on Node.js

* Good, because it runs in browsers natively.
* Bad, because CLI users need a Node.js runtime.

### Go

* Good, because of simple native binaries.
* Bad, because its WebAssembly output is large and Markdown parsers with
  precise positions are less common.

## More Information

See [ADR 0008](0008-support-webassembly.md) for the WebAssembly strategy.
