#!/bin/sh
# Build the test client in hydo-client/ (kmc) as a static Linux program: bin/kmc-amd64 (KVM and hvx).
# Needs Go 1.22 or newer; the client uses Go's MySQL driver (go-sql-driver/mysql).
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd hydo-client && GOFLAGS=-mod=mod CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/kmc-amd64 .)
ls -l bin/kmc-amd64
