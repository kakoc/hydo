#!/bin/sh
# Build the test client in hydo-client/ (bqc) as a static Linux program, and bundle the test
# application app/bqa.js with BullMQ 6.9.1, pg and ioredis into one file (bin/bqa.js) for the
# node:22 image. Needs Go 1.22 or newer, Node.js and npm.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd hydo-client && CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/bqc-amd64 .)
nb=$(mktemp -d)
cp app/bqa.js "$nb/"
(cd "$nb" && npm init -y >/dev/null && npm install --no-audit --no-fund --silent bullmq@6.9.1 pg@8.23.1 ioredis@5.11.1 esbuild@0.28.2 >/dev/null \
   && npx esbuild bqa.js --bundle --platform=node --target=node22 --external:pg-native --outfile=bqa.bundle.js --log-level=warning)
cp "$nb/bqa.bundle.js" bin/bqa.js
rm -rf "$nb"
ls -l bin/bqc-amd64 bin/bqa.js
