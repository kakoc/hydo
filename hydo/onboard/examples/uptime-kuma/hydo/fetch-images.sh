#!/bin/sh
# Fetch the image by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/louislam-uptime-kuma-2-amd64.docker.tar ] || "$F" docker.io/louislam/uptime-kuma sha256:42cb991ea7745dfe700576731794746bc625b7a694ebd2eb0c7e75cd3c120a2f louislam/uptime-kuma:2 images/louislam-uptime-kuma-2-amd64.docker.tar
ls -ld images/*.docker.tar
