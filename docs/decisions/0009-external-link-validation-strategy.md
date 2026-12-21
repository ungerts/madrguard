---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Validate External Links with an Opt-In In-Process HTTP Adapter

## Context and Problem Statement

madrlint checked external links by spawning the `lychee` binary per file and
later by loading a native library through FFI. This was slow, brittle and hard
to distribute (madrlint issues 14, 27 and 28). How should madrguard validate
external links?

## Decision Drivers

* No child processes and no native library loading
* No network access unless explicitly requested
* Bounded concurrency, timeouts, redirect limits and retries
* No requests to private or loopback addresses when processing untrusted ADRs
* Unverifiable links must not be reported as broken
* Tests must not depend on public websites

## Considered Options

* `reqwest` with a custom adapter in the CLI
* `lychee-lib` as a library
* Spawning `lychee` or another link checker as a process

## Decision Outcome

Chosen option: "`reqwest` with a custom adapter in the CLI", because it gives
full control over address filtering at DNS-resolution time, outcome
classification and resource limits with a smaller dependency footprint.

The core only lists deduplicated URLs (fragments removed) and turns supplied
outcomes into diagnostics. Only HTTP 404 and 410 count as broken; timeouts,
connection failures, HTTP 401/403/429 and 5xx become skipped checks.

### Consequences

* Good, because link checking is opt-in (`--check-links` or
  `links.network = true`) and never runs during parsing.
* Good, because a resolver drops non-public addresses, so a public host name
  that resolves to an internal address is refused too.
* Good, because tests use a local server or fake checkers.
* Bad, because we do not get lychee's site-specific heuristics (for example
  GitHub API handling) and maintain the adapter ourselves.
* Bad, because HTTP proxies are not used in this version.

## Pros and Cons of the Options

### `lychee-lib` as a library

* Good, because it is mature and handles many site quirks.
* Neutral, because it checks private IP literals but its filtering of
  resolved addresses is not under our control.
* Bad, because it brings a large dependency tree and a 0.x API.

### Spawning a link checker as a process

* Bad, because of process overhead per file and distribution problems, as
  experienced by madrlint.
