#!/bin/sh
# Build the test client in client/ (`ncc`: the uploads, overwrites and deletes of files through
# Nextcloud's WebDAV API, the read-back and the checks) as a static Linux program:
# bin/ncc-arm64 (the Mac engine) and bin/ncc-amd64 (hvx and KVM). Nextcloud, MariaDB and Redis come from their
# images (hydo/fetch-images.sh).
# Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
for arch in arm64 amd64; do
  (cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=$arch \
     go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/ncc-$arch .)
done
ls -l bin/ncc-*
