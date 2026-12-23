---
status: accepted
date: 2026-12-23
decision-makers: Tobias Unger
---

# Report Due Reviews with a Date Supplied by the Caller

## Context and Problem Statement

Decisions should be reconsidered from time to time, and madrguard should
point out those whose review is due. MADR and YADR have no field for this,
and the result depends on the current date, while rules must be pure and
deterministic ([ADR 0003](0003-separate-core-from-platform-io.md)). Where do
the review date and the current date come from?

## Considered Options

* An explicit `review-date` and a current date supplied by the caller
* An explicit `review-date` and a clock in the core
* A maximum age computed from `date`

## Decision Outcome

Chosen option: "An explicit `review-date` and a current date supplied by the
caller", because it keeps the rules deterministic and lets authors decide
per decision whether and when a review makes sense.

* `review-date` is an optional metadata key in MADR and YADR documents.
* `last-reviewed` records a completed review. A review on or after
  `review-date` completes it, so the date need not be deleted and the review
  stays documented.
* The caller records the date in the `Workspace`. Without it, the check is
  skipped, like every check with unknown facts.
* The CLI uses the UTC date, so that results do not depend on the time zone
  of the machine, and `--today` overrides it.
* The finding is an `info`: the passing of time alone must not break builds.

### Consequences

* Good, because existing ADRs produce no new findings.
* Good, because tests and repeated runs can fix the date.
* Bad, because `review-date` and `last-reviewed` are extensions that other
  MADR and YADR tools do not know.
