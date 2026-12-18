#!/bin/sh
# Build the test programs this example runs and the C library they load, for linux/amd64:
#   bin/extended-56.0.0.test  DataFusion 56.0.0, the newest release, test target extended_tests
#   bin/extended-main.test    DataFusion main at MAIN_COMMIT, the same target
#   bin/lib/                  ld-linux-x86-64.so.2, libc.so.6, libm.so.6, libgcc_s.so.1 from
#                             Ubuntu 24.04's packages, by sha256 (the programs are dynamic)
# Each program is `cargo test --profile ci -p datafusion --features extended_tests --test
# extended_tests --no-run`, as DataFusion's CI builds its extended tests, with the build paths
# remapped and the symbols stripped.
# Needs a Linux x86_64 host with git, curl, ar, strip and Rust 1.99.1 (rustup; the version that
# DataFusion's rust-toolchain.toml pins).
#   sh build-test.sh
#   DF_SRC=<dir> sh build-test.sh      # reuse a clone
set -eu
cd "$(dirname "$0")"
HERE=$(pwd)
TAG_COMMIT=56.0.0
MAIN_COMMIT=fbe66d796fbfbdefa7566e77e0abaf024bcdafed   # main, 2026-12-18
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
git -C "$SRC" fetch -q origin "$MAIN_COMMIT" "refs/tags/$TAG_COMMIT:refs/tags/$TAG_COMMIT"
mkdir -p bin/lib
CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}
build() {   # output name; the checkout is prepared by the caller
  json=$WORK/build-$1.json
  ( cd "$SRC" && CARGO_INCREMENTAL=0 CARGO_TARGET_DIR="$WORK/target" \
      RUSTFLAGS="--remap-path-prefix=$WORK/target=/target --remap-path-prefix=$SRC=/datafusion --remap-path-prefix=$CARGO_HOME=/cargo" \
      CFLAGS="-ffile-prefix-map=$WORK/target=/target -ffile-prefix-map=$SRC=/datafusion -ffile-prefix-map=$CARGO_HOME=/cargo" \
      cargo +$RUST test -j "${JOBS:-4}" --profile ci -p datafusion --features extended_tests \
      --test extended_tests --no-run --locked --target x86_64-unknown-linux-gnu \
      --message-format=json-render-diagnostics > "$json" )
  exe=$(grep -o '"executable":"[^"]*extended_tests-[^"]*"' "$json" | tail -1 | cut -d'"' -f4)
  strip -o "bin/$1" "$exe"
}
git -C "$SRC" -c advice.detachedHead=false checkout -q -f "$TAG_COMMIT"
build extended-56.0.0.test
git -C "$SRC" -c advice.detachedHead=false checkout -q -f "$MAIN_COMMIT"
build extended-main.test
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
check() {   # file sha256
  got=$( (sha256sum "$1" 2>/dev/null || shasum -a 256 "$1") | cut -d' ' -f1)
  if [ "$got" = "$2" ]; then echo "$1 ok"; else echo "$1: sha256 $got, expected $2" >&2; exit 1; fi
}
check bin/lib/ld-linux-x86-64.so.2 c20a2dc8917c755f02b94049356320fe1f62ac7d9f8994731f807d9df39302da
check bin/lib/libc.so.6 3a15d66867d83762c7f2f1e37359cb8f6c5743edb369c65285cb0b1c4f7498bf
check bin/lib/libm.so.6 fce00b6f25f459cf4ae0b7fae4257909a1a8a86f9149e7c029a5d617baf1ccd0
check bin/lib/libgcc_s.so.1 d93224d2b0dab4247598be683adca02f5cf00586f99c187579cd7e92058fb7cb
sha256sum bin/extended-*.test
