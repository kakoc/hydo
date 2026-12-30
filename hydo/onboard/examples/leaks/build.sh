#!/usr/bin/env bash
# Build leaky as a static musl binary, as rust-kv's build-rkv.sh does (Rust 1.90.0 with the musl
# target; no C toolchain needed).
#   build.sh            x86_64 (hvx and KVM)
#   build.sh aarch64    arm64 (the Mac engine)
# Output: bin/leaky for hydo/hydo.yaml, and its sha256 on stdout.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../../../.." && pwd)"
cd "$HERE"
T="${1:-x86_64}-unknown-linux-musl"
export RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes -C target-feature=+crt-static --remap-path-prefix=$REPO=/hydo --remap-path-prefix=$HOME=/home"
cargo +1.90.0 build --release --locked --target $T
shasum -a 256 target/$T/release/leaky 2>/dev/null || sha256sum target/$T/release/leaky
mkdir -p bin && cp target/$T/release/leaky bin/leaky
