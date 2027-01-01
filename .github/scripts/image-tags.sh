#!/usr/bin/env bash
# Prints the tags for the container images of a version, separated by spaces:
# the version itself, `<major>.<minor>` if no higher patch version is released,
# and `latest` if no higher version is. A version with a suffix (1.0.0-rc.1)
# gets only its own tag and never counts as the highest one.
#
# Usage: image-tags.sh <version>
# Needs GH_TOKEN (contents: read) and GH_REPO.
# Fails if it cannot find out which versions are released.
set -euo pipefail

version=$1
tags=$version
final='^v[0-9]+\.[0-9]+\.[0-9]+$'

if [[ "v$version" =~ $final ]]; then
  # Releases, because a Git tag may have none. The mark as pre-release says
  # nothing: all versions 0.x have it.
  if ! released=$(gh release list --limit 1000 --json tagName,isDraft \
    --jq '.[] | select(.isDraft | not) | .tagName' | grep -E "$final"); then
    echo "::error::cannot read the released versions; no image is pushed" >&2
    exit 1
  fi
  # The list can lack a version that has just been published.
  released=$(printf '%s\n' "$released" "v$version" | sort -V)
  minor=${version%.*}
  if [ "$(grep -F "v$minor." <<<"$released" | tail -n 1)" = "v$version" ]; then
    tags="$tags $minor"
  fi
  if [ "$(tail -n 1 <<<"$released")" = "v$version" ]; then
    tags="$tags latest"
  fi
fi
echo "$tags"
