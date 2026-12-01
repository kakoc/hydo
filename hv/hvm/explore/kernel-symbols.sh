# The symbols and the structure layouts of a Mac guest kernel, for `hydo inspect stacks` and the
# resource account (docs/design/inspect-stacks.md, Milestone 418, tentative number). The Mac
# kernels are allnoconfig builds without debugging information and without BTF, as the KVM
# kernels are (hv/kvm/linux/kernel-symbols.nix). build-guest-cg.sh and build-guest-containers.sh
# source this file with SYMBOLS=1, in the kernel tree, right after the pinned build. It makes
# three files beside the kernel in $OUT:
#
# - $NAME.System.map: the symbols of the pinned build's own vmlinux (the tree's System.map);
# - $NAME.btf: the layouts as raw BTF, made by pahole from a second build of the same sources and
#   the same list with debugging information (CONFIG_DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT);
# - $NAME.symbols-check.txt: both builds' Image sha256, whether their symbols are the same, and
#   the .config lines that debugging information changes.
#
# Debugging information does not change a structure's layout. The second build's .config may
# differ from the pinned one only in debugging options, and the step stops otherwise. The pinned
# Image in $OUT is copied before this step and does not change.
#
# PAHOLE names the pahole program (nixpkgs's pahole 1.26, as for the KVM kernels).
# Uses from the caller: $K (make with ARCH and CROSS_COMPILE), $NAME, $OUT, $JOBS.
PAHOLE=${PAHOLE:-pahole}
cp System.map "$OUT/$NAME.System.map"
pinned_image=$(sha256sum < arch/arm64/boot/Image | cut -d' ' -f1)
cp .config pinned.config
{ cat pinned.config; echo CONFIG_DEBUG_KERNEL=y; echo CONFIG_DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT=y; } > debug.list
$K allnoconfig KCONFIG_ALLCONFIG=debug.list >/dev/null
grep -qx CONFIG_DEBUG_INFO=y .config || { echo "no CONFIG_DEBUG_INFO=y" >&2; exit 1; }
diff pinned.config .config > config.diff || true
# an option the pinned build had that this one lacks, or another value of it
bad=$(sed -n 's/^< \(CONFIG_[A-Z0-9_]*\)=.*$/\1/p' config.diff | grep -v -E '^CONFIG_DEBUG_INFO_NONE$' || true)
# an option set here that the pinned build did not set, beyond debugging information
new=$(sed -n 's/^> \(CONFIG_[A-Z0-9_]*\)=.*$/\1/p' config.diff \
  | grep -v -E '^CONFIG_(DEBUG_KERNEL|DEBUG_INFO|DEBUG_INFO_DWARF_TOOLCHAIN_DEFAULT|PAHOLE_VERSION|DEBUG_INFO_COMPRESSED_NONE|AS_HAS_NON_CONST_LEB128|PAHOLE_HAS_[A-Z0-9_]*|CC_HAS_[A-Z0-9_]*|ARCH_WANT_[A-Z0-9_]*|DEBUG_[A-Z0-9_]*_DEFAULT|GDB_SCRIPTS)$' || true)
if [ -n "$bad$new" ]; then
  echo "debugging information changed other options: $bad $new" >&2
  exit 1
fi
$K KBUILD_BUILD_TIMESTAMP=2026-01-01 KBUILD_BUILD_USER=hydo KBUILD_BUILD_HOST=hydo KBUILD_BUILD_VERSION=1 \
   -j"$JOBS" Image >/dev/null
"$PAHOLE" -j1 --btf_encode_detached="$OUT/$NAME.btf" vmlinux
{
  echo "kernel: $NAME"
  echo "pinned Image: $pinned_image"
  echo "debug Image: $(sha256sum < arch/arm64/boot/Image | cut -d' ' -f1)"
  if cmp -s System.map "$OUT/$NAME.System.map"; then
    echo "symbols: the same in both builds ($(wc -l < System.map) lines)"
  else
    echo "symbols: differ in $(diff System.map "$OUT/$NAME.System.map" | grep -c '^<') lines"
  fi
  echo "config diff:"
  cat config.diff
} > "$OUT/$NAME.symbols-check.txt"
sed -n '1,4p' "$OUT/$NAME.symbols-check.txt"
(cd "$OUT" && sha256sum "$NAME.System.map" "$NAME.btf")
