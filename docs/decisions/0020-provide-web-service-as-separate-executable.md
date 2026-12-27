---
status: accepted
date: 2026-12-27
decision-makers: Tobias Unger
---

# Provide the Web Service as a Separate Executable

## Context and Problem Statement

[ADR 0019](0019-provide-restful-web-service.md) made the web service a
subcommand of the CLI, so that one program covers everything. As a result,
every installation of the linter contains an HTTP server, also on CI runners,
and anyone who can run the linter can open a network port with it, on purpose or
by accident. Running a network service is an operational decision that involves
tokens, TLS, limits and updates; checking files is not. Should the service stay
part of the CLI? The subcommand has not been released yet, so it can still move
without breaking anyone.

## Decision Drivers

* Most important: nobody can open a network port with the CLI, neither
  deliberately nor by accident. This matters especially in CI, where the linter
  runs unattended on machines with access to source code and credentials.
* CLI and service can be approved, installed and updated independently.
* The CLI contains only dependencies that checking files needs.
* What is released is what is documented and tested, without build variants.

## Considered Options

* A separate executable `madrguard-server`
* A subcommand `madrguard serve`
* A subcommand behind a Cargo feature

## Decision Outcome

Chosen option: "A separate executable `madrguard-server`", because a CLI
without the service cannot open a network port, whatever its arguments are, and
this outweighs the convenience of a single artifact. The additional artifacts
are built by the same workflows, while a server in every CLI would concern every
user of the linter.

* The program is a binary target of the crate `madrguard-server`. It takes
  `--config` and `--insecure-no-auth`; configuration file, environment
  variables and exit codes are those of the former subcommand.
* Only the program reads a file, namely its configuration, before the service
  starts. The library has no access to the file system, so requests cannot lead
  to file access.
* The CLI opens no listening port. Its only network access is through the
  outgoing requests of the opt-in external link check
  ([ADR 0009](0009-external-link-validation-strategy.md)).
* `madrguard-cli` and `madrguard-server` do not depend on each other. Both use
  `madrguard-core`.
* Each program has its own release archives and its own container image. They
  share the version number and are published behind the same checks.
* The language server remains a subcommand
  ([ADR 0018](0018-provide-language-server.md)): it uses stdin and stdout and
  opens no port.

These parts of ADR 0019 remain in force:

* The API follows the
  [Zalando RESTful API Guidelines](https://opensource.zalando.com/restful-api-guidelines/),
  with the two deviations explained there: enumeration values in lower case,
  and no GitLab Code Quality format.
* The API is designed first, in `crates/madrguard-server/openapi.yaml`. Tests
  validate the responses against it.
* The service is stateless and is built on `axum`. Requests contain documents
  and project knowledge in the structure of `madrguard_core::input`.
* External links are never checked. They are reported as skipped checks.
* Neither documents nor configuration in requests may cause network requests or
  access to local files. Documents may be hostile, and the core must be robust
  against them.
* Tokens are JWTs, checked locally with the keys of one issuer. The keys come
  from its JWKS document and are cached in memory.
* Without authentication the service only listens on a loopback address, unless
  `--insecure-no-auth` is given.
* TLS is left to a reverse proxy.

### Consequences

* Good, because the CLI can be allowed on developer machines and CI runners
  without also allowing a network service.
* Good, because the CLI contains no HTTP server and loses the dependencies
  `axum` and `jsonwebtoken`. `tower-http` remains, because the HTTP client
  `reqwest` uses it for the external link check.
* Good, because operators can restrict, approve and update the service without
  regard to the CLI.
* Neutral, because the service depends on `clap` for its two options.
* Bad, because every release has twice as many archives and container images,
  which take longer to build.
* Bad, because users of both roles install two programs.

### Confirmation

`cargo tree -p madrguard-cli -e normal` shows neither `madrguard-server` nor
`axum` or `jsonwebtoken`, and `tower-http` only below `reqwest`. A CLI test
checks that `serve` is unknown. Process tests of `madrguard-server` cover its
arguments, its configuration and the refusal to run unprotected.

## Pros and Cons of the Options

### A separate executable `madrguard-server`

* Good, because the presence of a network service is visible and deliberate.
* Good, because each program has only the dependencies of its role.
* Bad, because releases, container image and installation double.

### A subcommand `madrguard serve`

* Good, because there is one program to install and release.
* Bad, because every installation of the CLI contains the service, and every
  security notice about its dependencies concerns the CLI too.

### A subcommand behind a Cargo feature

* Good, because the CLI can be built without the service.
* Bad, because the released binary still needs one answer: with the feature
  nothing changes, without it operators have to compile the service themselves
  or need a second artifact anyway.
* Bad, because two variants of a program with the same name are hard to tell
  apart, and both have to be tested.

## More Information

* Supersedes [ADR 0019](0019-provide-restful-web-service.md), which also
  compares the service with alternatives that need no server of our own.
* [ADR 0003](0003-separate-core-from-platform-io.md) separates the core from I/O.
