---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Use Structured, Renderer-Independent Diagnostics

## Context and Problem Statement

Results must be shown in terminals, as JSON, as GitHub Actions annotations,
in errorformat, and later in SARIF and editors. How should results be
represented?

## Considered Options

* Serializable report with diagnostics, skipped checks and failures
* Strings formatted by rules
* Using a terminal diagnostics library (such as `miette`) in the core

## Decision Outcome

Chosen option: "Serializable report with diagnostics, skipped checks and
failures", because it separates lint violations, unverifiable checks and
operational errors, supports every output format, and keeps terminal
dependencies out of the core.

Locations are UTF-8 byte spans internally and are converted to 1-based
line/column (columns in characters) when a diagnostic is created. Reports are
sorted by path, position, rule and message, so output is deterministic.
Fixes are lists of non-overlapping text edits.

### Consequences

* Good, because renderers are small pure functions in the CLI.
* Good, because the same report can be returned to JavaScript later.
* Neutral, because positions for LSP (UTF-16) need a separate conversion.
* Bad, because rich terminal output (colors, multi-line labels) is limited.
