#!/usr/bin/env bash
# Build the notes program of the API consistency example (hydo.yaml in hydo/ next to this file) as
# a static Linux program, standard library only. One program holds the fix and both planted bugs
# (`notes api --bug stale|lostupdate`); the example's params choose.
#   hydo/onboard/examples/api-consistency/build.sh [out dir]   (default: build/ at the repository root)
#   NOTES_GOARCH=arm64 (for the Mac engine) or amd64 (the default); HYDO_GO names the Go.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
TOP="$(cd "$HERE/../../../.." && pwd)"
GO="${HYDO_GO:-$(command -v go)}"
OUT="${1:-$TOP/build}"
ARCH="${NOTES_GOARCH:-amd64}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
( cd "$HERE/src" && GOFLAGS=-mod=readonly GOTOOLCHAIN=local CGO_ENABLED=0 GOOS=linux GOARCH="$ARCH" \
  "$GO" build -trimpath -buildvcs=false -ldflags="-s -w -buildid=" -o "$OUT/notes" . )
if command -v sha256sum > /dev/null; then SHA="$(sha256sum "$OUT/notes" | cut -c1-16)"
else SHA="$(shasum -a 256 "$OUT/notes" | cut -c1-16)"; fi
echo "built $OUT/notes ($ARCH, sha256 $SHA)"
