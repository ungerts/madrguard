---
status: accepted
date: 2026-12-28
decision-makers: Tobias Unger
---

# Enforce the Architecture with the Compiler, Clippy and Tests

## Context and Problem Statement

ADRs and `docs/architecture.md` describe the boundaries between crates and
modules. Attention alone protects a rule poorly: a violation that is noticed
late is expensive, and one that is never noticed becomes the pattern for the
next change. The checks need an agreed basis. How are the rules of the
architecture enforced, which source is authoritative for which rule, and who
decides on exceptions?

## Decision Drivers

* Existing boundaries are preserved. A violation is fixed in the code, not by
  weakening a rule.
* The toolchain and existing dependencies come before additional tools.
* People and coding agents follow the same rules and run the same checks.
* GitHub offers no branch protection for this private repository without a paid
  plan.

## Considered Options

* Automatic checks, with a convention for merges and a gate for releases
* Automatic checks, with merges blocked by GitHub
* Documentation and code review only

## Decision Outcome

Chosen option: "Automatic checks, with a convention for merges and a gate for
releases", because it checks rules automatically with the tools the project
already has, and needs neither GitHub Pro nor a public repository.

Changed on 2026-12-31: the repository is public since 2026-12-30, so GitHub can
protect `main`. It accepts changes only through pull requests, and a merge
requires that the architecture checks pass. For all other checks, the convention
still applies.

### Authoritative sources

Each kind of rule has one source. Other documents link to it or, where a test
compares them, mirror it.

| Kind of rule | Source |
|---|---|
| Decisions and reasons | ADRs |
| Permitted dependencies | `RULES` in `crates/madrguard-cli/tests/dependencies.rs`; the crate table in `docs/architecture.md` mirrors it |
| Forbidden APIs | `clippy.toml` of each crate |
| Module rules | `RULES` in `crates/madrguard-cli/tests/module_rules.rs`; `docs/architecture.md` mirrors it |
| Working rules | `AGENTS.md` |

### Module rules

They apply to the production code of the top-level modules of `madrguard-core`.
A module and its own submodules do not count as a cycle.

* `source`, `date` and `text` depend on no other module.
* `diagnostics` depends only on `source`.
* Rule categories do not import each other.
* Four existing cycles are permitted: `config` ↔ `rules`, `formats` ↔ `model`,
  `formats` ↔ `links`, and `formats` → `links` → `model` → `formats`. New
  cycles of any length are forbidden.
* Only one module names each parser crate, and it does not pass the types of the
  crate on: `formats::madr::parser` for `pulldown-cmark`, `formats::yaml` for
  `saphyr-parser` ([issue #54](https://github.com/ungerts/madrguard/issues/54)).

What counts as a dependency:

* Every path in production code counts, not only `use`. Code for tests or a
  feature, such as `cfg(any(test, feature = "x"))`, is production code.
* For a re-export, the module that defines the item counts, also through `lib.rs`
  or `rules`.
* `macro_rules!` and glob imports are forbidden in the production code of the
  core, because the check cannot follow them.

A test of our own checks these rules, with `proc-macro2` as tokenizer. In a trial
([issue #55](https://github.com/ungerts/madrguard/issues/55)), ArchUnitRust 1.0.0
counted test modules as production code and accepted misspelled names.

### Changes and exceptions

* An architecture change is a change that contradicts or replaces an accepted
  ADR, or that changes the crates, their permitted dependencies, the forbidden
  APIs, the binding module rules, or how these are checked.
* A new third-party dependency needs a justification in the pull request, but no
  ADR of its own.
* Only the maintainer decides on exceptions, before the merge. Coding agents
  never add one on their own.
* Since 2027-01-01, a temporary exception for a single place, for example until a
  library has corrected an error, is an entry in
  `crates/madrguard-cli/tests/exceptions/list.toml` with rule, place, reason,
  issue and review date. It is no architecture change; the discussion is in the
  issue.
* A permanent exception, or one for several places, changes the rule itself. It
  needs an ADR that amends or supersedes the existing one. The four permitted
  cycles above are permanent, so they are not in the list.
* Test code may permanently use a forbidden API to prepare what a test needs, for
  example a local server or a file. Each such place is named in the test
  `forbidden_apis`.
* An incomplete exception and one that is not needed fail in the architecture
  checks. An expired one fails only in a workflow of its own after a push to
  `main`, so that the date never holds back a pull request, a release or the
  build of an old tag.
* All changes, including release commits, go through pull requests. Nobody
  pushes to `main` directly.

### Consequences

* Good, because forbidden dependencies and APIs and violated module rules fail
  locally and in CI.
* Good, because a failed check prevents the release of programs and container
  images. Exception since 2026-12-30: failed tests on macOS do not, because macOS
  is supported on a best-effort basis
  ([#46](https://github.com/ungerts/madrguard/issues/46)).
* Neutral, because the permitted cycles stay; the code does not change.
* Good, because GitHub prevents a direct push to `main` (since 2026-12-30) and a
  merge with failed architecture checks (since 2026-12-31,
  [#56](https://github.com/ungerts/madrguard/issues/56)).
* Bad, because GitHub does not prevent a merge if only other checks fail. For
  these, the gate stops the release, not the merge.
* Bad, because the check of the module rules is code of our own to maintain, and
  does not see types that are used without being named.

### Confirmation

| Rule | Confirmed by |
|---|---|
| Permitted dependencies | Test `dependencies` |
| Forbidden APIs | Clippy; the test `forbidden_apis` checks its configuration |
| Releases only with passed checks | `release.yml` calls `checks.yml` before it publishes and starts `container.yml` afterwards; started by hand, `container.yml` calls `checks.yml` itself; the tests on macOS are in `checks-macos.yml` and hold nothing back |
| ADRs | `madrguard check docs/decisions` in CI, for their form; review, for their content |
| Module rules | Test `module_rules` |
| Pull requests | Protection of `main` on GitHub |
| Merges only with passed architecture checks | Protection of `main` on GitHub, which requires the check "Checks / Architecture" from `checks.yml` |
| Temporary exceptions are complete and needed | Tests `architecture_exceptions`, `dependencies`, `module_rules` and `forbidden_apis`; Clippy |
| Temporary exceptions have not expired | `architecture-exceptions.yml`, after a push to `main` |
| Merges only with other passed checks; only the maintainer adds exceptions | Convention and review only |

[How the boundaries are enforced](../architecture.md#how-the-boundaries-are-enforced)
describes the checks and what they cannot see.

## Pros and Cons of the Options

### Automatic checks, with a convention for merges and a gate for releases

* Good, because it works with the repository as it is.
* Bad, because a merge with failed checks remains possible; since 2026-12-31,
  only if the architecture checks pass.

### Automatic checks, with merges blocked by GitHub

* Good, because GitHub refuses a merge with failed checks.
* Bad, because it requires GitHub Pro or a public repository.

### Documentation and code review only

* Good, because there are no checks to maintain.
* Bad, because every rule depends on attention.

## More Information

* [ADR 0002](0002-use-cargo-workspace.md) and
  [ADR 0003](0003-separate-core-from-platform-io.md) define the boundaries of
  the crates.
* The decisions and their discussion are in
  [issue #51](https://github.com/ungerts/madrguard/issues/51).
