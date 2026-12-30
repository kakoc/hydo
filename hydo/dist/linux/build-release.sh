#!/bin/sh
# Build the self-contained x86_64 Linux release of hydo (see hydo/dist/linux/README.md):
#     hydo/dist/linux/build-release.sh [OUTDIR]        -> OUTDIR/hydo-linux-<version>/ and its .tar.gz,
#                                                         and OUTDIR/hydo-linux-<version>-sources.tar.gz
#                                                         (the corresponding source, M158; docs/RELEASING.md)
#
# Runs on any machine with sh, rsync, tar, sha256sum/shasum and cargo (the Mac works, with
# HYDO_RUST_BIN_DIR or a C cross compiler for the musl target). On Linux it also needs the pinned C
# compiler MUSL_CC below in /nix/store (`nix-store -r` fetches it from cache.nixos.org). The
# guest and host-tool pieces are fetched once into hydo/dist/linux/assets/ (pinned by sha256 in
# assets.sha256) from a Linux machine with the pinned nixpkgs store paths below (docs/BUILD-PINS.md):
# the build machine, or with HYDO_NIX_MACHINE=bare-metal the bare-metal machine, reached through
# machines.local.sh (tools/machines.sh):
#   guest/bzImage, guest/initramfs-kafka.cpio.gz   the guest kernel + its switch_root initramfs
#                                                  (~/hydo/build on the build machine, build-linux.sh)
#   guest/bzImage-kvm                              the KVM engine's guest kernel (M172; ~/hydo/build on
#                                                  that machine, built there by hv/kvm/linux/build-kernel.sh
#                                                  with OUT=~/hydo/build: pin it with a sandboxed Nix,
#                                                  docs/BUILD-PINS.md "The KVM engine's guest kernel")
#   guest/bzImage-kvm-smp                          its build for several vCPUs (0.3.2; the same place,
#                                                  SMP=1 sh hv/kvm/linux/build-kernel.sh; docs/BUILD-PINS.md
#                                                  "The build for several virtual CPUs")
#   guest/bzImage-kvm-cg, guest/bzImage-kvm-smp-cg  the two KVM kernels with cgroups for images built
#                                                  at the fingerprint epoch 3 and later (Milestone 234;
#                                                  the same place, CGROUPS=1 [SMP=1] sh
#                                                  hv/kvm/linux/build-kernel.sh); the two above stay for
#                                                  images built before
#   guest/bzImage-kvm-containers,                  the KVM kernels of the variant `containers`
#   guest/bzImage-kvm-smp-containers               (guest.kernel: containers, Milestone 256; the same
#                                                  place, CONTAINERS=1 [SMP=1] sh
#                                                  hv/kvm/linux/build-kernel.sh)
#   guest/bzImage-kvm-io, guest/bzImage-kvm-smp-io,  the four KVM kernels with /proc/<pid>/io for
#   guest/bzImage-kvm-containers-io,               images built at the fingerprint epoch 7 and later
#   guest/bzImage-kvm-smp-containers-io            (Milestone 376; the same place, PROCIO=1
#                                                  [CONTAINERS=1] [SMP=1] sh hv/kvm/linux/build-kernel.sh);
#                                                  the four above stay for images built before
#   guest/bzImage-kvm-io-sc,                       the four KVM kernels with SYN cookies too, for images
#   guest/bzImage-kvm-smp-io-sc,                   built at the fingerprint epoch 10 and later
#   guest/bzImage-kvm-containers-io-sc,            (Milestone 510; the same place, PROCIO=1 SYNCOOKIES=1
#   guest/bzImage-kvm-smp-containers-io-sc         [CONTAINERS=1] [SMP=1] sh hv/kvm/linux/build-kernel.sh);
#                                                  the four with /proc/<pid>/io stay for images of the
#                                                  epochs 7 to 9
#   guest/bzImage-kvm-io-sc-pv,                    the four KVM kernels with the clock page too, for
#   guest/bzImage-kvm-smp-io-sc-pv,                images built at the fingerprint epoch 12 and later
#   guest/bzImage-kvm-containers-io-sc-pv,         (Milestone 564; the same place, PROCIO=1 SYNCOOKIES=1
#   guest/bzImage-kvm-smp-containers-io-sc-pv      CLOCKPAGE=1 [CONTAINERS=1] [SMP=1] sh
#                                                  hv/kvm/linux/build-kernel.sh); the four with SYN
#                                                  cookies stay for images of the epochs 10 and 11
#   guest/bzImage.System.map, and                  the symbols and layouts that `hydo inspect stacks` and
#   guest/<each of the twelve>.System.map and .btf  the resource account read beside the kernel (Milestone
#                                                  419): the map of the nixpkgs output of guest/bzImage (whose
#                                                  BTF is in its image), and the KVM kernels' files from the
#                                                  same place (SYMBOLS=1 PROCIO=1 [SYNCOOKIES=1] [CONTAINERS=1] [SMP=1] sh
#                                                  hv/kvm/linux/build-kernel.sh; docs/BUILD-PINS.md "The KVM
#                                                  kernels' symbols and layouts")
#   guest/busybox                                  static busybox 1.37.0 (every image's /bin)
#   guest/hvx_seedrng, guest/hydo_fc               static helpers, compiled there with the pinned
#                                                  musl gcc from hv/hvx/images/hvx_seedrng.c, hydo/onboard/hydo_fc.c
#   guest/modules/6.6.35/...                       the guest kernel's netem/u32/netfilter, bridge and overlayfs modules
#   guest/store.tar, guest/store-closures.txt      the iproute2 + iptables closures (tc, iptables-legacy
#                                                  inside the guest; "<root> <member>" lines, nix-store -qR)
#   tools/bin/{mke2fs,debugfs}, tools/lib/*        e2fsprogs 1.47.0 + libfaketime 0.9.10 with their
#                                                  glibc, run on the user's machine by libexec/faketime
#   redis/{redis-server,redis-cli}                 the Redis example's static binaries
# HYDO_ASSETS_FROM=DIR copies these files from a local directory of the same layout instead of
# fetching them (for example a copy kept on the bare-metal machine; each file is still
# checked against assets.sha256). With HYDO_PIN=1 a missing assets.sha256 is written from the
# fetched files (once, by a maintainer). Once assets/ is filled the release builds offline.
# Users of the release need no Nix.
# Everything else is built here from this tree with the pinned Rust toolchain: the programs
# (bin/), the guest agent (guest/hydo-agent, checked against its pin by hydo-build), hydo-world,
# hydo-world-tls, hydo-read, hydo-sql, hydo-drive and the gRPC client hydo-grpc. The tarball's bytes depend only on the inputs (fixed
# file times, owners and order; gzip without a time stamp).
set -e
umask 022
D=$(cd "$(dirname "$0")" && pwd)
TOP=$(cd "$D/../../.." && pwd)
VERSION=${HYDO_VERSION:-0.16.0}
OUTDIR=${1:-$D/out}
A=$D/assets
GB=$TOP/target/dist-linux     # the guest programs built from this tree (not assets: they are not pinned here)
HYDO_REPO=$TOP; . "$TOP/tools/machines.sh"   # the machine with the store paths (only to fetch assets)
BUSYBOX=/nix/store/ahw5fkq085k5ppdsylyd475xlxb18pz1-busybox-static-x86_64-unknown-linux-musl-1.37.0/bin/busybox
E2FS=/nix/store/24s0phlx9kly7x7qb8gal3mmn51ndmlx-e2fsprogs-1.47.0-bin
FAKETIME=/nix/store/fs0gp7zyfjnbvaq82yvwbcsvqh7876d1-libfaketime-0.9.10
IPROUTE2=/nix/store/dx4fsbxs5v82l9lzmjkpkhx5ygqcwm69-iproute2-6.8.0
IPTABLES=/nix/store/xnrrq638db6170pg7dvz84f8nr1q2wvi-iptables-1.8.10
LINUX_OUT=/nix/store/rp8637p734k6rshqjqlnfdm97b4jn8w9-linux-6.6.35
KMODS=$LINUX_OUT/lib/modules/6.6.35
REDIS=/nix/store/ky1xq6xa88qhwwagnh4anm4sjl3c7vyk-redis-static-x86_64-unknown-linux-musl-7.2.4
GCC_MUSL=/nix/store/aa1jsl19ywwfpqp0438vqbncc7sndnyw-gcc-static-x86_64-unknown-linux-musl-13.2.0/bin/gcc
MUSL_ROOT=/nix/store/0nlqfwsn4qpx1453gb4zvx6dvn3121l4-musl-static-x86_64-unknown-linux-musl-1.2.6
# the C compiler of the programs' TLS code (ring, through the cc crate; Milestone 439): the pinned
# nixpkgs's pkgsStatic.stdenv.cc, GCC 13.2.0 with its own binutils 2.41 and musl headers, in
# cache.nixos.org (docs/BUILD-PINS.md "The C compiler of the Linux release's programs")
MUSL_CC=/nix/store/w6aac5il2yinx893h5fglj3sish8g2i9-x86_64-unknown-linux-musl-gcc-wrapper-13.2.0
MODS="sch_prio sch_netem cls_u32 x_tables ip_tables iptable_filter xt_tcpudp xt_NFQUEUE nfnetlink nfnetlink_queue llc stp bridge veth overlay"
if command -v sha256sum >/dev/null; then SHA="sha256sum"; else SHA="shasum -a 256"; fi

# --- 1. assets (fetched once, in one remote session; that machine keeps nothing afterwards) ---
if [ ! -f "$A/.complete" ] && [ -n "$HYDO_ASSETS_FROM" ]; then
  [ -d "$A" ] && chmod -R u+w "$A" && rm -rf "$A"; mkdir -p "$A"
  echo "copying the release assets from $HYDO_ASSETS_FROM"
  ( cd "$HYDO_ASSETS_FROM" && tar cf - guest tools redis ) | ( cd "$A" && tar xpf - )
  touch "$A/.complete"
fi
if [ ! -f "$A/.complete" ]; then
  [ -d "$A" ] && chmod -R u+w "$A" && rm -rf "$A"; mkdir -p "$A"
  need_nix_machine
  echo "fetching the release assets from the machine with the Nix store paths"
  ( cd "$TOP" && tar --no-xattrs -cf - hv/hvx/images/hvx_seedrng.c hydo/onboard/hydo_fc.c ) | on_nix_machine "
    set -e
    W=\$(mktemp -d /dev/shm/hydo-linux-release.XXXXXX); trap 'chmod -R u+w \$W; rm -rf \$W' EXIT
    cd \$W && tar xf - >&2
    mkdir -p out/guest/modules out/tools/bin out/tools/lib out/redis
    cp ~/hydo/build/bzImage ~/hydo/build/bzImage-kvm ~/hydo/build/bzImage-kvm-smp ~/hydo/build/bzImage-kvm-cg ~/hydo/build/bzImage-kvm-smp-cg ~/hydo/build/bzImage-kvm-containers ~/hydo/build/bzImage-kvm-smp-containers ~/hydo/build/bzImage-kvm-io ~/hydo/build/bzImage-kvm-smp-io ~/hydo/build/bzImage-kvm-containers-io ~/hydo/build/bzImage-kvm-smp-containers-io ~/hydo/build/bzImage-kvm-io-sc ~/hydo/build/bzImage-kvm-smp-io-sc ~/hydo/build/bzImage-kvm-containers-io-sc ~/hydo/build/bzImage-kvm-smp-containers-io-sc ~/hydo/build/bzImage-kvm-io-sc-pv ~/hydo/build/bzImage-kvm-smp-io-sc-pv ~/hydo/build/bzImage-kvm-containers-io-sc-pv ~/hydo/build/bzImage-kvm-smp-containers-io-sc-pv ~/hydo/build/initramfs-kafka.cpio.gz out/guest/
    cp $LINUX_OUT/System.map out/guest/bzImage.System.map
    for k in bzImage-kvm-io bzImage-kvm-smp-io bzImage-kvm-containers-io bzImage-kvm-smp-containers-io bzImage-kvm-io-sc bzImage-kvm-smp-io-sc bzImage-kvm-containers-io-sc bzImage-kvm-smp-containers-io-sc bzImage-kvm-io-sc-pv bzImage-kvm-smp-io-sc-pv bzImage-kvm-containers-io-sc-pv bzImage-kvm-smp-containers-io-sc-pv; do
      cp ~/hydo/build/\$k.System.map ~/hydo/build/\$k.btf out/guest/
    done
    cp $BUSYBOX out/guest/busybox
    $GCC_MUSL -static -O2 -Wall -B $MUSL_ROOT/lib hv/hvx/images/hvx_seedrng.c -o out/guest/hvx_seedrng >&2
    $GCC_MUSL -static -O2 -Wall -B $MUSL_ROOT/lib hydo/onboard/hydo_fc.c -o out/guest/hydo_fc >&2
    ( cd $KMODS/.. && for m in $MODS; do find 6.6.35 -name \$m.ko.xz; done | sort | tar cf - -T - ) | ( cd out/guest/modules && tar xf - )
    # the guest-side closures as ONE GNU tar with their exact (read-only) modes: hydo-build copies
    # them with cp -a, so the image gets the store's modes; `hydo setup` unpacks it (GNU tar sets a
    # read-only directory's mode only after its contents, which a re-packed tree would not survive)
    for p in $IPROUTE2 $IPTABLES; do nix-store -qR \$p | sort > \$(basename \$p).closure; done
    sort -u *.closure | sed 's#^/##' | ( cd / && tar --sort=name --owner=0 --group=0 --numeric-owner -cf - -T - ) > out/guest/store.tar
    for p in $IPROUTE2 $IPTABLES; do sed \"s#^#\$p #\" \$(basename \$p).closure; done > out/guest/store-closures.txt
    # host tools: the ELF files + every library they load, dereferenced into one directory
    cp $E2FS/bin/mke2fs $E2FS/bin/debugfs out/tools/bin/
    cp $FAKETIME/lib/libfaketime.so.1 out/tools/lib/
    for b in $E2FS/bin/mke2fs $E2FS/bin/debugfs $FAKETIME/lib/libfaketime.so.1; do
      ldd \$b | sed -n 's#.*=> \(/nix/store/[^ ]*\) .*#\1#p; s#^\s*\(/nix/store/[^ ]*ld-linux-x86-64.so.2\) .*#\1#p'
    done | sort -u | while read l; do cp -L \$l out/tools/lib/\$(basename \$l); done
    cp $REDIS/bin/redis-server $REDIS/bin/redis-cli out/redis/
    chmod -R u+w out/tools out/redis out/guest/bzImage out/guest/bzImage-kvm out/guest/bzImage-kvm-smp out/guest/bzImage-kvm-cg out/guest/bzImage-kvm-smp-cg out/guest/bzImage-kvm-containers out/guest/bzImage-kvm-smp-containers out/guest/bzImage-kvm-io out/guest/bzImage-kvm-smp-io out/guest/bzImage-kvm-containers-io out/guest/bzImage-kvm-smp-containers-io out/guest/bzImage-kvm-io-sc out/guest/bzImage-kvm-smp-io-sc out/guest/bzImage-kvm-containers-io-sc out/guest/bzImage-kvm-smp-containers-io-sc out/guest/bzImage-kvm-io-sc-pv out/guest/bzImage-kvm-smp-io-sc-pv out/guest/bzImage-kvm-containers-io-sc-pv out/guest/bzImage-kvm-smp-containers-io-sc-pv out/guest/initramfs-kafka.cpio.gz out/guest/busybox out/guest/*.System.map out/guest/*.btf
    cd out && tar cf - .
  " | ( cd "$A" && tar xpf - )
  touch "$A/.complete"
fi
if [ ! -f "$D/assets.sha256" ] && [ "${HYDO_PIN:-0}" = 1 ]; then
  ( cd "$A" && find . -type f ! -name .complete | LC_ALL=C sort | sed 's#^\./##' | xargs $SHA ) > "$D/assets.sha256"
  echo "wrote $D/assets.sha256 ($(wc -l < "$D/assets.sha256") files)"
fi
[ -f "$D/assets.sha256" ] || { echo "no assets.sha256 (a maintainer pins the assets once with HYDO_PIN=1)" >&2; exit 1; }
nf=$(cd "$A" && find . -type f ! -name .complete | wc -l | tr -d ' ')
[ "$nf" = "$(wc -l < "$D/assets.sha256" | tr -d ' ')" ] || { echo "assets/ has $nf files, assets.sha256 lists $(wc -l < "$D/assets.sha256")" >&2; exit 1; }
( cd "$A" && $SHA -c "$D/assets.sha256" >/dev/null ) || {
  echo "assets do not match assets.sha256 (pinned); remove hydo/dist/linux/assets and fetch again" >&2
  ( cd "$A" && $SHA -c "$D/assets.sha256" 2>/dev/null | grep -v ': OK$' | head ) >&2; exit 1; }

# --- 2. the release tree ---
REL=$OUTDIR/hydo-linux-$VERSION
[ -d "$REL" ] && chmod -R u+w "$REL" && rm -rf "$REL"
# the release tree mirrors the repository: hydo/ (the product) and module/ (the kernel module)
mkdir -p "$REL/bin" "$REL/libexec/bin" "$REL/hydo/onboard" \
         "$REL/module" "$REL/examples/redis/files" "$REL/plugin"
# the programs, all Rust (M107: no Python anywhere in the release): bin/hydo (the one CLI,
# hydo/crates/hydo-cli; the run engine runs inside it when the user can open /dev/hvx, M137),
# bin/hydo-hvx (the same run engine as a program, hydo/crates/hydo-hvx, which hydo starts under
# libexec/hvx-run with sudo when the user cannot open the device; M137: it replaces hvx_explore,
# so nothing is compiled for it on the user's machine), bin/hydo-kvm (the KVM engine as a program,
# hydo/crates/hydo-kvm, which hydo starts with HYDO_KVM=process; by default it runs inside hydo too;
# M172: in the release since 0.2.0, with guest/bzImage-kvm, and since 0.3.2 guest/bzImage-kvm-smp
# for --vcpus N; since the fingerprint epoch 3 also guest/bzImage-kvm-cg and bzImage-kvm-smp-cg,
# since Milestone 256 the variant for containers, bzImage-kvm-containers and bzImage-kvm-smp-containers,
# since the fingerprint epoch 7 the four builds with /proc/<pid>/io, bzImage-kvm-io,
# bzImage-kvm-smp-io, bzImage-kvm-containers-io and bzImage-kvm-smp-containers-io, and for the
# fingerprint epoch 10 the four builds with SYN cookies, the same names with -sc),
# bin/hydo-build (the image builder with its own command line, for scripts; `hydo build` is the same builder with the release's tools) and
# bin/hydo-fetch-image (what fetch-images.sh of `hydo compose` calls), and the gRPC driver
# generator (libexec/hydo-grpc-gen, started by the wrapper bin/hydo-grpc-gen, which points its
# --client at the release's guest/hydo-grpc; MANIFEST.md "gRPC services"), static x86_64 musl
# binaries. Built here with the workspace's pinned toolchain (rust-toolchain.toml; rustup adds
# the musl target), or taken from $HYDO_RUST_BIN_DIR (a directory with the five) when they were
# built elsewhere. The TLS code of bin/hydo and bin/hydo-fetch-image (ring) compiles some C and
# assembly. On Linux that is the pinned compiler $MUSL_CC, never the host's: until Milestone 439
# the host's cc compiled it, and these two programs changed with the host's gcc and binutils
# (open item 237). The script fetches $MUSL_CC with nix-store when it is missing. A
# CC_x86_64_unknown_linux_musl of the caller still wins (a Mac's cross compiler), and then the
# two programs are not the release's bytes.
BINS="hydo hydo-hvx hydo-kvm hydo-build hydo-fetch-image"
if [ -n "$HYDO_RUST_BIN_DIR" ]; then
  BD=$HYDO_RUST_BIN_DIR
else
  if [ -z "$CC_x86_64_unknown_linux_musl" ] && [ "$(uname -s)" = Linux ]; then
    if [ ! -x "$MUSL_CC/bin/x86_64-unknown-linux-musl-gcc" ] && command -v nix-store >/dev/null; then
      nix-store -r "$MUSL_CC" >/dev/null || true
    fi
    [ -x "$MUSL_CC/bin/x86_64-unknown-linux-musl-gcc" ] || {
      echo "the pinned C compiler $MUSL_CC is missing: fetch it from cache.nixos.org with" >&2
      echo "  nix-store -r $MUSL_CC" >&2
      echo "(docs/BUILD-PINS.md \"The C compiler of the Linux release's programs\")" >&2; exit 1; }
    CC_x86_64_unknown_linux_musl=$MUSL_CC/bin/x86_64-unknown-linux-musl-gcc
    AR_x86_64_unknown_linux_musl=$MUSL_CC/bin/x86_64-unknown-linux-musl-ar
    export CC_x86_64_unknown_linux_musl AR_x86_64_unknown_linux_musl
  elif [ -n "$CC_x86_64_unknown_linux_musl" ]; then
    echo "note: CC_x86_64_unknown_linux_musl=$CC_x86_64_unknown_linux_musl compiles the TLS code, not the pinned compiler" >&2
  fi
  # the tree and the Cargo home are remapped to /hydo and /cargo (as the guest programs' builds
  # do), so the programs' panic messages name no directory of the building machine (M153: they
  # named the builder's home); RUSTFLAGS replaces the target's rustflags of .cargo/config.toml,
  # so +crt-static is repeated here; --cfg hydo_release keeps the build's source path out of
  # bin/hydo (hydo-cli's ctx.rs, BUILT_FROM), so two trees give the same bytes
  # the compiler's flags come only from the cc crate and the pinned compiler: for this build the
  # environment's C flags and include paths, the target names with dashes (which the cc crate
  # reads before the names with underscores) and the Nix compiler wrapper's NIX_ variables are
  # dropped
  CH=$(cd "${CARGO_HOME:-$HOME/.cargo}" 2>/dev/null && pwd || echo "${CARGO_HOME:-$HOME/.cargo}")
  ( for v in $(env | sed -n 's/^\(NIX_[A-Za-z0-9_]*\)=.*/\1/p'); do unset "$v"; done
    unset CFLAGS CPPFLAGS TARGET_CFLAGS CFLAGS_x86_64_unknown_linux_musl CRATE_CC_NO_DEFAULTS \
          CPATH C_INCLUDE_PATH LIBRARY_PATH COMPILER_PATH GCC_EXEC_PREFIX
    cd "$TOP" && { rustup target add x86_64-unknown-linux-musl >/dev/null 2>&1 || true; } &&
    env -u CC_x86_64-unknown-linux-musl -u AR_x86_64-unknown-linux-musl -u CFLAGS_x86_64-unknown-linux-musl \
    RUSTFLAGS="-C target-feature=+crt-static --remap-path-prefix=$TOP=/hydo --remap-path-prefix=$CH=/cargo --cfg hydo_release" \
    cargo build --release --locked -p hydo -p hydo-hvx -p hydo-kvm -p hydo-build -p hydo-compose -p hydo-grpc-gen \
      --target x86_64-unknown-linux-musl ) >&2
  BD=$TOP/target/x86_64-unknown-linux-musl/release
fi
for b in $BINS hydo-grpc-gen; do
  file -L "$BD/$b" 2>/dev/null | grep -q 'x86-64.*static' || { echo "$BD/$b is not a static x86_64 binary" >&2; exit 1; }
done
for b in $BINS; do cp "$BD/$b" "$REL/bin/$b"; chmod 755 "$REL/bin/$b"; done
cp "$BD/hydo-grpc-gen" "$REL/libexec/hydo-grpc-gen"
cp "$D/libexec/hvx-run" "$D/libexec/faketime" "$REL/libexec/"
cp "$D/libexec/bin/debugfs" "$REL/libexec/bin/"
cp "$D/bin/hydo-grpc-gen" "$REL/bin/hydo-grpc-gen"
chmod 755 "$REL/libexec/hvx-run" "$REL/libexec/faketime" "$REL/libexec/bin/debugfs" \
          "$REL/libexec/hydo-grpc-gen" "$REL/bin/hydo-grpc-gen"
# the format reference (`hydo guide manifest`) and hydo_fc.c, the source of guest/hydo_fc;
# the shell init and its extensions are gone since M136 (every image's first process is
# guest/hydo-agent, driven by the host controller inside bin/hydo)
cp "$TOP/hydo/onboard/hydo_fc.c" "$TOP/hydo/onboard/MANIFEST.md" "$REL/hydo/onboard/"
echo "$VERSION" > "$REL/hydo/VERSION"     # what a plan's hydo_version: is checked against
# the history recorder for shell workloads (MANIFEST.md "History checks")
mkdir -p "$REL/hydo/history"
cp "$TOP/hydo/history/hydo_hist.sh" "$REL/hydo/history/"
# the shell assertion SDK, for a project's root.files (hydo guide sdks; also `hydo guide hydo_assert.sh`)
mkdir -p "$REL/hydo/sdk"
cp "$TOP/hydo/stack/hydoassert/hydo_assert.sh" "$REL/hydo/sdk/"
# the assertion protocol the SDKs write and the explorer's property table reads
cp "$TOP/hydo/ASSERTIONS.md" "$REL/hydo/"
# the kernel module's sources (hydo module build). The release ships the module source of
# hydo/dist/linux/module/, a copy of hv/hvx/ that changes only at a release. 0.13.0 and 0.13.1 shipped
# 0.12.0's hvx.c and hvx_abi.h. 0.14.0 shipped the hvx.c and hvx_abi.h of main at 921a64f50 (srcversion
# 0A6E3C6949244C0115815E0): images of the fingerprint epoch 9 need its CMOS clock and its ticks at
# exits (docs/OPEN-ITEMS.md open item 270). 0.15.0 ships those of main at 537dcb405, the module loaded
# on the bare-metal machine since 2026-12-23 (srcversion 379B6AA694B6CA42FAE5DFB), which reads a disk
# larger than 4 GiB from the image file (Milestone 527).
cp "$TOP/hydo/dist/linux/module/hvx.c" "$TOP/hydo/dist/linux/module/hvx_abi.h" "$TOP/hv/hvx/Makefile" "$REL/module/"
mkdir -p "$REL/guest" "$REL/tools"
( cd "$A/guest" && tar cf - . ) | ( cd "$REL/guest" && tar xpf - )
( cd "$A/tools" && tar cf - . ) | ( cd "$REL/tools" && tar xpf - )
chmod 755 "$REL/guest/busybox" "$REL/guest/hvx_seedrng" "$REL/guest/hydo_fc" "$REL/tools/bin/"*
# the guest agent of agent images (hydo build --control agent, M121; driven by the host controller,
# M126): built here byte-reproducibly (hydo/crates/hydo-agent/build.sh, no C toolchain); hydo-build
# checks its sha256 against the pin in docs/BUILD-PINS.md when it stages it
"$TOP/hydo/crates/hydo-agent/build.sh" x86_64 "$GB/agent" >&2
cp "$GB/agent/hydo-agent" "$REL/guest/hydo-agent"; chmod 755 "$REL/guest/hydo-agent"
# guest/hydo-world: the in-guest program of fakes: and proxies: (hydo/crates/hydo-world, Rust since
# M111), a static x86_64 musl build that needs no build machine; `hydo build` stages it
# ($HYDO_RUST_BIN_DIR/hydo-world when the binaries were built elsewhere)
if [ -n "$HYDO_RUST_BIN_DIR" ] && [ -f "$HYDO_RUST_BIN_DIR/hydo-world" ]; then
  cp "$HYDO_RUST_BIN_DIR/hydo-world" "$REL/guest/hydo-world"
else
  bash "$TOP/hydo/crates/hydo-world/build.sh" "$REL/guest/hydo-world" >&2
fi
file -L "$REL/guest/hydo-world" | grep -q 'x86-64.*static' || { echo "guest/hydo-world is not a static x86_64 binary" >&2; exit 1; }
chmod 755 "$REL/guest/hydo-world"
# guest/hydo-world-tls (since 0.3.0): hydo-world with the TLS front of `tls:` fakes and proxies
# (the cargo feature `tls`, M180), staged by `hydo build` instead of hydo-world only for manifests
# with `tls:`; pure Rust, the same bytes on a Mac and on Linux (docs/BUILD-PINS.md "hydo-world")
HYDO_WORLD_TLS=1 bash "$TOP/hydo/crates/hydo-world/build.sh" "$REL/guest/hydo-world-tls" >&2
chmod 755 "$REL/guest/hydo-world-tls"
# guest/hydo-read (also hydo-check): the ready-made store readers (hydo/crates/hydo-read, its own
# Cargo workspace; MANIFEST.md "Store readers"), staged by `hydo build` only for manifests that
# call them; its bytes depend on the kind of host that builds it (docs/BUILD-PINS.md "hydo-read")
"$TOP/hydo/crates/hydo-read/build.sh" x86_64 "$GB/read" >&2
cp "$GB/read/hydo-read" "$REL/guest/hydo-read"; chmod 755 "$REL/guest/hydo-read"
# guest/hydo-sql (since 0.3.0): the ready-made SQL workloads and checks of `hydo sql-gen`
# (hydo/crates/hydo-sql, its own Cargo workspace, M182), staged by `hydo build` only for
# manifests whose commands call it; as for hydo-read, the kind of building host is in its bytes
# (docs/BUILD-PINS.md "hydo-sql")
"$TOP/hydo/crates/hydo-sql/build.sh" x86_64 "$GB/sql" >&2
cp "$GB/sql/hydo-sql" "$REL/guest/hydo-sql"; chmod 755 "$REL/guest/hydo-sql"
# guest/hydo-drive (since 0.10.0): the ready-made client of `hydo onboard --auto`
# (hydo/crates/hydo-drive, its own Cargo workspace, no dependency outside the standard library,
# Milestone 402), staged by `hydo build` only for manifests whose commands call it; the same bytes
# on a Mac and on Linux (docs/BUILD-PINS.md "hydo-drive")
"$TOP/hydo/crates/hydo-drive/build.sh" x86_64 "$GB/drive" >&2
cp "$GB/drive/hydo-drive" "$REL/guest/hydo-drive"; chmod 755 "$REL/guest/hydo-drive"
# guest/hydo-grpc: the generated drivers' static client (hydo/crates/hydo-grpc; the same bytes on a
# Mac and on Linux, docs/BUILD-PINS.md "The gRPC client"), copied into a project by hydo-grpc-gen
"$TOP/hydo/grpcgen/build-client.sh" --out "$GB/grpc" amd64 >&2
cp "$GB/grpc/hydo-grpc" "$REL/guest/hydo-grpc"; chmod 755 "$REL/guest/hydo-grpc"
# the guest programs built here must be the pinned builds of guest-programs.sha256, which bin/hydo
# carries and `hydo setup` checks (M154; hydo-read's bytes depend on the kind of building host)
( cd "$REL" && $SHA -c "$D/guest-programs.sha256" >/dev/null ) || {
  echo "a guest program built here is not its pinned build (guest-programs.sha256, docs/BUILD-PINS.md)" >&2
  ( cd "$REL" && $SHA -c "$D/guest-programs.sha256" 2>/dev/null | grep -v ': OK$' ) >&2; exit 1; }
# (assets.sha256, the asset pins, is carried by bin/hydo too: `hydo setup` checks every asset at
# its place in the release)
# the Redis example (hydo/onboard/examples/redis) with its binaries under files/
cp "$A/redis/redis-server" "$A/redis/redis-cli" "$REL/examples/redis/files/"
chmod 755 "$REL/examples/redis/files/"*
for y in hydo.yaml hydo-netem.yaml; do
  sed -e 's#{src: ~/hydo/build/redis-#{src: files/redis-#' \
      -e 's#Build on the build box:#Build (in this directory):#' \
      -e "s#^\\#   HYDO_SEEDRNG=.*#\\#   hydo build $y#" \
      "$TOP/hydo/onboard/examples/redis/$y" > "$REL/examples/redis/$y"
done
# the Claude Code plugin hydo with the onboarding skill onboard (plugin/skills/onboard, an Agent Skills
# folder, agentskills.io): `hydo guide`, `hydo skill install` and `hydo onboard` read it (bin/hydo also carries a built-in copy)
cp -R "$TOP/plugin/." "$REL/plugin/"
cp "$D/install.sh" "$REL/install.sh"; chmod 755 "$REL/install.sh"
cp "$D/QUICKSTART-linux.md" "$REL/README.md"
echo "$VERSION" > "$REL/VERSION"
# the license notices (M158): LICENSE (hydo's Apache-2.0), licenses/ (the kernel module's GPL-2.0,
# the full license texts of every third-party component, from hydo/dist/licenses/, and of every
# Rust crate compiled into a program, from its registry source) and THIRD-PARTY.md, generated from
# third-party.json by hydo-release (hydo/crates/hydo-release; built here for this machine). It
# checks the list first, and after writing that every file of the release tree and every Nix
# store path in it belongs to a component; anything missing fails the build (docs/RELEASING.md)
( cd "$TOP" && cargo build --release --locked -q -p hydo-release ) >&2
HR=$TOP/target/release/hydo-release
CARGO=$(command -v cargo) "$HR" notices linux --repo "$TOP" --version "$VERSION" "$REL"
( cd "$REL" && find . -type f ! -name SHA256SUMS | LC_ALL=C sort | sed 's#^\./##' | xargs $SHA > SHA256SUMS )

# --- 3. the tarball (owner root, fixed order and file times, gzip without a name or time stamp,
# so two builds from the same inputs give the same bytes; the store's read-only modes are kept).
# GNU tar (Linux); BSD tar (a Mac) only keeps the owner and order, its file times are the build's.
TGZ=hydo-linux-$VERSION.tar.gz
if tar --version 2>/dev/null | grep -q 'GNU tar'; then
  ( cd "$OUTDIR" && tar --format=gnu --sort=name --mtime=@1600000000 --owner=root:0 --group=root:0 \
      -cf - "hydo-linux-$VERSION" | gzip -n -9 > "$TGZ" )
else
  ( cd "$OUTDIR" && COPYFILE_DISABLE=1 tar --no-xattrs --uid 0 --gid 0 --uname root --gname root -czf "$TGZ" "hydo-linux-$VERSION" )
fi
ls -la "$OUTDIR/hydo-linux-$VERSION.tar.gz"
$SHA "$OUTDIR/hydo-linux-$VERSION.tar.gz"

# --- 4. the sources archive that accompanies the tarball (M158): the exact upstream source archives
# of every third-party component (pinned by sha256 in third-party.json), our patches,
# configurations and build recipes, the component list and the notices. The archives come from a
# sources cache: $HYDO_SOURCES_FROM (a directory with the files by name, for example a copy kept
# on the bare-metal machine), else hydo/dist/linux/sources/, filled once from the machine with
# the Nix store paths by hydo/dist/fetch-sources.sh. hydo-release writes it with fixed times,
# owners and order and gzip without a time stamp, so two builds give the same bytes.
SRC=${HYDO_SOURCES_FROM:-$D/sources}
CARGO=$(command -v cargo) "$HR" fetch-list linux --repo "$TOP" --cache "$SRC" > "$OUTDIR/.sources-missing.tsv"
if [ -s "$OUTDIR/.sources-missing.tsv" ]; then
  if [ -n "$HYDO_SOURCES_FROM" ]; then
    echo "$HYDO_SOURCES_FROM lacks these sources (or has other bytes):" >&2; cut -f1 "$OUTDIR/.sources-missing.tsv" >&2; exit 1
  fi
  mkdir -p "$SRC"; need_nix_machine
  echo "fetching $(wc -l < "$OUTDIR/.sources-missing.tsv" | tr -d ' ') source archives on the machine with the Nix store paths"
  ( cd "$OUTDIR" && cp "$TOP/hydo/dist/fetch-sources.sh" .fetch-sources.sh && tar cf - .fetch-sources.sh .sources-missing.tsv && rm .fetch-sources.sh ) | on_nix_machine "
    set -e
    command -v nix-store >/dev/null || . ~/hydo-nixb-work/nixenv.sh
    W=\$(mktemp -d /var/tmp/hydo-sources.XXXXXX); trap 'chmod -R u+w \$W; rm -rf \$W' EXIT
    cd \$W && tar xf - >&2
    sh .fetch-sources.sh .sources-missing.tsv out >&2
    cd out && tar cf - .
  " | ( cd "$SRC" && tar xf - )
fi
rm -f "$OUTDIR/.sources-missing.tsv"
CARGO=$(command -v cargo) "$HR" sources linux --repo "$TOP" --version "$VERSION" --cache "$SRC" \
  --out "$OUTDIR/hydo-linux-$VERSION-sources.tar.gz"
ls -la "$OUTDIR/hydo-linux-$VERSION-sources.tar.gz"

# --- 5. the onboarding skill's archive (Milestone 332): OUTDIR/hydo-skill-<version>.tar.gz, an
# asset of the same GitHub release v<version>. The skill has hydo's version, and the Linux and the
# Mac build make the same bytes (docs/RELEASING.md, steps 2 and 6).
HYDO_VERSION=$VERSION sh "$TOP/hydo/dist/skill/build-skill-release.sh" "$OUTDIR"
