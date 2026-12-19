#!/bin/sh
# Build the test client in client/ (`umc`: the websites, page views and ids of the workload through
# Umami's HTTP API, the read-back and the checks) as a static Linux program: bin/umc-amd64 (hvx and
# KVM). Umami and PostgreSQL come from their official images (hydo/fetch-images.sh). Needs Go
# 1.27.3 (GOTOOLCHAIN fetches it). Works on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/umc-amd64 .)
ls -l bin/umc-amd64
