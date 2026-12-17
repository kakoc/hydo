#!/bin/sh
# Fetch the image by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/gotify-server-latest-amd64.docker.tar ] || "$F" docker.io/gotify/server sha256:52ef667159da66e0af71b53f080ed7ebbb4690a5e828c78b3b78a9074f0ded5c gotify/server:latest images/gotify-server-latest-amd64.docker.tar
ls -ld images/*.docker.tar
