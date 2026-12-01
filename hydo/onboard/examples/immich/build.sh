#!/bin/sh
# Build the test client in client/ (`imc`: the setup, the uploads and the library's changes through the API,
# the reads, the read-back and the checks) as a static Linux program:
# bin/imc-amd64 (hvx and KVM). Immich, its PostgreSQL and Valkey come from their official images
# (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/imc-amd64 .)
ls -l bin/imc-amd64
