#!/usr/bin/env bash
# Tests the scripts in this directory without GitHub: `.github/scripts/test.sh`
# Takes a minute or two on Linux, longer on Windows.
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

# release.yml waits for jobs by names that other files define.
workflows=$scripts/../workflows
check "job names: macOS tests" "1 1" \
  "$(grep -cFx "    name: macOS" "$workflows/release.yml") $(grep -cFx "    name: Test (macos-latest)" "$workflows/checks-macos.yml")"
check "job names: macOS builds" "1 1" \
  "$(grep -cFx "    name: Build macOS" "$workflows/release.yml") $(grep -cFx "    name: \${{ matrix.target }}" "$workflows/build.yml")"
for target in $arm $intel; do
  check "job names: release.yml waits for $target" 1 "$(grep -cF "\"Build macOS / $target\"" "$workflows/release.yml")"
done

# A `gh` with one release, v1.2.3, in `$work/github`: `release.json` and the files.
# Change number `fail_at` fails; a failed upload leaves an unfinished file.
github=$work/github
cat > "$work/bin/gh" << 'END'
#!/usr/bin/env bash
set -euo pipefail
cd "$GITHUB_STUB"
edit() { jq "$@" < release.json > new.json && mv new.json release.json; }
changes() { # <what>
  echo "$1" >> changes
  [ "$(grep -c '' changes)" != "$(cat fail_at)" ]
}
exists() { jq -e --arg name "$1" 'any(.assets[]; .name == $name)' < release.json > /dev/null; }
case "$*" in
  "api repos/o/r/releases/tags/v1.2.3") cat release.json ;;
  "api repos/o/r/commits/refs/tags/v1.2.3 --jq .sha") echo abc ;;
  "api repos/o/r/contents?ref=abc --jq .[].name") cat root ;;
  "api -X DELETE https://assets/"*)
    changes "delete ${4##*/}" || exit 1
    rm -f "files/${4##*/}"
    edit --arg url "$4" 'del(.assets[] | select(.url == $url))' ;;
  "api -X PATCH https://assets/"*" -f name="*)
    name=${6#name=}
    changes "rename ${4##*/} $name" || exit 1
    # Somebody edits the notes while the script runs.
    [ ! -e edited ] || edit --rawfile body edited '.body = $body'
    ! exists "$name"
    mv "files/${4##*/}" "files/$name"
    edit --arg url "$4" --arg name "$name" \
      '(.assets[] | select(.url == $url)) |= (.name = $name | .url = "https://assets/\($name)")' ;;
  "api -X PATCH repos/o/r/releases/1 --input "*)
    changes "notes" || exit 1
    edit --slurpfile new "$6" '. + $new[0]' ;;
  "release download v1.2.3 --dir "*)
    directory=$5
    shift 5
    while [ $# -gt 0 ]; do cp "files/$2" "$directory/"; shift 2; done ;;
  "release upload v1.2.3 "*)
    shift 3
    for file in "$@"; do ! exists "${file##*/}" || exit 1; done
    for file in "$@"; do
      name=${file##*/}
      state=uploaded
      changes "upload $name" || state=starter
      [ $state = starter ] || cp "$file" files/
      edit --arg name "$name" --arg state $state --arg digest "sha256:$(sha256sum < "$file" | cut -c 1-64)" \
        '.assets += [{name: $name, state: $state, digest: $digest, url: "https://assets/\($name)"}]'
      [ $state = uploaded ] || exit 1
    done ;;
  *) echo "unexpected: gh $*" >&2; exit 1 ;;
esac
END

# jq for Windows ends lines with CRLF unless told otherwise.
if [[ "$(jq -n 1)" == *$'\r' ]]; then
  printf '#!/usr/bin/env bash\nexec "%s" --binary "$@"\n' "$(command -v jq)" > "$work/bin/jq"
  chmod +x "$work/bin/jq"
fi

add() { # <mode> <argument>...; sets `code`, `output`
  : > "$work/output"
  code=0
  output=$(PATH="$work/bin:$PATH" GITHUB_STUB=$github GH_REPO=o/r GITHUB_OUTPUT=$work/output \
    bash "$scripts/add-macos-archives.sh" "$@" 2>&1) || code=$?
}
publish() { add publish v1.2.3 "$work/archives" "$work/files/THIRD-PARTY-LICENSES.txt"; }

built() { # <target>...: what the builds of one attempt upload; differs each time
  local name
  rm -rf "$work/archives"
  mkdir "$work/archives"
  echo "$RANDOM$RANDOM" > "$work/files/build"
  for name in $(names "$@"); do pack "$work/archives/$name" LICENSE THIRD-PARTY-LICENSES.txt build; done
}

paragraph() { # <target>...
  local target all=()
  # shellcheck source=archives.sh
  source "$scripts/archives.sh"
  for target in "$@"; do
    archives_of "$target" v1.2.3
    all+=("${names[@]}")
  done
  missing_paragraph "${all[@]}"
}

before=$'Text of the maintainer.\r\n\r\n'
after=$'> [!WARNING]\n> The checks on macOS failed.\n\n### Added\n\n* `madrguard-v1.2.3-x86_64-apple-darwin.tar.gz`  \n\n> [!NOTE]\n> No line end'

released() { # <notes> <target>...: publishes v1.2.3 with these targets
  local name body=$1
  shift
  rm -rf "$github"
  mkdir -p "$github/files"
  echo 0 > "$github/fail_at"
  : > "$github/changes"
  printf 'licenses\nsrc\n' > "$github/root"
  jq -n --arg body "$body" '{id: 1, immutable: false, body: $body, assets: []}' > "$github/release.json"
  for name in $(names "$@"); do cp "$work/all/$name" "$github/files/"; done
  (cd "$github/files" && sha256sum -- * > "$work/SHA256SUMS" && mv "$work/SHA256SUMS" .)
  cp "$github/files/SHA256SUMS" "$work/old-sums"
  for name in $(names "$@") SHA256SUMS; do
    jq --arg name "$name" --arg digest "sha256:$(sha256sum < "$github/files/$name" | cut -c 1-64)" \
      '.assets += [{name: $name, state: "uploaded", digest: $digest, url: "https://assets/\($name)"}]' \
      < "$github/release.json" > "$work/new.json"
    mv "$work/new.json" "$github/release.json"
  done
}

built $linux $windows $arm $intel
rm -rf "$work/all"
mv "$work/archives" "$work/all"

notes_are() { # <description> <notes>
  check "$1" "yes" "$(jq -r --arg body "$2" 'if .body == $body then "yes" else .body end' < "$github/release.json" | tr -d '\r')"
}
github_names() { jq -r '.assets[] | "\(.name) \(.state)"' < "$github/release.json" | tr -d '\r' | LC_ALL=C sort; }
changed() { grep -c '' "$github/changes"; }

consistent() { # <description> <target>...: exactly these archives, all with checksums
  local description=$1
  shift
  check "$description: files" "$({ names "$@"; echo SHA256SUMS; } | sed 's/$/ uploaded/' | LC_ALL=C sort)" "$(github_names)"
  check "$description: checksums are right" "0 $(names "$@" | grep -c '')" \
    "$(cd "$github/files" && sha256sum --check --strict --quiet SHA256SUMS 2>&1; echo "$? $(grep -c '' SHA256SUMS)")"
  check "$description: old lines are unchanged" "$(cat "$work/old-sums")" \
    "$(head -n "$(grep -c '' "$work/old-sums")" "$github/files/SHA256SUMS")"
}

export DRY_RUN=false

released "$before$(paragraph $arm $intel)"$'\n\n'"$after" $linux $windows
add plan v1.2.3
check "both missing: plan" "0 work=true targets=[\"$arm\",\"$intel\"] revision=abc version=1.2.3" \
  "$code $(tr '\n' ' ' < "$work/output" | sed 's/ $//')"
check "both missing: plan changes nothing" 0 "$(changed)"

built $arm $intel
DRY_RUN=true publish
check "dry run: changes nothing" "0 0" "$code $(changed)"
check "dry run: names every step" 5 "$(grep -c '^dry run, not done: ' <<<"$output")"
(unset DRY_RUN; publish; check "without DRY_RUN: changes nothing" "0 0" "$code $(changed)"; exit "$failures") || failures=$?

publish
check "both missing: succeeds" 0 "$code"
consistent "both missing" $linux $windows $arm $intel
notes_are "both missing: paragraph removed, nothing else" "$before$after"

: > "$github/changes"
add plan v1.2.3
check "nothing missing: builds nothing" "0 work=false targets=[]" "$code $(head -n 2 "$work/output" | tr '\n' ' ' | sed 's/ $//')"
check "nothing missing: says so" 1 "$(grep -c 'nothing to do' <<<"$output")"
publish
check "nothing missing: changes nothing" "0 0" "$code $(changed)"

released "$before$(paragraph $arm)"$'\n\n'"$after" $linux $windows $intel
add plan v1.2.3
check "Apple silicon missing: plan" "targets=[\"$arm\"]" "$(grep targets "$work/output")"
built $arm
publish
consistent "Apple silicon missing" $linux $windows $arm $intel
notes_are "Apple silicon missing: notes" "$before$after"

released "$before$(paragraph $arm $intel)"$'\n\n'"$after" $linux $windows
built $intel
publish
check "one build failed: fails and names it" "1 1" "$code $(grep -c "^::error::still missing.*$arm" <<<"$output")"
consistent "one build failed" $linux $windows $intel
notes_are "one build failed: notes" "$before$(paragraph $arm)"$'\n\n'"$after"

released "$before$(paragraph $arm $intel)"$'\n\n'"$after" $linux $windows
rm -rf "$work/archives"
publish
check "no build: fails, changes nothing" "1 0" "$code $(changed)"

built $arm $intel
pack "$work/archives/madrguard-v1.2.3-$arm.tar.gz" LICENSE
pack "$work/archives/madrguard-v1.2.3-$intel.tar.gz" LICENSE
publish
check "no license texts: fails, changes nothing" "1 0" "$code $(changed)"

released "$before$(paragraph $arm $intel)"$'\n\n'"$after" $linux $windows
printf %s "$(cat "$github/files/SHA256SUMS")" > "$work/no-line-end"
cp "$work/no-line-end" "$github/files/SHA256SUMS"
built $arm $intel
publish
check "SHA256SUMS without the last line end: succeeds" 0 "$code"
consistent "SHA256SUMS without the last line end" $linux $windows $arm $intel

released "$before$(paragraph $arm $intel)"$'\n\n'"$after" $linux $windows
printf %s "Edited. $before$(paragraph $arm $intel)"$'\n\n'"$after" > "$github/edited"
publish
check "notes edited in the meantime: succeeds" 0 "$code"
notes_are "notes edited in the meantime: the edit stays" "Edited. $before$after"

# The form in which GitHub's editor can save the notes.
crlf=$(paragraph $arm; echo .)
crlf=${crlf%.}
released "$before${crlf//$'\n'/$'\r\n'}$after" $linux $windows $intel
built $arm
publish
notes_are "notes with CRLF" "$before$after"

for notes in "" "$after" "$(paragraph $arm)"$'\n'"> See #1."$'\n\n'"$after" "$crlf$crlf$after"; do
  released "$notes" $linux $windows $intel
  publish
  check "no paragraph in its original form: succeeds and says so" "0 1" "$code $(grep -c 'they stay as they are' <<<"$output")"
  notes_are "no paragraph in its original form: notes unchanged" "$notes"
done

# Every change fails once; then a second attempt, whose builds differ.
notes="$before$(paragraph $arm $intel)"$'\n\n'"$after"
released "$notes" $linux $windows
built $arm $intel
publish
steps=$(changed)
check "all changes" "8 upload upload upload upload upload delete rename notes" "$steps $(cut -d ' ' -f 1 "$github/changes" | tr '\n' ' ' | sed 's/ $//')"
for step in $(seq "$steps"); do
  released "$notes" $linux $windows
  echo "$step" > "$github/fail_at"
  built $arm $intel
  publish
  check "failure in change $step: is reported" 1 "$code"
  sums=SHA256SUMS
  [ -e "$github/files/$sums" ] || sums=SHA256SUMS.new
  check "failure in change $step: checksums of the release are right" 0 \
    "$(cd "$github/files" && sha256sum --check --strict --quiet "$sums" > /dev/null 2>&1; echo $?)"
  rm -rf "$work/first"
  cp -r "$github/files" "$work/first"
  rm -f "$work/first/SHA256SUMS"*

  echo 0 > "$github/fail_at"
  add plan v1.2.3
  check "failure in change $step: second attempt has work" "0 1" "$code $(grep -c work=true "$work/output")"
  built $arm $intel
  publish
  check "failure in change $step: second attempt succeeds" 0 "$code"
  consistent "failure in change $step, second attempt" $linux $windows $arm $intel
  notes_are "failure in change $step, second attempt: notes" "$before$after"
  check "failure in change $step, second attempt: replaces no archive" "" \
    "$(cd "$work/first" && for name in *; do cmp "$name" "$github/files/$name" 2>&1; done)"
done

stops() { # <description> <part of the message> <mode>
  if [ "$3" = plan ]; then add plan v1.2.3; else publish; fi
  check "$1: fails and says why" "1 1" "$code $(grep -c "^::error::.*$2" <<<"$output")"
  check "$1: changes nothing" 0 "$(changed)"
}

released "$notes" $linux $windows
echo src > "$github/root"
stops "release without license texts" "too old" plan

released "$notes" $linux $windows
sed -i 's/"immutable": false/"immutable": true/' "$github/release.json"
stops "immutable release" "immutable" plan

released "$notes" $linux $windows
echo other > "$github/files/madrguard-v1.2.3-$linux.tar.gz"
stops "published archive that does not match" "do not match SHA256SUMS" publish

released "$notes" $linux $windows
cp "$work/all/madrguard-v1.2.3-$arm.tar.gz" "$github/files/"
jq --arg name "madrguard-v1.2.3-$arm.tar.gz" \
  '.assets += [{name: $name, state: "uploaded", digest: "sha256:0", url: "https://assets/\($name)"}]' \
  < "$github/release.json" > "$work/new.json"
mv "$work/new.json" "$github/release.json"
stops "archive without checksum and with another digest" "digest" publish

released "$notes" $linux $windows $intel
jq --arg name "madrguard-v1.2.3-$intel.tar.gz" 'del(.assets[] | select(.name == $name))' < "$github/release.json" > "$work/new.json"
mv "$work/new.json" "$github/release.json"
stops "archive in SHA256SUMS that is gone" "does not contain" plan

released "$notes" $linux $windows
jq 'del(.assets[] | select(.name == "SHA256SUMS"))' < "$github/release.json" > "$work/new.json"
mv "$work/new.json" "$github/release.json"
stops "no SHA256SUMS" "no SHA256SUMS" plan

add plan v9.9.9
check "no such release: fails" "1 1" "$code $(grep -c "cannot read a published release" <<<"$output")"
# shellcheck disable=SC2016 # must stay as it is
for tag in "" 1.2.3 v1.2 'v1.2.3;id' 'v1.2.3$(id)' '../v1.2.3' $'v1.2.3\nwork=true' v1.2.3/../x; do
  add plan "$tag"
  check "tag '$tag': is refused" "1 1" "$code $(grep -c "not a version tag" <<<"$output")"
done

# A `gh` that knows the releases in `releases.json`, or fails without this file.
cat > "$work/bin/gh" << END
#!/usr/bin/env bash
[ "\$1 \$2 \$3 \$5 \$6 \$7" = "release list --limit --json tagName,isDraft --jq" ] || exit 1
jq -r ".[:\$4] | \$8" "$work/releases.json"
END

releases() { # <tag>...: published ones, with the marks that GitHub shows for 0.x
  printf '%s\n' "$@" | jq -R '{tagName: ., isDraft: false, isPrerelease: true, isLatest: false}' |
    jq -s . > "$work/releases.json"
}

image_tags() { # <version> <expected exit code and tags>
  code=0
  output=$(PATH="$work/bin:$PATH" bash "$scripts/image-tags.sh" "$1" 2> /dev/null) || code=$?
  check "image tags of $1" "$2" "$code $output"
}

releases v0.6.0 v0.5.1 v0.5.0 v0.3.0
image_tags 0.3.0 "0 0.3.0 0.3"
image_tags 0.5.0 "0 0.5.0"
image_tags 0.5.1 "0 0.5.1 0.5"
image_tags 0.5.2 "0 0.5.2 0.5"
image_tags 0.6.0 "0 0.6.0 0.6 latest"
image_tags 0.6.1 "0 0.6.1 0.6 latest" # not in the list yet
image_tags 0.7.0-rc.1 "0 0.7.0-rc.1"

releases v0.10.0 v1.0.0-rc.1 v0.9.10 v0.9.9 v0.1.0
image_tags 0.9.9 "0 0.9.9"
image_tags 0.9.10 "0 0.9.10 0.9"
image_tags 0.1.0 "0 0.1.0 0.1"
jq '[{tagName: "v2.0.0", isDraft: true}] + .' "$work/releases.json" > "$work/new.json"
mv "$work/new.json" "$work/releases.json"
image_tags 0.10.0 "0 0.10.0 0.10 latest" # neither the draft nor the suffix counts

# shellcheck disable=SC2046 # one tag per word
releases $(seq -f 'v0.1.%g' 150) v0.2.0
image_tags 0.1.150 "0 0.1.150 0.1" # v0.2.0 is not among the first 100

releases v1.0.0-rc.1
image_tags 0.6.1 "1 "
rm "$work/releases.json"
image_tags 0.6.1 "1 "
# shellcheck disable=SC2016 # must stay as it is
check "image tags: container.yml uses the script" 1 \
  "$(grep -cF 'tags=$(bash "$RUNNER_TEMP/image-tags.sh" "$VERSION")' "$workflows/container.yml")"

if [ "$failures" -gt 0 ]; then
  echo "$failures checks failed"
  exit 1
fi
echo "all checks passed"
