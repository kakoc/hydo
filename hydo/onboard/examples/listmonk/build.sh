#!/bin/sh
# Build the test client in client/ (`lmc`: the subscribers and campaigns through Listmonk's API, its SMTP server, the
# read-back and the checks) as a static Linux program: bin/lmc-amd64 (hvx and KVM). Listmonk
# comes from its official image (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN fetches it).
# Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/lmc-amd64 .)
ls -l bin/lmc-amd64
