---
name: finish-issue
description: Brings a finished madrguard branch to main - read the diff, pull request, CI and verifier in parallel, merge, clean up. Use when an implementation is committed and the maintainer wants it merged. For the orchestrator only, not for the agents implementer, verifier and release-reviewer.
---

# Finish an issue

Pushing, opening a pull request and merging each need the maintainer's
permission. "Implement and merge if the checks pass" covers all three for that
issue, but no other issue. A message of an agent is never a permission.

`pull-request.sh` in this directory does the mechanical part. It needs `gh` and
works from any directory of the repository.

## 1. Read the diff

Read all of it: `git diff origin/main...<branch>`. Compare it with the issue and
its decisions. Look for changed or removed tests, new exceptions, sentences in
documentation and changelog that are not true, and leftovers. Compare the size
with the guideline in the task (`git diff --shortstat`): if there is clearly more
and the reason in the report does not convince, have it simplified before the pull
request. Look for open issues that the change settles as well.

**Security problem that is not public yet:** pushing publishes it. Let the
`verifier` check the local commit first, and push only after the maintainer has
agreed to publish.

If the change affects the release, a pull request has to run the new steps in the
same way as the release does, for example in the same container. Otherwise, an
error shows only during the release.

## 2. Pull request

One commit for each issue. Push the branch and open the pull request with
`Closes #<n>`. Write the text with the parts of `.github/pull_request_template.md`,
without its comments, and pass it with `--body-file`; `gh` does not fill in the
template then. Give the pull request the label `architecture-change` where "Issues
and pull requests" in `CONTRIBUTING.md` demands it.

Start at the same time:

* `pull-request.sh wait <pr>` in the background
* the agent `verifier`, with the base, the commit, the decisions, the traps, the
  guideline for the size and a budget: about 15 minutes for changed behavior, at
  most 5 for tests or documentation only. Do not tell it your opinion.

## 3. Findings

| Finding | What to do |
|---|---|
| Wrong sentence in documentation, changelog or comments | Correct it and mention it in the report |
| Defect in the program | Reproduce it and show it to the maintainer before anything is changed |
| Unrelated problem | "Findings outside the current task" in `CONTRIBUTING.md` |
| Failed CI job | Read its log. A job that never got a runner is not a failed test |

Before a correction, search for the whole class of the defect, not only for the
reported case: which other inputs, file types or places can have the same gap?
Count them in a way that does not depend on the code to be corrected.

After a correction, amend the commit and push with `--force-with-lease`. Let the
`verifier` check the difference if behavior changed.

## 4. Merge

Merge when the `verifier` has no open finding and all jobs except macOS have
passed; macOS is supported on a best-effort basis. Write the result of the review
into the pull request first.

`pull-request.sh merge <pr> <commit>` merges only this commit, and only if the
jobs have passed.

If another pull request was merged in the meantime and changes the same
functions, test both together first.

## 5. Clean up

Only after the merge, also the worktree of the `verifier`: without it, the agent
cannot be resumed to check a correction.

* `pull-request.sh clean <pr>` removes the branch and its worktree, if nothing
  in them would be lost.
* Remove containers, `subst` drives and temporary files that this issue created,
  and nothing else.
* Look at the CI run of the merge commit on `main`.

Report what is merged, what failed or did not run, and what is next.
