#!/usr/bin/env bash
# Tests the scripts in this directory without GitHub: `.github/scripts/test.sh`
set -uo pipefail

scripts=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failures=0

check() { # <description> <expected> <actual>
  if [ "$2" = "$3" ]; then
    echo "ok: $1"
  else
    printf 'FAILED: %s\n--- expected\n%s\n--- actual\n%s\n' "$1" "$2" "$3"
    failures=$((failures + 1))
  fi
}

linux=x86_64-unknown-linux-gnu
windows=x86_64-pc-windows-msvc
arm=aarch64-apple-darwin
intel=x86_64-apple-darwin

names() { # <target>...: the names of the archives, sorted
  local target extension
  for target in "$@"; do
    extension=tar.gz
    [ "$target" = $windows ] && extension=zip
    printf '%s\n' "madrguard-v1.2.3-$target.$extension" "madrguard-server-v1.2.3-$target.$extension"
  done | LC_ALL=C sort
}

artifacts() { # <target>...: what these builds upload
  local target name
  rm -rf "$work/artifacts" "$work/dist"
  mkdir "$work/artifacts"
  for target in "$@"; do
    mkdir "$work/artifacts/release-$target"
    for name in $(names "$target"); do echo "$name" > "$work/artifacts/release-$target/$name"; done
  done
}

collect() { # sets `code`, `notes`, `published`
  code=0
  notes=$(bash "$scripts/collect-archives.sh" "$work/artifacts" "$work/dist" v1.2.3 2> "$work/stderr") || code=$?
  published=$(ls "$work/dist" 2> /dev/null | LC_ALL=C sort)
}

named_in_notes() { sed -n 's/^> \* `\(.*\)`$/\1/p' <<<"$notes" | LC_ALL=C sort; }

publishes() { # <description> <published targets> <targets named in the notes>
  collect
  check "$1: succeeds" 0 "$code"
  # shellcheck disable=SC2086 # lists of targets
  check "$1: published" "$(names $2)" "$published"
  # shellcheck disable=SC2086
  check "$1: named in the notes" "$(names $3)" "$(named_in_notes)"
}

refuses() { # <description> <part of the message>
  collect
  check "$1: fails" 1 "$code"
  check "$1: publishes nothing" "" "$published$notes"
  check "$1: says why" 1 "$(grep -cF -- "$2" "$work/stderr")"
}

artifacts $linux $windows $arm $intel
publishes "all builds passed" "$linux $windows $arm $intel" ""
check "all builds passed: no paragraph" "" "$notes"

artifacts $linux $windows $intel
publishes "Apple silicon missing" "$linux $windows $intel" "$arm"

artifacts $linux $windows $arm
publishes "Intel missing" "$linux $windows $arm" "$intel"

artifacts $linux $windows
publishes "macOS missing" "$linux $windows" "$arm $intel"

artifacts $linux $windows $arm $intel
rm "$work/artifacts/release-$arm/madrguard-server-v1.2.3-$arm.tar.gz"
publishes "Apple silicon incomplete" "$linux $windows $intel" "$arm"

artifacts $windows $arm $intel
refuses "Linux missing" "missing archives: release-$linux/"

artifacts $linux $arm $intel
refuses "Windows missing" "missing archives: release-$windows/"

artifacts $linux $windows $arm $intel
: > "$work/artifacts/release-$linux/madrguard-v1.2.3-$linux.tar.gz"
refuses "Linux archive empty" "missing archives: release-$linux/"

artifacts $arm $intel
collect
check "only macOS: fails" 1 "$code"

artifacts
collect
check "nothing built: fails" 1 "$code"

artifacts $linux $windows $arm $intel
mkdir "$work/artifacts/release-new"
echo new > "$work/artifacts/release-new/new.tar.gz"
refuses "unknown target" "unknown archive: release-new/new.tar.gz"

# A `gh` that prints the lines in `jobs`, or fails if there is no such file.
mkdir "$work/bin"
printf '#!/usr/bin/env bash\ncat "%s/jobs" 2> /dev/null\n' "$work" > "$work/bin/gh"
chmod +x "$work/bin/gh"

wait_for() { # <minutes> <job>...; sets `code`, `output`
  code=0
  output=$(PATH="$work/bin:$PATH" GITHUB_RUN_ID=1 POLL_SECONDS=1 \
    timeout 20 bash "$scripts/wait-for-jobs.sh" "$@") || code=$?
}

printf 'Build (a): success\nBuild (b): failure\nBuild (c): cancelled\n' > "$work/jobs"
wait_for 10 "Build (a)" "Build (b)" "Build (c)"
check "finished jobs: no waiting" 0 "$code"
check "finished jobs: results" "$(cat "$work/jobs")" "$output"

wait_for 0 "Build (a)" "Build (d)"
check "unfinished job: succeeds at the limit" 0 "$code"
check "unfinished job: is named" 1 "$(grep -c '^::warning::Build (d) has not finished' <<<"$output")"
check "unfinished job: only that one" 1 "$(grep -c '' <<<"$output")"

rm "$work/jobs"
wait_for 0 "Build (a)"
check "no answer from GitHub: succeeds at the limit" 0 "$code"

(sleep 2; echo 'Build (a): success' > "$work/jobs") &
wait_for 10 "Build (a)"
check "job that finishes later: is awaited" "0 Build (a): success" "$code $output"
wait

if [ "$failures" -gt 0 ]; then
  echo "$failures checks failed"
  exit 1
fi
echo "all checks passed"
