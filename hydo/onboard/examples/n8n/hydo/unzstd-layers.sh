#!/bin/sh
# unzstd-layers.sh <image.docker.tar>: replace every zstd-compressed layer of a `docker save`
# archive with the same layer uncompressed, in place. hydo-build 0.9.0 reads gzip and plain
# layers but not zstd, and n8nio/n8n:2.49.9 has zstd layers (RESULTS.md, "What hydo lacked").
# The layers' contents, and so the image's diff_ids, stay the same. Needs zstd and tar.
set -eu
T=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
command -v zstd >/dev/null || { echo "unzstd-layers.sh: needs zstd on PATH" >&2; exit 1; }
D=$(mktemp -d "${TMPDIR:-/tmp}/unzstd.XXXXXX")
trap 'rm -rf "$D"' EXIT
tar -xf "$T" -C "$D"
n=0
for f in "$D"/*.tar; do
  if [ "$(head -c 4 "$f" | od -An -tx1 | tr -d ' \n')" = "28b52ffd" ]; then
    zstd -q -d -c "$f" > "$f.plain" && mv "$f.plain" "$f"
    n=$((n + 1))
  fi
done
if [ "$n" -gt 0 ]; then
  (cd "$D" && tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -cf "$T.new" .)
  mv "$T.new" "$T"
fi
echo "unzstd-layers.sh: $T: $n zstd layers made plain"
