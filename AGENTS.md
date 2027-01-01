# Instructions for coding agents

madrguard is a Rust (edition 2024) Cargo workspace: a linter for Architectural
Decision Records.

## Layout

* `crates/madrguard-core`: analysis engine. **No I/O**: no `std::fs`,
  `std::net`, clock, printing, process exit, async runtimes, or terminal/HTTP
  crates. Must compile for `wasm32-unknown-unknown`, which does not detect
  forbidden I/O.
* `crates/madrguard-fs`: project and file discovery on disk, shared by the CLI
  and the language server; no printing, no network.
* `crates/madrguard-cli`: the `madrguard` binary; rendering, network, output.
  Write files only through `staged::Staged`; only `output` has exceptions, listed
  under "Writing the report file" in `docs/architecture.md`.
* `crates/madrguard-lsp`: language server, started by `madrguard lsp`; no
  network, and stdout belongs to the protocol (log to stderr).
* `crates/madrguard-server`: web service and its program `madrguard-server`,
  independent of the CLI. Only `src/main.rs` reads a file, the configuration;
  the only outgoing requests fetch the token issuer's keys.
  Change `openapi.yaml` first; tests validate responses against it.
* `crates/madrguard-wasm`: `wasm-bindgen` bindings over the core; no I/O,
  plain JavaScript values in and out, reports in the CLI's JSON shape
  (`madrguard_core::output`). Logic in `api.rs`, tested on the host.
* `docs/decisions`: MADRs about this project; `docs/rules/README.md` is
  generated.

## Rules of thumb

* Adding a rule: follow `CONTRIBUTING.md`; the engine must not change.
* Rule IDs and names are stable; never reuse or renumber them. Rename or retire a
  rule only as described in "Renaming or retiring a rule" in `CONTRIBUTING.md`.
* Change or remove commands, options, exit codes, TOML keys, defaults or
  machine-readable output only as `docs/cli-stability.md` permits.
* Rules are pure and deterministic; report unknown facts as skipped checks,
  not as violations. A rule that can skip also records what it judged
  (`sink.performed()`). A rule about elements that may be absent, such as a date,
  records `sink.not_applicable()` without them; a rule about the whole document
  does not. `check` fails if every applicable check was skipped.
* A document's path can be unknown. Judge its name or location only through
  `known_path()`; `path()` may be a mere label for reports.
* Format-independent rules read `ctx.adr()`; Markdown-specific rules read
  `ctx.markdown()` and use `MADR_ONLY`; YADR-specific rules read
  `ctx.yadr()` and use `YADR_ONLY`.
* Register a new metadata field in `KNOWN_FIELDS`
  (`crates/madrguard-core/src/formats/metadata.rs`). Tests then name the other
  places, except `README.md` and the descriptions of MG115 and MG206.
* Do not expose parser types (`pulldown-cmark`, `saphyr-parser`) in public
  APIs.
* "Supported API" in `crates/madrguard-core/src/lib.rs` lists what other crates
  may use. Make new items of the core `pub(crate)`; justify in the pull request
  why the supported API has to grow.
* `clippy.toml` in each crate is the source for the APIs that the crate must not
  use. Before changing an entry, read "How the boundaries are enforced" in
  `docs/architecture.md`.
* A new or removed dependency needs a change of `RULES` in
  `crates/madrguard-cli/tests/dependencies.rs` and of the crate table in
  `docs/architecture.md`; justify a new one in the pull request.
* `RULES` in `crates/madrguard-cli/tests/module_rules.rs` is the source for
  dependencies between the modules of `madrguard-core`; "Module rules" in
  `docs/architecture.md` mirrors it.
* Fix a violation of these rules in the code. Only the maintainer decides on
  exceptions; never add one on your own. If one seems necessary, stop and report
  what "Architecture exceptions" in `CONTRIBUTING.md` asks for.
* Tests must not access public websites.
* Diagnostics, docs and comments are in English.
* Before creating or changing any `AGENTS.md`, read and follow
  `.claude/skills/maintain-agents-md/SKILL.md`, including its validation.

## Finding context

1. If the task names an issue, read it first: `gh issue view <n>`, then
   `gh issue view <n> --comments`, which prints only the comments. Check its
   blocking issues. Read the parent epic only if the scope is unclear.
2. Search the open issues for the command, crate, option or rule that the task
   changes, for example `gh issue list --limit 100 --search "madrguard lsp"`,
   and for planned replacements with `gh issue list --search "supersedes ADR"`.
   Read every hit that changes, moves or removes the same part.
3. Before changing behavior, structure or dependencies, read the relevant ADRs
   in `docs/decisions/`. Choose by file name and by the issue's links, which
   may be incomplete. ADRs are short: read the chosen ones in full. Skip those
   that clearly cannot affect your solution; if in doubt, read them.
4. Some ADRs apply although their titles do not suggest it:

   | Change | ADRs |
   |---|---|
   | Wording of a diagnostic message | 0017 |
   | Dates or the current time | 0015 |
   | Skipped checks, exit codes of `check` | 0003, 0022 |
   | Parsers, limits, untrusted documents | 0020 |
   | Anything that may access the network | 0009, 0018, 0020 |
   | Positions, spans, columns | 0007, 0014, 0018 |
   | New dependencies | 0002, 0003, 0008; crate table in `docs/architecture.md` |
   | Architecture rules, their checks or exceptions | 0021 |
   | Run time, memory, load on the web service, crashes, `--fix`, changed findings | 0025 |

5. Start when you can name the places to change, their callers, the binding
   constraints and the test that proves the result. Repeat step 3 when the
   change reaches another area.

Search these files, never read them in full: `Cargo.lock`, `docs/rules/README.md`
(generated from the rules), `reports/`, `crates/madrguard-cli/tests/schemas/`.
In `docs/architecture.md`, read only the section you need.

`accepted` ADRs are binding. For `superseded by`, follow the successor. Do not
silently contradict `proposed`; check whether an open issue replaces it. An
issue does not override an accepted ADR unless it plans to supersede it. Line
numbers in issues may be outdated: locate the symbol. Existing code, comments
or tests that contradict an ADR are not a pattern to follow; report them.

## Architecture decisions

If a task needs an architecture decision, for example because it contradicts an
ADR or a planned change, or because its issue is labeled `needs-decision` and
the maintainer has not answered the question, stop before you implement it. A
recommendation in an issue is not an answer. End with a report that names the
conflict, its sources and the options. This is a complete result: do not
implement one side of the conflict.

## Before finishing

While you work, test only the crate you change (`cargo test -p <crate>`). Before
you finish, run this once, unless only documentation changed. Repeat `-p` for
every crate you changed and every crate that depends on it. Use `--workspace`
instead if you changed `madrguard-core`, `Cargo.lock`, or any `Cargo.toml` or
`clippy.toml`, because tests in `madrguard-cli` check these for all crates:

```shell
cargo fmt --all -- --check
cargo clippy -p <crate> --all-targets -- -D warnings
cargo test -p <crate>
bash .github/scripts/check-architecture.sh
```

The last command runs the architecture checks for all crates; GitHub accepts no
merge while they fail. CI checks the whole workspace on every pull request. Name
the crates and operating systems that you did not check.

Also run what applies:

| Changed | Command |
|---|---|
| Rule metadata or the rule list | `cargo run -p madrguard-cli -- rules --format markdown > docs/rules/README.md` |
| `docs/decisions`, or rules, parsers, configuration | `cargo run -p madrguard-cli -- check docs/decisions` |
| Doc comments, or names or visibility of items that they link to | `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps -p <crate>` |
| `madrguard-wasm`, or the core's `input` or `output` | `wasm-pack test --node crates/madrguard-wasm` |

On Windows, write the rule reference from Git Bash; Windows PowerShell adds a
byte order mark, which fails a test. Run `wasm-pack test` from a path without
`\u` (for example a `subst` drive); the wasm-bindgen test runner breaks on
`C:\Users\…`.

Never weaken a test, lint or snapshot to make a check pass. Compare the diff
with the acceptance criteria and the ADRs you read. Report which checks passed,
failed or were not run, and unrelated problems you found but did not fix,
classified as in "Findings outside the current task" in `CONTRIBUTING.md`. A
security problem that is not public yet belongs only in your report, never in a
commit, issue or pull request.

Do not commit, push, publish or change issues without explicit permission.
Exception: the agent `implementer` (`.claude/agents/implementer.md`) may commit
locally, on its own branch in its own worktree.
Changes reach `main` only through pull requests; never push to it directly.
`gh` does not apply the forms in `.github/ISSUE_TEMPLATE` or, with `--body-file`,
`.github/pull_request_template.md`: use their fields as headings of your text.
