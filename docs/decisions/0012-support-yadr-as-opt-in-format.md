---
status: accepted
date: 2026-12-22
decision-makers: Tobias Unger
---

# Support YADR as an Opt-in Format Validated Against the YADR Schema

## Context and Problem Statement

[ADR 0006](0006-support-madr-and-future-yadr.md) deferred YADR (YAML ADRs,
<https://github.com/adr/yadr>) and prepared extension points. YADR 0.1.0 now
has templates, examples and a JSON schema. How should madrguard analyze YADR
documents without mistaking other YAML files for ADRs, and which source is
authoritative where the YADR schema and templates disagree?

## Decision Drivers

* YAML configuration files must never be linted as ADRs by accident.
* Existing format-independent rules should apply to YADR unchanged.
* Diagnostics must point at exact source positions.
* The YADR schema cannot express YAML anchors and aliases, which YADR uses
  for option IDs and chosen-option links.

## Considered Options

* Opt-in by configuration, own parser on the span-preserving YAML tree
* Detect YADR by content (sniffing for YADR keys)
* Convert YAML to JSON and validate with a JSON Schema library

## Decision Outcome

Chosen option: "Opt-in by configuration, own parser on the span-preserving
YAML tree", because it keeps detection explicit and gives exact positions
and alias resolution, while the YADR schema is encoded as a small table that
drives the YADR-specific rules.

* `files.formats` lists the analyzed formats; the default is `["madr"]`.
  With `"yadr"`, `.yaml` and `.yml` files are YADR documents. A YAML file
  named explicitly while YADR is disabled is an operational failure (exit
  code 2), as before. Enabling YADR requires an include pattern for YAML
  files, otherwise the configuration is rejected.
* The schema is authoritative. Where the full template calls schema-required
  elements optional (decision drivers, consequences), they are reported as
  warnings (MG117). Keys of the bare template that the schema does not know
  (`good`, `bad`, a top-level `confirmation`) are read, but reported (MG115).
* Option IDs are the anchors of `considered-options`; `chosen-option.link`
  is resolved through the alias. Textual references used upstream because of
  the schema's alias limitation (`"*id"`, `YAML (*yaml)`) are resolved too.
* A document that cannot be read (YAML syntax error, root not a mapping) is
  reported once (MG114); format-independent rules are skipped for it,
  because its elements are unknown, not missing.

### Consequences

* Good, because MG101–MG108 and MG601 work on YADR without changes to the
  rules' logic; only help texts name the YADR keys.
* Good, because organization rules treat `.md` and `.yaml` files in one ADR
  directory as one numbering sequence.
* Good, because no JSON Schema dependency is added and the core still builds
  for WebAssembly.
* Neutral, because the schema table must be updated by hand when YADR
  publishes a new schema version.
* Neutral, because string values are read as Markdown so that the link rules
  (MG301–MG305) apply; a link that cannot be located in the YAML source
  (for example across a folded line) is reported at its whole value.

## More Information

This decision supersedes ADR 0006. Rules: MG114 `yadr-syntax`, MG115
`yadr-unknown-key`, MG116 `yadr-value-type`, MG117 `yadr-missing-element`,
MG602 `unknown-option-id`. Upstream fixtures are in
`crates/madrguard-cli/tests/fixtures/yadr/`.
