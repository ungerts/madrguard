---
status: accepted
date: 2026-12-31
decision-makers: Tobias Unger
---

# Retire Rules in Three Steps

## Context and Problem Statement

Configurations name rules by ID or name. An ID or name that no rule has is an
error with exit code 2. Removing or renaming a rule would therefore make every
configuration that names it invalid, without prior notice. No rule has been
removed so far. What happens to an ID or name that is retired?

## Decision Drivers

* Users can adapt their configuration before a rule disappears.
* A configuration never names a removed rule without being told.
* An ID or name in an old configuration or report keeps its meaning.

## Considered Options

* Deprecate, then report as removed
* Remove at once, so that the ID or name is unknown

## Decision Outcome

Chosen option: "Deprecate, then report as removed", because users learn of the
change before it affects them, and afterwards still learn what happened to the
rule.

1. The rule is announced as deprecated in the changelog and in the rule reference
   for at least one minor release. Using it explicitly prints a warning.
2. After the removal, the ID is recognized and reported as removed, with the
   release and a replacement if there is one. It is never silently accepted.
3. IDs and names are never reused.

A renamed rule keeps its ID. Only its old name goes through these steps, with the new
name as the replacement.

A prefix such as `MG` does not name a rule explicitly, so it causes no warning.
Otherwise, the default selection would warn every user.

An ID or name that never existed stays an error. Only the maintainer decides that a
rule is renamed or retired.

There is no code for this yet. It comes with the first rule that is retired; until
then, the program knows neither deprecated nor removed rules. The procedure is in
[Renaming or retiring a rule](../../CONTRIBUTING.md#renaming-or-retiring-a-rule).

### Not decided yet

To be decided with the first retirement:

* Whether a removed ID or name ends the run with exit code 2 or only prints a
  warning.
* Whether `--quiet` suppresses the warnings.

### Consequences

* Good, because no rule disappears without notice.
* Good, because no code is maintained for a case that has not occurred.
* Bad, because a retired rule has to be maintained for at least one more minor
  release, and its ID and name are kept forever.
* Bad, because the first retirement takes more work than later ones.
* Bad, because only the changelog and the rule reference tell those who select rules
  by prefix.

### Confirmation

Review only, until the first retirement. Its code needs tests with a deprecated and
a removed ID in `select`, `ignore` and `[severity]`.

## Pros and Cons of the Options

### Remove at once, so that the ID or name is unknown

* Good, because it needs neither code nor a procedure.
* Bad, because a configuration that was valid fails after an update, and the
  message looks like that for a typing error.

## More Information

* The decision is in [issue #40](https://github.com/ungerts/madrguard/issues/40).
* [ADR 0004](0004-use-static-rule-registry.md) defines the registry of the rules.
* [ADR 0023](0023-promise-stability-per-cli-interface.md) promises that IDs and
  names are never reused, and left the retirement of rules open.
