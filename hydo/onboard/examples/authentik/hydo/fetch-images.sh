#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/postgres-16-alpine-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:5d522d0586817f1c679d9ae2c1952fc2989fefe65d48738982b48501c558f6ee postgres:16-alpine images/postgres-16-alpine-amd64.docker.tar
[ -f images/authentik-2026.11.0-amd64.docker.tar ] || "$F" ghcr.io/goauthentik/server sha256:8c0a4d243e1edd6ecb31b3147e9b799a3a85ce8c4d675d1ef1a2de450dec14b1 ghcr.io/goauthentik/server:2026.11.0 images/authentik-2026.11.0-amd64.docker.tar
ls -ld images/*.docker.tar
