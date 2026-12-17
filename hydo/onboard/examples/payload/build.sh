#!/bin/sh
# Build the test client in client/ (`pyc`: the notes and logins of the workload through the app's
# REST API, the read-back and the checks) as a static Linux program, bin/pyc-amd64, and the
# Payload app in app/ (the blank template of create-payload-app 3.97.0 with the collection notes)
# for production: pnpm install, next build, and pnpm prune --prod. The app goes into the guest's
# root as it is (hydo/hydo.yaml, root.files), so build it on Linux x86_64, where its native
# modules match the guest. Needs Go 1.27.3 (GOTOOLCHAIN fetches it), Node.js 24 and pnpm 10.28.2
# (corepack). MongoDB and Node.js come from their official images (hydo/fetch-images.sh).
set -eu
cd "$(dirname "$0")"
mkdir -p bin
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/pyc-amd64 .)
ls -l bin/pyc-amd64
cd app
[ -f .env ] || printf 'DATABASE_URL=mongodb://mongo/app\nPAYLOAD_SECRET=hydo-example-secret-0123456789\n' > .env
pnpm install --frozen-lockfile
NEXT_TELEMETRY_DISABLED=1 pnpm build
rm -rf .next/cache && mkdir .next/cache   # an empty mount point: hydo.yaml puts a tmpfs there
CI=true pnpm prune --prod
du -sh node_modules .next
