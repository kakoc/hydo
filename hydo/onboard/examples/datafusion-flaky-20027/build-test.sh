#!/bin/sh
# Build the programs this example runs and the C library they load, for linux/amd64. Each is the
# doctest of `spill_pool::channel` as a program (spill_channel.rs), built in the profile `ci` from
# one commit of DataFusion:
#   bin/spill-buggy     1799c314~1, the parent of pull request 20159 (the commit before the fix)
#   bin/spill-fixed     1799c314, pull request 20159 "Fix Arrow Spill Underrun"
#   bin/spill-56.0.0    the release 56.0.0
#   bin/lib/            ld-linux-x86-64.so.2, libc.so.6, libm.so.6, libgcc_s.so.1 from Ubuntu
#                       24.04's packages, by sha256 (the programs are dynamic)
# Needs a Linux x86_64 host with git, curl, ar, strip and Rust 1.99.1 (rustup).
#   sh build-test.sh
#   DF_SRC=<dir> sh build-test.sh      # reuse a clone (its work tree is checked out and reset)
set -eu
cd "$(dirname "$0")"
HERE=$(pwd)
FIX_COMMIT=1799c314c1a0f95ac0a8a031c9562b7acf7f83e5   # main, 2026-02-06, pull request 20159
RUST=1.99.1
SNAP=https://snapshot.ubuntu.com/ubuntu/20261101T000000Z/pool/main
LIBC_DEB=$SNAP/g/glibc/libc6_2.39-0ubuntu8.9_amd64.deb
LIBC_DEB_SHA=ff5557d99b51f761c4b7c92368b9cc45565eda17df9bf9eb4b134d09825008be
LIBGCC_DEB=$SNAP/g/gcc-14/libgcc-s1_14.2.0-4ubuntu2~24.04.1_amd64.deb
LIBGCC_DEB_SHA=aa7fadbe33b78bcf99885318040601c550c208929565b179891d9a3cc2aa68cd
SRC=${DF_SRC:-$HERE/work/datafusion}
WORK=$(dirname "$SRC")
if [ ! -d "$SRC/.git" ]; then
  git clone -q https://github.com/apache/datafusion.git "$SRC"
fi
git -C "$SRC" fetch -q origin "$FIX_COMMIT" "refs/tags/56.0.0:refs/tags/56.0.0"
mkdir -p bin/lib
CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
build() {   # commit output-name
  git -C "$SRC" -c advice.detachedHead=false checkout -q -f "$1"
  mkdir -p "$SRC/datafusion/physical-plan/examples"
  cp spill_channel.rs "$SRC/datafusion/physical-plan/examples/spill_channel.rs"
  json=$WORK/build-$2.json
  ( cd "$SRC" && CARGO_INCREMENTAL=0 CARGO_TARGET_DIR="$WORK/target-spill" \
      RUSTFLAGS="--remap-path-prefix=$WORK/target-spill=/target --remap-path-prefix=$SRC=/datafusion --remap-path-prefix=$CARGO_HOME=/cargo" \
      CFLAGS="-ffile-prefix-map=$WORK/target-spill=/target -ffile-prefix-map=$SRC=/datafusion -ffile-prefix-map=$CARGO_HOME=/cargo" \
      cargo +$RUST build -j "${JOBS:-4}" --profile ci -p datafusion-physical-plan --example spill_channel \
      --locked --target x86_64-unknown-linux-gnu --message-format=json-render-diagnostics > "$json" )
  rm -f "$SRC/datafusion/physical-plan/examples/spill_channel.rs"
  exe=$(grep -o '"executable":"[^"]*spill_channel[^"]*"' "$json" | tail -1 | cut -d'"' -f4)
  strip -o "bin/$2" "$exe"
}
build "$FIX_COMMIT~1" spill-buggy
build "$FIX_COMMIT" spill-fixed
build 56.0.0 spill-56.0.0
fetch_deb() {   # url sha256 member...
  url=$1; sha=$2; shift 2
  d=$WORK/deb.$$; rm -rf "$d"; mkdir -p "$d"
  curl -fsSL --retry 3 -o "$d/p.deb" "$url"
  got=$( (sha256sum "$d/p.deb" 2>/dev/null || shasum -a 256 "$d/p.deb") | cut -d' ' -f1)
  [ "$got" = "$sha" ] || { echo "$url: sha256 $got, expected $sha" >&2; exit 1; }
  ( cd "$d" && ar x p.deb && tar xf data.tar.* )
  for m in "$@"; do cp "$d/$m" bin/lib/; done
  rm -rf "$d"
}
fetch_deb "$LIBC_DEB" "$LIBC_DEB_SHA" usr/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2 \
  usr/lib/x86_64-linux-gnu/libc.so.6 usr/lib/x86_64-linux-gnu/libm.so.6
fetch_deb "$LIBGCC_DEB" "$LIBGCC_DEB_SHA" usr/lib/x86_64-linux-gnu/libgcc_s.so.1
sha256sum bin/spill-* bin/lib/*
