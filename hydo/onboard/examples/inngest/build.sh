#!/bin/sh
# Build the test client in hydo-client/ (igc) and the test application in app/ (iga, on the
# Inngest Go SDK) as static Linux programs: bin/igc-amd64 and bin/iga-amd64. Needs Go 1.25 or newer.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd hydo-client && GOFLAGS=-mod=mod CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/igc-amd64 .)
(cd app && GOFLAGS=-mod=mod CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/iga-amd64 .)
ls -l bin/igc-amd64 bin/iga-amd64
# The hydo/ folder: `hydo compose` imports docker-compose.yml (the images by digest), then
# mkhydo.py adds the client, the readiness checks, the guest's size, and the workload of hydo/tail.yaml.
if [ ! -f hydo/hydo.yaml ] && command -v hydo >/dev/null 2>&1; then
  rm -rf hydo-gen && mkdir hydo-gen
  hydo compose docker-compose.yml --out hydo-gen/hydo.yaml --images-dir images
  cp hydo-gen/hydo-compose.lock.json hydo-gen/fetch-images.sh hydo/
  python3 mkhydo.py hydo-gen/hydo.yaml hydo/tail.yaml mkhydo.json hydo/hydo.yaml
fi
