---
status: superseded by ADR-0020
date: 2026-12-25
decision-makers: Tobias Unger
---

# Provide a RESTful Web Service as a Subcommand of the CLI

## Context and Problem Statement

Portals, chat bots and other services want to check ADRs without installing
madrguard or embedding WebAssembly. How should madrguard be offered over HTTP,
and how are callers authenticated?

## Decision Drivers

* The core stays free of I/O, and the engine and the rules do not change.
* The API follows the
  [Zalando RESTful API Guidelines](https://opensource.zalando.com/restful-api-guidelines/).
* Callers use the tokens of an existing identity provider.
* Requests come from other systems: neither their documents nor their
  configuration may cause network requests or access to local files.

## Considered Options

* A subcommand `madrguard serve` in a crate of its own, built on `axum`
* A separate executable
* A service in JavaScript on top of the WebAssembly bindings
* No service of our own, authentication and HTTP left to a function platform

## Decision Outcome

Chosen option: "A subcommand `madrguard serve` in a crate of its own, built on
`axum`", because release archives and the container image then contain the
service without further artifacts, and because `axum` builds on `tokio` and
`hyper`, which the CLI already contains.

* The API is designed first, in `crates/madrguard-server/openapi.yaml`. Tests
  validate the responses against it.
* The service is stateless. Requests contain documents and project knowledge
  in the structure that the WebAssembly bindings accept; the types moved to
  `madrguard_core::input`.
* External links are never checked. They are reported as skipped checks.
* Tokens are JWTs, checked locally with the keys of one issuer. The keys come
  from its JWKS document and are cached in memory.
* Without authentication the service only listens on a loopback address,
  unless `--insecure-no-auth` is given.
* TLS is left to a reverse proxy.

The API deviates from the guidelines in two points. Enumeration values are in
lower case, as in the reports of the CLI, so that consumers need one schema
only. The GitLab Code Quality format is not offered, because it is an array at
the top level.

### Consequences

* Good, because any system that speaks HTTP can use madrguard.
* Good, because reports are identical in shape to those of the CLI.
* Neutral, because the CLI gains the dependencies `axum`, `tower-http` and
  `jsonwebtoken`.
* Bad, because the service processes input from other systems, which makes
  robustness against hostile documents a requirement for the core.
* Bad, because a revoked key stays valid until the cache expires.

### Confirmation

Tests run the service against a local JWKS server and cover expired and forged
tokens, key rotation and outages. A CLI test runs `madrguard serve` as a
process.

## Pros and Cons of the Options

### A subcommand `madrguard serve` in a crate of its own, built on `axum`

* Good, because there is one program to install and release.
* Bad, because every installation of the CLI contains the service.

### A separate executable

* Good, because the CLI stays smaller.
* Bad, because releases, container image and installation double.

### A service in JavaScript on top of the WebAssembly bindings

* Good, because web frameworks and JWT libraries are plentiful.
* Bad, because it needs Node.js and a second toolchain in production.

### No service of our own, authentication and HTTP left to a function platform

* Good, because there is no code to maintain.
* Bad, because every user has to build and secure the same adapter.

## More Information

* [ADR 0003](0003-separate-core-from-platform-io.md) separates the core from I/O.
* [ADR 0009](0009-external-link-validation-strategy.md) describes how external
  links are checked.
* [ADR 0018](0018-provide-language-server.md) made the same choice for the
  language server.

Superseded by
[ADR 0020](0020-provide-web-service-as-separate-executable.md), which provides
the service as a separate executable and keeps the other parts of this decision.
