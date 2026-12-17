#!/bin/sh
# Fetch the image by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/grafana-grafana-enterprise-latest-amd64.docker.tar ] || "$F" docker.io/grafana/grafana-enterprise sha256:7e0a86a7ee54e4f6c748b01c639f769f1b977cc435ea61f7e3d8fe0912f067b8 grafana/grafana-enterprise:latest images/grafana-grafana-enterprise-latest-amd64.docker.tar
ls -ld images/*.docker.tar
