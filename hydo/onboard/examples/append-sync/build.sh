#!/usr/bin/env bash
# Build appendsync as a static musl binary (no C toolchain needed: Rust's self-contained musl crt/libc
# and rust-lld). Pinned toolchain: Rust 1.90.0 with the musl target.
#   build.sh            aarch64 (the Mac engine)
#   build.sh x86_64     x86_64 (KVM)
# Output: target/<arch>-unknown-linux-musl/release/appendsync, copied to bin/appendsync for hydo.yaml (and
# its sha256 on stdout).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../../../.." && pwd)"
cd "$HERE"
T="${1:-aarch64}-unknown-linux-musl"
export RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes -C target-feature=+crt-static --remap-path-prefix=$REPO=/hydo --remap-path-prefix=$HOME=/home"
cargo +1.90.0 build --release --target "$T"
shasum -a 256 "target/$T/release/appendsync" 2>/dev/null || sha256sum "target/$T/release/appendsync"
mkdir -p bin && cp "target/$T/release/appendsync" bin/appendsync
