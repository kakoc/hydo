# Pinned nix store paths for the image builds (the build machine)

Written 2026-10-21. The image scripts copy tools and binaries out of exact `/nix/store` paths
so that a rebuild is byte-identical. When the build machine garbage-collected some of them (noticed at
Milestone 46), builds fell back to `HYDO_GCC_MUSL` (a wrapper that copied a prebuilt
`hvx_seedrng`) and `HYDO_REDIS_OUT` (prebuilt Redis binaries). This file lists every pin,
says what was restored and how, and records the proof that from-scratch builds work again.

## Inventory

Pins referenced by `build-linux.sh`, `build-stack.sh`, `build-kafka.sh`, `build-mysql.sh`,
and the image builder `hydo/crates/hydo-build` (`src/x86.rs`, `src/arm64.rs`; until M103 the Python
`hydo/onboard/hydo-build` and `hydo_build_arm64.py`) (store hash shortened to 8
characters; the full paths are in the scripts).

| store path | used by | state on 2026-10-21 | action |
|---|---|---|---|
| `aa1jsl19…-gcc-static-x86_64-unknown-linux-musl-13.2.0` | linux, stack, kafka, mysql (static C helpers) | **missing, not in cache** | rebuilt from its derivation |
| `ky1xq6xa…-redis-static-x86_64-unknown-linux-musl-7.2.4` | linux §2h, stack, onboard examples (via `build/redis-*`) | **missing, not in cache** | rebuilt from its derivation |
| `6c7pf5c2…-sqlite-static-x86_64-unknown-linux-musl-3.45.3-bin` | linux §2g | **missing** | substituted from cache.nixos.org |
| `0g011k1p…-openjdk-minimal-jre-17.0.7+7` | linux §2k | **missing** | substituted from cache.nixos.org |
| `0g011k1p…-openjdk-minimal-jre-17.0.7+9` | linux §2k (first choice) | does not exist anywhere | none: same hash as the `+7` path with a different name, so it can never be valid; the script falls back to `+7` |
| `14bkh67g…-python3-3.11.9-env` | linux, kafka, mysql, stack (`PY3`) | **missing, cannot be restored** | see "Not restorable" |
| `0nlqfwsn…-musl-static-x86_64-unknown-linux-musl-1.2.6` | static C helpers (`-B` crt/libc) | present | gc-rooted |
| `ahw5fkq0…-busybox-static-x86_64-unknown-linux-musl-1.37.0` | all images | present | gc-rooted |
| `24s0phlx…-e2fsprogs-1.47.0-bin` | all images (`mke2fs`) | present | gc-rooted |
| `fs0gp7zy…-libfaketime-0.9.10` | all images | present | gc-rooted |
| `aw6ljbiw…-mysql-8.4.10` | mysql, stack, onboard stack | present | gc-rooted |
| `vjcrra86…-openjdk-headless-17.0.7+7` | linux §2k/§2l, stack, onboard stack | present | gc-rooted |
| `prk07apd…-apache-kafka-2.13-3.5.0` | linux §2l, stack, onboard stack | present | gc-rooted |
| `pwj3x44p…-go-1.26.5`, `xrgn6m0c…-go-1.26.5` | stack, linux §2m/§2n | present | gc-rooted |
| `dx4fsbxs…-iproute2-6.8.0` | stack, hydo-build (`tc`) | present | gc-rooted |
| `qmhi9c99…-iproute2-6.8.0` (aarch64) | hydo-build (`--arch arm64`, `tc`) | present | gc-rooted |
| `zbc5fx2y…-busybox-static-aarch64-unknown-linux-musl-1.36.1` | hydo-build (`--arch arm64`) | present | gc-rooted |
| `f6c0sf4f…-nodejs-slim-22.2.0` (x86_64) | `hydo/onboard/examples/node-kv/hydo.yaml` (`root.nix`) | substituted from cache.nixos.org on 2026-10-24 | gc-rooted (`~/hydo-gcroots/nodejs-slim-22.2.0`) |
| `vh315js3…-nodejs-slim-22.2.0` (aarch64) | `hydo/onboard/examples/node-kv/fetch-node-arm64.sh` (Mac example) | substituted from cache.nixos.org on 2026-10-24 | gc-rooted (`~/hydo-gcroots/nodejs-slim-22.2.0-aarch64`) |

## How the two missing derivations were found and rebuilt

Both are absent from cache.nixos.org (the gcc is a statically linked native musl compiler;
the Redis has an `overrideAttrs` that skips its tests), and no `.drv` for them was left in the
store. Both come from the nixpkgs the build machine's system flake points at: NixOS 24.05,
revision `89c4987` (`/nix/store/f0ddmw6s86y567yg06h5019z72szbzch-source`). Evaluating there
gives the exact pinned output paths:

```
N=/nix/store/f0ddmw6s86y567yg06h5019z72szbzch-source
nix-instantiate --eval -E "with import $N {}; pkgsStatic.gcc.cc.outPath"
  # -> /nix/store/aa1jsl19ywwfpqp0438vqbncc7sndnyw-gcc-static-x86_64-unknown-linux-musl-13.2.0
nix-instantiate --eval -E "with import $N {}; (pkgsStatic.redis.overrideAttrs (o: { doCheck = false; doInstallCheck = false; })).outPath"
  # -> /nix/store/ky1xq6xa88qhwwagnh4anm4sjl3c7vyk-redis-static-x86_64-unknown-linux-musl-7.2.4
```

Derivations: gcc `/nix/store/5v8gvjag59vfvvhvh59vrn12zz3v7zsw-gcc-static-x86_64-unknown-linux-musl-13.2.0.drv`,
Redis `/nix/store/l7p6dxcrcjcc48yc0n7fjj660k6srhk1-redis-static-x86_64-unknown-linux-musl-7.2.4.drv`.
They were built as the normal user through the nix daemon (no root, no configuration change),
a few minutes each on 24 cores; the build dependencies came from the binary cache:

```
nix-store --add-root ~/hydo-gcroots/redis-static-7.2.4 --indirect -r <redis .drv>
nix-store --add-root ~/hydo-gcroots/gcc-static-musl-13.2.0 --indirect -r <gcc .drv>
```

A rebuilt input-addressed path has the right name but is only proven to have the right bytes
by its outputs. The checks below show it does: the rebuilt Redis binaries are identical to the
August copies in `~/hydo/build`, and the rebuilt gcc produces `hydokv`, `hydoapp` and
`hvx_seedrng` byte-identical to the August builds.

The two cache paths: `nix-store --add-root ~/hydo-gcroots/<name> --indirect -r <path>`.

## Not restorable: `python3-3.11.9-env` (`14bkh67g…`)

No derivation on the build machine produces it, and the obvious `python3.withPackages` expressions in
the 24.05 nixpkgs give other hashes, so it was an ad-hoc environment. It only runs stdlib
scripts that zero timestamps in the ext2/ext4 images, so the interpreter does not affect the
image bytes; every script already falls back to the first `/nix/store/*python3*/bin/python3`.
All images in the proof below were built with that fallback and matched.
**Proposed pin update (not made):** point `PY3` at the plain interpreter of the same nixpkgs,
`/nix/store/4rf5qybw37b4lh1g0xczlv14sqdbmnpm-python3-3.11.9/bin/python3` (in the system
closure, and in the cache), in `build-linux.sh`, `build-kafka.sh`, `build-mysql.sh` and
`build-stack.sh` (the last is being edited in another session, so it was left alone).

## Garbage-collection roots

All pins that exist are now indirect gc roots in **`~/hydo-gcroots/`** on the build machine (one
symlink per path, registered under `/nix/var/nix/gcroots/auto`; `nix-store --gc --print-roots`
lists 22). Also rooted there: the gcc and Redis `.drv` files (`drv-*`, so the recipe survives)
and the nixpkgs source they come from (`nixpkgs-24.05-89c4987-source`). To add a new pin:
`nix-store --add-root ~/hydo-gcroots/<name> --indirect -r <store path>`. Deleting a symlink
there releases the path for the next GC.

## Proof

Everything was built in `~/hydo-pins-proof/hydo` (a copy of this tree) with `HYDO_GCC_MUSL`,
`HYDO_REDIS_OUT`, `HYDO_MUSL_ROOT` unset, and `HOME` set to `~/hydo-pins-proof`, so the
manifests' `~/hydo/build/...` sources resolved inside the proof directory. Steps:
`head -n 1258 build-linux.sh` (everything up to and including §2j, the unmodified script) run
in the proof tree, then `hv/hvx/images/pins-proof.sh` (the Redis and stack examples through `hydo-build`).

**`build-linux.sh` up to §2j: every artifact identical to the recorded/August builds**

| artifact | sha256 (proof) | recorded / existing copy |
|---|---|---|
| `redis-server`, `redis-cli` | `e66c3fd0…`, `7ecd56f4…` | identical to `~/hydo/build` (2026-08-15) |
| `hydokv` | `91477ce1…` | identical |
| `hydoapp` | `63850b54…` | identical; M30 records `63850b54…` |
| `sqlite3` | `eefc7151…` | identical |
| `initramfs-redis.cpio.gz` | `619f0a63…` | identical |
| `redis-disk.img` | `64c7e3f5…` | identical; recorded `64c7e3f5…` |
| `initramfs-system.cpio.gz` | `dd6ce66e…` | identical; M30 records `dd6ce66e…` |
| `system-disk.img` | `b5b949f6…` | identical; M30 records `b5b949f6…` |
| `initramfs-kv.cpio.gz`, `initramfs-sql.cpio.gz`, `sql-disk.img` | `8540cd7c…`, `1d91e4f6…`, `b3b2b9c0…` | identical (`sql-disk.img` recorded `b3b2b9c0…`) |
| `rootfs-ext4.img`, `rootfs-disk.img` | `6df9f82c…`, `a4aefaf1…` | recorded at M29 |
| `hvx_seedrng` | `c2a440c5…` | identical to the August copy inside `build/initramfs-redis/bin/`; **differs** from `build/hvx_seedrng` (`01adf1bd…`, 2026-10-17), see below |

`initramfs-redis` and `initramfs-system` contain `hvx_seedrng`, the static Redis and `hydoapp`,
so the restored gcc and Redis reproduce the multi-service images byte for byte.

**The onboarding examples, and why their recorded values do not match**

| image | pinned tools | recorded | with the 2026-10-17 `hvx_seedrng` (`01adf1bd…`) |
|---|---|---|---|
| `examples/redis` disk | `4eda84fe75909c21…` | `0dd509c2…` | `0dd509c29fff89f190efdb76f434dd11662ed11344240706a9dc6c8e8399830a` = recorded |
| `examples/stack` (FRONT=fix) disk | `ac5553ead6d49fef…` | `37a2ff6a…` | `37a2ff6acd4778ec72d06a9a5c93f1cea935be1138585449e461868a32b09b19` = recorded |

The only difference is `hvx_seedrng`. The copy in `~/hydo/build/hvx_seedrng` (`01adf1bd…`,
built 2026-10-17 11:14, the day the pins were noticed missing) was NOT made by the pinned
toolchain: with the pinned gcc and musl 1.2.6 the source gives `c2a440c5…` (text 24705
bytes); `01adf1bd…` has 18252 bytes of text, which matches linking against musl 1.2.3, but
no gcc/musl combination on the build machine reproduces it, so its toolchain is unknown. Every
`hydo-build` image and every image built with the `HYDO_GCC_MUSL` stand-in since then carries
it; that presumably includes the M47/M52/M56 onboarding and explorer images (not checked one by one). A copy is kept at
`~/hydo-pins-proof/hvx_seedrng.standin-01adf1bd`.

**Decision needed.** Either (a) re-baseline: rebuild the post-2026-10-17 images with the
pinned tools and re-record their sha256 and fingerprints (the Redis example becomes
`4eda84fe…`, the stack example `ac5553ea…`), or (b) keep the old values by pinning the
stand-in binary itself (commit it, or point `HYDO_SEEDRNG` / the scripts at a saved copy).
(a) restores "built from pinned tools"; (b) keeps the existing baselines but leaves one
binary whose build cannot be reproduced.

## Nix on the bare-metal machine (Milestone 140)

The build machine is off limits since 2026-10-30, so in Milestone 140 (user's approval of
2026-11-02) the bare-metal machine got Nix and became the build machine for the images that need the pinned
store paths. Everything below is in the session's own directory `~/hydo-nixb-work` on the bare-metal machine;
nothing is in a shell profile.

- **Nix:** 2.18.9, single-user, `/nix` owned by the machine's login user (made with `sudo`), installed with the
  official installer (`releases.nixos.org/nix/nix-2.18.9/install`, sha256 `5e887496…`) and
  `--no-daemon --no-modify-profile --no-channel-add`. To use it:
  `. ~/hydo-nixb-work/nixenv.sh` (puts `~/.nix-profile/bin` first on PATH, sets
  `NIX_CONFIG` with cache.nixos.org as the only substituter, and `NIXPKGS`). Builds run without
  the sandbox: Ubuntu 24.04 does not let a user create the namespaces it needs
  (`kernel.apparmor_restrict_unprivileged_userns = 1`), and Nix falls back. The proofs below show
  that the outputs are the build machine's anyway.
- **nixpkgs:** the same as the build machine's, NixOS 24.05 at `89c49874fb15f4124bf71ca5f42a04f2ee5825fd`
  (`/nix/store/f0ddmw6s86y567yg06h5019z72szbzch-source`, substituted from the cache).
  `pkgsStatic.gcc.cc` evaluates to the pinned `aa1jsl19…-gcc-static-x86_64-unknown-linux-musl-13.2.0`
  (derivation `5v8gvjag…`) and the Redis expression of "How the two missing derivations were found"
  to `ky1xq6xa…`, as on the build machine.
- **What came from where:** of the 51 store paths the build scripts and manifests name, 48 are in
  cache.nixos.org (checked with each path's `.narinfo`); the three that are not are the two
  derivations of this file (`aa1jsl19…` gcc, `ky1xq6xa…` Redis) and the unrestorable Python
  environment. The static gcc was built from its derivation on the bare-metal machine (about half an hour on its 8
  threads; its build inputs from the cache). MySQL, the JDK, Go 1.26.5 (`pwj3x44p…`), glibc 2.39-52 (`dbcw19ds…`),
  PostgreSQL 15.6, curl, musl 1.2.6 (`0nlqfwsn…`) and binutils 2.41 (`7v7g86ml…`) were substituted
  with their closures; Kafka (`prk07apd…`) was put there alone with `hydo-nix-fetch` (no
  `--closure`), because its closure holds `iproute2-6.8.0` (`dx4fsbxs…`), and that path and
  `iptables-1.8.10` (`xnrrq638…`) must never be in the host's `/nix/store`: they are roots of the
  Linux release's bundled closures (`guest/store-closures.txt`), and once present on the host a
  release build would look them up with `nix-store`, which other sessions do not have on PATH.
  GC roots: `~/hydo-nixb-work/gcroots/`. Redis was not rebuilt: the stack images use the
  `redis-server`/`redis-cli` binaries already proven identical to a rebuild (`e66c3fd0…`,
  `7ecd56f4…`, "Proof" above).
- **The pinned gcc needs nixpkgs' binutils 2.41 on PATH.** The gcc derivation has no assembler or
  linker of its own; it runs `as` and `ld` from PATH. With Ubuntu's binutils 2.42 the pinned gcc
  gives `hvx_seedrng` `e1a84724…` (the same `.text`, but no `.note.gnu.property` section); with
  nixpkgs 24.05's `binutils-2.41` (`7v7g86ml…`, unwrapped, or its wrapper `bl7gf4cr…`) first on
  PATH it gives the pinned `c2a440c5…`, and `hydoavx` of the avx2 example equals the one inside the
  recorded image (`a0e5af37…`). So the build machine's PATH had nixpkgs' binutils 2.41, and every
  use of the pinned gcc outside it needs `PATH=/nix/store/7v7g86ml…-binutils-2.41/bin:$PATH`.
- **How the images are built on the bare-metal machine:** the Linux release's tools (M136's prefix: this tree's
  `hydo`, the release's guest files, tools and faketime) with `nix-store` on PATH, so the
  manifests' `nix:` closures resolve with `nix-store -qR` as on the build machine; as uid 1000,
  gid 100 with `HYDO_KEEP_OWNERS=1` (`sudo setpriv --reuid=1000 --regid=100 --clear-groups`),
  which gives the build machine's owners (its plain `hydo-build` keeps the builder's IDs, and the
  recorded images have 1000:100). The script is M140's `img.sh` (docs/HISTORY.md Milestone 140).

## Mac guest kernel for service networks (Milestone 99, no Nix)

The second arm64 guest kernel, `Image-explore-netns` (`hv/hvm/explore/build-guest-netns.sh`), is
built without Nix, on any x86_64 Linux machine (built on the bare-metal machine in `~/hydo-macns`;
nothing was installed system-wide: the bare-metal machine already had make, flex, bison, bc, perl, python3 and
gcc 13.2.0). The script downloads its two inputs into `$DL` and checks them by sha256:

| input | where from | sha256 |
|---|---|---|
| `linux-6.6.35.tar.xz` | `https://cdn.kernel.org/pub/linux/kernel/v6.x/` (matches kernel.org's `sha256sums.asc`) | `fce3ee728712ed063aa8c14a8756c8ff8c7a46ba3827f61d2b04a73c7cf5dd9e` |
| `arm-gnu-toolchain-13.3.rel1-x86_64-aarch64-none-linux-gnu.tar.xz` (GCC 13.3.1 20240614, Arm build arm-13.24) | `https://developer.arm.com/-/media/Files/downloads/gnu/13.3.rel1/binrel/` (matches Arm's `.sha256asc`) | `322f0b4482fc0d9fa0bb468134841f08d8c554c54ff5aa29a13a7a24bf7e1eb5` |

Outputs (two builds in different directories, byte-identical): `Image-explore-netns`
`806807e7be5f55dae342f796ccc6e20c35514b3684a8c0d4633901a8ac0aa609` (recorded in
`NETNS_KERNEL_SHA256` in `hydo/crates/hydo-build/src/arm64.rs`; before M103 in `hydo_build_arm64.py`), its `.config` `0aff83371194fdcf41108b6e2c4666bf827fbc735e8102906d047c65631e9b16`.
The default kernel `Image-explore` (`f80c5655…`, Nix cross gcc) is not rebuilt and not changed.

The same toolchain builds the freeze helper for aarch64:
`aarch64-none-linux-gnu-gcc -static -O2 -Wall hydo/onboard/hydo_fc.c -o hydo_fc-arm64` gives
`499f654e05b712601601c9286fa4c4836e28f31fd7e03e3443228f2fc5060c4e` (twice, in different
directories; glibc static, the toolchain's own sysroot). Milestone 150 gave the same bytes twice
on the Mac, with the toolchain archive (checked by its sha256) unpacked and run inside an x86_64
Linux container (unpacked inside the container because the Mac's file system ignores case); the
Mac release ships that file as `guest/hydo_fc`.

The aarch64 user-space tools of these images come from the public Nix binary cache, taken with
`hydo-nix-fetch --closure <dir> <path>` (`hydo/crates/hydo-tools`; until M108 `hydo/dist/linux/nix_cache_fetch.py`, which gives the same tree; it checks each archive's FileHash and NarHash;
on a case-insensitive Mac file system nine iptables extensions whose names differ only in case
are read but not written, none of them used):

| store path (aarch64-linux) | NarHash | staged |
|---|---|---|
| `qmhi9c99dpgxyfg6cipf8xbmcvsr1vx2-iproute2-6.8.0` | `sha256:11gbr98yllcv8cwxdmkn2iwgrrzyd4c01az9hyhicf5jfxjhs472` | `bin/ip` (its libraries are a subset of `tc`'s) |
| `y6j6xf1bfshzhdw7hip3swpgd6fqfs3b-iptables-1.8.10` | `sha256:177d4lvj73k9r9xj5hjwfkc1z40yknnzh1dva8q8p9w42nxc38zw` | `bin/xtables-legacy-multi`, `lib/xtables/libxt_{NFQUEUE,tcp,standard}.so`, `lib/lib{ip4tc,ip6tc,xtables}.so*` |

The files each image gets are exactly those `hydo-elfdeps --root <dir>` (`hydo/crates/hydo-tools`) lists for
the binaries above (glibc 2.39-52, libmnl, zlib, xz, bzip2, zstd, elfutils from the same closure).
Since Milestone 150 the Mac release ships those files: `hydo/dist/mac/build-release.sh` fetches
the two store paths with `hydo-nix-fetch --closure` into `assets/netns-store`, keeps the 28 paths
`hydo-elfdeps --root` lists for `bin/ip` and the four iptables files (`assets/netns-closure.txt`,
each file pinned in `hydo/dist/mac/assets.sha256`), and puts them into the release's
`guest/tc` tree.

## Rust: the workspace toolchain and the release binaries (Milestone 101)

The Cargo workspace at the repository root (`Cargo.toml`, crates under `hydo/crates/`) builds
the `hydo` command of both releases. The pins:

- **Compiler:** `rust-toolchain.toml` pins `channel = "1.90.0"` (rustc 1.90.0, commit
  `1159e78c4747b02ef996e55082b704c09b970588`, 2025-09-14) with `clippy` and `rustfmt`. rustup
  installs it on first use. The same version already builds `sdk/rust-test` and the Rust
  examples (`hydo/onboard/examples/redis-composed-rs/rust-toolchain.toml`).
- **Targets:** `x86_64-unknown-linux-musl` for the Linux release (static; `.cargo/config.toml`
  links it with `rust-lld` and `+crt-static`, so a Mac can cross-build it as well as Linux) and
  `aarch64-apple-darwin` for the Mac release.
- **Crates:** `Cargo.lock` is committed and the release scripts build with `--locked`
  (serde 1.0.229, serde_json 1.0.154 with `preserve_order`, flate2 1.1.10 with the pure-Rust
  backend, sha2 0.10.9, regex 1.13.1, libc 0.2.191).
- **Where it was installed:** this Mac (rustup, the user's own toolchains); the bare-metal test
  machine in a private directory (`~/hydo-rust`, `RUSTUP_HOME` and `CARGO_HOME` there, nothing
  system-wide; `~/hydo-rust/env.sh` sets them), from `rustup-init` of static.rust-lang.org.
- **Results:** the Linux `hydo` is an `ELF 64-bit LSB pie executable, x86-64, static-pie linked`
  of about 1.2 MB; the Mac `hydo` a `Mach-O 64-bit executable arm64` that the linker signs ad hoc.

- **hydo-world (Milestone 111):** the in-guest program of `fakes:`/`proxies:` is the workspace crate
  `hydo/crates/hydo-world`, built by `hydo/crates/hydo-world/build.sh` for
  `x86_64-unknown-linux-musl` and (`HYDO_WORLD_ARCH=arm64`) `aarch64-unknown-linux-musl`, both
  linked by `rust-lld` with `+crt-static` (`.cargo/config.toml`), `--locked`, the release
  profile (stripped). Three things keep its bytes independent of where and on what it is built:
  the checkout and `$CARGO_HOME` are remapped out of the binary (`--remap-path-prefix`); the
  linker's `.comment` section is dropped with the toolchain's own `rust-objcopy` (the Mac's and
  Linux's `rust-lld` of the same LLVM commit write different identification strings there); and
  Cargo is given `rustc-host.sh` as `RUSTC`, which answers `rustc -vV` with one fixed `host:`
  line (Cargo mixes that line into the identity of every build script, every crate depending on
  one inherits it, and rustc's symbol hashes and type ids come from those identities, so a Mac
  and a Linux machine otherwise compile different code). Proof (M111 sources): this Mac and the
  bare-metal machine built the same files, x86_64 `082592ae…` (2,285,944 bytes, static-pie)
  and arm64 `fefcca66…` (1,902,328 bytes); two checkouts at different paths gave the same files.
  Since 0.2.0 (the workspace version is in Cargo's `-C metadata` of every crate, docs/OPEN-ITEMS.md open
  item 40) the pins are x86_64 `bdafadb3…` (`bdafadb3d65b0e742c1b0b238fab8c95f8f8f20d65efa4f27249a613006cb08c`)
  and arm64 `60c7c9c4…` (`60c7c9c4f92ac7cb1af94189a64485169e6b186ee174777656a184bf0e2613e1`),
  the same sizes, built on this Mac and on the bare-metal machine.
  Since 0.3.0 (the version again, and the sources of M180's TLS front and M181's fake objects and
  signed webhooks, docs/OPEN-ITEMS.md open item 59) the pins are x86_64 `9d36c8d2…`
  (`9d36c8d2d3719741895e02e878550eb141d8a6f9035536fe6190030643ca9bc7`, 2,330,712 bytes) and arm64
  `c247d595…` (`c247d59550363c0c6cfcc8aef11873eef8016be3a390686a40c36ae82ddca4df`, 1,935,760
  bytes), built on this Mac (the Linux release builds the x86_64 one on the bare-metal machine and
  checks it against the pin).
  Since 0.3.1 (the version) the pins are x86_64 `05b37231…`
  (`05b37231e515eec34588b0c30eac7760aab66f0992c9487b53a6b356b8ef18c9`) and arm64 `53db75ca…`
  (`53db75ca7996c780daddb02a1a85e562bb6b6346dbf2d3ba91890e885c398067`), the same sizes, built on
  this Mac.
  Since 0.3.2 (the version) the pins are x86_64 `f896bea4…`
  (`f896bea48a251985f829eca45569e5ef88bdcc4052a1b3def65452612097a7a4`) and arm64 `2b1b7bd0…`
  (`2b1b7bd0bbf0012b913dda7b13e0ce928018a1517bf5749a7021bf6c2ba0c527`), the same sizes, built on
  this Mac.
  Since 0.3.3 (the version) the pins are x86_64 `50403d3c…`
  (`50403d3ce7c77b4239cfca225b1c27d58a3767511c9e10f964129ada9fea9bf4`, 2,330,712 bytes) and arm64
  `54f937b5…` (`54f937b56c496dd15cc42a1c68e3f904ae2f948933bfc1c78da6386e24b9cd05`, 1,935,760
  bytes), built on this Mac.
  Since 0.3.4 (the version, and the source changes of Milestones 242 and 249) the pins are x86_64
  `a1f17388…` (`a1f1738891610dce923af7e8b01d7d973ae2d9b363ee7812310f6b49635ee192`, 2,346,040 bytes) and
  arm64 `c6ad862b…` (`c6ad862b9cfecee11e6523e4a73b3e711f47bf8f6fa66f56336f564d0b018bc8`, 1,946,632
  bytes), built on this Mac.
  Since 0.4.0 (the version) the pins are x86_64 `17826bdc…`
  (`17826bdcc8d540953c87fba84fb553e34872e29a481e07be9c385512e3fa0c8f`, 2,346,072 bytes) and arm64
  `3c952bf0…` (`3c952bf02e47677d05a13b52312b52ffa977e83e318e611dd95eb625a43ede3d`, 1,946,632
  bytes), built on this Mac.
  Since 0.4.1 (the version) the pins are x86_64 `269a69a8…`
  (`269a69a83cad7aff027327faebf22727d44910c6387035b1f5731c5434e501e6`, 2,346,072 bytes) and arm64
  `cf7ca05a…` (`cf7ca05a73b85675f38162bc2491e4fe2cdd061d6adc99193dae021605c34c14`, 1,946,648
  bytes), built on this Mac.
  Since 0.5.0 (the version and Milestone 329's proxy fix) the pins are x86_64 `40973bdb…`
  (`40973bdb93b26e5540f9f6e000b45781f067bf4a05e7fb6a801fc2d9e62dad0b`, 2,351,576 bytes) and arm64
  `9fbdbee4…` (`9fbdbee4eaaf442c108991b8d18d85506b3b75731944b39326525716497cb247`, 1,949,816
  bytes), built on this Mac.
  Since 0.6.0 (the version) the pins are x86_64 `aa351601…`
  (`aa351601b5ea5d5c2d82ce9f17d626049cfe4e63f057fb564f20f1644ee834e0`, 2,351,576 bytes) and arm64
  `2c750a7b…` (`2c750a7b5c25022a40ac4523a5763f02728739ebbd0cf1dd9485bca9e97e2f76`, 1,949,816
  bytes), built on this Mac.
  Since 0.7.0 (the version) the pins are x86_64 `9087b282…`
  (`9087b28217d9553cfd9478aed9725570fd50f3499d218ba01d1f1b4b240c0d54`, 2,351,576 bytes) and arm64
  `50d971c4…` (`50d971c4574783c5d69f0a98faaf59e3017cbc572cbdc4d7a25fd2383ce6b3d9`, 1,949,784
  bytes), built on the bare-metal machine.
  Since 0.8.0 (the version) the pins are x86_64 `943f1a2d…`
  (`943f1a2d14d7b753a9c0de73fb6dd2eccdae64ae30642966e7cb635931fb221d`, 2,351,576 bytes) and arm64
  `68008b45…` (`68008b455d5ca0f2e6336b2c080567f1167b3c7b0678e558bfd54c62e2f45acb`, 1,949,816
  bytes), built on the bare-metal machine.
  Since 0.9.0 (the version and Milestone 393's source) the pins are x86_64 `787873c6…`
  (`787873c69460aba7033ce48c824f3337383ea253a7ba40467ef4ac85e060b4e7`, 2,389,912 bytes) and arm64
  `ae07b39d…` (`ae07b39de598e8535cc2af4c97ba065a8976313be3cb0f195d1df33962ef1e24`, 1,983,000
  bytes), built on the bare-metal machine.
  Since 0.10.0 (the version) the pins are x86_64 `bd49b7c8…`
  (`bd49b7c80d83fe8b46b12bb9b8da7f1db745021aa127d2a7c7ef9c271a4c969e`, 2,389,912 bytes) and arm64
  `84fe2508…` (`84fe2508a4ef0d207d54cfd1fbf33b63a39a8ed253e2aff45b8ab224a3b90856`, 1,983,000
  bytes), built on this Mac and on the bare-metal machine with the same bytes.
  Since 0.11.0 (the version) the pins are x86_64 `c0ac3c79…`
  (`c0ac3c79b8d1f1fccb9f40d375c53bdd128c653f395eb92d023a5bedcfa4f098`, 2,389,912 bytes) and arm64
  `21014977…` (`210149774add8e93f1d9ac7f62735fc778c08e2ae7125bb655097f1a58409671`, 1,983,000
  bytes), built on this Mac and on the bare-metal machine with the same bytes.
  Since 0.12.0 (the version) the pins are x86_64 `a455b4d9…`
  (`a455b4d90f6467b5c53f91b7e1109142a78cbbdb16fa7ba366862bc969551f5e`, 2,389,880 bytes) and arm64
  `031eb93f…` (`031eb93fb3e1bbe709abd72a5adfabc1456166c14277fb35cca1c77b39925c44`, 1,983,000
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.13.0 (the version) the pins are x86_64 `384edf62…`
  (`384edf62404fa7f3efbc577b02c808e0617c66a11ef4c98d98e744f0f926c9b4`, 2,389,880 bytes) and arm64
  `16c414cb…` (`16c414cbb77a92fa98a91f61cafc247efa1d024470f2c6101a0577cbffa481e2`, 1,983,000
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.13.1 (the version) the pins are x86_64 `d36166f7…`
  (`d36166f7e4fa193694a8097a6e6cbdb503fb5bf09110a9bc5059dea7988dda75`, 2,389,880 bytes) and arm64
  `a446f083…` (`a446f08343ff4250bec891b447f6024ed31508e3ba084f7d2ccb189c11d659b0`, 1,983,016
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.14.0 (the version) the pins are x86_64 `d9c03637…`
  (`d9c03637786c266ff33ce3053a49785a5529444e04b87c2318549652d2cd7250`, 2,389,880 bytes) and arm64
  `22e2a0c8…` (`22e2a0c85679a24edabc94f7e56be72aa9d2288fcd2b3dd05f2aa80f859bfe11`, 1,983,000
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.15.0 (the version) the pins are x86_64 `ff43fb1f…`
  (`ff43fb1f55aaafd1e0516667ca0f0f4770f02b2f504245d67b5a1e53e33b0c29`, 2,389,912 bytes) and arm64
  `a527894c…` (`a527894c2065e6101b2b8dd5703895af08210f7e7839624d4ce3b0513a8fc844`, 1,983,016
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.15.1 (the version) the pins are x86_64 `55f67be6…`
  (`55f67be6ccd85fd44e0ede12a7592423f0ef6b0079a34ccb558cea7c0d15e0a1`, 2,389,880 bytes) and arm64
  `bf511cfd…` (`bf511cfdca618ecf60313c9a972d0c9cb7aace3f7762ea1f1a5b91e39778eca7`, 1,983,000
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.16.0 (the version) the pins are x86_64 `a7681ec3…`
  (`a7681ec3fa0fbcd25cb1a580d53f2719290cb4499488957708745c093717def9`, 2,389,880 bytes) and arm64
  `6a0923e9…` (`6a0923e9c9121d2d580ad9bbd75f36de4184a2131d9a8ee83fe50059d23209de`, 1,983,016
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  `hydo-world-tls` (Milestone 180: the same program with the cargo feature `tls`, the TLS front of
  `tls:` fakes and proxies, `HYDO_WORLD_TLS=1 hydo/crates/hydo-world/build.sh`; staged only for
  manifests with `tls:`): pure Rust (rustls 0.23 with its own RustCrypto provider: p256 0.13,
  aes-gcm 0.10, hmac 0.12), so the same recipe gives host-independent bytes: at 0.1.0 x86_64
  `63320b8c…` on this Mac and on the bare-metal machine alike; at 0.2.0 x86_64 `69b2828f…`
  (`69b2828f6d47b431…`, 2,977,080 bytes) and arm64 `e288d4e9…` (`e288d4e93f532232…`, 2,492,000
  bytes), built on this Mac. In both releases since 0.3.0 (`guest/hydo-world-tls`, pinned in
  `guest-programs.sha256`): x86_64 `4abc6182…`
  (`4abc6182360ed2145b49a1bbf7185161dc707ec19dc7c366acf575a58528d2b6`, 3,021,784 bytes) and arm64
  `ddb50605…` (`ddb50605027bbec0168e8815e0023195a6bed3b923777d066c952686e3cdcb8c`, 2,524,856
  bytes).
  Since 0.3.1 (the version): x86_64 `41e1b8be…`
  (`41e1b8bebce1bd9b502900e1a2f53017299064e90443354198982697e21ef996`, 3,021,784 bytes) and arm64
  `a9c1c742…` (`a9c1c7427424987c6bca14c8972bd7460dd0edcb111c3069c788bf3a59adadb7`, 2,524,872
  bytes).
  Since 0.3.2 (the version): x86_64 `a9f4c277…`
  (`a9f4c27764eb672614c795d2da41e12d6dd0de2db670162b259edba17f3c06a9`, 3,021,784 bytes) and arm64
  `0ae4f3b7…` (`0ae4f3b7618fab304437327ef1ecfe411158117ba0b59607356d53913e6b1792`, 2,524,872
  bytes).
  Since 0.3.3 (the version): x86_64 `1a0a5b04…`
  (`1a0a5b04ec6177b1f368865baf9a92207a3ccab9ce429383b326296bbafb0ac0`, 3,021,784 bytes) and arm64
  `1834a4a2…` (`1834a4a23a0e03f08f3f97eda0d16b3d87a404d2c417d72ceda3463ed929f23b`, 2,524,856
  bytes).
  Since 0.3.4 (the version, and the source changes of Milestones 242 and 249): x86_64 `57f702cc…`
  (`57f702ccda1e0e2d94cccfd955e86d91bc9dcbd7105fe15c424a9ca75d4d7b9a`, 3,037,688 bytes) and arm64
  `28d82c11…` (`28d82c11ca535b389c958e86be070d3c2f19c3ab3d184fb80b156788c386c4b0`, 2,536,192
  bytes).
  Since 0.4.0 (the version): x86_64 `eae46147…`
  (`eae46147040b7c21ab02a715d5cfb7b73b44a1d82e079d42c290d041b5312c5e`, 3,037,688 bytes) and arm64
  `83c3727f…` (`83c3727fa1aa0a74d041e2f5d993a8adc2dcd74bffbf4ee5b8e73a00fbf3b473`, 2,536,192
  bytes).
  Since 0.4.1 (the version): x86_64 `bcc706bf…`
  (`bcc706bfd112da9fb101b80c9bb911b9824635cab266798ea194c445a12c968a`, 3,037,688 bytes) and arm64
  `94d81875…` (`94d81875af8e11aeec52291596d70b00a4937767d9a54c58b488b249ab9806b8`, 2,536,192
  bytes).
  Since 0.5.0 (the version and Milestone 329): x86_64 `1deecf4d…`
  (`1deecf4d215cac8402e6af9c783c27704b57a0231ef2b6b8252493091003a38b`, 3,042,552 bytes) and arm64
  `11f7b526…` (`11f7b5262b8b10ec349cf4f72964803a78af14f7069beaceeaeda436c7a0f25d`, 2,539,504
  bytes).
  Since 0.6.0 (the version): x86_64 `6e0e0087…`
  (`6e0e0087aa32774885d3ecec4d404703dbc62dd58e4863856fada849e0541306`, 3,042,552 bytes) and arm64
  `0bfc5c8e…` (`0bfc5c8e4761792e7a323c988479355d4c4ca357d0b65cdfd6dde40f49075beb`, 2,539,488
  bytes).
  Since 0.7.0 (the version): x86_64 `0d7a3a68…`
  (`0d7a3a686133f615cbce5f485f0dafacf9960de1554bc9a5b45370c20f84088c`, 3,042,552 bytes) and arm64
  `62f4d0ce…` (`62f4d0ceaebb523e314d7a8a42e76bee0ec17afcc27194a0f2fd17b85e125269`, 2,539,488
  bytes).
  Since 0.8.0 (the version): x86_64 `b2c47512…`
  (`b2c475122d166185154ce6c271d283dbd34f5aa27ed96ac0c832a0c92b50b2d0`, 3,042,552 bytes) and arm64
  `67ade638…` (`67ade638c7ef0e13e2631b1535577dc66598e10cac61bb5e09342b80cb0f92ed`, 2,539,504
  bytes).
  Since 0.9.0 (the version and Milestone 393's source): x86_64 `79e30bfe…`
  (`79e30bfe61eb1438bd01777b2fda41f14972f2276049e794179423a0dfeebc41`, 3,080,728 bytes) and arm64
  `a4008b21…` (`a4008b21fb7f8f057ca5cdf4e2f219fdd8aa7b99a7d9d5b14191e90fdb327331`, 2,572,448
  bytes).
  Since 0.10.0 (the version): x86_64 `b06598da…`
  (`b06598da0844445a51fb8e32288a8894cf5c40d421ea8715e24d5abcb17b45fd`, 3,080,760 bytes) and arm64
  `2ee4b431…` (`2ee4b431a5b91085bd3c1b6dd8e22605fb78734d1705c09ccde6c164dc04b0c7`, 2,572,448
  bytes), built on this Mac and on the bare-metal machine with the same bytes.
  Since 0.11.0 (the version): x86_64 `303ed768…`
  (`303ed768d42bc1b2a0f36f37930bccc28bd1c9711fa8794208216238b2f015cb`, 3,080,728 bytes) and arm64
  `0cafa9b4…` (`0cafa9b4a2c300e88c817115f4729de805fc7bdc4181ca9ae7a0dd3f5cdcca89`, 2,572,448
  bytes), built on this Mac and on the bare-metal machine with the same bytes.
  Since 0.12.0 (the version): x86_64 `60aff089…`
  (`60aff089af59fe87c99bf0ca366d88181a3ed7317d942b6c739d13480cfa2c58`, 3,080,728 bytes) and arm64
  `65d35899…` (`65d358994d910b03b8b32d85aa0827cbf969cfdac727070f6ae58ff123a31da6`, 2,572,448
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.13.0 (the version): x86_64 `bd2fb00a…`
  (`bd2fb00ad5105bda4fde9a6fc5535dcc61bb9a2fffd904b99502f61a712b24aa`, 3,080,760 bytes) and arm64
  `94ea9a33…` (`94ea9a3313837af16324db9bcf3d7a1767151e49025d5f46c362110480d00e5c`, 2,572,448
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.13.1 (the version): x86_64 `d64ab17a…`
  (`d64ab17aa0e82c49dcf99699137cc36f98821e50f5b947897bf7ad9b4c0c091a`, 3,080,728 bytes) and arm64
  `ee079d44…` (`ee079d444f39b55084572a57eb8edf641096b7a7e1a8eaa00df30034706341e3`, 2,572,448
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.14.0 (the version): x86_64 `77fd0eb3…`
  (`77fd0eb3a6fe0fc612bbbcf6a796983664f268e4658d28426158958171172b29`, 3,080,728 bytes) and arm64
  `652bef70…` (`652bef7099e8552ee56641710d0f6b785ed4073d6df64aa47ff7c18dbde052a1`, 2,572,464
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.15.0 (the version): x86_64 `a4f81f14…`
  (`a4f81f14af4c9b94bb34df5b857e064a555c3d6c7406d04bda8f80c20c143765`, 3,080,760 bytes) and arm64
  `affd2be4…` (`affd2be48241da86cce6b500b04959fd0306d6ee638d6f2db054644b9b7126dd`, 2,572,448
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.15.1 (the version): x86_64 `76f908c5…`
  (`76f908c59b87df9563015e6b851d6d935244ba606f811f9da3d8bf599063f325`, 3,080,760 bytes) and arm64
  `bf7ddd22…` (`bf7ddd22e804f4d48e2e58ec611b953d6708a73329696987aba1acd5cd30edeb`, 2,572,448
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Since 0.16.0 (the version): x86_64 `b3f3148f…`
  (`b3f3148fe199d8ed3bae3baaab43d8ac85622f45f63a77a566faaa493f4848ae`, 3,080,728 bytes) and arm64
  `e025e16b…` (`e025e16be316cf79bc20fdcdb2c8720e73b8b31a5192da2d0f5855115db441e0`, 2,572,448
  bytes), built on the bare-metal machine; the Mac's release build gives the same arm64 bytes.
  Extra crates (Cargo.lock): tokio 1.54.1 (current-thread runtime), h2 0.4.20, http 1.5.0,
  bytes 1.12.1, httparse 1.10.1. It replaces the Go program of `hydo/onboard/world/` (Go 1.26.5,
  `2da400f3…` x86_64), whose bytes are in the images built before M111.

The SDK crates (`sdk/rust`, `sdk/rust-test`) and the Rust examples are not workspace members:
they keep their own workspaces and lock files, because their bytes are inside recorded images.

## The C compiler of the Linux release's programs (Milestone 439, tentative number)

`bin/hydo` and `bin/hydo-fetch-image` of the Linux release contain TLS code from the crate ring
0.17.14. Its build script compiles C files and assembly files with the cc crate. Until Milestone
439, `hydo/dist/linux/build-release.sh` gave the cc crate the host's `cc`, so these two programs
changed with the host's gcc and binutils (open item 237). The pins:

- **Compiler:** the pinned nixpkgs's (`89c49874fb15`) `pkgsStatic.stdenv.cc`,
  `/nix/store/w6aac5il2yinx893h5fglj3sish8g2i9-x86_64-unknown-linux-musl-gcc-wrapper-13.2.0`.
  It is the Nix wrapper around GCC 13.2.0 for `x86_64-unknown-linux-musl`, with its own binutils
  2.41 (`j3wxnw44…-x86_64-unknown-linux-musl-binutils-wrapper-2.41`) and musl headers. Its
  closure is 29 store paths of 319 MB, all in cache.nixos.org, so `nix-store -r` of the path
  fetches it on any x86_64 Linux machine with Nix. The closure has neither `iproute2-6.8.0` nor
  `iptables-1.8.10`.
- **How the script uses it:** on Linux it sets `CC_x86_64_unknown_linux_musl` and
  `AR_x86_64_unknown_linux_musl` to the wrapper's `x86_64-unknown-linux-musl-gcc` and
  `x86_64-unknown-linux-musl-ar`. For the Cargo build it drops the environment's C flags and
  include paths, the cc crate's variable names with dashes, and the wrapper's `NIX_` variables.
  When the path is missing, the script runs `nix-store -r` if Nix is on `PATH`. Otherwise it stops
  and prints that command. A caller's own `CC_x86_64_unknown_linux_musl` still wins. The script
  then says that the TLS code is not the release's.
- **Why not the static GCC of the image builds:** `aa1jsl19…-gcc-static-x86_64-unknown-linux-musl-13.2.0`
  is not in cache.nixos.org, so a GitHub runner would have to build it. The bare-metal machine
  took about half an hour on its 8 threads to build it. It also runs the `as` of `PATH`, so the host's
  binutils would still assemble the code.
- **The host's `cc` still links** the build scripts and procedural macros of the build, which run
  on the building machine and are not in the release.

**Proof** (Milestone 439, on the commit `eb8cdf28`). The bare-metal machine built the Linux
release twice. The host's `cc` was Ubuntu's gcc 13.3.0 with binutils 2.42 in the first build. It
was the pinned nixpkgs's glibc gcc 13.2.0 with binutils 2.41 in the second. A GitHub runner with Ubuntu's older
gcc package built it a third time (run 49988608120). All three gave
`hydo-linux-0.12.0.tar.gz` `f35c9c2c5c20f8aa4f46af0d9819b9bf97d3cfd38b2114878f8eafbb57e6f475`.
With the host's `cc` as before, `bin/hydo` is `3ce498e9…` instead of `d8ddb9f4…`, and
`bin/hydo-fetch-image` is `a02ae7fc…` instead of `30186ce9…`.

## The gRPC client and generator (Milestone 113)

`hydo-grpc`, the static client that generated gRPC drivers put in a guest image, and the
generator `hydo-grpc-gen` are Rust (`hydo/crates/hydo-grpc`, `hydo/crates/hydo-grpc-gen`); the Go
programs of Milestone 91 were deleted. The demo's service `orderd` stays Go (it is the system
under test, not hydo's code): `hydo/grpcgen/go.mod` is kept unchanged for it, and with Go 1.26.5
from go.dev it still builds `orderd-arm64` `a87ca7fa…` (M96).

- **Toolchain:** the workspace's Rust 1.90.0 with the targets `x86_64-unknown-linux-musl` and
  `aarch64-unknown-linux-musl`, both linked by `rust-lld` with `+crt-static` (`.cargo/config.toml`).
- **Crates (Cargo.lock):** prost 0.14.4, prost-reflect 0.16.5 (with `serde`), tokio 1.54.1
  (`rt`, `net`, `time`, `sync`, `macros`; a current-thread runtime), h2 0.4.20, http 1.5.0,
  bytes 1.12.1, ryu 1.0.23 for the client; protox 0.9.1 and libyaml-safer 0.3.0 for the generator.
  All pure Rust.
- **Build:** `hydo/grpcgen/build-client.sh [--out DIR] amd64 arm64` (called by
  `hydo/onboard/hydo-grpc-gen`). rustc runs through `hydo/grpcgen/rustc-stable`, which replaces
  Cargo's `-C metadata` hash (it covers the host-built build scripts, so it differs between a Mac
  and a Linux host and moves every function in the binary) by a hash of the crate's name, version,
  type, target and cfgs, and remaps the tree and `$CARGO_HOME` to `/hydo` and `/cargo`;
  `hydo-elf-comment` (`hydo/crates/hydo-tools`) then sets the `.comment` linker line to
  `Linker: LLD` (the Linux and the Mac rust-lld name different build paths there).
- **Results (this tree, M113):** `hydo-grpc` (x86_64, `ELF 64-bit LSB pie executable, static-pie
  linked`, 3.1 MB) `3926d13712772cce…`, the same bytes from this Mac and from the bare-metal test
  machine; `hydo-grpc.arm64` (`ELF 64-bit LSB executable, ARM aarch64, statically linked`, 2.6 MB)
  `fd762fa06b352d0e…` (Mac; the bare-metal machine's private rustup has no aarch64 musl
  target). The Go clients were 10.6 MB (`c772698c…`, nixpkgs Go) and `686b9e57…` (arm64, go.dev Go).
  Since 0.2.0 (the workspace version is in Cargo's `-C metadata`, and the client sends
  `hydo-grpc/<version>` as its user agent) the pins are `f2ad5e72…`
  (`f2ad5e72e59dfd02f950fd55757ef799a2b76141d8112159354a0be734019aa6`) and arm64 `55445870…`
  (`55445870a2e1120481362224415877e90a45c9cd46195cff5c53dcb561cfa574`). Since 0.3.0 they are
  `a2b7f6da…` (`a2b7f6daea04b60d63edc97fb4c4cab873575fc78cfd58b4943827dca8dc24ff`) and arm64
  `d2d41ea4…` (`d2d41ea491b0ccc30de56cfdf6dcb61ca87700b4d3c574451f9280c88b273b41`). Since 0.3.1
  they are `42af6521…` (`42af65216f18586a9b504844c7a3e8863f18b3eb9459c1f0d82e584a92c7d348`) and
  arm64 `b008a208…` (`b008a2085119931d9d308e06a3921aec67f77fc8238b029c2912c9fe8f5ae785`). Since
  0.3.2 they are `21db8ce0…` (`21db8ce0905ade968a7eda08e7f682269b859388f1f3f83af5311745327cb688`)
  and arm64 `83004951…` (`8300495124bdd5e9518dbde60e53b31a907dd8e5a02a39b7c2f1ecd85f7f1198`).
  Since 0.3.3 they are `a62d9f17…` (`a62d9f17dee0f67afbb723ccf01148e8b7225e013f1a4294d8449ea0663deb80`)
  and arm64 `e264b3ef…` (`e264b3ef7ef6ed17fe33722a001aa3c680447b4ddc4ee8fcce56894e47c2cc2c`).
  Since 0.3.4 they are `64c95b2b…` (`64c95b2bdb7b17c128741630208ae4bb4639d547cc8966212b932f2b4a8aad15`)
  and arm64 `7193e07f…` (`7193e07f743c8b13203c39d81de7d5dfe887b5b9765304b8537c46e40a2ebd17`).
  Since 0.4.0 they are `4907c8fc…` (`4907c8fcc886f0658648e414e3a212c0ee24c1e8a8495a9becbac81e1b6f2e3d`)
  and arm64 `f0a161f6…` (`f0a161f6a21ac92516e2f0cf0258b05c2984ef9c540b631d2de7c4ddb026dc2b`).
  Since 0.4.1 they are `1ea29617…` (`1ea2961772d895b9f7ecb2ea495d8b8805179ec0151834c4950b16eab176a59a`)
  and arm64 `aaf213e6…` (`aaf213e6a2222e2d6781b44af4f94bd0d9383ca194d6257fec92492d1f257494`).
  Since 0.5.0 they are `6b8dbcbb…` (`6b8dbcbb7217aa2764148f8406d4fc66913f54fbc98379339fd8f00b729b169a`)
  and arm64 `c9ec55f0…` (`c9ec55f062ba19a68ef1d224d63baeaf2e9bd12f807612341b04f343789e4fa1`).
  Since 0.6.0 they are `976f1aa0…` (`976f1aa0401fadfda5f23e3865af23729c019389dfb570fe52335518f1a4ad74`)
  and arm64 `d2f62365…` (`d2f6236506cb90254744a306494ef116004515b699f3ac925f0beec8b221f2b6`).
  Since 0.7.0 they are `4dcaa481…` (`4dcaa481d2f0267bfcdc67f287f65503c2c74e79784273e9f430b79515fbf353`)
  and arm64 `b8ff7c7c…` (`b8ff7c7c82a237c5ad7241aedd816df6860974b611ec8abe9171ae922387ea78`).
  Since 0.8.0 they are `4487ef92…` (`4487ef92e80c79983aa5a12b68ddb03af716ab067cc95c17ef5a1a24b36900b2`)
  and arm64 `3a8c8c53…` (`3a8c8c53765136fa9507d8fba8c84dc9bcbfbb10f4cb401fec89f93cdccb3544`).
  Since 0.9.0 they are `e61d4390…` (`e61d43908e6572fd47af0faf773a64cb6480627b3b0346ec7b7118eeb81c4e16`)
  and arm64 `c28f99af…` (`c28f99af65ab5abd7a9a84490d17822b7357f4b54536afd0ab806648c0cdc3ae`).
  Since 0.10.0 they are `6cadc96f…` (`6cadc96f978ac2d756b2995b5be318f38e606824e789aea137a1fae2d77e8d6f`)
  and arm64 `48044eb0…` (`48044eb04ff77286d3edce23f6280194a165ca2c3534154130b6e6abd1376b7f`).
  Since 0.11.0 they are `2eb5503b…` (`2eb5503b15b5e5e16bd5c50ec96241b070eade33f1b7a84899ae8fe287314395`)
  and arm64 `61dabca7…` (`61dabca7019008de2527cdbe83ac1dbe5dc0695642582ca5a91aded9e4f14b90`).
  Since 0.12.0 they are `fcb24728…` (`fcb24728685c4b548f9aa7b9e47a27a5076e12bebe2496067f00d25f93c31a04`)
  and arm64 `42d34565…` (`42d34565b29bc0035bc99634cbf05b45dc7674ef8a2700be1e128b47cebf6d1f`).
  Since 0.13.0 they are `52317863…` (`52317863ee68162147387277ec2625aadd6905cf280cc0affe3a228f58f54ce3`)
  and arm64 `fa98bd81…` (`fa98bd816bad5998c64281c3eb1d5e66c41deabb30a6d4ddaa5db7a45803ffe6`).
  Since 0.13.1 they are `14122795…` (`1412279599f07fc8dbbcca42853e64ec379a4957971ae0b8338bbdeb4cf2b491`)
  and arm64 `3e24befa…` (`3e24befab8cf2dd3dcdd67ea907f13b61346b15d88875af4eb6c1c39ff4340fe`).
  Since 0.14.0 they are `b03bb07d…` (`b03bb07d05a4a532b84e887d3d980911f76e9e2510b3a6ae73e9e5ab97dd04e0`)
  and arm64 `e356b7f5…` (`e356b7f5de2b164febeae22aece5a4a406cb27b4019c7380ad4459fb56538d4c`).
  Since 0.15.0 they are `436b89b3…` (`436b89b3f253c9a3c4e2d8db692f424fef5f6d21f9f1f38495d09a8ab3b1750e`)
  and arm64 `f222cb96…` (`f222cb96813e2efba682df859abf99767ab63c8d10e8eb97775a7eae0fd81500`).
  Since 0.15.1 they are `be06d9a2…` (`be06d9a269fccd1f77bd6a9ce375830c67728bb58f47c8fa01ef406f7feb5498`)
  and arm64 `838546ed…` (`838546ed5d0cf3a41259a9d217e8ceef2a16a9ebacd91deea33cce290397f45f`).
  Since 0.16.0 they are `f8ac8769…` (`f8ac8769be0b161e03b156ed7db6d2d2c35cf8c802c470ae37fcdc173b844d58`)
  and arm64 `95b94d53…` (`95b94d53ddbf41616b87d82f8e2097139d7bb29190e1194afc1f506071b9914b`).
- **Well-known imports:** `hydo/crates/hydo-grpc-gen/src/wkt.pb` holds the descriptors of
  `google/protobuf/*.proto` exactly as protocompile v0.14.1 with protobuf-go v1.35.2 produced them
  for the Go generator (sha256 `f9696902ad5a824e…`), so a schema that imports them is the same
  `desc.pb` as before.

## hydo-read: the in-guest store reader in Rust (Milestone 112)

`hydo/crates/hydo-read` (the program that runs as `hydo-read` and, through a symlink the image
builder makes, as `hydo-check`) is staged into guest images, so its bytes are part of their
fingerprints. It keeps its own Cargo workspace and `Cargo.lock` (it is not a member of the
repository's workspace), so no dependency update elsewhere changes it. The pins:

- **Compiler:** Rust 1.90.0 (`cargo +1.90.0`, the workspace's toolchain) with the targets
  `x86_64-unknown-linux-musl` (hvx guests) and `aarch64-unknown-linux-musl` (Mac guests), linked
  by Rust's own `rust-lld` with the targets' self-contained musl and `+crt-static`; no C compiler.
- **Crates** (all pure Rust, pinned by the crate's `Cargo.lock`, built with `--locked`): flate2
  1.1.10 with miniz_oxide 0.9.1 (gzip), snap 1.1.2 (snappy), lz4_flex 0.11.6 (LZ4 frames), ruzstd
  0.7.3 (zstd), sha1 0.10.7, sha2 0.10.9, md-5 0.10.6 and hmac 0.12.1 (MySQL and PostgreSQL
  authentication), rsa 0.9.10 with rand_core 0.6.4 (the RSA path of MySQL's
  caching_sha2_password). The store protocols themselves are written in the crate.
- **Build:** `hydo/crates/hydo-read/build.sh [x86_64|aarch64|all] [OUTDIR]` writes
  `build/hydo-read` and `build/hydo-read-arm64`. It remaps the checkout path and `$CARGO_HOME`,
  so the bytes do not depend on where the tree or the crate cache lives (checked: two
  directories, two cargo homes, the same bytes).
- **The build host matters.** Cargo puts the output of `rustc -vV`, which names the host
  triple, into every crate's `-C metadata`, so the symbol hashes, and with them the bytes, depend
  on the kind of host that compiles. The values for commit `c93657c`:

  | target | built on | size | sha256 |
  |---|---|---|---|
  | x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine, `~/hydo-rust`) | 1,389,016 | `6445237458633ef4df3622d3fcbaaa77cb15455cae53bddec06aa73f704734eb` |
  | x86_64 | aarch64-apple-darwin (the Mac) | 1,389,024 | `2b4d6a62805ac8fce66c92dc66b417e1a0a02e24877f878cc126b7b9ed47fd4d` |
  | aarch64 | aarch64-apple-darwin (the Mac) | 1,159,720 | `88576fa899570cc7f826a7e05f701f0aa3245cdd3f8be4f4adea8367d9b8842e` |

  The x86_64 images of Milestone 112 carry the first, the Mac images the third. The Go program
  it replaced was 10.3 MB, and nixpkgs Go and upstream Go built different bytes of it (M96).

## hydo-drive: the ready-made client of `hydo onboard --auto` (Milestone 402)

`hydo/crates/hydo-drive` (docs/design/auto-onboard.md) is staged into an image only when a
command or a folder file names `hydo-drive`, so its bytes are inside those images' fingerprints
and no other image. It has its own Cargo workspace and lock file and no dependency outside the
standard library. It builds with `hydo/crates/hydo-drive/build.sh [x86_64|aarch64|all] [OUTDIR]`
(Rust 1.90.0, both musl targets, rust-lld, through `rustc-stable` as hydo-sql does) into
`build/hydo-drive` and `build/hydo-drive-arm64`, the names `hydo-build` looks for
(`HYDO_DRIVE_BIN`, `HYDO_DRIVE_BIN_ARM64`). Both releases ship `guest/hydo-drive` since 0.10.0,
pinned in `guest-programs.sha256` with the values for Milestone 402 below (its own version 0.1.0
keeps its bytes when hydo's version changes; 0.10.0's re-pin built both again on this Mac and the
x86_64 one on the bare-metal machine, with the same bytes):

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | aarch64-apple-darwin (the Mac) and x86_64-unknown-linux-gnu (the bare-metal machine): the same bytes | 593,344 | `26134562fe7e776062316c4ca71aed250e4aaeb6d55e4cbb4ba84f203a1c45be` |
| aarch64 | aarch64-apple-darwin (the Mac) | 517,632 | `5c7f049e15ef15dfd73fbd0d67df365c8424a7517373ff6806adbdb9d7ac6b54` |

Milestone 427 (tentative number) added the drivers for NATS, S3, Kafka and signed-in web apps,
which changed both programs. `guest-programs.sha256` of both releases pins the new values. Each
was built on this Mac and on the bare-metal machine, with the same bytes on both:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | aarch64-apple-darwin (the Mac) and x86_64-unknown-linux-gnu (the bare-metal machine): the same bytes | 720,000 | `3ae771fd06b30690e6dded00b7f8197ed1dbc816fa60f3c56ccc604723d8c76e` |
| aarch64 | aarch64-apple-darwin (the Mac) and x86_64-unknown-linux-gnu (the bare-metal machine): the same bytes | 615,936 | `5caafbb8e4b0fa905f59456535531062721350706a0c0c31aa2695b2607a81dc` |

Milestone 429 (tentative number) added the lists, the partial updates with their aggregates,
the jobs and the documented losses (`src/json.rs`, `src/ops.rs`), which changed both programs
again. `guest-programs.sha256` of both releases pins the new values. Each was built on this Mac
and on the bare-metal machine, with the same bytes on both:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | aarch64-apple-darwin (the Mac) and x86_64-unknown-linux-gnu (the bare-metal machine): the same bytes | 908,624 | `b3be2efbca97de84bcaee6fb8d334f55048e8a1d9bbd2232d697624dfc25ef85` |
| aarch64 | aarch64-apple-darwin (the Mac) and x86_64-unknown-linux-gnu (the bare-metal machine): the same bytes | 764,296 | `e31373ee15f828a7ea169056d4322fd60e35aef6d4cc26b8486da6940585dfd8` |

The images whose commands call `hydo-drive` get other fingerprints from these bytes on. Open item
105 lists them for the next re-recording pass.

Milestone 434 (tentative number) added the sign-in whose answer fills named headers (`token json
<path> as <Header>`, several lines for several headers), which changed both programs again.
`guest-programs.sha256` of both releases pins the new values. The bare-metal machine built both;
this Mac had too little free disk to build the aarch64 one, so its second build on the Mac is
still to do before the release:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine) | 912,880 | `813a5a64d58ae85a5d03da956594a8c427b95b3323147c0d28c98c5bb5a965c5` |
| aarch64 | x86_64-unknown-linux-gnu (the bare-metal machine); the Mac's build is to do | 769,096 | `8b1669d582727fcda410673d62ca3cb59deeec1f924c022fdd6a2ced23826108` |

Milestone 437 (tentative number) added the request body after `form`, sent as
`application/x-www-form-urlencoded` (Vaultwarden's sign-in), and the read-back through the list
of an item that its read by id cannot judge, which changed both programs again.
`guest-programs.sha256` of both releases pins the new values. The bare-metal machine built both
(`build.sh all`); the Mac's second build of the aarch64 one is to do before the release:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine) | 920,592 | `31ea23bb8be34b84f46ca9da0cfd510ae91de0b54731d27b72b70d07c7cf5db8` |
| aarch64 | x86_64-unknown-linux-gnu (the bare-metal machine); the Mac's build is to do | 774,080 | `739f0d3e69c6d410a287d2835076b41654622922131e69d9901e1b295473bfbf` |

Milestone 445 (tentative number) added a login that answers a redirect with its cookie
(Listmonk's form) and `kill`, `stop` and `restart` in a `documented` line (ntfy), which changed
both programs again. `guest-programs.sha256` of both releases pins the new values. The bare-metal
machine built both (`build.sh all`); the Mac's second build of the aarch64 one is to do before
the release:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine) | 922,768 | `abe63d48c9d0dc69854c5e1a415f67038b053acb5762cacac5274dd41eceb19d` |
| aarch64 | x86_64-unknown-linux-gnu (the bare-metal machine); the Mac's build is to do | 775,408 | `2678b4500cab905f3c3fd3ebe8dd080521ba29795782d90e7cd2d87a430fb15e` |

Milestone 493 (tentative number) added the `firstuser` line, several `login` lines as
alternatives, `token auto` and the read by `POST` with a body. Milestone 496 (tentative number)
added the `keep` line after a `firstuser` line, which keeps a field of its answer for the next
`firstuser` body (a setup token), and leaves out a `firstuser` line whose kept names have values.
A write's id from `sid json <path>` is the answer's own field at that path first, then the first
field of that name. Each changed both programs again. Milestone 493's own build (`ebeaa5ea…` for
x86_64, `2cc357b3…` for aarch64) was never released. Milestone 496's build is the one that
`guest-programs.sha256` of both 0.14.0 releases pins: `63a44a1f…` for x86_64 (945,392 bytes) and
`001b6b82…` for aarch64 (791,744 bytes). The bare-metal machine and this Mac each built both
(`build.sh all`), with the same bytes on both.

Milestone 503 (tentative number) puts the kept names into a `login` request's path and body, and
keeps a field of a `4xx` answer of a `firstuser` request when a `keep` line names it. Both
programs changed again. This Mac built both (`build.sh all`), and a GitHub runner built the x86_64
program to the same bytes (run 51006636831). `guest-programs.sha256` keeps 0.14.0's values until
the 0.15.0 release commit, which ships this build and pins the values below:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | aarch64-apple-darwin (the Mac) and x86_64-unknown-linux-gnu (a GitHub runner): the same bytes | 947,056 | `9644222987f4870a285515ce5183d88f9ac153b04b9f0c492f1bb0e343ef903d` |
| aarch64 | aarch64-apple-darwin (the Mac) | 792,864 | `fc228ea3d38ad99456871519672159997d39293d9ebdde0a1eaea644750e4a0a` |

Milestone 521 (tentative number) makes the workload's commands write the kept names that the run's
`$HYDO_OUTCOMES` lacks into it, so that a power cut carries them without `test.first_records`.
The check `serves` sends a setup request again for a kept name that no file has. Milestone 523
(tentative number) fails a write whose `2xx` answer refuses it in its body, and names an install
page. Both programs changed again. Each milestone's own build was never pinned: Milestone 521's
was `f69ecb27…` for x86_64 and `92950e0f…` for aarch64, and Milestone 523's x86_64 one was
`619ce513…`. At the merge of both (merge batch 10, the tree of commit `bbc261492`), the
bare-metal machine and a GitHub runner (run 51234969088) each built both programs (`build.sh
all`), with the same bytes on both. `guest-programs.sha256` of both 0.15.0 releases pins these
values instead of Milestone 503's, and the 0.15.0 version commit's build on the bare-metal machine
gave the same bytes:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine and a GitHub runner): the same bytes | 975,152 | `ca6c5d5adc5e733d6d86b887cc0b6b6549338e5ed9bbb0aed4644b0f59da3e2b` |
| aarch64 | x86_64-unknown-linux-gnu (the bare-metal machine and a GitHub runner): the same bytes | 812,040 | `06bc38050ce48e72d3bfac97c130df23bf34925a80dfc25c9c5f69bf87543508` |

Milestone 545 (tentative number) judges a read that ends before its length and follows a
redirect, and Milestone 550 (tentative number) lets a session header take the place of the plan's
header of the same name. Both changed the programs, and each waited for the re-pin after 0.15.1.
At the epoch 11's pass (Milestone 553, tentative number; the tree of commit `0c4db90d1`) the
bare-metal machine built both programs twice, in two copies of the tree at two paths, and a GitHub
runner (run 51716269384) built them once, with the same bytes all three times. These values
replace merge batch 10's for the 0.16.0 release; `guest-programs.sha256` of both releases takes
them in the 0.16.0 version commit, and that commit's build on the bare-metal machine gave the same
bytes:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine twice and a GitHub runner): the same bytes | 992,400 | `d2172da51cd5f8c12f005ec345a2e14683f6a579d0452f2169ca756224f94f25` |
| aarch64 | x86_64-unknown-linux-gnu (the bare-metal machine twice and a GitHub runner): the same bytes | 825,048 | `c851dd350741be533c8d87a934d91b50c035600abd30be5452b8648e96e56e3c` |

Milestone 571 (tentative number) added the consistency workload of an HTTP API (`hydo-drive api`
and `hydo-drive api-final`, `src/api.rs`), its plan lines (`update`, `delete`, `field`,
`version`, `consistency`), and the outcomes lines `&<object>~<id> api` and `apidel`, which the
read-back leaves out. Both programs changed. The change waits for the re-pin at the epoch 12, so
`guest-programs.sha256` keeps the epoch 11's values. The bare-metal machine built both
programs of the branch's last commit (`build.sh all`): x86_64 1,087,184 bytes, `cde404462c64dae6…`,
and aarch64 896,080 bytes, `830e248de7ce1895…`. The milestone's runs used the x86_64 build
`2e9f18ef39a3280e…` of an earlier commit. Since that build, an update also checks the deletes of
other sessions (`apidel` in `$HYDO_OUTCOMES`), which matters only when two sessions run at once,
and two comments grew.

Milestone 575 (tentative number) added the request steps of a recorded session
(`src/steps.rs`). They are a `firstuser` request that answers with a redirect, `token json <path>
as <Header> <Scheme>`, and a header with a kept name. They also are the `csrf` line with
`{csrf}`, and multipart bodies on `login`, `firstuser` and `setup` lines. Both programs changed. The change waits for the re-pin at the
epoch 12, so `guest-programs.sha256` keeps the epoch 11's values. The bare-metal machine built
both programs of the branch's code commit (`build.sh all`), and an earlier `build.sh x86_64`
gave the same x86_64 bytes. The milestone's proof runs used that x86_64 build (`HYDO_DRIVE_BIN`):

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine, twice) | 1,129,808 | `1070ef5f577656f8f31e09aab6827f2f45b4512bcac194321d4cd176da283561` |
| aarch64 | x86_64-unknown-linux-gnu (the bare-metal machine) | 929,744 | `b1c7b7e9b234ff452ab9ae077e7894bdf3302421cae21d6ccd8f4810677d2f56` |

Merge batch 22 put the changes of Milestones 566, 571 and 575 (tentative numbers) into one tree,
the tree of commit `3f6a4cafe`. The bare-metal machine built both programs of that tree twice, in
two copies of the tree at two paths (`build.sh all`), and both builds gave the same bytes. These
values are the candidate for the re-pin at the epoch 12. Until that pass, `guest-programs.sha256`
of both releases keeps the epoch 11's values (`d2172da5…` and `c851dd35…`), so no recorded image
moves:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine, twice): the same bytes | 1,227,184 | `f72e324a5eb16f744f3328e7a22d575ae6c3be27f65b939935910b27d6401107` |
| aarch64 | x86_64-unknown-linux-gnu (the bare-metal machine, twice): the same bytes | 1,002,248 | `036161df86074845b8aaea0e90ea5b377001e03e0ef7624318aec5ba56ca283c` |

At the epoch 12's pass (Milestone 578, tentative number; the tree of commit `47c8157d5`, whose
hydo-drive sources are those of `3f6a4cafe`) a GitHub runner (run 52875818274) built both
programs once, and the bare-metal machine built them twice, in two copies of the tree at two
paths. All gave the candidate's bytes. `guest-programs.sha256` of both releases pins them from
0.17.0 on:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine four times and a GitHub runner): the same bytes | 1,227,184 | `f72e324a5eb16f744f3328e7a22d575ae6c3be27f65b939935910b27d6401107` |
| aarch64 | x86_64-unknown-linux-gnu (the bare-metal machine four times and a GitHub runner): the same bytes | 1,002,248 | `036161df86074845b8aaea0e90ea5b377001e03e0ef7624318aec5ba56ca283c` |

## hydo-sql: the ready-made SQL workloads and checks (Milestone 182)

`hydo/crates/hydo-sql` (the program `hydo sql-gen`'s commands call; docs/design/workloads.md) is
staged into an image only when a command or a folder file names `hydo-sql`, so its bytes are
inside those images' fingerprints. Like hydo-read it keeps its own Cargo workspace and lock file
(started from hydo-read's: the same versions of the same crates, no other crate) and builds with
`hydo/crates/hydo-sql/build.sh [x86_64|aarch64|all] [OUTDIR]` (Rust 1.90.0, both musl targets,
rust-lld, the checkout path and `$CARGO_HOME` remapped; since 0.3.0 through `rustc-stable`,
below) into `build/hydo-sql` and
`build/hydo-sql-arm64`, the names `hydo-build` looks for (`HYDO_SQL_BIN`, `HYDO_SQL_BIN_ARM64`).
Its build script copies hydo-read's `pg.rs`, `mysql.rs` and `check.rs` into the build (their
`//!` lines blanked, so line numbers stay), so a change of those three files changes hydo-sql's
bytes too, while hydo-read's own bytes stay untouched by hydo-sql. As for hydo-read, the build
host's kind is in the bytes. The values for Milestone 182:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | aarch64-apple-darwin (the Mac; built twice, the same bytes) | 1,716,032 | `0bb5bc8fc29b0adb9879bcd687a2b50e92edbef3e6cd6a63752555afadb6348d` |
| aarch64 | aarch64-apple-darwin (the Mac) | 1,414,240 | `5e5544d679f1e4a6642b0b97af7265141702120ccba6e0a48c7f010abb695228` |

The images of `examples/libsql-replica` and `examples/postgres-sql` in their RESULTS.md carry the
first. Both releases ship `guest/hydo-sql` since 0.3.0, pinned in `guest-programs.sha256`.

**The checkout path was in its bytes until 0.3.0.** Cargo's `-C metadata` hashes the path of the
path dependency `hydo-read` (as for rust-kv, docs/OPEN-ITEMS.md open item 24), so the same commit built in
two checkouts gave two programs: the Linux release built in a new tree did not give the bytes of
the same commit built in another tree, and the Milestone 182 values above are those of one
checkout. Since 0.3.0 `build.sh` uses the gRPC client's recipe (`hydo/grpcgen/rustc-stable` as
`RUSTC_WRAPPER`, which replaces `-C metadata` with a hash of what each crate is, and
`hydo-elf-comment` for the linker's line): two checkout paths give the same bytes (checked on this
Mac and on the bare-metal machine). The kind of building host is still in the bytes (a Mac's and a
Linux machine's x86_64 builds differ; the cause was not looked for), so, as for hydo-read, the Linux
release pins the bare-metal machine's x86_64 build and the Mac release the Mac's arm64 build:

| target | built on | size | sha256 |
|---|---|---|---|
| x86_64 | x86_64-unknown-linux-gnu (the bare-metal machine; the Linux release's) | 1,715,936 | `348af8b37a12be72344ec6ea96ef19e9d4dd6977138b328704c8f867b592626b` |
| x86_64 | aarch64-apple-darwin (the Mac) | 1,715,936 | `4954b75f183f74efc07c25ea6d5fbcca088acd9a4d2bf438d8cf26528afa2d02` |
| aarch64 | aarch64-apple-darwin (the Mac; the Mac release's) | 1,414,144 | `3e8cd4fa8073f94b7e21e4cd4cb5d53c4f719b83791ac897f0ec86b54da45587` |

## hydo-agent: the guest agent (Milestone 117)

`hydo/crates/hydo-agent` is the program that will run as the guest's first process under host
control (docs/design/guest-control.md). Its bytes will be inside guest images, so they are pinned
here. It keeps its own Cargo workspace and `Cargo.lock` (not a member of the repository's
workspace) and depends only on `libc` 0.2.191 and the protocol crate `hydo-agent-proto`, which
has no dependencies.

- **Compiler:** Rust 1.90.0 (the repository's `rust-toolchain.toml`) with the targets
  `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`, linked by `rust-lld` with
  `+crt-static` (`.cargo/config.toml`); no C compiler. Profile: `opt-level = "s"`, LTO, one
  codegen unit, symbols stripped, `panic = "abort"`.
- **Build:** `hydo/crates/hydo-agent/build.sh [x86_64|aarch64|all] [OUTDIR]` writes
  `hydo-agent` and `hydo-agent-arm64`. It uses Milestone 113's recipe: rustc runs through
  `hydo/grpcgen/rustc-stable` (a host-independent `-C metadata`; the tree and `$CARGO_HOME`
  remapped to `/hydo` and `/cargo`), and `hydo-elf-comment` sets the `.comment` linker line to
  `Linker: LLD`. So the bytes do not depend on the build host, the tree's path or the crate cache.
- **Pinned (Milestone 140; hydo-agent 0.3.0 with the host-call port, hello feature `hostcall`,
  built in Milestone 138):** the same bytes from this Mac and from the bare-metal machine
  (M138 in `~/hydo-mod`; M140 again on this Mac and in `~/hydo-nixb` on the bare-metal machine, each with the
  pinned Rust 1.90.0):

  | target | size | sha256 |
  |---|---|---|
  | x86_64 (`ELF 64-bit LSB pie executable, static-pie linked`) | 668,896 | `398f297e7425768a6175e58d27eca00d417fec25f0fb8b48842bcbbb53fdb8a6` |
  | aarch64 (`ELF 64-bit LSB executable, statically linked`) | 566,800 | `099e54440e04a89798efc5755a73a181c87aa0731f10129bc146f53de9432e87` |

  The aarch64 agent never takes the port (the Mac engine has none). Every agent image built since
  M140 carries these bytes; an image built before (0.2.0, below) still runs, and stays on the
  serial line because its agent does not know the port.

  Before (Milestone 127, hydo-agent 0.2.0 with every child started with an empty signal mask;
  the version string is unchanged, so the recorded native transcripts still replayed; the same
  bytes from this Mac and from the bare-metal machine): x86_64 668,032 bytes
  `b72c5caa38484202541d2a2272726e06ffea674991df7a968fd270894f12239d`, aarch64 566,528 bytes
  `340a1eec749909a65f8fb8990629c36108b9bc8d91b997e6a000d601c21013d9`; every image built by
  Milestone 136 carries these.

  Before (Milestone 131, hydo-agent 0.2.0 with the freeze's `netns` field, feature
  `freeze-netns`; children inherited the agent's blocked SIGCHLD, so a shell's `wait` for a
  background job never returned): x86_64 667,904 bytes
  `1f517e04f837658a0f0fb85b0077d29b491d10eca75c2529ba0e67944ad24422`, aarch64 566,448 bytes
  `585f0bdb8cf1d03a3e95d0c8844e85617515939f42d1fe76d02fe8d2c7d72d30`.

  Before (M117, hydo-agent 0.1.0, the same from the Mac and from Linux): x86_64 665,632 bytes
  `ff7652a171f40c80f83c2c6ee871331f046b7c2953faf25e40505bbb12f2a16c`, aarch64 564,768 bytes
  `6a3ea9f8c80e972abda55a58e05fee9de0b7355b3a27f5ae7a8bb560d2f6fac1`; every agent image built
  before M131 carries these, and the host refuses an F= with `network: bridge` on such an image
  with a message (its hello has no `freeze-netns`).

  The C freeze helper it can stand in for (`hydo_fc`, pinned musl gcc) is 68,504 bytes.
- **In images (Milestone 121; every image since Milestone 136):** `hydo-build` stages exactly
  these bytes as the image's first process and refuses another build of the agent (`HYDO_AGENT_UNPINNED=1` stages it
  with a warning, for work on the agent). The two sha256 values are also in
  `hydo/crates/hydo-build/src/agent.rs` (`AGENT_SHA256_X86_64`, `AGENT_SHA256_ARM64`); a new agent
  changes this table and those constants together, and every agent image's bytes with them.

## The sources archives (Milestone 158)

Every source archive the releases' sources archives include is pinned by sha256 in
`hydo/dist/<platform>/third-party.json` (the component lists; `hydo-release`, docs/RELEASING.md).
They were obtained on the bare-metal machine in Milestone 158, with its Nix and the pinned
nixpkgs (NixOS 24.05 at `89c49874`):

- the source archives and fetched patches of every Nix-built component: the fixed-output inputs
  of each package's derivation, realised by Nix (most from cache.nixos.org); a fixed-output
  directory (a GitHub archive nixpkgs unpacks) is packed as a `.tar.gz` with GNU tar, sorted,
  time 1, owner 0:0 and `gzip -n -9`, named `<name>-<version>.tar.gz`;
- the guest kernel's configuration as nixpkgs generated it, `linux-6.6.35-nixpkgs.config`
  (`974062fc…`, the output `nqw0fhjq…-linux-config-6.6.35` read from cache.nixos.org);
- the nixpkgs tree itself, `nixpkgs-89c49874fb15.tar.gz` (`e168ee61…`, the store path
  `f0ddmw6s…-source` packed the same way);
- from upstream: `busybox-1.37.0.tar.bz2` (`3311dff3…`, equal to busybox.net's `.sha256`),
  `musl-1.2.6.tar.gz` (`d585fd3b…`) and the Arm GNU Toolchain 13.3.Rel1 source snapshot
  `arm-gnu-toolchain-src-snapshot-13.3.rel1.tar.xz` (`8fd5babb…`, 311,296,788 bytes, equal to
  Arm's `.sha256asc`; it holds glibc 2.38 and GCC 13.3.1, whose libraries `guest/hydo_fc` of the
  Mac release links statically).

`hydo/dist/fetch-sources.sh` fetches them again the same way (every file checked by its sha256).
Checked in Milestone 158: the guest kernel `guest/bzImage` (`0a9ede35…`) and its modules are
nixpkgs's `linux_6_6` output (`rp8637p7…-linux-6.6.35`) byte for byte. Two store paths of the
Linux release come from a newer nixpkgs revision, not the pinned one: busybox 1.37.0
(`ahw5fkq0…`) and musl 1.2.6 (`0nlqfwsn…`), both substituted from cache.nixos.org.

**Their revision, recovered (Milestone 158 addendum).** It was not recorded when the store paths
were fetched. The build machine still has the busybox deriver
(`rnr9smwj…-busybox-static-x86_64-unknown-linux-musl-1.37.0.drv`), and its Nix fetcher cache
(`~/.cache/nix/fetcher-cache-v1.sqlite`) shows the nixpkgs tree `f13ff45afd1bb73e640eaa08a7066dbed07e3238`
(nixpkgs 26.11 pre-release) fetched 22 minutes before the busybox store path was registered. On
the bare-metal machine, evaluating that tree (Nix 2.18.9, `--readonly-mode`) for x86_64-linux
gives `pkgsStatic.busybox` = exactly that deriver and `ahw5fkq0…`, and
`pkgsStatic.stdenv.cc.libc` = `0nlqfwsn…` (musl 1.2.6). The Linux sources archive now includes:

- `nixpkgs-f13ff45afd1b.tar.gz` (`367a6939…`, the tree `cc7ff4ys…-source` that
  `builtins.fetchTarball` makes from GitHub's archive of the revision, packed as above);
- `busybox-1.37.0-nix-recipe.tar.gz` (`50de4f0d…`, 1,084,154 bytes), busybox's whole derivation
  closure instantiated from that tree: `derivations.json` (`nix derivation show -r`, byte-identical
  to the build machine's output for its own deriver), the 679 `.drv` files (busybox, musl 1.2.6,
  GCC 15.3.0, binutils 2.46 and the stdenv bootstrap) and the 185 non-derivation inputs (builder
  scripts, setup hooks, nixpkgs's local patches such as `busybox-in-store.patch`);
- busybox's four fetched patches as nixpkgs's `fetchpatch` produced them
  (`busybox-1.37.0-CVE-2023-39810.patch` `a4e0116c…`, `…-CVE-2026-26157_CVE-2026-26158.patch`
  `32c9bdb0…`, `…-CVE-2026-26157_CVE-2026-26158-2.patch` `828fca1d…`,
  `busybox-1.37-fix-syslogd.patch` `35945cb4…`) and Debian's packaging for its udhcpc script
  (`busybox-debian-1.30.1-6.tar.gz` `1fb76956…`, the same file as the Mac's).

`fetch-sources.sh` makes each of them again (`nix-pack:` with `fetchTarball`, `nix-recipe:`,
`nix-in:`); two runs gave the same bytes. Every other Nix store path of both lists (58 attribute
entries) evaluates from the pinned nixpkgs to the recorded output, with two corrections to the
lists: the bootstrap GCC's `xgcc-13.2.0-libgcc` (`nda0h04b…`) is the pinned tree's
`stdenv.__bootPackages.stdenv.__bootPackages.stdenv.__bootPackages.stdenv.cc.cc` (now its own
entry), and the Mac list's util-linux path lacks its `-bin` suffix (`y065hayr…-2.39.4-bin`;
left until the Mac release is rebuilt, docs/OPEN-ITEMS.md open item 44).

## The KVM engine's guest kernel (Milestone 159)

`bzImage-kvm` is the x86_64 guest kernel of the KVM engine (`hydo/crates/hydo-kvm`,
docs/design/kvm-engine.md): Linux 6.6.35 from kernel.org (`linux-6.6.35.tar.xz`, sha256
`fce3ee728712ed063aa8c14a8756c8ff8c7a46ba3827f61d2b04a73c7cf5dd9e`, the Mac netns kernel's
tarball) with `hv/kvm/linux/hydo-kvm-guest.patch`, allnoconfig plus `hv/kvm/linux/hydo-kvm.config`,
built by `hv/kvm/linux/kernel.nix` with the pinned nixpkgs (NixOS 24.05 `89c49874`,
`/nix/store/f0ddmw6s86y567yg06h5019z72szbzch-source`): its gcc 13.2.0, binutils, bc, bison, flex,
perl, python3 and elfutils. `hv/kvm/linux/build-kernel.sh` runs it (`nice -n 19`, `JOBS=8`;
`CHECK=1` rebuilds it with `nix-build --check`, which fails unless the bytes are the same).

| file | sha256 |
|---|---|
| `bzImage-kvm` | `d50fbc67261a2544404d7a5f3e7a79cabe3b0a2e1f455158ccc5369d878d6207` |
| `bzImage-kvm.config` | `412c482c740b37f05c68d951b0b358775d4f72cb54b1e1948eaf7c6a81f564e5` |

Proof (Milestone 159): `nix-build` and `nix-build --check` on the build machine (sandboxed), the
same bytes; the store path is `7hqyd9n0…-hydo-kvm-guest-kernel-6.6.35`; the RDTSC audit of its
`vmlinux` (`hv/kvm/linux/audit-rdtsc.sh`) lists the same 10 sites as before. The pin before it,
`319b234edf4c74ab1983928c133a27b105e2a7bad36a12f4470e8f554b987e48` (store path
`5kp5mg03…`, the recipe without M159's accessed-bit flush), was built the same way, and the
bare-metal machine's single-user Nix (no sandbox) built that store path with the same bytes (as
it did for the two earlier versions of the recipe, `c35de6f1…` and `1b4939d6…`); M159 rebuilt it
from the transplanted recipe with `nix-build --check`, the same bytes again. The current pin was
not built on the bare-metal machine. Since Milestone 172 it is an asset of the Linux release (`guest/bzImage-kvm` in
`hydo/dist/linux/assets.sha256`); the release builds took it from the build machine's store path
`7hqyd9n0…` (sandboxed Nix), whose bytes are the pin. The recipe has no build-id notes (the
kernel's and the vDSO's): with them, a build outside Nix's sandbox on the bare-metal machine gave
the vDSO another build-id (20 bytes of `raw_data` in `.rodata`), and the kernel's own build-id was
computed before `scripts/sorttable` sorted its tables. A `--check` rebuild outside the sandbox
still differed once in the compressed payload of `bzImage` (with equal `vmlinux` bytes): pin with
a sandboxed Nix. The sha256 is recorded in
`hydo/crates/hydo-kvm/src/kernel.rs` (`KERNEL`), paired with the hvx guest kernel an image records
(`0a9ede35…`).

### The build for several virtual CPUs

`bzImage-kvm-smp` (Milestone 219) is the same kernel for the KVM engine with several vCPUs
(docs/design/kvm-vcpus.md). `hv/kvm/linux/kernel-smp.nix` builds it as an override of
`kernel.nix`, which does not change, so `bzImage-kvm` keeps its pin. It adds
`hv/kvm/linux/hydo-kvm-smp.patch` after `hydo-kvm-guest.patch`, and `hydo-kvm-smp.config` on top
of `hydo-kvm.config` without that file's `CONFIG_SMP` and `CONFIG_X86_X2APIC` lines. `SMP=1 sh
hv/kvm/linux/build-kernel.sh` runs it.

| file | sha256 |
|---|---|
| `bzImage-kvm-smp` | `b40b2711a845dcf8622bf5230e0cb4d775b27ad2c297b16b0e5a8d631e23aac3` |
| `bzImage-kvm-smp.config` | `d630f99e35d0a8ad16c97026ec2161077042c2e6d78ccf8a2896f794f397bc43` |

Proof: the store path is `r23ms6f5…-hydo-kvm-guest-kernel-smp-6.6.35`. Three GitHub runners
(AMD EPYC 9V45 and two EPYC 7763) each built it twice with a multi-user Nix 2.18.9, which builds
in a sandbox: `nix-build`, then `nix-build --check`. The six builds gave the same bytes (run
https://github.com/kakoc/hydo/actions/runs/43496814855). The bare-metal machine's single-user Nix
built the same store path with the same bytes before. The RDTSC audit of its `vmlinux` lists the
UP kernel's 10 sites and no RDTSC, RDTSCP, or RDPID.

The first pin, `a43b7bc3…` (store path `8h1y87ik…`), let the other CPUs run user code without
CR4.TSD, so a program's RDTSC there read the host's TSC (Milestone 219, "The determinism bug").
Since then `hydo-kvm-smp.patch` sets TSD again in `cpu_init()`; the config did not change. The sha256 is recorded in
`hydo/crates/hydo-kvm/src/kernel.rs` (`KERNEL_SMP`). Since 0.3.2 it is an asset of the Linux
release (`guest/bzImage-kvm-smp` in `hydo/dist/linux/assets.sha256`), taken from the bare-metal
machine's store path `r23ms6f5…`, whose bytes are the pin. In a tree, put it in
`hv/kvm/linux/out/` or `build/`, or name it with `HYDO_KVM_KERNEL`.

## The guest kernels with cgroups (Milestone 234, the fingerprint epoch 3)

An image built at the fingerprint epoch 3 or later boots a guest kernel with cgroups on the Mac
and KVM engines, so that a pause of threads runs there (docs/design/guest-cgroups.md). The four
kernels are the four above with the lines of `hv/kvm/linux/hydo-kvm-cgroups.config` (the same
lines as `hv/hvm/explore/hvm-cgroups.config`) added to their lists. The kernels above stay pinned
for the images built before.

The Mac kernels are built with `hv/hvm/explore/build-guest-cg.sh`, from the inputs of
"Mac guest kernel for service networks" above: kernel.org's `linux-6.6.35.tar.xz` and the Arm GNU
Toolchain 13.3.Rel1, both checked by sha256. `NETNS=0` gives `Image-explore-cg` from
`Image-explore`'s list, and `NETNS=1` gives `Image-explore-netns-cg` from `Image-explore-netns`'s
list. On the bare-metal machine each was built twice, in two directories, with the same bytes:

| file | bytes | sha256 |
|---|---|---|
| `Image-explore-cg` | 6,801,416 | `84ea22e8ee85b59c91f07405ee0b48cc7758b1815c26b8174a447f708430b0f9` |
| `Image-explore-cg.config` | 51,467 | `ec618069b851048e92f59ea3ff3ecfd49b9c0d96c86d944aff77d9cc1bfcd8e4` |
| `Image-explore-netns-cg` | 7,411,720 | `603633696d91eea958a2a5818e4c54413a81befa78bc339b6d867b89113ef6a9` |
| `Image-explore-netns-cg.config` | 55,939 | `1cff509d0edf5f4a71dda470f1d5194293e4b9622f6c4b56528ea35427ab5798` |

The `.config` of `Image-explore-netns-cg` differs from `Image-explore-netns`'s in five lines: the
four of the list and `CONFIG_SCHED_MM_CID=y`, which Kconfig turns on by itself with cgroups.
`Image-explore` itself was built with nixpkgs' aarch64 cross gcc, so `Image-explore-cg` also has
another compiler than its predecessor. The sha256 values are in `hydo/crates/hydo-image/src/kernels.rs`
(`ARM64_KERNEL_CG`, `ARM64_NETNS_KERNEL_CG`) and in `hydo/dist/mac/assets.sha256`. In a tree, put
them in `hv/hvm/explore/out/`.

The KVM kernels are built by `hv/kvm/linux/kernel-cg.nix` with the pinned nixpkgs: `CGROUPS=1 sh
hv/kvm/linux/build-kernel.sh` gives `bzImage-kvm-cg`, and `CGROUPS=1 SMP=1` gives
`bzImage-kvm-smp-cg`. The recipe appends the list to `kernel.nix`'s or `kernel-smp.nix`'s and
changes neither, so `bzImage-kvm` and `bzImage-kvm-smp` keep their pins.

| file | bytes | sha256 |
|---|---|---|
| `bzImage-kvm-cg` | 3,159,040 | `f0e2d441f334437fa4a5053645dd21057cba4843d890b7d9fda90f7be50da9bc` |
| `bzImage-kvm-cg.config` | 51,561 | `227705d99ca5f6afcd6977acd1fcc5e96f3a2b3b2b2babf2362b3277c82db10b` |
| `bzImage-kvm-smp-cg` | 3,412,992 | `f24a52e3f76c782b4bb559bb5d47d3e1acce8c8e862aa8201268abeccb8c1f01` |
| `bzImage-kvm-smp-cg.config` | 52,869 | `20942c75229e56cba7fbee8dcfd6c12a7994094931756f3f51f323f2981a67c1` |

Proof: the store paths are `0wznmb49…-hydo-kvm-guest-kernel-cg-6.6.35` and
`ifwl96cx…-hydo-kvm-guest-kernel-smp-cg-6.6.35`. A GitHub runner built each with a multi-user Nix
2.18.9, which builds in a sandbox: `nix-build`, then `nix-build --check`, the same bytes (run
43587372581). The bare-metal machine's single-user Nix, outside a sandbox, built the same bytes
first. There a `nix-build --check` of each gave the same `vmlinux` and `.config` but another
`bzImage` (`00a295c2…` and `333c1d4b…`), as Milestone 159 saw outside the sandbox. The sha256
values are in `hydo/crates/hydo-kvm/src/kernel.rs` (`KERNEL_CG`, `KERNEL_SMP_CG`) and in
`hydo/dist/linux/assets.sha256`. In a tree, put them in `hv/kvm/linux/out/` or `build/`.

## The guest kernels for containers (Milestone 256)

An image whose manifest says `guest.kernel: containers` boots a variant of the guest kernel with
what containers and Kubernetes need, on the Mac and KVM engines (docs/design/k3s-in-guest.md).
hvx's kernel does not change. Each variant takes the list of a kernel with cgroups above, drops
the options that its own list names, and appends that list: `hv/hvm/explore/hvm-containers.config`
for the Mac and `hv/kvm/linux/hydo-kvm-containers.config` for KVM, the same options but the
cpuset controller, which needs SMP (the KVM build for several vCPUs adds it). Every option is
built in: the guest has no module tree. No other kernel's recipe changes, so every pin above
stays.

The Mac kernel is built with `hv/hvm/explore/build-guest-containers.sh` from the inputs of
"Mac guest kernel for service networks" above, from `Image-explore-netns-cg`'s list, so it serves
service networks too. On the bare-metal machine it was built twice, in two directories, with the
same bytes:

| file | bytes | sha256 |
|---|---|---|
| `Image-explore-containers` | 9,105,416 | `b6211b80d1faa0e4542b244d5f481998a38add8f24fe713938128f3e9728e86a` |
| `Image-explore-containers.config` | 61,404 | `c4326f4d825a2fd1bca3528e06beba577d898796597fd83a1bf56b4cf9690aff` |

The KVM kernels are built by `hv/kvm/linux/kernel-containers.nix` with the pinned nixpkgs:
`CONTAINERS=1 sh hv/kvm/linux/build-kernel.sh` gives `bzImage-kvm-containers` from
`bzImage-kvm-cg`'s list, and `CONTAINERS=1 SMP=1` gives `bzImage-kvm-smp-containers` from
`bzImage-kvm-smp-cg`'s list.

| file | bytes | sha256 |
|---|---|---|
| `bzImage-kvm-containers` | 3,908,608 | `0c9c1c9531eda025e096c60530055a556a7f25754376c260b17482066808f4fe` |
| `bzImage-kvm-containers.config` | 57,029 | `47bb3dab9d2a428182abe890bdb3c7fb03501360fc38d6a655bb4fb00357a484` |
| `bzImage-kvm-smp-containers` | 4,199,424 | `6f85c1c5efc381afbbdf8845d44603258223e7dfdec9260ce5bf4956f271250c` |
| `bzImage-kvm-smp-containers.config` | 58,334 | `4d31460138852553370a4c33d9c049638921a2f6668e3be34f9f8494dcd64979` |

Proof: the store paths are `2y6n4034…-hydo-kvm-guest-kernel-containers-6.6.35` and
`4v121077…-hydo-kvm-guest-kernel-smp-containers-6.6.35`. The bare-metal machine's single-user
Nix, outside a sandbox, built them first. A `nix-build --check` there gave the same `vmlinux` and
`.config` but another `bzImage` for each (`f772e981…` and `61a6a97c…`), as Milestones 159 and
234 saw outside the sandbox. A GitHub runner (an Intel Xeon Platinum 8370C) with a multi-user
Nix 2.18.9, which builds in a sandbox, built each with `nix-build` and then `nix-build --check`:
the same store paths and the bytes of the pins (run 43698484545, the one-off workflow
`tmp-k3s-kvm`). The RDTSC audit of each `vmlinux` lists the same
10 sites as `bzImage-kvm-cg`'s. The sha256 values are in `hydo/crates/hydo-kvm/src/kernel.rs`
(`KERNEL_CONTAINERS`, `KERNEL_SMP_CONTAINERS`), `hydo/crates/hydo-image/src/kernels.rs`
(`ARM64_KERNEL_CONTAINERS`) and both releases' `assets.sha256`. In a tree, put the Mac kernel in
`hv/hvm/explore/out/` and the KVM kernels in `hv/kvm/linux/out/` or `build/`.

## The guest kernels with /proc/<pid>/io (Milestone 376, the fingerprint epoch 7)

An image built at the fingerprint epoch 7 or later boots a guest kernel with per-process I/O
accounting on the Mac and KVM engines, so the guest has `/proc/<pid>/io`
(docs/design/kvm-engine.md, "`/proc/<pid>/io` in the guest"). Each new kernel is a kernel with
cgroups above, or a kernel for containers, with the lines of `hv/kvm/linux/hydo-kvm-procio.config`
(the same lines as `hv/hvm/explore/hvm-procio.config`) added to its list: `CONFIG_TASKSTATS`,
`CONFIG_TASK_XACCT` and `CONFIG_TASK_IO_ACCOUNTING`. Each `.config` differs from its
predecessor's in four lines: the three options and `# CONFIG_TASK_DELAY_ACCT is not set`. The
kernels above stay pinned for the images built before, and for an image whose manifest says
`guest.proc_io: false`. hvx's kernel does not change: its `.config` has the three options.

The Mac kernels are built with `build-guest-cg.sh` and `build-guest-containers.sh` with
`PROCIO=1`, from the inputs of "Mac guest kernel for service networks" above. `PROCIO=1 NETNS=0`
gives `Image-explore-io`, `PROCIO=1 NETNS=1` gives `Image-explore-netns-io`, and
`build-guest-containers.sh` with `PROCIO=1` gives `Image-explore-containers-io`. On the
bare-metal machine each was built twice, in two directories, with the same bytes:

| file | bytes | sha256 |
|---|---|---|
| `Image-explore-io` | 6,866,952 | `21928f712ca3a575cc9c0e8595ac6927b3ae1f173ce5f0be17ba4c7d7330cfb7` |
| `Image-explore-io.config` | 51,540 | `d17da32dc2fd7a46f3c8f02a9b8a0ec8f1c54b3934bc389c0a4dea93bfc2a2ca` |
| `Image-explore-netns-io` | 7,411,720 | `40b1a3e28c53052f94bf80fcde21033b0316cf2b23204f36e29ff0431bc21794` |
| `Image-explore-netns-io.config` | 56,012 | `bad4d9890b9ea374d8480f2dd09b076cf540632d2269c8b03283544686422b21` |
| `Image-explore-containers-io` | 9,105,416 | `81fb1b5c446c044a905ed6222e81094445c787b9d1311a29929703c0901bec8e` |
| `Image-explore-containers-io.config` | 61,477 | `7e06a8d85715339f0903926b0ef9060a91f56d8dc0952d167969cf0e587692bb` |

The sha256 values are in `hydo/crates/hydo-image/src/kernels.rs` (`ARM64_KERNEL_IO`,
`ARM64_NETNS_KERNEL_IO`, `ARM64_KERNEL_CONTAINERS_IO`) and in `hydo/dist/mac/assets.sha256`. In a
tree, put them in `hv/hvm/explore/out/`.

The KVM kernels are built by `hv/kvm/linux/kernel-procio.nix` with the pinned nixpkgs: `PROCIO=1
sh hv/kvm/linux/build-kernel.sh` gives `bzImage-kvm-io`, with `SMP=1` `bzImage-kvm-smp-io`, with
`CONTAINERS=1` `bzImage-kvm-containers-io`, and with both `bzImage-kvm-smp-containers-io`. The
recipe makes the list of `kernel-cg.nix` or `kernel-containers.nix` and appends the lines. No
other recipe changes, so every other KVM kernel keeps its pin.

| file | bytes | sha256 |
|---|---|---|
| `bzImage-kvm-io` | 3,163,136 | `4aef551c1aed38206dbc2aaa9a1e08e2fc65b60e7eb88dfde004ad1c68bb4fb4` |
| `bzImage-kvm-io.config` | 51,634 | `360c27af0f6442505f38572792f7a64f669635d4a36cf32de1b9048f0d287f74` |
| `bzImage-kvm-smp-io` | 3,417,088 | `e5b9cf4a5936e45a6211aa192b2f01593ab7a5fe52897419c3a6c5a0682168a5` |
| `bzImage-kvm-smp-io.config` | 52,942 | `74664ca88ec9d24222abf6b670adb0a12e9e6e1b847c1913e3193527d0a207ce` |
| `bzImage-kvm-containers-io` | 3,916,800 | `e61bdc8ec87166ba7f9618dc8ca961b23785c5026264275d3aff4555b72d7564` |
| `bzImage-kvm-containers-io.config` | 57,102 | `3bf0ed94934ed65c9dce278904529bc02bb90561347e6438d231631a5da83dc5` |
| `bzImage-kvm-smp-containers-io` | 4,203,520 | `51ea6c6e40c96519679ff1bac374f4bc2d02855545a1796e729ea541bebe0587` |
| `bzImage-kvm-smp-containers-io.config` | 58,407 | `9d2cd5e1d57bd25fd0ea1209295b12055ae200b3efacd83fd0492198e4611bee` |

Proof: the store paths are `7yxpz7r4…-hydo-kvm-guest-kernel-io-6.6.35`,
`q8bcs2hi…-hydo-kvm-guest-kernel-smp-io-6.6.35`,
`dqb2cha3…-hydo-kvm-guest-kernel-containers-io-6.6.35` and
`vvyap1zp…-hydo-kvm-guest-kernel-smp-containers-io-6.6.35`. The bare-metal machine's single-user
Nix, outside a sandbox, built them first; a `nix-build --check` of `bzImage-kvm-io` there gave
another output, as Milestones 159, 234 and 256 saw. Four GitHub runners (two Xeon 6975P-C, two AMD EPYC 7763) with a
multi-user Nix 2.18.9, which builds in a sandbox, built one kernel each with `nix-build` and then
`nix-build --check`: the same store paths and the bytes of the pins (run 46004050833, the one-off
workflow `tmp-m376-kvm`). The RDTSC audit of each
`vmlinux` lists the same 10 sites as `bzImage-kvm-cg`'s. The sha256 values are in `hydo/crates/hydo-kvm/src/kernel.rs` (`KERNEL_IO`,
`KERNEL_SMP_IO`, `KERNEL_CONTAINERS_IO`, `KERNEL_SMP_CONTAINERS_IO`) and in
`hydo/dist/linux/assets.sha256`. In a tree, put them in `hv/kvm/linux/out/` or `build/`.

## The KVM kernels' symbols and layouts (Milestone 398, tentative number)

`hydo inspect stacks` on the KVM engine reads two files beside the guest kernel
(docs/design/inspect-stacks.md, Decision 2): `<kernel>.System.map` and `<kernel>.btf`. The KVM
kernels keep no BTF, so `hv/kvm/linux/kernel-symbols.nix` makes both from the pinned kernel's
recipe: the map from the pinned build's own `vmlinux` with the kernel's `scripts/mksysmap`, and the
layouts with nixpkgs's pahole 1.26 (`--btf_encode_detached`) from a second build of the same list
with `CONFIG_DEBUG_KERNEL=y` and `CONFIG_DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT=y`. The build stops
when its `.config` sets any option beyond the debugging ones. `SYMBOLS=1` of `build-kernel.sh`,
with the variables of the kernel, runs it:

```sh
SYMBOLS=1 PROCIO=1 [SMP=1] [CONTAINERS=1] sh hv/kvm/linux/build-kernel.sh
```

The kernels themselves and their pins do not change. Since Milestone 419 the Linux release
ships these files beside the kernels in `guest/` (pinned in `hydo/dist/linux/assets.sha256`;
"The guest kernels' symbol files in the releases" below).

| file | bytes | sha256 |
|---|---|---|
| `bzImage-kvm-io.System.map` | 983,915 | `9fa6c8304ecbeb80f7d915406767debc43cbf7f9a9653e78eaed7cfbdfc236d0` |
| `bzImage-kvm-io.btf` | 1,833,090 | `cdbd57988e31b32821e9ff01e1a030ed584d0ad39d42ce52a7b5b4b27ffbdc48` |
| `bzImage-kvm-smp-io.System.map` | 1,044,445 | `8cb14c26cf44ee5aa469eae197993edb3918f41763186fc4feb6bd5df7f4ba25` |
| `bzImage-kvm-smp-io.btf` | 1,903,882 | `6c9a938ba1dfcf3d11cee6024216129870c6c679c878b22050e3209fe506ca3d` |
| `bzImage-kvm-containers-io.System.map` | 1,186,016 | `01c5c02e934bb87fe7e4b71fcf0cbdaea00304df90fba73aa27427ebbee811a4` |
| `bzImage-kvm-containers-io.btf` | 2,172,958 | `9ce300e69a0fb0190af3eea7843f43ea1196a7dd3bf93c014d4bd10026915ecd` |
| `bzImage-kvm-smp-containers-io.System.map` | 1,250,357 | `a10aeb8cab7c71c95527a3c136b8c11182d7ff47ca9fd33096a3c1605682bc6f` |
| `bzImage-kvm-smp-containers-io.btf` | 2,248,641 | `f967c0e927cb1cb72186bb7695c3650902d3a23c379fdc8a17ee03675b51053e` |

Proof: the bare-metal machine's Nix built each, with the pinned build's store path
(`7yxpz7r4…`, `q8bcs2hi…`, `dqb2cha3…` and `vvyap1zp…`) as its input. For three of the four
kernels the second build's symbols are those of the pinned build, line for line (26,137, 27,714
and 33,018 lines). For `bzImage-kvm-containers-io` one line of its map differs; which symbol was
not traced, and the map kept is the pinned build's own. Each second build's `bzImage` has other
bytes than the pin, which no reading uses. A GitHub runner with a sandboxed Nix 2.18.9
built `bzImage-kvm-io`'s two files with the same bytes (run 46186818580, the one-off workflow
`tmp-kvm-stacks`).

## The Mac kernels' symbols and layouts (Milestone 418, tentative number)

`hydo inspect stacks` and the resource account on the Mac engine read the same two files beside
the guest kernel as on KVM: `<kernel>.System.map` and `<kernel>.btf`. The Mac kernels are built
without Nix, so `hv/hvm/explore/kernel-symbols.sh` makes them inside the kernels' own scripts.
With `SYMBOLS=1` it keeps the pinned build's `System.map`, builds the same list again with
`CONFIG_DEBUG_KERNEL=y` and `CONFIG_DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT=y`, and runs nixpkgs's
pahole 1.26 (`--btf_encode_detached`, `PAHOLE=<path>`) on that build's `vmlinux`. It stops when
the `.config` sets any option beyond the debugging ones. It also writes
`<kernel>.symbols-check.txt`, with both builds' Image sha256 and the difference of their symbols.

```sh
SYMBOLS=1 PROCIO=1 NETNS=0 sh hv/hvm/explore/build-guest-cg.sh      # Image-explore-io
SYMBOLS=1 PROCIO=1 NETNS=1 sh hv/hvm/explore/build-guest-cg.sh      # Image-explore-netns-io
SYMBOLS=1 PROCIO=1 sh hv/hvm/explore/build-guest-containers.sh      # Image-explore-containers-io
```

The kernels themselves and their pins do not change: each pinned Image came out with its sha256
of the table "The guest kernels with /proc/<pid>/io". Since Milestone 419 the Mac release ships
these files beside the kernels in `hv/hvm/explore/out/` (pinned in `hydo/dist/mac/assets.sha256`;
"The guest kernels' symbol files in the releases" below).

| file | bytes | sha256 |
|---|---|---|
| `Image-explore-io.System.map` | 898,128 | `f4fd97874b84ac10de6a4602dc34f3bfe1b56139cdc52cfbb880b460b49f6440` |
| `Image-explore-io.btf` | 1,668,971 | `fc016bbc323cb8891bdbf8c6dc4d87f2ab0954eff1d6dae6eacd2fca0f2f5cc9` |
| `Image-explore-netns-io.System.map` | 971,700 | `419a915b3216a32e18716e36ad5b196e390edb120c52c85e9f2ec5e657384af5` |
| `Image-explore-netns-io.btf` | 1,787,782 | `56f407736b932a8af6ded5407372f015680d8e93cd6f337d90d509bc8c927539` |
| `Image-explore-containers-io.System.map` | 1,178,535 | `5a03e13077beca0f589245f3d503d0677007a3ae8131f3c3630110c5738a2ef7` |
| `Image-explore-containers-io.btf` | 2,133,007 | `3b71563ad23fa22c6417e63eebd03e0ff996b71a8f20b23f59bd3c4015142e20` |

Proof: the bare-metal machine built each once with the Arm GNU Toolchain 13.3.Rel1 of "Mac guest
kernel for service networks" and the pahole 1.26 of its Nix store. The second build's symbols
differ from the pinned build's in a block of `.init.data` only: 237 lines for
`Image-explore-io`, 212 for `Image-explore-netns-io` and 213 for `Image-explore-containers-io`.
The map kept is the pinned build's own. Each `.btf` gives the reader's layouts for arm64, ext4's
included. Milestone 419 built the files a second time and got the same bytes (the section "The
guest kernels' symbol files in the releases" below).

## The guest kernels' symbol files in the releases (Milestone 419, tentative number)

From the first release with Milestone 419, both release tarballs ship the symbol files of their
guest kernels beside the kernels. `hydo inspect stacks` and the resource account read them. Each
file is a pinned asset in `assets.sha256`, so `hydo setup` checks and restores it as it does a
kernel. The kernels themselves and their pins do not change.

| tarball | file | made by |
|---|---|---|
| Linux | `guest/bzImage.System.map` | the `System.map` of nixpkgs's `linux_6_6` output (`rp8637p7…-linux-6.6.35`), the same output as `guest/bzImage` |
| Linux | `guest/<kernel>.System.map` and `guest/<kernel>.btf` for `bzImage-kvm-io`, `bzImage-kvm-smp-io`, `bzImage-kvm-containers-io` and `bzImage-kvm-smp-containers-io` | `SYMBOLS=1` of `hv/kvm/linux/build-kernel.sh` (the section "The KVM kernels' symbols and layouts" above) |
| Mac | `hv/hvm/explore/out/<kernel>.System.map` and `<kernel>.btf` for `Image-explore-io`, `Image-explore-netns-io` and `Image-explore-containers-io` | `SYMBOLS=1` of the kernels' scripts (the section "The Mac kernels' symbols and layouts" above) |

`guest/bzImage.System.map` has 6,775,436 bytes, sha256
`ee14553c8de406ea06c5e8883b647bef0d222bb681cb1f4ec15280463d027452`. The hvx kernel keeps its
own layouts in its image (`CONFIG_DEBUG_INFO_BTF`), so it needs no `.btf` file. hvx boots
`bzImage` at every fingerprint epoch, so this one map serves every hvx image. The KVM and Mac
kernels of the epochs 6 and before have no symbol files.

The files add 19.4 MB to the Linux tarball before compression and about 4.9 MB after it. They
add 8.6 MB to the Mac tarball before compression and about 2.6 MB after it.

Proof of the bytes: the bare-metal machine built the files a second time.

- `nix-build --check` of the KVM files reported that the output differs, for all four KVM
  kernels. The shipped files were the same bytes in both builds. Only `symbols-check.txt`
  differed, in its line with the sha256 of the debug build's `bzImage`, which nothing ships.
  Since Milestone 421 the recipe writes no such line. `CHECK=1 SYMBOLS=1 PROCIO=1` of the four
  kernels then reported "the second build has the same bytes" for each, and the eight files
  have the sha256 values that `hydo/dist/linux/assets.sha256` pins.
- A second build of the Mac kernels with `SYMBOLS=1` gave the pinned Image, map, and `.btf` of
  `Image-explore-io` (`21928f71…`, `f4fd9787…`, `fc016bbc…`), `Image-explore-netns-io`
  (`40b1a3e2…`, `419a915b…`, `56f40773…`), and `Image-explore-containers-io` (`81fb1b5c…`,
  `5a03e130…`, `3b71563a…`).

## The guest kernels with SYN cookies (Milestone 510, tentative number, the fingerprint epoch 10)

An image built at the fingerprint epoch 10 or later boots a guest kernel with SYN cookies on the
Mac and KVM engines (`hydo_image::EpochDefaults::syn_cookies`). A SYN cookie is the kernel's
answer to a connection request when the listener's queue of waiting connections is full. Without
the option, Linux drops every request to such a listener, and a listener with a backlog of 0, as
each RabbitMQ stream replica has, never gets a connection. Each new kernel is a kernel of the
epoch 7 above with the line of `hv/kvm/linux/hydo-kvm-syncookies.config` (the same line as
`hv/hvm/explore/hvm-syncookies.config`) added to its list:

```text
CONFIG_SYN_COOKIES=y
```

Each `.config` differs from its predecessor's in that one line. The kernels of the epoch 7 stay
pinned for the images built at the epochs 7 to 9. An image whose manifest says
`guest.proc_io: false` keeps the kernels of the epoch 6 at every epoch. hvx's kernel does not
change: nixpkgs's configuration of `linux_6_6` (`nqw0fhjq…-linux-config-6.6.35`, the input of
`rp8637p7…-linux-6.6.35`) has `CONFIG_SYN_COOKIES=y`.

The three Mac kernels of the epoch 10 also have 48 bits of virtual address, the line of
`hv/hvm/explore/hvm-va48.config` (Milestone 519, tentative number):

```text
CONFIG_ARM64_VA_BITS_48=y
```

With 4 KiB pages, `allnoconfig` chooses 39 bits, so a program had 512 GiB of address space.
TCMalloc, the memory allocator of MongoDB 8.0, places its memory at addresses up to 2^47, and it
aborted mongod at its start. The line also changes three derived lines of each `.config`:
`CONFIG_ARM64_VA_BITS=48`, `CONFIG_PGTABLE_LEVELS=4` and `CONFIG_ARCH_MMAP_RND_BITS_MAX=33`.
`CONFIG_ARCH_MMAP_RND_BITS` stays 18. The KVM kernels give a program 47 bits, as every x86_64
kernel with four levels of page tables.

The Mac kernels are built with `build-guest-cg.sh` and `build-guest-containers.sh` with
`PROCIO=1 SYNCOOKIES=1`, from the inputs of "Mac guest kernel for service networks" above, and
`SYMBOLS=1` writes their symbol files:

```sh
SYMBOLS=1 PROCIO=1 SYNCOOKIES=1 NETNS=0 sh hv/hvm/explore/build-guest-cg.sh   # Image-explore-io-sc
SYMBOLS=1 PROCIO=1 SYNCOOKIES=1 NETNS=1 sh hv/hvm/explore/build-guest-cg.sh   # Image-explore-netns-io-sc
SYMBOLS=1 PROCIO=1 SYNCOOKIES=1 sh hv/hvm/explore/build-guest-containers.sh   # Image-explore-containers-io-sc
```

| file | bytes | sha256 |
|---|---|---|
| `Image-explore-io-sc` | 6,866,952 | `8670bdc58e17f512d9f51540beff91ca20e9101b77f9fe6240f160d52fb00f75` |
| `Image-explore-io-sc.config` | 51,529 | `3cb4ba47f01a5924de04814bdc30404dd07c74da30f8a1a712493e3158b1d5ce` |
| `Image-explore-netns-io-sc` | 7,411,720 | `7deaf0cb132ed9bb2d72663b153a477acdcb090474ffd757489d5c3ee446d27d` |
| `Image-explore-netns-io-sc.config` | 56,001 | `b250096954f7ede857d9527f13833cfae6d6b1b030c6749504cf3ec9f92f4549` |
| `Image-explore-containers-io-sc` | 9,105,416 | `7f22122b1f9fb9ff11b07665768fd6064f31769763205c85f8c529f0304454c2` |
| `Image-explore-containers-io-sc.config` | 61,466 | `ff4ad2c365b431d424f62ca4183430e1c984db223400620de51824c9c66b5f05` |

| file | bytes | sha256 |
|---|---|---|
| `Image-explore-io-sc.System.map` | 899,265 | `e8004cd124cb92aeb215cbc07d71a4c968526878e200721317760a0f720a2596` |
| `Image-explore-io-sc.btf` | 1,670,647 | `fb3dc990b9f549cae76b3506d663b1bac80dc9a6fcf7f8fc00c9ef3751511540` |
| `Image-explore-netns-io-sc.System.map` | 973,160 | `e989ea75b8a75b7b62ea6deee9557dc0dfb30e56468d82363ab65cf9ff7a2e93` |
| `Image-explore-netns-io-sc.btf` | 1,789,746 | `cd0351acecd592802fe14e69117cb7fd422cece22650a25c8a790150c048dc1d` |
| `Image-explore-containers-io-sc.System.map` | 1,179,995 | `4a9844dd7ff120395243d1da232cb33905b792de3eefaad7ec1e79784d8d4fc7` |
| `Image-explore-containers-io-sc.btf` | 2,134,965 | `fa1496ac041f7267ad2795de18c8244bf115ed7a9261cf2d3861baeea57090a2` |

Proof of the kernels with 48 bits: each Mac kernel was built on two GitHub runners, each in a
directory of its own name. Both builds gave the same kernel, `.config`, map and `.btf` (run
51148843603, the one-off workflow `tmp-m519-kernels`). The runners were AMD EPYC 7763, 9V45, and
9V74 hosts and Intel Xeon 6973P-C and 6975P-C hosts. Milestone 510's builds without the line had
the pins `0cf43e85…`, `9162db0e…` and `8f103b60…`, and no release shipped them.

Milestone 510's kernels were built on two GitHub runners and on the bare-metal machine, and the
three builds of each kernel gave the same files (run 51109439730, the one-off workflow
`tmp-m510-kernels`). The second build of `kernel-symbols.sh` differs from the pinned build in a
block of `.init.data`, as for the kernels of the epoch 7. The sha256 values are in
`hydo/crates/hydo-image/src/kernels.rs` (`ARM64_KERNEL_IO_SC`, `ARM64_NETNS_KERNEL_IO_SC`,
`ARM64_KERNEL_CONTAINERS_IO_SC`) and in `hydo/dist/mac/assets.sha256`.

The KVM kernels are built by `hv/kvm/linux/kernel-procio.nix` with `syncookies = true` and the
pinned nixpkgs. With `syncookies = false`, the default, the recipe gives the derivations of
before, so the kernels of the epoch 7 keep their store paths (`7yxpz7r4…`, `q8bcs2hi…`,
`dqb2cha3…` and `vvyap1zp…`, and the symbol builds' paths too; `nix-instantiate` of this tree and
of the tree before gave the same paths).

```sh
CHECK=1 PROCIO=1 SYNCOOKIES=1 [SMP=1] [CONTAINERS=1] sh hv/kvm/linux/build-kernel.sh
SYMBOLS=1 PROCIO=1 SYNCOOKIES=1 [SMP=1] [CONTAINERS=1] sh hv/kvm/linux/build-kernel.sh
```

| file | bytes | sha256 |
|---|---|---|
| `bzImage-kvm-io-sc` | 3,167,232 | `46080b7a2ab39c08200134859d83ca0e4a18c49f9edbeb2312cc42b8693e3a8e` |
| `bzImage-kvm-io-sc.config` | 51,623 | `4cd3b77d45ca55ca034b0eb94064b5dea251f3a0b065937414a5159d618efa82` |
| `bzImage-kvm-smp-io-sc` | 3,421,184 | `9cf6ef3eaafc8bd32383fd6fd2bd92dfd5b928e886071975746544b437d44126` |
| `bzImage-kvm-smp-io-sc.config` | 52,931 | `b435d1cbc0fa84afccc8bb3ff82bf03f9fb1476774ef7699dd7f063f62b2c27a` |
| `bzImage-kvm-containers-io-sc` | 3,920,896 | `24aeef6e712bb513455ec05fe58d6e0e446cb59c72d5e2c59cbb883c5b1c3145` |
| `bzImage-kvm-containers-io-sc.config` | 57,091 | `aa4c008c34c2df4ab7cba50a931b791d2109f348d02e153c5a14f16165394173` |
| `bzImage-kvm-smp-containers-io-sc` | 4,211,712 | `17d452c9bf0c209aeb8fd514e14ce56353045bfe7c54aff6326d5bb61703f67c` |
| `bzImage-kvm-smp-containers-io-sc.config` | 58,396 | `5f5ade1550b9db1fcb2d7075ceee683cb9f07bcf4a5bf650d11f87469a9ed004` |

| file | bytes | sha256 |
|---|---|---|
| `bzImage-kvm-io-sc.System.map` | 985,183 | `a2b8a21a726d45b90dead5251cddc866182eff4f604d5481b5afff059573f2e6` |
| `bzImage-kvm-io-sc.btf` | 1,834,844 | `ce26476d695d04af69822436d81051f95bdd104d4864fb37f7b645ff4c5678ea` |
| `bzImage-kvm-smp-io-sc.System.map` | 1,045,713 | `4c2a093cbfbdf18e5803618e95031c982f0ec3fa70665cfddb0828b77b25f194` |
| `bzImage-kvm-smp-io-sc.btf` | 1,905,636 | `bec598a6986b0b45f1248c4c7d9f17f3004f4346b0ecbc5157be02b6a7963036` |
| `bzImage-kvm-containers-io-sc.System.map` | 1,187,284 | `49374a10528b18cce4ecee0597272c8fb981d5ef0ea93a3a17359dbab7779080` |
| `bzImage-kvm-containers-io-sc.btf` | 2,174,706 | `bbe5fd5addbd740cb20554c3bfd931cffd0834ec8b252b1863a47d255d584b8e` |
| `bzImage-kvm-smp-containers-io-sc.System.map` | 1,251,625 | `5f17e6c8d50d72e9513d6d34103d1c8bfde7ba1c04c183774e0657185020e229` |
| `bzImage-kvm-smp-containers-io-sc.btf` | 2,250,389 | `004024f13d298fade0eda10266a3b96f3819496f5363f803185c8c69c9f4ede3` |

Proof: the store paths are `d00bb52p…-hydo-kvm-guest-kernel-io-sc-6.6.35`,
`04nkabl0…-hydo-kvm-guest-kernel-smp-io-sc-6.6.35`,
`jzsv0hki…-hydo-kvm-guest-kernel-containers-io-sc-6.6.35` and
`54baxrx9…-hydo-kvm-guest-kernel-smp-containers-io-sc-6.6.35`. Two GitHub runners for each
kernel, with a multi-user Nix 2.18.9 that builds in a sandbox, ran `nix-build` and then
`nix-build --check`. All eight reported "the second build has the same bytes", and both runners of
each kernel gave the bytes of the pins (run 51109439730; AMD EPYC 7763, 9V45 and 9V74 and Intel
Xeon 6975P-C hosts). The RDTSC audit of each `vmlinux` lists the same 10 sites as
`bzImage-kvm-cg`'s. The second build's symbols match the pinned build's for `bzImage-kvm-io-sc`
and `bzImage-kvm-smp-containers-io-sc`. They differ in one line for `bzImage-kvm-containers-io-sc`
and `bzImage-kvm-smp-io-sc`, as they did for one kernel of the epoch 7. The map kept is the
pinned build's own. The sha256 values are in
`hydo/crates/hydo-kvm/src/kernel.rs` (`KERNEL_IO_SC`, `KERNEL_SMP_IO_SC`,
`KERNEL_CONTAINERS_IO_SC`, `KERNEL_SMP_CONTAINERS_IO_SC`) and in `hydo/dist/linux/assets.sha256`.
In a tree, put the KVM kernels in `hv/kvm/linux/out/` or `build/` and the Mac kernels in
`hv/hvm/explore/out/`.

## The KVM kernels with the clock page (Milestones 564 and 569, tentative numbers, the fingerprint epoch 12)

An image built at the fingerprint epoch 12 or later boots a KVM guest kernel with the clock page
(`hydo_image::EpochDefaults::kvm_clock_page`). The kernel reads the engine's clock from that page
and counts its system calls there (docs/design/kvm-engine.md, "The clock page"). Its 8250
driver also hands the console's whole strings and the host's typed input to the engine through
that page (Milestone 569, "The console's strings"). Each new kernel is a kernel of the epoch 10
in the preceding section with `hv/kvm/linux/hydo-kvm-clockpage.patch` and then
`hv/kvm/linux/hydo-kvm-console.patch` applied after the other patches. The patches add no
option, so each `.config` is byte for byte the one of its predecessor. The kernels of the epoch
10 stay pinned for the images built at the epochs 10 and 11. `kernel-procio.nix` with `clockpage = false` gives the derivations of before:
`nix-instantiate` printed the same `.drv` paths with this recipe and with origin/main's for the
eight kernels of the epochs 7 and 10.

```sh
PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1 [CONTAINERS=1] [SMP=1] [CHECK=1] [SYMBOLS=1] sh hv/kvm/linux/build-kernel.sh
```

| file | bytes | sha256 |
|---|---|---|
| `bzImage-kvm-io-sc-pv` | 3,171,328 | `e9b9cb9d95f29cb843f4f534bf4f5290dfa346fb7fe8af962501673fea703827` |
| `bzImage-kvm-smp-io-sc-pv` | 3,421,184 | `1ed62b1177ef15add6556b0a5ab230a34dbdb3eab36a2ab4547f6736974cd57c` |
| `bzImage-kvm-containers-io-sc-pv` | 3,924,992 | `fd2673261b682a8e27f47ddc18be582776019c456f6b9eb51b4faad5f5b648e2` |
| `bzImage-kvm-smp-containers-io-sc-pv` | 4,211,712 | `196d7625ab031cd8010efcf38916916c36681cd9e2a546ab13248b93483c76df` |

| file | bytes | sha256 |
|---|---|---|
| `bzImage-kvm-io-sc-pv.System.map` | 985,487 | `701f08f081f090ba601e0a0438de69f271ccab72ba5fb4ff09a02642dc7cdbd7` |
| `bzImage-kvm-io-sc-pv.btf` | 1,835,212 | `659690d1ab4acbcaf9e6d9775783cbad82906c9b958c7c3a498d3db24c278be7` |
| `bzImage-kvm-smp-io-sc-pv.System.map` | 1,046,017 | `ec9cb3f9140b8bb51ad81d55ed4e147b37029e37dd893a242850968b959f42fe` |
| `bzImage-kvm-smp-io-sc-pv.btf` | 1,906,004 | `c6bf0d549cb6026424db618f928f83c9c83c7efbb105cb99dd4dd68afbc1510b` |
| `bzImage-kvm-containers-io-sc-pv.System.map` | 1,187,588 | `e09755b94eaeb099479185b09e131038c5021733018853831a81adeb191668e7` |
| `bzImage-kvm-containers-io-sc-pv.btf` | 2,175,074 | `adc3bcf5b89d36e5c7ac310f818ac873a4031b435509dd352ca47927572450df` |
| `bzImage-kvm-smp-containers-io-sc-pv.System.map` | 1,251,929 | `399ab35a65da925b2afcce8056bd639a7a626bb98eb6fc911dafd04e820c2e58` |
| `bzImage-kvm-smp-containers-io-sc-pv.btf` | 2,250,757 | `c8270af36387a56bae23c5be193f5c82d03f1e56052d437336133124dd7345d0` |

Proof: one GitHub runner for each kernel, with a multi-user Nix 2.18.9 that builds in a sandbox,
ran `nix-build` and then `nix-build --check`. All four reported "the second build has the same
bytes" (run 52745138391, Milestone 569). The bare-metal machine's single-user Nix built
`bzImage-kvm-io-sc-pv` to the same bytes. The RDTSC audit of each `vmlinux` lists the same 10
sites as `bzImage-kvm-cg`'s. The second build's symbols match the pinned build's for three
kernels, and differ in one line for `bzImage-kvm-smp-io-sc-pv`, as for kernels of the epochs 7
and 10. The sha256 values are in `hydo/crates/hydo-kvm/src/kernel.rs` and in
`hydo/dist/linux/assets.sha256`. Milestone 564's first pins of these four names, without the
console's patch, were never released.

## The Mac kernels with the clock page (Milestone 574, tentative number, the fingerprint epoch 12)

An image built at the fingerprint epoch 12 or later boots a Mac guest kernel with the clock page
and the console's strings (`hydo_image::EpochDefaults::hvm_clock_page`,
docs/design/mac-clock-page.md). Each new kernel is a kernel of the epoch 10 with one more
change of the source, `hv/hvm/explore/apply-clockpage.py`, and the line of
`hv/hvm/explore/hvm-clockpage.config` added to its list:

```text
CONFIG_HYDO_HVM_PV=y
```

The change adds `include/linux/hydo_hvm.h` and `drivers/clocksource/hydo_hvm.c`. It makes
`arch_counter_get_cntpct` read the clock page, `el0_svc` count its system call there, and the 8250
driver move its console's strings and typed input through the page. Each `.config` differs from
its predecessor's in that one line. The kernels of the epoch 10 stay pinned for the images built
at the epochs 10 and 11. hvx's and the KVM engine's kernels do not change.

The kernels are built with `build-guest-cg.sh` and `build-guest-containers.sh` with
`PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1`, with the inputs that the section "Mac guest kernel for service
networks" names. `SYMBOLS=1` writes their symbol files:

```sh
SYMBOLS=1 PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1 NETNS=0 sh hv/hvm/explore/build-guest-cg.sh   # Image-explore-io-sc-pv
SYMBOLS=1 PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1 NETNS=1 sh hv/hvm/explore/build-guest-cg.sh   # Image-explore-netns-io-sc-pv
SYMBOLS=1 PROCIO=1 SYNCOOKIES=1 CLOCKPAGE=1 sh hv/hvm/explore/build-guest-containers.sh   # Image-explore-containers-io-sc-pv
```

| file | bytes | sha256 |
|---|---|---|
| `Image-explore-io-sc-pv` | 6,866,952 | `3238282db42a192fad1d007239c80408a43b9f12b8ff3eb4ac39b13bbedb4f3d` |
| `Image-explore-io-sc-pv.config` | 51,550 | `16c83f246deb7abd7f02b38b2ec3e5d825a4224c5343e901a5dc6f8eba453cd0` |
| `Image-explore-netns-io-sc-pv` | 7,411,720 | `2783bd8bdd7693d7f230ea25d5e0cd651cffa08ef1bebbaf6940cd6479f78ab0` |
| `Image-explore-netns-io-sc-pv.config` | 56,022 | `0beb387159abb953c2e3ec02d7ed517469476fe5e4a01dd7831e311f78ef169d` |
| `Image-explore-containers-io-sc-pv` | 9,105,416 | `06877f21abce9307e2c309afaf6474ca6bf4f514e430ad20bf2e263793ca48c4` |
| `Image-explore-containers-io-sc-pv.config` | 61,487 | `a7c452e4f78516d3f6927299a4247f43a70b3356f7ae558dda52c769afddb472` |

| file | bytes | sha256 |
|---|---|---|
| `Image-explore-io-sc-pv.System.map` | 899,566 | `4a7b328bae148734725a415022c802ff51c40f1bb37c8f698973d78697118730` |
| `Image-explore-io-sc-pv.btf` | 1,671,053 | `96488301572acf4fa13bc2a15bdb693090fc3073bdc903f82f00b6fbfc6f8a79` |
| `Image-explore-netns-io-sc-pv.System.map` | 973,461 | `0995b13fca3b3aab96d2f369edb39267fef43cff0e48e1f401c36af0053d0ea7` |
| `Image-explore-netns-io-sc-pv.btf` | 1,790,152 | `21e2062bfd6cca6f9be2fb3e7d81742f624d578097adc5a75758ad4cc5d64a0b` |
| `Image-explore-containers-io-sc-pv.System.map` | 1,180,296 | `640dd392ac82b3b880454a76eceb8042d30c6a62b50def26a920a6a956e93b53` |
| `Image-explore-containers-io-sc-pv.btf` | 2,135,371 | `8cca5167bd2759474bf0edaf47ef550571c69c5f1814e8a69c64eaa3ff60ca3a` |

Proof: the bare-metal machine built each kernel three times with the same toolchain, each time
in a directory of its own name. All three builds of each kernel gave the bytes and the `.config`
of the table. The first and the second build's `System.map` are the same too. The second build
made the symbol files with `SYMBOLS=1` and nixpkgs's pahole. Its debugging build's symbols differ from the
pinned build's in a block of `.init.data`, as for the kernels of the epochs 7 and 10:

- 237 lines for `Image-explore-io-sc-pv`;
- 212 lines for `Image-explore-netns-io-sc-pv`;
- 213 lines for `Image-explore-containers-io-sc-pv`.

A build of the list without `CLOCKPAGE=1` gave the `.config` of `Image-explore-containers-io-sc`
(`ff4ad2c3…`), and the two differ in the one line. The map kept is the pinned build's own. The sha256 values are in
`hydo/crates/hydo-image/src/kernels.rs` (`ARM64_KERNEL_IO_SC_PV`, `ARM64_NETNS_KERNEL_IO_SC_PV`,
`ARM64_KERNEL_CONTAINERS_IO_SC_PV`) and in `hydo/dist/mac/assets.sha256`. In a tree, put them in
`hv/hvm/explore/out/`.

## Headless Chromium and the GUI driver (Milestone 166, an experiment)

`hydo/onboard/examples/compose-voting-browser/` (docs/design/gui-testing.md) puts a real browser
into the voting app's image. Its inputs are pinned as follows; `fetch-inputs.sh [amd64|arm64]`
fetches them and checks each against its sha256.

- **Headless Chromium:** the OCI image `chromedp/headless-shell:156.0.8078.48`, fetched by
  manifest digest with `hydo-fetch-image` (the tag was 16 days old when it was pinned):
  - index `sha256:3da74b0945e4f80f00f0310bcda9f76cee283539ebd200a053a7bebf3de89423`;
  - linux/amd64 `sha256:21eb1d28a091ed52a382359a35a82c5233af7387d9e822206f6b1abef4bc5d3e`
    (config `sha256:6b9ec6bd80da…`, two gzip layers; the docker-save archive `hydo-fetch-image`
    writes is 157,400,064 bytes, sha256 `9dc037679d92ed3b62e120ddf29c1948ce3669601cad92394f67b3fd9c0fb3ff`);
  - linux/arm64 `sha256:3aa177f0d221ae85bc483407d2f4f2644a148066029d314f4c5ca99db1f39d8b`
    (config `sha256:45e1945d18ef…`; archive 152,088,064 bytes).
  It is Debian 12 slim, Chromium's headless shell (`/headless-shell/headless-shell`, 242,863,328
  bytes on amd64) and the DejaVu fonts. A Nix store path from the pinned nixpkgs (24.05, Chromium
  125) was not used: its closure (GTK, Mesa, X libraries, systemd) is several hundred paths, and
  the OCI image needs no new mechanism.
- **The two CDN scripts** the vote page loads (served in the guest by busybox `httpd`):
  `http://code.jquery.com/jquery-latest.min.js` (jQuery 1.11.1, 95,786 bytes, sha256
  `540bc6dec1dd4b92ea4d3fb903f69eabf6d919afd48f4e312b163c28cff0f441`) and
  `https://cdnjs.cloudflare.com/ajax/libs/jquery-cookie/1.4.1/jquery.cookie.js` (3,121 bytes,
  sha256 `b84161c9fbf7520cd14e7019f92120bd87a928a074156e91a992eba9fc9436e8`). Both MIT; neither
  is in the repository.
- **The driver `hydo-gui`** (`gui-driver/`, its own Cargo workspace, no dependencies): Rust 1.90.0
  with the musl targets, linked by `rust-lld` with `+crt-static`, the checkout path and
  `$CARGO_HOME` remapped (`gui-driver/build.sh`, hydo-read's recipe). As for hydo-read, the bytes
  depend on the build host:

  | target | built on | size | sha256 |
  |---|---|---|---|
  | x86_64 | aarch64-apple-darwin (the Mac) | 567,824 | `1309e324c3bc92b4b8b87b9fee9e35196ff6dbe4aeee14851076ca3af23ea175` |
  | aarch64 | aarch64-apple-darwin (the Mac) | 499,912 | `7a23deaf578b8236ce5934d09ed89d2a44a7637bd40f4fcc9d67a4ffff3cdeeb` |

  The recorded x86_64 image carries the first. An earlier revision of the source built to
  `eb28a7232b1aaa04…` (565,200 bytes) on the Mac and `deef7a2cc6adf6bc…` (565,192 bytes) on the
  bare-metal machine.

## Playwright for `browser:` (Milestone 253)

`browser:` (docs/design/web-apps.md) runs a project's Playwright tests in Microsoft's Playwright
image. hydo pins one version, in `hydo_manifest::browser::CATALOG`, and `hydo build` fetches it
by manifest digest into `browser/` beside the manifest:

- **The image:** `mcr.microsoft.com/playwright:v1.65.1-noble` (Ubuntu 24.04, Node.js, and the
  browsers of Playwright 1.65.1), pinned when 1.65.1 was the newest release on npm:
  - index `sha256:1507cbfc550a63a6b7396791ca4f00df17beb56342d2447b3f106c306f525579`;
  - linux/amd64 `sha256:766137e2d9caad4744187e53cdc89320ba6f2eb57cff097374020944b44dd0a9`
    (config `sha256:12708c20bc00…`, 7 gzip layers, 1,012,665,207 bytes; the docker-save archive
    is 1,012,681,216 bytes);
  - linux/arm64 `sha256:56be08aca06bf736a928da2e3235a3b63ef71ee97313beb18c6019fea791aba4`
    (config `sha256:9136e3eed8fc…`, 7 layers, 35,741 entries; the docker-save archive is
    988,750,336 bytes). It runs on the Mac engine since Milestone 284, with the root file
    system on the image's disk (`guest.root: disk`).
- Two entries of the amd64 image have a backslash in their names
  (`usr/lib/systemd/system/system-systemd\x2dcryptsetup.slice` and one more). hydo-build leaves
  such entries out since this milestone and lists them in the image record (`skipped_names`);
  before, it refused the image.
- **The tests' packages:** `@playwright/test` must be the image's version. The example
  `hydo/onboard/examples/web-shop` pins it in `e2e/package-lock.json`, and its app's packages
  (React 19.3.1, Vite 8.3.8) in `app/package-lock.json`. `build.sh` installs both from
  `https://registry.npmjs.org/`.
