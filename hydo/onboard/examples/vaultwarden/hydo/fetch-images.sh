#!/bin/sh
# Fetch the image by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/vaultwarden-server-latest-amd64.docker.tar ] || "$F" docker.io/vaultwarden/server sha256:f8863ab2519364bfc657144006682a830784e0bb501606d5e34516ee76b60b5c vaultwarden/server:latest images/vaultwarden-server-latest-amd64.docker.tar
ls -ld images/*.docker.tar
