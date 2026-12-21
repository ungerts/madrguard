---
status: accepted
date: 2026-12-21
decision-makers: Tobias Unger
---

# Recognize Justifications by Whole Rationale Words After the Option Title

## Context and Problem Statement

MADR asks for `Chosen option: "X", because ...`. madrlint searches its
rationale keywords as substrings of the whole block, so `was` matches `as`
and `reasonable` matches `reason`, while a keyword before the statement
causes a false report (madrlint issue 40). How should madrguard recognize a
justification?

## Considered Options

* Whole words after the option title, in the statement's paragraph or list
  item, or a list following a trailing colon
* Substring search in the statement block (madrlint behavior)
* Require exactly `because` directly after the option title

## Decision Outcome

Chosen option: "Whole words after the option title, in the statement's
paragraph or list item, or a list following a trailing colon", because it
removes the false positives and negatives of substring matching while
accepting the common phrasings.

Keywords are `because`, `since`, `as`, `rationale`, `reason(s)`, `reasoning`,
`justification`, `justified`, `motivation` and `motivated`. Text inside the
quoted option title is ignored. Reasons listed as further items of the same
list without a keyword do not count.

### Consequences

* Good, because the madrlint issue 40 examples behave as intended.
* Neutral, because the check remains a heuristic and says so in its
  diagnostic; it cannot judge the quality of a reason.
* Bad, because older MADRs that list reasons as sibling list items are
  reported.
