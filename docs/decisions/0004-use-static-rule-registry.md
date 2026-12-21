---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Use a Static Registry of Function-Based Rules

## Context and Problem Statement

Adding a rule should be easy and must not require changes to the engine.
Rule listings and documentation must not drift from the implementation. How
should rules be defined and registered?

## Considered Options

* Static slice of `Rule` values (metadata plus function pointer)
* Trait objects with one struct per rule
* Registration macros or link-time collection (`inventory`)
* Dynamically loaded plugins

## Decision Outcome

Chosen option: "Static slice of `Rule` values (metadata plus function
pointer)", because it is the simplest mechanism that gives one authoritative,
ordered list, needs no macros or unsafe code, and works in WebAssembly.

A rule is one file containing a `const RULE: Rule` and a check function. Its
metadata (stable ID, name, category, default severity, formats, examples,
madrlint mapping, settings) drives `madrguard rules`, `madrguard explain` and
the generated [rule reference](../rules/README.md).

### Consequences

* Good, because adding a rule means one file, one registry line, tests and
  regenerated docs; the engine is untouched.
* Good, because unit tests verify unique IDs and names, ID ranges per
  category, sorted order and complete documentation.
* Bad, because third parties cannot add rules without recompiling.

### Confirmation

Registry tests in `madrguard-core` and a CLI test that fails when
`docs/rules/README.md` is outdated.
