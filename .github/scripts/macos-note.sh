#!/usr/bin/env bash
# Prints a paragraph for the release notes unless the checks on macOS have
# passed in this workflow run. Prints nothing if they have.
#
# Reads the state of the job now, not the one that wait-for-jobs.sh saw: run it
# together with collect-archives.sh, so that note and archives fit together.
#
# Usage: macos-note.sh <job name>
# Needs GH_TOKEN (actions: read), GH_REPO, GITHUB_SERVER_URL and GITHUB_RUN_ID.
# Always succeeds: macOS does not hold a release back.
set -uo pipefail

job=$1

for attempt in 1 2 3; do
  # The name of the job in front, because it can contain any other separator.
  if state=$(timeout 60 gh run view "$GITHUB_RUN_ID" --json jobs \
    --jq '.jobs[] | "\(.name): \(.status) \(.conclusion)"'); then
    break
  fi
  state=
  [ "$attempt" -eq 3 ] || sleep "${POLL_SECONDS:-20}"
done

found=
while IFS= read -r line; do
  [[ "$line" == "$job: "* ]] && found=${line#"$job: "}
done <<<"$state"

case "$found" in
  "completed success") exit 0 ;;
  "completed cancelled") result="were cancelled for this version" ;;
  "completed skipped") result="did not run for this version" ;;
  "completed "?*) result="failed for this version" ;;
  "") result="have no known result for this version" ;;
  *) result="had not finished when this version was published" ;;
esac
echo "::warning::$job: ${found:-no result known}; the release notes say so" >&2

# The job does more than test, and a later step of it can be the one that failed.
echo "> [!WARNING]"
echo "> The checks on macOS (tests, release build and a run of \`madrguard\`) $result: [workflow run]($GITHUB_SERVER_URL/$GH_REPO/actions/runs/$GITHUB_RUN_ID)."
echo
