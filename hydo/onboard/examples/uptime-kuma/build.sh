#!/bin/sh
# Build the test client in client/ (`ukc`: the monitors and their pushed heartbeats through
# Uptime Kuma's Socket.IO events and push API, the read-back and the checks) as a static Linux
# program: bin/ukc-amd64 (hvx and KVM). Uptime Kuma comes from its official image
# (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/ukc-amd64 .)
ls -l bin/ukc-amd64
