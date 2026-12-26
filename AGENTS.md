# Instructions for coding agents

madrguard is a Rust (edition 2024) Cargo workspace: a linter for Architectural
Decision Records.

## Layout

* `crates/madrguard-core`: analysis engine. **No I/O**: no `std::fs`,
  `std::net`, printing, process exit, async runtimes, or terminal/HTTP
  crates. Must compile for `wasm32-unknown-unknown`.
* `crates/madrguard-fs`: project and file discovery on disk, shared by the CLI
  and the language server; no printing, no network.
* `crates/madrguard-cli`: the `madrguard` binary; rendering, network, output.
* `crates/madrguard-lsp`: language server, started by `madrguard lsp`; no
  network, and stdout belongs to the protocol (log to stderr).
* `crates/madrguard-server`: web service, started by `madrguard serve`; no file
  system access, and its only outgoing requests fetch the token issuer's keys.
  Change `openapi.yaml` first; tests validate responses against it.
* `crates/madrguard-wasm`: `wasm-bindgen` bindings over the core; no I/O,
  plain JavaScript values in and out, reports in the CLI's JSON shape
  (`madrguard_core::output`). Logic in `api.rs`, tested on the host.
* `docs/decisions`: MADRs about this project; `docs/rules/README.md` is
  generated.

## Rules of thumb

* Adding a rule: follow `CONTRIBUTING.md`; the engine must not change.
* Rule IDs and names are stable; never reuse or renumber them.
* Rules are pure and deterministic; report unknown facts as skipped checks,
  not as violations.
* Format-independent rules read `ctx.adr()`; Markdown-specific rules read
  `ctx.markdown()` and use `MADR_ONLY`; YADR-specific rules read
  `ctx.yadr()` and use `YADR_ONLY`.
* Do not expose parser types (`pulldown-cmark`, `saphyr-parser`) in public
  APIs.
* Tests must not access public websites.
* Diagnostics, docs and comments are in English.

## Before finishing

```shell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p madrguard-cli -- rules --format markdown > docs/rules/README.md
cargo run -p madrguard-cli -- check docs/decisions
cargo check -p madrguard-core --target wasm32-unknown-unknown
wasm-pack test --node crates/madrguard-wasm
```

On Windows, run `wasm-pack test` from a path without `\u` (for example a
`subst` drive); the wasm-bindgen test runner breaks on `C:\Users\…`.

Do not commit, push or publish without explicit permission.
