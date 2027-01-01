# Quality measurements

Measured values for the goals and limits in
[ADR 0025](decisions/0025-judge-changes-by-quality-goals.md), newest first. Compare
absolute values only if they come from the same computer. Name the commit, the
computer, the inputs and what could have distorted the result.

## 2027-01-01, commit `f03f37d`

Measured with `scripts/measure-quality.py`, release build. Windows 10 (10.0.19045); 11th Gen Intel(R) Core(TM) i7-1185G7 @ 3.00GHz, 8 logical processors.
Other programs that were running: a browser, Docker Desktop and small desktop programs, but
no build.

These are the values for 0.6.0. The measured commit differs from the release only in the
version and in documents.

| Measurement | Median | Minimum to maximum | Runs | Goal | Limit | Result |
|---|---|---|---|---|---|---|
| Run time of the CLI, 200 ADRs | 58.7 ms | 55.1 to 75.7 ms | 100 | 100 ms | 1 s | goal reached |
| Memory of the CLI, 1,000 ADRs | 40.6 MB | 40.1 to 40.9 MB | 20 | 100 MB | 250 MB | goal reached |
| Language server, analysis after a change with 1,000 ADRs | 218.4 ms | 210.2 to 584.4 ms | 30 | 500 ms | 1 s | goal reached |

* Input: 200 ADRs with 3.7 KB and 4 links to other ADRs each, none broken; 20 findings (SHA-256 db566a16dd8c).
* Input: 1,000 ADRs with 3.7 KB and 4 links to other ADRs each, none broken; 100 findings (SHA-256 d3f98da338a5).
* Before the counted runs, 3 others, so that the files are in the cache.
* CLI: `madrguard check` with text output to a file; time from the start of the process to its end.
* Memory: peak working set, 1 MB = 1,000,000 bytes.
* Language server: from sending a change of one open ADR to its diagnostics, without the pause for which the server waits after typing.

The slowest change in the language server took 584 ms. The cause was not examined.

In the review before the release, on the same computer, the script was run twice for each
version, in turns:

| Measurement | 0.5.1 | `f03f37d` |
|---|---|---|
| Run time of the CLI, 200 ADRs | 64.1 and 63.9 ms | 62.7 and 64.1 ms |
| Memory of the CLI, 1,000 ADRs | 40.4 and 40.5 MB | 40.6 and 40.6 MB |
| Language server, analysis after a change with 1,000 ADRs | 209.1 and 212.3 ms | 202.3 and 210.4 ms |

## 2027-01-01, commit `56ebbb5`

Measured with `scripts/measure-quality.py`, release build. Windows 10 (10.0.19045); 11th Gen Intel(R) Core(TM) i7-1185G7 @ 3.00GHz, 8 logical processors.
Other programs that were running: a browser, Docker Desktop and small desktop programs, but
no build.

This was a first measurement for 0.6.0. The final one is above.

| Measurement | Median | Minimum to maximum | Runs | Goal | Limit | Result |
|---|---|---|---|---|---|---|
| Run time of the CLI, 200 ADRs | 57.3 ms | 52.1 to 89.6 ms | 100 | 100 ms | 1 s | goal reached |
| Memory of the CLI, 1,000 ADRs | 40.6 MB | 40.2 to 40.9 MB | 20 | 100 MB | 250 MB | goal reached |
| Language server, analysis after a change with 1,000 ADRs | 188.2 ms | 184.9 to 205.9 ms | 30 | 500 ms | 1 s | goal reached |

* Input: 200 ADRs with 3.7 KB and 4 links to other ADRs each, none broken; 20 findings (SHA-256 db566a16dd8c).
* Input: 1,000 ADRs with 3.7 KB and 4 links to other ADRs each, none broken; 100 findings (SHA-256 d3f98da338a5).
* Before the counted runs, 3 others, so that the files are in the cache.
* CLI: `madrguard check` with text output to a file; time from the start of the process to its end.
* Memory: peak working set, 1 MB = 1,000,000 bytes.
* Language server: from sending a change of one open ADR to its diagnostics, without the pause for which the server waits after typing.

A second run directly afterwards gave 53.3 ms, 40.5 MB and 190.6 ms.

Three earlier runs with 60 instead of 30 changes had medians of 193 to 213 ms and single
values up to 396 ms, and the script reported a large spread each time. The number was then
reduced to 30. In a trial, a fixed calculation next to the changes became slower at the
same time as they did, which points to the computer and not to the server, but the cause
was not found. Three later runs with 60 changes on the same computer had medians of 189 to
191 ms and no value above 207 ms.

Do not compare these values with the older ones below: the inputs are different. Those for
the language server came from the test `large_project`, which the script replaces.

## 2026-12-31, commit `4343427`

Windows 10, i7-1185G7. Both series come from the comments in
[issue #110](https://github.com/ungerts/madrguard/issues/110). Do not compare them
with each other: for 2,000 ADRs, they differ by a factor of eight. The comment on the
second series does not describe its 2,000 ADRs, and the cause is not known.

### First values for the goals

Other programs were running, so this is only a rough guide. The ADRs had 4 KB each
and no broken links.

| Measurement | Result | Goal | Limit |
|---|---|---|---|
| 200 ADRs | 52 ms | 100 ms | 1 s |
| 1,000 ADRs | 271 ms | | |
| 2,000 ADRs | 406 ms | | |
| Peak memory, 200 ADRs | 12 MB | | |
| Peak memory, 1,000 ADRs | 37 MB | 100 MB | 250 MB |
| Peak memory, 2,000 ADRs | 66 MB | | |
| One document of 1 MB | 74 ms | | |
| One document of 2 MB | 138 ms | | |
| Language server, change with 1,000 ADRs (`large_project`) | 250 to 425 ms | 500 ms | 1 s |

### Comparison with 0.3.0

From the review before 0.5.0: release builds, 25 runs each, but 6 runs for 2,000 ADRs.

| Measurement | 0.3.0 | `4343427` |
|---|---|---|
| Start (`--version`) | 7.0 ms | 7.2 ms |
| JabRef, 89 ADRs | 43.8 ms | 51.2 ms |
| semantic-kernel, 80 ADRs | 47.1 ms | 57.8 ms |
| 23 ADRs of this project | 17.2 ms | 17.6 ms |
| 2,000 ADRs | 3,255 ms | 3,281 ms |
| Peak memory, 2,000 ADRs | 69 MB | 70 MB |

The two projects of medium size take 17 to 23 % longer, about 10 ms. The cause has not
been examined.
