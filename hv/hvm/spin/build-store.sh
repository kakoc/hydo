#!/bin/sh
# Build spin_store (spinvar.c with MODE=7, Milestone 514) and its two copies at other addresses
# (spin_store2, spin_store3; Milestone 517) for arm64 Linux into the Mac's
# ledger-loop example (hydo/onboard/examples-mac/ledger-loop/bin) with the host's clang and the
# Rust toolchain's lld, so that it builds on a Mac without a cross gcc:
#   sh hv/hvm/spin/build-store.sh [outdir]
# CLANG and LLD name other programs. Prints the programs' sha256.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=${1:-$here/../../../hydo/onboard/examples-mac/ledger-loop/bin}
CLANG=${CLANG:-clang}
LLD=${LLD:-$(ls "$(rustc --print sysroot)"/lib/rustlib/*/bin/rust-lld | head -1)}
mkdir -p "$out"
tmp=$(mktemp -d)
"$CLANG" --target=aarch64-linux-gnu -ffreestanding -nostdlib -fno-pie -mgeneral-regs-only \
  -fno-stack-protector -O2 -fno-asynchronous-unwind-tables -DMODE=7 -DNAME='"store"' \
  -c "$here/spinvar.c" -o "$tmp/spin_store.o"
# Milestone 517 (tentative number): three copies at three addresses, so that each of
# ledger-loop's three programs spins at a loop that the other two do not map
"$LLD" -flavor gnu -static -e _start --build-id=none -o "$out/spin_store" "$tmp/spin_store.o"
"$LLD" -flavor gnu -static -e _start --build-id=none --image-base=0x400000 -o "$out/spin_store2" "$tmp/spin_store.o"
"$LLD" -flavor gnu -static -e _start --build-id=none --image-base=0x600000 -o "$out/spin_store3" "$tmp/spin_store.o"
rm -rf "$tmp"
cd "$out" && shasum -a 256 spin_store spin_store2 spin_store3
