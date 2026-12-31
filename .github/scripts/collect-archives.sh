#!/usr/bin/env bash
# Copies the archives of a release from the downloaded artifacts of its builds
# to one directory. A build uploads its artifact only after its smoke test, so
# an archive without an artifact has failed or is not finished.
#
# An archive without LICENSE, or whose license texts differ from <license texts>,
# counts as missing.
#
# * Fails if an archive for Linux or Windows is missing.
# * Leaves out a macOS target unless all its archives are there, and prints a
#   paragraph for the release notes that names the archives left out.
# * Fails for an unknown file, so that a new target or program is not forgotten.
#
# Usage: collect-archives.sh <artifacts> <destination> <tag> <license texts>
# <artifacts> contains one directory for each artifact, `release-<target>`.
set -euo pipefail

artifacts=$1
destination=$2
tag=$3
license_texts=$4
[ -s "$license_texts" ] || { echo "::error::no license texts: $license_texts" >&2; exit 1; }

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

# Prints a file of an archive, whose files are in a directory of the same name.
print_file() { # <archive> <file name>
  local name=${1##*/}
  case "$name" in
    *.zip) unzip -p "$1" "${name%.zip}/$2" ;;
    *) tar -xzOf "$1" "${name%.tar.gz}/$2" ;;
  esac
}

complete() { # <archive>
  [ -s "$1" ] || return 1
  if [ "$(print_file "$1" LICENSE | wc -c)" -eq 0 ] \
    || ! print_file "$1" "${license_texts##*/}" | cmp -s - "$license_texts"; then
    echo "::warning::${1##*/} lacks LICENSE or the right ${license_texts##*/}" >&2
    return 1
  fi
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
    complete "$artifacts/$file" || missing+=("$file")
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
