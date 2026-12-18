#!/bin/sh
# Build the test client in client/ (`bq`: the data set, the queries with their right answers, the
# wait for the cluster and the final checks) as a static Linux program: bin/bq-amd64. Ballista
# itself comes from its official images (hydo/fetch-images.sh). Needs Rust 1.99.1 with the target
# x86_64-unknown-linux-musl, and a C compiler for the compression libraries. Works on Linux.
set -eu
cd "$(dirname "$0")"
mkdir -p bin
# The compression libraries' C code is compiled with musl-gcc when there is one, else with the
# system's cc. Ubuntu's gcc turns _FORTIFY_SOURCE on, whose checked functions musl lacks.
CC_MUSL=${CC_MUSL:-$(command -v musl-gcc || command -v cc)}
(cd client && CC_x86_64_unknown_linux_musl="$CC_MUSL" CFLAGS_x86_64_unknown_linux_musl="-U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=0" RUSTFLAGS="--remap-path-prefix=$PWD=/build/bq --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo" \
   cargo +1.99.1 build --release --locked --target x86_64-unknown-linux-musl -j "${JOBS:-4}")
cp client/target/x86_64-unknown-linux-musl/release/bq bin/bq-amd64
ls -l bin/bq-amd64
