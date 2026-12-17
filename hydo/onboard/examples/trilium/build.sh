#!/bin/sh
# Build the test client in client/ (`tlc`: the notes of the workload through Trilium's ETAPI, the
# read-back and the checks) as a static Linux program: bin/tlc-amd64 (hvx and KVM). Trilium comes
# from its official image (hydo/fetch-images.sh). Needs Go 1.27.3 (GOTOOLCHAIN fetches it). Works
# on a Mac and on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/tlc-amd64 .)
ls -l bin/tlc-amd64
