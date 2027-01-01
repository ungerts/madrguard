---
name: create-issue
description: Creates a GitHub issue for madrguard in the project's form, after checking confidentiality, duplicates and evidence. Use when a bug, a gap or a planned change is to become an issue, or to add a finding to an existing one. Do not use to implement an issue.
---

# Create an issue

## 1. May it be public?

Creating an issue publishes it. Do it only if the maintainer asked for it or
has permitted it for this kind of finding.

Stop if it is a security problem as described in `SECURITY.md`: a document,
name, configuration or request that writes, runs, reveals or ends something, or
brings commands into a log. Report it to the maintainer only. Create an issue
after the maintainer has decided, knowing that it is not public yet, that it may
be. Then leave out input that is ready to be copied; sizes and the cause are
enough.

## 2. Is it an issue of its own?

"Findings outside the current task" in `CONTRIBUTING.md` decides between a
correction in the same pull request, an issue of its own, the collective issue
and a mere mention.

Search open and closed issues with several words, such as the command, the
symbol and the symptom:
`gh issue list --state all --limit 20 --search "<words>"`. If one covers the
finding, add a comment with the new evidence instead.

## 3. Check the evidence

Reproduce the problem yourself with the current `main`. State the commit, the
kind of build and the operating system. Mark what others reported and you did
not repeat, and what nobody has tried. Refer to files and symbols, not to line
numbers.

## 4. Write

In English. The forms in `.github/ISSUE_TEMPLATE` are the source for the sections:
`bug.yml` for a bug, `change.yml` for everything else. `gh` does not apply them, so
read the form and write each `label` as a heading (`##`), with what its `description`
asks for. Fill in the fields with `required: true`; leave out others without content.

For a bug, also say how ordinary the case is. Add "Scope and requirements",
"Architectural impact" and "Acceptance criteria" from `change.yml` as far as you know
them. Do not prescribe a solution that is not decided.

If a decision is missing, write the question and the options into the issue and
add the label `needs-decision`. Do not answer it yourself.

Title: imperative, about the result, without the name of a function.

## 5. Create and check

Use the existing labels (`gh label list`): one for the type, one
`priority:P…`, one `area:…`, and `architecture-change` where "Issues and pull
requests" in `CONTRIBUTING.md` demands it. The table in "Findings outside the
current task" there determines the milestone. The maintainer can change both.

Write the text to a temporary file and pass it with `--body-file`, so that the
shell does not change it. Read the created issue once, and add links in related
issues that depend on it.

Report the link, priority and milestone, and what you did not reproduce. Do not
start the implementation.
