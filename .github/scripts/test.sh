#!/usr/bin/env bash
# Tests the scripts in this directory without GitHub: `.github/scripts/test.sh`
# Needs jq, zip and unzip. `check-image-licenses.sh` is itself a check of `checks.yml`.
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

pack() { # <archive> <file>...: packs files from `$work/files`, as release.yml does
  local archive=$1 directory=${1##*/}
  directory=${directory%.tar.gz}
  directory=${directory%.zip}
  shift
  rm -rf "$archive" "${work:?}/pack"
  mkdir -p "$work/pack/$directory"
  (cd "$work/files" && cp "$@" "$work/pack/$directory/")
  case "$archive" in
    *.zip) (cd "$work/pack" && zip -qr "$archive" "$directory") ;;
    *) tar -czf "$archive" -C "$work/pack" "$directory" ;;
  esac
}

mkdir "$work/files"
echo "own license" > "$work/files/LICENSE"
echo "all texts" > "$work/files/THIRD-PARTY-LICENSES.txt"

artifacts() { # <target>...: what these builds upload
  local target name
  rm -rf "$work/artifacts" "$work/dist"
  mkdir "$work/artifacts"
  for target in "$@"; do
    mkdir "$work/artifacts/release-$target"
    for name in $(names "$target"); do
      pack "$work/artifacts/release-$target/$name" LICENSE THIRD-PARTY-LICENSES.txt
    done
  done
}

collect() { # sets `code`, `notes`, `published`
  code=0
  notes=$(bash "$scripts/collect-archives.sh" "$work/artifacts" "$work/dist" v1.2.3 \
    "$work/files/THIRD-PARTY-LICENSES.txt" 2> "$work/stderr") || code=$?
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

artifacts $linux $windows $arm $intel
pack "$work/artifacts/release-$linux/madrguard-server-v1.2.3-$linux.tar.gz" LICENSE
refuses "Linux without license texts" "missing archives: release-$linux/madrguard-server-"

artifacts $linux $windows $arm $intel
pack "$work/artifacts/release-$windows/madrguard-v1.2.3-$windows.zip" THIRD-PARTY-LICENSES.txt
refuses "Windows without LICENSE" "missing archives: release-$windows/madrguard-v"

artifacts $linux $windows $arm $intel
printf 'all texts\r\n' > "$work/files/THIRD-PARTY-LICENSES.txt"
pack "$work/artifacts/release-$windows/madrguard-v1.2.3-$windows.zip" LICENSE THIRD-PARTY-LICENSES.txt
echo "all texts" > "$work/files/THIRD-PARTY-LICENSES.txt"
refuses "Windows with other line ends" "missing archives: release-$windows/madrguard-v"

artifacts $linux $windows $arm $intel
pack "$work/artifacts/release-$arm/madrguard-v1.2.3-$arm.tar.gz" LICENSE
publishes "Apple silicon without license texts" "$linux $windows $intel" "$arm"

artifacts $linux $windows $arm $intel
: > "$work/files/THIRD-PARTY-LICENSES.txt"
refuses "no license texts" "no license texts: "
echo "all texts" > "$work/files/THIRD-PARTY-LICENSES.txt"

for target in $linux $windows $arm $intel; do
  check "license texts cover $target" 1 "$(grep -cFx "  $target" "$scripts/../../licenses/collect.sh")"
done

# `licenses/collect.sh` with a toolchain that knows a single small crate.
crate=$work/crate
mkdir -p "$crate/src" "$crate/tests" "$work/toolchain/share/doc/rust" "$work/toolchain/self-contained" "$work/tools"
echo "Permission is hereby granted, by the license file" > "$crate/LICENSE"
echo "third party file" > "$crate/THIRD_PARTY"
printf '/* Copyright 1 Block Author\n * all of\n *\n * its disclaimer\n */\nfn code() {}\n' > "$crate/src/block.rs"
cp "$crate/src/block.rs" "$crate/src/same.rs"
cat > "$crate/src/lib.rs" << 'END'
//! Not a notice

fn code() {}
    /// See the original.
    /// Copyright 2 Middle Author
    ///
    /// Middle disclaimer
fn more() {} // Copyright 3 Trailing Author
/*
   Copyright 4 Plain Author
   Plain disclaimer */
END
printf '# Copyright 5 Assembly Author\n# Assembly disclaimer\n mov r0, r1\n' > "$crate/src/code.S"
printf '#!/usr/bin/env perl\n\n# Copyright 7 Generator Author\n# if used, its disclaimer\n@code = ();\n' > "$crate/src/generator.pl"
echo "// Copyright 6 Test Author" > "$crate/tests/test.rs"
echo "<body>standard library" > "$work/toolchain/share/doc/rust/COPYRIGHT-library.html"
cat > "$work/tools/cargo" << END
#!/usr/bin/env bash
case "\$1" in
  metadata) echo '{"workspace_members": [], "packages": [{"name": "small", "version": "1.0.0", "id": "small",
    "manifest_path": "$crate/Cargo.toml", "license": "MIT", "authors": []}]}' ;;
  tree) echo "small v1.0.0" ;;
esac
END
cat > "$work/tools/rustc" << END
#!/usr/bin/env bash
echo "$work/toolchain"
END
chmod +x "$work/tools/"*

license_texts() { # <version of musl>; sets `code`, `texts`
  printf 'x\0%s\0x' "$1" > "$work/toolchain/self-contained/libc.a"
  rm -f "$work/texts"
  code=0
  PATH="$work/tools:$PATH" bash "$scripts/../../licenses/collect.sh" "$work/texts" 2> "$work/stderr" || code=$?
  texts=$(cat "$work/texts" 2> /dev/null)
}

contains() { # <description> <text>
  check "$1" yes "$([[ "$texts" == *"$2"* ]] && echo yes || echo no)"
}

musl=$(basename "$scripts"/../../licenses/musl-*-COPYRIGHT | sed 's/^musl-\(.*\)-COPYRIGHT$/\1/')
license_texts "$musl"
check "license texts: succeeds" 0 "$code"
contains "license texts: file THIRD_PARTY" "third party file"
contains "license texts: block comment" $'\nCopyright 1 Block Author\nall of\n\nits disclaimer\n'
contains "license texts: names the files" "comment in src/block.rs and 1 more"
check "license texts: each text once" 1 "$(grep -c "1 Block Author" <<<"$texts")"
contains "license texts: comment in the middle" $'\nSee the original.\nCopyright 2 Middle Author\n\nMiddle disclaimer\n'
contains "license texts: comment behind code" $'\nCopyright 3 Trailing Author\n'
contains "license texts: block without asterisks" $'   Copyright 4 Plain Author\n   Plain disclaimer\n'
contains "license texts: assembly" $'\nCopyright 5 Assembly Author\nAssembly disclaimer\n'
contains "license texts: generator" $'\nCopyright 7 Generator Author\nif used, its disclaimer\n'
check "license texts: no tests, no other comments" 0 "$(grep -cE "Test Author|Not a notice" <<<"$texts")"

license_texts 1.99.0
check "other version of musl: fails" "1 " "$code $texts"
check "other version of musl: says why" 1 "$(grep -c "musl '1.99.0'" "$work/stderr")"

rm "$crate/LICENSE"
license_texts "$musl"
check "crate without license text: fails" "1 " "$code $texts"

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

macos_note() { # <state of the job>, or "no answer"; sets `code`, `output`
  code=0
  printf 'Checks / Test (macos-latest): completed failure\nmacOS / Test (macos-latest)%s\n' "$1" > "$work/jobs"
  [ "$1" != "no answer" ] || rm "$work/jobs"
  PATH="$work/bin:$PATH" GITHUB_RUN_ID=7 GH_REPO=o/r GITHUB_SERVER_URL=https://github.com POLL_SECONDS=0 \
    bash "$scripts/macos-note.sh" "macOS / Test (macos-latest)" > "$work/note" 2> "$work/stderr" || code=$?
  output=$(cat "$work/note"; echo .) # keeps the blank line at the end
}

macos_note ": completed success"
check "macOS tests passed: no paragraph" "0 ." "$code $output"

notes_say() { # <state of the job> <part of the sentence>
  macos_note "$1"
  check "macOS tests '$1': the notes say so" "0 > [!WARNING]
> The checks on macOS (tests, release build and a run of \`madrguard\`) $2: [workflow run](https://github.com/o/r/actions/runs/7).

." "$code $output"
}

notes_say ": completed failure" "failed for this version"
notes_say ": completed timed_out" "failed for this version"
notes_say ": completed cancelled" "were cancelled for this version"
notes_say ": completed skipped" "did not run for this version"
notes_say ": in_progress " "had not finished when this version was published"
notes_say ": queued " "had not finished when this version was published"
notes_say " (other): completed success" "have no known result for this version"
notes_say "no answer" "have no known result for this version"

if [ "$failures" -gt 0 ]; then
  echo "$failures checks failed"
  exit 1
fi
echo "all checks passed"
