# Architecture

madrguard is a linter for Architectural Decision Records. It is a Cargo
workspace built as a functional core with imperative shells around it: one
platform-independent analysis engine, and four thin adapters that bring
documents in and carry reports out.

This page is for contributors. It explains how the crates depend on each
other, how a document becomes a report, and where to extend the system. The
decisions behind the design are recorded as MADRs in
[`docs/decisions`](decisions/); each section links the ones it relies on.

* [Architectural overview](#architectural-overview)
* [Crates and dependency boundaries](#crates-and-dependency-boundaries)
* [The two-phase analysis lifecycle](#the-two-phase-analysis-lifecycle)
* [Parsing and normalization](#parsing-and-normalization)
* [Rule registry and execution](#rule-registry-and-execution)
* [Incomplete documents](#incomplete-documents)
* [Resource knowledge](#resource-knowledge)
* [Inventory versus lint targets](#inventory-versus-lint-targets)
* [Core modules](#core-modules)
* [CLI adapter](#cli-adapter)
* [Language server adapter](#language-server-adapter)
* [Web service adapter](#web-service-adapter)
* [WebAssembly adapter](#webassembly-adapter)
* [Reports and output](#reports-and-output)
* [Extension points](#extension-points)

## Architectural overview

* **One engine, several hosts.** All parsing, normalization, rule logic and
  report construction live in `madrguard-core`. The native CLI, the language
  server, the web service and the WebAssembly bindings call the same `Linter`;
  none reimplements analysis.
* **No I/O in the core.** The core never reads files, lists directories,
  makes HTTP requests, prints or exits. Callers hand it a `Workspace` (what
  they know about the project) and `ResourceResults` (outcomes of external
  checks), and receive a `Report`
  ([ADR 0003](decisions/0003-separate-core-from-platform-io.md)).
* **Two formats, one model.** MADR (Markdown) and YADR (YAML, opt-in) are
  parsed by separate parsers into a shared, format-independent `Adr`
  ([ADR 0005](decisions/0005-use-format-independent-adr-model.md),
  [ADR 0012](decisions/0012-support-yadr-as-opt-in-format.md)).
* **Rules are data plus a function.** Each rule is a constant in a static
  registry; the engine iterates the registry without knowing individual rules
  ([ADR 0004](decisions/0004-use-static-rule-registry.md)).
* **Unknown is not missing.** A fact the caller did not supply produces a
  skipped check, never a violation.
* **No clock in the core.** The current date is a fact like any other: the
  caller supplies it, and checks that need it are skipped without it
  ([ADR 0015](decisions/0015-supply-current-date-from-caller.md)).
* **Structured results.** Diagnostics, skipped checks and operational
  failures are plain data with byte spans and line/column positions;
  rendering is the adapters' job
  ([ADR 0007](decisions/0007-use-structured-diagnostics.md)).

## Crates and dependency boundaries

```mermaid
flowchart TB
    subgraph consumers["Consumers"]
        direction LR
        shell["Terminal and CI users"]
        rustlib["Rust programs"]
        editor["Editors with LSP support"]
        httpclient["HTTP clients"]
        jsapp["JavaScript / TypeScript hosts:<br/>browsers, Node.js, editors"]
    end

    subgraph cli["madrguard-cli (native shell)"]
        direction TB
        cliargs["Arguments and config discovery<br/>clap"]
        clinet["Opt-in URL checks<br/>reqwest, tokio"]
        clirender["Renderers, exit codes"]
    end

    subgraph lsp["madrguard-lsp (language server)"]
        direction TB
        lspserver["Message loop<br/>lsp-server, lsp-types"]
        lspstate["Open texts and their projects"]
    end

    subgraph server["madrguard-server (web service)"]
        direction TB
        serverbin["Program: arguments, config file<br/>clap"]
        serverapi["Operations, limits<br/>axum"]
        serverauth["Tokens and key cache<br/>jsonwebtoken, reqwest"]
    end

    subgraph fsys["madrguard-fs (local disk)"]
        direction TB
        fsproject["Config discovery, project root"]
        fsload["File discovery, exact-case checks<br/>ignore, std::fs"]
    end

    subgraph wasm["madrguard-wasm (bindings)"]
        direction TB
        wasmexp["Exported functions<br/>wasm-bindgen, serde-wasm-bindgen"]
        wasmapi["Binding logic in plain Rust<br/>api.rs"]
    end

    subgraph core["madrguard-core: no I/O, builds for wasm32-unknown-unknown"]
        direction TB
        coreparse["MADR and YADR parsers, Adr model"]
        coreengine["Linter and static rule registry"]
        corereport["Report and output envelope"]
    end

    shell --> cli
    rustlib --> core
    jsapp --> wasm
    editor --> cli
    httpclient --> server
    cli --> lsp
    cli --> fsys
    cli --> core
    lsp --> fsys
    lsp --> core
    server --> core
    fsys --> core
    wasm --> core
```

Arrows are crate dependencies (or use, for consumers). Editors start the
language server through the CLI (`madrguard lsp`), hence `madrguard-cli →
madrguard-lsp`. The web service is a program of its own, `madrguard-server`; it
and the CLI do not depend on each other
([ADR 0020](decisions/0020-provide-web-service-as-separate-executable.md)). The
CLI and the language server read the disk through `madrguard-fs`. The
core depends on none of the other crates
([ADR 0002](decisions/0002-use-cargo-workspace.md)).

| Crate | Depends on | Only in tests | Must not contain |
|---|---|---|---|
| `madrguard-core` | `pulldown-cmark`, `saphyr-parser`, `serde`, `thiserror`, `toml`, `globset`, `regex` | `serde_json` | `std::fs`, `std::net`, printing, process exit, async runtimes, terminal or HTTP crates, JavaScript bindings |
| `madrguard-fs` | core, `ignore`, `thiserror` | `tempfile` | printing, network access, analysis logic |
| `madrguard-lsp` | core, fs, `lsp-server`, `lsp-types`, `serde`, `serde_json`, `thiserror` | `tempfile` | network access, writing to stdout, analysis logic |
| `madrguard-server` | core, `clap` (program only), `axum`, `tower-http`, `tokio`, `jsonwebtoken`, `reqwest`, `serde`, `serde_json`, `toml`, `uuid`, `thiserror` | `assert_cmd`, `aws-lc-rs`, `futures-core`, `jsonschema`, `predicates`, `serde_yaml_ng`, `tempfile`, `tower` | file system access except for reading the configuration file in `main.rs`, requests to addresses taken from documents, analysis logic |
| `madrguard-cli` | core, fs, lsp, `clap`, `reqwest`, `same-file`, `tokio`, `serde`, `serde_json`, `thiserror`, `winapi-util` (Windows only) | `assert_cmd`, `insta`, `jsonschema`, `predicates`, `proc-macro2`, `tempfile`, `toml` | HTTP server, analysis logic |
| `madrguard-wasm` | core, `wasm-bindgen`, `serde-wasm-bindgen`, `serde` | `serde_json`, `wasm-bindgen-test` | file system or network access, analysis logic |

The columns "Depends on" and "Only in tests" are complete, and a test compares
them with the manifests; see [How the boundaries are
enforced](#how-the-boundaries-are-enforced). No crate has a dependency of a build
script; it would be marked with "(build script)".

The core's WebAssembly compatibility is a decision of its own
([ADR 0008](decisions/0008-support-webassembly.md)) and is checked with
`cargo check -p madrguard-core --target wasm32-unknown-unknown`. Parser types
from `pulldown-cmark` and `saphyr-parser` never appear in public APIs, so the
parsers can be replaced without breaking callers.

### How the boundaries are enforced

[ADR 0021](decisions/0021-enforce-architecture-with-compiler-clippy-and-tests.md)
names the authoritative source for each kind of rule and defines what counts as
an architecture change. Dependencies and forbidden APIs are checked
automatically, as described here, and so are the
[module rules of the core](#module-rules), among them the rule that parser types
stay out of public APIs.
`bash .github/scripts/check-architecture.sh` runs all these checks. CI runs it
as the job "Architecture", which must pass before a merge into `main`.

The test `crates/madrguard-cli/tests/dependencies.rs` contains the rules for
dependencies and runs with `cargo test --workspace`:

* `RULES` lists the direct dependencies of each crate: normal ones, those for
  tests and those for build scripts, including optional and platform-specific
  ones. A dependency that is not listed, an entry that is not used, a crate
  without rules and a difference to the table above fail.
* `CORE_REACHES` lists everything that `madrguard-core` depends on, also
  indirectly. It contains no async runtime, HTTP or terminal crate and no
  JavaScript bindings. An update of `Cargo.lock` that brings another crate into
  the core therefore fails until someone has looked at that crate.
* `CLI_NEVER_REACHES` lists what the program `madrguard` must not contain, not
  even indirectly ([ADR 0020](decisions/0020-provide-web-service-as-separate-executable.md)).
* A new dependency needs an entry in `RULES` and in the table above, and a
  justification in the pull request.
* The test does not see Cargo features: they decide, for example, whether
  `hyper` contains its server or `tokio` its file system access.

`clippy.toml` in the directory of each crate lists the APIs that the crate must
not use, with the reason for each. `cargo clippy --workspace --all-targets --
-D warnings` rejects their use, also in tests.

| Crate | Rejected by Clippy | Left to review |
|---|---|---|
| `madrguard-core` | File system, network, clock, environment, processes, stdin, stdout, stderr | What permitted dependencies do |
| `madrguard-fs` | Network, listening sockets, stdout, stderr | Analysis logic |
| `madrguard-lsp` | Network, listening sockets, stdout (stderr is for logging) | Analysis logic |
| `madrguard-server` | File system | Requests to addresses taken from documents, analysis logic |
| `madrguard-cli` | Listening sockets, so that it cannot open a port ([ADR 0020](decisions/0020-provide-web-service-as-separate-executable.md)) | Other HTTP server crates below permitted dependencies, analysis logic |
| `madrguard-wasm` | File system, network | Access through JavaScript functions, analysis logic |

* Clippy sees only the code of this workspace. What a dependency does, for
  example open a file or a port, is a matter of choosing dependencies.
* Clippy does not fail for a misspelled path in `clippy.toml`. The test
  `crates/madrguard-cli/tests/forbidden_apis.rs` does: it runs Clippy with each
  configuration on `forbidden_apis/violations.rs`, where every forbidden API
  is used once. An entry without effect, a missing entry and a crate without
  rules fail.
* To forbid another API, add it to `clippy.toml` and to `violations.rs`. An API
  that does not exist on every platform also needs `allow-invalid = true` and
  the marker of its platform.
* An exception is an `#[expect(clippy::disallowed_methods, reason = "...")]` on
  the smallest function, variable or type that needs it, never on a crate, module
  or `impl`. The test `forbidden_apis` rejects every other attribute that could
  hide a violation, such as `allow`, `cfg_attr` or the group `clippy::style`, and
  every `expect` that is neither a [listed exception](#exceptions) nor in its
  constant `PERMANENT`, which names the ADR for each.
* In shipped code, there is one permanent exception: the function in `main.rs` of
  `madrguard-server` that reads the configuration file (ADR 0020). In test code,
  there are three, which prepare what a test needs (ADR 0021).

The test `crates/madrguard-cli/tests/module_rules.rs` contains the
[module rules](#module-rules) and runs with `cargo test --workspace`:

* `RULES` lists the modules with permitted dependencies, the module whose
  submodules are separate, the permitted cycles, and the parser crates with the
  module that may name each. A violation, a rule without effect, a permitted
  cycle that no longer exists and a difference to the tables below fail.
* The test reads the source as tokens. Every path in production code counts,
  also in macro calls and attributes, not only `use`. A path through a re-export
  counts for the module that it names and for the one that defines the item;
  through `lib.rs`, only for the latter.
* Items marked with `#[cfg(test)]` or `#[test]` are test code. Everything else is
  production code, for example `#[cfg(any(test, feature = "x"))]`.
* Forms that the test cannot follow fail in production code: glob imports,
  `macro_rules!`, `include!`, `extern crate`, `#[path]` and items that `lib.rs`
  itself defines.
* Left to review is what the source does not show as a path: types that are used
  without being named, such as the result of a method call, and code that
  procedural macros generate.

The same test keeps the parser crates replaceable
([ADR 0003](decisions/0003-separate-core-from-platform-io.md)):

* Only its parser module names a parser crate, whether in `use`, under another
  name, through a re-export or as a full path. Submodules do not count as the
  module. A parser module that does not use its crate fails.
* In the parser module, an item that is visible beyond the parent module
  (`pub`, `pub(crate)`) must not name a type of the crate, except in the body of
  a function. Private fields count too, because an error can return them as its
  `source`. Type aliases and associated types of the crate's types are forbidden
  with any visibility, because they would hide the crate.
* The test compares names only. A visible item that declares the name of an
  imported parser type, such as a variant `Event`, fails too; then rename the
  import (`Event as ParserEvent`).
* An `impl` may name a type of the crate in its head only if it is for a struct or
  an enum of the same module. Such a type must stay internal; whether it does is
  left to review.
* A manifest must not rename a parser crate.
* Also left to review are items inside the body of a function, and values whose
  type is not named, such as a parser error as `Box<dyn Error>`.
* Which crates of the workspace may depend on a parser crate is not checked here,
  but by `RULES` in `dependencies.rs`. The compiler does not help: its lint
  `exported_private_dependencies` needs dependencies marked as private, which
  stable Rust does not support.

Where facts about files and links come from is each host's business. The CLI
answers from the local disk and, if asked, the network; a JavaScript host
answers from virtual files, editor buffers or its own link checker. The core
sees only the answers.

#### Exceptions

`crates/madrguard-cli/tests/exceptions/list.toml` lists the temporary exceptions
from all these rules and describes the form of an entry. ADR 0021 says when an
exception needs an ADR instead, and
[CONTRIBUTING.md](../CONTRIBUTING.md#architecture-exceptions) how to request one.

* A dependency with an entry counts as absent, with everything that it brings
  along. For a module rule, an entry excepts one occurrence of a path in a file.
  For a forbidden API, it permits one `#[expect]`, which covers everything in its
  item.
* An incomplete entry and one that is not needed fail in the architecture checks.
  For a forbidden API, the latter is an entry without `#[expect]`, or an
  `#[expect]` without violation, which Clippy reports.
* An entry has expired from its review date on, as for `review-date` in an ADR
  (rule MG207). Only `.github/workflows/architecture-exceptions.yml` checks this,
  after each push to `main`.
* Some failures cannot be excepted by an entry: a forbidden package that only a
  permitted dependency brings along, a form of source code that the test of the
  module rules cannot follow, and a difference between rules and documentation.
* The tests do not see an attribute that a macro assembles from parts, or one in a
  file that does not end with `.rs`, is outside `crates` (included with `#[path]`),
  or is in a directory named `target` or `node_modules`. They do not read `[lints]` in a `Cargo.toml`:
  the options of `check-architecture.sh` take precedence over it.

## The two-phase analysis lifecycle

A complete analysis takes two calls to the engine. The first asks what the
engine needs to know; the second analyzes with the answers. The CLI, the
language server and callers of the WebAssembly bindings can follow this
sequence. The web service does not ask back: a request contains everything the
caller knows, and what is missing becomes a skipped check.

```mermaid
sequenceDiagram
    autonumber
    participant C as Caller (CLI, language server or JS host)
    participant P as Caller's resource providers
    participant L as Linter (core)

    C->>C: Build Workspace from lint targets
    C->>L: requirements(workspace)
    L-->>C: Requirements: paths, documents, directories, urls
    C->>P: Resolve unknown paths, documents, listings
    P-->>C: Facts recorded in the Workspace
    alt External link validation wanted
        C->>P: Check Requirements.urls
        P-->>C: ResourceOutcome per URL
        C->>C: ResourceResults::enabled() with outcomes
    else Not wanted
        C->>C: ResourceResults::disabled()
    end
    C->>L: check_workspace(workspace, resources) or analyze(...)
    L-->>C: Report, with analyze as part of an Analysis
    C->>C: Render, convert or serialize the Report
```

`Linter::requirements` runs the `needs` function of every enabled rule and
returns only what is still unknown: paths whose existence is unknown,
documents whose content is needed for cross-document anchors, ADR directories
whose complete listing is needed, and external URLs. URLs are always listed;
whether to check them is the caller's decision. Requirements the caller
leaves unanswered turn into skipped checks.

`Linter::analyze` does the same as `check_workspace`, but also tells whether any
applicable check was performed. The CLI needs this for its exit code
([ADR 0022](decisions/0022-fail-when-every-applicable-check-was-skipped.md)).

`Linter::check_document` is a shortcut for a lone in-memory document: it
builds a one-document workspace and calls `check_workspace` with disabled
resources, so every check that needs project knowledge is skipped.

How each adapter supplies the facts:

| Step | `madrguard-cli` | `madrguard-lsp` | `madrguard-wasm` caller | `madrguard-server` |
|---|---|---|---|---|
| Configuration | `madrguard.toml` found upward from the paths, which must share one; CLI flags override | Nearest `madrguard.toml` of each open document | TOML text or object in `WorkspaceInput.config` | As for the bindings, in the request, within [limits](configuration.md#server) |
| Lint targets | `.gitignore`-aware walk filtered by `files.*`, or explicit files, or stdin | All ADR files of the project, without a `madrguard.toml` the numbered files next to the open documents; texts in the editor replace files on disk | `WorkspaceInput.targets` | `targets` of the request |
| `paths` | Exact-case lookup in cached directory listings | Like the CLI | `files`, `directories`, `missing` | Same fields of the request; the rest stays unknown |
| `documents` | Read from disk and added as supporting documents | Text in the editor, otherwise like the CLI | `supporting` | `supporting` of the request |
| `directories` | Listed only below directory arguments, then marked listed | Listed in the whole project | Entries in `files`/`directories` plus `listed` | Same fields of the request |
| Current date | System clock (UTC) or `--today`, recorded in the workspace | System clock (UTC) | `today`; date checks are skipped without it | `today` of the request, otherwise the system clock (UTC) |
| `urls` | Checked by `network.rs` only with `links.network` / `--check-links`, not with `--no-check-links` | Never checked | Checked by the host if it wants, passed as `resources` | Never checked; each is recorded as not checked |
| Result | Rendered by a CLI renderer (including SARIF and GitLab Code Quality); exit code from the report | Protocol diagnostics and code actions for open documents | JavaScript object in the JSON report shape, a SARIF log or a GitLab Code Quality report | JSON report or SARIF log |

The data crosses the boundary of the core in one of two forms:

* The CLI and the language server are Rust programs that build `Workspace` and
  `ResourceResults` themselves, with the help of `madrguard-fs`, and read the
  `Report` directly. Nothing is serialized in between.
* The WebAssembly bindings and the web service receive data from another
  program. They deserialize the types in `madrguard_core::input`, which become a
  `Linter` and a `Workspace`, and return those in `madrguard_core::output`, which
  have the shape of the CLI's JSON output. The bindings convert JavaScript
  values, the web service JSON.

## Parsing and normalization

Every document passes through three layers:

1. **Raw source**: `SourceDocument` holds the text, its project-relative
   `RelPath` and a `LineIndex`.
2. **Format syntax**: `MarkdownSyntax` for MADR or `YadrSyntax` for YADR,
   wrapped in `FormatSyntax`. Format-specific rules read this layer.
3. **Semantics**: the format-independent `Adr`. Every value carries the span
   it came from, so semantic rules can point at the original text.

```mermaid
flowchart TB
    src["SourceDocument<br/>text, RelPath, LineIndex"]
    detect{"InputFormat by extension"}
    src --> detect

    subgraph madr["formats::madr"]
        fm["Split front matter<br/>BOM, --- fences"]
        cmark["One pulldown-cmark pass<br/>over the body"]
        mdsyn["MarkdownSyntax<br/>headings, sections, blocks, list items,<br/>links, GitHub-style heading anchors"]
        mdnorm["Normalize sections"]
        fm --> cmark --> mdsyn --> mdnorm
    end

    subgraph yaml["formats::yaml (shared)"]
        ytree["YAML node tree from saphyr-parser events<br/>spans, anchor names, alias targets"]
    end

    subgraph yadr["formats::yadr"]
        ysyn["YadrSyntax<br/>YAML tree and links"]
        ylinks["Links in string values:<br/>MADR link parser, then<br/>located in the YAML source"]
        ynorm["Normalize known keys<br/>option IDs from anchors,<br/>chosen option through alias"]
        schema["YADR schema table and walker<br/>used by YADR rules"]
    end

    subgraph parsed["ParsedDocument"]
        adr["adr: Adr<br/>spanned values"]
        syn["syntax: FormatSyntax"]
        complete["complete: bool"]
    end

    detect -->|".md, .markdown"| fm
    detect -->|".yaml, .yml (if enabled)"| ytree
    fm -->|"front matter"| ytree
    ytree -->|"front matter tree"| mdsyn
    ytree --> ysyn
    ylinks --> ysyn
    ysyn --> ynorm
    ysyn --- schema
    mdsyn --> syn
    ysyn --> syn
    mdnorm --> adr
    ynorm --> adr
```

**Format detection** is by extension only, never by content sniffing
(`.md`/`.markdown` → MADR, `.yaml`/`.yml` → YADR). Whether a detected format
is analyzed is decided by `files.formats`: YAML files are YADR documents only
when `"yadr"` is enabled, so arbitrary YAML is never mistaken for an ADR. A
target in a format that is not enabled, or with an unknown extension, becomes
an operational failure.

**Parsing never fails.** Malformed input is recorded in the syntax layer (an
unterminated front matter, a YAML error) and reported by rules.

**The shared YAML tree** (`formats::yaml`) is built from `saphyr-parser`
events and keeps, for every node, its source span, its anchor name and, for
aliases, the anchor it refers to. MADR uses it for front matter; YADR uses it
for the whole document. The third-party event types never leave the module.

**MADR** splits off front matter, parses the body once with `pulldown-cmark`
into `MarkdownSyntax`, and normalizes headings and sections into `Adr`.

**YADR** keeps the YAML tree in `YadrSyntax` and maps the known keys directly
into `Adr`: considered options are identified by their YAML anchors, and
`chosen-option.link` refers to an option through an alias. YADR string values
are Markdown, so their links are extracted with the MADR link parser and then
located in the scalar's source text (by written form, then destination,
otherwise the whole value). YADR is never converted into Markdown. The YADR
schema table and its walker are used by YADR-specific rules (unknown keys,
value types, missing elements). When the YAML is malformed or its root is not
a mapping, the parser returns an empty `Adr` with `complete = false`; see
[Incomplete documents](#incomplete-documents).

Both paths end in the same `Adr`: ID (from the file name), title, metadata,
context, decision drivers, considered options, decision outcome (chosen
option, justification, consequences, confirmation), more information, and
references to other documents. Nothing is invented: absent elements stay
`None` or empty.

The pros and cons section (`pros-and-cons-of-the-options` in YADR) is
attached to the considered options: each option carries its description and
its positive, neutral and negative arguments. Sections are matched by title
with the comparison that MG601 and MG602 use, YADR entries also by option ID.
Options that are discussed without being listed are kept separately in
`Adr::unlisted_options`.

The known metadata fields are defined once, in `KNOWN_FIELDS` in
`formats::metadata`, with their keys and the kind of their values: text, date,
or text or list. MG206 checks the fields of this table. In
YADR documents, it checks only those marked as extensions of madrguard, because
all others follow the YADR schema. The table is next to the
reader that fills `Metadata`, because it describes the written keys, which
`model` does not know. The YADR schema table stays separate, because it follows a
foreign schema. Tests compare `KNOWN_FIELDS` with the YADR table, with the reader
and with `Metadata`, and `Metadata` with the TypeScript types and `openapi.yaml`.

Each document is parsed at most once, lazily, when a rule first asks for it;
the `Workspace` caches the result.

## Rule registry and execution

A rule is a `Rule { meta, check, needs }` constant in its own file:

* `meta`: `RuleMeta` with stable ID (`MG101`) and name (`missing-title`),
  category, default severity, formats, summary, description, rationale,
  examples, madrlint mapping, fixability, network flag and settings. Rule
  listings and [the rule reference](rules/README.md) are generated from it.
* `check`: `Check::Document(fn)` or `Check::Workspace(fn)`. The variant
  determines the rule's `Scope`.
* `needs`: `Needs::Nothing`, `Needs::Document(fn)` or `Needs::Workspace(fn)`,
  declaring `Requirements`.

All rules are listed once, sorted by ID, in the static `REGISTRY` in
`rules/mod.rs`.

```mermaid
flowchart TB
    config["Validated Config<br/>lint.select, lint.ignore, severity"]
    registry["Static REGISTRY"]
    select["Linter::new: validation, compiled globs,<br/>resolve_rules: enabled rules with effective severity"]
    config --> select
    registry --> select

    select --> each["For each enabled rule"]
    each --> kind{"rule.check"}

    kind -->|"Check::Document"| perdoc["For each target in an enabled format"]
    perdoc --> fmt{"meta.formats includes<br/>the document's format?"}
    fmt -->|"no"| notrun["Not run, nothing recorded"]
    fmt -->|"yes"| comp{"Document complete, or<br/>rule not Formats::Any?"}
    comp -->|"no"| engskip["Engine records a Skip"]
    comp -->|"yes"| dctx["DocumentContext<br/>source, parsed, workspace,<br/>config, compiled globs, resources"]

    kind -->|"Check::Workspace"| wctx["WorkspaceContext<br/>workspace, config,<br/>compiled globs"]

    dctx --> fn["Pure check function"]
    wctx --> fn
    fn --> sink["Sink: Finding and Skip"]
    engskip --> sink
    sink --> conv["to_diagnostic / to_skipped<br/>rule ID, name, severity, line and column"]
    conv --> report["Report<br/>Diagnostic, SkippedCheck"]
    report --> norm["Report::normalize<br/>deterministic order"]
```

Rules receive immutable contexts, perform no I/O, cannot observe each other,
and do not depend on execution order. A rule reports a `Finding` (path, span,
message, optional help, explanation, related locations and fix) or a `Skip`
(path, optional span, reason) to its `Sink`. It also records there if it judged
something although it skips other parts (`performed`), or if there is nothing to
judge (`not_applicable`, see [Nothing to judge](#nothing-to-judge)).
`Linter::analyze` returns the report together with
whether every applicable check was skipped (`Analysis::all_skipped`);
`check_workspace` returns only the report. The engine adds rule ID, name and
effective severity, converts spans into line and column positions, and sorts
the report so that the output does not depend on insertion order. Adding a
rule therefore never changes the engine.

Project-specific metadata policies are configuration, not rules: MG208 and
MG209 evaluate the `[[metadata.fields]]` entries, so projects need no rule IDs
of their own ([ADR 0016](decisions/0016-configure-metadata-policies.md)).

Formats and scope are independent characteristics, not a hierarchy:

| `meta.formats` | Reads | Examples |
|---|---|---|
| `MADR_ONLY` | `ctx.markdown()`: Markdown syntax, front matter tree | heading levels, list markers, front matter keys |
| `YADR_ONLY` | `ctx.yadr()`: YAML tree, schema walker | `yadr-syntax`, unknown keys, value types, option IDs |
| `ALL_FORMATS` | `ctx.links()`: the links of either syntax | local targets, anchors, external links |
| `Formats::Any` | `ctx.adr()`: the normalized model | missing title, context, chosen option; organization rules |

`ALL_FORMATS` (`Formats::Only` with every format) is for syntax-level rules
that work on every format, such as link rules. Unlike `Formats::Any`, they do
not depend on complete semantics.

Most rules are document rules. Workspace rules (`Check::Workspace`) run once
per analysis and see every document and file system fact in the workspace;
the organization rules (MG5xx) are the current workspace rules. The engine
does not filter workspace rules by format.

## Incomplete documents

`ParsedDocument::complete` is `false` when a document's content cannot be
read at all; today that is a YADR document with a YAML syntax error, which
includes exceeded limits of the YAML parser, or without a mapping as its root,
such as an empty one. MADR documents are always complete: Markdown always
parses, and front matter errors are reported by their own rules.

```mermaid
flowchart TB
    doc["Target in an enabled format"] --> fmtok{"Rule's formats include<br/>the document's format?"}
    fmtok -->|"no"| skipsilent["Rule does not run"]
    fmtok -->|"yes"| complete{"ParsedDocument::complete?"}
    complete -->|"true"| run["Rule runs"]
    complete -->|"false"| any{"Formats::Any?"}
    any -->|"no: MADR_ONLY, YADR_ONLY,<br/>ALL_FORMATS"| runsyntax["Rule runs on the syntax layer:<br/>yadr-syntax reports the error,<br/>all others record a SkippedCheck"]
    any -->|"yes"| skipped["SkippedCheck: document could not<br/>be read; elements are unknown"]
```

Without this distinction, a single misplaced bracket in a YADR document would
also produce "missing title", "missing context" and similar diagnostics,
because the empty `Adr` lacks every element. Recording these checks as
skipped keeps the report to the one real problem. Format-specific and
`ALL_FORMATS` rules still run: they read the syntax layer, which records the
error, and are responsible for not reporting consequences of it. Workspace
rules are not affected.

`yadr-syntax` (MG114) judges every YADR document and never skips. The other YADR
rules (MG115 to MG117 and MG602) have no root mapping to read, so each of them
records the same skipped check as a format-independent rule
(`Sink::skip_incomplete`). A test runs every registered rule for YADR documents
on unreadable ones, so a rule that is added later cannot omit the skip.

The links of an incomplete document are unknown, although `ctx.links()` is
empty. Each link rule therefore records this skipped check too and requests
nothing from the caller. This includes MG305 while link checks are off: the
check lacks the content of the document, so enabling link checks would not help.
MG208 and MG209 skip only if they have fields to check. The engine cannot decide
this for `ALL_FORMATS` rules, because only the rule knows whether it is
applicable.

If only such rules are selected, without MG114, and no document can be read,
every applicable check is skipped, and the CLI ends with exit code 2
([ADR 0022](decisions/0022-fail-when-every-applicable-check-was-skipped.md)).

### Nothing to judge

Whether a rule that finds nothing to judge counts as performed depends on its
subject ([issue #85](https://github.com/ungerts/madrguard/issues/85)):

| Subject | Without anything to judge | Rules |
|---|---|---|
| The whole document, such as "it has a title" or "at most one title" | Performed | MG101 to MG104, MG109, MG112 to MG114, MG117, MG402 |
| Elements that may be absent, such as a date, a list or a numbered file | Not applicable | All others |

The distinction matters only if other checks are skipped: a check that is not
applicable does not hide that every applicable one was skipped
([ADR 0022](decisions/0022-fail-when-every-applicable-check-was-skipped.md)).
An element that a rule leaves to another rule, such as an empty value, does not
count as judged. Unknown is not absent: if the front matter of a MADR document
has no end or is invalid YAML, MG202 to MG207 record a skipped check as far as
they need its content. The table in
`crates/madrguard-core/src/engine/nothing_to_judge.rs` states the boundary for
every registered rule; its test fails if a rule has no entry.

## Resource knowledge

Rules that depend on facts outside the document distinguish three states:
known to exist, known to be missing, and unknown. Only confirmed absence is a
violation.

Local link targets (MG301 for relative links, MG303 for links starting with
`/`):

```mermaid
flowchart LR
    lpath["Resolved target path"] --> exist{"Workspace::existence"}
    exist -->|"Exists"| lok["Nothing reported"]
    exist -->|"Missing"| ldiag["Diagnostic: missing target"]
    exist -->|"Unknown"| lskip["SkippedCheck"]
```

External links (MG305):

```mermaid
flowchart LR
    url["URL"] --> enabled{"ResourceResults<br/>enabled?"}
    enabled -->|"no"| quiet["Not judged"]
    enabled -->|"yes"| outcome{"ResourceOutcome"}
    outcome -->|"Valid"| eok["Nothing reported"]
    outcome -->|"Invalid, e.g. CLI:<br/>HTTP 404, 410"| ediag["Diagnostic: broken link"]
    outcome -->|"Unreachable, RateLimited,<br/>PermissionDenied, Timeout,<br/>NotChecked, or none"| eskip["SkippedCheck"]
```

**Local resources.** `Workspace::existence` answers *exists* for recorded
files and directories (and for directories with a known descendant). It
answers *missing* for paths recorded as missing, for paths absent from a
completely listed parent directory, and for paths below a missing path or a
file. Everything else is *unknown*. The CLI checks existence with exact
letter case on every platform, so a link that only works on a
case-insensitive file system is reported as missing. Cross-document anchors
(MG302) need the target document's content; when it is not supplied, the
check is skipped.

**External resources.** The core lists URLs in `Requirements::urls`; it never
checks them. `ResourceOutcome` has seven variants: `Valid`, `Invalid`,
`Unreachable`, `RateLimited`, `PermissionDenied`, `Timeout` and `NotChecked`.
Only `Invalid` is a confirmed failure (`is_confirmed_broken`); the CLI's HTTP
adapter produces it only for HTTP 404 and 410. Every other outcome, and a URL
without an outcome, is a skipped check: an inconclusive check is never
presented as a broken link. With `ResourceResults::disabled()`, external
links are not judged at all
([ADR 0009](decisions/0009-external-link-validation-strategy.md)). The report
does not mention them; `Analysis::unvalidated` names the rules concerned.

Links starting with `/` resolve against the project root on every platform
([ADR 0010](decisions/0010-resolve-root-relative-links-consistently.md)).

**Documents without a path.** A caller may not know the path of a document, for
example of text from standard input. It then passes
`SourceDocument::without_path(label, text)` instead of inventing a path. The label
identifies the document in reports, and its extension states the format; it is
not recorded as a file, and a project file of the same path stays a separate
document. `SourceDocument::known_path` is `None`, and what depends on the path is
a skipped check:

* All organization rules (MG501 to MG505), once per document.
* MG301 and MG302 for relative links, which are neither resolved nor listed in
  the `Requirements`. Links to anchors of the document itself and links starting
  with `/` do not depend on its location.
* MG208 for a missing field if `required_when.paths` decides whether it is
  required.

The normalized `Adr` has no ID then, and its references lack the relative links.
The CLI uses this for `check -` without `--stdin-filename`. The web service, the
language server and the WebAssembly bindings always have a path.

## Inventory versus lint targets

A `Workspace` holds more than the documents being linted:

* **Lint targets**: documents selected for linting (`add_target`).
* **Supporting documents**: documents whose content is known but which are
  not linted, such as the target of a cross-document anchor
  (`add_supporting_document`).
* **File system knowledge**: files and directories that exist, paths known
  to be missing, and directories whose children are completely known
  (`mark_listed`).

```mermaid
flowchart TB
    args["CLI path arguments"] --> disc["load::discover<br/>.gitignore-aware walk;<br/>files.formats, include, exclude"]
    disc --> targets["Lint targets"]
    targets --> dirs["ADR directories:<br/>parents of targets in enabled formats"]
    dirs --> below{"Below a directory argument?"}
    below -->|"yes"| listed["Complete listing: every file,<br/>including excluded and non-ADR files"]
    below -->|"no: single file argument"| unlisted["Not listed: only<br/>lint targets are known"]
    listed --> ignore["Remove organization.ignore matches"]
    unlisted --> ignore
    ignore --> full["Listed: all organization rules"]
    ignore --> partial["Not listed: filename and<br/>duplicate-number checks on targets;<br/>SkippedCheck for MG503 to MG505"]
```

Organization rules (MG5xx) work on ADR directories: the parent directories of
lint targets in enabled formats. When a directory is completely listed, the
rules see all its files, including files excluded from linting by
`files.exclude` and files of other types; excluding a document from linting
does not remove it from the inventory, so its number still counts. Only
`organization.ignore` removes files from these rules. Numbering start,
numbering gaps and unexpected files (MG503 to MG505) need a complete listing.
If it is unknown, each of these rules records one skipped check per directory;
a listing that is known but contains no ADRs is not skipped: there is
[nothing to judge](#nothing-to-judge). Invalid file names
and duplicate numbers (MG501, MG502) fall back to the lint targets with a known
path.

The CLI requests listings only for directories below a directory argument.
`madrguard check docs/decisions` therefore checks numbering and unexpected
files, while `madrguard check docs/decisions/0007-x.md` reports these checks as
skipped: a single file says nothing about its neighbors.

## Core modules

| Module | Responsibility |
|---|---|
| `source` | `SourceDocument`; UTF-8 byte `Span`s and `Spanned<T>`; `LineIndex` (LF and CRLF, 1-based lines, columns in Unicode scalar values); `RelPath` (platform-independent project paths with `/`) |
| `formats` | `InputFormat` detection by extension; `ParsedDocument` = `FormatSyntax` + normalized `Adr` + `complete` flag; `parse` dispatch |
| `formats::madr` | Internal: front matter split, one `pulldown-cmark` pass for headings, sections, blocks, list items, links and anchors, GitHub-style heading slugs, normalization |
| `formats::yadr` | Internal: YADR parser on the YAML tree (option IDs from anchors, chosen option through aliases), Markdown links in string values located in the YAML source, YADR schema table and walker |
| `formats::yaml` | Internal: span-preserving YAML node tree from `saphyr-parser` events, with anchor names and alias targets; shared by MADR front matter and YADR |
| `formats::metadata` | Internal: the known metadata fields with the kinds of their values, and the reader that converts them into the model |
| `model` | Format-independent `Adr`: ID, title, metadata, context, drivers, options (description, pros and cons) and their title comparison, outcome (chosen option, justification, consequences, confirmation), more information, references |
| `links` | Internal: format-neutral `Link`, destination classification and resolution (`/` = project root, non-portable paths such as drive letters, UNC and `file:`, percent-decoding) |
| `workspace` | Lint targets, supporting documents, file system knowledge (exists / missing / unknown), complete directory listings, the current date if supplied, lazily cached parse results |
| `resources` | `Requirements` (paths, documents, directories, URLs) and `ResourceResults` with seven `ResourceOutcome`s |
| `rules` | `Rule`, `RuleMeta`, `registry` and `find`; internal: `Check`, `Needs`, contexts, `Finding`, `Skip`, `Sink`, the static `REGISTRY` |
| `engine` | `Linter`: rule selection, requirement collection, format and completeness gating, execution, conversion to diagnostics |
| `diagnostics` | `Diagnostic`, `SkippedCheck`, `OperationalFailure`, `Report` (deterministic order), `Fix`/`TextEdit`, `apply_fixes` (non-overlapping edits) |
| `config` | Typed configuration parsed from TOML and validated (unknown keys, rule selectors with suggestions, globs), `FileMatcher`, metadata field policies (`FieldPolicy`). The sections `files`, `links`, `organization` and `metadata` each have a submodule with their structure, defaults and value ranges; `lint`, whose selectors `selector` checks, and `style` have no value ranges and are in `config` itself. `Config` puts the sections together and determines the order of their checks, and thereby which of several errors is reported. Validation also compiles the globs that rules evaluate (`Matchers`): an invalid one is an error with its key, and `Linter` keeps the result next to the configuration, which cannot change afterwards. `Limits` bounds the cost of patterns and globs for front ends that accept configurations from others; nothing is limited unless the caller asks for it |
| `date` | `CalendarDate`, a validated `YYYY-MM-DD` date, used for metadata and for the current date supplied by the caller |
| `text` | Internal text functions that know nothing about ADRs: `edit_distance`, for suggestions |
| `output` | Serializable report envelope (`schema_version`, tool, summary) and rule listing, shared by CLI JSON and WebAssembly; SARIF and GitLab Code Quality mappings; `AdrOutput`, the content of a parsed ADR for display |

**Spans and positions.** Spans are byte offsets into the UTF-8 text. The
engine converts them into 1-based lines and 1-based columns counted in
Unicode scalar values when it builds a diagnostic.

**Fixes** are safe text edits: a `Fix` is a set of non-overlapping
`TextEdit`s on byte spans, applied together or not at all. `apply_fixes`
skips fixes that overlap an earlier one; running the check again yields
them. Fixes never invent content or rename files.

### Supported API

The adapters and other Rust programs use the same API. The crate documentation of
`madrguard-core` (`src/lib.rs`) lists what is supported
([ADR 0026](decisions/0026-define-supported-rust-api.md)):

* Whatever other crates can access is supported. Everything else is private or
  `pub(crate)`, so the compiler rejects its use.
* `Config` and its sections, the enums of their settings (`Profile`,
  `ListMarkerStyle`, `FieldType`), `RuleMeta` and `RuleOption` are
  `#[non_exhaustive]`: new fields and variants do not break other programs. Those assign the fields of a default
  configuration instead of writing a struct expression.
* `crates/madrguard-core/tests/supported_api.rs` uses the API as another program
  would.

### Module rules

These rules are binding
([ADR 0021](decisions/0021-enforce-architecture-with-compiler-clippy-and-tests.md)).
They apply to production code, not to tests, and to the top-level modules of
`madrguard-core`; a module and its own submodules do not count as a cycle.
`RULES` in `crates/madrguard-cli/tests/module_rules.rs` is their source, and a
test compares the tables below with it; see [How the boundaries are
enforced](#how-the-boundaries-are-enforced).

| Module | May depend on |
|---|---|
| `date` | – |
| `diagnostics` | `source` |
| `source` | – |
| `text` | – |
| Submodules of `rules` | not on each other |

The submodules of `rules`, such as `rules::links`, are the rule categories.
`rules::suggestions` is none: rules use it through their context. A module that
is not listed may depend on every module, as long as this creates no new cycle.
New cycles of any length are forbidden. These four are permitted:

| Permitted cycle | Reason for the dependencies |
|---|---|
| `config` → `rules` → `config` | Selectors need the registry, rules need the configuration |
| `formats` → `model` → `formats` | Parsers fill the model, the model names its `InputFormat` |
| `formats` → `links` → `formats` | Parsers collect links, link classification uses `InputFormat` |
| `formats` → `links` → `model` → `formats` | `links` also creates the references of the model |

Each parser crate is known to one module, which does not pass its types on:

| Parser crate | May be named |
|---|---|
| `pulldown_cmark` | only in `formats::madr::parser` |
| `saphyr_parser` | only in `formats::yaml` |

## CLI adapter

`madrguard-cli` is the imperative shell. It owns arguments, HTTP requests,
writing output and fixed files, and the process exit code. It reads the disk
through `madrguard-fs`, whose modules are marked "fs" below.

| Module | Responsibility |
|---|---|
| `cli` | `clap` definitions for `check`, `rules`, `explain` and `lsp` |
| `project` (fs) | Configuration discovery (`madrguard.toml` upward from each path, or `--config`), root resolution (`--root`), check that all paths of a run share both, compared by resolved path, conversion between native paths and `RelPath` |
| `load` (fs) | File discovery (`ignore` crate, `.gitignore`-aware), workspace building (non-UTF-8 files become operational failures), cached exact-case existence checks, requirement satisfaction |
| `display` (fs) | Paths and foreign text for messages and reports: control characters and the commands of GitHub Actions (`##[`, and `::` at the start of a line) are escaped, so that a name cannot start a line, reach the terminal as an escape sequence or create an annotation. Every path in an error, a warning, or the human and errorformat reports goes through it, and so does text from the configuration in errors of the CLI; errors of the TOML parser keep their own lines. `FsError` also carries the unchanged message, which the language server shows in the editor |
| `network` | Opt-in HTTP checks with `reqwest`/`tokio`: bounded concurrency, timeouts, redirect limit, bounded retries, `HEAD` then `GET`, public-address-only resolution unless `links.allow_private_hosts` |
| `render` | `Renderer` trait with human, JSON, GitHub Actions, errorformat, SARIF and GitLab Code Quality implementations; rule listings and explanations |
| `commands::check` | The phases of `check`, see below, and its exit code |
| `commands::rules` | `rules` and `explain` |
| `selection` | Names the option that contains an unknown rule; rejects a run without any active rule and names the origin of the conflict; warns about entries of `--select` without effect |
| `output` | Rejects an output file that is one of the run's own inputs or cannot be used; writes the report to stdout or the file, and decides what happens with targets that cannot be replaced |
| `staged` | Writes a file completely or not at all: temporary file in the same directory, which then takes the name of the destination |
| `fix` | The passes of `--fix`: compares each document with what was analyzed, replaces it, and collects the result per file |
| `lib` | Calls the commands; errors that abort a run, meaning of the exit codes |

`commands::check` separates `check` into phases by their side effects:

| Phase | Steps below | Side effects |
|---|---|---|
| `resolve`: arguments to a validated `Request` | 1, 2 | Reads the disk and stdin, prints warnings and the context for `--verbose`; changes nothing |
| `execute`: `Request` to `Outcome` | 3, 4 | Writes fixes, uses the network if enabled |
| `publish`: shows the `Outcome` | 5, 6 | Writes the report, and to stderr what the report cannot express |

`execute` gets everything about the invocation from the `Request`. Unit tests
call the phases without starting a process: errors of `resolve` leave the disk
unchanged. Stdin is read after the configuration is validated, but before the
target of `--output` is checked.

The steps:

1. Resolves the project that all paths share, independently of their order.
   Paths of different projects are an error. Loads its configuration and applies
   CLI overrides (`--select`, `--ignore`, `--fail-on`, `--check-links`,
   `--no-check-links`), then validates it through `Linter::new`. A configuration
   without any active rule is valid for the core
   but an error here, also with `--allow-empty`.
2. Discovers lint targets, or reads one document from stdin under
   `--stdin-filename`, a logical path relative to `--root` if given, otherwise
   to the current directory. Without a name, the document has no known path
   ([Resource knowledge](#resource-knowledge)); `stdin.md` is its label. Finding no file is an error unless `--allow-empty`.
   An `--output` file that is a checked document, a document read for link
   checks or the active configuration is an error, also with `--force`; files
   are compared by identity, which covers symbolic and hard links. An existing
   file without `--force`, a directory and a file in a missing directory are
   rejected here as well, and checked again when the report is written.
3. With `--fix`, runs the analysis without network checks, writes fixes to
   lint targets, rediscovers and repeats until nothing changes (at most ten
   passes). A document that cannot be written does not end the run. See
   [Writing fixes](#writing-fixes).
4. Runs the final analysis: builds the workspace, satisfies requirements from
   disk, checks URLs if `links.network` is set, calls `Linter::analyze` and
   adds file read failures to the report.
5. Renders the report to stdout or `--output`, where `-` means stdout. See
   [Writing the report file](#writing-the-report-file). Inputs that could not be
   analyzed go to stderr if the format cannot express them
   (`render::contains_failures`).
6. Exits with 2 if there are operational failures or a fix could not be written, 1 if any diagnostic
   reaches `lint.fail_on`, 2 if every applicable check was skipped, which it
   explains on stderr, and 0 otherwise
   ([ADR 0022](decisions/0022-fail-when-every-applicable-check-was-skipped.md)).
   Usage and configuration errors and a report that could not be written also
   exit with 2.

### Writing the report file

`staged::Staged` writes the complete report to a temporary file in the directory
of the target and flushes it to the disk. Without the flush, a power failure
after the replacement could leave an empty file in the place of the old report.
The directory itself is not flushed: after a power failure, either the old or
the new state is there.

| Case | How the report gets its name | Guarantee |
|---|---|---|
| New file without `--force` | Hard link, which fails if the name is taken | Never replaces a file; readers see the complete report or none |
| The same on a file system without hard links, such as FAT | Exclusive creation, then copying | Never replaces a file; readers can see an incomplete report, which is removed after an error |
| `--force` | Renaming | The old report stays until the complete new one takes its place |
| `--force`, and the existing file can be written but not replaced | Overwritten in place | After an error, the old content is restored if possible; readers can see an incomplete report, which remains if the process is killed |
| Devices, pipes, and files that are already open, such as `/dev/stdout` after a redirect | Written directly | None |

* A symbolic link is followed, also to a missing file, and never replaced.
* Before replacing a file, `output` opens it for writing. Otherwise, access to
  the directory would suffice to replace a write-protected file.
* On Windows, a file that another program has open without sharing its deletion
  cannot be replaced. This is an error, and the file is not overwritten in place,
  because the user can close the program.
* After an error, only files that this run created are removed. A killed process
  can leave `.madrguard-<16 hexadecimal digits>.tmp` behind, which is neither
  checked as an ADR nor matched by patterns such as `*.json`.
* An error after `--fix` names the changed files. See
  [Results of a fix run](#results-of-a-fix-run).

### Writing fixes

`fix::Fixes` replaces each document through `staged::Staged`, the only way in
which the CLI writes files, apart from the exceptions for report files in
`output`. For each document with fixes, it

1. resolves the path to the file on the disk, through symbolic links. The
   resolved name also keeps its spelling, where letter case makes no difference;
2. refuses anything that is not a regular file, cannot be opened for writing, has
   several hard links, or differs from the analyzed bytes;
3. writes the new content to a temporary file and flushes it to the disk;
4. repeats steps 1 and 2, and requires the same file;
5. renames the temporary file to the original.

* After an error, the document is unchanged and the temporary file is removed.
  Unlike reports, documents are never overwritten in place: a document that
  cannot be replaced is an error.
* No operation of the standard library compares and replaces in one step. A change
  between the comparison in step 4 and the renaming is lost. A program that keeps
  the old file open continues to write to a file without a name (Unix).
* The number of hard links comes from the metadata on Unix and from `winapi-util`
  on Windows, because the function of the standard library is unstable. File
  systems that do not report it count as having one.
* If several checked paths lead to one file, only the first one is fixed in a
  pass. The next pass analyzes the file again.
* An interruption, also by Ctrl+C, ends the process at once. Every document then
  has its old or its new content, earlier fixes stay, and a temporary file can
  remain, as for reports.
* `Staged` keeps the mode on Unix, and owner and group where permitted. Access
  control lists, extended attributes, and Windows attributes and alternate data
  streams are not carried over; the standard library cannot set them all.

### Results of a fix run

`fix::Fixes` collects the result per file over all passes. If the run ends with
exit code 2 after it changed a file or failed to, stderr shows them, for every
format, because no format contains them.

* After an error in one document, the others are still fixed, the final analysis
  runs, and the report is written. Otherwise, one read-only file would block all
  others and hide the findings.
* A document that failed is not tried again in later passes. The loop ends after
  a pass that changed nothing, so failures alone cause no further pass.
* A document that was fixed in one pass and fails in a later one is listed once,
  as partly fixed.
* The list is complete and sorted by path, failures last. It is the only place
  that names the changed files, so it is not shortened.
* Only an error while files are rediscovered, or while the report is written, ends
  the run early. The same list is part of that message.
* The SARIF property `executionSuccessful` covers only inputs that could not be
  analyzed, not failed fixes.

## Language server adapter

`madrguard-lsp` connects editors to the core over the Language Server Protocol
([ADR 0018](decisions/0018-provide-language-server.md)). `madrguard lsp` runs
it on stdin and stdout.

| Module | Responsibility |
|---|---|
| `server` | Initialization, message loop, delay after typing, publishing |
| `state` | Open documents, their projects and configuration, which files are checked, the analysis |
| `convert` | Findings to protocol diagnostics, fixes to code actions |
| `position` | Byte offsets to positions in UTF-16 code units or, if negotiated, bytes |
| `uri` | `file:` URIs to paths and back, on Windows and Unix |

* Each open document belongs to the project of its nearest `madrguard.toml`.
  Texts in the editor replace the files on disk (`Inputs::buffers`), as lint
  targets and as link targets.
* An analysis covers the whole project and starts 200 ms after the last
  change. Its findings are published for open documents, including empty lists
  that clear earlier findings. The list of files is cached until files are
  opened, saved or closed, or the editor reports a change on disk.
* A request for code actions first completes a pending analysis, so that edits
  match the current text.
* An invalid configuration is reported in the editor. The project is not
  checked until it is fixed.

## Web service adapter

`madrguard-server` offers the core over HTTP
([ADR 0020](decisions/0020-provide-web-service-as-separate-executable.md)). The
crate contains a library with the service and the program `madrguard-server`
that runs it. The API is specified in `crates/madrguard-server/openapi.yaml`,
and tests validate the responses against it. [Operating the web
service](web-service.md) describes what operators have to take care of.

| Module | Responsibility |
|---|---|
| `main` (program) | Arguments, reading the configuration file, exit code; the only file access |
| `config` | TOML text and environment variables, validation |
| `app` | Routes, limits, flow IDs, request log |
| `api` | The operations: request to `Workspace`, report to response |
| `auth` | Bearer tokens, scopes |
| `jwks` | Fetching and caching the issuer's keys |
| `problem` | Errors as problem details (RFC 9457) |

* A request is checked in this order: token and scope, number of requests in
  progress, size and structure of the body.
* Requests have the structure of `madrguard_core::input`, like those of the
  WebAssembly bindings. Requirements that a request leaves open become skipped
  checks. The current date is filled in if it is absent.
* External URLs are recorded as not checked, so that they appear as skipped
  checks too, whatever the configuration in the request says.
* Analyses run on threads for blocking work, limited by a semaphore. This
  includes parsing the body, because reading a configuration compiles its
  patterns. `config::Limits` of the core bounds what the configuration costs.
* Documents come from other systems. The core therefore limits the nesting of
  YAML and the text repeated by aliases, and converts positions in constant
  time even in very long lines.

## WebAssembly adapter

`madrguard-wasm` exposes the core to JavaScript and TypeScript
([ADR 0013](decisions/0013-provide-webassembly-bindings.md)). Values cross
the boundary as plain JavaScript objects converted with `serde-wasm-bindgen`;
TypeScript declarations are generated. The crate performs no file or network
access: callers pass documents and project knowledge in, and perform any link
checks themselves.

The binding logic lives in `api.rs` as ordinary Rust (configuration parsing,
`WorkspaceInput` to `Workspace`, resource outcomes to `ResourceResults`) and
is tested on the host with `cargo test`. `lib.rs` only converts values;
`wasm-bindgen-test` runs the exported functions in Node.js
(`wasm-pack test --node`).

| Function | Signature | Behavior |
|---|---|---|
| `checkDocument` | `(path: string, text: string, config?: Config) => Report` | `Linter::check_document`; project-dependent checks are skipped |
| `checkDocumentSarif` | `(path: string, text: string, config?: Config) => SarifLog` | As `checkDocument`, returned as SARIF 2.1.0 |
| `checkDocumentGitlab` | `(path: string, text: string, config?: Config) => GitlabIssue[]` | As `checkDocument`, returned as a GitLab Code Quality report |
| `parseDocument` | `(path: string, text: string, config?: Config) => ParsedAdr` | The normalized `Adr` for display (`output::AdrOutput`); no rules run |
| `requirements` | `(input: WorkspaceInput) => Requirements` | `Linter::requirements` |
| `checkWorkspace` | `(input: WorkspaceInput, resources?: ResourceResults) => Report` | `Linter::check_workspace`; without `resources`, external links are not judged |
| `checkWorkspaceSarif` | `(input: WorkspaceInput, resources?: ResourceResults) => SarifLog` | As `checkWorkspace`, returned as SARIF 2.1.0 |
| `checkWorkspaceGitlab` | `(input: WorkspaceInput, resources?: ResourceResults) => GitlabIssue[]` | As `checkWorkspace`, returned as a GitLab Code Quality report |
| `applyFixes` | `(text: string, fixes: Fix[]) => FixResult` | `apply_fixes` |
| `rules` | `() => RuleInfo[]` | Same structure as `madrguard rules --format json` |
| `version` | `() => string` | The madrguard version |

`Config` is TOML text or an object with the same structure; both are
validated like a configuration file. `WorkspaceInput` holds `config`,
`targets`, `supporting`, `files`, `directories`, `missing`, `listed` and
`today`, which map one-to-one to `Workspace` methods. Invalid input or
configuration throws. The [crate README](../crates/madrguard-wasm/README.md)
has usage examples, the Node.js example that answers requirements from disk,
and an in-browser demo page.

The demo page (`examples/web/index.html`) is a single static file without a
build step besides the WebAssembly package. It calls `parseDocument` for the
visual summary and `checkWorkspace` for the findings, with the ADR as the only
target and the current date as `today`, and connects both to the editor through
their spans, converted from UTF-8 byte offsets to UTF-16 indices. Files opened
with the button or by drag and drop are read in the browser and not uploaded.
The report can be exported as JSON, SARIF (`checkWorkspaceSarif`) or GitLab Code
Quality (`checkWorkspaceGitlab`).

## Reports and output

The `Report` is the boundary between analysis and presentation. All findings
the adapters show are derived from it; nothing in the core formats text for a
terminal. The content of an ADR, as opposed to findings about it, is exposed
separately as `output::AdrOutput`.

```mermaid
flowchart TB
    subgraph core["madrguard-core"]
        diag["Diagnostic"]
        skip["SkippedCheck"]
        fail["OperationalFailure"]
        report["Report"]
        envelope["output::ReportOutput<br/>schema_version, tool,<br/>summary from output::Counts,<br/>flattened Report"]
        sarif["output::sarif::SarifLog<br/>SARIF 2.1.0 mapping"]
        gitlab["output::gitlab::GitlabReport<br/>Code Quality mapping"]
        diag --> report
        skip --> report
        fail --> report
        report --> envelope
        report --> sarif
        report --> gitlab
    end

    subgraph cli["madrguard-cli renderers"]
        human["Human"]
        gh["GitHub Actions"]
        ef["errorformat"]
        json["JSON via serde_json"]
        sarifr["SARIF via serde_json"]
        gitlabr["GitLab via serde_json"]
    end

    subgraph wasm["madrguard-wasm"]
        jsobj["JavaScript object via<br/>serde-wasm-bindgen"]
    end

    report --> human
    report --> gh
    report --> ef
    envelope --> json
    envelope --> jsobj
    sarif --> sarifr
    sarif --> jsobj
    gitlab --> gitlabr
    gitlab --> jsobj
```

* **Report** contains diagnostics, skipped checks, operational failures and
  the number of documents checked, in deterministic order. Diagnostics carry
  rule ID and name, severity, message, location (path, span, start and end
  positions), related locations, explanation, help and an optional fix.
* **Operational failures** are inputs that could not be analyzed: a target in
  an unsupported or disabled format (from the engine) or an unreadable file
  (added by the CLI). They are neither passes nor violations.
* **`output::ReportOutput`** wraps a report with `schema_version`
  (`REPORT_SCHEMA_VERSION`, currently 1), tool name and version, and a
  summary (counts by severity, fixable, skipped, failures, fixes applied,
  `fail_on`). The CLI's JSON renderer and the WebAssembly functions serialize
  this same type, so `madrguard check --format json` and `checkWorkspace`
  share one schema. `output::rule_entries` likewise backs both
  `madrguard rules --format json` and `rules()`.
* **`output::sarif::SarifLog`** maps the same report to SARIF 2.1.0 for
  code scanning services and IDEs: all registered rules as descriptors,
  diagnostics as results, skipped checks and operational failures as tool
  notifications, the summary as run properties. It is an additional view,
  not a second model; the CLI (`--format sarif`) adds the project root's
  `file:` URI, and `checkDocumentSarif`/`checkWorkspaceSarif` return it
  without one ([ADR 0014](decisions/0014-provide-sarif-output.md)).
* **`output::gitlab::GitlabReport`** maps the diagnostics to a GitLab Code
  Quality report with fingerprints that do not depend on positions. The
  format has no place for skipped checks and operational failures; the CLI
  (`--format gitlab`) prints the latter to stderr. The CLI passes the project
  root's path within the Git repository, because GitLab needs
  repository-relative paths; `checkDocumentGitlab`/`checkWorkspaceGitlab`
  use project-relative ones
  ([ADR 0017](decisions/0017-provide-gitlab-code-quality-output.md)).
* **`output::AdrOutput`** wraps the normalized `Adr` of one document with the
  `complete` flag and the index of the chosen option among the considered
  options. `parseDocument` returns it; no rules run, and it is not part of
  the report schema.
* The human, GitHub Actions and errorformat renderers read the `Report`
  directly (the human renderer also uses `Counts` for its summary). They are
  pure functions from report to string. The human and errorformat renderers
  escape control characters and commands of GitHub Actions in paths and texts with `madrguard_fs::display`;
  the other formats have an escaping of their own.

## Extension points

### Input formats

YADR was added as the second format this way, without changes to
format-independent rules
([ADR 0012](decisions/0012-support-yadr-as-opt-in-format.md), which
supersedes [ADR 0006](decisions/0006-support-madr-and-future-yadr.md)). A new
format needs coordinated additions to:

* `InputFormat`: a variant, its identifier and its extensions, which drive
  detection;
* `FormatSyntax`: a variant holding the format's syntax, with an accessor on
  `ParsedDocument` and `DocumentContext`;
* a parser module that builds the syntax and normalizes it into `Adr`,
  setting `complete` honestly, and a branch in `formats::parse`;
* `DocumentContext::links` and `start_span`, if the format has links or a
  different body start;
* format-specific rules (`Formats::Only`), and a review of `ALL_FORMATS`
  rules;
* configuration (`files.formats`) and the `UnsupportedFormat` messages;
* tests, the rule reference, and adapter behavior such as the CLI's file
  discovery.

### Rules

Follow [Adding a rule](../CONTRIBUTING.md#adding-a-rule):

1. Pick an unused ID in the category range and a kebab-case name; never reuse
   either.
2. Create the rule file with a `pub(crate) const RULE: Rule`, its metadata
   and formats (`Formats::Any` reading `ctx.adr()`, or `MADR_ONLY` /
   `YADR_ONLY` reading the syntax).
3. Declare requirements in `needs` if the rule depends on files, documents,
   listings or URLs, and report unknown facts with `sink.skip(...)`. A rule
   that can skip also calls `sink.performed()` for the parts it judged. A rule
   about elements that may be absent calls `sink.not_applicable()` without them
   ([Nothing to judge](#nothing-to-judge)).
4. Declare the module and add one line to `REGISTRY`.
5. Write tests: valid and invalid examples with positions, boundary cases, and
   the entry in `engine/nothing_to_judge.rs`.
6. Regenerate `docs/rules/README.md` (a test fails if it is outdated) and add
   a CHANGELOG entry.

The engine does not change.

### Integrations

The following are possible extensions, not implemented features. They can
build on `Report`, the span model and the two-phase lifecycle:

* **Editor extensions** that start `madrguard lsp`, and further protocol
  features such as hover texts from the rule documentation.
* **Browser applications**: already possible with `madrguard-wasm`, as the
  demo page shows; richer applications supply their own file inventories.
* **Repository-wide analysis and supersession graphs**: workspace rules
  already see all parsed documents, and `Adr::references` records links to
  other documents.
