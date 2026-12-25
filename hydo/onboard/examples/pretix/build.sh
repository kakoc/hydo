#!/bin/sh
# Build the test client in hydo-client/ (pxc) as a static Linux program: bin/pxc-amd64 (KVM and hvx).
# Needs Go 1.22 or newer; the client uses Go's PostgreSQL driver (lib/pq).
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd hydo-client && GOFLAGS=-mod=mod CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/pxc-amd64 .)
ls -l bin/pxc-amd64
# The hydo/ folder: `hydo compose` imports docker-compose.yml (the images by digest), then
# mkhydo.py adds the client, Pretix's readiness check and the workload of hydo/tail.yaml.
if [ ! -f hydo/hydo.yaml ] && command -v hydo >/dev/null 2>&1; then
  rm -rf hydo-gen && mkdir hydo-gen
  hydo compose docker-compose.yml --out hydo-gen/hydo.yaml --images-dir images
  cp hydo-gen/hydo-compose.lock.json hydo-gen/fetch-images.sh hydo/
  python3 mkhydo.py hydo-gen/hydo.yaml hydo/tail.yaml hydo/hydo.yaml
fi
