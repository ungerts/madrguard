#!/usr/bin/env bash
# The mechanical part of the skill `finish-issue`.
#
#   pull-request.sh wait <pr>            waits until all jobs that count are done
#   pull-request.sh merge <pr> <commit>  merges this commit if they have passed
#   pull-request.sh clean <pr>           removes the merged branch and worktree
#
# Jobs on macOS do not count: it is supported on a best-effort basis. `wait` ends
# with 1 as soon as a job has failed. Changes GitHub only in `merge` and `clean`.
set -euo pipefail

usage() {
  sed -n 's/^#   //p' "$0" >&2
  exit 2
}

# One line for each job of the newest commit: state, tab, name.
jobs_of() {
  gh pr view "$1" --json statusCheckRollup --jq '.statusCheckRollup[] |
    [(if .status == "COMPLETED" then .conclusion else "PENDING" end),
     ((.workflowName // "") + " / " + (.name // .context))] | @tsv'
}

# Prints `pending`, `passed` or `failed` for the jobs on stdin.
judge() {
  local jobs
  jobs=$(grep -vi 'macos' || true)
  if grep -qvE '^(SUCCESS|SKIPPED|NEUTRAL|PENDING)'$'\t' <<<"$jobs" && [ -n "$jobs" ]; then
    echo failed
  # Right after a push, there are no jobs yet, or only some.
  elif ! grep -q 'Test (windows' <<<"$jobs" || grep -q '^PENDING' <<<"$jobs"; then
    echo pending
  else
    echo passed
  fi
}

wait_for_jobs() {
  local jobs result
  # About 60 minutes; a hanging or failing request counts as one attempt.
  for _ in $(seq 1 240); do
    if jobs=$(timeout 30 bash -c "$(declare -f jobs_of); jobs_of $1"); then
      result=$(judge <<<"$jobs")
      if [ "$result" != pending ]; then
        echo "$jobs"
        echo "$result"
        [ "$result" = passed ]
        return
      fi
    fi
    sleep 15
  done
  echo "not finished in time" >&2
  return 1
}

merge() {
  local jobs result
  jobs=$(jobs_of "$1")
  result=$(judge <<<"$jobs")
  if [ "$result" != passed ]; then
    echo "$jobs"
    echo "not merged: $result" >&2
    return 1
  fi
  # Rejected by GitHub if the branch has another commit by now.
  gh pr merge "$1" --merge --match-head-commit "$(git rev-parse "$2^{commit}")"
  git fetch --quiet origin
  git log -1 --format='%H %s' origin/main
}

clean() {
  local state branch head fork worktree
  IFS=$'\t' read -r state branch head fork < <(gh pr view "$1" \
    --json state,headRefName,headRefOid,isCrossRepository \
    --jq '[.state, .headRefName, .headRefOid, .isCrossRepository] | @tsv')
  if [ "$state" != MERGED ] || [ "$fork" != false ]; then
    echo "nothing removed: the pull request is $state, from a fork: $fork" >&2
    return 1
  fi
  if git show-ref --quiet "refs/heads/$branch" && [ "$(git rev-parse "refs/heads/$branch")" != "$head" ]; then
    echo "nothing removed: $branch differs from the merged commit $head" >&2
    return 1
  fi
  worktree=$(git worktree list --porcelain | awk -v ref="branch refs/heads/$branch" '
    /^worktree / { path = substr($0, 10) }
    $0 == ref { print path }')
  if [ -n "$worktree" ]; then
    if [ -n "$(git -C "$worktree" status --porcelain)" ]; then
      echo "nothing removed: $worktree contains changes" >&2
      return 1
    fi
    # The first worktree is the main checkout, which cannot be removed.
    if [ "$worktree" = "$(git worktree list --porcelain | sed -n '1s/^worktree //p')" ]; then
      echo "nothing removed: $branch is checked out in the main checkout" >&2
      return 1
    fi
    git worktree unlock "$worktree" 2>/dev/null || true
    git worktree remove "$worktree"
    echo "removed worktree $worktree"
  fi
  if git show-ref --quiet "refs/heads/$branch"; then
    git branch --quiet -D "$branch"
    echo "removed branch $branch"
  fi
  if [ -n "$(git ls-remote --heads origin "refs/heads/$branch")" ]; then
    git push --quiet origin --delete "refs/heads/$branch"
    echo "removed branch $branch on GitHub"
  fi
}

[[ "${2:-}" =~ ^[0-9]+$ ]] || usage
case "$1:$#" in
  wait:2) wait_for_jobs "$2" ;;
  merge:3) merge "$2" "$3" ;;
  clean:2) clean "$2" ;;
  *) usage ;;
esac
