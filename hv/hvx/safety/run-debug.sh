#!/usr/bin/env bash
# Boot the debug test kernel in a QEMU/KVM VM with nested VMX, load hvx.ko, run the module
# tests and short real-Linux boots under hvx, and report every KASAN / UBSAN / lockdep /
# kmemleak / BUG / WARNING splat (Milestone 97). Runs on a host with nested KVM on Intel after
# build-kernel.sh and build-debug.sh: the build machine, or a GitHub runner with an Intel CPU
# (runner.yml, Milestone 465). Never on the bare-metal machine (KVM there would turn VMX on
# next to the shared hvx module).
#   run-debug.sh [test,test,...]     default: every test in the initramfs
#   run-debug.sh --report DIR        only the report, again, from DIR/serial.log (or .gz)
# Env: VM_MEM (MiB, default 6144: hvx_bigram_test needs a 3 GiB guest), VM_CPUS (2),
#      TEST_TIMEOUT (s per test, 900), VM_TIMEOUT (s for the whole VM, 14400), OUT (log
#      directory), QEMU (the qemu-system-x86_64 to use; default the nix pin's).
# Exit status: 0 = every test passed (or was skipped because the host lacks a feature it needs:
# a usable PMU, or the Monitor Trap Flag in the nested VMX of some runner CPUs) and no splat.
set -uo pipefail
SAFETY=${SAFETY:-$HOME/hydo-safety}
NIXPKGS=/nix/store/f0ddmw6s86y567yg06h5019z72szbzch-source
D="$SAFETY/${DEBUG_OUT:-debug}"
REPORT_ONLY=""
if [ "${1:-}" = --report ]; then
  REPORT_ONLY=1; OUT=$2; set --
  [ -f "$OUT/serial.log" ] || gzip -dc "$OUT/serial.log.gz" > "$OUT/serial.log"
fi
OUT=${OUT:-$SAFETY/runs/debug-$(date +%Y%m%d-%H%M%S)}
mkdir -p "$OUT"
ONLY=${1:-}
LOG="$OUT/serial.log"
if [ -z "$REPORT_ONLY" ]; then
mkdir -p "$SAFETY/gcroots"
# QEMU: the nix pin's, unless $QEMU names another (a GitHub runner's from apt, runner.yml)
if [ -z "${QEMU:-}" ]; then
  QEMU=$(nix-build "$NIXPKGS" -A qemu_kvm --no-out-link -o "$SAFETY/gcroots/qemu" 2>/dev/null | tail -1)/bin/qemu-system-x86_64
  [ -x "$QEMU" ] || QEMU=$(readlink -f "$SAFETY/gcroots/qemu")/bin/qemu-system-x86_64
fi
[ -r /dev/kvm ] && [ -w /dev/kvm ] || { echo "run-debug: /dev/kvm is not usable by $(id -un)" >&2; exit 2; }

APPEND="console=ttyS0 nokaslr rdinit=/init panic_on_warn=0 oops=panic panic=-1 kmemleak=on hvxto=${TEST_TIMEOUT:-900}"
[ -n "$ONLY" ] && APPEND="$APPEND hvxtests=$ONLY"
echo "run-debug: log $LOG"
echo "run-debug: bundle ${D##*/}, hvx.ko sha256 $(sha256sum "$D/hvx.ko" | cut -c1-16)"
# -cpu host passes VMX through (kvm_intel nested=Y on this host); the VM is capped in
# memory and CPUs and runs at low priority, because the host is shared.
echo $$ > "$OUT/run.pid"	# stop: kill "$(cat $OUT/qemu.pid)"
nice -n 10 timeout --foreground "${VM_TIMEOUT:-14400}" "$QEMU" -name hvx-safety-debug \
  -enable-kvm -cpu host -smp "${VM_CPUS:-2}" -m "${VM_MEM:-6144}" \
  -kernel "$D/bzImage" -initrd "$D/initramfs.cpio.gz" -append "$APPEND" \
  -display none -serial "file:$LOG" -no-reboot -nic none \
  -pidfile "$OUT/qemu.pid"
qrc=$?
[ $qrc = 124 ] && echo "run-debug: VM TIMEOUT (${VM_TIMEOUT:-14400}s)"
fi

# --- report ---
SPLAT='BUG:|KASAN:|UBSAN:|WARNING:|general protection fault|Oops|Kernel panic|kernel BUG|soft lockup|hard LOCKUP|rcu: INFO|rcu_sched self-detected|blocked for more than|possible circular locking|possible recursive locking|inconsistent lock state|suspicious RCU usage|sleeping function called from invalid context|scheduling while atomic|list_add corruption|list_del corruption|refcount_t:|Bad page|bad page state|stack-protector|stack guard page|unreferenced object|DEBUG_LOCKS_WARN_ON|hardened usercopy|detected buffer overflow'
awk -v splat="$SPLAT" '
  { gsub(/\r/, "") }
  /SAFETY START /  { cur = $NF; next }
  /SAFETY END /    { cur = "(between tests)"; next }
  /SAFETY RESULT / { sub(/^.*SAFETY /, "SAFETY "); print; next }
  /SAFETY BEGIN|SAFETY insmod ok/ { cur = "(module load)"; next }
  /SAFETY rmmod/   { cur = "(module unload)"; next }
  /SAFETY KMEMLEAK|SAFETY DONE|SAFETY FATAL/ { cur = "(after rmmod)"; next }
  /SAFETY\| /      { next }
  /RETBleed: WARNING: Spectre v2 mitigation/ { next }	# a notice about the host CPU, at boot
  $0 ~ splat { print "SPLAT [" (cur == "" ? "(boot)" : cur) "] " $0 }
' "$LOG" > "$OUT/report.txt"
grep -a 'SAFETY| ' "$LOG" | tr -d '\r' | sed 's/^.*SAFETY| //' > "$OUT/tests.txt"
# the tests during which hvx said the CPU lacks the Monitor Trap Flag (HVX_RUNC then fails with
# EIO): the nested VMX of some runner CPUs does not offer it (Milestone 465)
awk '{ gsub(/\r/, "") } /SAFETY START / { cur = $NF } /SAFETY END / { cur = "" }
     /hvx: Monitor Trap Flag not supported/ && cur != "" { print cur }' "$LOG" | sort -u > "$OUT/nomtf.txt"

# a PMU that counts the guest's branches, but not exactly: hvx_pmu_test's first run of 200,000,000
# branches reads another number (a runner's virtual PMU counted 199,999,999, Milestone 465). The
# tests of the PMU clock then fail or time out with every module; the bare-metal suite runs them.
PMUTESTS=" hvx_pmu_test hvx_exittick_test hvx_sched_pmu_test hvx_sched_race_test hvx_sipi_test hvx_sched_sweep_test hvx_sched_burst_test "
pmubad=$(sed -n 's/^hvx_pmu_test: A run 0: branches=\([0-9]*\) (want \([0-9]*\)).*/\1 \2/p' "$OUT/tests.txt" | head -1 |
  awk '$1 != $2 { printf "the host'"'"'s PMU counted %s of %s branches in hvx_pmu_test", $1, $2 }')

# a splat at "(boot)" came before hvx.ko was loaded: the debug kernel's own (Milestone 465 saw
# a KASAN report in handle_edge_irq during cpu_detect on some runners); shown, not counted
pass=0; fail=0; skip=0; splats=$(grep -c '^SPLAT' "$OUT/report.txt"); boot=$(grep -c '^SPLAT \[(boot)\]' "$OUT/report.txt")
splats=$((splats - boot))
while read -r _ _ name rcf _; do
  rc=${rcf#rc=}
  if grep -q "^$name: .*SKIP" "$OUT/tests.txt"; then skip=$((skip+1)); st="SKIP ($(grep -m1 "^$name: .*SKIP" "$OUT/tests.txt" | sed 's/.*SKIP[: ]*//; s/^(\(.*\))$/\1/'))"
  elif [ "$rc" = 0 ]; then pass=$((pass+1)); st=PASS
  elif grep -qx "$name" "$OUT/nomtf.txt"; then skip=$((skip+1)); st="SKIP (needs the Monitor Trap Flag; this host's nested VMX lacks it)"
  elif [ -n "$pmubad" ] && case $PMUTESTS in *" $name "*) true ;; *) false ;; esac; then skip=$((skip+1)); st="SKIP (needs an exact PMU branch clock; $pmubad)"
  elif grep "^$name: " "$OUT/tests.txt" | sed "s/^$name: //" | grep -q 'No such device\|ENODEV'; then skip=$((skip+1)); st="SKIP (needs the PMU branch clock; not available nested)"
  else fail=$((fail+1)); st="FAIL rc=$rc"; fi
  printf '  %-24s %s\n' "$name" "$st"
done < <(grep -a '^SAFETY RESULT' "$OUT/report.txt")
grep '^SPLAT' "$OUT/report.txt" | cut -c1-240 | head -n 60
grep -a 'SAFETY KMEMLEAK' "$LOG" | sed 's/^.*SAFETY /  /'
grep -q 'SAFETY DONE' "$LOG" || { echo "run-debug: the VM did not finish (crash or timeout); see $LOG"; fail=$((fail+1)); }
echo "run-debug: $pass passed, $skip skipped, $fail failed, $splats splat lines, $boot before the module ($OUT)"
[ $fail = 0 ] && [ "$splats" = 0 ]
