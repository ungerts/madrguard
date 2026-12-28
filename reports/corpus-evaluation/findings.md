# madrguard corpus evaluation: prioritized findings

Evaluation of madrguard 0.1.0 (revision `4347f0e`, release binary). Severity levels follow
the evaluation brief.

**Status update:** revision `5bfe868` fixes MG-EVAL-001, MG-EVAL-002, MG-EVAL-003 and
MG-EVAL-009. Each of those findings now ends with a **Fix** paragraph. The corpus,
mutation, differential and regression phases were re-run on the fixed revision. All
other findings are still open and are described as observed at `4347f0e`; their
reproduction steps still apply at `5bfe868`. The reproduction steps for the fixed
findings describe the baseline behaviour. MG-EVAL-014 was fixed later, without a new
evaluation run.

Severity levels:

* **P0**: crash, data loss, uncontrolled execution, or unusable core functionality
* **P1**: major rule correctness or parser problems
* **P2**: compatibility issues, edge cases, or incomplete functionality
* **P3**: usability, documentation, or minor improvements

**No P0 finding was observed.** There were 350 per-document runs, 55 directory runs,
311 document mutations, 16 workspace mutations and 20 stress inputs. None of them
crashed, panicked or timed out (see `README.md`, sections 6 and 11).

Each finding states whether its root cause was **verified** (in the source or by a
minimal reproduction) or is a **hypothesis**. Repeated manifestations of one problem are
grouped together.

Common variables in the reproduction commands (PowerShell, run from the repository root):

```powershell
$mg   = "target\release\madrguard.exe"
$cfg  = "target\corpus-evaluation\manifests\default.toml"   # empty file: built-in defaults
$fix  = "reports\corpus-evaluation\regression-fixtures"
$repo = "target\corpus-evaluation\repositories"
```

The `regression-fixtures` directory holds the minimal inputs.
`regression-fixtures\expected.json` states the expected result for each one, and
`scripts\evaluate-corpus.ps1 -Phase Regressions` re-checks them all.

## Overview

| ID | Severity | Title | Component | Rule | Status |
|---|---|---|---|---|---|
| MG-EVAL-001 | P1 | Configuration discovery crosses Git repository boundaries; nested repository silently checks 0 documents and passes | CLI: `project.rs` | (all) | **Fixed** in `5bfe868` |
| MG-EVAL-002 | P1 | Decision Outcome that contains only a subsection produces no diagnostic | core: MADR outcome extraction | MG106 | **Fixed** in `5bfe868` |
| MG-EVAL-003 | P1 | Empty chosen option (`Chosen option:` with nothing after it) reported as MG108 with an empty title instead of MG106 | core: outcome extraction | MG106, MG108, MG601 | **Fixed** in `5bfe868` |
| MG-EVAL-004 | P2 | Chosen option referred to by list number or label causes MG601 false positives | core: MG601 matching | MG601, MG108 | Reproduced |
| MG-EVAL-005 | P2 | Unquoted chosen option is cut at the first comma; prefixed quoted titles are not extracted | core: outcome extraction | MG601, MG108 | Reproduced |
| MG-EVAL-006 | P2 | MG108 requires a keyword; plain-clause justifications are false positives | core: MG108 heuristic | MG108 | Reproduced |
| MG-EVAL-007 | P2 | Templates, indexes and READMEs in the ADR directory are linted with document rules by default | CLI defaults, docs | MG1xx, MG2xx, MG301 | Verified (configuration) |
| MG-EVAL-008 | P2 | No support for older MADR (1.x/2.x) wording or date-based file names | profiles | MG102, MG108, MG106, MG5xx | Verified (missing feature) |
| MG-EVAL-009 | P2 | An empty input set exits 0 with only a warning | CLI | (all) | **Fixed** in `5bfe868` |
| MG-EVAL-010 | P3 | Nested option groups are taken as options | core: option extraction | MG601 | Reproduced on corpus |
| MG-EVAL-011 | P3 | `Chosen options:` (plural) is not recognized | core | MG106 | Reproduced |
| MG-EVAL-012 | P3 | Organization rules number files that already fail MG501 | core: workspace | MG502 | Observed |
| MG-EVAL-013 | P3 | Human output says "All checks passed" when an input could not be analyzed | CLI rendering | - | Verified |
| MG-EVAL-014 | P3 | A relative `--stdin-filename` is resolved against the working directory, not `--root` | CLI: `lib.rs` | - | **Fixed** (issue #16) |
| MG-EVAL-015 | P3 | `--config` from another directory silently sets the project root to the configuration directory | CLI: `project.rs` | - | Verified, documented behaviour |
| MG-EVAL-016 | P3 | Images in the ADR directory (MADR reference layout) are reported by MG505 | core: MG505 | MG505 | Observed |
| MG-EVAL-017 | P3 | MG110 repeats for every template-named sub-heading in multi-decision documents | core | MG110 | Observed |
| MG-EVAL-018 | P3 | Undefined reference-style links are not reported | core: links | (none) | Documented gap |
| MG-EVAL-019 | P3 | Small message and UX issues (grammar, closest-option hint, unsupported profile wording) | messages | MG504, MG601 | Observed |

---

## MG-EVAL-001: Configuration discovery crosses Git repository boundaries (fixed)

* **Severity:** P1 (silent pass in CI; the reported result is wrong)
* **Component:** `crates/madrguard-cli/src/project.rs`, `find_upwards` and `load`
* **Rule:** all
* **Reproduction:**

  ```powershell
  & $mg check "$repo\JabRef_jabref\docs\decisions"        # no --config, run from the madrguard checkout
  ```

* **Input:** any Git repository that sits below a directory with a `madrguard.toml`, for
  example a vendored repository, a submodule, a monorepo sub-project, or a CI workspace
  checked out inside another project.
* **Expected:** discovery stops at the nearest `.git` directory (the nested repository is
  the project), and the 89 documents are checked.
* **Actual:** madrguard's own `madrguard.toml` (two levels up) is used. Its
  `files.include = ["docs/decisions/**/*.md"]` does not match the nested path. Output:
  `warning: no Markdown files found to check` followed by
  `All checks passed (0 documents checked).`, **exit 0**.
  (`results/mode-d-profiles.csv`, case "config discovery without --config".)
* **Root cause (verified):** `project.rs:127` calls
  `find_upwards(&start_dir, CONFIG_FILE)`, which walks every ancestor up to the file
  system root. The `.git` lookup (`project.rs:155`) is only a fallback for the *root*,
  not a boundary for the configuration search. The root then becomes the
  configuration's directory, so the include globs are evaluated against the wrong base.
* **Suggested fix:** stop the configuration search at the first directory that contains
  `.git` (directory or file, so worktrees and submodules count), the same way Ruff and
  ESLint flat config behave. Print the configuration in use with `-v`.
* **Regression test:** a CLI integration test with a temporary tree
  `outer/madrguard.toml` and `outer/inner/.git/` plus
  `outer/inner/docs/decisions/0001-x.md`. Running from `outer/inner` must check 1
  document and must not read `outer/madrguard.toml`. Combine it with MG-EVAL-009.
* **Fix (`5bfe868`):** `load` now uses `find_config`. It looks for `madrguard.toml`
  starting at the input path and stops after the first directory that contains a
  `.git` directory or file, so worktrees and submodules count. A configuration above
  the repository root is not used. The fallback for the project root (nearest `.git`,
  else the working directory) is unchanged. The `--config` help, `README.md`,
  `docs/configuration.md` and `CHANGELOG.md` describe the boundary.
* **Verification:** CLI test `config_discovery_stops_at_the_git_repository_boundary`
  covers an outer configuration and an inner repository, run from both directories,
  with `.git` as a directory and as a file. In the corpus re-run, the Mode D case
  "config discovery without --config" checks 89 documents and exits 1 (baseline: 0
  documents, exit 0).

## MG-EVAL-002: Decision Outcome that contains only a subsection produces no diagnostic (fixed)

* **Severity:** P1 (silent false negative on a mandatory MADR element)
* **Component:** core, MADR decision-outcome extraction (MG106)
* **Rule:** MG106
* **Reproduction:**

  ```powershell
  & $mg check "$fix\R19-outcome-only-subsection\docs\decisions\0001-use-x.md" --config $cfg --root "$fix\R19-outcome-only-subsection"
  ```

* **Minimal input:** `## Decision Outcome` followed directly by `### X` and a paragraph,
  with no `Chosen option:` statement.
* **Corpus manifestations:** microsoft/semantic-kernel `0018-kernel-hooks-phase2.md`
  (line 442), `0047-azure-open-ai-connectors.md` (197) and `0067-hybrid-search.md` (509);
  mozilla/application-services `0008-fts-prefix-config.md` (44). madrlint reports
  MADR03a for all four (`results/differential.csv`).
* **Expected:** MG106 "the decision outcome does not name the chosen option".
* **Actual:** no diagnostic of any kind for the outcome (exit 0 for the fixture). The
  `skipped` list is empty, so the check is not even reported as skipped.
* **Root cause:** *hypothesis.* MG106 looks only at the direct body of the Decision
  Outcome section. When the direct body is empty, the section is not reported as empty
  either (MG105), because it has subsections. Neither rule covers the case.
* **Suggested fix:** if the outcome's direct body contains no chosen-option statement,
  report MG106 regardless of subsections. Optionally accept a first subsection heading
  that exactly matches a considered option as the chosen option, and report it as a
  variant (info) instead.
* **Regression test:** core unit test with fixture R19; the expected result is exactly
  one MG106.
* **Root cause (verified while fixing):** the MADR normalization filled
  `DecisionOutcome.text` only from the direct blocks of the section. MG106 reported a
  missing chosen option only when that text was non-empty. An outcome whose content
  was entirely in subsections therefore looked like an empty outcome, and MG105 skips
  sections that have subsections.
* **Fix (`5bfe868`):** the outcome text now also includes the headings and content of
  its subsections, except Consequences and Confirmation, which stay separate fields.
  MG106 also reports an outcome that has only consequences or only a confirmation. The
  chosen-option statement is still read only from the outcome's direct content.
  Accepting a subsection heading as the chosen option was not added; it would be a
  compatibility variant (see MG-EVAL-008).
* **Verification:** core tests `outcome_with_only_subsections_is_reported` and
  `outcome_with_only_consequences_is_reported`. Fixture R19 now passes (exactly one
  MG106). In the corpus, all 4 documents now get MG106 and agree with madrlint
  (`results/differential.csv`).

## MG-EVAL-003: Empty chosen option is reported as MG108 with an empty title (fixed)

* **Severity:** P1 (wrong rule, misleading message; MG601 silently skipped)
* **Component:** core, chosen-option extraction
* **Rules:** MG106 (missed), MG108 (wrongly reported), MG601 (skipped)
* **Reproduction:**

  ```powershell
  & $mg check "$fix\R14-empty-chosen-option\docs\decisions\0001-use-x.md" --config $cfg --root "$fix\R14-empty-chosen-option"
  ```

* **Minimal input:** `Chosen option:` on its own line, followed by a paragraph.
* **Corpus manifestations:** semantic-kernel `0001-madr-architecture-decisions.md`:34;
  uniffi-rs `0000`, `0002` to `0006` and `0007`, where the option follows as a nested
  list item or a `###` heading. The mutation **M23** failed on 8 of 8 base documents
  (`results/mutations.csv`).
* **Expected:** MG106, or, if the option is read from the following list item or
  heading, no MG106 and a normal MG108/MG601 evaluation.
* **Actual:** `MG108: the chosen option `` has no justification`.
* **Root cause:** *hypothesis.* The statement is recognized by its prefix, and an empty
  remainder is accepted as an option title.
* **Suggested fix:** treat an empty, whitespace-only or punctuation-only title as "no
  chosen option" (MG106). Never render an empty title in a message.
* **Regression test:** fixtures R14 and R16, plus a unit test asserting that no
  diagnostic message contains an empty code span (` `` `).
* **Root cause (verified while fixing):** after the `Chosen option:` prefix, title
  extraction accepted an empty remainder as the option title.
* **Fix (`5bfe868`):** a statement whose title contains no letter or digit does not
  count as a chosen option, so MG106 reports it and MG108 and MG601 have nothing to
  check. The option is not read from a following list item or heading: the MADR
  template puts the title in the statement, and this keeps the rule strict. The fix
  also parses titles written in doubled quotes (`""A" and "B""`, JabRef `0047`).
  Without that, the new check would have turned that document into a false MG106.
* **Verification:** core tests `empty_statement_does_not_name_an_option` (MG106) and
  `empty_statement_is_left_to_mg106` (MG108), plus title-extraction and MG601 tests
  for doubled quotes. Fixtures R14 and R16 now pass with MG106, and M23 is detected on
  8 of 8 base documents. In the corpus, the 8 empty-title MG108 diagnostics became
  MG106, no empty title is printed, and JabRef `0047` stays clean. In 7 of those 8
  documents (uniffi-rs) the option follows as a list item or heading. MG106 is correct
  under MADR 4 there, but that older layout is classified as an unsupported variant in
  `manual-review.md`.

## MG-EVAL-004: Chosen option referred to by list number or label (MG601 false positives)

* **Severity:** P2
* **Component:** core, MG601 option matching (and MG108 statement extraction)
* **Rules:** MG601, MG108
* **Reproduction:**

  ```powershell
  & $mg check "$fix\R15-numbered-option-reference\docs\decisions\0001-use-x.md" --config $cfg --root "$fix\R15-numbered-option-reference"
  ```

* **Corpus manifestations (manual review):**
  * operate-first `0019` `"1. Prow's Peribolos"`, `0010` `"2. Standalone Dex ..."`,
    `0017` `"3. GitHub"`, `0018` `"5. ..."`, `0008` `(3)`, `0021` `2)`, `0004`
    `` `(3)` ``, where the whole following sentence also becomes the title
    (MG108 false positive);
  * semantic-kernel `0005` `"3. Event Base Registration (Kernel only)"`;
  * application-services `0001`: options "Option 1 - <title>", chosen "<title>", and
    `0003` `(D) ...`;
  * uniffi-rs `0008` `[Option 1] ...`.
* **Expected:** a reference that consists of the option's list number, or a label plus
  the title, matches that option.
* **Actual:** `MG601 chosen option `1. X` is not among the considered options`.
* **Root cause:** *hypothesis*, confirmed in behaviour: titles are compared after
  normalization, but list ordinals and labels (`N.`, `N)`, `(N)`, `Option N -`,
  `[Option N]`, `(X)`) are not stripped on either side.
* **Suggested fix:** strip a leading ordinal or label from both the considered option
  and the chosen title before comparing. Resolve a pure ordinal (`(3)`, `2)`) to the
  n-th ordered option. Keep MG601 for anything else.
* **Regression test:** fixture R15, and table-driven unit tests for each label form.

## MG-EVAL-005: Unquoted titles cut at a comma; prefixed quoted titles not found

* **Severity:** P2
* **Component:** core, chosen-option extraction
* **Rules:** MG601, MG108 (message quality)
* **Corpus manifestations:** JabRef `0061-jabsrv-reload-via-mtime-polling.md`:37 (title
  `mtime polling,`); JabRef `0056-OCR-engine-selection.md`:38 (title cut before
  "quality, and implementation complexity"); JabRef
  `0036-use-markdown-for-chat-content.md`:28 (`(modified) "Title". In JabRef ...`: the
  whole sentence becomes the title, which produces MG601 and MG108 messages hundreds of
  characters long).
* **Reproduction:**
  `& $mg check "$repo\JabRef_jabref\docs\decisions\0061-jabsrv-reload-via-mtime-polling.md" --config $cfg --root "$repo\JabRef_jabref"`
* **Expected:** the title is the quoted string when one exists anywhere in the statement
  sentence. Otherwise it runs up to `, because` or the sentence end.
* **Actual:** the title ends at the first comma, or is the entire sentence.
* **Root cause:** *hypothesis* from the observed titles: unquoted titles are delimited by
  the first comma, and quote detection requires the quote directly after the colon.
* **Suggested fix:** search for the first quoted span in the statement sentence.
  Otherwise delimit at `, because`, `because` or the sentence end, and cap the echoed
  title at about 80 characters in messages.
* **Regression test:** unit tests for the three statement shapes above.

## MG-EVAL-006: MG108 requires a keyword; plain-clause justifications are false positives

* **Severity:** P2 (heuristic accuracy; the rule is a warning)
* **Component:** core, MG108
* **Corpus manifestations:** JabRef `0062`:26 `..., mostly to ease testing and
  centralize behavior.` is a clear false positive. JabRef `0071`, `0056`, Sylius
  `2022_03_15`, json-schema `2023-04-sva-prefix`, application-services `0003` and others
  give the rationale in the next paragraph or list; these are *ambiguous* under the MADR
  template wording.
* **Expected:** a non-empty clause after the title in the same sentence counts as a
  justification. Whether the next paragraph counts should be documented and optionally
  configurable.
* **Actual:** MG108 is reported unless a keyword (because, since, as, ...) follows.
  Note: madrguard correctly avoids madrlint issue #40 (keywords inside words); fixtures
  R01 to R05 pass.
* **Root cause:** verified by behaviour: keyword-based detection only.
* **Suggested fix:** accept `, <clause>` after the title. Add an option
  `justification = "same-sentence" | "section"` that defaults to the current strict
  reading.
* **Regression test:** add a JabRef-0062-style statement to the MG108 negative tests.

## MG-EVAL-007: Templates, indexes and READMEs are linted with document rules by default

* **Severity:** P2 (main source of noise outside MG401; configuration mismatch)
* **Component:** CLI defaults (`files.include = **/*.md`), documentation
* **Rules:** MG101 to MG104, MG106, MG201, MG204, MG206, MG301, MG601
* **Manifestations:** 148 of the 3,046 diagnostics (3,042 at the baseline) are on non-ADR Markdown files of the real-world repositories (READMEs,
  `index.md`, templates). Examples: the official MADR `adr-template.md` front matter
  (MG204 ×3); the semantic-kernel templates' invalid YAML placeholders (MG201); the
  template link `0005-example.md` (MG301, 4 repositories); the lvm template
  `date: YYYY-MM-DD` (MG206); `{Option N}` (MG601). `organization.ignore` already
  excludes these names, but only from MG5xx.
* **Expected:** names that the organization rules already ignore are not linted as ADRs
  unless the user includes them explicitly.
* **Actual:** document rules run on them.
* **Root cause (verified):** `organization.ignore` applies only to MG5xx, and
  `files.include` matches every `*.md`.
* **Suggested fix:** apply the default ignore list (README, index, `*template*`, files
  starting with `_`) to document rules too, or add `files.exclude` with these defaults.
  Document the setting in `docs/configuration.md`.
* **Regression test:** a CLI test with a directory that contains `README.md`,
  `adr-template.md` and `0001-x.md`; only `0001-x.md` must be checked.

## MG-EVAL-008: No support for older MADR wording or date-based file names

* **Severity:** P2 (compatibility; it explains most findings in winery, Sylius,
  operate-first and json-schema)
* **Component:** profiles (only `madr-4` exists)
* **Manifestations:**
  * winery (MADR 1.x): context as an unheaded paragraph gives MG102 on 19 files, and
    `* *Chosen Alternative: X*` gives MG108 and MG601;
  * operate-first and Sylius: MADR 2 short forms and custom headings;
  * Sylius `YYYY_MM_DD_*.md` gives MG501 ×28; json-schema `YYYY-MM-*.md` gives MG502
    and MG503;
  * `profile = "madr-3"` is rejected with a TOML deserialization message
    (`unknown variant `madr-3`, expected `madr-4``).
* **Expected:** either profiles for MADR 2/3, or a clear statement that only MADR 4 is
  supported, and how to disable the organization rules for date-based naming.
* **Actual:** findings that are correct per MADR 4 but inapplicable to these
  repositories.
* **Suggested fix:** document the supported scope and the opt-out (`--ignore MG5`). Add
  a `numbering = "sequential" | "date"` option. Consider a `madr-2` profile ("Chosen
  Alternative", "Considered Alternatives", unheaded context). Replace the serde message
  with "unsupported profile `madr-3`; supported: madr-4".
* **Regression test:** profile-loading test for the error text, and organization tests
  for date-based names once the option exists.

## MG-EVAL-009: An empty input set exits 0 with only a warning (fixed)

* **Severity:** P2 (together with MG-EVAL-001 it produces a green CI run that checked
  nothing)
* **Component:** CLI (`lib.rs:185`)
* **Reproduction:** `& $mg check "$repo\JabRef_jabref\docs\decisions"` (see
  MG-EVAL-001), or any path whose files are all excluded.
* **Expected:** a non-zero exit (2) when no document was checked, or an opt-in such as
  `--allow-empty`.
* **Actual:** `warning: no Markdown files found to check`, then
  `All checks passed (0 documents checked).`, exit 0.
* **Root cause (verified):** the warning is printed, but the exit code is computed only
  from the diagnostics.
* **Suggested fix:** exit 2 when zero documents are checked and paths were given. Do not
  print "All checks passed" in that case.
* **Regression test:** a CLI test that runs on an empty directory and expects exit 2.
* **Fix (`5bfe868`):** when no Markdown file is found and no stdin input is given,
  `check` exits 2 with `error: no Markdown files found to check`. The message names the
  project root and the configuration in use (or "built-in defaults") and suggests
  checking the paths and `files.include`. "All checks passed" is not printed. The new
  flag `--allow-empty` restores the warning with exit 0, for pipelines that may
  legitimately have nothing to check. This is a breaking change and is listed in
  `CHANGELOG.md`. The exit-code help and `docs/configuration.md` were updated.
* **Verification:** CLI test `no_files_to_check_is_an_error_unless_allowed`. It checks
  exit 2 with the hint, `--allow-empty` with exit 0 and the warning, and
  `--allow-empty --quiet` with empty stderr.

## MG-EVAL-010: Nested option groups are taken as options

* **Severity:** P3
* **Manifestation:** JabRef `0029-cff-export-multiple-entries.md`:34. The considered
  options are grouped under "When exporting:"-style parent items, so the chosen nested
  option is reported by MG601.
* **Suggested fix:** when a top-level option item ends with `:` and has a nested list,
  use the nested items as the options.
* **Regression test:** a unit test with a two-level options list.

## MG-EVAL-011: "Chosen options:" (plural) is not recognized

* **Severity:** P3 (unsupported variant)
* **Reproduction:** fixture R17. Corpus: uniffi-rs `0001-mvp-webidl.md`:40.
* **Actual:** MG106. **Expected:** recognize the plural and check each named option,
  or document it as unsupported.

## MG-EVAL-012: Organization rules number files that already fail MG501

* **Severity:** P3
* **Manifestation:** madrlint `madr-samples`. `0-s-a.md` fails MG501 (1-digit number),
  yet both `0000-*.md` files are reported by MG502 as duplicates of it.
* **Suggested fix:** exclude files that fail MG501 from MG502 to MG504.
* **Regression test:** workspace test with `0-x.md` and `0000-y.md`; expect only MG501.

## MG-EVAL-013: "All checks passed" printed when an input could not be analyzed

* **Severity:** P3
* **Reproduction:**
  `& $mg check "$repo\JabRef_jabref\build.gradle.kts" --config $cfg --root "$repo\JabRef_jabref"`
* **Actual:** `failure: unsupported file type .kts ...`, followed by
  `All checks passed (0 documents checked).` and `1 input could not be analyzed.`,
  exit 2.
* **Expected:** no "All checks passed" line when failures > 0.
* **Regression test:** snapshot test of the human summary with one failure.

## MG-EVAL-014: Relative `--stdin-filename` is resolved against the working directory (fixed)

* **Severity:** P3
* **Reproduction:**
  `Get-Content x.md -Raw | & $mg check - --stdin-filename docs/decisions/0002-x.md --root $repo\JabRef_jabref`
  run from any directory other than the root.
* **Actual:** `error: --stdin-filename lies outside the project root`, exit 2.
* **Root cause (verified):** `lib.rs:141` resolves the path with
  `project::absolute(cwd, p)`. The `--help` example uses a root-relative path, which
  works only when the working directory is the root.
* **Suggested fix:** resolve a relative `--stdin-filename` against `--root` when it is
  given, or document the behaviour.
* **Regression test:** a CLI test that runs from a temporary working directory with
  `--root` set and a relative `--stdin-filename`.
* **Fix (issue #16):** with `--root`, a relative name refers to that root, whatever the
  working directory. Without `--root`, it still refers to the working directory. The
  message for a name outside an explicit root names the root and the resolved path. This
  is a change of behaviour and is listed in `CHANGELOG.md`.
* **Verification:** CLI test `stdin_names_are_relative_to_an_explicit_root`.

## MG-EVAL-015: `--config` from another directory sets the root to that directory

* **Severity:** P3 (documented, but surprising)
* **Reproduction:** `& $mg check "$repo\JabRef_jabref\docs\decisions" --config $cfg`
* **Actual:** `error: ... is outside the project root <work>\manifests; use --root to
  choose another root`, exit 2. The error message names the fix.
* **Suggested fix:** when `--config` points outside the checked paths, take the root from
  the paths (nearest `.git`). At least mention `--root` in the `--config` help text.

## MG-EVAL-016: Images in the ADR directory are reported by MG505

* **Severity:** P3 (ambiguous)
* **Manifestation:** adr/madr itself keeps `0008-example-*.png` and `0013-example.png`
  in `docs/decisions` (MG505 ×4); madrlint reports them as well.
* **Suggested fix:** allow image extensions by default, or document
  `organization.allowed_extensions`.

## MG-EVAL-017: MG110 repeats in multi-decision documents

* **Severity:** P3
* **Manifestation:** semantic-kernel `0050` (5 × "Decision Outcome" at level 4), `0041`
  (4 ×). madrlint reports only the first occurrence. Consider reporting only the first
  template-named heading of each kind, or treating later ones as subsections.

## MG-EVAL-018: Undefined reference-style links are not reported

* **Severity:** P3 (documented gap; mutation G01 produced no diagnostic on 8 of 8 base
  documents)
* CommonMark renders `[text][undefined]` as literal text, so nothing is broken in the
  link graph. A style-level rule ("reference label is not defined") would catch typos.

## MG-EVAL-019: Small message and UX issues

* **Severity:** P3
* MG504: "ADR number 0027 to 0029 are missing" should read "ADR numbers ... are
  missing".
* MG601: add a "closest option" hint. Most MG601 true positives are near misses (typos,
  abbreviations); see the manual review.
* Unsupported profile: serde wording (see MG-EVAL-008).

---

## Problems in madrlint 1.1.0 found during differential testing (for reference)

These are not madrguard defects. They explain most of the "madrlint only" pairs in
`results/differential.csv`:

| Problem | Evidence | Status upstream |
|---|---|---|
| Exits 0 even when violations are found | 196 of 196 runs that reported violations exited 0 (`results/differential-madrlint-exit.csv`) | Fixed after 1.1.0 (adr/madrlint#24, unreleased) |
| Wrong slugs for anchors with punctuation, inline code, non-ASCII, `-1`; anchors into other files checked against the linking file | semantic-kernel `0071`:65 `#appendix-a-pre-built-orchestrations` (valid on GitHub); fixtures R07 (4 false positives) | Fixed after 1.1.0 (#38, unreleased) |
| A UTF-8 BOM before the front matter makes the front matter body text | semantic-kernel `0044`: MADR02 "Empty section detected: status: { accepted }", MADR05 at the real title; fixture R20 | Not reported upstream |
| Table rows treated as empty sections | semantic-kernel `0032-agents.md` (MADR02 ×5) | Not reported upstream |
| URL with braces treated as a local path | operate-first `0018`:47 (`https://chart.googleapis.com/chart?...{...}`) | Not reported upstream |
| Rationale keywords matched inside words | fixtures R01 to R05 pass in madrlint, which is wrong | Open (#40) |
| Document rules are not run in directory mode | directory runs report only MADR4x; per-file runs are needed | By design |

## Problems in the evaluation harness found and fixed during the run

These were defects in the evaluation scripts, not in madrguard. They are listed so that
the earlier intermediate results are not misread:

* Windows PowerShell writes a UTF-8 BOM into redirected stdin when
  `Console.InputEncoding` is UTF-8. This produced 8 false "BOM" mutation failures
  (MG105/MG112) until the harness set a BOM-less input encoding. madrguard handles a real
  BOM correctly, both on disk and through stdin (verified from bash).
* The decimal separator follows the German locale (`30,96`), which corrupted the first
  timing aggregation. The harness now uses the invariant culture.
* A relative `--stdin-filename` made every stdin mutation exit 2 (see MG-EVAL-014). The
  harness now passes absolute paths.
