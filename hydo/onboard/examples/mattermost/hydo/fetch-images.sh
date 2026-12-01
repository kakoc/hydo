#!/bin/sh
# Copy the images by digest into hydo/images/ (network, once): Mattermost Team Edition, whose
# image is for amd64 only, and PostgreSQL 16. The digests are the amd64 manifests of the tags.
set -eu
cd "$(dirname "$0")"
F=${HYDO_FETCH_IMAGE:-$(command -v hydo-fetch-image || true)}
[ -n "$F" ] || { echo "fetch-images.sh: hydo-fetch-image not found (put hydo's bin directory on PATH, or set HYDO_FETCH_IMAGE)" >&2; exit 1; }
mkdir -p images
# the latest release (2026-11-05)
[ -f images/mattermost-team-edition-12.1.0-amd64.docker.tar ] || "$F" docker.io/mattermost/mattermost-team-edition sha256:fbefa692c4789e526b46abd399d93c0971522a39d7c087408377a080f8655bf9 mattermost/mattermost-team-edition:12.1.0 images/mattermost-team-edition-12.1.0-amd64.docker.tar
[ -f images/postgres-16.16-amd64.docker.tar ] || "$F" docker.io/library/postgres sha256:e8a7960781a4aeb21928aa4565124f0e469bd27e0bcc4321d8b9102145312f84 postgres:16.16 images/postgres-16.16-amd64.docker.tar
ls -ld images/*
