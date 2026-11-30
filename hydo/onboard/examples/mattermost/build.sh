#!/bin/sh
# Build the test client in client/ (`mmc`: the setup, the workload's writes, the read-back and
# the readiness check) as a static Linux program: bin/mmc-amd64. Mattermost's image is for amd64
# only, so the example runs on hvx and KVM. Needs Go 1.27.3 (GOTOOLCHAIN fetches it).
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/mmc-amd64 .)
ls -l bin/mmc-amd64
