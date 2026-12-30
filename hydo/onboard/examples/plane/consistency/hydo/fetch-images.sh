#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/plane-backend-1.5.1-amd64.docker.tar ] || "$F" docker.io/makeplane/plane-backend sha256:ebea4a8517f64d5a4531ba205d5565bd25838eb1996fa7d88195f7c6b981258b makeplane/plane-backend:v1.5.1 images/plane-backend-1.5.1-amd64.docker.tar
[ -f images/postgres-15.7-alpine-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:cd323413f3ec037de622fdc2724215170f32045f6ac5a940d80e988862df45ea postgres:15.7-alpine images/postgres-15.7-alpine-amd64.docker.tar
[ -f images/valkey-7.2.11-alpine-amd64.docker.tar ] || "$F" docker.io/valkey/valkey sha256:4c8d459cc26a2a7f55109fcafea181df38eb63c3ea193c0db21263dd4d6240d9 valkey/valkey:7.2.11-alpine images/valkey-7.2.11-alpine-amd64.docker.tar
[ -f images/rabbitmq-3.13.6-management-alpine-amd64.docker.tar ] || "$F" docker.io/library/rabbitmq sha256:567378bee7c4b7401bc5165e3ff406c4481ae3cbd9daed4ad3c2821bd97ae3f4 rabbitmq:3.13.6-management-alpine images/rabbitmq-3.13.6-management-alpine-amd64.docker.tar
ls -ld images/*.docker.tar
