#!/bin/sh
# Fetch the image by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/triliumnext-trilium-latest-amd64.docker.tar ] || "$F" docker.io/triliumnext/trilium sha256:a07b23d5e68fa2d685c7eb1bae5d95165a4935911cb09664511ef3bf9c1a23e0 triliumnext/trilium:latest images/triliumnext-trilium-latest-amd64.docker.tar
ls -ld images/*.docker.tar
