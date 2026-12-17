#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/twentycrm-twenty-latest-amd64.docker.tar ] || "$F" docker.io/twentycrm/twenty sha256:c3df1f29c61b62958e31c806f1e735cc9891455e01194cd05ce45c2060780fa6 twentycrm/twenty:latest images/twentycrm-twenty-latest-amd64.docker.tar
[ -f images/postgres-16-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:93ae0bbaa24901043cb60b584589bc6b899e162bce714b9a78b2d4db5bbce11a postgres:16 images/postgres-16-amd64.docker.tar
[ -f images/redis-latest-amd64.docker.tar ] || "$F" docker.io/library/redis sha256:4c66dca3c1a2ef28c0f5967e7a12302740a331785af5d39450e02d024b234177 redis:latest images/redis-latest-amd64.docker.tar
ls -ld images/*.docker.tar
