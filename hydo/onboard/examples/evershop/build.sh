#!/bin/sh
# Build the test client in hydo-client/ (evc) as a static Linux program: bin/evc-amd64. Needs Go
# 1.22 or newer. Run it in a clone of EverShop at commit 935c5b568c7a of the branch dev: hydo
# compose builds the app's image from the clone's Dockerfile.
set -eu
cd "$(dirname "$0")"
want=935c5b568c7aa281b9aa309bcf7ad6c3fb72d6fb
if [ -d .git ] && [ "$(git rev-parse HEAD)" != "$want" ]; then
  git fetch -q --depth 1 origin "$want" && git checkout -q "$want"
fi
mkdir -p bin
(cd hydo-client && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/evc-amd64 .)
ls -l bin/evc-amd64
# The hydo/ folder: hydo compose imports docker-compose.yml (it builds the app's image), then
# mkhydo.py adds the client, the readiness checks, the guest's size, and the workload of hydo/tail.yaml.
if [ ! -f hydo/hydo.yaml ] && command -v hydo >/dev/null 2>&1; then
  rm -rf hydo-gen && mkdir hydo-gen
  hydo compose docker-compose.yml --out hydo-gen/hydo.yaml --images-dir images
  cp hydo-gen/hydo-compose.lock.json hydo-gen/fetch-images.sh hydo/
  python3 mkhydo.py hydo-gen/hydo.yaml hydo/tail.yaml mkhydo.json hydo/hydo.yaml
fi
