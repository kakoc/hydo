#!/bin/sh
# Build the example's two programs, on x86_64 Linux with network access:
# - hydo/images/strapi-5.66.0-amd64.docker.tar: a Strapi 5.66.0 app as Strapi's deployment guide
#   builds it (`npx create-strapi` with PostgreSQL, the content type of app/, `npm run build`),
#   added as one layer to node:22-bookworm-slim (mkimage.py). Strapi publishes no image of its own.
#   Needs node 22.24.0 (the image's) on PATH, and python3.
# - bin/stc-amd64: the test client in client/ (`stc`), a static Linux program. Needs Go 1.27.3
#   (GOTOOLCHAIN fetches it).
# The app's npm packages are not pinned by digest: a rebuild later can give other bytes.
set -eu
cd "$(dirname "$0")"
HERE=$(pwd)
mkdir -p bin build hydo/images
(cd client && GOTOOLCHAIN=go1.27.3 CGO_ENABLED=0 GOOS=linux GOARCH=amd64 \
   go build -trimpath -buildvcs=false -ldflags "-s -w -buildid=" -o ../bin/stc-amd64 .)
ls -l bin/stc-amd64
[ -f hydo/images/strapi-5.66.0-amd64.docker.tar ] && exit 0
[ "$(node --version)" = v22.24.0 ] || { echo "build.sh: needs node v22.24.0 on PATH" >&2; exit 1; }
[ -f hydo/images/node-22-bookworm-slim-amd64.docker.tar ] || sh hydo/fetch-images.sh
export STRAPI_TELEMETRY_DISABLED=true
rm -rf build/app
(cd build && npx --yes create-strapi@5.66.0 app --no-run --js --use-npm --install --no-example \
   --no-git-init --non-interactive --dbclient postgres --dbhost db --dbport 5432 --dbname strapi \
   --dbusername strapi --dbpassword strapi --dbssl false)
cp -R app/. build/app/
# the secrets come from hydo.yaml's env:, as a Compose file's environment gives them
rm -f build/app/.env
(cd build/app && NODE_ENV=production npm run build)
python3 mkimage.py hydo/images/node-22-bookworm-slim-amd64.docker.tar build/app /opt/app \
  hydo/images/strapi-5.66.0-amd64.docker.tar strapi-hydo:5.66.0
