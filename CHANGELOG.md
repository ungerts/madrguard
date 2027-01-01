# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Fixed

- The web service (`POST /parsed-documents`) and the WebAssembly bindings
  (`parseDocument`) return the listed reasons as the justification of the chosen
  option, also after a keyword. For `Chosen option: "X", because:` followed by a
  list, `justification` was only `because:`. Now the block after the colon follows,
  separated by a blank line: a list, a paragraph, a quote or a table. Findings do not
  change.
- MG108 no longer explains a missing justification in a YADR document with keywords
  such as `because`, which only matter in MADR documents. The finding itself and its
  help do not change.

## [0.6.0] - 2027-01-01

This version reports skipped checks more honestly, reads globs and `.gitignore` more
like Git does, and defines the supported Rust API. **A CI run that passed before can
fail** in these cases, which "Changed" describes:

- A YADR document has a `review-date` or `last-reviewed` that is not a date (MG206).
- You select only a few rules, and none of them can judge the files (exit code 2).
- A glob or a `.gitignore` file contains a class such as `[!a]` or `[[:digit:]]`.

Rust programs that use `madrguard-core` may have to be adapted.

### Added

- The release archives contain `THIRD-PARTY-LICENSES.txt` with the license texts of
  the software in the programs and the copyright notices from its sources. The
  container images contain it as well, together with `LICENSE`, in `/licenses`.
- Documentation: [Stability of the command line](https://github.com/ungerts/madrguard/blob/main/docs/cli-stability.md#retiring-a-rule)
  says how a rule will be renamed or retired: with a deprecation first. No rule is
  affected yet.
- The release notes say if the tests on macOS failed, were cancelled or were not
  finished when the version was published, with a link to the workflow run.

### Changed

- MG206 now also checks YADR documents and reports `review-date` and `last-reviewed`
  in `metadata` if they are not dates in the form `YYYY-MM-DD`, with the same warning
  as in MADR documents. **This can make a CI run fail that passed before.** Correct
  the date, or ignore MG206. Before, the review was never announced, and only a
  skipped check of MG207 pointed that out.
  - An alias (`*name`) does not count as a date. `date` remains any text in YADR
    documents, as in the YADR schema.
  - If `metadata.fields` requires a date for the same field, MG209 reports the value as
    well, as in MADR documents.
  - If the `metadata` of a YADR document cannot be read, reports contain a skipped check
    of MG206, and a run with only `--select MG206` ends with exit code 2 instead of 0.
  - No finding disappears, and results for MADR documents are unchanged. The summary,
    description and formats of MG206 in `madrguard rules`, `explain` and SARIF reports
    say so.
- A rule that finds nothing to judge, such as MG201 without front matter or MG401
  without a bullet list, no longer counts as a performed check. **`check` can
  therefore end with exit code 2 instead of 0 if only a few rules are selected**:
  if every other selected check was skipped, for example with
  `--select MG201,MG503` for a single file without front matter. This affects
  MG105 to MG108, MG110, MG111, MG115, MG116, MG201 to MG206, MG401, MG501 to
  MG505, MG601 and MG602. Rules about the whole document, such as MG101 or MG109,
  always find something to judge. Findings do not change, nor do the exit codes of runs
  with the default rules. If you get exit code 2, also select a rule that can judge
  the files, or check the whole directory.
- If the front matter of a MADR document has no closing line or is invalid YAML,
  the rules that need its content are now reported as skipped checks: MG202 and MG205
  to MG207, and without a closing line also MG203 and MG204. Before, they passed
  silently. MG201 still reports the reason. **A run that selects only such rules, for
  example `--select MG207`, can end with exit code 2 instead of 0.** Also select MG201
  to see the reason, and correct the front matter.
  - MG207 is also skipped if the front matter, or `metadata` of a YADR document, is not
    a mapping.
  - The entries appear in `skipped` of the JSON report, in SARIF reports, in the number
    of skipped checks in the summary, and in the results of the web service and the
    WebAssembly bindings, also with the default rules.
  - The descriptions of MG206, MG207, MG601 and MG602 are adapted.
- Classes in globs never match `/` now, neither negated ones such as `[!a]` nor
  those that contain it, such as `[/x]`: `docs/adr[!a]0001-x.md` no longer matches
  `docs/adr/0001-x.md`. Classes such as `[[:digit:]]` are supported. This applies to all
  globs of the configuration. **If a glob contains a class, other files may be checked
  than before, and `check` can end with exit code 2**: because no file is left, or
  because the class is invalid, such as `[[:digit:]` without the second `]`.
- `.gitignore` files are read more like Git does, so a directory walk can check other
  files than before. The change of classes applies here as well: **a line such as
  `[[:digit:]]*`, which had no effect before, now excludes all files that begin with a
  digit, and `check` ends with exit code 2 if no file is left.** Lines behind text that is
  not valid UTF-8 or behind a single `!` are no longer lost, a tab at the end of a line
  belongs to the pattern, and `.git/info/exclude` also applies in linked worktrees.
- **Breaking for Rust programs that use `madrguard-core`**; the programs, their output
  and the WebAssembly bindings do not change. The crate documentation now lists the
  supported API, and everything else is internal:
  - `Config`, its sections, `FieldPolicy` and `RequiredWhen` can get new fields in any
    release, so struct expressions such as `Config { lint, ..Config::default() }` no
    longer compile. Assign the fields of `Config::default()`, or use
    `Config::from_toml_str`. The new `FieldPolicy::new(name)` creates an entry of
    `metadata.fields`.
  - `Profile`, `ListMarkerStyle` and `FieldType` in `config` can get new variants in any
    release, so a `match` on them needs an arm `_`.
  - Patterns that take these structs, `RuleMeta` or `RuleOption` apart need `..`, for
    example `let LintConfig { select, .. } = config.lint`.
  - `RuleMeta`, `RuleOption` and `Rule` can only be read, no longer created. The fields
    `check` and `needs` of `Rule` are internal; use `Rule::scope()` to tell document
    and workspace rules apart.
  - `rules::REGISTRY` is internal; use `rules::registry()`.
  - `Check`, `Needs`, `DocumentContext`, `WorkspaceContext`, `Sink`, `Finding`,
    `RelatedFinding`, `Skip` and `UNKNOWN_PATH` in `rules` are internal, without a
    replacement: rules cannot be added from outside. Findings are in
    `Report::diagnostics`, skipped checks in `Report::skipped`.
  - `config::resolve_rules` is internal; use `Linter::rules()`.
  - `formats::detect` is internal; use `formats::detect_enabled` with
    `InputFormat::ALL`.
  - The modules `formats::madr`, `formats::yadr` and `formats::yaml`, `FormatSyntax`,
    and `syntax`, `markdown()` and `yadr()` of `ParsedDocument` are internal; read the
    content from `ParsedDocument::adr`.
  - The module `links` is internal; the links of an ADR to files and URLs are
    in `Adr::references`.

### Fixed

- MG114 reports an alias whose anchor is defined only in an earlier YAML document of
  the same file as invalid YAML. Before, it reported only that the file contains
  more than one document. Such a file is not analyzed further: findings of other rules
  about its first document are replaced by skipped checks. If MG114 is not selected, a
  run can therefore end with exit code 2 instead of 1.

## [0.5.1] - 2026-12-31

This version corrects crashes and long running times that constructed documents
and configurations can cause. Update if you run the web service or check files from
others. Limits for the size of reports are still missing
([#112](https://github.com/ungerts/madrguard/issues/112)), so do not open the web
service to untrusted callers yet.

### Fixed

- A link with thousands of directories in its path no longer ends madrguard with a
  stack overflow. This affected `check`, the language server and the web service,
  where one small request ended the process and with it all other requests. Such a
  link is now judged like any other: MG301 or MG303 reports it if its target is
  missing. Results for other links are unchanged.
- Many broken links (MG301, MG303) or anchors (MG302) no longer take quadratic
  time. The effort for "did you mean" is now limited for each run: if there are very
  many different broken links or anchors and very many names to compare them with,
  the remaining findings come without a suggestion. Findings and exit codes are
  unchanged.
- A glob with thousands of nested braces in the configuration no longer ends
  madrguard with a stack overflow. Braces can now be nested up to 100 levels deep;
  a deeper glob is an invalid value of its key: exit code 2, or status 400 in the
  web service. Before, almost 250 levels worked, and more if the braces were empty.

## [0.5.0] - 2026-12-31

Version 0.4.0 was not published. This version contains its changes.

### Before you upgrade

These changes can affect runs that work with 0.3.0, starting with those that
affect the most users. The entries below contain the details.

- **More findings of MG106:** a decision outcome with content but without a
  chosen option can now fail a run that passed. Add `Chosen option: "..."`, or
  ignore MG106.
- **More findings of MG401:** list items indented with a tab can now fail a run
  that passed. Run `check --fix`, or change the markers by hand.
- **Checks of single files:** the summary says "No problems found" instead of
  "All checks passed", and JSON and SARIF reports contain skipped checks. Adapt
  scripts that evaluate them.
- **Paths of `--format github-actions`:** they are now relative to the root of the
  Git repository, not to the current directory. Workflows need no change. Adapt
  scripts that read this output from runs in another directory, or use
  `--format errorformat`.
- **`--quiet` with `--verbose`:** exit code 2. Remove one of the two options.
- **`--verbose`:** `check -v` now always writes a few lines to stderr. Omit the
  option in jobs that treat output on stderr as a failure.
- **Several projects in one run:** paths with different configuration files or
  project roots now end with exit code 2. Run `check` once for each project, or
  pass `--config` together with `--root`; `--root` alone does not help if the
  configuration files differ.
- **Runs that judge nothing:** exit code 2 replaces 0 if no rule is active or
  every applicable check was skipped, for example with `--select MG503` for a
  single file or `--select MG305` without `--check-links`. Check the whole
  directory, pass `--check-links`, or correct the selection.
- **Fewer findings of MG106:** an empty `## Decision Outcome` followed by
  `## Consequences` at level 2 is reported only by MG105, a warning, so a run
  with `--fail-on error` can now pass. To keep it failing, set
  `MG105 = "error"` in `[severity]`.
- **Withheld fixes:** `check --fix` no longer applies some fixes of MG203, MG401 and
  MG402 that changed the meaning of a document, so exit code 0 can become 1.
  Follow the help text of the finding.
- **Refused files:** `check --fix` ends with exit code 2 for ADRs with several
  hard links, in directories that permit no new files, mounted individually into
  a container or, on Windows, open in another program. Replace hard links with
  copies, mount the directory, or close the file.
- **Other effects of `check --fix`:** fixed ADRs lose access control lists and, on
  Windows, attributes such as "hidden"; set them again if you need them. A run that
  ends with exit code 2 may have fixed other ADRs than before; read the list on
  stderr.
- **`check -` without `--stdin-filename`:** checks that need the path are skipped,
  so exit code 1 can become 0, or 2 if nothing else is selected. Pass
  `--stdin-filename` to keep them.
- **`--stdin-filename` with `--root`:** a relative name now refers to the root, not
  to the current directory. Pass a name relative to the root or an absolute one.
- **`--output FILE --force`:** exit code 2 if FILE is a checked ADR, a document
  read for link checks or the configuration file, or on Windows if another program
  has it open. Choose another file, or close it.
- **`--output -`:** the report goes to stdout instead of a file named `-`, and
  together with `--force` the run ends with exit code 2. Pass `--output ./-` for
  such a file.
- **Unusual YAML:** nesting of more than 100 levels and aliases that repeat more
  than 1 MiB of text are now syntax errors. Simplify the YAML.

### Added

- Language server for editors: `madrguard lsp` shows findings while an ADR is
  written and offers the automatic fixes, one by one or all at once
  (`source.fixAll.madrguard`). It takes unsaved texts into account, uses the
  project's `madrguard.toml` and never checks external links. The README shows
  the setup for Neovim and Helix.
- Web service: the separate program `madrguard-server` checks and parses
  documents and applies fixes over HTTP, following the Zalando RESTful API Guidelines
  (`crates/madrguard-server/openapi.yaml`). Reports are shaped like `--format
  json` or SARIF. Bearer tokens (JWT) are checked with the cached keys of a
  configurable issuer. It has its own release archives and its own container
  image, `ghcr.io/ungerts/madrguard-server`; the CLI contains no HTTP server.
  `docs/web-service.md` explains how to operate it.
  **Known gaps:**
  - The length of patterns and globs in the configuration of a request is bounded,
    but other lists and the size of the report are not yet
    ([#112](https://github.com/ungerts/madrguard/issues/112)). A constructed
    request of 42 KB leads to a response of 141 MB.
  - A constructed request can end the service: with an extremely long path in a
    link of a document
    ([#155](https://github.com/ungerts/madrguard/issues/155)), or with an
    extremely nested glob in its configuration
    ([#156](https://github.com/ungerts/madrguard/issues/156)). For the first, it
    is enough that a trusted client forwards the document of a stranger. `check`
    ends without a report for such inputs, as in 0.3.0.

  A request needs a valid token, or local access if the service runs without
  authentication. Limit the memory of the process or container, let it restart
  automatically, and do not open the service to untrusted callers or documents.
- `check --no-check-links` turns the validation of external links (MG305) off for
  one run, even with `links.network = true` in `madrguard.toml`. If
  `--check-links` is also given, the last of the two wins. If the option leaves
  nothing to check, the error message names it. Without the new option, nothing
  changes.
- `check --verbose` shows on stderr, for every output format, which project root
  and configuration file (or built-in defaults) the run uses, how many rules are
  active and whether external links are checked. stderr is therefore no longer
  empty with `-v`; stdout, exit codes and runs without `-v` are unchanged.
- Documentation: [Stability of the command line](https://github.com/ungerts/madrguard/blob/v0.5.0/docs/cli-stability.md) says
  which commands, options, exit codes and formats scripts can rely on before
  1.0, how they are retired, and how to keep new rules from failing existing CI
  runs.
- `rules` accepts selectors like `check --select`, separated by spaces or commas:
  `madrguard rules MG3 missing-title` lists only the matching rules, in every
  format. A selector that matches no rule ends with exit code 2 and, for a typing
  error, a suggestion. Without a selector, the output is unchanged.
- `input` in `madrguard-core` contains the request structures that the
  WebAssembly bindings and the web service share.
- `config::Limits` in `madrguard-core` bounds what patterns and globs of a
  configuration from another system may cost; the web service uses it.
- `diagnostics::select_edits` in `madrguard-core` returns the edits that
  `apply_fixes` applies.
- `config::cancelled_selectors` in `madrguard-core` returns the entries of
  `lint.select` that `lint.ignore` cancels completely.
- `check` warns on stderr about an entry of `--select` that has no effect
  because all its rules are ignored.
- `SourceDocument::without_path` in `madrguard-core` creates a document whose path
  is unknown, so that checks that need it are skipped.
- `Linter::analyze` in `madrguard-core` returns the report together with whether
  every applicable check was skipped.

### Changed

- Clearer help. `check --help` groups the options and lists the values of
  `--fail-on`: `error`, `warning` and `info`; `warn` and other case are still
  accepted. An invalid value is still an error with exit code 2, with a new
  wording. `madrguard --help` has a new description and examples. `-h` is compact:
  details, examples and exit codes are only in `--help`.
- `--version` after a command names the program, for example `madrguard 0.5.0`
  instead of `madrguard-check 0.5.0` for `madrguard check --version`.
- Clearer errors for unknown rules; the exit code is still 2. `check` names
  `--select` or `--ignore` instead of `lint.select` or `lint.ignore` if the
  option contains the unknown rule; errors in `madrguard.toml` are unchanged.
  `explain` suggests a rule for typing errors, and for a prefix that matches
  several rules, such as `MG1`, it points to `madrguard rules MG1`.
- **Changed behavior:** `check --output -` writes the report to stdout, like
  omitting the option. A file named `-` is no longer created; if you want one,
  pass `--output ./-`. `--force` together with `--output -`, which replaced such a
  file, now ends with exit code 2 before anything is changed.
- **Changed behavior:** `check --quiet --verbose` (`-q -v`) is rejected with exit
  code 2, in any order. Previously, it listed skipped checks without the summary.
  Remove one of the two options: `-q` for findings only, `-v` for skipped checks.
- Errors about the use of stdin, such as `check - --fix`, end with a hint to
  `madrguard check --help`. The exit code is still 2.
- Releases can lack archives for macOS, which is supported on a best-effort
  basis. If a macOS build fails or is not finished in time, the release appears
  without its archives, and the release notes name them. Failed tests on macOS no
  longer hold back a release or the container images. The README lists
  [what is tested on which platform](https://github.com/ungerts/madrguard/blob/v0.5.0/README.md#platforms).
- `check` ends with exit code 2 if its paths belong to different projects, that
  is, if they lead to different configuration files or project roots. The
  message names them and suggests separate runs, or `--config` together with
  `--root`. Previously, the first path determined the configuration for all
  paths, so the result depended on their order. This also affects runs with
  `--root` alone if the paths have different configuration files.
- **Changed behavior:** `check - --root DIR` resolves a relative
  `--stdin-filename` against DIR instead of the current directory, so that the
  result no longer depends on where madrguard runs. If you combine both options
  with a name relative to the current directory, pass an absolute name or a name
  relative to DIR. Without `--root`, a relative name still refers to the current
  directory. If the name lies outside DIR, the message names both paths.
- `check` ends with exit code 2 instead of 0 if every applicable check was
  skipped, for example `--select MG503` for a single file, and names the rules
  and a reason on stderr. This includes `--select MG305` without `--check-links`
  if there are external links to check, and `--select MG305 --check-links` if none
  of them could be verified, for example because every request timed out. If any
  check was performed, skipped checks do not affect the exit code, and rules that
  are not applicable are no error. The reports get no new fields.
  `docs/configuration.md` lists every case.
- `check --fix` ends with exit code 2 for ADRs that it can no longer replace
  safely, and leaves them unchanged: files with several hard links, files in a
  directory that permits no new files, files mounted individually into a
  container, and on Windows files that another program has open without sharing
  their deletion. Access control lists and, on Windows, attributes and alternate
  data streams of a fixed ADR are not carried over. The README describes the
  details.
- Project and file discovery moved from `madrguard-cli` to the new crate
  `madrguard-fs`. The move itself does not change the CLI.
- `RequiredWhen::applies` in `madrguard-core` is removed. It treated an invalid
  glob as one that matches nothing. `Linter::new` compiles the globs of
  `required_when.paths` and `organization.ignore` and rejects invalid ones, as
  before. `DocumentContext` and `WorkspaceContext` have a private field for them
  and can no longer be created outside the crate. For users of `madrguard.toml`,
  this changes neither the accepted globs nor the error messages.
- YAML nested more than 100 levels deep, and YAML whose aliases repeat more than
  1 MiB of text, are reported as syntax errors.

### Fixed

- `check` no longer claims that a path argument or `--stdin-filename` is outside
  the project root if its part below the root is not valid UTF-8, but names this
  cause. The exit code is still 2.
- Names of files and directories, ADRs and `madrguard.toml` can no longer bring
  control characters or commands of GitHub Actions, such as false annotations,
  into these outputs, in which they are now printed escaped:
  - Errors and warnings, with names, text from the configuration, and rules named
    on the command line, also for `rules` and `explain`.
  - The formats `human` and `errorformat` of `check`, with names and text quoted
    from an ADR, such as a heading, a link target or the source line.

  Escaped are control characters, for example as `\n` or `\u{1b}`; `##[` as
  `##\u{5b}`; and `::` at the start of a line as `\u{3a}:`. Tabs stay, except in
  names, and `errorformat` still shows a line break in a message as a space. TOML
  errors keep their lines, but if an invalid `pattern` contains a control
  character other than a tab, or starts with `::`, its description is now on one
  line.

  Findings, exit codes and all other output are unchanged. This includes the
  formats `json`, `sarif`, `gitlab` and `github-actions`: a job that prints a JSON,
  SARIF or GitLab report into its log still prints `##[` from an ADR or a name.
  Error messages about unknown command-line options also still show them as given.
- **Changed output:** `check --format github-actions` prints paths relative to the
  root of the Git repository that contains the project, as GitHub expects, and no
  longer relative to the current directory. Annotations of runs in another
  directory, for example with `working-directory`, now appear at the right file.
  - Runs in the root of that repository and projects without a Git repository
    print the same as before.
  - If the repository is checked out into a subdirectory, or is a submodule, that
    directory is no longer part of the paths, even if madrguard runs above it.
  - For stdin without `--stdin-filename`, `stdin.md` replaces an absolute path.

  Findings, exit codes and the other formats are unchanged. Scripts that expect
  paths relative to the current directory can use `--format errorformat`.
- The order of the paths no longer changes the result of `check` or the path
  named in an error message. Paths that reach the same project through different
  spellings, such as symbolic links, can be checked together.
- `check` without any active rule, for example `--select MG401` with
  `ignore = ["MG401"]` in `madrguard.toml`, ends with exit code 2 instead of 0
  and names the settings that cancel each other out. Previously, it reported
  "All checks passed" although nothing was checked. `--allow-empty` does not
  suppress this error.
- The human summary of `check` prints "All checks passed" only if every input
  was analyzed, no check was skipped and every fix was written. Otherwise, it says
  "No problems found", "No applicable check could be performed" if every one was
  skipped, or "No documents checked" if there was none, also with `--allow-empty`.
  This entry concerns only the text of the summary.
- `check --output FILE --force` no longer replaces its own input. If FILE is a
  checked document, a document read for link checks or the active
  configuration file, the run ends with exit code 2 before anything is
  written. Other spellings of the path, symbolic links and hard links are
  recognized.
- `check --output FILE` rejects a target that cannot be used before it applies
  fixes or checks links: an existing file without `--force`, a directory, or a
  file in a missing directory. Previously, the run ended with exit code 2 only
  after `--fix` had changed the ADRs.
- `check --output FILE` writes the report completely or not at all. A file that
  another process creates during the run is no longer overwritten without
  `--force`, and with `--force`, the old report stays until the new one is
  complete. Previously, a full disk, for example, destroyed the old report and
  left an incomplete one. Replacing the file has side effects: other hard links
  keep the old report, access control lists and, on Windows, attributes such as
  "hidden" are not carried over, and on Windows, a report that is open in another
  program is an error. The README lists the exceptions.
- If a run with `--fix` ends with exit code 2 after it changed an ADR or failed
  to, a message on stderr names every ADR that was fixed, partly fixed or not
  fixed, with the reason, and inputs that could not be analyzed. This includes
  errors while the report is written. Previously, only the first ADR that could
  not be written was named.
- An ADR that cannot be written no longer stops `check --fix`: the other ADRs are
  fixed, and the report is written as usual. The exit code is 2, whatever the
  findings.
- `check --fix` replaces an ADR completely or not at all. Previously, a full disk
  or an interruption could leave a truncated ADR. If an ADR was changed, deleted
  or replaced by something else since it was analyzed, it is no longer
  overwritten or created again, and the run ends with exit code 2. An ADR that is checked through
  several paths, such as symbolic links, is fixed and counted once.
- Deeply nested YAML no longer crashes madrguard by exhausting the stack.
- Documents with very long lines or deeply nested lists and images no longer
  take quadratic time.
- Documents that list and discuss very many options no longer take quadratic
  time.
- MG503, MG504 and MG505 are reported as skipped checks, once per rule and
  directory, if the complete listing of an ADR directory is unknown, for example
  when a single file is checked. Previously, they were silently left out. JSON and
  SARIF reports of single files thus contain skipped checks. Findings are
  unchanged, but `check` with only these rules, for example `--select MG503`, ends
  with exit code 2 instead of 0 for a single file.
- `check -` without `--stdin-filename` no longer reports findings about the
  invented name `stdin.md`: MG501 for the name, MG301 and MG302 for relative
  links, and MG208 for fields required by path. These checks, and MG502 to MG505,
  are skipped because the path of the document is unknown. Exit code 1 can thus
  become 0, or 2 if only such checks are selected, for example with
  `--select MG501`. Findings about the content do not depend on the name. The
  document is read as MADR, as before.
- MG301 to MG305 are reported as skipped checks for a YADR document that cannot
  be read, for example because of a YAML syntax error. Previously, they counted
  as passed. `check` with only such rules, for example `--select MG301`, ends with
  exit code 2 instead of 0 if no document can be read. MG305 is skipped also
  without `--check-links`. Findings are unchanged.
- MG115, MG116, MG117 and MG602 are reported as skipped checks for a YADR
  document that cannot be read, like the link rules. Previously, they counted as
  passed. `check` with only such rules, for example `--select MG115`, ends with
  exit code 2 instead of 0 if no document can be read. MG114 still reports why
  the document cannot be read. Findings are unchanged.
- MG304 does not count as a performed check for a document whose links contain
  no path, for example one without links or with only external ones. `check` ends
  with exit code 2 instead of 0 if every other applicable check was skipped, for
  example with `--select MG304,MG305` without `--check-links`. Findings are
  unchanged.
- `numbering-gap` (MG504) no longer reports a gap between two files that both
  have the number 4294967295, the largest supported one.
- The fixes of MG401 (`list-marker`) and MG402 (`trailing-whitespace`) no longer
  change the structure of a document. If replacing a marker or removing
  whitespace could turn a part of the document into something else, for example
  `+ * -` into a thematic break or a backslash into a hard line break, the
  finding has no fix, and its help text says how to change the document by hand.
  Such a finding remains after `check --fix`, so exit code 0 can become 1.
  Previously, the document was changed and reported as passed. The conditions for
  a finding do not change, except for tabs, see the next entry.
- MG401 also reports and fixes unordered list items that are indented with a tab.
  Previously, it ignored many of them, and `check --fix` replaced only the other
  markers of the list. Exit code 0 can thus become 1. With `consistent`, such an
  item can now be the first one of the document, whose marker is expected for all.
- The fix of MG203 (`front-matter-trailing-whitespace`) no longer changes a value.
  If removing the whitespace could do so, for example after a backslash in a
  double-quoted text, the finding has no fix, and its help text says how to change
  the text by hand. Whitespace in block scalars is now also kept before a YAML
  syntax error, in a second YAML document and in front matter with lone carriage
  returns, where block scalars were looked for in the wrong lines. Such a finding
  remains after `check --fix`, so exit code 0 can become 1. The findings of MG203
  are unchanged.
- The documented examples of MG117 (`yadr-missing-element`) and MG302
  (`invalid-anchor`) are correct: the compliant ones violated their own rule. The
  violation of MG115 (`yadr-unknown-key`) no longer violates MG117 as well. This
  changes the texts in `explain`, the rule listings and the rule reference, but no
  findings. A test now runs the examples of all rules.
- `explain`, the rule listings and the rule reference name all settings of MG502,
  MG503 and MG504: `organization.ignore`, and for MG504 also
  `organization.number_width`. This changes only the documentation. A test now
  checks that every setting named by a rule exists.
- MG106 (`missing-chosen-option`) reports every MADR decision outcome that has
  content but names no chosen option. Previously, neither MG106 nor MG105
  (`empty-section`) reported many of them, for example an outcome with only a
  paragraph below `### Consequences`, or with only a code block, an HTML block or
  an image without alternative text. An empty `# Decision Outcome` at level 1,
  which MG105 does not check, is now reported as well. Exit code 0 can thus
  become 1. Conversely, an empty `## Decision Outcome` followed by
  `## Consequences` with a list or by `## Confirmation` with text, both at level 2,
  is reported only by MG105, no longer by both rules. Because MG105 is a warning,
  exit code 1 can become 0 with `--fail-on error`, and also if only MG106 is
  active. The findings for YADR are unchanged.
- `ListItem` in `madrguard-core` has the new field `list`, which tells the items
  of different lists apart. Its `marker` can be the new value
  `ListMarker::Unknown`, instead of a marker that is not in the text.

## [0.3.0] - 2026-12-23

### Added

- GitLab Code Quality output: `check --format gitlab` writes a `codequality`
  report artifact, so findings appear in merge requests (with a GitLab CI
  example in the README), and `checkDocumentGitlab` / `checkWorkspaceGitlab`
  in the WebAssembly bindings. Fingerprints do not depend on line numbers.
  Exit codes and the JSON and SARIF output are unchanged.
- The demo page exports the report in a selectable format: JSON, SARIF or
  GitLab Code Quality, to download or copy.
- Project-specific metadata policies: `[[metadata.fields]]` in
  `madrguard.toml` declares required fields (always, or depending on status
  and path), types, allowed values and patterns. MG208
  `missing-required-metadata` and MG209 `metadata-policy-violation` report
  violations; MG115 accepts the configured fields in YADR documents.
- Rule MG207 `review-due` reports decisions whose `review-date` is reached, as
  `info`, until `last-reviewed` records the review. Both are new, optional
  metadata keys; MG206 checks that they are dates, and MG115 accepts them.
  `check --today` overrides the current date; WebAssembly callers supply it as
  `today` in the workspace input.
- `parseDocument` in the WebAssembly bindings: the content of a MADR or YADR
  document (metadata, options with pros and cons, chosen option, outcome) for
  display.
- The ADR model records descriptions, pros and cons of the considered
  options, and options that are discussed without being listed.
- The demo page shows the ADR as a decision tree beside its source: the
  decision, a line to every option and the chosen path emphasized in the
  color of the status, with findings marked in place. ADR files can be opened with a button or by drag
  and drop and downloaded after editing. The editor wraps lines, numbers them,
  colors the syntax and underlines findings. Colors and type follow <https://adr.github.io>, with
  a light and a dark mode; the page no longer loads web fonts.

## [0.2.0] - 2026-12-22

### Added

- SARIF 2.1.0 output, an additional standardized format beside the JSON
  report: `check --format sarif` for code scanning services and IDEs (with a
  GitHub code scanning example in the README), and `checkDocumentSarif` /
  `checkWorkspaceSarif` in the WebAssembly bindings. Diagnostics become
  results; skipped checks and operational failures become tool
  notifications. The JSON report schema is unchanged.
- In-browser demo page for the WebAssembly bindings
  (`crates/madrguard-wasm/examples/web`), with fixes, a JSON report copy and
  a SARIF download.
- WebAssembly bindings (`crates/madrguard-wasm`) for browsers and Node.js:
  `checkDocument`, `requirements`/`checkWorkspace` for virtual projects,
  `applyFixes`, `rules` and `version`, with TypeScript declarations.
  Configuration is TOML text or an equivalent object; reports have the shape
  of `check --format json`. CI tests them in Node.js and builds `web` and
  `nodejs` packages as workflow artifacts; nothing is published to npm.
- Container image `ghcr.io/ungerts/madrguard` for `linux/amd64` and
  `linux/arm64`, published with each release.
- YADR (YAML ADRs, adr/yadr 0.1.0) support, opt-in with
  `files.formats = ["madr", "yadr"]`: `.yaml`/`.yml` documents are checked by
  the format-independent rules and organization rules, and by new rules
  derived from the YADR schema: MG114 `yadr-syntax`, MG115 `yadr-unknown-key`,
  MG116 `yadr-value-type`, MG117 `yadr-missing-element` and MG602
  `unknown-option-id`. Option IDs come from YAML anchors; `chosen-option.link`
  is resolved through its alias.
- Link checks for YADR: string values are read as Markdown, and their links
  and images are checked by MG301–MG305, with positions in the YAML source.

### Changed

- A document that cannot be read (a YADR document with a YAML syntax error)
  no longer produces findings from format-independent rules; they are
  recorded as skipped checks.
- The message for a YAML file given while YADR is disabled now explains how
  to enable YADR; "no Markdown files found" is now "no ADR files found".
- Core API: `InputFormat::Yadr`, `FormatSyntax::Yaml`, `ParsedDocument::complete`
  and `Linter::format` were added; `UnsupportedFormat::Yaml` was replaced by
  `UnsupportedFormat::YadrNotEnabled`; `FormatSyntax::Markdown` is boxed;
  `Link` and `LinkKind` moved to `links` (still re-exported from
  `formats::madr`).

## [0.1.0] - 2026-12-21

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
- `madrguard.toml` configuration with validation; discovery searches upwards
  from the checked path and stops at the root of the enclosing Git repository.
- Architectural decision records in `docs/decisions`.
- A check that finds no Markdown file exits with code 2; `--allow-empty`
  accepts an empty file set.

[0.6.0]: https://github.com/ungerts/madrguard/releases/tag/v0.6.0
[0.5.1]: https://github.com/ungerts/madrguard/releases/tag/v0.5.1
[0.5.0]: https://github.com/ungerts/madrguard/releases/tag/v0.5.0
[0.3.0]: https://github.com/ungerts/madrguard/releases/tag/v0.3.0
[0.2.0]: https://github.com/ungerts/madrguard/releases/tag/v0.2.0
[0.1.0]: https://github.com/ungerts/madrguard/releases/tag/v0.1.0
