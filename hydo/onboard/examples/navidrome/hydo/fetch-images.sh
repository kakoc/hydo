#!/bin/sh
# Fetch the image by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/deluan-navidrome-latest-amd64.docker.tar ] || "$F" docker.io/deluan/navidrome sha256:318fc74c90d9483804c937c1e7c3481430f5e55f737026677413dc2f9183c975 deluan/navidrome:latest images/deluan-navidrome-latest-amd64.docker.tar
ls -ld images/*.docker.tar
