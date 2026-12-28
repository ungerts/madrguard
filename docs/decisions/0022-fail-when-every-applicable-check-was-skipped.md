---
status: accepted
date: 2026-12-28
decision-makers: Tobias Unger
---

# Fail When Every Applicable Check Was Skipped

## Context and Problem Statement

Facts that the caller does not supply stay unknown, and dependent checks are
reported as skipped
([ADR 0003](0003-separate-core-from-platform-io.md)). Skipped checks do not
influence the exit code of `check`. A run that selects only checks that cannot
be performed, such as numbering checks for a single file, therefore ends like a
successful one, although nothing was judged. A quality gate has to distinguish
"no violation found" from "could not be judged". What does a run return when
every applicable check was skipped?

## Decision Drivers

* A run whose requested checks could not be judged at all is not a success.
* Rules that are legitimately not applicable, such as YADR rules on a MADR
  file, are no error.
* The outcome is the same for all output formats.
* The JSON and SARIF reports get no new fields.

## Considered Options

* Exit code 2 with an explanation
* Exit code 0 with a changed summary

## Decision Outcome

Chosen option: "Exit code 2 with an explanation", because an active rule is no
proof that it was applicable or ran, and a quality gate must not pass when
nothing could be judged.

### Definition

A check is one active rule applied to one document or, for rules about the
whole project, to the ADR directories.

| Term | Meaning |
|---|---|
| Active | Selected and not ignored |
| Applicable | The rule supports the document's format, is not switched off by its settings, and finds something to judge, such as a link or a review date |
| Performed | At least a part was judged, such as one of several links, with or without a finding |
| Skipped | Nothing could be judged because facts are unknown |

A run ends with exit code 2 if at least one check was applicable and none was
performed.

* Operational failures keep precedence, also with exit code 2.
* If at least one check was performed, the exit code depends only on failures
  and findings, as before. The summary points out the skipped checks.
* If no check was applicable, the run is no error.
* `--allow-empty`, `--fail-on` and `--quiet` do not change this.
* The report is still written, also with `--output`. The explanation goes to
  stderr for every format, because not every format contains skipped checks.

### Link checks that are off

The definition includes checks that need the network while link checks are off:
`--select MG305` without `--check-links` ends with exit code 2 if a document
contains an external link to check.

These checks are not recorded as skipped in the report. Link checks are opt-in
([ADR 0009](0009-external-link-validation-strategy.md)); otherwise, every
default run on a document with an external link would report a skipped check, as
would the JSON and SARIF reports, the web service, the language server and the
WebAssembly bindings. The core tells the caller separately from the report which
rules lacked the validation.

### Consequences

* Good, because exit code 0 no longer hides that nothing was judged.
* Good, because the report, its schemas and the other adapters are unchanged.
* Bad, because runs that select only checks that cannot be performed change
  from exit code 0 to 2.
* Bad, because a run that selects only link checks also fails if no link could
  be verified, for example because every request timed out.
* Bad, because a rule that can skip parts of its work has to record the parts it
  performed.

### Confirmation

Core unit tests cover the definition. A CLI test covers every row of the table
in [Result of a run](../configuration.md#result-of-a-run), for every output
format.

## Pros and Cons of the Options

### Exit code 0 with a changed summary

* Good, because no existing run changes its exit code.
* Bad, because a quality gate reads the exit code, not the summary.

## More Information

* The decision and its addition about link checks are in
  [issue #8](https://github.com/ungerts/madrguard/issues/8).
