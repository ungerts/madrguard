#!/usr/bin/env bash
# Copies the archives of a release from the downloaded artifacts of its builds
# to one directory. A build uploads its artifact only after its smoke test, so
# an archive without an artifact has failed or is not finished.
#
# * Fails if an archive for Linux or Windows is missing.
# * Leaves out a macOS target unless all its archives are there, and prints a
#   paragraph for the release notes that names the archives left out.
# * Fails for an unknown file, so that a new target or program is not forgotten.
#
# Usage: collect-archives.sh <artifacts> <destination> <tag>
# <artifacts> contains one directory for each artifact, `release-<target>`.
set -euo pipefail

artifacts=$1
destination=$2
tag=$3

programs=(madrguard madrguard-server)
required=(x86_64-unknown-linux-gnu x86_64-pc-windows-msvc)
best_effort=(aarch64-apple-darwin x86_64-apple-darwin)

# Sets `files` to the paths of all archives of a target below <artifacts>.
archives_of() {
  local extension=tar.gz program
  case "$1" in *-windows-*) extension=zip ;; esac
  files=()
  for program in "${programs[@]}"; do
    files+=("release-$1/$program-$tag-$1.$extension")
  done
}

known=()
publish=()
left_out=()
errors=0
for target in "${required[@]}" "${best_effort[@]}"; do
  archives_of "$target"
  known+=("${files[@]}")
  missing=()
  for file in "${files[@]}"; do
    [ -s "$artifacts/$file" ] || missing+=("$file")
  done
  if [ ${#missing[@]} -eq 0 ]; then
    publish+=("${files[@]}")
  elif [[ " ${required[*]} " == *" $target "* ]]; then
    echo "::error::missing archives: ${missing[*]}" >&2
    errors=1
  else
    echo "::warning::the release has no archives for $target" >&2
    left_out+=("${files[@]}")
  fi
done

while IFS= read -r file; do
  if [[ " ${known[*]} " != *" $file "* ]]; then
    echo "::error::unknown archive: $file" >&2
    errors=1
  fi
done < <(cd "$artifacts" && find . -type f | sed 's|^\./||')

[ "$errors" -eq 0 ] || exit 1

mkdir "$destination"
for file in "${publish[@]}"; do
  cp "$artifacts/$file" "$destination/"
done

if [ ${#left_out[@]} -gt 0 ]; then
  echo "> [!WARNING]"
  echo "> These macOS archives are missing, because their build or smoke test failed or did not finish in time:"
  echo ">"
  for file in "${left_out[@]}"; do echo "> * \`${file##*/}\`"; done
  echo
fi
