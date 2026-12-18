#!/bin/sh
# Fetch the images of Ballista 56.0.0 by digest into images/ (hydo-build never pulls). The
# project publishes its images on ghcr.io, for linux/amd64 only; the Compose file's names
# (apache/datafusion-ballista-*:latest on Docker Hub) do not exist there. Needs hydo-fetch-image
# (it comes with hydo) and network access, once.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/ballista-scheduler-56.0.0-amd64.docker.tar ] || "$F" ghcr.io/apache/datafusion-ballista-scheduler sha256:a97c5238f1833e6502d5691aed05a14e2791eeaa956fe45e1e0679042cfe0da5 ghcr.io/apache/datafusion-ballista-scheduler:56.0.0 images/ballista-scheduler-56.0.0-amd64.docker.tar
[ -f images/ballista-executor-56.0.0-amd64.docker.tar ] || "$F" ghcr.io/apache/datafusion-ballista-executor sha256:62f8ba18b1e06c01f7448f8527abaf51c7d8f65ea832560dce1ac25f5c2ac0ad ghcr.io/apache/datafusion-ballista-executor:56.0.0 images/ballista-executor-56.0.0-amd64.docker.tar
