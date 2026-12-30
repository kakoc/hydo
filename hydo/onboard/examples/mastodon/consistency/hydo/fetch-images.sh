#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/postgres-14-alpine-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:33aaef7032af664d3570377b9f73877a55caca56661da7297516287f238b6354 postgres:14-alpine images/postgres-14-alpine-amd64.docker.tar
[ -f images/redis-7-alpine-amd64.docker.tar ] || "$F" docker.io/library/redis sha256:e4ee3e03ce8f75471f40937a7c6b2b0e500390b6812fcdf5cb32c01295ded446 redis:7-alpine images/redis-7-alpine-amd64.docker.tar
[ -f images/mastodon-5.0.2-amd64.docker.tar ] || "$F" ghcr.io/mastodon/mastodon sha256:2c3f866f1828db407981cfd6ceaf56589511fb0b3f2f50d4830bf42ee1b5c978 ghcr.io/mastodon/mastodon:v5.0.2 images/mastodon-5.0.2-amd64.docker.tar
[ -f images/mastodon-streaming-5.0.2-amd64.docker.tar ] || "$F" ghcr.io/mastodon/mastodon-streaming sha256:49eb4addb4f97240ad95cce91173288db8eea4d4f923a14060d6140e6685d4b8 ghcr.io/mastodon/mastodon-streaming:v5.0.2 images/mastodon-streaming-5.0.2-amd64.docker.tar
ls -ld images/*.docker.tar
