---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Keep All Input and Output out of the Core

## Context and Problem Statement

Linting needs file contents, knowledge about which files exist, directory
listings, and optionally the reachability of URLs. Where should this I/O
happen, given that the core must run in WebAssembly and be deterministic?

## Decision Drivers

* The core must compile for `wasm32-unknown-unknown`
* Deterministic results and tests without file system or network
* Unknown facts must not be reported as violations

## Considered Options

* Requirements protocol: the core states what it needs, the caller supplies
  it into an in-memory workspace
* File system abstraction trait that the core calls
* Core reads files directly with `std::fs`

## Decision Outcome

Chosen option: "Requirements protocol: the core states what it needs, the
caller supplies it into an in-memory workspace", because it keeps the core
free of I/O and of async code, lets every caller decide what to provide, and
makes missing knowledge explicit.

The engine computes `Requirements` (unknown paths, documents needed for
cross-document anchors, directory listings, URLs). The CLI satisfies them from
disk; a browser could satisfy them from a virtual file system. Whatever is not
supplied stays *unknown*, and dependent checks are reported as skipped.

### Consequences

* Good, because the core performs no I/O, prints nothing and never exits.
* Good, because rules can distinguish "missing" from "cannot be checked".
* Good, because network results can be mocked in tests.
* Bad, because callers make two calls (`requirements`, then
  `check_workspace`) instead of one.

### Confirmation

Clippy rejects the APIs listed in `crates/madrguard-core/clippy.toml`, among them
`std::fs`, `std::net`, printing and process exit. The test
`crates/madrguard-cli/tests/dependencies.rs` rejects every dependency of the
core that is not listed, also indirect ones. Whether a listed dependency
performs I/O is left to review. See
[ADR 0021](0021-enforce-architecture-with-compiler-clippy-and-tests.md).
