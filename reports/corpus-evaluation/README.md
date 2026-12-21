# madrguard real-world corpus evaluation

Black-box evaluation of the madrguard CLI against public MADR decision records. It was
done in two steps on 2026-12-21:

1. **Baseline:** revision `4347f0ec94b1` (madrguard 0.1.0). The implementation was not
   changed during this step. It found 19 issues (`findings.md`).
2. **Re-evaluation after fixes:** revision `5bfe8689d132` fixes MG-EVAL-001, -002, -003
   and -009. All phases except Acquire were re-run with the same corpus and harness.

**All result files in this directory reflect revision `5bfe868`.** Where a number
changed compared with the baseline, the report gives both. The raw baseline results are
kept locally under `target/corpus-evaluation/results-baseline-4347f0e/`.

Files in this directory:

| File | Content |
|---|---|
| `README.md` | This report |
| `robustness-assessment.md` | Scores per category, with evidence (baseline and after the fixes) |
| `findings.md` | Prioritized backlog (P0 to P3) with reproduction steps and fix status |
| `manual-review.md`, `manual-review.csv` | 68 diagnostics reviewed at the baseline, with their status at `5bfe868`, plus a review of clean documents for false negatives |
| `corpus-manifest.json` | Repositories, pinned commits, counts, exclusions, licenses |
| `results-summary.json` | Aggregated results of all phases |
| `rule-statistics.csv` | Diagnostics per repository, rule and file class |
| `performance.csv` | Timing and memory statistics |
| `regression-fixtures/`, `regression-results.csv` | 20 minimal fixtures for known madrlint problems and new findings, with results for madrguard and madrlint 1.1.0 |

The harness is `scripts/evaluate-corpus.ps1`. Raw outputs, logs, clones and mutated files
are under `target/corpus-evaluation/` (ignored by Git), and no third-party document is
committed. The fixtures are small synthetic documents written for this evaluation.

---

## 1. Executive summary

* **Corpus:** 11 public repositories pinned to commits: 10 real-world projects with
  **305 genuine ADRs**, plus madrlint's 25 sample files (including 2 invalid fixtures).
  350 Markdown files in total. Primary corpus: JabRef (87 ADRs).
* **Stability:** 0 crashes, 0 panics and 0 timeouts in 350 per-document runs, 55
  directory runs, 311 document mutations, 16 workspace mutations and 20 adversarial
  inputs (deep nesting, YAML alias bombs, multi-megabyte files, invalid UTF-8). This
  held for both revisions.
* **Output:** 308 of 308 output-consistency checks and 33 of 33 determinism
  comparisons passed. All 3,046 diagnostic locations matched the source bytes. Results
  were identical for LF and CRLF checkouts and for per-file versus per-directory runs.
* **Diagnostics:** 3,046 in total (baseline 3,042), 2,861 of them on genuine ADRs. 70%
  are a single style rule (MG401, `*` versus `-` list markers) in repositories that
  consistently use `-`. On the primary JabRef corpus, 69 of 87 ADRs have no finding.
* **Accuracy (labelled sample, 68 findings reviewed at the baseline):** 35 true
  positives, 12 false positives, 8 ambiguous, 6 unsupported variants, 7 configuration
  mismatches. Precision was 74% (64% if ambiguous findings count as false positives).
  The fixes resolved 2 of the 12 false positives. At revision `5bfe868` the sample
  precision is 78% (36/46), or 67% counting ambiguous findings as false positives. The
  remaining false positives come from MG601 (option matching) and MG108 (justification
  heuristic).
* **Defects found and fixed in `5bfe868`:**
  1. **MG-EVAL-001 (P1):** configuration discovery crossed Git repository boundaries,
     so a nested repository could check **0 documents and exit 0**. The search now
     stops at the enclosing repository root.
  2. **MG-EVAL-009 (P2):** an empty input set exited 0. It now exits 2, and
     `--allow-empty` opts out.
  3. **MG-EVAL-002 (P1):** a Decision Outcome containing only a subsection produced no
     MG106 (4 corpus documents). It is now reported.
  4. **MG-EVAL-003 (P1):** an empty `Chosen option:` gave MG108 with an empty title. It
     is now MG106 (8 corpus documents).

  Of the 12 new MG106 reports, 1 is a document with no chosen option at all. The other
  11 name the option outside the `Chosen option:` statement: in the next list item or
  only as a subsection heading. Both layouts deviate from the MADR template, and
  madrlint flags the same documents.
* **Open defects:** no P0 or P1 remains. The open P2 issues are option matching
  (MG-EVAL-004, -005), the MG108 heuristic (-006), templates linted by default (-007),
  and older MADR versions and date-based names (-008).
* **Performance:** 26.6 ms median per document including process start, and all 350
  documents in 164 ms in one run (about 2,100 documents/s, 24 MB peak). madrlint 1.1.0
  needs 412 ms median per document.
* **Differential with madrlint 1.1.0:** 476 of 570 (file, rule) pairs agree, and every
  disagreement has an identified cause. The 4 madrguard false negatives of the baseline
  now agree with madrlint. None of the remaining disagreements is a madrguard false
  negative.
* **Overall robustness score: 4.00 / 5** (baseline 3.90; all categories scored).
* **Recommendation:** ready for a **preview/beta release for MADR 4 repositories,
  including use as a CI gate**. Before advertising madrguard as a drop-in replacement
  for madrlint on older or derivative MADR repositories, address the P2 compatibility
  items.

## 2. Evaluation environment

From `target/corpus-evaluation/manifests/environment.json` (re-evaluation):

| Item | Value |
|---|---|
| madrguard | 0.1.0, revision `5bfe8689d132` (baseline `4347f0ec94b1`), worktree clean except untracked `prompt.txt`, `scripts/`, `reports/` |
| Binary | `target/release/madrguard.exe`, SHA-256 `a9e484e584ac3156f438e78aaa07744b10b50119a29c4dc5f9b7063e4b9bda03` (baseline `43b025cd82e6…8fa0`) |
| Build | `cargo build --workspace --release`, rustc 1.100.1 |
| Tests | `cargo test --workspace`: all tests passed at both revisions (252 at `5bfe868`) |
| OS | Windows 10 Pro 10.0.19045 (64-bit) |
| CPU / RAM | Intel Core i7-1185G7 (8 logical processors), 31.7 GB |
| Shell | Windows PowerShell 5.1.19041; git 2.43.0.windows.1 |
| Configuration | an empty `madrguard.toml` passed with `--config` (built-in defaults), and `--root` set to each repository root |
| Profile / rules | `madr-4` (the only profile); all 32 rules enabled |
| Network | no external link checking (`--check-links` never used, `links.network = false`) |
| Timeout | 60 s per invocation (process killed when exceeded) |
| madrlint | 1.1.0 official `madrlint.jar` (SHA-256 `9e47feff…0683`), Temurin OpenJDK 25.0.2, `-n11` (link check off) |

## 3. Corpus inventory

All repositories were retrieved on 2026-12-21 with `git fetch --depth 1` of the pinned
commit, with `core.autocrlf=false` (files exactly as committed) and a sparse checkout
that excludes `.github/`, `.claude/`, `.vscode/` and `.devcontainer/`. Nothing in them
was executed or modified (`working_tree_modifications = 0` for all).

| Repository | Branch | Commit | Commit date | ADR directory | License | Format | Markdown files | Genuine ADRs | Excluded from ADR count |
|---|---|---|---|---|---|---|---:|---:|---|
| JabRef/jabref (primary) | main | `5600665c5a` | 2026-12-21 | `docs/decisions` | MIT | MADR 3/4 | 89 | 87 | adr-template.md, index.md |
| adr/madr | develop | `0aeec91ad7` | 2026-12-04 | `docs/decisions` | MIT OR CC0-1.0 | MADR 4 (reference) | 21 | 19 | adr-template.md, index.md |
| adr/madrlint | main | `deb2451371` | 2026-12-18 | `madr-samples` | MIT | linter samples | 25 | 0 (fixtures) | all 25 (samples; 0-s-a.md and 0000-random-ass.md are invalid fixtures) |
| microsoft/semantic-kernel | main | `f63e0ed871` | 2026-12-18 | `docs/decisions` | MIT | MADR 3 derivative | 80 | 77 | README.md, adr-template.md, adr-short-template.md |
| Sylius/Sylius | 2.3 | `59f48eda11` | 2026-12-21 | `adr` | MIT | MADR 2 derivative, date names | 28 | 26 | _readme.md, _template.md |
| winery/winery | main | `f0a77f72e8` | 2026-09-26 | `docs/adr` | Apache-2.0 | MADR 1.x/2.x | 36 | 34 | index.md, template.md |
| operate-first/blueprint | main | `fd0131b25f` | 2023-04-26 | `adr` | GPL-3.0 | MADR 2 | 23 | 22 | template.md |
| mozilla/application-services | main | `adaa20c7c1` | 2026-12-21 | `docs/adr` | MPL-2.0 | MADR 2 | 13 | 11 | README.md, template.md |
| mozilla/uniffi-rs | main | `2e66b4d8e0` | 2026-12-21 | `docs/adr` | MPL-2.0 | MADR 2 | 12 | 10 | README.md, template.md |
| openshift/lvm-operator | main | `97902da568` | 2026-12-19 | `docs/decisions` | Apache-2.0 | MADR 4 | 14 | 12 | adr-template.md, index.md |
| json-schema-org/json-schema-spec | main | `f9686d09df` | 2026-12-21 | `adr` | BSD-3-Clause | MADR 3, date names | 9 | 7 | README.md, template.md |
| **Total** | | | | | | | **350** | **305** | |

Inclusion criteria: public repositories with a MADR-style ADR directory, at least 7
records, and an OSI-approved license. The repositories were chosen to cover MADR 1.x to
4 and different numbering schemes: the four required repositories plus seven found
through GitHub search for MADR markers ("Chosen option", "Considered Options").

Exclusion criteria: templates, indexes and READMEs are **not counted** as ADRs, but they
**are** linted (they sit in the ADR directories). Their diagnostics are reported
separately as file class `non-adr`. No document was excluded because it was difficult.
Full SHAs are in `corpus-manifest.json`.

## 4. Tested CLI features

| Feature | Covered by |
|---|---|
| `--version`, `--help`, `check --help`, `rules`, `rules --format json/markdown`, `explain` | baseline, Mode D |
| `check <file>` (Mode A) and `check <dir>` (Mode B), several directories in one run | Run, Performance |
| Output formats `human` (with `-v`), `json`, `errorformat`, `github-actions`; `-o` with and without `--force`; `-q` | Mode C, Performance |
| `--select` / `--ignore` by ID, prefix, name and lowercase ID; `--fail-on error/warning/info` | Mode D |
| Configuration: `[severity]`, `[style] list_marker`, `[organization] require_contiguous_numbers`, unsupported profile, unknown key, unknown rule | Mode D |
| Configuration discovery and root selection (`--config`, `--root`, nested Git repository) | Mode D |
| Empty file set and `--allow-empty` (new in `5bfe868`) | CLI integration tests |
| stdin with and without `--stdin-filename` | Mutations, Mode D |
| Error handling: missing path, non-Markdown file, existing output file, unknown subcommand | Mode D |
| `--check-links` | only the loopback/private-address skip (fixture R18); no public network |
| `--fix` | not tested |

## 5. Test methodology

The harness `scripts/evaluate-corpus.ps1` runs these phases, each also on its own with
`-Phase`:

1. **Acquire:** clone at the pinned commits and write the manifest.
2. **Environment:** build, hash the binary, record versions and rules.
3. **Run:**
   * Mode B: one run per ADR directory in all formats.
   * Mode C: output checks (JSON validity, summary versus list, counts across formats,
     exit code versus `--fail-on`, no ANSI escapes, empty stderr, `-o` equals stdout).
   * Location validation: every span checked against the file bytes; line and column
     recomputed in characters and in bytes.
   * Mode A: one run per file, and a comparison of Mode A with Mode B for
     document-scoped rules.
4. **Profiles (Mode D):** 39 cases of rule selection, severity, style options, invalid
   configuration, error handling and configuration discovery.
5. **Determinism (Mode E):** 3 identical runs per repository and format, and a
   comparison with a CRLF checkout of the same commits.
6. **Performance:** 20 startup runs; per directory 1 first run plus 4 repeated runs; 3
   runs per document; 3 runs over all directories in one process. Timing uses a
   `Stopwatch` around process start and exit. Memory is the peak working set from
   `GetProcessMemoryInfo`.
7. **Mutations:** 26 semantic mutations (M01 to M26), 15 non-semantic ones (N01 to N15)
   and 1 documented gap (G01). They are applied to 8 real documents from 5 repositories
   and fed through stdin with `--stdin-filename`, so the clones stay untouched. 8
   workspace mutations run on copies of two ADR directories. 20 synthetic stress inputs.
8. **Differential:** madrlint 1.1.0 runs per file (document rules) and per directory
   (organization rules). Rules are mapped to madrguard IDs, and the presence and count
   of each (file, rule) pair is compared.
9. **Regressions:** 20 fixtures for known madrlint problems and new findings, checked
   against `expected.json` with both tools.
10. **Summary:** aggregation into this directory.

Manual validation is described in section 9 and in `manual-review.md`. Every
disagreement in the differential testing was classified by hand (section 12), at both
revisions.

Reproduce:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\evaluate-corpus.ps1 -Java <path to Java 25 java.exe>
```

Three defects were found in the harness during the baseline run and fixed: a stdin BOM
injected by PowerShell, the German decimal separator in CSVs, and relative
`--stdin-filename` paths. The phases affected were re-run, and all reported numbers come
from the corrected harness (see the end of `findings.md`).

## 6. Aggregate results

| Measure | `5bfe868` | Baseline `4347f0e` |
|---|---|---|
| Repositories / genuine ADRs / Markdown files | 11 / 305 / 350 | same |
| Diagnostics (directory runs, all files) | 3,046 (errors 274, warnings 2,772, infos 0) | 3,042 (errors 262, warnings 2,780) |
| Diagnostics on genuine ADRs | 2,861 | 2,857 |
| Per-document runs | 350: exit 1 on 230 files, exit 0 on 120, exit 2 on 0 | same |
| Operational failures / crashes / timeouts | 0 / 0 / 0 | same |
| Exit-code mismatches (exit versus findings and `--fail-on`) | 0 | 0 |
| Output checks (Mode C) | 308 of 308 passed | same |
| Location problems | 0 of 3,046 (2,984 character-based positions, 62 file-level) | 0 of 3,042 |
| Mode A versus Mode B differences | 0 | 0 |
| Profile and error-handling cases (Mode D) | **39 of 39 passed** | 38 of 39 (configuration discovery failed: MG-EVAL-001) |
| Determinism comparisons (Mode E) | 33 of 33 identical (including LF versus CRLF) | same |
| Mutations (311 applied) | **301 as expected**, 2 expected plus implied diagnostics, 8 documented gap (G01) | 293 as expected, 2 plus implied, 8 missed MG106 (M23), 8 gap |
| Workspace mutations | 16 of 16 as expected | same |
| Stress inputs | 20: 0 panics, 0 timeouts, 1 controlled failure (invalid UTF-8) | same |
| Regression fixtures | **18 of 20 pass**; R15 and R17 fail (MG-EVAL-004, -011) | 16 of 20 (also R14, R19) |

What changed in the diagnostics: +12 MG106 and −8 MG108. Eight empty-title MG108
reports became MG106 (semantic-kernel `0001`; uniffi-rs `0000`, `0002` to `0007`), and
four subsection-only outcomes are newly reported (semantic-kernel `0018`, `0047`,
`0067`; application-services `0008`). No other diagnostic changed.

Genuine ADRs with no finding: 101 of 305. Ignoring the style rules MG401 and MG402:
113 of 305 (baseline 114; one semantic-kernel ADR had only style findings before the
new MG106).

## 7. Results per repository

Revision `5bfe868`. Rows that changed from the baseline are marked.

| Repository | Docs checked | Diagnostics | Errors | Warnings | On genuine ADRs | Clean ADRs | Clean ADRs, MG4xx ignored |
|---|---:|---:|---:|---:|---:|---:|---:|
| JabRef/jabref | 89 | 31 | 3 | 28 | 21 | 69 / 87 | 70 |
| adr/madr | 21 | 10 | 3 | 7 | 0 | 19 / 19 | 19 |
| adr/madrlint (samples) | 25 | 32 | 19 | 13 | n/a | n/a | n/a |
| microsoft/semantic-kernel (changed: was 2,136) | 80 | 2,139 | 114 | 2,025 | 2,100 | 0 / 77 | 1 |
| Sylius/Sylius | 28 | 194 | 47 | 147 | 184 | 0 / 26 | 0 |
| winery/winery | 36 | 144 | 30 | 114 | 109 | 5 / 34 | 9 |
| operate-first/blueprint | 23 | 155 | 10 | 145 | 154 | 5 / 22 | 5 |
| mozilla/application-services (changed: was 85) | 13 | 86 | 18 | 68 | 80 | 1 / 11 | 2 |
| mozilla/uniffi-rs (changed: 7 MG108 became MG106) | 12 | 33 | 14 | 19 | 29 | 0 / 10 | 0 |
| openshift/lvm-operator | 14 | 30 | 4 | 26 | 21 | 2 / 12 | 6 |
| json-schema-org/json-schema-spec | 9 | 192 | 12 | 180 | 163 | 0 / 7 | 1 |

Interpretation:

* **JabRef (primary):** of 21 diagnostics on ADRs, 2 are MG113 true positives, 2 are
  MG402 true positives, and 17 come from the chosen-option rules (MG601, MG108). Those
  are partly true positives (typos and abbreviated option titles) and partly false
  positives (MG-EVAL-005, MG-EVAL-006, MG-EVAL-010). The remaining 10 diagnostics are on
  `index.md` and `adr-template.md`. JabRef `0047` writes its option title in doubled
  quotes (`""A" and "B""`). The fix commit also parses that form correctly, so it still
  has no finding.
* **adr/madr:** all ADRs clean. The 10 diagnostics are on `index.md` (navigation page,
  3), the official `adr-template.md` (MG204 ×3) and example images (MG505 ×4).
* **semantic-kernel:** 1,637 of 2,139 are MG401 (`-` markers used throughout); with
  `list_marker = "consistent"` the total drops to about 500. The rest are mostly
  genuine MADR deviations: missing sections and chosen-option statements, invalid
  `{...}` front matter values, duplicate numbers and a numbering gap.
* **Sylius and json-schema:** date-based file names (MG501, MG502, MG503) and MADR 2
  derivative headings. Configuration mismatch or unsupported variant.
* **winery:** MADR 1.x layout (unheaded context, "Chosen Alternative"). Unsupported
  variant.

## 8. Findings per rule

Revision `5bfe868`: diagnostics over all files, on genuine ADRs, and the number of
repositories with at least one diagnostic. The assessment column summarizes the manual
review and the differential testing.

| Rule | Name | All | Genuine ADRs | Repos | Assessment |
|---|---|---:|---:|---:|---|
| MG101 | missing-title | 7 | 4 | 4 | true positives |
| MG102 | missing-context | 40 | 25 | 11 | true positive for MADR 3/4; unsupported variant for MADR 1.x/2 short forms; config mismatch on index files |
| MG103 | missing-considered-options | 53 | 42 | 11 | true positives |
| MG104 | missing-decision-outcome | 37 | 26 | 11 | true positives |
| MG105 | empty-section | 18 | 18 | 4 | true positives |
| MG106 | missing-chosen-option | 67 (was 55) | 66 | 8 | true positives; the baseline false negatives for subsection-only and empty statements are fixed (MG-EVAL-002, -003) |
| MG107 | chosen-option-not-first | 1 | 1 | 1 | true positive |
| MG108 | missing-justification | 41 (was 49) | 39 | 9 | mixed: true positives, ambiguous (rationale in the next paragraph), false positives (MG-EVAL-006); empty titles no longer reported here |
| MG109 | multiple-titles | 13 | 13 | 4 | true positives |
| MG110 | heading-level | 16 | 14 | 3 | true positives; repeats in multi-decision documents (MG-EVAL-017) |
| MG111 | misplaced-subsection | 0 | 0 | 0 | not triggered; not covered by a mutation |
| MG112 | title-not-first | 1 | 1 | 1 | true positive |
| MG113 | section-order | 7 | 7 | 3 | true positives |
| MG201 | front-matter-syntax | 2 | 0 | 1 | true positive (template placeholders); mutations M04 and M06 detected |
| MG202 | front-matter-duplicate-key | 0 | 0 | 0 | mutation M05 detected |
| MG203 | front-matter-trailing-whitespace | 31 | 31 | 1 | true positives |
| MG204 | front-matter-line-length | 30 | 17 | 4 | true positives per rule; noisy on the official template |
| MG205 | front-matter-empty-value | 68 | 65 | 2 | true positives (empty `consulted:` and similar) |
| MG206 | metadata-value-type | 38 | 37 | 2 | true positives (`{...}` mappings, non-ISO dates) |
| MG301 | missing-local-target | 6 | 1 | 5 | true positives (including template placeholders) |
| MG302 | invalid-anchor | 0 | 0 | 0 | an independent check found all 29 in-document anchors valid; mutations M13 and M25 detected |
| MG303 / MG304 | root-relative / nonportable | 0 | 0 | 0 | mutations M14 and M15 detected |
| MG305 | broken-external-link | n/a | | | not run (network disabled) |
| MG401 | list-marker | 2,122 | 2,031 | 9 | true positive per default; configuration mismatch for `-` repositories |
| MG402 | trailing-whitespace | 350 | 348 | 6 | true positives (sampled and cross-checked independently) |
| MG501 | invalid-filename | 30 | 26 | 3 | true positive per MADR; configuration mismatch for date names |
| MG502 | duplicate-number | 19 | 13 | 4 | true positives; minor issue with invalid names (MG-EVAL-012) |
| MG503 / MG504 | numbering start / gap | 1 / 2 | | | true positives |
| MG505 | unexpected-file | 10 | 0 | 3 | true positive (`update-readme.sh`, `test.txt`); ambiguous for images (MG-EVAL-016) |
| MG601 | unknown-chosen-option | 36 | 33 | 7 | mixed: mostly true positives (near misses); false positives for numbered or labelled references and truncation (MG-EVAL-004, -005) |

Most problematic rules: **MG601** and **MG108** (all remaining false positives in the
sample). **MG401** produces the most noise, but only through its default setting. MG106
was the rule with false negatives at the baseline; no MG106 false negative is known at
`5bfe868`.

## 9. False-positive analysis

The manual review of 68 findings was done at the baseline (`manual-review.md`; the
`status_5bfe868` column records what changed). It found 12 false positives:

| Root cause | Count in sample | Rules | Finding | Status |
|---|---:|---|---|---|
| Chosen option referred to by list number or label (`1. X`, `(3)`, `Option 1 - X`, `(D) X`) | 5 | MG601, MG108 | MG-EVAL-004 | open |
| Title extraction: cut at the first comma, prefix before the quoted title | 3 | MG601 | MG-EVAL-005 | open |
| Empty title (option on the next line, list item or heading) reported as missing justification | 2 | MG108 | MG-EVAL-003 | **fixed**: now MG106; 1 true positive, 1 unsupported variant (option in the next list item) |
| Justification without a keyword (`, mostly to ease testing`) | 1 | MG108 | MG-EVAL-006 | open |
| Nested option groups taken as options | 1 | MG601 | MG-EVAL-010 | open |

At `5bfe868` the sample has 36 true positives and 10 false positives (7 unsupported
variants): precision is 78% with ambiguous findings excluded, or 67% if they count as
false positives.

Not counted as false positives:

* **8 ambiguous findings:** the rationale is in the following paragraph or list; an MG110
  repeat; images flagged by MG505; MG502 against an invalid file name.
* **7 configuration mismatches:** templates and indexes linted (MG-EVAL-007);
  `-` list markers; date-based names.
* **7 unsupported variants (6 at the baseline):** MADR 1.x/2 wording, `Chosen options:`,
  and (new at `5bfe868`) a chosen option written in the list item after
  `Chosen option:`.

No false positive was found for the structural rules MG101 to MG106, MG109, MG112 and
MG113, the metadata rules, the link rules or the organization rules.

The 12 MG106 reports that are new at `5bfe868` were checked by hand:

| Documents | Layout | Classification |
|---|---|---|
| semantic-kernel `0001` | `Chosen option:` with nothing after it | true positive |
| uniffi-rs `0000`, `0002` to `0007` (7) | `Chosen option:`, then the option as the next list item or heading | unsupported variant (the MADR template puts the title in the statement); madrlint reports MADR04 |
| semantic-kernel `0018`, `0047`; application-services `0008` | the option only as a subsection heading of the Decision Outcome | unsupported variant; madrlint agrees |
| semantic-kernel `0067` | several `Chosen option` statements, each under its own subsection (multi-decision record) | unsupported variant; madrlint agrees |

None is a false positive under the MADR 4 template. Teams that use the list-item layout
would need to restate the option in the statement or ignore MG106 for those files. The
layout could be accepted as a compatibility variant together with MG-EVAL-011
(`Chosen options:`).

All 15 non-semantic mutations produced no new diagnostic on all
8 base documents at both revisions (no false positives from code blocks, HTML comments,
Setext headings, Unicode, CRLF or BOM).

## 10. False-negative analysis

| Source | Baseline `4347f0e` | `5bfe868` |
|---|---|---|
| Review of 10 random clean genuine ADRs | 0 false negatives (`manual-review.md`) | unchanged (these documents get the same result) |
| Differential testing (madrlint-only pairs, classified) | 4 false negatives: Decision Outcome with only a subsection (semantic-kernel `0018`, `0047`, `0067`; application-services `0008`); MG-EVAL-002 | **0**: all four are now reported and agree with madrlint |
| Mutation M23 (empty `Chosen option:`) | 8 of 8 missed as MG106; MG108 with an empty title instead; MG-EVAL-003 | **8 of 8 detected** |
| Fixtures R14, R16, R19 | fail | **pass** |
| Mutation G01 (undefined reference link) | not detected (documented gap; MG-EVAL-018) | unchanged |
| All other semantic mutations (M01 to M22, M24 to M26) | detected on every applicable base document | unchanged |

Recall on the mutation set for the targeted rules is now **184 of 184 (100%)**
(baseline 176 of 184, 96%). This counts the 184 applicable mutations with an expected
rule (M01 to M26) and leaves out the gap G01. It is recall on synthetic, single-defect
mutations of real documents, not on naturally occurring defects.

## 11. Mutation-testing results

Base documents (8): JabRef `0002`, `0006`, `0027`; adr/madr `0013`, `0015`; lvm-operator
`0011`; winery `0021`; operate-first `0006`. Mutations that could not be applied to a
document (for example, there is no front matter to break) are recorded as "not
applicable" (25 cases) and excluded from the counts. Details are in
`target/corpus-evaluation/results/mutations.csv`.

| Group | Mutations | Applied | As expected | Notes |
|---|---|---:|---:|---|
| Structure (M01 to M03, M16 to M18, M24) | title, outcome, empty context, heading level, second H1, order, chosen option not first | 56 | 56 | |
| Front matter (M04 to M08) | malformed YAML, duplicate key, unclosed, empty value, bad date | 24 | 24 | in 2 cases (M06, M07) also implied MG2xx/MG1xx diagnostics |
| Links (M09 to M15, M25, M26) | broken link, missing file, image, reference link, anchor, root-relative, drive letter, cross-document anchor, case mismatch | 67 | 67 | |
| Style (M19, M20) | `-` marker, trailing space | 15 | 15 | |
| Semantics (M21 to M23) | renamed option, embedded keywords (madrlint #40), empty statement | 22 | **22** | baseline 14: M23 failed 8 of 8 (MG-EVAL-003, fixed) |
| Non-semantic (N01 to N15) | must not add diagnostics | 119 | 119 | |
| Gap (G01) | undefined reference link | 8 | 0 detected | documented gap |
| Workspace (W00 to W07) | duplicate, gap, no number, non-Markdown, README, start at 3, 3 digits | 16 | 16 | |

Stress inputs (`results/stress.csv`): all 20 completed in 25 ms to 1,036 ms with at most
104 MB peak working set. None panicked or timed out. Invalid UTF-8 gives a controlled
failure ("file is not valid UTF-8", exit 2).

## 12. Differential-testing results

madrlint 1.1.0 (official jar, Java 25, `-n11`). Document rules were run per file,
because madrlint's directory mode runs only the organization rules. Pairs are
(file, mapped rule). The MADR21 front matter checks map to the MG201 to MG205 group;
MG206, MG402 and MG601 have no madrlint equivalent and are excluded.

| Agreement | `5bfe868` | Baseline |
|---|---:|---:|
| Both report | 476 | 480 |
| Both report, count differs | 4 | 4 |
| madrguard only | 34 | 26 |
| madrlint only | 56 | 52 |
| **Total** | **570** | **562** |

The 4 former false negatives moved to "both". The 8 documents whose statement has no
title are now reported as MG106 by madrguard and as MADR04 (missing rationale) by
madrlint. Before the fix both tools reported a missing rationale there. So 8 agreeing
pairs became 8 "madrguard only" and 8 "madrlint only" pairs: a different rule for the
same defect.

Classification of the 90 disagreements and 4 count differences at `5bfe868` (all
reviewed by hand):

| Cause | Pairs | Who is right |
|---|---:|---|
| madrlint matches keywords inside words (#40), so it misses MG108 | 16 | madrguard (some of these are madrguard false positives of MG-EVAL-005/006: JabRef `0036`, `0056`, `0062`) |
| `Chosen option:` without a title in the statement: madrguard MG106, madrlint MADR04 (semantic-kernel `0001`, uniffi-rs `0000`, `0002` to `0007`; 8 documents × 2 pairs) | 16 | equivalent: different rule for the same defect |
| Non-ADR files (JabRef index and template) linted by madrguard | 5 | configuration difference |
| madrlint MG501 on README/index/template (madrguard ignores them by default) | 15 | configuration difference |
| MG502 reporting convention (madrlint reports every file of a duplicate group, madrguard the later ones) | 14 | equivalent |
| Different rule for the same defect (madrguard MG106 versus madrlint MADR04, MG105 versus MADR03a, MG109 versus MADR06) | 9 | equivalent |
| madrlint YAML style checks (yamllint braces and colons) without a madrguard equivalent | 7 | by design |
| madrlint: BOM before front matter breaks parsing (semantic-kernel `0044`) | 2 | madrguard |
| madrlint: bold heading and table rows taken as sections (semantic-kernel `0032`) | 2 | madrguard |
| madrlint: wrong slug for `#appendix-a-pre-built-orchestrations` (semantic-kernel `0071`) | 1 | madrguard |
| madrlint: URL with braces taken as a local path (operate-first `0018`) | 1 | madrguard |
| madrguard: `Outcomes` section with only reference definitions is empty (operate-first `0014`) | 1 | madrguard (the section renders empty) |
| madrguard: MG110 per occurrence, MG110 for an extra section (semantic-kernel `0041`, `0050`, `0062`) | 3 | equivalent; MG-EVAL-017 |
| madrlint MG505 on `.markdownlint.yml` (madrguard skips dotfiles) | 1 | configuration difference |
| madrguard MG106 where madrlint is silent (semantic-kernel `0009`) | 1 | madrguard (no chosen option stated) |
| ~~Decision Outcome with only a subsection~~ | 0 (baseline 4) | fixed (MG-EVAL-002); both tools agree |

madrlint's exit code was 0 on all 350 runs, including the 196 runs that reported
violations. This contradicts its README; it was fixed upstream after 1.1.0
(adr/madrlint#24).

Regression fixtures for the madrlint issue themes (`regression-results.csv`):

| Theme (madrlint issue or changelog) | Fixtures | madrguard `5bfe868` | madrlint 1.1.0 |
|---|---|---|---|
| Rationale keywords inside words (#40) | R01 to R05 | correct (MG108 on all four violations, MG107 on R03) | wrong on R01, R02, R04 and R05 (no MADR04) |
| Justification as a list after `because:` | R06 | correct (no MG108) | correct |
| Cross-document anchors, GitHub slugs, duplicate headings (#38) | R07 to R10 | correct | 4 false positives on R07; R10 reported as an anchor error instead of a missing file |
| Non-ASCII text (#39) | R11 | correct | correct |
| Missing files: link, image, reference definition | R12 | correct (3 × MG301) | 2 of 3 |
| Exit code on violations (#24) | R13 | exit 1 | exit 0 |
| Empty chosen option | R14 | **correct (MG106)**; baseline failed | MADR04 |
| Numbered option reference | R15 | fails (MG601; MG-EVAL-004, open) | correct |
| Option in a nested list item | R16 | **MG106**; baseline MG108 with empty title | MADR04 |
| `Chosen options:` | R17 | fails (MG106; MG-EVAL-011, open) | correct |
| Loopback link with `--check-links` | R18 | skipped, not reported | not run |
| Decision Outcome with only a subsection | R19 | **correct (MG106)**; baseline no diagnostic | MADR03a (correct) |
| BOM before front matter | R20 | correct | 2 false positives |

## 13. Performance measurements

Revision `5bfe868`, release binary, 60 s timeout, 0 timeouts in all runs. Durations
include process creation (Windows). From `performance.csv`:

| Measurement | Runs | Median | p95 | Max | Throughput | Peak working set |
|---|---:|---:|---:|---:|---:|---:|
| Startup (`--version`) | 20 | 23.6 ms | 27.1 ms | 30.1 ms | | 4.3 MB |
| One document per process (all 350 files × 3) | 1,050 | 26.6 ms | 35.4 ms | 76.2 ms | 38 docs/s | 5.7 MB |
| JabRef directory (89 docs), repeated | 4 | 54.1 ms | 61.2 ms | 61.2 ms | 1,644 docs/s | 8.8 MB |
| JabRef directory, first run | 1 | 72.0 ms | | | | 8.7 MB |
| semantic-kernel directory (80 docs, 2,139 diagnostics) | 4 | 64.6 ms | 83.4 ms | 83.4 ms | 1,239 docs/s | 14.3 MB |
| All 11 directories in one run (350 docs) | 3 | 164.2 ms | 180.0 ms | 180.0 ms | 2,132 docs/s | 23.8 MB |
| madrlint 1.1.0 jar, one document per process | 350 | 411.8 ms | 462.0 ms | 542.8 ms | 2.4 docs/s | not measured |

* The baseline run gave the same picture: 26.6 ms median per document and 165 ms for
  all directories. The fixes have no measurable performance effect.
* First runs were up to 1.4× slower than the median of the repeated runs (file system
  cache). The largest gaps were application-services (42 ms versus 31 ms) and JabRef
  (72 ms versus 54 ms).
* An earlier baseline run, made with a corrupted aggregation (since fixed), showed
  single outliers of 0.8 s and 4.4 s. They did not reappear in later runs and are
  attributed to system noise (for example on-access scanning). They are not used.
* Network latency is not included in any measurement (link checking disabled).

## 14. Robustness scores

| Category | Weight | Baseline | `5bfe868` |
|---|---:|---:|---:|
| Parser stability | 20% | 5 | 5 |
| Diagnostic correctness on labelled samples | 25% | 3 | 3 |
| Diagnostic source locations | 10% | 5 | 5 |
| Real-world compatibility | 15% | 3 | 3 |
| Workspace analysis | 10% | 4 | 4 |
| CLI and output reliability | 10% | 3 | **4** |
| Performance and determinism | 10% | 5 | 5 |
| **Weighted overall** | | **3.90 / 5** | **4.00 / 5** |

All categories are scored, with the full weights. The evidence for each score, and why
diagnostic correctness stays at 3 despite the fixes, is in `robustness-assessment.md`.

## 15. Prioritized improvement backlog

See `findings.md` for reproduction commands, expected and actual results, root causes,
fixes and regression tests.

| ID | Priority | Title | Status |
|---|---|---|---|
| MG-EVAL-001 | P1 | Configuration discovery crosses Git repository boundaries (silent 0-document pass) | **Fixed** in `5bfe868` |
| MG-EVAL-002 | P1 | Decision Outcome with only a subsection: no MG106 | **Fixed** in `5bfe868` |
| MG-EVAL-003 | P1 | Empty chosen option reported as MG108 with an empty title instead of MG106 | **Fixed** in `5bfe868` |
| MG-EVAL-004 | P2 | MG601 false positives for numbered or labelled option references | open |
| MG-EVAL-005 | P2 | Chosen-option title cut at a comma; prefixed quoted titles not found | open |
| MG-EVAL-006 | P2 | MG108 accepts only keyword justifications | open |
| MG-EVAL-007 | P2 | Templates, indexes and READMEs linted with document rules by default | open |
| MG-EVAL-008 | P2 | No older-MADR profile, no date-based numbering | open |
| MG-EVAL-009 | P2 | Empty input set exits 0 | **Fixed** in `5bfe868` |
| MG-EVAL-010 to -019 | P3 | Nested option groups, plural statement, MG502 on invalid names, misleading "All checks passed", relative `--stdin-filename`, `--config` root, images and MG505, MG110 repeats, undefined reference links, message polish | open |

There is no P0 finding, and no P1 finding remains open.

## 16. Limitations and untested behaviour

* **Platform:** Windows 10 only. Linux and macOS (path handling, case sensitivity of
  MG301 on case-sensitive file systems) and the `wasm32` build were not exercised at
  run time. The `wasm32` build was compile-checked for `5bfe868`.
* **Network:** `--check-links` (MG305) was not tested against public websites, as
  required by the brief. Only the private-address skip was checked (R18).
* **`--fix`:** not evaluated.
* **MG111** (misplaced subsection) was neither triggered by the corpus nor covered by a
  mutation.
* **Labelled sample:** 68 findings, reviewed at the baseline and enriched with
  suspicious rules. The sample was not re-drawn for `5bfe868`; only the status of its
  findings was updated, and the 12 new MG106 reports were checked separately. Precision
  does not generalize. Recall figures apply only to synthetic mutations.
* **madrlint comparison:** release 1.1.0 only. Several madrlint problems listed here are
  fixed on madrlint's main branch but unreleased (#24, #38, #39).
* **Corpus bias:** MADR 4 is represented by JabRef, adr/madr and lvm-operator; MADR 2
  derivatives dominate the diagnostic counts.
* **Timing:** single machine, process-level timings that include Windows process
  creation; no isolation from background load beyond repetition.

## 17. Recommendation regarding release readiness

**Revision `5bfe868` is ready for a preview or beta release (0.x) targeting MADR 4
repositories, including use as a CI gate. Address the P2 compatibility items before
advertising madrguard as a drop-in replacement for madrlint on older or derivative MADR
repositories.**

Rationale:

* The engine is robust: no crash, hang or nondeterminism in more than 2,000 invocations
  per evaluation run, including adversarial input. Locations are exact. Output formats
  are consistent. It is about 15× faster than madrlint per document. On MADR 4
  repositories (JabRef, adr/madr) the diagnostics are mostly correct.
* The baseline had two ways for a CI run to pass without the documents being checked
  or the defect being reported: a nested repository checking 0 documents with exit 0
  (MG-EVAL-001, -009), and a missing chosen option not being reported (MG-EVAL-002,
  -003). Both are fixed and covered by tests. The corpus, mutation, fixture and
  differential results confirm the fixes without side effects.
* The remaining P2 items determine how much configuration teams need when they adopt
  madrguard, and how noisy MG601 and MG108 are. They do not block a preview.

Next five engineering actions:

1. Normalize option matching: strip ordinals and labels, prefer quoted spans, delimit
   at `because` or the sentence end, handle nested option groups (MG-EVAL-004, -005,
   -010). Add fixture R15 and table-driven tests.
2. Accept a plain clause after the option title as a justification, and document
   whether a following paragraph counts (MG-EVAL-006).
3. Apply the default ignore list (README, index, templates) to document rules, and
   document the adoption settings (`list_marker = "consistent"`, `--ignore MG5`, the
   supported MADR versions) (MG-EVAL-007, MG-EVAL-008).
4. Move the 20 regression fixtures into the workspace test suite (offline). Re-run
   `scripts/evaluate-corpus.ps1` before each release to track diagnostic counts per
   repository.
5. Fix the small CLI issues: no "All checks passed" when an input failed, a relative
   `--stdin-filename` resolved against `--root`, and `Chosen options:` (MG-EVAL-013,
   -014, -011).
