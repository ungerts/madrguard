# Migrating from madrlint

madrguard covers the rules documented in madrlint's
[RULES.md](https://github.com/adr/madrlint/blob/main/RULES.md) with its own
rule IDs. This page maps the two and lists intentional differences and
remaining gaps.

## Rule mapping

| madrlint | madrguard | Notes |
|---|---|---|
| MADR01a | MG101 `missing-title` | Also reports an empty title. |
| MADR01b | MG102 `missing-context` | Same accepted headings. |
| MADR01c | MG103 `missing-considered-options` | Same accepted headings. |
| MADR01d | MG104 `missing-decision-outcome` | |
| MADR02 | MG105 `empty-section` | The title is not checked (missing sections are reported by MG102–MG104). |
| MADR03a | MG106 `missing-chosen-option` | Also accepts `Selected alternative:` and `We chose option` (MADR 4 development template). |
| MADR03b | MG107 `chosen-option-not-first` | |
| MADR04 | MG108 `missing-justification` | Whole-word matching after the option title (fixes madrlint issue 40); adds `since`, `reasons`, `justified`. |
| MADR05 | MG109 `multiple-titles` | |
| MADR06 | MG110 `heading-level` | |
| MADR07a, MADR07b | MG111 `misplaced-subsection` | A section with only a wrong level is reported once (by MG110). |
| MADR08a | MG112 `title-not-first` | |
| MADR08b | MG113 `section-order` | |
| MADR11 | MG305 `broken-external-link` | Opt-in (`--check-links`); only 404/410 are violations; other failures are skipped checks. |
| MADR12a | MG301 `missing-local-target` | Case-sensitive on every platform. |
| MADR12b | MG302 `invalid-anchor` | Also HTML `id`/`name` anchors. |
| MADR12c | MG303 `missing-root-relative-target` | `/path` is root-relative on every platform. |
| MADR12d | MG304 `nonportable-path` | Drive letters, UNC, `file:`, `~/`, backslashes. |
| MADR21 | MG201–MG205 | Syntax, duplicate keys, trailing whitespace, line length and empty values are separate rules. MG206 adds MADR metadata type checks. |
| MADR31 | MG401 `list-marker` | Configurable; fixable. |
| MADR41a | MG503 `numbering-start` | Configurable start numbers. |
| MADR41b | MG504 `numbering-gap` | Can be disabled. |
| MADR42 | MG505 `unexpected-file` | `organization.ignore` replaces `.madrlintignore`. |
| MADR43 | MG502 `duplicate-number` | Compares numbers numerically. |
| MADR44 | MG501 `invalid-filename` | Configurable number width. |
| – | MG114–MG117 | New; YADR syntax, unknown keys, value types and missing elements. |
| – | MG207 `review-due` | New; reports decisions whose `review-date` is reached. |
| – | MG208 `missing-required-metadata`, MG209 `metadata-policy-violation` | New; project-specific policies in `[[metadata.fields]]`. |
| – | MG402 `trailing-whitespace` | New; fixable. |
| – | MG601 `unknown-chosen-option` | New semantic check. |
| – | MG602 `unknown-option-id` | New semantic check for YADR. |

## Options

| madrlint | madrguard |
|---|---|
| `-n 11`, `--no-warn MADR11` | `--ignore MG305` or `[lint] ignore` |
| `-o FILE`, `-O` | `--output FILE`, `--force` |
| `--output-format errorformat` | `--format errorformat` (default is `human`) |
| `--output-format github-actions` | `--format github-actions` |
| `-q` | `-q` |
| `-r DIR` | `--root DIR` |

## Behavioral differences

* Exit code `1` means findings at or above `--fail-on`; unreadable or
  unsupported input exits with `2` (madrlint uses `1`).
* External links are not checked unless requested.
* Root-relative links behave the same on all operating systems.
* Directories are checked recursively; organization rules apply per
  directory containing ADRs.

## Gaps

* yamllint checks beyond trailing spaces, line length, empty values and
  duplicate keys (for example indentation style, spaces around colons and
  hyphens, document start markers) are not implemented.
* Undefined reference-style links (`[text][missing]`) are not reported.
