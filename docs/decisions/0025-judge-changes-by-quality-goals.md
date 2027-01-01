---
status: accepted
date: 2026-12-31
decision-makers: Tobias Unger
---

# Judge Changes by Quality Goals

## Context and Problem Statement

Run time and memory of madrguard can be measured, but without agreed goals nobody
can say whether a result is good enough or a defect. Problems with performance were
found by chance ([#59](https://github.com/ungerts/madrguard/issues/59)) or late
([#103](https://github.com/ungerts/madrguard/issues/103)). It is also open when an
optimization is no longer worth its cost. By which goals are performance, security
and robustness judged, and what happens if a change misses them?

## Decision Drivers

* A result can be judged on its own, not only compared with an earlier state.
* It is clear when an optimization is no longer worth its cost.
* Checks in CI do not depend on the speed of the machine.

## Considered Options

* A goal and a limit for each property
* Comparison with an earlier state only

## Decision Outcome

Chosen option: "A goal and a limit for each property", because it tells what is good
enough and from where a result is a defect.

| Property | Goal | Limit |
|---|---|---|
| Run time of the CLI, 200 ADRs | 100 ms | 1 s |
| Memory of the CLI, 1,000 ADRs | 100 MB | 250 MB |
| Language server, analysis after a change with 1,000 ADRs | 500 ms | 1 s |
| Growth | About linear | Clearly more than linear |
| Load on the web service | Every accepted request ends within the request timeout, with bounded memory | No exception |
| Security | The CLI opens no port, requests read no files | No exception |
| Robustness | No crash, no loss of data through `--fix` | No exception |
| Stable results | Every changed finding is in the changelog | No exception |

Start time and the size of the programs have no goal. The values are a start; they
are corrected after the first measurement for a release.

### What follows from a result

| Result of a change | Consequence |
|---|---|
| Better than the goal | No reason for an issue |
| Worse than before, but within the limit | The maintainer accepts or rejects it in the pull request |
| Above the limit | It is not merged |
| Above the limit, but the problem existed before | It is handled as in [Findings outside the current task](../../CONTRIBUTING.md#findings-outside-the-current-task) |

### Measuring

* Checks in CI must not depend on absolute times. Absolute values are only compared
  on the same computer.
* Measured values are kept in [Quality measurements](../quality-measurements.md),
  with commit and computer, because they change and this decision does not.
* Run time and memory of the CLI and the language server are measured before each
  release ([Releasing](../../CONTRIBUTING.md#releasing)).

### Consequences

* Good, because a result can be judged without an earlier state.
* Good, because nobody has to optimize what is better than its goal.
* Bad, because CI cannot check the goals for time. Somebody has to measure.
* Bad, because the values are based on few measurements on one computer.

### Confirmation

State of 2026-12-31. An open issue is named where a check is missing.

| Property | How it is checked |
|---|---|
| Run time of the CLI | Since 2027-01-01, by hand: `scripts/measure-quality.py` compares it with goal and limit ([#177](https://github.com/ungerts/madrguard/issues/177)) |
| Memory of the CLI | Since 2027-01-01, by hand: `scripts/measure-quality.py`, as for the run time ([#177](https://github.com/ungerts/madrguard/issues/177)) |
| Language server | Since 2027-01-01, by hand: `scripts/measure-quality.py`, as for the run time ([#177](https://github.com/ungerts/madrguard/issues/177)) |
| Growth | Not checked yet ([#109](https://github.com/ungerts/madrguard/issues/109)). Core tests only bound the effort of single parts, such as suggestions for broken links |
| Load on the web service | In part: tests in `crates/madrguard-server/tests/service.rs` cover the limits for patterns and globs from both sides, and the timeout of a request whose body never arrives. No test measures the memory of a request. Known to be missed: [#112](https://github.com/ungerts/madrguard/issues/112) |
| Security | Clippy with the `clippy.toml` of each crate, and the tests `forbidden_apis` and `dependencies` ([ADR 0021](0021-enforce-architecture-with-compiler-clippy-and-tests.md)) |
| Robustness | The test in `crates/madrguard-core/src/engine/hostile_input.rs`, tests of the web service with hostile documents, and CLI tests of `--fix`, all with chosen inputs. Not yet: fuzzing ([#47](https://github.com/ungerts/madrguard/issues/47)) |
| Stable results | By hand: `scripts/compare-versions.py` compares the old and the new program; review compares the differences with the changelog ([#130](https://github.com/ungerts/madrguard/issues/130)) |

## Pros and Cons of the Options

### Comparison with an earlier state only

* Good, because no values have to be agreed.
* Bad, because many small losses add up unnoticed.
* Bad, because a problem that has always existed is never found.

## More Information

* The values and the answers are in
  [issue #110](https://github.com/ungerts/madrguard/issues/110).
* [ADR 0020](0020-provide-web-service-as-separate-executable.md) is the source of the
  goal for security.
