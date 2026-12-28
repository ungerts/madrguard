---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Use a Cargo Workspace with a Core and Binding Crates

## Context and Problem Statement

The analysis engine must be usable from a CLI today and from WebAssembly and
editor integrations later. How should the code be organized into packages?

## Considered Options

* Virtual Cargo workspace with `madrguard-core`, `madrguard-cli` and later
  `madrguard-wasm`
* A single crate with Cargo features for CLI and WebAssembly
* Many fine-grained crates (parser, rules, diagnostics, ...)

## Decision Outcome

Chosen option: "Virtual Cargo workspace with `madrguard-core`,
`madrguard-cli` and later `madrguard-wasm`", because crate boundaries make the
dependency direction (bindings depend on the core, never the reverse)
enforceable by the compiler without fragmenting the code base.

### Consequences

* Good, because the core cannot accidentally depend on `clap`, `tokio` or
  HTTP clients.
* Good, because shared metadata, lints and dependency versions live in the
  workspace manifest.
* Neutral, because modules inside the core still need discipline.
* Bad, because publishing requires releasing two crates in order.

### Confirmation

The test `crates/madrguard-cli/tests/dependencies.rs` permits only the listed
dependencies of each crate. For `madrguard-core`, it also covers indirect ones,
so CLI, terminal, async and networking crates fail. See
[ADR 0021](0021-enforce-architecture-with-compiler-clippy-and-tests.md).

## More Information

See [ADR 0003](0003-separate-core-from-platform-io.md).
