---
status: proposed
date: 2026-12-23
decision-makers: Tobias Unger
---

# Provide GitLab Code Quality as an Additional Output Format

## Context and Problem Statement

GitHub shows findings through workflow annotations or SARIF
([ADR 0014](0014-provide-sarif-output.md)). GitLab imports SARIF as a security
report and only if the job succeeds, which conflicts with exit code 1 for
violations. How should findings appear in GitLab merge requests while the job
still acts as a quality gate?

## Decision Drivers

* Exit codes must not depend on the output format.
* The `Report`, the JSON schema and the SARIF output must stay stable.
* The CLI and the WebAssembly bindings should share one mapping.
* A finding that only moves within a file must not appear as new.

## Considered Options

* A native GitLab Code Quality format
* SARIF for GitLab as well
* An external converter from the JSON report

## Decision Outcome

Chosen option: "A native GitLab Code Quality format", because GitLab uploads
Code Quality reports regardless of the job result, so output format and quality
gate stay independent, and users need no further tool.

* `output::gitlab::GitlabReport` in the core maps the `Report`, like the SARIF
  mapping. It writes only the fields that GitLab processes.
* `error` maps to `major`, `warning` to `minor` and `info` to `info`.
  `critical` and `blocker` are not used: no ADR finding is that severe.
* The fingerprint is a 128-bit FNV-1a hash of path, rule ID, message and a
  running number for identical findings, without the position. FNV-1a needs no
  dependency; the hash identifies findings and has no security purpose.
* Paths are relative to the Git repository. The CLI prepends the project
  root's path within the repository; the WebAssembly functions cannot know it
  and return project-relative paths.
* Findings about a whole file are placed on line 1.
* Skipped checks are left out. The CLI prints operational failures to stderr
  and exits with 2, because the format can only express violations.

### Consequences

* Good, because findings appear in the merge request while exit codes 0, 1
  and 2 keep their meaning.
* Good, because the engine, the rules and the other formats are unchanged.
* Bad, because the fingerprint algorithm must stay stable: changing it, or the
  wording of a message, makes existing findings look new once.
* Bad, because renaming a file makes its findings look new.

### Confirmation

Core unit tests cover the mapping and pin a fingerprint. CLI tests check the
fields GitLab requires, repository-relative paths and the exit codes. Rendering
in GitLab itself is not tested automatically.

## More Information

* [GitLab Code Quality report format](https://docs.gitlab.com/ci/testing/code_quality/)
* [GitLab report artifacts](https://docs.gitlab.com/ci/yaml/artifacts_reports/)
