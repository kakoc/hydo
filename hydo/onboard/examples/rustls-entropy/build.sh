#!/usr/bin/env bash
# Build the example's program rustlsrng.bin (Milestone 481, tentative number):
#   hydo/onboard/examples/rustls-entropy/build.sh [arm64|x86_64]
# A static Linux program (glibc with +crt-static) on rustls 0.23 with its default crypto
# provider aws-lc-rs (aws-lc-sys 0.48, without the fips feature), as Cargo.lock pins them. The
# architecture is the image's: arm64 for the Mac engine, x86_64 for hvx and KVM; the default
# is this machine's (arm64 on a Mac). On Linux it builds with this machine's cargo (Rust 1.85
# or later and a C compiler; aws-lc-sys builds without cmake). On a Mac it builds in the
# container rust:1.97.1-bookworm (Docker), for linux/arm64 or linux/amd64.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ARCH="${1:-}"
if [ -z "$ARCH" ]; then
  case "$(uname -s)/$(uname -m)" in
    Darwin/*) ARCH=arm64 ;;
    */aarch64 | */arm64) ARCH=arm64 ;;
    *) ARCH=x86_64 ;;
  esac
fi
case "$ARCH" in
  arm64) T=aarch64-unknown-linux-gnu; P=linux/arm64 ;;
  x86_64) T=x86_64-unknown-linux-gnu; P=linux/amd64 ;;
  *) echo "build.sh: $ARCH: expected arm64 or x86_64" >&2; exit 2 ;;
esac
CMD="RUSTFLAGS='-C target-feature=+crt-static' cargo build --release --locked --target $T"
if [ "$(uname -s)" = Darwin ]; then
  docker run --rm --platform "$P" -v "$HERE/rustlsrng":/src -w /src rust:1.97.1-bookworm \
    sh -c "rustup target add $T >/dev/null 2>&1 || true; $CMD"
else
  (cd "$HERE/rustlsrng" && sh -c "$CMD")
fi
cp "$HERE/rustlsrng/target/$T/release/rustlsrng" "$HERE/rustlsrng.bin"
echo "build.sh: $HERE/rustlsrng.bin ($ARCH)"
