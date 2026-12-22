#!/bin/sh
# /init of the debug test VM (Milestone 97). Runs inside QEMU under the debug kernel: loads
# hvx.ko, runs the hand-written module tests and short real-Linux guest boots under hvx,
# unloads the module, asks kmemleak for leaks, and powers off. run-debug.sh reads the serial
# log; every line this script prints for the host starts with "SAFETY ".
export PATH=/bin
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev
mount -t debugfs debugfs /sys/kernel/debug
mount -t tmpfs tmp /tmp
# console: warnings and worse only (KASAN/UBSAN/lockdep/WARN); hvx logs every HVX_RUN at
# info level, and a serial console that prints those slows the run by orders of magnitude
echo 5 > /proc/sys/kernel/printk
grep -o 'hvxtests=[^ ]*' /proc/cmdline | cut -d= -f2 | tr , ' ' > /tmp/only
T=$(cat /tmp/only)
TO=$(grep -o 'hvxto=[0-9]*' /proc/cmdline | cut -d= -f2); TO=${TO:-900}

# Leaks from boot are not ours: start the leak record from here.
echo clear > /sys/kernel/debug/kmemleak 2>/dev/null

echo "SAFETY BEGIN $(uname -r) cpus=$(grep -c ^processor /proc/cpuinfo)"
insmod /hvx/hvx.ko || { echo "SAFETY FATAL insmod rc=$?"; poweroff -f; }
echo "SAFETY insmod ok"

run() {	# name timeout cmd... ; prints the command's output prefixed, then its rc
	name=$1; to=$2; shift 2
	s=$(cut -d' ' -f1 /proc/uptime)
	timeout "$to" "$@" > /tmp/out 2>&1
	rc=$?
	e=$(cut -d' ' -f1 /proc/uptime)
	sed "s/^/SAFETY| $name: /" /tmp/out | tail -n 40
	echo "SAFETY RESULT $name rc=$rc secs=$(echo "$s $e" | awk '{printf "%d", $2-$1}') fps=$(grep -oE '\b[0-9a-f]{16}\b' /tmp/out | sort -u | tr '\n' ' ')"
}

# The tests of the PMU clock (Milestone 502, tentative number). On a host whose PMU counts the
# guest's branches but not exactly (a runner's Xeon 6975P-C counted 199,999,999 of 200,000,000,
# Milestone 493), they time out at $TO each, with every module. hvx_pmu_test's first run finds
# that once: its count of a known guest is "A run 0: branches=<n> (want <m>)". The tests below
# then print a SKIP line with the reason and cost no time. A host with an exact PMU runs them,
# and a host without a PMU too (they refuse at once with ENODEV). Every bundle boots this same
# init, so a change and its baseline skip the same tests on one host.
PMUTESTS=" hvx_exittick_test hvx_sched_pmu_test hvx_sched_race_test hvx_sipi_test hvx_sched_sweep_test hvx_sched_burst_test "
pmu_known=""; pmu_inexact=""
pmu_read() {	# reads hvx_pmu_test's output in /tmp/out
	pmu_known=1
	pmu_inexact=$(sed -n 's/^A run 0: branches=\([0-9]*\) (want \([0-9]*\)).*/\1 \2/p' /tmp/out | head -n 1 |
		awk '$1 != $2 { printf "the host'"'"'s PMU counted %s of %s branches in hvx_pmu_test", $1, $2 }')
	[ -n "$pmu_inexact" ] && echo "SAFETY PMU inexact: $pmu_inexact; the tests of the PMU clock skip"
}

for t in ${T:-$(cat /hvx/tests)}; do
	echo "SAFETY START $t"
	case $PMUTESTS in *" $t "*)
		# a list without hvx_pmu_test (hvxtests=...) gets its first run as a probe
		if [ -z "$pmu_known" ]; then
			timeout "$TO" /hvx/hvx_pmu_test > /tmp/out 2>&1
			sed 's/^/SAFETY| pmu-probe: /' /tmp/out | tail -n 12
			pmu_read
		fi
		if [ -n "$pmu_inexact" ]; then
			echo "SAFETY| $t: SKIP (needs an exact PMU branch clock; $pmu_inexact)"
			echo "SAFETY RESULT $t rc=0 secs=0 fps="
			echo "SAFETY END $t"
			continue
		fi ;;
	esac
	case $t in
	hvx_boot_verify)      run $t "$TO" /hvx/$t /guest/bzImage /guest/initramfs.cpio.gz ;;
	hvx_disk_boot_verify) run $t "$TO" /hvx/$t /guest/bzImage /guest/initramfs-disk.cpio.gz /guest/vblk-disk.img ;;
	hvx_linux)            run $t "$TO" env HVX_INPUT='echo hydo-interactive\n' /hvx/hvx_linux /guest/bzImage /guest/initramfs.cpio.gz ;;
	hvx_sched_sweep_test) run $t "$TO" /hvx/$t 2000 ;;
	# Milestone 491 (tentative number): one run of each kind; a nested VM's exits are slow
	hvx_exitwin_test)     run $t "$TO" /hvx/$t quick ;;
	hvx_repro_*)          run $t "$TO" /hvx/hvx_repro "${t#hvx_repro_}" ;;
	hvx_pmu_test)         run $t "$TO" /hvx/$t; pmu_read ;;
	*)                    run $t "$TO" /hvx/$t ;;
	esac
	# a splat during this test is attributed to it by run-debug.sh through this marker
	echo "SAFETY END $t"
done

rmmod hvx && echo "SAFETY rmmod ok" || echo "SAFETY rmmod FAILED"
# kmemleak needs two scans some seconds apart before it reports an object as leaked.
echo scan > /sys/kernel/debug/kmemleak; sleep 6; echo scan > /sys/kernel/debug/kmemleak
n=$(grep -c '^unreferenced object' /sys/kernel/debug/kmemleak)
echo "SAFETY KMEMLEAK objects=$n"
sed 's/^/SAFETY| kmemleak: /' /sys/kernel/debug/kmemleak | head -n 200
echo "SAFETY DONE"
poweroff -f
