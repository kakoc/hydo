#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/node-22.23.5-alpine-amd64.docker.tar ] || "$F" docker.io/library/node sha256:6a0bf90f61533d4e81c50cde9fef48e29ee57f96ad8c8fe55b1d2dbeb234cb5f node:22.23.5-alpine images/node-22.23.5-alpine-amd64.docker.tar
[ -f images/mongo-latest-amd64.docker.tar ] || "$F" docker.io/library/mongo sha256:d1abe5d5fdd87e8f4b69dc66cc7f969d56dc723de91cb17bb5a56ab428f06dd8 mongo:latest images/mongo-latest-amd64.docker.tar
ls -ld images/*.docker.tar
