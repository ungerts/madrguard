# Architecture

madrguard is a Cargo workspace with a functional core and an imperative
shell.

```text
madrguard-cli  ─────► madrguard-core
madrguard-wasm ─────► madrguard-core      (planned)
```

`madrguard-core` never depends on the CLI or binding crates. It has no I/O,
no async runtime, no terminal or HTTP dependencies, and compiles for
`wasm32-unknown-unknown`. Its dependencies are `pulldown-cmark`,
`saphyr-parser`, `serde`, `thiserror`, `toml` and `globset`.

## Data flow

```text
                ┌──────────────────────── madrguard-cli ───────────────────────┐
 args, config ─►│ discover files ─► Workspace ──┐                              │
                │                                ▼                             │
                │        Linter::requirements(&Workspace) ─► Requirements      │
                │   satisfy from disk (exact-case stat, listings, documents)   │
                │   check URLs (opt-in, network.rs) ─► ResourceResults         │
                │                                ▼                             │
                │   Linter::check_workspace(&Workspace, &ResourceResults)      │
                │                                ▼                             │
                │   Report ─► renderer (human/json/github/errorformat) ─► out  │
                └──────────────────────────────────────────────────────────────┘
```

## Core modules

| Module | Responsibility |
|---|---|
| `source` | `SourceDocument`, byte `Span`s, `Spanned<T>`, `LineIndex` (LF/CRLF, character columns), `RelPath` (platform-independent project paths) |
| `formats` | Format detection (by extension; whether a format is analyzed is decided by `files.formats`), `ParsedDocument` = format syntax + normalized `Adr` + completeness flag |
| `formats::madr` | Front matter split, Markdown syntax extraction in one `pulldown-cmark` pass (headings, sections, blocks, list items, links, anchors), GitHub slugs, normalization |
| `formats::yadr` | YADR parser on the YAML node tree (option IDs from anchors, chosen option through aliases), Markdown links in string values (located in the YAML source), the YADR schema table and a schema walker for YADR rules |
| `formats::yaml` | Span-preserving YAML node tree from `saphyr-parser` events, with anchor names and alias targets, shared by MADR front matter and YADR |
| `model` | Format-independent `Adr`: id, title, metadata, context, drivers, options, outcome (chosen option, justification, consequences, confirmation), references |
| `links` | Format-neutral `Link` type, link destination classification and resolution (`/` = project root, non-portable paths, percent-decoding) |
| `workspace` | Lint targets, supporting documents, file system knowledge (exists / missing / unknown), complete directory listings, lazily cached parse results |
| `resources` | `Requirements` and `ResourceResults` with distinct outcomes (valid, invalid, unreachable, rate limited, permission denied, timeout, not checked) |
| `rules` | Rule metadata, check functions, contexts, the static `REGISTRY` |
| `engine` | `Linter`: rule selection, requirement collection, execution, conversion to diagnostics |
| `diagnostics` | `Diagnostic`, `SkippedCheck`, `OperationalFailure`, `Report` (deterministic order), `Fix`/`TextEdit`, `apply_fixes` |
| `config` | Typed configuration with validation, rule selectors, glob matching |

### Three layers per document

1. **Raw source**: `SourceDocument` (text, path, line index).
2. **Format syntax**: `MarkdownSyntax` (heading levels, Setext vs. ATX, list
   markers, link syntax, code block ranges, front matter YAML tree) or
   `YadrSyntax` (the YAML node tree of a YADR document).
3. **Semantics**: `Adr`, with every value carrying the span it came from.

Format-specific rules (`MADR_ONLY`, `YADR_ONLY`) read layer 2;
format-independent rules (`Formats::Any`) read layer 3 and run on both
formats. When a document cannot be read at all (a YADR document with a YAML
syntax error), `ParsedDocument::complete` is false and the engine skips
format-independent rules for it, recording skipped checks: its elements are
unknown, not missing.

### Rules

A rule is a `Rule { meta, check, needs }` constant in its own file:

* `meta`: stable ID (`MG101`), name (`missing-title`), category, default
  severity, formats, summary, description, rationale, examples, madrlint
  mapping, fixability, network flag, settings;
* `check`: `Check::Document(fn)` or `Check::Workspace(fn)`, pure functions
  that report `Finding`s and `Skip`s to a `Sink`;
* `needs`: optional function declaring `Requirements` (paths, documents,
  directory listings, URLs).

The engine iterates the registry; it has no knowledge of individual rules.
Rules receive immutable contexts and cannot observe each other.

### Unknown versus missing

The workspace distinguishes *exists*, *missing* and *unknown*. A link whose
target existence is unknown produces a `SkippedCheck`, not a diagnostic.
Likewise, an external link is only reported when a check confirmed it broken
(HTTP 404/410). This makes `Linter::check_document` on a lone document safe:
it never claims that files are missing just because it cannot see them.

### Inventory versus lint targets

Organization rules (MG5xx) see the complete listing of each ADR directory
(a directory containing at least one lint target in an enabled format),
including files excluded from linting and files of other types. Only `organization.ignore` removes files
from these rules. The CLI lists directories only below directory arguments, so
checking a single file does not trigger numbering or unexpected-file checks.

## CLI modules

| Module | Responsibility |
|---|---|
| `cli` | `clap` definitions |
| `project` | Configuration discovery, root resolution, path conversion |
| `load` | File discovery (`ignore` crate, `.gitignore`-aware), workspace building, exact-case existence checks, requirement satisfaction |
| `network` | Opt-in HTTP checks with `reqwest`/`tokio`: bounded concurrency, timeouts, redirect limit, bounded retries, public-address-only DNS resolver |
| `render` | `Renderer` trait with human, JSON, GitHub Actions and errorformat implementations; rule listings |
| `lib` | Command flow, `--fix` loop, exit codes |

## Extension points

* **Formats**: a new format adds an `InputFormat` variant with its
  extensions, a `FormatSyntax` variant, a parser building `Adr`, and
  format-specific rules. YADR was added this way; see
  [ADR 0012](decisions/0012-support-yadr-as-opt-in-format.md).
* **WebAssembly**: a `madrguard-wasm` crate wrapping `Linter` with
  `wasm-bindgen`, accepting documents and a virtual file list, returning the
  serialized `Report`. See [ADR 0008](decisions/0008-support-webassembly.md).
* **SARIF / LSP**: new renderers or adapters over `Report`; LSP needs a
  UTF-16 position conversion from spans.
* **Repository-wide analysis** (supersession graphs): workspace rules already
  see all parsed documents; `Adr::references` records links to other ADRs.
