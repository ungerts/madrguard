# Quality measurements

Measured values for the goals and limits in
[ADR 0025](decisions/0025-judge-changes-by-quality-goals.md), newest first. Compare
absolute values only if they come from the same computer. Name the commit, the
computer, the inputs and what could have distorted the result.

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
