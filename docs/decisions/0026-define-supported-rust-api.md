---
status: accepted
date: 2026-12-31
decision-makers: Tobias Unger
---

# Define the Supported Rust API of the Core

## Context and Problem Statement

Rust programs can use `madrguard-core`. All its modules were public, also types that
only the engine and the rules need. Every change of such a type, and every new field
of the configuration or of the rule metadata, could break another program. Which part
of the crate may other programs use?

## Considered Options

* A named supported API; everything else is internal
* All modules stay public

## Decision Outcome

Chosen option: "A named supported API; everything else is internal", because the
engine and the rules can then change without breaking other programs.

| Item | Status |
|---|---|
| `Linter`, `Workspace`, `Requirements`, `ResourceResults`, `Report`, `Diagnostic`, `SourceDocument`, `RelPath`, `input`, `output` | Supported |
| `Config` and its sections | Supported input; extensible |
| `RuleMeta`, `registry`, `find` | Supported for reading; not for construction |
| `Check`, `Needs`, contexts, `Sink`, rule-side `Finding` and `Skip` | Internal |

* The adapters are ordinary consumers: an item that an adapter needs is not internal.
* Before version 1.0, visibility may be reduced. The changelog lists it as a breaking
  change with a migration hint.
* `madrguard-core` has `publish = false` until then.
* Internal enums stay exhaustive, so that the compiler shows every place that a new
  variant affects.

These details complete the table:

* Types that a supported item exposes are supported as well, such as the model `Adr`
  through `AdrOutput`. Exception: the syntax tree in `ParsedDocument` is internal,
  and with it the modules `formats::madr`, `formats::yadr` and `formats::yaml`.
* What the table does not name, no adapter needs and no supported item exposes is
  internal: the module `links`, `formats::detect`, `config::resolve_rules`,
  `rules::REGISTRY` and `rules::UNKNOWN_PATH`.
* The entries of `metadata.fields` (`FieldPolicy`, `RequiredWhen`) are extensible like
  the sections, and `RuleOption` like `RuleMeta`. `FieldPolicy::new` was added,
  because other programs could otherwise not create an entry in code.
* The enums of the settings (`Profile`, `ListMarkerStyle`, `FieldType`) are extensible
  too. `ConfigError` and `Formats` stay exhaustive: the adapters handle each of their
  variants, and the compiler should name the places that a new one affects.
* `config::Limits` is no section of `Config` and stays exhaustive: a caller that
  limits configurations has to decide about every new limit.

### Consequences

* Good, because the compiler rejects the use of internal items.
* Good, because new settings and new rule metadata do not break other programs.
* Bad, because programs that used internal items or wrote struct expressions for the
  configuration have to be changed.

### Confirmation

The compiler enforces the visibility.
`crates/madrguard-core/tests/supported_api.rs` uses the supported API as another
program would, and examples in the crate documentation check that an internal item and
a struct expression for `Config` do not compile. Whether the supported API has to grow
is judged in the review of a pull request.

## More Information

* The decision and its discussion are in
  [issue #39](https://github.com/ungerts/madrguard/issues/39).
* [ADR 0003](0003-separate-core-from-platform-io.md) and
  [ADR 0004](0004-use-static-rule-registry.md) describe the boundary of the core and
  the registry of rules. Both stay as they are.
