# The safety net of the hvx kernel module (Milestone 97)

`hv/hvx/hvx.c` stays in C (language policy in `AGENTS.md`). This is what checks it instead of a
memory-safe language: a debug test kernel that turns memory errors, undefined behaviour, lock
misuse and leaks into loud reports, and a coverage-guided fuzzer (syzkaller) of the `/dev/hvx`
ioctl interface and of the device models a guest program drives. Everything lives in
`hv/hvx/safety/`; `hv/hvx/safety/safety.sh` drives it from the Mac.

## Where things run

| step | machine | why |
|---|---|---|
| build: debug kernel, `hvx.ko` for it, tests, syzkaller, fuzzing image | the bare-metal machine (`~/hydo-safety`, nice 19, 6 jobs, paused while `/var/tmp/hydo-QUIET` exists) or the build machine | building is safe anywhere |
| run: the debug VM, the syzkaller VMs | a GitHub runner with an Intel CPU (`safety.sh runner`, Milestone 465), or the build machine (`~/hydo-safety`) | needs KVM with nested VMX; on the bare-metal machine KVM would turn VMX on next to the shared `hvx.ko` |
| prove a fix inert | the bare-metal machine, side module `/dev/hvxsafe` | real hardware, recorded fingerprints |

Each machine keeps the files in `~/$SAFETY_TREE`, by default `~/hydo-safety`. Set `SAFETY_TREE`
to use another folder, for example while another session's files are in `~/hydo-safety`.

Never start a KVM guest on the bare-metal machine. Boot it into a debug kernel only with the
user's approval, and only by the method that runs on the bare-metal machine below (Milestone 140). On the
build machine, check `free -m` first: the VM steps refuse to start unless enough memory is
available (`campaign.sh` waits up to `WAIT_MIN` minutes and stops its VMs if available memory
falls below `MEM_FLOOR`), because other people's jobs share that host.

## The debug kernel

Linux 6.8.12 (the bare-metal machine runs Ubuntu's 6.8), `defconfig` + `kvm_guest.config` +
`hv/hvx/safety/kernel/hvx-debug.config`: KASAN (generic, inline, vmalloc), kmemleak, UBSAN
(bounds, shift, bool, enum), PROVE_LOCKING, DEBUG_ATOMIC_SLEEP, DEBUG_PREEMPT with full
preemption, DEBUG_LIST, DEBUG_VM, HARDENED_USERCOPY, FORTIFY_SOURCE, the soft-lockup, hung-task
and RCU-stall detectors, KCOV with comparisons (for the fuzzer), and fault injection (failslab,
fail_page_alloc, usercopy). KVM is off, so `hvx.ko` owns VMX in the VM. `build-kernel.sh`
pins the tarball by sha256 and fixes the build identity (`KBUILD_BUILD_*`), and it fails if
any option of the fragment did not survive Kconfig. A rebuild with the same compiler gives the
same `bzImage`; the bare-metal machine (Ubuntu gcc 13.3) and the build machine (nixpkgs gcc 13.2) give different
bytes.

```
safety.sh build          # on the bare-metal machine: kernel, bundles "debug" (this tree's hvx.c)
                         # and "debug-orig" (main's hvx.c), syzkaller, fuzzing image
safety.sh push           # bare-metal machine -> Mac -> build machine
safety.sh debug          # boot it, run every test, print PASS/SKIP/FAIL and every splat
safety.sh debug hvx_repro_txlen,hvx_virtio_pci_test     # a subset
```

`run-debug.sh` boots the kernel with an initramfs (`debug-init.sh` is its `/init`), loads
`hvx.ko`, runs the deploy-metal suite (hand-written tests, several-vCPU tests), a real Linux
boot under hvx (`hvx_linux`, `hvx_boot_verify`, `hvx_disk_boot_verify`) and the reproducers
(`hvx_repro_*`), unloads the module, scans kmemleak, and attributes each splat to the test that
was running. Exit status 0 means no failure and no splat. With `DEBUG_OUT=debug-orig` it boots
the unfixed module instead, which is how each reproducer was shown to fail before its fix.
`hvx_repro_pageleak` checks that 200 VM lifecycles give their pages back (kmemleak does not
see pages from `__get_free_page`). `hvx_repro_bigalloc` (a 3 GiB VM and a 4 GiB disk) is not in
the default list because it needs a VM smaller than 3 GiB:
`VM_MEM=2048 run-debug.sh hvx_repro_bigalloc`.

`hvx_bounds_test` (Milestone 480) builds four states that held a CPU with interrupts off before
that milestone. They are a branch count far past the next tick, a long RX FIFO, an NMI to
reinject, and a virtio-blk kick of terabytes. Its first check finds out whether the module has
the bounds. A module without them is, for example, the baseline bundle `debug-orig` of an older
`main`. There the test prints `SKIP` and stops before the parts that would hold the CPU, so the
debug VM still finishes.

What the nested VM cannot cover: the build machine CPU is hybrid and KVM gives a nested guest no PMU
(M17), so `HVX_VM_PMU_CLOCK` and everything on it (the several-vCPU scheduler, tick jitter,
extra ticks, turn control, the 2-vCPU boot) fails with ENODEV there and is reported as SKIP;
Intel PT is not available nested either. Those paths are checked only by the bare-metal suite.

## The fuzzer

syzkaller (pinned commit in `syz/build-syzkaller.sh`, Go in `~/hydo-safety/go`) with
`syz/dev_hvx.txt`: every `/dev/hvx` ioctl with structured arguments (the full snapshot, the
scheduler, unsync, fault and timing policies, disk and network attach), edge-size variants,
the RAM and disk mmap windows, and the pseudo-syscall `syz_ext_hvx_guest`
(`syz/common_ext.h`, syzkaller's extension point) that assembles a guest program from
structured operations (port I/O, MMIO at the virtio BARs and the IOAPIC, MSRs, CPUID, PCI
config cycles, string I/O, control registers, single instructions, raw x86-64 text from
syzkaller's generator) plus virtqueue rings and descriptors in guest RAM, so `HVX_RUN` reaches
the exit handlers and device models. The constants come from `hvx_abi.h` (`syz/gen-const.c`),
and `syz/check-sizes.go` fails the build if a described struct differs in size from the
header's.

```
safety.sh smoke [MIN]        # bounded smoke run, 2 VMs (default 20 min); after every module change
safety.sh campaign HOURS [N] # long run in the background, N VMs (default 4), pid file
safety.sh status | stop      # crash titles, corpus and coverage; stop by pid file
```

Each fuzzing VM has 2 vCPUs and 3 GiB (`VM_MEM`; KASAN reserves about 430 MiB of it), and the
fuzzer keeps guest RAM at 8 MiB or less, because a program may hold many VMs at once; with
2 GiB VMs and 32 MiB guests the VMs ran out of memory every few minutes. `BUNDLE=debug-orig`
fuzzes the unfixed module of `main` instead (it finds the `HVX_GET_PMU` crash within a minute,
which is a quick check that the fuzzer works). Before a campaign starts, `campaign.sh` waits
for `VM count × (VM_MEM + 512) + MEM_RESERVE` MiB to be available, and its guard stops the
campaign when less than `MEM_FLOOR` MiB remain.

Results are in `~/hydo-safety/campaign/` on the build machine (`long/` or `smoke-*/`, each with
`manager.log`, `crashes/<id>/{description,log*,report*,repro.*}`); the web UI listens on
`127.0.0.1:56741` there (reach it through a forwarded port).

Why syzkaller and not a fuzzer of our own: it already does KCOV coverage feedback, VM
management, crash detection and deduplication, reproduction and minimisation to a C program,
and it handles races between threads; a structure-aware fuzzer of our own would have to rebuild
all of that. The one thing it lacks for a hypervisor — guest programs that reach the device
models — is the `syz_ext_hvx_guest` extension above.

## Hosted runners

`safety.sh runner` runs the debug VM and the fuzzer on GitHub's hosted runners (Milestone 465).
It needs no build machine. The bare-metal machine builds the bundles first (`safety.sh build`, or
`build-debug.sh` with `DEBUG_OUT` for each bundle). A bundle is one `hvx.c` built for the debug
kernel, with its tests and its initramfs, in `~/$SAFETY_TREE/<bundle>`. A baseline bundle of an
older `hvx.c` takes its own header with `HVX_ABI` (Milestone 476, tentative number), as in
`DEBUG_OUT=debug-orig HVX_C=<old hvx.c> HVX_ABI=<its hvx_abi.h> build-debug.sh`. Without it the
module is built with this tree's header, and its `HVX_GET_CAPS` names flags that its code lacks.

```
SAFETY_TREE=hydo-safety SAFETY_BUNDLES="debug debug-orig" SAFETY_REPS=6 \
  RUNNER_MIN_OK=2 safety.sh runner both 20
```

- The script packs the bundles, the debug kernel's `vmlinux` and syzkaller into a temporary
  orphan branch `tmp-safety-<time>`. The branch holds `runner.yml` as its only workflow, so no
  other workflow of the repository runs. The script deletes the branch at the end.
- A debug job runs every bundle of `SAFETY_BUNDLES` in turn on its host. The nested VMX of a
  runner depends on its CPU model, so a change is compared with its baseline in one job.
- A smoke job fuzzes one bundle for the given minutes (default 20).
- GitHub gives each job a random host, and many are AMD. A job on an AMD host fails at once.
  The script runs the failed jobs again, up to `RUNNER_TRIES` attempts (default 8). It stops
  earlier when `RUNNER_MIN_OK` jobs passed.
- `SAFETY_CPU` limits the jobs to one CPU model, for example `SAFETY_CPU=6975P-C`. A job on
  another model fails at once and runs again, as a job on an AMD host does. Use it for a change
  whose tests behave differently on one model (Milestone 502, tentative number).
- The results land in `$SAFETY_STAGE/results/<branch>/`, one folder per job. Each folder has
  `summary.txt` first, then each bundle's serial log and test output.

`run-debug.sh --report DIR` prints the report again from a downloaded `DIR/serial.log.gz`.

Nested VMX on a runner depends on its CPU model and its cloud. Milestone 465 ran three modules on
the same hosts: `main` with Milestone 451, Milestone 454's branch, and `hvx.c` before Milestone 451.
Each test below failed or skipped with all three modules alike, so these results come from the
host and not from the module:

| CPU model (runner kernel) | what the host lacks | tests that skip or fail with every module |
|---|---|---|
| Xeon Platinum 8573C (`-azure`) | the Monitor Trap Flag in nested VMX, and a PMU in the VM | 12 tests that use `HVX_RUNC` skip. 6 tests of the PMU clock skip. The 3 Linux boots fail: the guest panics in `native_io_apic_read`, and the test times out. |
| Xeon 6973P-C (`-azure`) | the Monitor Trap Flag in nested VMX, and a PMU in the VM | The same tests as on the 8573C skip or fail (Milestones 476 and 480). |
| Xeon 6975P-C (`-aws`) | an exact PMU: it counted 199,999,999 of 200,000,000 guest branches | 6 tests of the PMU clock skip. `hvx_bigram_test` fails with `HVX_EXIT_STALL`: writing 3 GiB of guest RAM takes more than 10 seconds there. |

On the 6975P-C every other test passes, and the three Linux boots give the same fingerprints
with all three modules. A debug VM takes about 50 minutes on the 8573C. On the 6975P-C it took
up to 6,398 s before Milestone 502, because the 5 tests of the PMU clock timed out after 900
seconds each. Since Milestone 502 (tentative number) the VM's init skips them there, and a
bundle's tests take about 1,360 s.
`run-debug.sh` names the reason of each skip:

- `SKIP (needs the Monitor Trap Flag; this host's nested VMX lacks it)`: hvx printed
  `Monitor Trap Flag not supported by this CPU` while the test ran.
- `SKIP (needs an exact PMU branch clock; ...)`: `hvx_pmu_test` read another branch count than
  the one the guest ran. The VM's init (`debug-init.sh`) reads that count once and then prints
  this line for each later test of the PMU clock without running it.

A splat before `hvx.ko` loads is printed but not counted. Milestone 465 saw a KASAN report in
`handle_edge_irq` in 2 boots of the debug kernel. Both came during `cpu_detect`, before the
module loaded.

The debug VM's limit on a runner is 6,600 s (`VM_TIMEOUT` in `runner.yml`). On the 6975P-C,
`merge4`'s module used 6,398 s of it in Milestone 491 (tentative number). The 5 tests of the PMU
clock took 900 s each there. Since Milestone 502 they skip there, and the tests of `main`'s module
took 1,359 s. The 3 Linux boots take about 435 s each. A test that passes the limit stops the
VM, and the tests after it never run. Every exit of a guest there is slow: the guest runs
three levels deep, so a test with many exits needs a short mode for this VM. `hvx_exitwin_test
quick` (Milestone 491) runs each kind once. The full test took 618 s there, and the quick one
54 s. With it, Milestone 491's module used 6,300 to 6,319 s on that CPU.

The AMD runners (EPYC 7763, 9V45, 9V74) have no VT-x. Many jobs get one, so a debug job of
several bundles needs `SAFETY_REPS` of 6 or more to reach two Intel hosts.

## Proving a fix inert

`hv/hvx/safety/side-check.sh` (or `safety.sh side`) builds this tree's `hvx.c` as `hvxsafe.ko`
(`/dev/hvxsafe`) on the bare-metal machine, loads it next to the shared `hvx.ko`, and runs the whole
deploy-metal suite (31 checks) and the two pinned explorer reproducers against it, one VM at a
time through `~/bin/hvx-run`, with the devshim LD_PRELOAD. `side-check.sh unload` removes it.
Do not run `hvx_repro` on the bare-metal machine: against an unfixed module several cases oops the kernel or
hold a CPU with interrupts off.

## The debug kernel on the bare-metal machine itself (Milestone 140)

The nested VM above cannot reach the PMU clock, several vCPUs, Intel PT or the real CPU's EPT
accessed/dirty flags, and it needs the build machine. `hv/hvx/safety/onbox/` instead builds a debug
kernel from the bare-metal machine's own running configuration and boots the bare-metal machine into it once, so `hvx.ko` and the
whole suite run under KASAN, kmemleak, UBSAN and lockdep on the real hardware. Each such boot needs
the user's approval.

- **The kernel.** kernel.org Linux 6.8.12 (the tarball pinned above), configured from
  `/boot/config-6.8.0-146-generic`, trimmed to the loaded modules by `make localmodconfig` (it keeps
  ahci, md raid1, igb and ext4, and `onbox.sh build` fails if one is missing), plus
  `onbox/debug.config`: KASAN (generic, inline, vmalloc), kmemleak (scanned on demand), UBSAN
  (bounds, shift, bool, enum; no trap), PROVE_LOCKING with larger lockdep tables (a whole Ubuntu
  system runs on it), DEBUG_ATOMIC_SLEEP, full preemption with DEBUG_PREEMPT, DEBUG_LIST, DEBUG_VM,
  hardened usercopy, the lockup, hung-task and workqueue detectors, EFI pstore (a panic's log
  survives the reboot), no KVM, `LOCALVERSION=-hydodbg`. Module signing stays on (the lockdown LSM
  selects it; the build makes its own key; signatures are not enforced).
- **Where it lives.** Everything is in your own tree (`~/hydo-dbg/kbuild`, `~/hydo-dbg/boot`) except
  the modules, which `modules_install` puts in `/lib/modules/6.8.12-hydodbg`. Nothing goes into
  `/boot`, so `update-grub` never lists the debug kernel and the next Ubuntu kernel update cannot make
  it the default.
- **Why kexec and not `grub-reboot`.** `/boot` is on md RAID (md2), and GRUB cannot write its
  environment block there (the generated `grub.cfg` says "GRUB lacks write support for diskfilter").
  `grub-reboot` relies on GRUB clearing `next_entry` with `save_env` at boot; on this machine that write
  fails, so the entry would be booted on every reboot, and a hang would never fall back. `kexec`
  starts the debug kernel from the running one without GRUB; every later reboot (a plain one, a
  panic, which reboots after 30 s because of `panic=30`, a soft lockup through `softlockup_panic=1`,
  or a power cycle by the machine's owner after a hang) goes through the firmware and GRUB's saved default. Ubuntu
  24.04's kexec-tools does not take over normal reboots (no `LOAD_KEXEC`, no init script).
- **GRUB's default.** The bare-metal machine had a newer Ubuntu kernel installed but never booted (6.8.0-147, which
  `/boot/vmlinuz` and GRUB's entry 0 pointed at), so a plain reboot would not have returned to the
  kernel the bare-metal machine runs. `onbox.sh grub` sets `GRUB_DEFAULT=saved`, runs `update-grub` and
  `grub-set-default 'gnulinux-advanced-<uuid>>gnulinux-6.8.0-146-generic-advanced-<uuid>'`
  (written from Linux, which can write the RAID); `grub.cfg` then selects `${saved_entry}`. Moving
  the bare-metal machine to a newer kernel is a separate decision: `grub-set-default` with that kernel's entry.

```
onbox.sh build       # on the bare-metal machine, in ~/hydo-dbg: about 30 minutes at nice 19 with 6 jobs
onbox.sh install     # modules, bzImage and initramfs; checks md raid1, mdadm, ahci, igb, ext4
onbox.sh grub        # GRUB_DEFAULT=saved, saved_entry = 6.8.0-146 (prints the checks)
onbox.sh load        # kexec -l with the running command line + panic=30 softlockup_panic=1 kasan_multi_shot
                     # write ~/m140-reboot-pending, give the other sessions 15 minutes, then:
GO=1 onbox.sh go     # exclusive module lock, /dev/hvx closed, systemctl kexec
onbox.sh module      # under the debug kernel: build this tree's hvx.ko for it and load it as hvx
debug-chain.sh       # the checks (deploy-metal runs from the Mac first: HVX_METAL_TREE=hydo-dbg)
onbox.sh scan <tag>  # kmemleak scan and every report line of dmesg, in /var/tmp/m140a
sudo reboot          # back to GRUB's saved default
```

`onbox/hvx_m138_edge_test.c` drives the edges of Milestone 138's code (the host-call port's
records, overflow, bad commits and staged bytes, the six new ioctls' refusals, the dirty log and
`HVX_RESET_VM`, 50 VM lifecycles) for the debug kernel to watch; syzkaller does not know those
ioctls yet.

`onbox.sh scan` reads the whole boot's kernel journal (`journalctl -k -b`), not `dmesg`: hvx's exit
histograms rotate the ring buffer within minutes, so a report could scroll away between scans. It
also says whether lockdep is still armed (`debug_locks` in `/proc/lockdep_stats` turns 0 after its
first report). Milestone 140's run (main's module with Milestone 138's code; docs/HISTORY.md): the
deploy-metal suite, the pinned reproducers, the lock-step and agent boot checks, the host-call port
runs, explorations with in-place reuse and the edge test gave every normal-kernel value, with no
report of any kind and no leaked object; the debug kernel booted in about 90 seconds and the bare-metal machine came
back to 6.8.0-146 with a plain reboot.
