---
status: accepted
date: 2026-12-22
decision-makers: Tobias Unger
---

# Provide SARIF 2.1.0 as an Additional Output Format

## Context and Problem Statement

Code scanning services (such as GitHub code scanning) and IDEs consume
SARIF 2.1.0, the OASIS standard for static analysis results. madrguard has
its own JSON report ([ADR 0007](0007-use-structured-diagnostics.md)) and
renderers for terminals and CI logs, but no standardized format. How should
SARIF be supported without giving up the internal report model?

## Decision Drivers

* The `Report` and the JSON schema (`schema_version` 1) must stay stable.
* The CLI and the WebAssembly bindings should produce the same SARIF.
* The core must stay free of I/O and absolute paths.
* Skipped checks must never look like violations or passes.
* The output must be valid against the SARIF 2.1.0 schema.

## Considered Options

* A SARIF mapping in the core, rendered by the adapters
* A SARIF renderer in the CLI only
* SARIF as the internal report model

## Decision Outcome

Chosen option: "A SARIF mapping in the core, rendered by the adapters",
because it keeps the `Report` as the only model while both front ends share
one mapping, like the JSON envelope (`output::ReportOutput`).

* `SarifLog::new(report, fail_on, fixes_applied)` builds a log with one run;
  own serde types, no new dependency, no parser types in the API.
* All registered rules are listed in `tool.driver.rules` in registry order,
  whether selected or not, so `ruleIndex` does not depend on configuration.
* Diagnostics become results (`info` maps to `note`), with related
  locations and fixes as byte-offset replacements.
* Skipped checks become `note` notifications and operational failures
  `error` notifications in `invocations[0].toolExecutionNotifications`;
  failures set `executionSuccessful` to false. Neither becomes a result.
* Artifact URIs are percent-encoded project-relative paths against
  `%SRCROOT%`. The CLI declares the project root's `file:` URI in
  `originalUriBaseIds`; the WebAssembly functions do not.
* `columnKind` is `unicodeCodePoints`, because report columns count Unicode
  scalar values, not the UTF-16 code units SARIF assumes by default;
  `byteOffset` and `byteLength` carry the exact UTF-8 span.
* The summary goes to `run.properties`, because SARIF has no field for it.
* No `partialFingerprints`: GitHub code scanning computes its own, and a
  fingerprint of our own would be a format to keep stable forever. They can
  be added later without breaking consumers.

### Consequences

* Good, because the engine, the rules and the JSON schema are unchanged.
* Good, because `--format sarif`, `checkDocumentSarif` and
  `checkWorkspaceSarif` share one tested mapping.
* Neutral, because exit codes do not depend on the format.
* Bad, because tools that resolve paths only against the repository root
  need the project root to be the repository root.
* Bad, because schema validation in tests adds the `jsonschema`
  development dependency.

### Confirmation

Core unit tests cover the mapping; CLI tests validate real output against
the official SARIF 2.1.0 schema, vendored for offline tests, and snapshot it.

## More Information

The schema is the OASIS SARIF 2.1.0 errata 01 schema, stored in
`crates/madrguard-cli/tests/schemas/sarif-schema-2.1.0.json`.
