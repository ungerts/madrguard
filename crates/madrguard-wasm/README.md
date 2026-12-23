# madrguard-wasm

WebAssembly bindings for [madrguard](../../README.md), a linter for
Architectural Decision Records. The same engine as the CLI runs in browsers,
Node.js and editors; documents, configuration and project knowledge are
passed in memory. The bindings perform no file or network access.

Nothing is published to npm yet. CI builds two packages as workflow
artifacts (`madrguard-wasm-web`, `madrguard-wasm-nodejs`); build them locally
with [wasm-pack](https://rustwasm.github.io/wasm-pack/):

```shell
wasm-pack build crates/madrguard-wasm --release --target web    --out-dir ../../target/wasm-pkg/web
wasm-pack build crates/madrguard-wasm --release --target nodejs --out-dir ../../target/wasm-pkg/nodejs
```

TypeScript declarations are included.

## Checking one document

```js
import init, { checkDocument } from "./madrguard_wasm.js"; // --target web
await init();

const report = checkDocument("docs/decisions/0001-use-postgresql.md", text);
for (const d of report.diagnostics) {
  console.log(`${d.location.start?.line}: ${d.rule_id} ${d.message}`);
}
```

Checks that need knowledge of the project (local link targets, directory
organization) are reported in `report.skipped`.

## Configuration

Every function that takes a configuration accepts the text of a
`madrguard.toml` (the default form) or an object with the same structure:

```js
checkDocument(path, text, '[lint]\nignore = ["MG401"]\n');
checkDocument(path, text, { lint: { ignore: ["MG401"] } });
```

Both are validated like a configuration file; errors are thrown.

## Checking a project

Pass the documents to check, ask what the engine needs, answer, and check:

```js
const input = { config, targets: [{ path, text }] };
const needed = requirements(input);
// needed.paths: does each path exist? -> input.files / input.missing
// needed.documents: contents of linked documents -> input.supporting
// needed.directories: complete listings -> input.files, input.directories, input.listed
// needed.urls: external links; check them if you like -> resources
const report = checkWorkspace(input, resources);
```

The engine has no clock: set `input.today` (`"YYYY-MM-DD"`) to have due
reviews (MG207) reported. `checkDocument` does not know the date and skips
that check.

Unanswered questions become skipped checks, never violations. Without
`resources`, external links are not judged at all. With it, `resources`
holds outcomes of link checks you performed yourself, keyed by URL; URLs
without an outcome are reported as skipped:

```js
{ "https://example.com/gone": { outcome: "invalid", reason: "HTTP 404" } }
```

Other outcomes: `valid`, `unreachable` (`reason`), `rate-limited`,
`permission-denied` (`status`), `timeout`, `not-checked` (`reason`). Only
`invalid` produces a diagnostic.

[`examples/node/check.cjs`](examples/node/check.cjs) answers the questions
from the file system.

## Results

`checkDocument` and `checkWorkspace` return the same structure as
`madrguard check --format json` (`schema_version`, `tool`, `summary`,
`diagnostics`, `skipped`, `failures`, `documents_checked`). `rules()`
returns the same structure as `madrguard rules --format json`; `version()`
returns the madrguard version.

`checkDocumentSarif` and `checkWorkspaceSarif` take the same arguments and
return the report as a SARIF 2.1.0 log, like `madrguard check --format
sarif`. Artifact URIs are relative to `%SRCROOT%` (the project root); unlike
the CLI, the log does not declare its absolute location.
The Node.js example writes one with `--sarif out.sarif`.

`checkDocumentGitlab` and `checkWorkspaceGitlab` return the diagnostics as a
GitLab Code Quality report, like `madrguard check --format gitlab`: an array of
issues with `description`, `check_name`, `fingerprint`, `severity` and
`location`. Paths are relative to the project root; unlike the CLI, the
bindings do not know where the project lies in the repository. The format has
no place for `skipped` and `failures`; read them from the regular report.
The Node.js example writes one with `--gitlab out.json`.

Positions: `span` holds byte offsets into the UTF-8 encoding of the text;
`start`/`end` hold 1-based lines and 1-based columns counted in Unicode
scalar values. JavaScript strings index UTF-16 code units, so convert before
using them as string offsets.

## Reading an ADR

`parseDocument(path, text, config)` returns the content of one ADR without
running rules, in the same shape for Markdown (MADR) and YAML (YADR):

```js
const { complete, chosen_option, adr } = parseDocument(path, text, config);
adr.title?.value;                           // "Use PostgreSQL"
adr.considered_options?.options[0].arguments; // [{ kind: "positive", text }, ...]
```

`chosen_option` is the index of the chosen option in
`adr.considered_options.options`, or `null`. Pros and cons are attached to
their option; options discussed without being listed are in
`adr.unlisted_options`. Each text comes with the `span` it was read from.
Texts of Markdown ADRs are plain text, those of YAML ADRs are Markdown as
written: escape them before inserting them into a page. The function throws
for file types that are unsupported or not enabled in `files.formats`.

## Fixes

```js
const fixes = report.diagnostics.flatMap((d) => (d.fix ? [d.fix] : []));
const { text: fixed, applied, skipped } = applyFixes(text, fixes);
```

Overlapping fixes are skipped; check the fixed text again to get them.

## Demo page

![The madrguard playground: the ADR source with marked findings on the left, the decision and its options as a tree on the right](../../docs/images/playground.png)

[`examples/web/index.html`](examples/web/index.html) is an in-browser
playground: edit an ADR and see it beside the source as a decision tree (the
decision, connected to the options with their pros and cons, the chosen path
emphasized in the color of the status), followed by context and drivers. Findings are
marked where they occur and listed in a second tab, where you can apply fixes
and download or copy the report as JSON, SARIF or GitLab Code Quality. Click an element of the summary to select
its source. Open your own ADR (optionally with a `madrguard.toml`) with the
button or by dropping it on the page, and download the edited text; files are
read in the browser and not uploaded. Colors and type follow
<https://adr.github.io/adr-templates/>, in light and dark mode; the page loads
nothing from other sites. Build the package next to it and serve the folder over HTTP:

```shell
wasm-pack build crates/madrguard-wasm --release --target web --out-dir examples/web/pkg
python -m http.server --directory crates/madrguard-wasm/examples/web 8000
```

## Tests

```shell
cargo test -p madrguard-wasm                 # binding logic on the host
wasm-pack test --node crates/madrguard-wasm  # exported functions in Node.js
```

On Windows, `wasm-pack test` fails when the current path contains `\u`
(such as `C:\Users\…`) because of a wasm-bindgen test runner bug; run it
from another path (for example a `subst` drive) or on Linux.
