#!/bin/sh
# Build the test client in client/ (`pnc`: the setup, the work items, state changes, comments and
# deletes through Plane's API, the read-back and the checks) as a static Linux program:
# bin/pnc-amd64 (hvx and KVM). Plane, PostgreSQL, Valkey and RabbitMQ come from their official
# images (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/pnc-amd64 .)
ls -l bin/pnc-amd64
