---
name: maintain-agents-md
description: Maintains AGENTS.md files, including nested ones. Use when an AGENTS.md is created, changed, extended, shortened, refactored, or revised after a review or new findings. Do not use for implementation tasks that leave every AGENTS.md unchanged.
---

# Maintain AGENTS.md

Run this workflow once per task. Do not start it again for edits made within it.
A change to this skill alone does not require a revision of any AGENTS.md.

## 1. Understand the change

Read the affected AGENTS.md. Name the problem the change solves and the
directories it applies to. If an existing rule already covers it, improve that
rule or change nothing. Do not scan the whole repository or backlog.

## 2. Check the source

Find the authoritative source of the rule. For architecture, read the relevant
ADRs in `docs/decisions/`, including their status and successors. Code, comments
and tests may deviate from the ADRs and do not replace them. Report
contradictions; never settle an architecture decision in an AGENTS.md.

## 3. Choose the target

| Information | Target |
|---|---|
| Working rule for all agents | Root `AGENTS.md` |
| Working rule for one module | Nested `AGENTS.md` |
| Architecture decision | ADR |
| Rule a machine can check | Compiler, linter or test |
| Recurring special workflow | Skill |
| Background | Documentation, linked if needed |
| Independent improvement | Follow-up issue |

If another target fits better, propose it. Change other files only if the task
includes them.

## 4. Edit

Make the smallest useful change. Improve or merge rules before adding new ones.
Write concrete, checkable instructions and link to details. Leave unrelated
sections alone, and keep headings that issues or documents refer to. Rewrite the
whole file only on explicit request.

## 5. Validate

Review the diff:

- Every new rule is necessary, actionable, and neither redundant nor contradictory.
- Referenced files exist. New or changed commands work, run as an agent runs
  them, if that is safe and permitted.
- Architecture, security, quality gates, permissions and stop conditions are not
  weakened unintentionally.
- Required checks and reading are proportional to the change they apply to.

Do not run builds or test suites for changes to instructions only.

## 6. Report

State what changed and why, what was validated or not, and open conflicts. For
larger changes, add the word count before and after. Do not claim unmeasured
effects.

Suggest relevant improvements outside the task as follow-up issues, after a
targeted search for existing ones. Skip trivial observations. Create issues only
with permission, and leave priorities to the maintainer.
