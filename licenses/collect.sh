#!/usr/bin/env bash
# Writes the license texts of the software that is built into the published
# programs to one file. It covers both programs on all platforms, so that every
# archive and image gets the same one.
#
# * Crates: the packages of crates.io, as Cargo.lock determines them. Every file
#   whose path names a license, copyright or notice is copied unchanged, except
#   for line ends. `deny.toml` decides which licenses are permitted. Comments in
#   the sources that contain a copyright notice are copied as well, including those
#   in the C and assembly code of aws-lc-sys; see `comments.awk`.
# * The Rust standard library: the file that comes with the toolchain.
# * musl and the root certificates, which only the images contain.
#
# Fails if a crate has no license text. Only the maintainer decides what happens
# then; see "Dependencies, updates and advisories" in CONTRIBUTING.md. Also fails if
# the toolchain delivers another version of musl than that of the committed text.
#
# Usage: collect.sh <output file>
# Needs cargo with the target x86_64-unknown-linux-musl, jq, gawk or mawk, and
# Bash 4. The Dockerfile runs it, also for the archives of a release.
set -euo pipefail
export LC_ALL=C

output=$(realpath "$1")
cd "$(dirname "$0")/.."

programs=(madrguard-cli madrguard-server)
# Those that `release.yml` and `container.yml` build.
targets=(
  x86_64-unknown-linux-gnu
  x86_64-pc-windows-msvc
  aarch64-apple-darwin
  x86_64-apple-darwin
  x86_64-unknown-linux-musl
  aarch64-unknown-linux-musl
)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Rust links its own musl into the programs. The library contains its version.
libc=$(rustc --print target-libdir --target x86_64-unknown-linux-musl)/self-contained/libc.a
version=$(tr '\0' '\n' < "$libc" | grep -axE '1\.[0-9]+\.[0-9]+' | sort -u) || true
musl=licenses/musl-$version-COPYRIGHT
if [ ! -s "$musl" ]; then
  echo "::error::the toolchain delivers musl '$version', but there is no $musl" >&2
  exit 1
fi

cargo metadata --locked --format-version 1 > "$work/metadata.json"
# One call for each program: a common one would unify the features.
for program in "${programs[@]}"; do
  cargo tree --locked --edges normal --package "$program" "${targets[@]/#/--target=}" \
    --prefix none --format '{p}' >> "$work/tree"
done
awk 'NF { print $1, substr($2, 2) }' "$work/tree" | sort -u > "$work/crates"

license_files() { # <directory>: relative paths; packages contain no links
  (cd "$1" && find . -type f | sed 's|^\./||' \
    | grep -iE '(^|/)\.?(un)?(licen[sc]e|copying|copyright|notice|third[-_]?party)' \
    | grep -vE '\.(rs|go|c|cc|cpp|h|inc|s|S|asm|cmake)$|(^|/)CMakeLists.txt$' | sort) || true
}

# Relative paths of the sources, without what is not in a program. Some code is
# generated, and only its generator or template (pl, go, in) contains the notice.
source_files() { # <directory>
  (cd "$1" && find . -type f | sed 's|^\./||' \
    | grep -E '\.(rs|c|cc|cpp|h|inc|s|S|asm|pl|go|in)$' \
    | grep -vE '^(tests|benches|examples)/' | sort) || true
}

# A file can also be a mere reference to texts that are missing in the package.
has_license_text() { # <file>...
  cat "$@" | tr -s '[:space:]' ' ' | grep -qiE \
    'permission is hereby granted|permission to use, copy, modify|redistribution and use in source and binary forms|terms and conditions for use, reproduction|this software is provided .{1,3}as-is|this is free and unencumbered software'
}

declare -A numbers # of the texts, by checksum: many crates have the same one
count=0
add_text() { # <file> <where it comes from>: adds it to the crate and, if new, to the texts
  local sum
  tr -d '\r' < "$1" > "$work/text"
  sum=$(sha256sum < "$work/text")
  if [ -z "${numbers[$sum]:-}" ]; then
    count=$((count + 1))
    numbers[$sum]=$count
    { printf '\n----- Text %s -----\n\n' "$count"; cat "$work/text"; echo; } >> "$work/texts"
  fi
  echo "  Text ${numbers[$sum]}: $2" >> "$work/list"
}

failed=0
comments=0
while read -r name version; do
  jq -er --arg name "$name" --arg version "$version" '
    .workspace_members as $own
    | .packages[] | select(.name == $name and .version == $version)
    | (.id | IN($own[])), (.manifest_path | rtrimstr("/Cargo.toml")), (.license_file // ""),
      (.license // "see the text"), (.repository // "https://crates.io/crates/" + .name),
      (.authors | join(", "))
    ' "$work/metadata.json" | tr -d '\r' > "$work/package" # jq for Windows writes \r
  { read -r own; read -r directory; read -r license_file; read -r license; read -r source; read -r authors; } \
    < "$work/package"

  printf '\n%s %s\n' "$name" "$version" >> "$work/list"
  if [ "$own" = true ]; then
    echo "  Part of madrguard, see its LICENSE" >> "$work/list"
    continue
  fi
  {
    echo "  License: $license"
    [ -z "$authors" ] || echo "  Authors: $authors"
    echo "  Source:  $source"
  } >> "$work/list"

  files=()
  while IFS= read -r file; do files+=("$directory/$file"); done \
    < <({ license_files "$directory"; [ -z "$license_file" ] || echo "$license_file"; } | sort -u)

  if [ ${#files[@]} -eq 0 ] || ! has_license_text "${files[@]}"; then
    echo "::error::$name $version ($license) has no license text in its package" >&2
    failed=1
    continue
  fi
  for file in "${files[@]}"; do add_text "$file" "${file#"$directory/"}"; done

  rm -rf "$work/comments"
  mkdir "$work/comments"
  source_files "$directory" > "$work/sources"
  (cd "$directory" && awk -v out="$work/comments" -f "$OLDPWD/licenses/comments.awk" "$work/sources") \
    > "$work/index"
  before=$count
  while read -r number files_with_it first; do
    where="comment in $first"
    [ "$files_with_it" -eq 1 ] || where="$where and $((files_with_it - 1)) more"
    add_text "$work/comments/$number" "$where"
  done < "$work/index"
  comments=$((comments + count - before))
done < "$work/crates"
[ "$failed" -eq 0 ] || exit 1

heading() { printf '\n\n%s\n%s\n%s\n\n' "${1//?/=}" "$1" "${1//?/=}"; }

rust=$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html
{
  cat << 'END'
Licenses of the software in madrguard and madrguard-server

This file covers the published programs and container images for all platforms;
not every program contains everything that is listed. The license of madrguard
itself is in the file LICENSE.
END
  heading "1. Crates"
  echo "Each entry names the texts in section 2 that belong to it."
  cat "$work/list"
  heading "2. License texts of the crates"
  cat "$work/texts"
  heading "3. Rust standard library"
  echo "From $(rustc --version), which names more crates than the programs contain."
  # Only tags and escaped characters differ from the original.
  sed -e '1,/<body>/d' -e 's/<[^>]*>//g' \
    -e "s/&#34;/\"/g; s/&#39;/'/g; s/&#60;/</g; s/&#62;/>/g; s/&#38;/\&/g" "$rust" \
    | awk 'NF || !blank; { blank = !NF }'
  heading "4. musl, only in the container images"
  tr -d '\r' < "$musl"
  heading "5. Root certificates, only in the container images"
  cat << 'END'
/etc/ssl/certs/ca-certificates.crt comes unchanged from the package
ca-certificates of Alpine Linux, which generates it from the list of root
certificates of Mozilla. That list is subject to the Mozilla Public License 2.0:
https://www.mozilla.org/MPL/2.0/
Source: https://gitlab.alpinelinux.org/alpine/ca-certificates
END
} > "$work/output"
cp "$work/output" "$output"
echo "$(wc -l < "$work/crates") crates, $count texts ($comments of them from comments), $(wc -c < "$output") bytes: $output" >&2
