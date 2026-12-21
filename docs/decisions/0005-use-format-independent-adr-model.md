---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Normalize ADRs into a Format-Independent Model

## Context and Problem Statement

ADRs are written in Markdown (MADR) today and in YAML (YADR) in the future.
Some rules concern semantics (is there a chosen option?), others syntax (is
the heading level right?). What should rules operate on?

## Decision Drivers

* Semantic rules should work for every format without duplication
* Syntax rules need format details such as heading levels and list markers
* Diagnostics must point to the original source text

## Considered Options

* Normalized `Adr` model plus format-specific syntax, both with spans
* Markdown AST as the shared model
* Convert other formats to synthetic Markdown

## Decision Outcome

Chosen option: "Normalized `Adr` model plus format-specific syntax, both with
spans", because it serves semantic and syntax rules alike and keeps source
provenance through `Spanned<T>` values.

Each parsed document has three layers: the raw `SourceDocument`, format
syntax (`MarkdownSyntax`), and the semantic `Adr`. Rules declare whether they
apply to any format or only to specific ones; the engine skips rules that do
not apply.

### Consequences

* Good, because MG101–MG104, MG106, MG108 and MG601 will work for YADR once a
  parser fills the model.
* Good, because third-party parser types stay private to the core.
* Bad, because normalization must be written for every format.
* Bad, because the MADR justification is recognized heuristically during
  normalization (see [ADR 0011](0011-recognize-justifications-by-whole-words.md)).
