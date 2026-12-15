#!/bin/sh
# Build the test client in client/ (`zc`: the sends, edits, topic moves, deletes, reads and bot mentions
# through the API, the webhook receiver, the read-back and the checks) as a static Linux program: bin/zc-amd64 (hvx
# and KVM). Zulip, PostgreSQL, RabbitMQ, Redis and memcached come from their official images (hydo/fetch-images.sh).
# Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/zc-amd64 .)
ls -l bin/zc-amd64
