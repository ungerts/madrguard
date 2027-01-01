# Contributing

## Development

```shell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
bash .github/scripts/check-architecture.sh                       # needs: rustup target add wasm32-unknown-unknown
wasm-pack test --node crates/madrguard-wasm                      # needs: cargo install wasm-pack, Node.js
cargo run -p madrguard-cli -- check docs/decisions               # lint our own ADRs
```

`check-architecture.sh` (on Windows, in Git Bash) checks the boundaries between
crates and modules: permitted dependencies, module rules, forbidden APIs, and
that the core compiles for WebAssembly. It also checks the
[exceptions](#architecture-exceptions) from these rules, except their dates. CI
runs the same script as the job "Architecture", and a pull request can only be
merged if it passes. The script runs all checks even if one fails, and names the
failed ones at the end.

The tests need Clippy (`rustup component add clippy`): one of them checks the
APIs that `clippy.toml` forbids in each crate. Another test,
`crates/madrguard-cli/tests/dependencies.rs`, lists the permitted dependencies;
a new one needs an entry there and in the crate table in `docs/architecture.md`,
and a justification in the pull request. See [How the boundaries are
enforced](docs/architecture.md#how-the-boundaries-are-enforced).

Tests never access public websites. Network behavior is tested with fake
checkers and a local HTTP server.

## Issues and pull requests

GitHub offers a form for bugs and one for planned changes, and fills in a template for
pull requests. An issue without a form is possible. Report security problems as
described in [SECURITY.md](SECURITY.md).

Say "No architectural impact" if there is none. Otherwise, link the ADR or give the
reason why none is needed. An issue can say "Not known"; that is clarified before the
implementation, and a pull request no longer says so.
[ADR 0021](docs/decisions/0021-enforce-architecture-with-compiler-clippy-and-tests.md#changes-and-exceptions)
defines what an architecture change is. Such an issue and its pull request get the label
`architecture-change`, so that the maintainer finds them in planning and review. A new
third-party dependency needs a justification, but not the label.

A pull request names the evidence for its kind of change. What a rule, a setting, a fix,
the command line or a dependency needs is in the other sections. In addition:

| Change | Evidence |
|---|---|
| Bug fix | A regression test that fails without the fix |
| New check in tests or CI | A deliberate violation that made it fail |
| Automatic fix | Other content is kept, and fixes that overlap do no damage |
| Web service | `openapi.yaml` was changed first, and tests validate the responses against it |
| Run time or memory | Values before and after, with the same input on the same computer ([Measuring run time and memory](#measuring-run-time-and-memory)) |

## Comparing two versions

`scripts/compare-versions.py` runs two programs on the same inputs and reports every
difference in exit code, stdout, stderr and files. Use it before you finish a change
that can affect the CLI, also a refactoring, and before a release: every changed
finding must be in the changelog
([ADR 0025](docs/decisions/0025-judge-changes-by-quality-goals.md)). It needs Python
3.9 or later and takes about a minute. Build each program with its own target
directory; the old one, for example, in a worktree of `main`:

```shell
CARGO_TARGET_DIR=target/new cargo build -p madrguard-cli
python scripts/compare-versions.py <old program> target/new/debug/madrguard
python scripts/compare-versions.py <old program> <new program> --cases my-cases --adrs ../shop/docs/decisions
```

* The fixed invocations in `scripts/compare-versions/cases.txt` do not know your
  change. Add some for it in a directory of your own with `--cases`; the comments in
  that file show its form. Extend the fixed ones only with what matters for later
  changes as well.
* The findings and fixes in `docs/decisions` are always compared, those in other real
  ADRs with `--adrs`. The script downloads nothing. Pass the directory with the ADRs,
  not a whole project: every file in it is copied several times.
* Exit code 0 means no differences, 1 differences, and 2 that the comparison is not
  complete, for example because a program crashed. Two programs with the same content
  are an error, because usually the wrong one was built.
* Two releases differ in every output that contains the version, such as SARIF.
  `--ignore-version` leaves this out, but then also does not notice a new program that
  still prints the old version.

The script shows differences, not which behavior is right, and does not replace tests.
It does not cover the language server, the web service, the WebAssembly package,
checks of external links, output to a terminal, symbolic links, and file names that are
not valid UTF-8.

## Measuring run time and memory

`scripts/measure-quality.py` measures the CLI with 200 and 1,000 generated ADRs, and the
language server after a change with 1,000 ADRs. It compares the medians with the goals and
limits in the table of
[ADR 0025](docs/decisions/0025-judge-changes-by-quality-goals.md), which it reads from
there. Use it before a release, and before and after a change that can affect the speed
or the memory. It needs Python 3.9 or later, runs on Windows and Linux, and takes about
a minute after the build:

```shell
python scripts/measure-quality.py
python scripts/measure-quality.py --source <worktree of another version>
```

* The script builds the release program itself, so that the commit in the output is right;
  it says if the sources have uncommitted changes. It does not access the network: if
  crates are missing, run `cargo fetch --locked` first.
* Close other programs, and compare absolute values only if they come from the same
  computer. The output says so if the values are spread widely.
* Exit code 0 means within all limits, also if a goal is missed; 1 means above a limit,
  and 2 that there is no result, for example because the program crashed.
* `--goals <file>` reads goals and limits from a changed copy of the ADR, to see that an
  exceeded limit is an error.

It does not cover the growth of the run time, the web service, other kinds of ADRs such
as large documents or many broken links, and the pause of 200 ms for which the language
server waits after typing.

## Adding a rule

1. **Pick an ID** in the category range (MG1xx structure, MG2xx metadata,
   MG3xx links, MG4xx style, MG5xx organization, MG6xx semantics) and a
   kebab-case name. Never reuse a published ID or name.
2. **Create the rule file** in `crates/madrguard-core/src/rules/<category>/`,
   for example `my_rule.rs`, with a `pub(crate) const RULE: Rule` and a pure
   check function:

   ```rust
   pub(crate) const RULE: Rule = Rule {
       meta: RuleMeta {
           id: "MG1xx",                    // the ID picked in step 1
           name: "my-rule",
           category: Category::Structure,
           default_severity: Severity::Warning,
           formats: Formats::Any,          // or MADR_ONLY / YADR_ONLY for format syntax rules
           summary: "...",
           description: "...",
           rationale: "...",
           valid_example: "...",
           invalid_example: "...",
           madrlint: &[],
           fixable: false,
           requires_network: false,
           options: &[],
       },
       check: Check::Document(check),
       needs: Needs::Nothing,
   };

   fn check(ctx: &DocumentContext<'_>, sink: &mut Sink) {
       // Read ctx.adr() (semantics) or ctx.markdown() (syntax); never do I/O.
   }
   ```

   Format-independent rules should use `ctx.adr()` so that they work for
   future formats. Rules that need file system or network facts declare them
   in `needs` and report unknown facts with `sink.skip(...)`. A rule that can
   skip also calls `sink.performed()` for the parts it judged, such as one of
   several links. Every rule about elements that may be absent, such as a date
   or a list, calls `sink.not_applicable()` if there are none; a rule that makes
   a statement about the whole document, such as "at most one title", does not.
   Otherwise, `check` cannot tell whether every applicable check was skipped.
   List in `options` every setting that influences the findings, including
   their messages. Also list those that take effect indirectly: through a
   helper such as `adr_directories`, which applies `organization.ignore`,
   through `ctx.matchers`, or through a part of the configuration that is
   passed on. No test finds a missing entry; `rules/option_keys.rs` only checks
   that the listed settings exist. Leave out the general settings that select
   files or rules (`files.*`, `lint.*`, `severity`).
3. **Declare the module** in the category's `mod.rs` and **add one line** to
   `REGISTRY` in `rules/mod.rs` (keep it sorted by ID).
4. **Write tests** in the rule file using `rules::testing` helpers: a valid
   example, an invalid example with expected positions, and boundary cases
   (code blocks, CRLF, Unicode, empty input).

   The two examples in `meta` are executed for every registered rule by
   `crates/madrguard-core/src/engine/rule_examples.rs`. The rule must judge the
   valid example without a finding and report the invalid one, which must not
   violate any other rule that the valid one satisfies. A fragment is enough.
   The fix of a fixable rule must remove the finding. Write the examples of a
   workspace rule as a directory tree. If an example needs facts, such as an
   existing file, a web page or the date, add them to the constants at the
   start of that file; a first line `# with: name = "team", required = true`
   configures an entry of `metadata.fields`. Only if an example cannot be
   tested this way, add the rule to `EXCEPTIONS` with the reason; the test fails
   if the exception is not needed.

   Add an entry to the table in
   `crates/madrguard-core/src/engine/nothing_to_judge.rs`: inputs without
   anything to judge, what the rule records for them, and inputs that it just
   judges. A test fails without the entry.
5. **Regenerate the rule reference**:
   `cargo run -p madrguard-cli -- rules --format markdown > docs/rules/README.md`
   (a test fails if it is outdated) and add a CHANGELOG entry.

The engine does not need to change.

## Renaming or retiring a rule

Published IDs and names are never reused. A rule is renamed or retired in the steps
of [ADR 0024](docs/decisions/0024-retire-rules-in-three-steps.md), and only the
maintainer decides that it happens. No rule has been retired yet, and **the program
does not support it yet**: whoever retires the first rule adds the code for the
warnings and for removed IDs and names, with tests. Until then, an ID or name that is
not in `REGISTRY` is an error, in the CLI with exit code 2.

**To rename a rule**, change only its name. The ID stays, so nothing changes for those
who use the ID. The old name is retired in the steps below, with the new name as its
replacement.

**To retire a rule:**

1. **Deprecate it** in a minor release. It keeps working as before. Using its ID or
   name explicitly prints a warning that names the replacement, if there is one.
2. **Announce it** under "Deprecated" in the changelog and in the rule reference,
   which is generated from the metadata of the rules.
3. **Wait** until at least one minor release with the warning has been published.
4. **Remove it** in a later release: the rule file, its module and its line in
   `REGISTRY`. Record ID, name, release and replacement, so that the program reports
   them as removed and nobody uses them again. List it under "Removed" in the
   changelog, with the replacement.

What each step means for the places that name a rule:

| Place | Deprecated | Removed |
|---|---|---|
| `lint.select`, `--select` | Works, with a warning | Reported as removed |
| `lint.ignore`, `--ignore` | Works, with a warning | Reported as removed |
| `[severity]` | Works, with a warning | Reported as removed |
| `madrguard explain` | Explains the rule, with a warning | Says that it was removed, in which release, and names the replacement |
| Prefixes such as `MG3` | Match the rule, without a warning | No longer match it; a prefix that matches no rule is an error |
| Suppressions in SARIF consumers | Keep working | No longer match a finding |

* The core prints nothing; it returns the warnings as data. All adapters resolve the
  same configuration, so decide for each of them how it shows the warnings.
* An ID or name that never existed stays an error.
* madrguard does not know the suppressions in tools that read its SARIF reports, such
  as dismissed alerts, and cannot warn about them. The reports identify a rule by its
  ID, which a new name does not change. Findings of a replacement have another ID and
  appear as new, so the changelog has to say that suppressions must be set again.
* The links to the rule reference in SARIF reports contain the name. After a rename,
  the links in old reports no longer lead to the rule.

## Fixes

Only offer a fix when the replacement is unambiguous and cannot change the
meaning of the decision. Never invent content (decisions, rationales,
metadata, options) and never rename files. Fixes must be idempotent: add a
test that applies the fix and re-runs the rule.

## Adding a setting

A setting belongs in the module of its section in
`crates/madrguard-core/src/config/`, with its default, check and tests; `lint` and
`style`, which have no value ranges, are in `mod.rs`. `Config::compile` only calls the
checks. Their order decides which of several errors is reported, so add a new check to
the test `errors_are_reported_in_a_fixed_order`. Add a setting that contains globs to
`limits::check_globs` as well. Describe the setting in
[Configuration](docs/configuration.md).

## Changing the command line

Before you change or remove a command, option, exit code, configuration key or
output format, read [Stability of the command line](docs/cli-stability.md). It
says what is promised to users and
[how to retire a command or option](docs/cli-stability.md#retiring-a-command-or-option).

## Dependencies, updates and advisories

[cargo-deny](https://github.com/EmbarkStudios/cargo-deny), a separate program,
checks the crates in `Cargo.lock` that are built on any platform, including those
for tests. `deny.toml` configures it:

```shell
cargo deny --locked check licenses sources bans
cargo deny --locked check advisories
```

* **Licenses and sources** are part of the checks of every commit. A license that
  `deny.toml` does not list, or a crate from elsewhere than crates.io, fails.
  Several versions of the same crate only cause a warning.
* **Advisories** are checked every Monday for `main`, by
  `.github/workflows/advisories.yml`. A new one makes only this run fail; it holds
  back neither a pull request nor a release.

**Updates.** Dependabot proposes them weekly, in one pull request each for Cargo,
GitHub Actions and Docker; a major version of a crate gets its own. Treat them
like any other pull request: read the release notes, and merge only if all checks
pass. The job "Minimum supported Rust version" shows whether a new `Cargo.lock`
still builds with that version. Actions are pinned to a commit, with the version
as a comment. `dtolnay/rust-toolchain` needs a commit of its branch `master` and
the input `toolchain`.

**Advisories.** Find out whether madrguard uses the affected code. If a corrected
version exists, update with `cargo update -p <crate>` in a pull request of its
own. If the advisory affects users of a published version, follow
[SECURITY.md](SECURITY.md). If there is no correction or madrguard is not
affected, the maintainer decides on an exception.

Only the maintainer adds a license or an exception to `deny.toml`, and each
exception states its reason.

**License texts.** `licenses/collect.sh` writes `THIRD-PARTY-LICENSES.txt` for the
archives and images. It copies the license files from the packages of all crates
that `cargo tree -e normal` lists for the published programs, and every comment in
their sources that contains a copyright notice (`licenses/comments.awk`). Sources
include the Perl and Go scripts that generated code, but not CMake, shell or batch
files. It takes too many of these comments rather than too few. The file is generated
for each release and image and not committed, so an update of `Cargo.lock` needs no
extra step. To see it, build it in a container and copy it out:

```shell
docker build --target licenses -t madrguard-licenses .
docker run --rm madrguard-licenses cat /licenses/THIRD-PARTY-LICENSES.txt
```

The job "License texts in the images" fails if a crate has no license text in its
package. Do not write one yourself: keep the old version of the crate, ask its
authors to add the file, and leave any exception to the maintainer. A new target in
`release.yml` must also be added to the script. The text for musl, which Rust links
into the programs of the images, is committed in `licenses/`. The job also fails if
the toolchain delivers another version of musl: then replace the text with the file
`COPYRIGHT` of that version and put the version into its name.

## Findings outside the current task

This section decides what happens to a problem that you notice while working on
something else. Reproduce it first and search for an existing issue. The first
row that applies counts:

| Finding | What to do |
|---|---|
| Caused by the current change | Correct it in the same pull request |
| Security problem | Report it privately, as described in [SECURITY.md](SECURITY.md). Once it may be public, it gets an issue of its own, never a place in a collective issue, however unusual the input is |
| Wrong results or data loss with ordinary files | An issue of its own, in the current milestone |
| Needs unusual names, an unusual environment or constructed input | Add it to the collective issue [#136](https://github.com/ungerts/madrguard/issues/136) |
| Any other bug | An issue of its own, in a later milestone |
| Idea for an improvement | Mention it in the pull request |

Judge by how ordinary the affected files are, not by how wrong the result is.
Only the maintainer sets or changes this order and decides on exceptions.

## Architectural decisions

Consequential decisions are recorded as MADRs in `docs/decisions/` and must
pass `madrguard check docs/decisions`.

### Architecture exceptions

Correct a violation of an architecture rule in the code. If that is not possible
yet, request an exception: describe in an issue which rule is violated where, why,
and what has to happen so that the exception can go. Only the maintainer decides,
before the merge. Coding agents stop and report instead of adding one.

| Exception | Documentation |
|---|---|
| A single place, temporary, for example until a library has corrected an error | An entry in `crates/madrguard-cli/tests/exceptions/list.toml`, which describes the form, with a review date |
| Permanent, or several places | An ADR that amends or supersedes the existing one |

Remove the entry together with the violation; otherwise, the architecture checks
fail. From its review date on, the workflow "Architecture exceptions" fails after
every push to `main` until the violation and its entry are gone or the maintainer
has set a new date. It holds back no pull request, release or container image.

## Releasing

Releases are built by `.github/workflows/release.yml` when a tag `v<version>`
is pushed. They are published on GitHub only, not on crates.io.

Before the first step, run `python scripts/measure-quality.py` on the commit to be
released ([Measuring run time and memory](#measuring-run-time-and-memory)). Add its output
to [Quality measurements](docs/quality-measurements.md) as the newest section, and name the
programs that were running. The ADR says what follows from a value above its limit.

Before a minor release, also review the architecture rules and their exceptions: is
each rule in [ADR 0021](docs/decisions/0021-enforce-architecture-with-compiler-clippy-and-tests.md)
still right, and can an entry in `crates/madrguard-cli/tests/exceptions/list.toml` or a
permanent exception go? Record the result in the pull request of the release. An expired
exception does not prevent the release.

1. Set the new version in the workspace `Cargo.toml`: `version` under
   `[workspace.package]` and the `version` of each `madrguard-*` crate under
   `[workspace.dependencies]`. Update `Cargo.lock` (`cargo check`).
2. Rename `## Unreleased` in `CHANGELOG.md` to `## [<version>] - <date>`, add an
   empty `## Unreleased` above it and a link at the end of the file.
3. Set the version of the container image in `README.md`.
   `cargo test -p madrguard-cli --test documented_versions` names every place in
   the README, this file and `docs/` with another version.
4. Commit on a branch, merge it through a pull request and wait for CI to pass
   for the merge commit on `main`.
5. Tag that merge commit and push the tag:
   `git fetch origin`,
   `git tag -a v<version> -m "madrguard <version>" <merge commit>` and
   `git push origin v<version>`.

Nothing is published unless all checks except those on macOS pass for the tagged
commit. They are defined once, in `.github/workflows/checks.yml`, which the CI
workflow and the release workflow call, as does the container workflow when it is
started by hand. Add new checks there.

macOS is supported on a best-effort basis. The same workflows run its tests from
`.github/workflows/checks-macos.yml`; keep its steps equal to those of the job
`test` in `checks.yml`. A failed macOS job makes the workflow run fail, but does
not prevent publishing:

* The release waits for the macOS tests and builds until 30 minutes after
  everything else has passed.
* If a macOS build or its smoke test has failed or is not finished by then, the
  release appears without the archives of this architecture, and its notes name
  them. Missing archives for Linux or Windows prevent the release.
* If the macOS tests, or the steps after them in the same job, have failed, were
  cancelled, did not run or are not finished by then, the notes say so and link to
  the workflow run. The macOS archives appear anyway if they could be built. If the
  job has passed, the notes do not mention it.
* The container images follow the release. They do not need the macOS jobs, but
  wait for them as long as the release does.

After each release, look at the workflow runs. If a macOS job failed or did not
finish, open an issue with a link to the run. "Re-run failed jobs" shows whether
the failure was temporary, but does not add archives to the release.
[Adding missing macOS archives](#adding-missing-macos-archives) describes how to do
that.

The scripts in `.github/scripts` decide which archives are published and what the
notes say about macOS. Test them with `bash .github/scripts/test.sh`, as the CI
workflow does; this needs `jq`, `zip` and `unzip`.

The release workflow also checks that the tag matches the workspace version and
that the changelog has a section for it. It builds `madrguard` and
`madrguard-server` for Linux (x86_64), Windows (x86_64) and macOS (aarch64,
x86_64), and creates the release with an archive for each program and platform,
a `SHA256SUMS` file and the changelog section as notes. The README lists
[what is tested on which platform](README.md#platforms); update it when a
workflow changes that.
Versions `0.x` and versions with a suffix (`1.0.0-rc.1`) are marked as
pre-releases.

The programs are built by `.github/workflows/build.yml`, for a release as well as
for archives that are added later.

After the release workflow has published the release, it calls
`.github/workflows/container.yml` for the same commit. Without a release, for
example because a program cannot be built or the changelog has no section for
the version, no image is pushed. The container workflow builds the images of both
programs from the `Dockerfile` for `linux/amd64` and `linux/arm64`, tests them,
and pushes them to `ghcr.io/ungerts/madrguard` and
`ghcr.io/ungerts/madrguard-server` with the tag `<version>`. The images of the
highest released version also get `latest`, and those of the highest patch version
of each minor version `<major>.<minor>`. Versions with a suffix get only their own
tag. GitHub creates a new package as private: after the first release with
`madrguard-server`, make its package public in the package settings.

If the release appears but its images fail, use "Re-run failed jobs" in the
release run or start the container workflow by hand. Two cases can still move
`latest` or `<major>.<minor>` back to an older version:

* Runs with the workflow of `v0.6.0` or earlier, that is, re-runs of these release
  runs and runs started with `--ref` and such a tag. They always move both tags
  ([#108](https://github.com/ungerts/madrguard/issues/108)).
* A run for an older version that is building its images while a higher version is
  released. Let one run finish before you start the other.

To correct a tag, start the workflow on `main` for the version it belongs to.

The container workflow can be started by hand for an existing tag that has a
release. Up to `v0.5.0`, the workflow itself does not check that there is one, but
all these versions have a release. The checks always run on the code of that tag;
`--ref` selects which version of the workflow, including its checks, is used:

* `gh workflow run container.yml --ref v<version> -f tag=v<version>` uses the
  checks as they were in that version. Use this for a tag that fails checks added
  later; up to `v0.6.0`, correct the moving tags afterwards. Do not use it for
  `v0.3.0` and earlier: their workflow publishes without running the checks.
* `gh workflow run container.yml -f tag=v<version>` uses the current checks from
  `main`. `v0.1.0` and `v0.2.0` fail them, so their images cannot be rebuilt
  this way. Licenses and sources are not checked for tags without a `deny.toml`
  (`v0.5.1` and earlier).

For tags that predate the web service (`v0.3.0` and earlier), only the image of
the CLI is built.

Build the images locally with `docker build -t madrguard .` and
`docker build --target madrguard-server -t madrguard-server .`.

### Adding missing macOS archives

The workflow "Add macOS archives" (`.github/workflows/add-macos-archives.yml`)
builds the macOS archives that a published release lacks from the commit of its
tag, with the same steps as in a release, and adds them:

1. Start the workflow on `main` with the tag. By default it is a dry run: it
   builds and checks everything, and its last job shows the new `SHA256SUMS`, the
   change of the notes and each change that it would make.
2. Start it again with "dry_run" turned off. It builds the archives anew.
3. Compare the release with the log of the last job.

Never move the tag of a published release: the workflow builds the commit to which the
tag points now, and does not notice that the other archives are from another one.

Published archives are never replaced. `SHA256SUMS` keeps its lines and gets new
ones. In the notes, only the paragraph on missing archives is corrected or removed;
if it has been edited, the notes stay as they are and the workflow says so. A
paragraph on the macOS tests stays. If the release lacks nothing, the workflow
builds and changes nothing.

If the workflow fails, start it again: it continues with what is still missing. The
release stays usable in between, but for a short time or after a failure

* `SHA256SUMS` may not list a new archive yet, or
* the checksums are in `SHA256SUMS.new` instead of `SHA256SUMS`.

It does not work

* for releases up to 0.5.1, whose archives have no `THIRD-PARTY-LICENSES.txt`;
* if the license texts or programs of the tag cannot be built with the current
  stable Rust any more. Then nothing is changed;
* if [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases)
  were enabled for the repository when the release was published: GitHub does not
  permit adding files to such a release. Only a new version helps then.
