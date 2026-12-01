#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/valkey-9-alpine-amd64.docker.tar ] || "$F" docker.io/valkey/valkey sha256:ca8d8948b0cba1138480c813db24b6bdcad15d6e72a506c09905028d200a1ad0 valkey/valkey:9-alpine images/valkey-9-alpine-amd64.docker.tar
[ -f images/postgres-18.7-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:32f5fdbf4d27ebe0d4552313126a593400f40b21bff207e43617b2305838bce3 postgres:18.7 images/postgres-18.7-amd64.docker.tar
[ -f images/paperless-ngx-3.5.1-amd64.docker.tar ] || "$F" ghcr.io/paperless-ngx/paperless-ngx sha256:f477d12a1ff8740d9a32bccc50814cd7740bf00d5e2694c294ae0334bb956539 ghcr.io/paperless-ngx/paperless-ngx:3.5.1 images/paperless-ngx-3.5.1-amd64.docker.tar
ls -ld images/*.docker.tar
