---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Resolve Links Starting with a Slash Against the Project Root

## Context and Problem Statement

madrlint treats `/path` as an absolute file system path on Linux and macOS,
but as a project-root-relative path on Windows. The same ADR thus produces
different results on different machines. How should madrguard interpret such
links?

## Considered Options

* Always resolve `/path` against the project root
* Always treat `/path` as an absolute file system path
* Keep the platform-dependent behavior

## Decision Outcome

Chosen option: "Always resolve `/path` against the project root", because
this matches how GitHub and most documentation sites render such links, and
results become independent of the operating system.

Machine-specific references (drive letters, UNC paths, `file:` URLs, `~/`
and backslash separators) are reported by MG304. A missing root-relative
target is reported by MG303, with a hint if it looks like an absolute system
path such as `/home/...`.

### Consequences

* Good, because results are identical on Windows, Linux and macOS.
* Good, because link existence is checked case-sensitively everywhere.
* Bad, because `/home/alice/file` is reported as a missing root-relative
  target rather than as an absolute path.
