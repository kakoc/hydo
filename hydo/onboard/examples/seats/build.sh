#!/usr/bin/env bash
# Build seats (src/main.rs) as a static x86_64 Linux program: bin/seats (hvx and KVM).
# Needs Rust 1.90.0 with the target x86_64-unknown-linux-musl.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../../../.." && pwd)"
cd "$HERE"
mkdir -p bin
export RUSTFLAGS="-C linker=rust-lld -C link-self-contained=yes -C target-feature=+crt-static -C relocation-model=static --remap-path-prefix=$HOME=/home --remap-path-prefix=$REPO=/hydo"
cargo +1.90.0 build --release --locked --target x86_64-unknown-linux-musl
cp target/x86_64-unknown-linux-musl/release/seats bin/seats
sha256sum bin/seats 2>/dev/null || shasum -a 256 bin/seats
