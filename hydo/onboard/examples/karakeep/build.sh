#!/bin/sh
# Build the test client in client/ (`kkc`: the saves, edits and deletes of bookmarks through
# Karakeep's REST API, the read-back and the checks) as a static Linux program: bin/kkc-arm64 (the
# Mac engine) and bin/kkc-amd64 (hvx and KVM). Karakeep and Meilisearch come from their official
# images (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
for arch in arm64 amd64; do
  (cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=$arch \
     go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/kkc-$arch .)
done
ls -l bin/kkc-*
