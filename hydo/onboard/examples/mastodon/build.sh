#!/bin/sh
# Build the test client in client/ (`mdc`: the posts, replies, favourites and deletes through the API,
# the reads, the read-back and the checks) as a static Linux program:
# bin/mdc-amd64 (hvx and KVM). Mastodon, its streaming server, PostgreSQL and Redis come from their official images
# (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/mdc-amd64 .)
ls -l bin/mdc-amd64
