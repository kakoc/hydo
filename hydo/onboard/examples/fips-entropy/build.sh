#!/usr/bin/env bash
# Build the FIPS entropy example's two programs (Milestone 454), then the image:
#   hydo/onboard/examples/fips-entropy/build.sh [hydo-build options]
# fipsgo.bin: Go 1.26 or later with GOFIPS140=latest (the module with the CPU jitter entropy
# source), static. fipsawslc: AWS-LC-FIPS-3.0.0's libcrypto.a with its CPU jitter entropy
# source (-DFIPS=1 -DENABLE_FIPS_ENTROPY_CPU_JITTER=ON), built by the pinned
# static musl gcc (docs/BUILD-PINS.md), needs cmake, Go and Perl; set HYDO_AWSLC_DIR to a build
# folder (its aws-lc-AWS-LC-FIPS-3.0.0 source and build/crypto/libcrypto.a) to reuse one.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
GCC_MUSL="${HYDO_GCC_MUSL:-/nix/store/aa1jsl19ywwfpqp0438vqbncc7sndnyw-gcc-static-x86_64-unknown-linux-musl-13.2.0/bin/gcc}"
MUSL_ROOT="${HYDO_MUSL_ROOT:-/nix/store/0nlqfwsn4qpx1453gb4zvx6dvn3121l4-musl-static-x86_64-unknown-linux-musl-1.2.6}"
[ -x "$GCC_MUSL" ] && [ -f "$MUSL_ROOT/lib/crt1.o" ] || { echo "build.sh: pinned static musl gcc missing" >&2; exit 2; }
(cd "$HERE/fipsgo" && GOFIPS140=latest GOOS=linux GOARCH=amd64 CGO_ENABLED=0 go build -trimpath -o "$HERE/fipsgo.bin" .)
V=AWS-LC-FIPS-3.0.0
A="${HYDO_AWSLC_DIR:-$HERE/.awslc}"
mkdir -p "$A"
if [ ! -f "$A/build/crypto/libcrypto.a" ]; then
  [ -d "$A/aws-lc-$V" ] || curl -sSfL "https://github.com/aws/aws-lc/archive/refs/tags/$V.tar.gz" | tar xz -C "$A"
  # the CPU jitter entropy source, as aws-lc-rs's fips feature builds it (the default is the
  # operating system's); C only
  cmake -S "$A/aws-lc-$V" -B "$A/build" -DFIPS=1 -DENABLE_FIPS_ENTROPY_CPU_JITTER=ON \
    -DBUILD_LIBSSL=OFF -DBUILD_TOOL=OFF -DBUILD_TESTING=OFF -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_C_COMPILER="$GCC_MUSL" -DCMAKE_ASM_COMPILER="$GCC_MUSL" \
    -DCMAKE_C_FLAGS="-B$MUSL_ROOT/lib" -DCMAKE_EXE_LINKER_FLAGS="-static -B$MUSL_ROOT/lib"
  make -C "$A/build" -j4 crypto
fi
"$GCC_MUSL" -static -O2 -B "$MUSL_ROOT/lib" -I "$A/aws-lc-$V/include" "$HERE/fipsawslc.c" "$A/build/crypto/libcrypto.a" -o "$HERE/fipsawslc"
HB="${HYDO_BUILD_BIN:-$(command -v hydo-build || echo "$HERE/../../../../target/release/hydo-build")}"
[ -x "$HB" ] || { echo "error: no hydo-build binary: cargo build --release -p hydo-build (or set HYDO_BUILD_BIN)" >&2; exit 1; }
HYDO_ONBOARD="$HERE/../.." "$HB" "$HERE/hydo.yaml" "$@"
