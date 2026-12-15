#!/bin/sh
# Build the test client in client/ (`ncc`: the setup, the rows, bulk inserts, updates, deletes and
# attachments through NocoDB's API, the read-back and the checks) as a static Linux program:
# bin/ncc-amd64 (hvx and KVM). NocoDB, PostgreSQL and Redis come from their official
# images (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/ncc-amd64 .)
ls -l bin/ncc-amd64
