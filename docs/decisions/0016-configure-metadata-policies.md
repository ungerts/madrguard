---
status: accepted
date: 2026-12-23
decision-makers: Tobias Unger
---

# Configure Metadata Policies as a List of Fields

## Context and Problem Statement

Projects want to require metadata such as a team or a ticket reference and to
restrict its values, sometimes depending on the status or the path of an ADR.
MADR makes all metadata optional and allows unknown keys. How can projects
define such policies within the existing rule system
([ADR 0004](0004-use-static-rule-registry.md))?

## Considered Options

* A list of field policies checked by two built-in rules
* User-defined rules with their own IDs and severities
* A JSON Schema for the metadata

## Decision Outcome

Chosen option: "A list of field policies checked by two built-in rules",
because it covers the need with a small configuration while rule IDs stay
stable and the engine stays unchanged.

* MG208 reports missing required fields, MG209 wrong types and values. The
  severity is set per rule.
* The rules read the YAML of either format, because the ADR model only holds
  the known fields. Unreadable metadata is a skipped check.
* Patterns use the `regex` crate, compile once with the configuration and
  always match the whole value. Matching takes linear time, so a pattern
  cannot stall a run.

### Consequences

* Good, because each document is checked on its own, also from stdin and in
  the browser.
* Good, because nothing changes without configuration.
* Bad, because fields cannot have different severities.
* Bad, because nested fields cannot be described.
* Bad, because `regex` is a new direct dependency of the core and makes the
  WebAssembly file about 24 % larger (1.66 MB to 2.05 MB, uncompressed).
