#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/zulip-server-13.5-0-amd64.docker.tar ] || "$F" ghcr.io/zulip/zulip-server sha256:df1df1c187713abfe84567bda230d717ca963052f0408f0bd57a764347029d40 ghcr.io/zulip/zulip-server:13.5-0 images/zulip-server-13.5-0-amd64.docker.tar
[ -f images/zulip-postgresql-14-amd64.docker.tar ] || "$F" docker.io/zulip/zulip-postgresql sha256:d3ced1ce2473034ca67b6a125c8f274adcfe1196f9359d745d856b4da4c25d2e zulip/zulip-postgresql:14 images/zulip-postgresql-14-amd64.docker.tar
[ -f images/memcached-alpine-amd64.docker.tar ] || "$F" docker.io/library/memcached sha256:5f3f3f561ab9afe2bc54d1276498fa75c1549a9ca372df3524ca1e77a5490d9f memcached:alpine images/memcached-alpine-amd64.docker.tar
[ -f images/rabbitmq-4.2-amd64.docker.tar ] || "$F" docker.io/library/rabbitmq sha256:2bb10fc9dd91427c61979f544b0c0e34e648221fbd18af4d676aeacf5dbe0519 rabbitmq:4.2 images/rabbitmq-4.2-amd64.docker.tar
[ -f images/redis-alpine-amd64.docker.tar ] || "$F" docker.io/library/redis sha256:784c64a831a6005c2f37c2a3442beb9713360aa91f4c8c89e85af2a0e8428c1d redis:alpine images/redis-alpine-amd64.docker.tar

# the server's image without its build's tools (slim-image.py says why)
[ -f images/zulip-server-13.5-0-slim-amd64.docker.tar ] || python3 slim-image.py images/zulip-server-13.5-0-amd64.docker.tar images/zulip-server-13.5-0-slim-amd64.docker.tar hydo-local/zulip-server:13.5-0-slim \
  /root/.cache /srv/zulip-golang-1.26.0/src /srv/zulip-golang-1.26.0/pkg /srv/zulip-golang-1.26.0/test /srv/zulip-golang-1.26.0/api \
  /usr/libexec/gcc /usr/lib/gcc /usr/bin/x86_64-linux-gnu-lto-dump-13 /usr/include /srv/zulip-node/include
ls -ld images/*.docker.tar
