#!/usr/bin/env bash
# Adds the macOS archives that a published release lacks, for the workflow
# `add-macos-archives.yml`.
#
# Usage: add-macos-archives.sh plan <tag>
#          Changes nothing. Writes to GITHUB_OUTPUT: `work` (is there anything to
#          do?), `targets` (to build, as JSON), `revision` (commit) and `version`.
#        add-macos-archives.sh publish <tag> <archives> <license texts>
#          Adds what is missing from the directory <archives>. Fails if an archive
#          is still missing at the end. Changes nothing unless DRY_RUN is `false`.
# Needs GH_TOKEN (contents: read, for `publish` write) and GH_REPO.
#
# The order of the changes keeps the release usable if one fails, and a second
# attempt continues from there:
#
# 1. Upload the missing archives. Until step 2, SHA256SUMS does not list them.
# 2. Upload the new checksums as SHA256SUMS.new, delete SHA256SUMS, rename the new
#    file. GitHub cannot replace a file in one step. This way, the checksums are
#    there at any time, for a moment under the other name.
# 3. Correct the notes, which name archives as missing until then.
#
# A published archive is never replaced: nothing here uploads over an existing
# file, and only an upload that GitHub itself reports as unfinished is deleted.
set -euo pipefail

# shellcheck source=archives.sh
source "$(dirname "$0")/archives.sh"

mode=$1
tag=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fail() {
  echo "::error::$1" >&2
  exit 1
}

[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || fail "not a version tag, such as v1.2.3"

# Answers questions about the release as it was last loaded.
release() { # <jq arguments>...
  jq --raw-output "$@" < "$work/release.json"
}

load_release() {
  # GitHub finds only published releases by their tag, no drafts.
  gh api "repos/$GH_REPO/releases/tags/$tag" > "$work/release.json" \
    || fail "cannot read a published release $tag"
  release '.assets[] | select(.state == "uploaded") | .name' > "$work/uploaded"
}

uploaded() { grep -qFx -- "$1" "$work/uploaded"; }

url_of() { # <name>: prints nothing if there is no such file, finished or not
  # shellcheck disable=SC2016 # a variable of jq
  release --arg name "$1" '.assets[] | select(.name == $name) | .url'
}

download() { # <directory> <name>...
  local directory=$1 name patterns=()
  shift
  for name in "$@"; do patterns+=(--pattern "$name"); done
  gh release download "$tag" --dir "$directory" "${patterns[@]}"
}

# Writes the notes to `$work/notes.json`, as a request to GitHub, with a paragraph
# that names only the archives which are <still missing>, or without it if there are
# none. All other characters stay. Fails if there is no such paragraph, more than
# one, or one that somebody has edited.
correct_notes() { # <still missing>...
  local status=0
  # shellcheck disable=SC2016 # variables of jq
  jq --exit-status --arg intro "$missing_intro" '
    ((.body // "") | split("\n")) as $lines
    | ($lines | map(rtrimstr("\r"))) as $plain
    | ($ARGS.positional | map("> * `\(.)`")) as $keep
    | [range($plain | length)
        | select($plain[.] == "> [!WARNING]" and $plain[. + 1] == $intro and $plain[. + 2] == ">")] as $starts
    | if ($starts | length) != 1 then null else
        ($starts[0] + 3) as $first
        | (first(range($first; $plain | length)
            | select($plain[.] | test("^> \\* `madrguard[^` ]*-apple-darwin\\.tar\\.gz`$") | not))
           // ($plain | length)) as $next
        | [$lines[$first:$next][] | select(rtrimstr("\r") as $line | $keep | index($line))] as $kept
        | if $next == $first or ($plain[$next] // "") != "" then null
          elif $kept == [] then $lines[:$starts[0]] + $lines[$next + 1:]
          else $lines[:$first] + $kept + $lines[$next:]
          end
      end
    | if . == null then null else {body: join("\n")} end
  ' --args "$@" < "$work/release.json" > "$work/notes.json" || status=$?
  [ "$status" -le 1 ] || fail "cannot read the notes" # 1: the result is null
  return "$status"
}

notes_differ() {
  # shellcheck disable=SC2016 # variables of jq
  release --exit-status --slurpfile new "$work/notes.json" '(.body // "") != $new[0].body' > /dev/null
}

# Compares the release with what it should contain. Sets `missing` and `unlisted`
# (archives that are absent, and those without a checksum), `targets` (with missing
# archives) and `sums` (the file on GitHub with the checksums), which it downloads.
inspect() {
  local target name
  load_release

  sums=SHA256SUMS
  # An earlier attempt failed before it had renamed the file.
  uploaded "$sums" || sums=SHA256SUMS.new
  uploaded "$sums" || fail "the release has no SHA256SUMS, so its archives cannot be verified"
  mkdir "$work/published"
  download "$work/published" "$sums"
  mapfile -t listed < <(sed 's/^[0-9a-f]\{64\} [ *]//' "$work/published/$sums")
  for name in "${listed[@]}"; do
    uploaded "$name" || fail "$sums lists '$name', which the release does not contain"
  done

  missing=()
  unlisted=()
  targets=()
  for target in "${best_effort[@]}"; do
    archives_of "$target" "$tag"
    for name in "${names[@]}"; do
      if ! uploaded "$name"; then
        missing+=("$name")
        [[ " ${targets[*]} " == *" $target "* ]] || targets+=("$target")
      elif [[ " ${listed[*]} " != *" $name "* ]]; then
        unlisted+=("$name")
      fi
    done
  done
}

up_to_date() {
  [ ${#missing[@]} -eq 0 ] && [ ${#unlisted[@]} -eq 0 ] && [ -z "$(url_of SHA256SUMS.new)" ] \
    && { ! correct_notes || ! notes_differ; }
}

plan() {
  local revision='' json='[]' has_work=true
  inspect
  if up_to_date; then
    has_work=false
    echo "::notice::$tag lacks no macOS archive; nothing to do"
  elif [ "$(release .immutable)" = true ]; then
    fail "$tag is immutable; GitHub does not permit any change of its files"
  elif [ ${#targets[@]} -eq 0 ]; then
    echo "::notice::$tag has all macOS archives; only its checksums or notes are left to correct"
  else
    echo "::notice::$tag lacks ${missing[*]}"
    # With `tags/<tag>`, GitHub finds no commit for annotated tags, as releases have them.
    revision=$(gh api "repos/$GH_REPO/commits/refs/tags/$tag" --jq .sha)
    gh api "repos/$GH_REPO/contents?ref=$revision" --jq '.[].name' > "$work/files"
    grep -qFx licenses "$work/files" \
      || fail "$tag is too old: archives of its time have no THIRD-PARTY-LICENSES.txt, and it cannot be generated"
    # shellcheck disable=SC2016 # a variable of jq
    json=$(jq --compact-output --null-input '$ARGS.positional' --args "${targets[@]}")
  fi
  {
    echo "work=$has_work"
    echo "targets=$json"
    echo "revision=$revision"
    echo "version=${tag#v}"
  } >> "$GITHUB_OUTPUT"
}

change() { # <what> <command>...
  if [ "${DRY_RUN:-true}" != false ]; then
    echo "dry run, not done: $1"
  else
    echo "$1"
    "${@:2}" > /dev/null
  fi
}

delete_unfinished() { # <name>
  local url
  url=$(url_of "$1")
  [ -z "$url" ] || change "delete $1, which an earlier attempt has left" gh api -X DELETE "$url"
}

rename_checksums() {
  change "rename SHA256SUMS.new to SHA256SUMS" \
    gh api -X PATCH "$(url_of SHA256SUMS.new)" -f name=SHA256SUMS
}

publish() {
  local archives=$1 license_texts=$2 target name built digest add=() still_missing=()
  inspect
  if up_to_date; then
    echo "::notice::$tag lacks no macOS archive; nothing to do"
    return
  fi

  # Everything is checked before the first change.
  download "$work/published" "${listed[@]}" "${unlisted[@]}"
  (cd "$work/published" && sha256sum --check --strict --quiet "$sums") \
    || fail "the published archives do not match $sums"

  cp "$work/published/$sums" "$work/SHA256SUMS.new"
  # A file edited by hand can lack the last line end; new lines would join its last.
  [ -z "$(tail -c 1 "$work/SHA256SUMS.new")" ] || echo >> "$work/SHA256SUMS.new"
  for name in "${unlisted[@]}"; do
    # Without a line in SHA256SUMS, only GitHub knows what was uploaded.
    # shellcheck disable=SC2016 # a variable of jq
    digest=$(release --arg name "$name" '.assets[] | select(.name == $name) | .digest')
    (cd "$work/published" && sha256sum "$name") > "$work/line"
    [ "$digest" = "sha256:$(cut -c 1-64 "$work/line")" ] || fail "$name does not have the digest that GitHub reports"
    cat "$work/line" >> "$work/SHA256SUMS.new"
  done

  for target in "${targets[@]}"; do
    archives_of "$target" "$tag"
    built=true
    for name in "${names[@]}"; do
      complete "$archives/$name" "$license_texts" || built=false
    done
    for name in "${names[@]}"; do
      if uploaded "$name"; then
        continue
      elif [ "$built" = true ]; then
        add+=("$name")
        cp "$archives/$name" "$work/published/"
        (cd "$archives" && sha256sum "$name") >> "$work/SHA256SUMS.new"
      else
        still_missing+=("$name")
      fi
    done
  done
  echo "SHA256SUMS afterwards:"
  cat "$work/SHA256SUMS.new"
  (cd "$work/published" && sha256sum --check --strict --quiet "$work/SHA256SUMS.new") \
    || fail "the new SHA256SUMS does not match the archives"

  if [ "$sums" = SHA256SUMS.new ]; then
    delete_unfinished SHA256SUMS
    rename_checksums
  else
    delete_unfinished SHA256SUMS.new
  fi

  if [ ${#add[@]} -gt 0 ]; then
    for name in "${add[@]}"; do delete_unfinished "$name"; done
    change "upload ${add[*]}" gh release upload "$tag" "${add[@]/#/$archives/}"
  fi

  if ! cmp -s "$work/SHA256SUMS.new" "$work/published/$sums"; then
    change "upload SHA256SUMS.new" gh release upload "$tag" "$work/SHA256SUMS.new"
    load_release
    [ "${DRY_RUN:-true}" != false ] || uploaded SHA256SUMS.new || fail "GitHub does not show SHA256SUMS.new yet"
    change "delete SHA256SUMS" gh api -X DELETE "$(url_of SHA256SUMS)"
    rename_checksums
  fi

  # Read again, because somebody may have edited the notes in the meantime.
  load_release
  if ! correct_notes "${still_missing[@]}"; then
    echo "::warning::the notes have no paragraph on missing archives in its original form; they stay as they are"
  elif notes_differ; then
    release .body > "$work/before.md"
    jq --raw-output .body "$work/notes.json" > "$work/after.md"
    diff -U 1 "$work/before.md" "$work/after.md" || true
    change "correct the notes" \
      gh api -X PATCH "repos/$GH_REPO/releases/$(release .id)" --input "$work/notes.json"
  fi

  [ ${#still_missing[@]} -eq 0 ] || fail "still missing, because the build has failed: ${still_missing[*]}"
}

case "$mode" in
  plan) plan ;;
  publish) publish "$3" "$4" ;;
  *) fail "unknown mode: $mode" ;;
esac
