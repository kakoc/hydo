#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64. The Strapi image itself
# is built by ../build.sh on top of node:22-bookworm-slim.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/postgres-16-alpine-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:5d522d0586817f1c679d9ae2c1952fc2989fefe65d48738982b48501c558f6ee postgres:16-alpine images/postgres-16-alpine-amd64.docker.tar
[ -f images/node-22-bookworm-slim-amd64.docker.tar ] || "$F" docker.io/library/node sha256:7d44e1134e45410e9d513b5b0ca605e0d5b2140eee40fcf77e85f3dded87e4ce node:22-bookworm-slim images/node-22-bookworm-slim-amd64.docker.tar
ls -ld images/*.docker.tar
