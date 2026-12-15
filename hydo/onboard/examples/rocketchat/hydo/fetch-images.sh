#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
# compose.yml names registry.rocket.chat/rocketchat/rocket.chat; the same image is on Docker Hub.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/rocketchat-9.0.1-amd64.docker.tar ] || "$F" docker.io/rocketchat/rocket.chat sha256:7e379c43fa147714a3bcbe46dc5cb7da63fc38f6e80ceba75d40368b3ec3f60d rocketchat/rocket.chat:9.0.1 images/rocketchat-9.0.1-amd64.docker.tar
[ -f images/mongodb-8.2-ubi8-amd64.docker.tar ] || "$F" docker.io/mongodb/mongodb-community-server sha256:60ae83506b1e26a4e450abc06558d6762bf76a654da9ae1f2bff6bde4614dfc1 mongodb/mongodb-community-server:8.2-ubi8 images/mongodb-8.2-ubi8-amd64.docker.tar
[ -f images/nats-2.11-alpine-amd64.docker.tar ] || "$F" docker.io/library/nats sha256:a7d440bf0240e664ed74fc17c70d616e6ff4bb9890dc26f7276589daedd1e196 nats:2.11-alpine images/nats-2.11-alpine-amd64.docker.tar
ls -ld images/*.docker.tar
