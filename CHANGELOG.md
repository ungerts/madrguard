# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added

- Cargo workspace with `madrguard-core` (I/O-free analysis engine,
  WebAssembly-compatible) and `madrguard-cli` (the `madrguard` binary).
- MADR 4 parsing with front matter, ATX/Setext headings, sections, lists,
  links, images, reference links, HTML anchors, CRLF and UTF-8 support, and a
  format-independent ADR model with source spans.
- 32 rules: structure (MG101–MG113), metadata (MG201–MG206), links
  (MG301–MG305), style (MG401–MG402), organization (MG501–MG505) and
  semantics (MG601), with a madrlint mapping.
- Safe automatic fixes for list markers and trailing whitespace (`--fix`).
- Opt-in external link validation with bounded concurrency, timeouts,
  redirect limits, bounded retries and private-address protection.
- Output formats: human, JSON, GitHub Actions, errorformat.
- `madrguard rules` (human, JSON, Markdown) and `madrguard explain`.
- `madrguard.toml` configuration with validation.
- Architectural decision records in `docs/decisions`.
- `--allow-empty` to accept a check that finds no Markdown file.

### Changed

- Configuration discovery stops at the root of the enclosing Git repository,
  so a nested repository no longer picks up an outer `madrguard.toml`.
- A check that finds no Markdown file exits with code 2 instead of 0.

### Fixed

- MG106 reports a Decision Outcome that names the option only in a
  subsection (`### Option 2`) or only has consequences.
- `Chosen option:` without an option name is reported by MG106 instead of
  MG108 with an empty option title.

