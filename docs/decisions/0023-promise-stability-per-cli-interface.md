---
status: accepted
date: 2026-12-28
decision-makers: Tobias Unger
---

# Promise Stability per Command-Line Interface

## Context and Problem Statement

CI jobs depend on commands, exit codes and output formats of madrguard. Only
single formats have a statement about their stability
([ADR 0014](0014-provide-sarif-output.md),
[ADR 0017](0017-provide-gitlab-code-quality-output.md)). Semantic Versioning
permits any change before 1.0. What can users rely on until then?

## Decision Drivers

* An update must not break scripts and CI jobs without notice.
* Output for people and the set of rules must be able to improve.
* Contributors need to know which changes require a procedure.

## Considered Options

* Different promises per interface
* No promises before 1.0

## Decision Outcome

Chosen option: "Different promises per interface", because CI jobs already
depend on some interfaces, while others have to stay free to change.

| Interface | Promise |
|---|---|
| Commands, options, aliases (`github`, `warn`) | Kept, or retired with a deprecation |
| Exit codes 0, 1 and 2 | Kept; new special cases are documented |
| TOML keys and defaults | Not changed silently |
| JSON (`schema_version`), SARIF, GitLab, `rules --format json` | Changes only as documented schema changes |
| Rule IDs and names | Never reused |
| Human output, help, verbose output | Not stable |
| Number of findings | May change with new rules; stated in the changelog |

Deprecation means a warning on stderr for at least one minor release before the
removal.

### Consequences

* Good, because users can tell which parts are safe to use in scripts.
* Good, because messages, help and rules can improve without a procedure.
* Bad, because a retired command or option has to be maintained for at least one
  more minor release.
* Bad, because a new rule can still make an existing CI run fail, unless its
  rules are selected individually.

### Confirmation

Reviews compare changes of the command line with
[Stability of the command line](../cli-stability.md), which explains the promises
to users and describes how to retire a command or option.

## More Information

* The decision is in [issue #24](https://github.com/ungerts/madrguard/issues/24).
* The Rust API and the retirement of rules are separate decisions.
