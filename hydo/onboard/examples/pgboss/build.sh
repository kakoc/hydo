#!/bin/sh
# Build the test client in hydo-client/ (bgc) as a static Linux program, and bundle the test
# application app/bga.js with pg-boss 12.43.0 and pg into one file (bin/bga.js) for the node:22
# image. Needs Go 1.22 or newer, Node.js and npm.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd hydo-client && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/bgc-amd64 .)
nb=$(mktemp -d)
cp app/bga.js "$nb/"
(cd "$nb" && npm init -y >/dev/null && npm install --no-audit --no-fund --silent pg-boss@12.43.0 pg@8.23.1 esbuild@0.28.2 >/dev/null \
   && npx esbuild bga.js --bundle --platform=node --target=node22 --external:pg-native --outfile=bga.bundle.js --log-level=warning)
cp "$nb/bga.bundle.js" bin/bga.js
rm -rf "$nb"
ls -l bin/bgc-amd64 bin/bga.js
# The hydo/ folder: `hydo compose` imports docker-compose.yml (the images by digest), then
# mkhydo.py adds the client, the readiness checks, the guest's size, and the workload of hydo/tail.yaml.
if [ ! -f hydo/hydo.yaml ] && command -v hydo >/dev/null 2>&1; then
  rm -rf hydo-gen && mkdir hydo-gen
  hydo compose docker-compose.yml --out hydo-gen/hydo.yaml --images-dir images
  cp hydo-gen/hydo-compose.lock.json hydo-gen/fetch-images.sh hydo/
  python3 mkhydo.py hydo-gen/hydo.yaml hydo/tail.yaml mkhydo.json hydo/hydo.yaml
fi
