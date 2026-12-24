#!/bin/sh
# Build the test client in hydo-client/ (eac) as a static Linux program: bin/eac-amd64 (KVM and hvx).
# Needs Go 1.22 or newer; the client uses only Go's standard library.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd hydo-client && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/eac-amd64 .)
ls -l bin/eac-amd64
