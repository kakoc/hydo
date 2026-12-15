#!/bin/sh
# Build the test client in client/ (`rcc`: the sends, edits, deletes, thread replies and reads
# through the API, the read-back and the checks) as a static Linux program: bin/rcc-amd64 (hvx
# and KVM). Rocket.Chat, MongoDB and NATS come from their official images (hydo/fetch-images.sh).
# Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/rcc-amd64 .)
ls -l bin/rcc-amd64
