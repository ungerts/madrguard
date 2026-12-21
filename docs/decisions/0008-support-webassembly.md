---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Keep the Core WebAssembly-Compatible

## Context and Problem Statement

Browser-based validation and editor integrations are planned. How do we keep
that path open without building the bindings now?

## Considered Options

* Keep `madrguard-core` compatible with `wasm32-unknown-unknown`; add a
  `madrguard-wasm` crate later
* Build WebAssembly bindings now
* Require `no_std` in the core

## Decision Outcome

Chosen option: "Keep `madrguard-core` compatible with
`wasm32-unknown-unknown`; add a `madrguard-wasm` crate later", because it
costs little today (no I/O, no threads, no OS APIs in the core) and avoids
speculative binding code.

### Consequences

* Good, because the standard library remains available (`no_std` is not
  needed).
* Good, because all core dependencies are pure Rust.
* Bad, because successful compilation does not prove runtime behavior; that
  needs tests in a WebAssembly runtime once bindings exist.

### Confirmation

CI runs `cargo check -p madrguard-core --target wasm32-unknown-unknown`.

## More Information

The bindings were added in `crates/madrguard-wasm`; see
[ADR 0013](0013-provide-webassembly-bindings.md). Its Node.js tests provide
the runtime confirmation this decision asked for.
