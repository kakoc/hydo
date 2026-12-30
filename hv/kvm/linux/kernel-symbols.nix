# The symbols and the structure layouts of a pinned KVM guest kernel, for `hydo inspect stacks`
# (docs/design/inspect-stacks.md). The KVM kernels are allnoconfig builds without debugging
# information and without BTF, so the stacks' reader cannot take the layouts from guest memory as
# it does on hvx. This recipe makes two files to keep beside the kernel:
#
# - <kernel>.System.map: the symbols of the pinned build's own vmlinux, made by the kernel's
#   scripts/mksysmap as a kernel build makes System.map;
# - <kernel>.btf: the layouts as raw BTF, made by pahole from a second build of the same sources
#   and the same list with debugging information (CONFIG_DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT).
#
# Debugging information does not change a structure's layout. The build checks that its .config
# differs from the pinned one only in debugging options, and it compares the second build's
# symbols with the pinned build's (symbols-check.txt in the result). The pinned kernel itself,
# its bytes, and the release's guest files do not change. symbols-check.txt holds no hash of the
# debug build's bzImage: that bzImage differs from one build to the next, nothing ships it, and
# with its hash `nix-build --check` always failed (Milestone 421).
#
#   nix-build hv/kvm/linux/kernel-symbols.nix --arg nixpkgs <pinned nixpkgs> \
#     [--argstr recipe kernel-procio.nix] [--arg smp true] [--arg containers true]
#     [--arg syncookies true] [--arg clockpage true]
#   (SYMBOLS=1 PROCIO=1 [SMP=1] [CONTAINERS=1] [SYNCOOKIES=1 [CLOCKPAGE=1]] sh hv/kvm/linux/build-kernel.sh)
#
# recipe: the pinned kernel's recipe in this folder (default kernel-procio.nix, the kernels of
# the fingerprint epoch 7). Pins: docs/BUILD-PINS.md "The KVM kernels' symbols and layouts".
{ nixpkgs, recipe ? "kernel-procio.nix", smp ? false, containers ? false, syncookies ? false
, clockpage ? false }:
let
  f = import (./. + "/${recipe}");
  want = builtins.functionArgs f;
  args = { inherit nixpkgs; }
    // (if want ? smp then { inherit smp; } else { })
    // (if want ? containers then { inherit containers; } else { })
    # only when set, so the symbols of the kernels of the epochs 7 to 9 keep their derivations
    // (if syncookies then { inherit syncookies; } else { })
    # the same for the clock page of the epoch 12 (Milestone 564, tentative number)
    // (if clockpage then { inherit clockpage; } else { });
  pinned = f args;
  pkgs = import nixpkgs {
    system = "x86_64-linux";
    config = { };
    overlays = [ ];
  };
in
pinned.overrideAttrs (old: {
  pname = old.pname + "-symbols";
  nativeBuildInputs = old.nativeBuildInputs ++ [ pkgs.pahole ];
  # after the pinned list's allnoconfig and its checks: the same list, every pinned value kept,
  # and debugging information on
  postConfigure = ''
    cp .config pinned.config
    { cat pinned.config; echo CONFIG_DEBUG_KERNEL=y; echo CONFIG_DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT=y; } > debug.list
    make ARCH=x86_64 allnoconfig KCONFIG_ALLCONFIG=debug.list
    grep -qx CONFIG_DEBUG_INFO=y .config || { echo "no CONFIG_DEBUG_INFO=y" >&2; exit 1; }
    diff pinned.config .config > config.diff || true
    echo "the .config's lines that debugging information changes:"
    cat config.diff
    # an option the pinned build had that this one lacks, or another value of it
    bad=$(sed -n 's/^< \(CONFIG_[A-Z0-9_]*\)=.*$/\1/p' config.diff | grep -v -E '^CONFIG_DEBUG_INFO_NONE$' || true)
    # an option set here that the pinned build did not set, beyond debugging information
    new=$(sed -n 's/^> \(CONFIG_[A-Z0-9_]*\)=.*$/\1/p' config.diff \
      | grep -v -E '^CONFIG_(DEBUG_KERNEL|DEBUG_INFO|DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT|PAHOLE_VERSION|DEBUG_INFO_COMPRESSED_NONE|AS_HAS_NON_CONST_LEB128|PAHOLE_HAS_[A-Z0-9_]*|CC_HAS_[A-Z0-9_]*|ARCH_WANT_[A-Z0-9_]*|DEBUG_[A-Z0-9_]*_DEFAULT|GDB_SCRIPTS)$' || true)
    if [ -n "$bad$new" ]; then
      echo "debugging information changed other options: $bad $new" >&2
      exit 1
    fi
  '';
  installPhase = ''
    runHook preInstall
    mkdir -p $out
    name=$(cd ${pinned} && ls | grep '^bzImage-' | grep -v '\.config$')
    NM=nm sh scripts/mksysmap ${pinned}/vmlinux $out/$name.System.map
    NM=nm sh scripts/mksysmap vmlinux debug.System.map
    pahole -j1 --btf_encode_detached=$out/$name.btf vmlinux
    {
      echo "kernel: $name"
      echo "pinned bzImage: $(sha256sum < ${pinned}/$name | cut -d' ' -f1)"
      if cmp -s debug.System.map $out/$name.System.map; then
        echo "symbols: the same in both builds ($(wc -l < debug.System.map) lines)"
      else
        echo "symbols: differ in $(diff debug.System.map $out/$name.System.map | grep -c '^<') lines"
      fi
      echo "config diff:"
      cat config.diff
    } > $out/symbols-check.txt
    cat $out/symbols-check.txt
    runHook postInstall
  '';
})
