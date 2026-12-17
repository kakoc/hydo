#!/bin/sh
# Build the test client in client/ (`gfc`: the dashboards of the workload through Grafana's HTTP
# API, the read-back and the checks) as a static Linux program: bin/gfc-amd64 (hvx and KVM).
# Grafana comes from its official image (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN
# fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/gfc-amd64 .)
ls -l bin/gfc-amd64
