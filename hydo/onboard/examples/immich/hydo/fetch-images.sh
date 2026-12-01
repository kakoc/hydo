#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/immich-postgres-14-vc043-amd64.docker.tar ] || "$F" ghcr.io/immich-app/postgres sha256:b1d33572a9a0634aa6d344077467ad32847812a37fa3859f702952cba22a2f55 ghcr.io/immich-app/postgres:14-vectorchord0.4.3-pgvectors0.2.0 images/immich-postgres-14-vc043-amd64.docker.tar
[ -f images/valkey-9-amd64.docker.tar ] || "$F" docker.io/valkey/valkey sha256:ac9c858b86dc81f3482d53a9d854547379a5f41e012500f839ab257c399063e0 valkey/valkey:9 images/valkey-9-amd64.docker.tar
[ -f images/immich-server-3.4.2-amd64.docker.tar ] || "$F" ghcr.io/immich-app/immich-server sha256:17eee2e51be12fe7c2d0bc0b5a851c5ffbdf62fca97b975373df7c5d62a13b4b ghcr.io/immich-app/immich-server:v3.4.2 images/immich-server-3.4.2-amd64.docker.tar
ls -ld images/*.docker.tar
