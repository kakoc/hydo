#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/postgres-16-alpine-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:5d522d0586817f1c679d9ae2c1952fc2989fefe65d48738982b48501c558f6ee postgres:16-alpine images/postgres-16-alpine-amd64.docker.tar
[ -f images/clickhouse-24.12-alpine-amd64.docker.tar ] || "$F" docker.io/clickhouse/clickhouse-server sha256:58a8168a0a17a5694172cbe89b8d3f1f6c9a91182260c98e299e87da1b0d0d0b clickhouse/clickhouse-server:24.12-alpine images/clickhouse-24.12-alpine-amd64.docker.tar
[ -f images/plausible-ce-3.2.2-amd64.docker.tar ] || "$F" ghcr.io/plausible/community-edition sha256:f1c2fd0dc9793364f10c135c0ac47e3c821e36469cc84dc480cb2e740ced0de7 ghcr.io/plausible/community-edition:v3.2.2 images/plausible-ce-3.2.2-amd64.docker.tar
ls -ld images/*.docker.tar
