#!/bin/sh
# Fetch the image by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/index.docker.io-appsmith-appsmith-ce-v2.8.2-amd64.docker.tar ] || "$F" index.docker.io/appsmith/appsmith-ce sha256:d2856979982f751bc1929dde6c71e7e93d547474381a6de259c5f0f91b754b7d index.docker.io/appsmith/appsmith-ce:v2.8.2 images/index.docker.io-appsmith-appsmith-ce-v2.8.2-amd64.docker.tar
ls -ld images/*.docker.tar
