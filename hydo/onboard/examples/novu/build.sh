#!/bin/sh
# Build the test client in client/ (nvc) as a static Linux program: bin/nvc-amd64.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/nvc-amd64 .)
ls -l bin/nvc-amd64
