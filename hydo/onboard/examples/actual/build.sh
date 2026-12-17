#!/bin/sh
# Build the test client in client/ (`acc`: the budget changes and budget files through the sync
# server's API, the read-back and the checks) as a static Linux program: bin/acc-arm64 (the Mac
# engine) and bin/acc-amd64 (hvx and KVM). The sync server comes from its official image
# (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
for arch in arm64 amd64; do
  (cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=$arch \
     go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/acc-$arch .)
done
ls -l bin/acc-*
