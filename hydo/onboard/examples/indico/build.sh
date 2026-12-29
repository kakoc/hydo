#!/bin/sh
# Build the test client in hydo-client/ (inc) as a static Linux program: bin/inc-amd64. Needs Go
# 1.22 or newer. Run it in a clone of Indico at its tag v3.3.15, with compose/ copied in.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
cp native/setup.py hydo-client/setup.py   # embedded in the client (inc setup-b64)
(cd hydo-client && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/inc-amd64 .)
ls -l bin/inc-amd64
# The hydo/ folder: hydo compose imports docker-compose.yml, then
# mkhydo.py adds the client, the readiness checks, the guest's size, and the workload of hydo/tail.yaml.
if [ ! -f hydo/hydo.yaml ] && command -v hydo >/dev/null 2>&1; then
  rm -rf hydo-gen && mkdir hydo-gen
  hydo compose docker-compose.yml --out hydo-gen/hydo.yaml --images-dir images
  cp hydo-gen/hydo-compose.lock.json hydo-gen/fetch-images.sh hydo/ && cp hydo-gen/hydo.yaml hydo/hydo-gen.yaml
  python3 mkhydo.py hydo-gen/hydo.yaml hydo/tail.yaml mkhydo.json hydo/hydo.yaml
fi
