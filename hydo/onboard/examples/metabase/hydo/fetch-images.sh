#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/metabase-metabase-v0.66.1-amd64.docker.tar ] || "$F" docker.io/metabase/metabase sha256:e980325b5d6c96eea242e436849f287a415215aa6ff5f8e3213959d1d122b0e8 metabase/metabase:v0.66.1 images/metabase-metabase-v0.66.1-amd64.docker.tar
[ -f images/postgres-16-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:93ae0bbaa24901043cb60b584589bc6b899e162bce714b9a78b2d4db5bbce11a postgres:16 images/postgres-16-amd64.docker.tar
ls -ld images/*.docker.tar
