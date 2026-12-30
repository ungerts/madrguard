#!/usr/bin/env bash
# Waits until the named jobs of this workflow run have finished, whatever their
# result, but at most for the given time. The release uses it for macOS, whose
# jobs may fail, wait for a runner or hang without holding the release back.
# `needs` cannot express this: it has no time limit.
#
# Usage: wait-for-jobs.sh <minutes> <job name>...
# Needs GH_TOKEN (actions: read), GH_REPO and GITHUB_RUN_ID. Always succeeds.
set -uo pipefail

limit=$(($1 * 60))
shift

SECONDS=0
while true; do
  # Without an answer from GitHub, all jobs count as unfinished.
  finished=$(timeout 60 gh run view "$GITHUB_RUN_ID" --json jobs \
    --jq '.jobs[] | select(.status == "completed") | "\(.name): \(.conclusion)"') || finished=
  unfinished=()
  for job in "$@"; do
    grep -qF -- "$job: " <<<"$finished" || unfinished+=("$job")
  done
  if [ ${#unfinished[@]} -eq 0 ]; then
    for job in "$@"; do grep -F -- "$job: " <<<"$finished"; done
    exit 0
  fi
  if [ "$SECONDS" -ge "$limit" ]; then
    for job in "${unfinished[@]}"; do
      echo "::warning::$job has not finished in time; the release does not wait for it any longer"
    done
    exit 0
  fi
  sleep "${POLL_SECONDS:-20}"
done
