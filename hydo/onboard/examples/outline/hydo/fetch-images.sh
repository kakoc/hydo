#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/postgres-18.7-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:32f5fdbf4d27ebe0d4552313126a593400f40b21bff207e43617b2305838bce3 postgres:18.7 images/postgres-18.7-amd64.docker.tar
[ -f images/redis-8.12.0-amd64.docker.tar ] || "$F" docker.io/library/redis sha256:29f0fcb48d8fe958e80767ca3f92d30aae798f940f257764620be3eec1b2fce5 redis:8.12.0 images/redis-8.12.0-amd64.docker.tar
[ -f images/outlinewiki-outline-1.13.0-amd64.docker.tar ] || "$F" docker.io/outlinewiki/outline sha256:d3b1499bcc0de9522cda85f0d9d884bc5ee79e77a83bdb3fd012620a60810d43 outlinewiki/outline:1.13.0 images/outlinewiki-outline-1.13.0-amd64.docker.tar
ls -ld images/*.docker.tar
