# madrguard

[![CI](https://github.com/ungerts/madrguard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/ungerts/madrguard/actions/workflows/ci.yml?query=branch%3Amain)

A fast, extensible linter for Architectural Decision Records (ADRs).

madrguard validates [Markdown Architectural Decision Records (MADR)](https://adr.github.io/madr/):
document structure, YAML front matter, local and external links, Markdown
style, and the organization of ADR directories. It also validates
[YAML ADRs (YADR)](https://github.com/adr/yadr) against the YADR schema
(opt-in, see [YADR](#yadr-yaml-adrs)). It is a single native binary
for Windows, Linux and macOS, and its analysis engine is a pure Rust library
that also runs as WebAssembly in browsers and Node.js
([madrguard-wasm](crates/madrguard-wasm/README.md)).

madrguard is inspired by [madrlint](https://github.com/adr/madrlint) and
covers its documented rules, with its own implementation, rule IDs and CLI
(see [migration from madrlint](docs/madrlint-migration.md)).

**Status: early development (0.x).** The command line is usable, and
[Stability of the command line](docs/cli-stability.md) says what scripts can rely
on. New rules can report more findings after an update. Commit your ADRs before
you run `check --fix`. The web service and the Rust API of `madrguard-core` are
experimental and can change in any release.

![The madrguard playground: the ADR source with marked findings on the left, the decision and its options as a tree on the right](docs/images/playground.png)

The [playground](#playground) runs the linter in the browser.

## Installation

Prebuilt binaries for Linux (x86_64), Windows (x86_64) and macOS (Apple
silicon and Intel) are attached to each
[GitHub release](https://github.com/ungerts/madrguard/releases), together with
a `SHA256SUMS` file. A release can lack archives for macOS; see
[Platforms](#platforms). Unpack the archive and put `madrguard` on your `PATH`. The
archives named `madrguard-server-…` contain the [web service](#web-service),
which checking files does not need.

Or build it from a clone of this repository:

```shell
cargo install --locked --path crates/madrguard-cli
```

This installs the `madrguard` binary. Rust 1.88 or newer is required.

### Container image

A container image for `linux/amd64` and `linux/arm64` is published to the
GitHub Container Registry with each release. Mount the repository at `/work`:

```shell
docker run --rm -v "$PWD:/work" ghcr.io/ungerts/madrguard:0.5.1 check docs/decisions
```

Without arguments the image runs `check .`. It contains only the static
binary, root certificates for `--check-links` and [license texts](#license), and
runs as a non-root user, so use `--fix` only on a mount the user `65532` may write
to.

### Platforms

Linux and Windows are fully supported: if a test or the build of a program fails
there, neither programs nor container images are published. macOS is supported on
a best-effort basis: the same tests run there, but a failure does not hold back a
release, and errors that only occur on macOS may be corrected later. If a macOS
build fails or is not finished in time, the release appears without its archives,
and the release notes name them; they can be added later. The notes also say if the
tests on macOS have not passed.

"Tested" means that the test suite runs on this system and that the published
program itself is started before it is published. "Only built" means that no
check starts it.

| Published | Platform | Verification |
|---|---|---|
| Programs | Linux x86_64 | Tested |
| Programs | Windows x86_64 | Tested |
| Programs | macOS, Apple silicon | Tested, best effort |
| Programs | macOS, Intel | Only built, best effort |
| Container images | `linux/amd64` | Image started before publishing; the test suite does not run in it |
| Container images | `linux/arm64` | Only built |

These gaps are known:

* The Intel programs for macOS and the `linux/arm64` images are never started
  before they are published.
* The images contain programs built for musl, but the test suite runs on Linux
  with glibc.
* Rust 1.88, the oldest supported version, is only checked to compile, on Linux.
* The [WebAssembly packages](crates/madrguard-wasm/README.md), which are not
  published yet, are tested in Node.js. The package for browsers is only built.
* Other platforms, such as Linux on ARM without a container, are not checked.

## Usage

```shell
# Check all ADRs in a directory (recursively)
madrguard check docs/decisions

# Check a single file
madrguard check docs/decisions/0001-use-rust.md

# Machine-readable output
madrguard check docs/decisions --format json --output report.json
madrguard check docs/decisions --format github-actions
madrguard check docs/decisions --format errorformat
madrguard check docs/decisions --format sarif --output madrguard.sarif
madrguard check docs/decisions --format gitlab --output gl-code-quality-report.json

# Select or ignore rules by ID, ID prefix or name
madrguard check docs/decisions --select MG1,MG2 --ignore section-order

# Fail only on errors, not on warnings
madrguard check docs/decisions --fail-on error

# Apply safe automatic fixes (list markers, trailing whitespace)
madrguard check docs/decisions --fix

# Validate external links over the network (opt-in)
madrguard check docs/decisions --check-links

# Leave them out for one run, even if madrguard.toml enables them
madrguard check docs/decisions --no-check-links

# Check content from stdin; checks that need its path are skipped
cat draft.md | madrguard check -

# Check content from stdin under a logical file name
cat draft.md | madrguard check - --stdin-filename docs/decisions/0012-draft.md

# The same from any directory: with --root, the name refers to that root
cat draft.md | madrguard check - --root ~/shop --stdin-filename docs/decisions/0012-draft.md

# Show on stderr which root, configuration and number of rules a run uses
madrguard check docs/decisions --verbose

# Discover rules: all, or by ID, ID prefix or name
madrguard rules
madrguard rules MG3 missing-title
madrguard explain MG108
```

Example output:

```text
docs/decisions/0004-use-rest.md:16:1: warning[MG108] the chosen option `REST` has no justification
   |
16 | Chosen option: "REST".
   | ^^^^^^^^^^^^^^^^^^^^^^
   = note: Justifications are recognized by rationale keywords such as `because`; this is a heuristic, not a judgement of the reason.
   = help: add the reason to the statement: `Chosen option: "<option>", because <justification>`
   = rule: missing-justification (MG108)

Found 1 problem (0 errors, 1 warning, 0 info) in 4 documents checked.
```

If a result is surprising, `--verbose` shows what the run used, on stderr for
every output format and before any ADR is read:

```text
Project root: `/work/shop`
Configuration: `/work/shop/madrguard.toml`
Active rules: 40
External links: not checked
```

Without a configuration file, the second line says `built-in defaults`. A rule is
active if it is selected and not ignored. The number therefore includes rules that
find nothing to check, such as YADR rules in a project without YADR documents and
MG305 while link checks are off. `--verbose` cannot be combined with `--quiet`. The
wording of these lines is [not stable](docs/cli-stability.md).

`--output` replaces an existing file only with `--force`, and never a checked
ADR or the active configuration. A target that cannot be used is rejected
before fixes are applied and links are checked. Shell redirects such as
`> report.json` are not protected: the shell empties the file before madrguard
starts.

`--output -` writes to stdout, like omitting the option, and cannot be combined
with `--force`. For a file named `-`, pass `--output ./-`.

The report is written to a temporary file next to its target first, so that the
target contains a complete report or stays as it was. If writing fails, the run
ends with exit code 2. A few cases differ from writing the file directly:

* The new file replaces the old one: other hard links keep the old report, and
  access control lists and other attributes are not carried over. On Unix,
  permissions are kept, and so are owner and group where the system permits it.
  Symbolic links stay, and the file they point to is replaced.
* On Windows, a report that another program has open usually cannot be replaced.
  Close it and run madrguard again.
* If only the existing file can be written, for example in a directory without
  permission for new files or a file mounted into a container, it is overwritten
  in place. After an error, the old content is restored if possible.
* If the process is killed, a file named `.madrguard-<16 hexadecimal digits>.tmp`
  can remain. It can be deleted.

### Fixing files

`--fix` writes the fixed ADR to a temporary file in the same directory first,
which then takes the place of the original. An ADR therefore has its complete old
or its complete new content, also if the disk is full or the run is interrupted.
ADRs without fixes are not written.

If an ADR cannot be fixed safely, it stays as it is. The other ADRs are fixed
nevertheless, the report is written as usual, and the run ends with exit code 2,
also if `--fail-on` ignores the findings. A message on stderr names every ADR
that was changed or could not be fixed:

```text
error: 1 file could not be fixed; 3 fixes were already applied:
  fixed: `/work/adr/0001-use-rust.md` (2 fixes)
  fixed: `/work/adr/0003-use-git.md` (1 fix)
  not fixed: `/work/adr/0002-use-x.md`: Permission denied (os error 13); the existing file is unchanged
```

* `partly fixed` means that an ADR was changed first, but could not be written
  when it was fixed again; its earlier fixes stay. Fixes that overlap need
  several rounds. An ADR that could not be written is not tried again in the
  same run.
* `not analyzed` names inputs that could not be read, so nobody knows whether they
  need fixes.
* The list also appears if the run fails after changing ADRs for another reason,
  for example because the report cannot be written. It is never shortened. A file
  that is checked through several paths is named once.

Details and limits:

* An ADR that was changed, deleted or replaced by something else since it was
  analyzed is not written. The last comparison takes place immediately before
  the replacement; only a change in the short moment between the two is lost.
* Symbolic links stay, and the file they point to is fixed, also outside the
  project.
* An ADR with several hard links is refused, because replacing it would separate
  it from the other names. Some file systems do not report hard links; there, the
  other names keep the old content.
* Read-only ADRs are refused, and so are ADRs in a directory that does not permit
  new files and files mounted individually into a container.
* On Windows, an ADR that another program has open usually cannot be replaced.
  Close it there and run madrguard again.
* On Unix, permissions are kept, and so are owner and group where the system
  permits it. Access control lists, extended attributes and, on Windows,
  attributes such as "hidden" and alternate data streams are not carried over; on
  Windows, the ADR gets the permissions that its directory passes on.
* After an interruption, for example with Ctrl+C, some ADRs can be fixed and
  others not; run madrguard again. A file named
  `.madrguard-<16 hexadecimal digits>.tmp` can remain. It is not checked and can
  be deleted.

### Editors

`madrguard lsp` is a language server. Editors with support for the Language
Server Protocol show findings while you type and offer the automatic fixes,
one by one or all at once (`source.fixAll.madrguard`, for example on save).

Neovim (0.11 or later), in `init.lua`:

```lua
vim.lsp.config("madrguard", {
  cmd = { "madrguard", "lsp" },
  filetypes = { "markdown", "yaml" },
  root_markers = { "madrguard.toml", ".git" },
})
vim.lsp.enable("madrguard")
```

Helix, in `languages.toml` (`language-servers` replaces the default list, so
name the other servers you use for Markdown as well):

```toml
[language-server.madrguard]
command = "madrguard"
args = ["lsp"]

[[language]]
name = "markdown"
language-servers = ["marksman", "madrguard"]
```

The server uses the nearest `madrguard.toml`, like `check`. Without one, it
checks only numbered files such as `0001-use-rust.md`, so that other Markdown
files are left alone. It never checks external links, even with
`links.network = true`. If the editor cannot watch files, restart the server
after changing `madrguard.toml`.

### Web service

`madrguard-server` offers the analysis over HTTP. It is a program of its own
with its own release archives and container image; the CLI contains no server.
To build it from a clone, run
`cargo install --locked --path crates/madrguard-server`. It listens on
`127.0.0.1:8080` unless configured otherwise:

```shell
madrguard-server
curl -s http://127.0.0.1:8080/lint-reports -H "Content-Type: application/json" \
  -d '{"targets":[{"path":"docs/decisions/0001-use-x.md","text":"# Use X\n"}]}'
```

| Request | Result |
|---|---|
| `POST /lint-reports` | Report on one or more documents, shaped like `--format json`, or SARIF with `Accept: application/sarif+json` |
| `POST /parsed-documents` | Content of an ADR: title, status, options, outcome, ... |
| `POST /fixed-documents` | Text with fixes from a report applied |
| `GET /rules`, `GET /rules/{rule_id}` | The rules |
| `GET /openapi.yaml` | The [specification](crates/madrguard-server/openapi.yaml) (OpenAPI 3.1) |
| `GET /health/live`, `GET /health/ready` | Health checks |

The service stores nothing, reads no project files and never opens external
links. To accept requests from other machines, configure the issuer of the
JWTs that callers send as bearer tokens:

```toml
# server.toml
[server]
listen = "0.0.0.0:8080"

[auth]
issuer = "https://idp.example.com/realms/main"
audience = "madrguard"
```

```shell
madrguard-server --config server.toml
docker run --rm -p 8080:8080 -v "$PWD/server.toml:/work/server.toml:ro" \
  ghcr.io/ungerts/madrguard-server:latest --config server.toml
```

The [configuration reference](docs/configuration.md#web-service) describes all
settings, the scopes that tokens need, and how keys are cached. The service
does not speak TLS and does not limit the rate of requests; read
[Operating the web service](docs/web-service.md) before you offer it to others.

### Playground

The playground shows one ADR beside its source as a decision tree, marks
findings while you type and applies fixes. It runs entirely in the browser;
files are not uploaded. It is not hosted yet. To run it locally, install
[wasm-pack](https://github.com/drager/wasm-pack) and use a clone of this
repository:

```shell
wasm-pack build crates/madrguard-wasm --release --target web --out-dir examples/web/pkg
python -m http.server --directory crates/madrguard-wasm/examples/web 8000
```

Then open <http://localhost:8000/>. See the
[WebAssembly README](crates/madrguard-wasm/README.md#demo-page) for details.

### Exit codes

| Code | Meaning |
|---|---|
| `0` | No findings at or above the failure threshold (`--fail-on`, default `warning`) |
| `1` | Findings at or above the failure threshold |
| `2` | Invalid invocation, paths of different projects, invalid configuration, no active rule (all selected rules are ignored), no ADR file to check (unless `--allow-empty`), an input that could not be analyzed (unreadable file, unsupported format), every applicable check was skipped, or a fix or the report could not be written |

A check is skipped if facts it needs are unknown, for example the complete
directory listing when a single file is checked. If other checks were performed,
the exit code depends on their findings, and the summary names the number of
skipped checks. If none was performed, nothing was judged, so the run fails; the
same applies to `--select MG305` without `--check-links` if there are external
links to check. [Result of a run](docs/configuration.md#result-of-a-run) lists
every case.

Malformed ADR content (broken YAML, missing sections) is reported as
findings, not as an operational error.

### What is checked

| Range | Category | Examples |
|---|---|---|
| MG1xx | Structure | missing title/context/options/outcome, empty sections, chosen option and justification, heading levels, nesting, order; YADR syntax, unknown keys, value types and required elements |
| MG2xx | Metadata | YAML syntax, duplicate keys, trailing whitespace, line length, empty values, value types, due reviews, project-specific fields |
| MG3xx | Links | missing relative and root-relative targets, anchors (also across documents), non-portable paths, external links (opt-in) |
| MG4xx | Style | list marker convention, trailing whitespace |
| MG5xx | Organization | file names, duplicate numbers, numbering start and gaps, unexpected files |
| MG6xx | Semantics | chosen option not among the considered options, YADR pros and cons for unknown options |

The full list with examples is in the [rule reference](docs/rules/README.md),
generated from the rule registry (`madrguard rules --format markdown`).

## Configuration

madrguard reads `madrguard.toml` from the checked path or its nearest parent
directory, but does not look beyond the root of the Git repository that
contains the checked path. All paths of a run must
[belong to the same project](docs/configuration.md). All settings are optional:

```toml
[lint]
profile = "madr-4"          # the only profile currently supported
select = ["MG"]             # IDs, prefixes (MG3) or names (missing-title)
ignore = []
fail_on = "warning"         # error | warning | info

[severity]
MG113 = "info"              # override per rule (ID or name)

[files]                     # which files a directory check lints
formats = ["madr"]          # add "yadr" to lint YAML ADRs
include = ["docs/decisions/**/*.md"]
exclude = ["**/template.md"]

[links]
network = false             # true: same as --check-links
timeout_seconds = 10
max_concurrent = 8
max_redirects = 5
max_retries = 1
allow_private_hosts = false
exclude = ["https://internal.example.com/"]

[organization]
number_width = 4
start_numbers = [0, 1]
require_contiguous_numbers = true
ignore = ["README.md", "readme.md", "index.md", "template.md", "adr-template.md", ".*"]

[style]
list_marker = "*"           # "*", "-", "+" or "consistent"

[metadata]
max_line_length = 80
```

Precedence: built-in defaults, then `madrguard.toml`, then command-line
options. Unknown keys, unknown rules and invalid values are errors. Details:
[docs/configuration.md](docs/configuration.md).

The project root (used for `/`-links and paths in output) is the directory of
the configuration file, otherwise the nearest Git repository root, otherwise
the current directory; override it with `--root`.

### YADR (YAML ADRs)

YAML files are only treated as ADRs when YADR is enabled, so that other YAML
files are never mistaken for ADRs:

```toml
[files]
formats = ["madr", "yadr"]
include = ["docs/decisions/**/*.md", "docs/decisions/**/*.yaml"]
```

YADR documents (`.yaml`, `.yml`) are checked by the format-independent rules
(title, context, options, outcome, chosen option, justification, numbering)
and by YADR-specific rules derived from the YADR 0.1.0 schema: YAML syntax and
duplicate keys (MG114), unknown keys (MG115), value types (MG116),
schema-required elements (MG117) and pros and cons for unknown options
(MG602). MG206 checks the madrguard extensions `review-date` and `last-reviewed`
(see [Review dates](#review-dates)). Option IDs are the anchors of `considered-options`, and
`chosen-option.link` is resolved through its alias (`link: *postgresql`).
String values are read as Markdown, so their links and images are checked by
the link rules (MG301–MG305) like links in MADR documents.

### Review dates

Add `review-date` to the front matter (or to the YADR `metadata`) to be
reminded of a decision that should be reconsidered:

```yaml
---
status: accepted
date: 2026-01-15
review-date: 2027-01-15
---
```

From that day on, `review-due` (MG207) reports the decision. After the review:

* **The decision still holds:** record the review with
  `last-reviewed: 2027-01-20` and keep `review-date`. A review on or after the
  review date completes it.
* **It should be reviewed again later:** also move `review-date` to the next
  date.
* **It no longer holds:** set the status to `rejected`, `deprecated` or
  `superseded by ...`; such decisions are not reported.

The finding is an `info`, so it does not fail a run by default; raise it with
`MG207 = "warning"` in `[severity]`. A scheduled CI job finds due reviews
without a commit:

```shell
madrguard check docs/decisions --select MG207 --fail-on info
```

The current date is the UTC date of the system clock; `--today YYYY-MM-DD`
overrides it, for example to list the reviews due by the end of a quarter.
`review-date` and `last-reviewed` are madrguard extensions, not part of MADR or
the YADR schema. Both must be dates in the form `YYYY-MM-DD`; otherwise,
`metadata-value-type` (MG206) reports a warning in both formats, because the review
would never be announced. In YADR documents, MG116 reports lists and mappings
instead. `date` must have this form only in MADR documents; in YADR
documents, it is any text, as in the YADR schema.

### Project-specific metadata

Declare the metadata your project needs in `madrguard.toml`:

```toml
[[metadata.fields]]
name = "team"
required = true
values = ["platform", "payments"]

[[metadata.fields]]
name = "ticket"
pattern = "[A-Z]+-[0-9]+"
required_when = { status = ["accepted"] }
```

MG208 reports required fields that are missing, MG209 values that break a
policy. Fields can be required depending on the status and the path of the
ADR, and types can be checked as well; see
[docs/configuration.md](docs/configuration.md#metadatafields).

## Continuous integration

GitHub Actions, with annotations on pull requests:

```yaml
name: ADRs
on: [push, pull_request]
jobs:
  madrguard:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - name: Install madrguard
        run: cargo install --locked --git https://github.com/ungerts/madrguard madrguard-cli
      - name: Lint ADRs
        run: madrguard check docs/decisions --format github-actions
```

Paths in the annotations are relative to the root of the Git repository that
contains the project, so `working-directory` does not matter. This also applies if
`actions/checkout` puts the repository into a subdirectory (`path`): that directory
is not part of the paths. Without a Git repository, paths are relative to the
current directory.

To show findings as code scanning alerts instead, upload a SARIF 2.1.0 log:

```yaml
      - name: Lint ADRs
        run: madrguard check docs/decisions --format sarif --output madrguard.sarif
      - name: Upload results
        if: always()
        uses: github/codeql-action/upload-sarif@v4
        with:
          sarif_file: madrguard.sarif
```

The job needs the `security-events: write` permission. Artifact paths in
the log are relative to the project root (`%SRCROOT%`), so the project root
should be the repository root, which it is unless `madrguard.toml` lives in
a subdirectory. Skipped checks and inputs that could not be analyzed appear
as tool notifications, not as alerts.

### GitLab CI

`--format gitlab` writes a
[Code Quality report](https://docs.gitlab.com/ci/testing/code_quality/), which
GitLab shows in the merge request:

```yaml
madrguard:
  image: rust:1
  script:
    - cargo install --locked --git https://github.com/ungerts/madrguard madrguard-cli
    - madrguard check docs/decisions --format gitlab --output gl-code-quality-report.json
  artifacts:
    reports:
      codequality: gl-code-quality-report.json
  rules:
    - if: $CI_PIPELINE_SOURCE == "merge_request_event"
    - if: $CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH
```

GitLab uploads the report even if the job fails, so the
[exit code](#exit-codes) remains the quality gate: findings at or above
`--fail-on` fail the job and are still shown. Add `allow_failure: true` to
only show them. The job also runs on the default branch because GitLab
compares the merge request with the report of the target branch.

* The merge request widget is available in all GitLab tiers; findings in the
  changes view require Ultimate.
* Errors are reported as `major`, warnings as `minor` and infos as `info`.
* Paths are relative to the Git repository, also if `madrguard.toml` lives in
  a subdirectory.
* Skipped checks are not part of the report. Inputs that could not be analyzed
  are printed to stderr, and the job fails with exit code 2, as it does if every
  applicable check was skipped.
* Prefer `--output` to a shell redirect: Windows PowerShell may add a byte
  order mark, which GitLab rejects.
* The container image `ghcr.io/ungerts/madrguard` contains no shell and
  therefore cannot be used as the job's `image`.

Use this format rather than SARIF in GitLab: GitLab imports SARIF as a
security report, and only if the job succeeds.

### Shared configuration

To use one central configuration in several repositories, check it out next to
the ADRs and pass it with `--config`:

```yaml
      - uses: actions/checkout@v4
        with:
          repository: my-org/adr-standards
          ref: v1               # a tag or commit keeps runs reproducible
          path: .adr-standards
      - name: Lint ADRs
        run: >
          madrguard check docs/decisions
          --config .adr-standards/madrguard.toml
          --root .
          --format github-actions
```

Pass `--root` as well: otherwise the directory of the configuration file
becomes the project root, and `include`/`exclude` globs, `/`-links and paths
in the output no longer refer to the repository. `--config` accepts local
files only, not URLs. The file replaces the repository's own `madrguard.toml`;
the two are not merged. Use command-line options such as `--ignore` for
deviations in a single repository.

### Other systems

Other systems can consume `--format json`, `--format sarif` or
`--format errorformat`. Network link checking is opt-in so that CI runs are
deterministic; enable it in a separate, scheduled job if desired.

### Updates

[Stability of the command line](docs/cli-stability.md) says which commands,
formats and exit codes scripts can rely on. New rules can make a run fail that
passed before; to avoid that, list the rules by complete ID or name in
[`select`](docs/cli-stability.md#new-rules-and-your-ci).

## Design

* [Architecture](docs/architecture.md)
* [Architectural decisions](docs/decisions/) (linted with madrguard itself)
* [Contributing and adding rules](CONTRIBUTING.md)

The engine (`madrguard-core`) performs no I/O. It accepts in-memory documents,
tells the caller which facts it needs (file existence, directory listings,
URLs), and returns a structured report. The CLI (`madrguard-cli`) and the
language server (`madrguard-lsp`) supply those facts from disk through
`madrguard-fs`; the CLI also uses the network, if enabled. The web service
(`madrguard-server`) takes them from the request.

## Status and limitations

* Supported: MADR 4 in Markdown (`.md`, `.markdown`); YADR 0.1.0 (`.yaml`,
  `.yml`) when enabled in `files.formats`.
* WebAssembly bindings are built as CI artifacts, not yet published to npm.
* The language server offers findings and fixes, but no hover, completion or
  navigation. There is no ready-made editor extension yet.
* The web service accepts tokens of one issuer and has no rate limiting of its
  own.
* The playground checks one ADR at a time, so rules about other files (such as
  link targets and duplicate numbers) are skipped or do not apply there.
* The justification check (MG108) is a keyword heuristic.
* Network link checking does not use HTTP proxies yet.
* See [CHANGELOG.md](CHANGELOG.md) and the
  [madrlint migration guide](docs/madrlint-migration.md) for details.

## License

Licensed under the [MIT license](LICENSE).

The programs contain software of others. Its license texts are in
`THIRD-PARTY-LICENSES.txt`, next to the program in each release archive and in
`/licenses` in the container images. To copy them from an image, which has no shell:

```shell
docker create --name madrguard-licenses ghcr.io/ungerts/madrguard:latest
docker cp madrguard-licenses:/licenses .
docker rm madrguard-licenses
```
