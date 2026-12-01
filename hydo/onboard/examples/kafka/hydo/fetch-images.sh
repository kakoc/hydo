#!/bin/sh
# Copy the Apache Kafka image by digest into hydo/images/ (network, once). The digests are the
# platform manifests of apache/kafka:<version> (the registry's image index). ARCHS names the
# platforms to copy (default: both).
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
get() {   # get <version> <arm64 manifest digest> <amd64 manifest digest>
  for a in ${ARCHS:-arm64 amd64}; do
    d=$2; [ "$a" = amd64 ] && d=$3
    [ -f "images/kafka-$1-$a.docker.tar" ] || "$F" docker.io/apache/kafka "sha256:$d" "apache/kafka:$1" "images/kafka-$1-$a.docker.tar"
  done
}
# the latest release (2026-10-22)
get 4.4.0 77b56ddfb7104fc5814a3d0127fcff49983220c7c7ad9bfc1f0af4d439228329 76af3d0116abbb33b4cd964af410d4921c33d1f663e7a95d5453a9c35a84869b
ls -ld images/*
