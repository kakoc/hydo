#!/bin/sh
# Fetch the image of the three nodes by digest into images/ (hydo-build never pulls). Needs
# hydo-fetch-image (it comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/scylladb-scylla-2026.4.0-amd64.docker.tar ] || "$F" docker.io/scylladb/scylla sha256:3f3f6f8d5a7609bdcf9c9bd6a4e0162aa6173d6715bc392547d9ae655bf6e2b8 scylladb/scylla:2026.4.0 images/scylladb-scylla-2026.4.0-amd64.docker.tar
ls -ld images/scylladb-scylla-2026.4.0-amd64.docker.tar
