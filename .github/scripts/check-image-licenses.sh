#!/usr/bin/env bash
# Checks that both container images contain LICENSE and the license texts of the
# software in them, readable for every user. Runs before a release, because the
# images are built only after it has been published. To be fast, it replaces the
# stages of the Dockerfile that build the programs with empty files.
#
# Usage: check-image-licenses.sh, from the root of the repository
# Needs Docker with BuildKit.
set -euo pipefail

work=$(mktemp -d)
container=
cleanup() {
  [ -z "$container" ] || docker rm "$container" > /dev/null
  docker image rm --force license-check:madrguard license-check:madrguard-server > /dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

mkdir -p "$work/stage/etc/ssl/certs"
touch "$work/stage/etc/ssl/certs/ca-certificates.crt" "$work/stage/madrguard" "$work/stage/madrguard-server"

for image in madrguard madrguard-server; do
  docker buildx build --load --progress plain --target "$image" --tag "license-check:$image" \
    --build-context "build-cli=$work/stage" --build-context "build-server=$work/stage" .
  container=$(docker create "license-check:$image")
  docker export "$container" > "$work/image.tar"
  docker rm "$container" > /dev/null
  container=
  tar -tvf "$work/image.tar" > "$work/files"
  for file in LICENSE THIRD-PARTY-LICENSES.txt; do
    if ! grep -qE "^-r..r..r.. .* licenses/$file\$" "$work/files" \
      || [ "$(tar -xOf "$work/image.tar" "licenses/$file" | wc -c)" -eq 0 ]; then
      echo "::error::the image $image has no readable file /licenses/$file" >&2
      exit 1
    fi
  done
  tar -xOf "$work/image.tar" licenses/LICENSE | cmp - LICENSE
  echo "ok: $image"
done
