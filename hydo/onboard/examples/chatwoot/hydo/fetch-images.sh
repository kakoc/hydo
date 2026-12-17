#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/chatwoot-chatwoot-latest-amd64.docker.tar ] || "$F" docker.io/chatwoot/chatwoot sha256:cb3f829621f946d98104d0d9af79f569fa48dfe9664070e3d3e57284b1b58098 chatwoot/chatwoot:latest images/chatwoot-chatwoot-latest-amd64.docker.tar
[ -f images/pgvector-pgvector-pg16-amd64.docker.tar ] || "$F" docker.io/pgvector/pgvector sha256:e838cd233b5941791bc946b55c6bfc7daa2eaab344941e33345e734908a940d5 pgvector/pgvector:pg16 images/pgvector-pgvector-pg16-amd64.docker.tar
[ -f images/redis-alpine-amd64.docker.tar ] || "$F" docker.io/library/redis sha256:784c64a831a6005c2f37c2a3442beb9713360aa91f4c8c89e85af2a0e8428c1d redis:alpine images/redis-alpine-amd64.docker.tar
ls -ld images/*.docker.tar
