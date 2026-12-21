# madrguard robustness assessment

Scope: madrguard 0.1.0, release builds of revision `5bfe868` (fixes for MG-EVAL-001,
-002, -003 and -009) and of the baseline revision `4347f0e`, Windows 10, 11 public MADR
repositories pinned to commits (305 genuine ADRs in 10 real-world repositories, plus 25
madrlint samples), mutation and stress inputs, and a differential comparison with
madrlint 1.1.0. All scores are on the 0 to 5 scale from the evaluation brief and apply
only **within the tested scope** (see README.md, section 16, for what was not tested).

| Score | Meaning |
|---|---|
| 0 | Nonfunctional |
| 1 | Major reliability or correctness problems |
| 2 | Partially functional with significant limitations |
| 3 | Generally functional with identifiable weaknesses |
| 4 | Robust with minor limitations |
| 5 | Excellent behaviour within the tested scope |

## Scores

| Category | Weight | Baseline `4347f0e` | `5bfe868` | Weighted (`5bfe868`) |
|---|---:|---:|---:|---:|
| Parser stability | 20% | 5 | 5 | 1.00 |
| Diagnostic correctness on labelled samples | 25% | 3 | 3 | 0.75 |
| Diagnostic source locations | 10% | 5 | 5 | 0.50 |
| Real-world compatibility | 15% | 3 | 3 | 0.45 |
| Workspace analysis | 10% | 4 | 4 | 0.40 |
| CLI and output reliability | 10% | 3 | **4** | 0.40 |
| Performance and determinism | 10% | 5 | 5 | 0.50 |
| **Overall (all 7 categories scored, full weights)** | 100% | **3.90 / 5** | **4.00 / 5** | |

All seven categories have direct evidence, so the overall score uses the full weights and
no category is left out. The score is a summary of the evidence below, not a measurement
in its own right. The evidence describes revision `5bfe868`, and baseline figures are
given where they differ.

## Evidence per category

### Parser stability: 5

* 0 crashes, 0 panics and 0 timeouts (60 s limit) in 350 per-document runs, 55
  directory runs, 311 document mutations, 16 workspace mutations and 20 adversarial
  stress inputs (`results/mode-a-files.csv`, `results/stress.csv`).
* Adversarial inputs finished in 25 ms to 1.0 s with at most 104 MB peak working set:
  10,000 nested block quotes, 5,000 nested list levels (25 MB), 10,000 nested brackets,
  50,000 backticks, a YAML alias "billion laughs", 10,000 nested YAML flow sequences,
  100,000 YAML keys, a 1 MB single line and a 4 MB table. The slowest was 10,000 links to
  a missing file (1.0 s; one diagnostic per link).
* Invalid UTF-8 is reported as a controlled per-file failure (exit 2). NUL bytes, an
  empty file, a file that is only a BOM, and CR-only line endings are handled.
* All 15 non-semantic mutations (N01 to N15) caused no new diagnostic on any of 8 base
  documents: headings and links inside code blocks and HTML comments, CRLF, BOM, Setext
  headings, closing hashes, Unicode text, Unicode headings with a GitHub-style anchor,
  duplicate-heading `-1` anchors, hard breaks, emphasis in headings, bold option
  titles, and valid cross-document anchors.
* Real documents with difficult structure were parsed correctly: a title hidden in a
  front matter comment (semantic-kernel `0042`), a BOM before front matter
  (semantic-kernel `0044`), very long documents (semantic-kernel `0042`, more than 640 lines),
  tables and nested lists.

Why not lower: no stability defect was observed at either revision.

### Diagnostic correctness on labelled samples: 3

* Manual review of 68 reported diagnostics (`manual-review.md`, done at the baseline
  and re-checked at `5bfe868`): 36 true positives, 10 false positives, 8 ambiguous, 7
  unsupported variants, 7 configuration mismatches. Precision is 78% (36/46) with
  ambiguous findings excluded and 67% (36/54) with them counted as false positives
  (baseline 74% and 64%). The sample was enriched with suspicious findings, so this is a
  lower bound for those rules, not a corpus-wide figure.
* The two false negatives confirmed at the baseline are fixed:
  * a Decision Outcome containing only a subsection produced no MG106 (4 corpus
    documents and fixture R19; MG-EVAL-002). All 4 documents and R19 now get MG106, in
    agreement with madrlint;
  * an empty `Chosen option:` gave MG108 with an empty title instead of MG106 (8 of 8
    M23 mutations, 8 corpus documents; MG-EVAL-003). All now get MG106.
* The 12 new MG106 reports were checked by hand: 1 true positive and 11 unsupported
  variants (option in the next list item or only in a subsection heading). There are
  no false positives among them.
* Of 311 applicable mutations, 301 (97%) gave exactly the expected result and 2 gave the
  expected rule plus diagnostics that the mutation implied. The 8 remaining rows are
  the documented gap G01 (baseline: 293, with 8 misses on M23). Mutation recall on the
  targeted rules is 184 of 184 (baseline 176).
* The false positives fall into a few rules and few root causes: MG601 option matching
  (numbered or labelled references, truncated titles) and MG108 (keyword-only
  justification). Structural, metadata, link and organization rules had no false
  positive in the sample.
* madrguard avoids the known madrlint keyword bug (#40) and anchor bugs (#38). The
  regression fixtures pass 18 of 20 (baseline 16). R15 and R17 still fail
  (`regression-results.csv`; MG-EVAL-004, -011).

Why still 3: the structural rules, including MG106, are now accurate, and no known
false negative remains. But MG601 and MG108 still produce all 10 false positives in the
sample (MG-EVAL-004, -005, -006, -010), and precision with ambiguous findings counted
is 67%. A 4 needs the option-matching and justification fixes.

### Diagnostic source locations: 5

* 3,046 diagnostics validated against the file bytes: 0 problems
  (`results/location-problems.csv`; baseline 3,042, also 0). 2,984 positions have character-based columns that
  match the reported line; 62 workspace diagnostics are file-level by design.
* Every byte span lies on a UTF-8 character boundary. Related locations (for example
  MG502 "already used by") point at existing files.
* LF and CRLF checkouts of all 11 repositories produce identical rule, path, message and
  line:column tuples (`results/mode-e-determinism.csv`).
* Locations in mutated documents match the inserted defects. Unicode text before a
  diagnostic does not shift the columns (N09, N10).

### Real-world compatibility: 3

* Primary corpus, JabRef (87 ADRs, MADR 3/4): 69 ADRs have no finding, and there are 21
  diagnostics on genuine ADRs, mostly true positives and MG601 near misses.
  adr/madr: 19 of 19 ADRs clean.
* MADR 2 and derivative repositories (semantic-kernel, operate-first, Sylius, winery,
  json-schema) produce many findings that are correct per MADR 4 but inapplicable:
  `-` list markers (MG401: 2,122 of 3,046 diagnostics), unheaded context (MADR 1.x),
  "Chosen Alternative", and date-based file names. There is only one profile
  (`madr-4`).
* The settings that matter for adoption exist and work: `list_marker = "consistent"`
  cuts semantic-kernel from about 2,140 to about 500 diagnostics, and `--ignore MG5` turns off the
  organization rules (`results/mode-d-profiles.csv`).
* Templates, indexes and READMEs are linted by default (148 diagnostics; MG-EVAL-007).
* Fixed in `5bfe868`: configuration discovery no longer crosses repository boundaries
  (MG-EVAL-001), which matters for monorepos and vendored repositories.
* New at `5bfe868`: a chosen option written in the list item after `Chosen option:`
  (7 uniffi-rs records) is reported as MG106. Under MADR 4 that is correct, but it is a
  common older layout.

Why 3: excellent for the MADR 4 target format; for anything else, adoption needs
configuration work.

### Workspace analysis: 4

* 16 of 16 workspace mutations were detected as expected: duplicate number (MG502), gap
  (MG504), missing number (MG501), non-Markdown file (MG505), README ignored, numbering
  starting at 3 (MG503), 3-digit number (MG501).
* Mode A (per file) and Mode B (directory) give identical document diagnostics for all
  350 files (`results/mode-a-vs-b.csv`).
* Organization rules agree with madrlint on every pair except reporting conventions:
  madrguard reports the later file of a duplicate pair, and README/index/template files
  are ignored by default.
* Minor: MG502 counts files that already fail MG501 (MG-EVAL-012), and images in the
  ADR directory are flagged (MG-EVAL-016).

### CLI and output reliability: 3

* 308 of 308 output checks passed (`results/mode-c-checks.csv`): valid JSON, a summary
  consistent with the diagnostic list, identical counts across the human, errorformat
  and GitHub Actions formats, no ANSI escapes when output is redirected, empty stderr,
  `-o` file content equal to stdout, and exit codes consistent with `--fail-on`.
* 39 of 39 rule-selection, severity, profile, error-handling and configuration
  discovery cases passed (`results/mode-d-profiles.csv`; baseline 38 of 39). Every
  configuration error exits 2 with a message.
* 0 exit-code mismatches in 350 per-document runs.
* Fixed in `5bfe868`: at the baseline, running madrguard inside a nested repository
  without `--config` checked 0 documents and exited 0 with "All checks passed"
  (MG-EVAL-001, MG-EVAL-009). Discovery now stops at the repository root: the same
  case checks all 89 documents and exits 1. An empty input set now exits 2 with a
  message that names the project root and the configuration file, unless
  `--allow-empty` is given. CLI integration tests cover both.
* Remaining smaller issues: the human summary says "All checks passed" when an input
  failed (MG-EVAL-013), and a relative `--stdin-filename` is resolved against the
  working directory (MG-EVAL-014).

Why 4 (baseline 3): the output machinery is reliable and the CI risk of a green run
without checking anything is fixed. MG-EVAL-013 and -014 keep it from a 5.

### Performance and determinism: 5

* Startup (`--version`): 24 ms median, 27 ms p95 (20 runs).
* Per-document run (1,050 runs including process start): 26.6 ms median, 35.4 ms p95,
  76 ms maximum, 5.7 MB peak working set.
* Directory runs: JabRef (89 documents) 54 ms median; semantic-kernel (80 documents,
  2,139 diagnostics) 65 ms; all 350 documents in one run 164 ms (2,100 documents/s)
  with 24 MB peak working set. The first runs were at most 1.4× slower than the median
  of the repeated runs.
* The baseline figures were the same within noise (26.6 ms median per document, 165 ms
  for all directories).
* madrlint 1.1.0 on the same per-document workload: 412 ms median (JVM start included),
  about 15× slower.
* 33 of 33 determinism comparisons were identical: 3 repeated runs × 2 formats × 11
  repositories, plus LF versus CRLF.

## Coverage and limitations of this assessment

* Platform: Windows 10 and Windows PowerShell 5.1 only. Linux, macOS and the WASM build
  were not exercised at run time.
* Network link checking (`--check-links`) was deliberately not tested against public
  websites. Only the loopback/private-address skip was verified (fixture R18).
* `--fix` was not evaluated.
* Memory figures are the peak working set of the process, read through
  `GetProcessMemoryInfo` after exit. They are exact for the process but include the
  executable image.
* Precision figures come from a 68-item enriched sample drawn at the baseline. They do
  not generalize to the whole corpus.
