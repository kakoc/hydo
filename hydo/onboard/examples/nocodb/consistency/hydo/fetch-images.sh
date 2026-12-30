#!/bin/sh
# Fetch the images by digest into images/ (hydo-build never pulls). Needs hydo-fetch-image (it
# comes with hydo) and network access, once. The example runs on x86_64.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
[ -f images/nocodb-2026.11.0-amd64.docker.tar ] || "$F" docker.io/nocodb/nocodb sha256:8ece332c2ebcf55aba9f7b1669b41995b983e91641b305d67aff6d4e237e2897 nocodb/nocodb:2026.11.0 images/nocodb-2026.11.0-amd64.docker.tar
[ -f images/postgres-17.10-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:dbbeb22a65db2503050cdbbe5e78f017478f10a1002a226463f049dbb017e99b postgres:17.10 images/postgres-17.10-amd64.docker.tar
[ -f images/redis-7-amd64.docker.tar ] || "$F" docker.io/library/redis sha256:db5f4f7bb77caf012de2902f3b4667ff020a9e6b67e4216a027b58f72ba90eb4 redis:7 images/redis-7-amd64.docker.tar
ls -ld images/*.docker.tar
