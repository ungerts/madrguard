---
status: superseded by ADR-0012
date: 2026-12-21
decision-makers: Tobias Unger
---

# Support MADR Now and Prepare for YADR

## Context and Problem Statement

YADR stores ADRs as standalone YAML documents with structured options,
chosen-option references (YAML aliases), and positive, neutral and negative
consequences. Should the first version support it, and how do we avoid
treating arbitrary YAML files as ADRs?

## Considered Options

* MADR only, explicit "unsupported" result for YAML, extension points for YADR
* MADR and YADR in the first version
* Treat YAML front matter documents as YADR

## Decision Outcome

Chosen option: "MADR only, explicit "unsupported" result for YAML, extension
points for YADR", because a half-done YADR parser would mislead users, while
the model, format enum and rule format filters make the later addition local.

### Consequences

* Good, because YAML files given explicitly are reported as unsupported
  (exit code 2) instead of being ignored or misparsed.
* Good, because directory scans select Markdown only, so configuration files
  are never mistaken for ADRs.
* Good, because the span-preserving YAML tree used for front matter can be
  reused for YADR, including source positions.
* Bad, because YADR users cannot use madrguard yet.

## More Information

Planned YADR work: a `formats::yadr` parser that builds the YAML node tree,
resolves aliases for `chosen-option` references, validates against the YADR
JSON schema, and populates `Adr` directly; YADR-specific rules use
`Formats::Only(&[InputFormat::Yadr])`. Detection stays explicit (by extension
plus a required YADR marker or configuration), never by guessing.

Superseded by
[ADR 0012](0012-support-yadr-as-opt-in-format.md), which implements YADR
support as an opt-in format.
