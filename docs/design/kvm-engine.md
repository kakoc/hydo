# The KVM engine (hydo-kvm)

Status: built, run end to end on a KVM machine (the build machine, "Phase 2" below), reviewed
and verified again in Milestone 159 ("Milestone 159: the review and the second verification"),
counter loops resolved and snapshots made to share memory in Milestone 161 ("Milestone 161" at
the end); on a branch for after the first release, not merged. Crate `hydo/crates/hydo-kvm`;
guest kernel recipe `hv/kvm/linux/`; end-to-end check `hv/kvm/kvm-check.sh`.

What a user needs to know, in short: the KVM engine runs hydo's x86_64 images on any x86_64
Linux machine where the user can open `/dev/kvm` (a cloud VM with nested virtualization, a CI
runner, a laptop), with no kernel module and no root (`--backend kvm`). It gives the guest one
vCPU at the x86-64-v2 level, or at x86-64-v3 (AVX2) for images with `guest.cpu: v3` on a host
that has it (Milestone 189; images that ask for several vCPUs are refused).
Guest time is counted in VM exits that reach the engine, not in instructions, so a stretch of
guest code that makes no exit takes no guest time and gets no timer interrupt; a loop that spins
without exits is resolved when it is an exact cycle of register states, and a loop that also
counts while it spins is resolved in the rewind mode, which the host chooses by running such a
schedule again (anything else that runs without exits ends the run as invalid, SPIN). Snapshots
share the image's disk and RAM, so a worker's memory grows with what its runs write. Its
fingerprints are its own: they compare with
runs of this engine with the same guest kernel on the same kind of host CPU, never with hvx's or
the Mac engine's (across engines only verdicts compare, and `hydo repro` says so); a v3 guest's
fingerprints also differ between the performance and the efficiency cores of a hybrid CPU, so its
vCPU runs on one kind ("x86-64-v3"). It has run on an Intel machine (the build machine) and, at v2 and
v3, on GitHub's AMD runners (EPYC 7763, 9V74 and 9V45: one set of fingerprints on all three).
With `HYDO_KVM_PORTABLE_FP=1` a v2 guest's fingerprints are the same on AMD and Intel hosts
(Milestone 457, tentative number; "Fingerprints across CPU vendors"). For an image of the
fingerprint epoch 9 or later this portable form is the default (Milestone 474, tentative number;
"The portable form by default from the epoch 9").

## Why

hydo's x86_64 engine, hvx, is our own VT-x hypervisor in a kernel module. It needs bare metal (or
nested VT-x), an Intel CPU, root to load the module, and no running KVM. Most Linux machines
people test on are not like that: cloud VMs and CI runners offer KVM through nested
virtualization, many machines are AMD, and loading a module is often not allowed. The KVM engine
runs the same x86_64 agent images on stock Linux KVM (`/dev/kvm`), without a module and without
root, with the trade-offs the Mac engine (hvm) makes on Hypervisor.framework: the clock counts VM
exits, every interrupt is delivered at such an exit, one vCPU, and a guest that computes without
exits is handled by a spin observer (exact cycles, and counter loops in the rewind mode) or ends
the run as invalid (anything else).

The first Rust KVM monitor (removed in M100) failed because stock KVM cannot trap RDTSC and Linux
calibrates its clocks with it: two boots stayed bit-identical for about 730 million instructions
and then diverged at the RDTSC in `native_calibrate_cpu_early` (docs/HISTORY.md, the notes before
Milestone 1). This engine does not try to trap RDTSC. It makes the guest kernel never execute it:
a small kernel patch takes every clock of the guest from the engine's exit clock, and the guest's
CPUID says the CPU has no TSC.

## The design in one page

- **One vCPU on KVM with no in-kernel interrupt controller and no in-kernel PIT.** Every port I/O,
  MMIO access, HLT, MSR access the filter sends out, and interrupt window comes to the engine.
- **The clock is the number of those exits** (`vtime` in nanoseconds advances by
  `HYDO_KVM_STEP`, default 2500, per exit). Exits KVM handles in the kernel (EPT faults, host
  interrupts, PAUSE-loop exits) are not counted: they depend on the host. The engine's own kicks
  and single steps are not counted.
- **The guest kernel reads the clock on an I/O port** (each read is an exit, so a guest polling
  the time sees it move) and arms a one-shot timer on another port; the timer's interrupt is IRQ 0
  of an 8259 PIC the engine emulates. `rdtsc()` and `rdtsc_ordered()` in the kernel return the
  exit clock; user-space RDTSC faults (CR4.TSD) and the kernel emulates it with the same clock.
- **Interrupts are decided only at exits**, injected with `KVM_INTERRUPT` when the vCPU takes them
  before its next instruction, else at the interrupt-window exit KVM gives at the exact instruction
  where the guest can take one.
- **Nothing of the host reaches the guest**: one fixed CPUID table (the same on every host), KVM's
  paravirtual interface hidden behind another signature, every MSR KVM would answer from the host
  sent to the engine's fixed model, the PMU off, and no TLB-dependent spurious page faults (the
  guest kernel flushes at every page-table change).
- **The devices are the Mac engine's**: its virtio-mmio block device with hvx's seeded disk faults
  and its network device (hydo-hvm's `virtio` module, used as it is), its 16550 model; the
  lock-step protocol is the Mac engine's, so the host controller, agent images and the explorer
  work unchanged.
- **The images are hvx's**: the same disk image and initramfs, booted with the KVM build of the
  image's recorded kernel. No image changes, no recorded fingerprint moves.
- **Exit-free loops** are resolved at points the guest alone fixes: an exact cycle at its
  canonical state, a counter loop (Milestone 161) by a rewind to a checkpoint and a hardware
  breakpoint at its canonical instruction ("Exit-free loops", "Counter loops: the rewind mode").
- **Snapshots share memory** (Milestone 161): the disk is copy-on-write over the image file, RAM a
  sealed memory file mapped privately plus the pages that differ ("Memory: snapshots that share").
- **Fingerprints are this engine's own** (prefix `hydo-kvm-v1`); they compare with runs of this
  engine on the same kind of host, never with hvx's or hvm's.

## What was reused, and what was replaced

From the removed KVM monitor (`git show 9c5e41f^:src/vmm.rs`, `detlinux.rs`, `linux.rs`):

| reused | where now |
|---|---|
| VM and vCPU setup: `KVM_CREATE_VM`, guest RAM as one memory slot from GPA 0 (two above 3 GiB: the rest from 4 GiB), `KVM_SET_TSS_ADDR` and `KVM_SET_IDENTITY_MAP_ADDR` at `0xfffbd000`/`0xfffbc000`, the vCPU and its `kvm_run` page | `src/sys.rs` (`Kvm::fresh`) |
| long-mode entry state (page tables, GDT, segments, CR0/CR4/EFER) and the bzImage loader | already ported into hydo-hvx's boot recipe in M14; called as it is (`src/boot.rs`) |
| interrupt injection with `KVM_INTERRUPT`, `ready_for_interrupt_injection` and `request_interrupt_window` | `src/vmm.rs` (`deliver`), as the delivery rule |
| finishing an I/O instruction with a `KVM_RUN` that has `immediate_exit` set (the monitor's `drain_pending_io`) | `Cpu::complete`, now after every exit that needs it, not only before a snapshot (see "Completion") |
| single-stepping with `KVM_SET_GUEST_DEBUG` (its instruction clock) | the spin observer's steps (`src/spin.rs`) |
| the snapshot's parts: regs, sregs, FPU, `kvm_vcpu_events`, RAM, device state | `CpuState` (`src/cpu.rs`), plus the KVM-owned MSRs and the debug registers |
| the CPUID masking of RDRAND and RDSEED and the dropped kvmclock leaf | replaced by one fixed table (`src/cpuid.rs`) |
| per-VM device state, never process-global (its port-0x61 bug: two boots in one process shared state and diverged) | every device's state is in `Mach` and saved with the snapshot |

Replaced: the `kvm-ioctls`/`kvm-bindings` crates (hand-written ABI types in `src/abi.rs` with
a C probe against `<linux/kvm.h>`, as hydo-hvx does for `hvx_abi.h`; no new dependency), the
in-kernel irqchip of its Linux boot (an engine PIC), the instruction clock with single-step and the
PMU fast path (an exit-count clock; the PMU skid and descheduling problems it fought are gone with
it), and the host's supported CPUID (a fixed table).

Every point where the monitor lost determinism, from its history and code, and what this engine
does about each:

1. **RDTSC in Linux's calibration** (`native_calibrate_cpu_early`): the TSC rate is host time and
   KVM cannot trap RDTSC. Closed: the guest's CPUID has no TSC, `rdtsc()` and `rdtsc_ordered()`
   read the exit clock, and `vmlinux` contains no RDTSC, RDTSCP or RDPID instruction at all
   (`hv/kvm/linux/audit-rdtsc.sh`).
2. **kvmclock** (the shared page KVM stamps with host time): closed by the hypervisor signature
   (`hydo-kvm-x86`, not `KVMKVMKVM`), so the guest never enables any KVM paravirtual feature, and
   by the guest config (`CONFIG_KVM_GUEST=n`).
3. **RDRAND/RDSEED**: hidden in CPUID; on Intel KVM also makes them fault (`RDRAND exiting` when
   the guest's CPUID lacks them).
4. **The in-kernel LAPIC timer and PIT** fire on host time: no in-kernel irqchip and no PIT are
   created; the guest's timer is the engine's.
5. **PMU overflow skid and descheduling** (the instruction clock's fast path): no PMU clock; KVM's
   PMU is disabled for the VM where the host allows it, and hidden in CPUID either way.
6. **A snapshot between the two halves of an I/O instruction**: every such instruction is
   completed before the engine looks at the guest again.
7. **Process-global device state** shared by two VMs of one process: none.
8. **The IA32_TSC write** it used to reset the TSC: not needed; the MSR is the engine's (reads
   give the exit clock, writes are ignored).

## The clock and the guest kernel

`hv/kvm/linux/hydo-kvm-guest.patch` (C, against Linux 6.6.35) adds `CONFIG_HYDO_KVM_GUEST` and
`arch/x86/kernel/hydo.c`, a hypervisor platform detected by the CPUID signature:

- I/O ports (`arch/x86/include/asm/hydo.h`): `0x5e0` the clock (read with `rep insl` of two
  dwords: one instruction, one exit, the low and high half of the same exit's value), `0x5e4` the
  wall clock at boot (a constant of the engine, 2026-01-01T00:00:00Z), `0x5e8` the one-shot timer
  (nanoseconds from now; 0 disarms; the engine disarms it when it delivers its interrupt), `0x5ec`
  power off (1) and reset (2).
- A clocksource `hydo` (rating 450, 1 GHz), `sched_clock` through `paravirt_set_sched_clock`, a
  one-shot clock event device on IRQ 0 of the 8259 (the APIC is hidden, so Linux keeps the PIC),
  `get_wallclock`, a preset `loops_per_jiffy` (100,000: the calibration loop would wait for a
  jiffy without making an exit and spin forever), no CMOS RTC, no i8042, power off and restart.
- `rdtsc()` and `rdtsc_ordered()` (`asm/msr.h`) return the exit clock. With the TSC hidden in
  CPUID almost nothing calls them; `random_get_entropy()` and `get_cycles()` do, at every
  interrupt, and now read the exit clock (an exit each).
- CR4.TSD is set at boot and kept set across context switches (the per-task `PR_SET_TSC` toggle
  no longer clears it); user-space RDTSC faults with #GP, and the #GP handler emulates it with the
  exit clock (a task that asked for `PR_TSC_SIGSEGV` still gets its signal).
- **A TLB flush at every change of a present page-table entry** (`pte_needs_flush` and
  `huge_pmd_needs_flush` return true; `ptep_set_access_flags` flushes the page). x86 Linux skips
  the flush when it only adds permissions (`mprotect` to writable, a fault or GUP that makes a
  PTE writable) and relies on the CPU to fault on the stale entry and find nothing to do. Whether
  the stale entry is still cached depends on the host (the TLB's size, what the host evicted), and
  the spurious fault is counted by the guest (`vm_event_states` PGFAULT, a task's `min_flt`):
  found in phase 2 as two bytes of guest RAM that differed in 4 of 100 runs on the efficiency
  cores of a hybrid CPU, gone with the flush (0 of 150).
- **A TLB flush when the accessed bit is cleared** (`ptep_clear_flush_young`, Milestone 159):
  x86 Linux clears a page's accessed bit for reclaim without a flush, and the CPU sets the bit
  again only on a TLB miss, so whether the next access marks the page young depends on what the
  host's TLB kept, and with it which pages reclaim keeps (only under memory pressure in the
  guest). Found in the review, not in a run.
- **A clock read in every `sched_yield`**, so a thread that yields while it waits for a timeout
  sees the time move (a yield alone is no exit).

Why port reads and not a page the engine updates: a value written into guest memory at each exit
would let a guest read the time without an exit, but a loop that polls the time until it passes a
deadline would then never see it move (no exit, no tick) and would spin. With a port read each
observation is an exit, which advances the clock, as the Mac engine's trapped counter reads do.
From the fingerprint epoch 12 the guest counts its reads in such a page, and each read moves the
clock by a step: "The clock page" below.

The configuration (`hv/kvm/linux/hydo-kvm.config`, on top of allnoconfig) builds every driver in
(`CONFIG_MODULES=n`): virtio-mmio (devices named on the command line), virtio-blk and -net, ext4,
the 8250, network namespaces, veth, bridge, IPv6, policy routing, iptables with NFQUEUE, the
netem, prio and u32 schedulers: the features the Mac guest kernels have for the same images. One
CPU (`CONFIG_SMP=n`), no ACPI, no PCI, HZ 250, no stack protector (its canary would come from the
random pool before it is seeded).

The kernel command line: hydo-hvx's without the words this kernel does not know (an unknown word
would reach the image's `/init` as an argument), plus `io_delay=none` and one
`virtio_mmio.device=512@<base>:<irq>` per device, and ` quiet loglevel=1` as on the other engines.

### The build (pinned, reproducible)

`hv/kvm/linux/kernel.nix` builds it with the pinned nixpkgs (NixOS 24.05 `89c49874`, the one
docs/BUILD-PINS.md uses everywhere) from kernel.org's `linux-6.6.35.tar.xz` (sha256
`fce3ee72…`, the tarball of the Mac netns kernel); `hv/kvm/linux/build-kernel.sh` runs it with
`nice -n 19`, at most 8 jobs, and `CHECK=1` rebuilds it with `nix-build --check`. Fixed
`KBUILD_BUILD_*` values, and no build-id notes: the kernel's is hashed before `scripts/sorttable`
sorts the exception and ORC tables in place, and the vDSO's (20 bytes of `raw_data` in the
kernel's `.rodata`) differed in a build outside Nix's sandbox.

| output | sha256 |
|---|---|
| `bzImage-kvm` | `d50fbc67261a2544404d7a5f3e7a79cabe3b0a2e1f455158ccc5369d878d6207` |
| `bzImage-kvm.config` | `412c482c740b37f05c68d951b0b358775d4f72cb54b1e1948eaf7c6a81f564e5` |

The pin is Milestone 159's (store path `7hqyd9n0…-hydo-kvm-guest-kernel-6.6.35`, the recipe with
the accessed-bit flush): built with `nix-build` and rebuilt with `nix-build --check` on the build
machine, sandboxed, with the same bytes. The previous pin, `319b234e…` (store path `5kp5mg03…`,
the recipe without that flush), was rebuilt from the transplanted recipe in Milestone 159 with
`nix-build --check` too and gave its pinned bytes again.

Reproducibility: every version of the recipe was built twice on the build machine (`nix-build`
and `nix-build --check`, sandboxed) with the same bytes; before Milestone 159 the same store path
also came out of the bare-metal machine's single-user Nix (no sandbox) with the same bytes on its
first build (the current pin was not built there). Its
`--check` rebuilds without a sandbox differed: first in the vDSO's build-id (removed), then, with
equal `vmlinux` bytes, in the compressed payload of `bzImage`; a pin should be made with a
sandboxed Nix (the default of a multi-user installation).

`hv/kvm/linux/audit-rdtsc.sh` disassembles `vmlinux` and lists every RDTSC, RDTSCP, RDPID,
RDRAND, RDSEED and RDPMC (10 sites in the pinned kernel, checked again in Milestone 159): there
is no RDTSC, RDTSCP or RDPID; RDRAND and RDSEED appear only in
`x86_init_rdrand`, `extract_entropy` and `random_init_early`, each behind its CPUID feature bit,
which the guest does not have; RDPMC only in the perf PMU driver, which does not start without the
architectural PMU leaf (family 6 model 15 has no P6 PMU driver either).

## The clock page (Milestone 564, tentative number, the fingerprint epoch 12)

Two kinds of stop took most of a KVM exploration's host time on GitHub's runners in Milestone
564's measurement. One is the guest's read of the clock port. The other is the system-call
clock's breakpoint (Milestone 498, tentative number), a stop at every system call. The guest kernels of the epoch 12
(`bzImage-kvm-io-sc-pv` and the three others) make neither of them. When the engine offers it,
the guest reads the clock from a page of its own memory, the clock page, and counts its system
calls there. The patch is `hv/kvm/linux/hydo-kvm-clockpage.patch`, applied after the other
patches (`kernel-procio.nix` with `clockpage = true`, `CLOCKPAGE=1 sh
hv/kvm/linux/build-kernel.sh`).

**The protocol.** An IN of `0x5ec` gives the engine's interface version. The engine answers 2
when it offers the page: one vCPU, and none of the clocks that need every read to be an exit
(`guest.clock_jitter`, `guest.work_clock`, the branch tick). The kernel then writes the page's
physical address to the port `0x5f4` in an early initcall. The page holds six 64-bit fields:

| field | written by | meaning |
|---|---|---|
| `now` | the engine, at every exit | the clock after the exit, in ns |
| `room` | the engine, at every exit | the reads that may stay in memory before the next must be an exit |
| `reads` | the guest | the reads in memory since the last exit |
| `sys` | the guest | the system calls since the last exit |
| `step` | the engine, at the registration | the ns of one exit (`HYDO_KVM_STEP`) |
| `sys_k` | the engine, at the registration | the k of the system-call clock |

**A read.** The kernel's `hydo_clock()` adds one to `reads`. While the count is at most `room`,
it returns `now + reads × step` and sets `sys` to 0. Else it reads the port, which is an exit.
At every real exit the engine adds the guest's `reads` to its exit count and to the clock, one
step each, and sets `reads` and `sys` to 0. So the n-th read since an exit gives the value that
the port gives when every read is an exit, and the exit count is the same too.

**The room.** The engine computes `room` from its next event: the timer's deadline with its
tick-jitter delay, a device's completion (`Vmm::next_event`), a preemption point of the
schedule, and the phase's exit budget. The first read that would reach such an event is a port
read. So the engine sees the event at the exit where it saw it before, and the interrupt comes
at the same instruction. Without any event the room is 65,536 reads. The engine writes `now` and
`room` only after an exit or a jump of the clock, never after a kick alone. So the page's values
are a function of the guest's state at exits, as every other input of the guest is.

**A system call.** `do_syscall_64` adds one to `sys` before it enables interrupts. At the `sys_k`-th
call since an exit it writes the port `0x5f8`, an exit that the engine counts with the
system-call clock's steps (8 for 64 calls). This is the event that the breakpoint at `LSTAR` made
before. With the page the engine removes that breakpoint, unless the loop clock needs it for its
choice of addresses at each system call.

**What a guest sees.** The values of the clock are the ones of reads that exit. What changes is
the exits themselves. A stop of the lock-step protocol and typed input come at the next real exit
after their exit count, not at a read in memory. The kernel is another build too. So every KVM
value moves with the epoch 12, and an image of the epochs 10 and 11 keeps its kernel and its
values. The machine's state hashes the page's address only when it is set, so the fingerprints
of every earlier epoch stay. `HYDO_KVM_CLOCK_PAGE=0` makes the engine answer 1, and a kernel of
the epoch 12 then reads the port as before.

**Why the reads stay correct.** A read in memory makes no exit, so no interrupt can come in the
middle of one on one vCPU: KVM injects an interrupt only at an exit. A loop that polls the clock
sees it move, one step per read, and makes an exit at most `room` reads later, so it never spins
without exits. A loop that reads the clock stores into the page in every pass, so the spin
observer never proves it a cycle. So at a watchdog's kick the engine first compares the page's
`reads` and `sys` with their values at the last kick or exit. When they moved, the guest runs on
without a look (`Vmm::pv_moved`). A look changes nothing in a run that it does not resolve, so
this moves no value; in Redis's exploration the looks fell from 686 to 71.

## The console's strings (Milestone 569, tentative number, the fingerprint epoch 12)

The console is the guest's 16550 serial port on the ports `0x3f8` to `0x3ff`. It carries the
kernel's log, the agent's records with the services' output, and the host's typed input to the
agent. On KVM each access to one of its registers is a VM exit:

- A line of the kernel's log costs one exit for each byte, a status register (LSR) read for
  each 16 bytes, and three exits for the interrupt-enable register (IER).
- A write of the agent to its tty costs one exit for each byte. Its transmitter interrupt costs
  exits for the IIR, LSR, and IER registers and for the PIC.
- A typed byte costs a read of the receive register (RBR) and a read of LSR. Its interrupt costs
  two IIR reads, an LSR read, an MSR read, and the PIC's exits.

A string `OUT` (`rep outsb`) does not help: stock KVM emulates it with one exit to the engine
for each byte.

**The protocol.** The interface version (an IN of `0x5ec`) is 3 when the engine offers the
clock page and the console's strings. The kernel reads it once, at the page's registration, so
the console's strings exist only where the page does: one vCPU, the epoch 12's kernels, and the
engine's offer. The clock page's first 64 bytes are its fields, the next 3,776 bytes are the
output area, and the last 256 bytes are the input area. The port `0x5fc` works in both
directions:

- An OUT of a count `n` hands the engine the output area's first `n` bytes. At that exit the
  engine appends them to the console, in order.
- An IN makes the engine move up to 256 bytes of typed input from its receive queue into the
  input area, and gives their count. The bytes leave the queue as the RBR reads took them.

**The kernel's side.** `hv/kvm/linux/hydo-kvm-console.patch` comes after the clock page's patch
in the same four kernels (`bzImage-kvm-io-sc-pv` and the three others). It changes the 8250
driver in four places:

- `serial8250_console_write`, the kernel's log: the whole string with `\r` before each `\n`,
  as the driver writes a line, without the IER and LSR accesses.
- `serial8250_tx_chars`, a write to the tty: every pending byte of the transmit buffer, then the
  wake-up of the writer and the end of the transmission.
- `__start_tx`: the bytes go out at once, from the write itself, instead of from the
  transmitter's interrupt. The driver's `UART_BUG_TXEN` path calls `serial8250_tx_chars` there
  too.
- `serial8250_handle_irq`: one IN takes the typed bytes into the tty's buffer, without LSR and
  MSR. While more bytes wait, the line stays up, and the 8250 core's next pass takes them.

The early console (`earlyprintk`) and the real console's first lines keep their byte writes:
they come before the clock page's registration, an early initcall.

**What a guest sees.** The console and the agent receive the same bytes in the same order. The
guest makes fewer exits, and its clock counts exits, so its clock moves less while it writes or
reads, and every KVM value of the epoch 12 moves. `HYDO_KVM_CONSOLE_STRINGS=0` makes the engine
answer 2, and a kernel of the epoch 12 uses the 16550's registers as before. An epoch-11 image
boots a kernel without the patch and the engine answers 1, so its values stay. The engine serves
the port whenever the page is registered. So a snapshot of a guest that chose the strings at its
boot runs on in an engine that does not offer them. The tests
`the_console_strings_give_the_same_bytes_in_one_exit_each` and
`typed_input_comes_through_the_clock_page_in_one_exit` check the bytes, the exits, and the
repeat.

## Images and the kernel an image names

An x86_64 image records the kernel its root and initramfs were made for (M155,
`/etc/hydo/image.json`: hvx's `bzImage` by sha256). Decision: `hydo build` does not change. The
engine pairs each recorded kernel with its KVM build (`hydo_kvm::kernel::TWINS`, today one pair:
hvx's `0a9ede35…` with `bzImage-kvm` `d50fbc67…`) and looks the KVM build up by sha256 where the
image's files are looked up (the release's `guest/`, a tree's `build/` and `hv/kvm/linux/out/`);
`HYDO_KVM_KERNEL` names another file. Why: a new field in the record would change the bytes of
every image built afterwards (the record is inside the image), and so every recorded fingerprint
of the other engines; with a pairing table every existing image runs on the KVM engine as it is,
and the record keeps meaning "the kernel lineage this image was built for". When a later hydo
changes the guest kernel, the new kernel gets its KVM twin in the same table.

Since the fingerprint epoch 3 (Milestone 234, docs/design/guest-cgroups.md) the table has a
second twin of hvx's kernel: `bzImage-kvm-cg` (and `bzImage-kvm-smp-cg`), the same kernel with
cgroups. hvx's kernel did not change, so its sha256 cannot tell the images apart. Each twin
therefore names the epochs of the images it boots, and `hydo_kvm::kernel::twin_for` takes the
epoch from the image's record. An image built at epoch 2 or before keeps `bzImage-kvm`.

The image's initramfs is used as it is: it insmods hvx's kernel's modules, which fail on this
kernel (it has every driver built in), and it goes on to mount `/dev/vda1` and switch to it, as it
was written to do (its errors are ignored by design). The host controller's own `insmod`s of
network modules are ignored the same way.

## `/proc/<pid>/io` in the guest (Milestones 373 and 376)

Before the fingerprint epoch 7 the KVM guest kernels were allnoconfig with the fragments of
`hv/kvm/linux/`, and no fragment set `CONFIG_TASKSTATS`, `CONFIG_TASK_XACCT` or
`CONFIG_TASK_IO_ACCOUNTING`. So the guest had no `/proc/<pid>/io`: in a guest of the Typesense
example, `cat /proc/self/io` answered `No such file or directory` (Milestone 373). The Mac guest kernels are made the same way (`hv/hvm/linux/hvm.config` on
allnoconfig). hvx's `bzImage` is nixpkgs's `linux_6_6`, which has the file.

Typesense 30.2 stops with SIGSEGV at every start without the file, also for `--version`. The
backtrace from a run on a runner, with an open of `/proc/self/io` made to fail with ENOENT:

```text
#0  std::__cxx11::basic_string<...>::empty() const
#1  google::LogMessage::Init(char const*, int, int, void (google::LogMessage::*)())
#3  google::ErrnoLogMessage::ErrnoLogMessage(...)
#4  bvar::read_proc_io(bvar::ProcIO*)
#14 __static_initialization_and_destruction_0(int, int)
#15 _GLOBAL__sub_I_default_variables.cpp
```

brpc's `bvar` reads the file in a static initializer and logs its failure with glog before glog
is set up. Typesense's commit `b708744220` (#3093, 2026-10-28, for WSL) patches the log line to
`fprintf`, and apache/brpc's `default_variables.cpp` has the same `fprintf`; no Typesense release
has the patch yet. Other programs read the file too. VictoriaMetrics' `metrics` package
(`process_metrics_linux.go`) logs an `ERROR` line once, which a manifest's `errors:` scan would
report. psutil's `Process.io_counters()`, Apache Doris's and Apache Impala's process counters,
and Dovecot's and cyrus-imapd's statistics read it as well. The JDK's sources and the Prometheus
Go client's process collector do not.

**What Milestone 376 built.** The proposal of Milestone 373, which the user agreed to:

- `hv/kvm/linux/hydo-kvm-procio.config` and `hv/hvm/explore/hvm-procio.config` set
  `CONFIG_TASKSTATS=y`, `CONFIG_TASK_XACCT=y` and `CONFIG_TASK_IO_ACCOUNTING=y`, and keep
  `CONFIG_TASK_DELAY_ACCT` and `CONFIG_BSD_PROCESS_ACCT` off. Delay accounting reads the clock at
  every wait, and process accounting writes a file.
- New builds beside the current ones, in the way of Milestone 234's builds with cgroups: the
  lists of the kernels with cgroups and of the variant `containers` with those lines appended
  (`hv/kvm/linux/kernel-procio.nix`, `PROCIO=1` of `build-kernel.sh`, `build-guest-cg.sh` and
  `build-guest-containers.sh`). Each new `.config` differs from its predecessor's in four lines:
  the three options and `# CONFIG_TASK_DELAY_ACCT is not set`. docs/BUILD-PINS.md "The guest
  kernels with /proc/<pid>/io" has the pins.
- `hydo_image::EPOCH` is 7. `hydo_kvm::kernel` gives the builds with cgroups the epochs from 3
  on without I/O accounting, and the new builds the epochs from 7 on with it
  (`Twin::proc_io`). An arm64 image's record names its kernel itself.
- `guest.proc_io: false` (a format-1 addition) writes `"proc_io": false` into the image's record
  (`hydo_image::ImageRecord::proc_io`), and the image boots the builds of epoch 6. An image built
  before epoch 7 keeps its kernel and its values.
- The counters count the guest's own reads and writes, so they are the same in every run of one
  schedule and add no nondeterminism. The kernel accounts them at each system call and block
  request, and no timer reads them.

hvx's kernel did not change. Its `.config` (`extract-ikconfig` of `bzImage` `0a9ede35…`) has
`CONFIG_TASKSTATS=y`, `CONFIG_TASK_DELAY_ACCT=y`, `CONFIG_TASK_XACCT=y` and
`CONFIG_TASK_IO_ACCOUNTING=y`, as nixpkgs's `linux_6_6` sets them.

## SYN cookies in the guest (Milestones 498 and 510, tentative numbers)

A SYN cookie is a TCP connection request's answer that the kernel encodes in the sequence number
when the listener's queue of waiting connections is full. Linux sends one only with
`CONFIG_SYN_COOKIES`; without it, the kernel drops every request to a full queue. A listener with
a backlog of 0 has a full queue from the start. Each RabbitMQ stream replica listens so (osiris's
`listener_opts`), so on the KVM and Mac guest kernels a stream's writer never reached its
replicas, and the guest logged `Possible SYN flooding on port 0.0.0.0:6174. Dropping request.`
(Milestone 498).

Milestone 510 added the option in new builds beside the kernels of the epoch 7:

- `hv/kvm/linux/hydo-kvm-syncookies.config` and `hv/hvm/explore/hvm-syncookies.config` hold the
  one line `CONFIG_SYN_COOKIES=y`. It depends on `CONFIG_INET` alone. With it the default of
  `net.ipv4.tcp_syncookies` is 1, so the kernel sends cookies only to a full queue, and a
  listener with a normal backlog sees no change.
- `kernel-procio.nix` with `syncookies = true` (`SYNCOOKIES=1` of `build-kernel.sh`) and
  `SYNCOOKIES=1` of `build-guest-cg.sh` and `build-guest-containers.sh` append the line. Each
  `.config` differs from its predecessor's in that line. With `syncookies = false` the recipe's
  derivations are those of before, byte for byte. docs/BUILD-PINS.md "The guest kernels with SYN
  cookies" has the pins.
- `hydo_image::EpochDefaults::syn_cookies` is true from the epoch 10, and `hydo_image::EPOCH`
  stays 9. `hydo_kvm::kernel` gives the kernels of the epoch 7 the epochs 7 to 9, and the new
  builds the epochs from 10 (`Twin::syn_cookies`). An arm64 image of the epoch 10 names its new
  kernel in its record (`hydo_image::kernels::record_at`). An image with `guest.proc_io: false`
  keeps the builds of the epoch 6.
- The cookie's secret comes from the guest's own random numbers, and its time from the guest's
  clock, so it adds nothing that differs between two runs of one schedule. The RDTSC audit of each
  new `vmlinux` lists the 10 sites of `bzImage-kvm-cg`.

hvx's kernel did not change: nixpkgs's configuration of `linux_6_6` has `CONFIG_SYN_COOKIES=y`.

## Devices and layout

| what | where |
|---|---|
| guest RAM | 256..8192 MiB: up to 3 GiB from GPA 0 (below the devices), the rest from GPA 4 GiB (`layout::ram_blocks`); e820 as hvx |
| 8259 PIC pair | ports `0x20/0x21`, `0xa0/0xa1`; every line level-triggered, fixed priorities |
| hydo clock, wall clock, timer, power | ports `0x5e0`, `0x5e4`, `0x5e8` (IRQ 0), `0x5ec` |
| the clock page's registration, the system-call clock's event (epoch 12) | ports `0x5f4`, `0x5f8` ("The clock page") |
| the console's strings (epoch 12) | port `0x5fc` ("The console's strings") |
| 16550 UART (the console, the agent's channel) | ports `0x3f8..0x3ff`, IRQ 4 |
| virtio-mmio block (the image's disk) | `0xd0000000`, IRQ 5 |
| virtio-mmio network (when asked) | `0xd0000200`, IRQ 6 |
| KVM's TSS and identity map | `0xfffbc000..0xfffc0000` |
| any other port | reads all ones, writes ignored (`HYDO_KVM_TRACE_UNKNOWN=1` lists them) |
| any other MMIO | reads zero, writes ignored |

The PIC (`src/pic.rs`) treats every line as level-triggered: a line's request bit is its device's
level, recomputed at every exit, as the Mac engine's GIC pending bits are. So a device that keeps
its line up after an EOI interrupts again, and the virtio devices' level semantics (the line stays
up until the driver acknowledges) need no edge logic. The commands Linux's i8259 driver uses are
emulated (ICW1-4, masks, specific and non-specific EOI, IRR/ISR reads, poll, auto-EOI).

The virtio devices are hydo-hvm's (`virtio::Virtio`), unchanged: the engine translates their
guest addresses (`0xd0000000 + i*0x200` to the Mac's `0x0a000000 + i*0x200`) and gives them guest
RAM from address 0. The disk is the whole image file (the root on `vda1`, the data on `vda2`), with
the flush-aware fault class at probability 0 at boot so the guest negotiates FLUSH, and the
schedule's `disk=`/`dseed=` arming hvx's seeded classes. A power cut keeps only the flushed bytes
and runs the recovery boot from the host's S0, as on the Mac. Snapshots share the disk and RAM
with the image and with each other ("Memory: snapshots that share", Milestone 161; until then a
2.4 GB stack image cost 2.4 GB per snapshot).

## Memory: snapshots that share (Milestone 161)

Until Milestone 161 every snapshot (the host's S0 and S1, every SNAP, the durable disk kept at a
power cut) held a full copy of guest RAM and of the disk image, and the live VM held one more: one
`hydo run` of the stack image peaked at 12.3 GB, an exploration worker on it at 10 GB. Now a
snapshot costs what the runs changed:

- **The disk** (hydo-hvm's `disk::Disk`, the virtio block device of both engines that use it):
  the image file is the base, mapped read-only and private (its pages are the page cache, shared
  by every process that reads the image, and the kernel drops them under memory pressure; where
  the file cannot be mapped it is read once). The 4 KiB blocks a run writes are held in a
  two-level table of reference-counted blocks (chunks of 512 blocks, 2 MiB of disk each). A copy
  (a snapshot, the durable image of a power cut, a checkpoint of the rewind mode) copies the
  table's top level, a few thousand pointers for a disk of gigabytes, and shares every block; a
  write copies a block, or a chunk's table, only while a copy shares it. The volatile write
  cache's data and the network device's capture buffer are shared the same way. Every read, the
  hash and `HVM_DISK_OUT` see exactly the bytes the flat image held (`disk::tests`), so no
  fingerprint moves (the Mac engine's included). `HVM_DISK_OUT` is written to a new file that
  then takes the name, so a path the base is mapped from is never rewritten under the mapping.
  The image file must not be rebuilt while an engine runs from it; that was never supported
  (workers that booted before and after a rebuild already ran different images).
- **RAM** (`mem::RamBase`, `mem::RamImage`): the host's S0 and S1, which every run restores, each
  become a base: RAM's nonzero pages written into a sealed memory file (`memfd`, zero pages left
  as holes), and guest RAM is then mapped from it privately, so that a page reads the base until
  it is written and only written pages take memory of their own (the kernel copies a page at its
  first write, whether the guest writes it through KVM or a device does). Which pages those are
  comes from the kernel's page map (`/proc/self/pagemap`: present and not the file's, or swapped
  out; where the page map cannot be read, every page is compared with the base, the same answer).
  Any other snapshot (a SNAP during a run) keeps only those pages. A restore maps the snapshot's
  base again, which drops every page of the run before it at once, writes the snapshot's own
  pages back, and creates the fresh VM as before. The fingerprint still hashes every byte of RAM
  in order (`mix64` page by page gives the value of `mix64` over all of RAM): RAM's own pages from
  RAM, the others from the base's read-only view, a hole's zeros without reading it (reading a
  hole through a mapping would give it memory). S0 and S1 are taken during the boot, which goes
  on in the same VM: guest RAM is remapped under the running VM, with the same bytes, and KVM
  follows the new mapping (its MMU notifier drops the old pages' entries); nothing of it is
  visible to the guest.

  Since Milestone 576 (tentative number), with `HYDO_KVM_WRITTEN_PAGES=1`, a restore to the base
  that guest RAM is mapped from already does not map all of RAM again. The page map names the pages written since the base, the
  engine's own writes included, and only those go back to the base (`madvise(MADV_DONTNEED)` of
  the private mapping, `mem::Mem::drop_pages`). Each then reads the base's bytes again, as after a
  new mapping, and every other page stays mapped, so the next run does not fault it in again.
  The bytes are the same, so no value moves. It is off by default, so a restore maps all of RAM
  again, because its measurement found no gain on KVM (Milestone 576 in docs/HISTORY.md). KVM's own dirty-page log is not needed for this: it does not see the engine's writes,
  and the page map already names every page that differs from the base.

The measurements (the build machine, one VM at a time, `hydo run` and `hydo explore` with the
engine in hydo's process; memory is the largest proportional set size seen, `/proc/<pid>/smaps_rollup`
sampled every 0.2 s, in MiB, with the image file's page cache that the run read listed apart,
since it is shared and the kernel can drop it; before = the KVM branch at 7728ccc, after = this
milestone; every fingerprint and verdict the same before and after):

| run | before | after |
|---|---|---|
| Redis, `disk=none \| run` (boot, S0, S1, the run) | 2,494 MiB, 1.9 s | 225 MiB (anonymous 7, memory files 83, image file and program 134), 1.1 s |
| Redis, `disk=cut \| run C=12 R=everysec` (a power cut and the recovery boot) | 3,468 MiB (peak 3,598), 2.5 s | 230 MiB (anonymous 12, memory files 83, files 134), 1.1 s |
| Redis, exploration, 20 seeds, swarm, 1 worker (46 runs) | 3,600 MiB; 36.8 s, 0.64 s per run | 238 MiB; 29.7 s, 0.58 s per run |
| Redis, the same with 2 workers | 7,191 MiB; 20.2 s | 482 MiB; 15.4 s |
| stack (old order service), the pinned reproducers' schedule | 12,301 MiB, 21.4 s | 3,592 MiB, of which 2,310 the image file's page cache (anonymous 878, memory files 455); 18.9 s |
| stack, exploration, 6 seeds, 1 worker (7 runs) | 10,000 MiB; 46.5 s, 4.50 s per run | 3,221 MiB, of which 2,312 the image file's page cache (anonymous 880, memory files 460); 43.1 s, 4.56 s per run |

A stack worker's own memory is about 1.3 GB (the run's written RAM pages and disk blocks, and the
two bases' nonzero pages) where it was 10 GB; the 2.3 GB of the image file are the page cache's,
shared by every worker and process that reads the image. The time per run is the same within
noise (Redis 0.62-0.64 s before, 0.56-0.58 s after, over three explorations each; the stack
4.43-4.50 s and 4.49-4.56 s); a boot is faster (no full copies at S0 and S1; Redis `hydo run`
1.9 s to 1.1 s).

## The interrupt delivery rule and completion

At the top of the run loop (after the lock-step stop hook) the engine recomputes the device
levels; if the PIC has a vector:

- if KVM says the vCPU can take an external interrupt now (`ready_for_interrupt_injection`: IF
  set, no STI or MOV SS shadow, nothing already being injected), the engine acknowledges it (the
  PIC's INTA: ISR set, the timer disarmed when it is IRQ 0) and injects it with `KVM_INTERRUPT`;
  the CPU takes it at VM entry, before the next guest instruction;
- else it sets `request_interrupt_window`, and KVM exits to the engine at the first instruction
  boundary where the guest can take one: an architectural VM exit, as exact as any other; that
  exit is counted, and the decision is made again there.

**Completion.** KVM finishes an I/O, MMIO or MSR instruction only on the next `KVM_RUN`. The engine
finishes it at once, with a `KVM_RUN` that has `immediate_exit` set (KVM completes the instruction
and returns without entering the guest), before the stop hook and the interrupt decision run. Why
always, not only before a snapshot: KVM's readiness depends on whether the instruction is finished
(an `IN` right after `STI` is in the STI shadow until it completes), so a decision made before the
completion in one run and after it in a resumed one would differ. A string I/O instruction longer
than one batch gives its next exit from the completion; it is counted and handled at once.

**Idle.** KVM returns HLT to the engine. With interrupts on and nothing pending, the clock jumps
to the next event the guest can wait for (the timer's deadline with its tick-jitter delay, a
device's completion), as on the Mac; with nothing armed the run stops (`guest idle with no
timer`); a HLT with interrupts off is a halted machine.

## Exit-free loops: the spin observer

A guest that computes without an exit gets no interrupt and no time. On one vCPU, a thread that
spins on a flag another thread must set waits forever: found in phase 2, where `mysqld
--initialize` spun in `mov rax,[rdi+0x10]; test; jz; mov eax,[rax]; cmp eax,2; jne; pause; jnz`
(waiting for another thread to change a state word) and the stack image's boot ended as a SPIN.

`src/spin.rs` ports the Mac engine's rule "a provable cycle is idle" to x86 and KVM. On a kick (no
exit for `HYDO_KVM_SPIN_MS`, default 5 ms of host time, doubled after each look that proved
nothing) the engine steps the vCPU one instruction at a time, but only over instructions
`spin::decode` accepts before each step: loads, compares, tests, register arithmetic, jumps,
PAUSE, which write only general registers and flags (no store, no push, no I/O, no LOCK, no
SYSCALL). A step is a run to hardware instruction breakpoints (`KVM_GUESTDBG_USE_HW_BP`, DR0 and
DR1) at the addresses where the instruction can end: the next instruction, and a jump's target
(`spin::decode` computes the instruction's length and its relative target; RFLAGS.RF lets a jump
to itself run once). Until Milestone 159 a step was a trap-flag single step
(`KVM_GUESTDBG_SINGLESTEP`), and the review found that it leaked: a stepped load that faults (a
page the guest has not mapped in yet) has its exception delivered with the trap flag set in the
RFLAGS image the CPU pushes, so that image lands in guest RAM, and the handler's IRET could even
restore the trap flag after the observer had stopped (a SIGTRAP in the guest) — all depending on
when the host-timed kick came. With breakpoints, a fault is delivered exactly as in free running
and its handler runs as it would have; the observer does not step at all when the guest uses the
trap flag or breakpoints of its own, or runs outside 64-bit mode. After each step it hashes the general registers, RIP and RFLAGS; when
two full periods of states repeat, the loop is proven infinite (nothing else changes memory on one
vCPU without an exit), the vCPU is stepped to the cycle's canonical state (the smallest hash among
the states with interrupts enabled), the clock jumps to the next event as at an idle HLT, and the
interrupt is delivered at the next entry. Every iteration is the same state, so the delivery state
does not depend on when the kick came. Anything else (an instruction outside the set, a real exit
while stepping, which is then handled as any exit, no repeat within 4096 steps) leaves the guest
where free running would have taken it; a guest that stays without exits for
`HYDO_KVM_SPIN_SECS` (default 10) of its own running ends the run as a SPIN (invalid). The
observer's looks do not count toward that limit, because in a look the guest moves only from one
step or breakpoint to the next. Three times the limit in host time ends the run too (Milestone
265). A proven cycle that no
interrupt can end (nothing armed, or the due event's line masked) ends the run at once as a
deadlock (Milestone 159; before, a due but masked event kept the engine resolving the same cycle
forever). Counter loops (`while (!flag) n++`), whose state never repeats, are the next section's.

## Counter loops: the rewind mode (Milestone 161)

A loop that counts while it waits returns to the same instruction with other register values in
every pass, so the exact rule never sees a repeat, and the state at the kick is the entry state
plus k passes, k depending on when the host-timed kick came. The Mac engine resolves such loops in
its rewind mode (Milestones 57 and 130); this engine has a port of it, adapted to x86 and KVM.

**The proof** (`spin::counter_loop`). While the observer steps, it keeps the register states and
the data flow of every stepped instruction (`spin::Flow`, computed by the same decoder: the
registers read, written and used in an address, whether the arithmetic flags are read, written in
full or in part, whether the instruction is a conditional branch; an 8- or 16-bit write merges and
so reads its register, AH..BH are the second bytes of rax..rbx without a REX prefix, `xor`/`sub`
of a register with itself reads nothing). Two consecutive passes back to the same instruction
prove an infinite counter loop when: they run the same instructions; every bit of RFLAGS but the
arithmetic flags is the same; the registers that change between passes (the counters, and the
flags when they change) are tainted, the taint closed over a pass (what a tainted value writes is
tainted, what only untainted values write is not), and then no tainted value reaches a
conditional branch or a memory address; and the two passes agree, state by state, on every
untainted register (and on the flags where they are untainted). Then every untainted value is
the same in every later pass (the stepped instructions store nothing, and on one vCPU without
exits nothing else writes memory, so the loads read the same bytes from the same addresses), the
path is the same, and the loop never ends without an interrupt. The checks on two passes rather
than one also rule out a pass in which a fault's handler ran inside a step and changed memory. A
counter loop is reported only when the observer's whole budget (4096 steps) found no exact cycle,
so a loop the exact rule resolves (also one whose register only toggles) is resolved as before.

**Without the rewind mode** a proven counter loop ends the run at once as a SPIN (before
Milestone 161 it ended the same way after `HYDO_KVM_SPIN_SECS`), and the host runs the schedule
again with `spin=rewind` (hydo-control's `rewind_again`, now for the KVM engine as for the Mac's;
`HVM_SPIN_REWIND=0` turns it off for both). A plain run that completes is reported as it is.

**The rewind mode** (`vmm::Rewind`, `spin=rewind`; the workload, check and recovery phases of a
run, and a SNAP keeps it for its RESUME, as on the Mac). The engine keeps a checkpoint at a loop
top, after the stop hook and before the interrupt decision: the vCPU's state, the `kvm_run`
outputs the decision reads (`ready_for_interrupt_injection`, `if_flag`, the window request), the
machine state, the devices (the copy-on-write disk is a cheap copy), tick jitter, preemption
points and the receive queue; guest RAM as a second mapping kept equal to RAM at the checkpoint,
updated at each checkpoint from KVM's dirty-page log (`KVM_GET_DIRTY_LOG` on each memory slot,
whose flag the mode turns on) and from the pages the devices wrote (hydo-hvm's `Ram` view logs
them). A checkpoint is taken at the start of every phase, at the loop top after every stop of the
lock-step protocol (the host may have typed input there), after every rewind, and every 1024
exits (`vmm::CK_EVERY`), never where a kick left the guest. A proven counter loop then rewinds:
the written pages back from the copy, the vCPU into a fresh VM (as a restore does), and the run
goes on from the checkpoint, without calling the stop hook up to the exit count where the loop
was found (the host saw those exits and their stops already; the guest makes them again exactly,
the engine being deterministic) and without echoing or tracing them again; at that exit's loop
top a hardware breakpoint is armed at the loop's canonical instruction, the smallest address of
the pass with interrupts enabled. At the first arrival there with interrupts enabled (an arrival
with interrupts off steps over it), the clock jumps to the next event, as at an idle HLT, and the
interrupt is delivered at the next entry. The delivery point is fixed by the guest alone; the
host's timing decides only how many exits are replayed. A replay that makes an exit before the
breakpoint, or finds another counter loop, would mean the replay is not the run; it is reported
and the loop stays unresolved (a SPIN), never resolved at another point.

Differences from the Mac's rewind mode: the Mac takes a copy-on-write checkpoint at every exit
(RAM write-protected at stage 2, the old page copied at the first write), which makes a rewind
mode run several times slower; this engine checkpoints at stops and every 1024 exits and replays
the exits between, using KVM's dirty-page log instead of write faults (KVM gives user space no
fault on a guest write). The proof is register data flow over x86 instructions instead of the
Mac's "only `add`/`sub` of an induction register reads it", which also accepts the x86 forms
where the counter's flags are written and never read.

## Loops that store: full-state cycles (Milestone 194, a prototype, off by default)

Why: a program that busy-polls memory from user space makes no exit while it waits, and the
event it waits for comes only at an exit. TigerBeetle polls io_uring's completion queue like this
(`while (!done) io.tick()`, no system call when nothing is to be submitted), so its `format`
waited forever on this engine (Milestone 189). Its loop stores to memory in every pass (its calls'
return addresses, a 4 KiB array filled with `0xaa`) and uses AVX2, so neither the exact rule nor
the counter proof applies. The research behind the choice is in
`hydo/explore/RESEARCH-kvm-exit-free.md` (an interrupt from the host's branch counter, help from
the guest kernel, and this).

What it does (`Vmm::observe_state`; on by default since the fingerprint epoch 2, Milestone 204,
for images built at that epoch; `HYDO_KVM_SPIN_STATE=0` turns it off): when the observer's look
proved nothing, it proves that the whole machine repeats, then resolves the loop like an exact
cycle.

1. The proof. It saves the vCPU's whole state at the kick: the registers, the segment and
   control registers, the XSAVE image, the KVM-owned MSRs, the pending events, and the debug
   registers. It runs to a hardware breakpoint at the kick's instruction until an arrival has the
   whole saved state. Only then does it turn KVM's dirty-page log on (or share the rewind mode's), and the
   proof starts at that arrival (Milestone 472, tentative number). The log write-protects all of
   guest RAM. In Twenty's boot, 12,166 looks that proved nothing made KVM handle 44 million page
   faults. At each arrival whose whole vCPU state equals the saved one, the log names
   the pages written since the previous such arrival, and their bytes are compared with a copy
   taken then. When every page written since was in the copy with the same bytes, RAM and the vCPU
   are what they were one pass earlier. On one vCPU without an exit nothing else writes RAM or
   touches the devices, so the pass repeats forever.
2. The canonical state. One period is walked with trap-flag single steps; the canonical state is
   the smallest general-register hash among the states with interrupts enabled. When that hash
   occurs at more than one point of the period (TigerBeetle calls one `memset` twice from one
   frame), a second walk tells the points apart by the whole vCPU state and the bytes of the pages
   the period writes; two points that are equal in both give up. The vCPU is stepped to the
   canonical state, the clock jumps to the next event as at an idle HLT, and the interrupt is
   delivered at the next entry. The point depends on the cycle alone, not on when the kick came.
3. Why single steps are safe there: a fault or exception cannot be in a proven cycle (the guest
   kernel counts faults in memory, so a pass with one would not repeat); the walk does not step an
   instruction that saves or reloads RFLAGS (`spin::saves_flags`: PUSHF, POPF, IRET, INT, UD2,
   SYSRET, SYSENTER), and it runs over a SYSCALL to a breakpoint at the next instruction
   (`spin::syscall_len`), so the trap flag never reaches the guest's memory or registers.
4. Limits: a pass may write at most 1024 pages; the proof has a quarter of `HYDO_KVM_SPIN_SECS`
   (at most 2 s), and never more than the guest has run freely in the stretch so far, and 200,000
   arrivals. The second limit is Milestone 265's: in a guest's memory setup each arrival is an
   exit to the engine, so 2 s looks from the first kick on made a 4 GiB guest's 1 s stretch last
   more than 10 s on GitHub's runners. A loop that needs a long proof is proven at a later look,
   from the same canonical state. A loop that keeps a counter in memory is not a cycle (the
   counter proof covers registers only). Anything it cannot prove is left where free running would
   have taken it, and the run ends as SPIN as before.

**The fingerprint in this mode.** `KVM_GET_VCPU_EVENTS` reports the vector and error code of the
last exception KVM re-injected, and the last interrupt's vector, even when nothing is injected or
pending. KVM re-injects a guest's own page fault when a VM exit interrupts its delivery, for
example an EPT fault on a page the dirty-page log write-protected. The mode turns the log on at
kicks, whose timing is the host's, so these leftovers differed between runs: the first two runs of
TigerBeetle gave two fingerprints that differed only in the stale error code of a page fault (6 or
20) in the vCPU part. The guest never sees them. Since the fingerprint epoch 2 (Milestone 204)
every KVM fingerprint hashes the vCPU state without them (`CpuState::without_stale_events`), with
the mode on or off: they can differ without the mode too, because an EPT fault during the delivery
of an exception happens at host-chosen moments whenever the host drops EPT entries (page reclaim,
compaction, huge-page collapse). An image built before epoch 2 is run as it was then (`hydo-kvm
--image-epoch 1`, which `hydo` passes for such an image): the mode stays off unless
`HYDO_KVM_SPIN_STATE` turns it on, and the fingerprint keeps the leftovers unless the mode is on,
so the image's recorded values stay.

**Measured** (the build machine, TigerBeetle 0.17.9's single-replica image,
`hydo/onboard/examples/tigerbeetle/hydo/hydo-single.yaml`, built by the 0.2.0 candidate release,
image `9bb2da8a…`, v3, 3072 MiB; one VM at a time, the vCPU on the performance cores):

| schedule | without the mode | with `HYDO_KVM_SPIN_STATE=1` |
|---|---|---|
| `disk=none \| run` | `ERROR boot: SPIN` (format never finishes) | OK, 33 of 33 commands, invariants held; `3a4bc40c537fa2e5` six times from fresh boots and once from the explorer's worker S1; about 20 s of wall time per run |
| `disk=none \| run K=tigerbeetle_0@5+3` | — | OK (30 commands ok, 3 failed while the replica was down), `f0d41a5e0ec01857` twice |
| `disk=cut \| run C=10` | — | OK (the recovery boot), `ee29f74b535be5d7` twice |
| `disk=none \| run P=tigerbeetle_0@5+5` | — | OK (29 ok, 4 failed), `c81750124e391266` twice |
| `disk=none \| run T=6:3600` | — | OK, `f836467eda6c12ad` twice |

A clean run resolves 205 full-state cycles (`format` waiting for its disk writes, then `start`
opening the data file); 12 to 16 looks proved nothing (a kick inside a computation that ends with an
exit, or out of the look's time). Before the canonical state broke ties by the whole vCPU state and
the written pages, `start`'s loop gave up at every look ("no single canonical state") and the run
ended as SPIN.

**Inert when off** (Milestone 194, when the mode was opt-in). Without `HYDO_KVM_SPIN_STATE` the
observer did what it did and the fingerprint was the same function: `hv/kvm/kvm-check.sh` with
that branch's `hydo` gave 16 of 16 on the build
machine, every value equal to Milestone 189's run (Redis `bfa03053d51bec8a` and `8ed16d6da60c34c6`,
ten runs each on CPUs 0 and 16, S1 `ac512c2616cef6a4`, the exploration's 46 runs and `hydo repro`
14 of 14, the kill, pause, clock, I/O-error, tick-jitter and preemption schedules, netem
`0fcb6905c8f54cd1`, ledger-spin `f796ae624a9473d1` through the rewind mode).

**The default since the fingerprint epoch 2** (Milestone 204, the user's decision of 2026-11-08).
It changes no valid run: it acts only where the run would otherwise end as SPIN. On AMD (GitHub's
runners, EPYC 7763, 9V74 and 9V45, "On an AMD host" below) TigerBeetle's single replica gave one
fingerprint per schedule on every model, with the Intel verdicts. The mode and the fingerprint
without the stale event fields became the default together, so that the KVM values were
re-recorded once (docs/REBASELINE.md section 19). The image's epoch decides both
(`hydo_image::defaults`): an image built before keeps the mode off and the leftovers hashed.

## The guest's debug registers (Milestone 515, tentative number)

The spin observer, the function contracts and the system-call clock stop the vCPU at hardware
instruction breakpoints (`KVM_SET_GUEST_DEBUG` with `KVM_GUESTDBG_USE_HW_BP`). KVM keeps such
host breakpoints apart from the guest's own debug registers, but only while the guest's accesses
to its debug registers exit to KVM. This section describes when they do not, and the rule that
keeps the two apart.

**What KVM does.** While guest debugging is off, KVM answers the guest's first `MOV` to or from a
debug register in a different way. It turns the exits of such accesses off, puts the guest's
values into the hardware, and runs the instruction again
(`KVM_DEBUGREG_WONT_EXIT`). At the next VM exit it reads the hardware's debug registers back as
the guest's. A kick of the watchdog between the two leaves that state, with the vCPU at the
instruction. When the engine then sets a breakpoint, KVM puts it into the hardware for the next
run. At the run's first VM exit it reads the breakpoint back as the guest's own DR0 and DR7.
Linux logs a warning for this state on the host (`WARNING: arch/x86/kvm/x86.c:11053 at
vcpu_enter_guest`).

**What the guest did then.** Linux clears its debug registers in `cpu_init` early in the boot
(`clear_all_debug_regs`: `mov dr0, rdx`, then DR1, DR2, DR3, DR6 and DR7). A full-state look at a
kick there armed its breakpoint at the `mov dr0`. The guest then had an enabled breakpoint at that
instruction in its own registers. It took a debug exception there before the instruction ran, and
its handler (`exc_debug`) returned to the same instruction without RF, so the exception came
again. The run ended `ERROR boot: SPIN`. A kick at the `mov dr6` left the look's address in the
guest's DR0 without the enable bit, and the run gave another fingerprint.

**The rule.** `Cpu::dr_unsettled` says when KVM may have that state: the last run ended at a kick,
guest debugging was off in that run, and the instruction at RIP moves a debug register
(`spin::mov_dr`). Then:

- the full-state look gives up, as for any instruction it cannot use, and the guest runs on as in
  free running;
- the function contracts' and the system-call clock's breakpoints do not go in, as when KVM
  refuses them, also when the end of a look would put them back. They go in before a later run;
- the register look of the observer needs no rule: it does not step a `MOV` of a debug register.

The rule changes only runs that the kick's host time decided, so no recorded value moves. From the
fingerprint epoch 10 the engine keeps KVM's guest debugging on for the whole run, with
`KVM_GUESTDBG_ENABLE` and no breakpoint between the engine's breakpoints
(`EpochDefaults::kvm_guest_debug`, `HYDO_KVM_GUEST_DEBUG`). Every access of the guest to a debug
register then exits to KVM, so that state never arises. DR6 then reads as KVM models it, not as
the host's CPU leaves it. Its two host bits are already out of the fingerprint
("Fingerprints across CPU vendors" below). The code is `KvmCpu::unsettled` and
`KvmCpu::keep_debug_on` in `hydo/crates/hydo-kvm/src/sys.rs`.

## Where a run's host time goes (Milestone 472, tentative number)

`HYDO_KVM_PHASES=1` makes the engine add the host time of each part of its run loop to a part and
count it (`src/phases.rs`). At the boot's snapshot S1 and at each `RESULT` the engine writes one
`PHASES` line into its log, with the parts since the last line and KVM's own counters. The engine
reads no clock for it when the variable is unset. A line of the boot of Twenty's worker on an AMD
EPYC 9V45 before the change below, shortened:

```text
hydo-kvm: PHASES boot wall 631.16 s guest 330.04 s (idle jumps 317.95 s) exits 4832832 |
run 370.52 s (to an exit 234.31 s, kicked 136.21 s n 12166) | complete 8.55 s n 4763010 | ...
state 237.53 s n 12166 | host 1.09 s n 4843477 | ... | kvm pf_taken 44001268 ...
```

What Milestone 472 measured with it on GitHub's runners, and changed:

- A full-state look turned the dirty-page log on at its start, which write-protected all of
  guest RAM ("Loops that store"). Now the log starts at an arrival in the kick's whole state.
  Twenty's run without faults took 285 s to 392 s instead of 714 s to 1,242 s, with the same
  fingerprints.
- A `DUMP` of a stop's state for the host's resource account wrote each page with data in a call
  of its own, about 0.5 s a dump. It now writes runs of pages and reads only the pages that can
  hold data: 35 dumps of Vaultwarden's exploration took 1.3 s. Since Milestone 534 (tentative
  number) the engine reads the account itself (`RESOURCES`), and no dump is written for it.
- The channels between an engine in `hydo` and its host: a receive looks for the next value for
  up to 200 µs before its thread sleeps (`HYDO_CHAN_SPIN_US`), about 1.4 % of an exploration.
  Since Milestone 534 the host's receive sleeps at once after a `CONT` or a run's request. With
  as many workers as threads, its loop there took a CPU from another worker's engine.
- What stays is the guest's work and its exits. Vaultwarden's exploration makes 4.75 million
  exits, 3.77 million of them bytes of the console. An exit costs about 13 µs in `KVM_RUN` and
  1.8 µs for its completion on a runner, where KVM runs inside another hypervisor. Fewer exits
  for the same guest would move every fingerprint (open item 272).

Milestone 564 (tentative number) split the time to an exit by the exit's kind. The `PHASES`
line's `to-clock`, `to-uart` and the other `to-` parts are the last `KVM_RUN` before each exit.
`bp-run` and `bp` are the runs that end at a breakpoint's stop, and the engine's work there.
On GitHub's runners the stops of the system-call clock were 24 % (Redis) to 49 % (the stack) of
the engine's time, and the clock reads 19 % to 29 %. A single exit, measured in a loop of one
instruction, costs 5.5 µs to 10.6 µs for an `in` of a dword. The clock's `rep insl` costs twice
that, and a breakpoint's stop 6.6 µs to 14.3 µs. The clock page of the epoch 12 removes
both ("The clock page").

Milestone 569 (tentative number) counts the console's exits by register at the end of the
`PHASES` line (`| uart`). A Redis exploration with the clock page made 1.1 million console
exits. 300,000 wrote the transmit register, and 733,000 read the receive and status registers
for the host's typed input. The console's strings of the epoch 12 leave about 7,000 console exits
("The console's strings").

## Nondeterminism under KVM, and how each source is closed

| source | how it is closed | test |
|---|---|---|
| RDTSC/RDTSCP in the kernel | no TSC in CPUID; `rdtsc()` is the exit clock; none in `vmlinux` | `audit-rdtsc.sh`; boots twice identical |
| RDTSC in user space | CR4.TSD; #GP emulation with the exit clock | runs twice identical (MySQL reads the TSC) |
| RDTSCP, RDPID | hidden; KVM makes RDTSCP fault without the CPUID bit | `cpuid::tests::hides_every_host_leak` |
| kvmclock, steal time, async page faults, PV EOI, PV TLB flush, PV spinlocks, PV send-IPI, PV sched yield, poll control | another signature (`hydo-kvm-x86`), leaf `0x40000001` zero, `CONFIG_KVM_GUEST=n` | `cpuid` tests |
| invariant TSC, TSC deadline, TSC_ADJUST | hidden in CPUID; TSC MSRs are the engine's | `cpuid` and `msr` tests |
| the local APIC timer, the in-kernel PIT and IOAPIC | not created; APIC hidden (and APIC_BASE set to 0, so KVM keeps the APIC CPUID bit clear) | `boot::tests`; the guest boots in PIC mode |
| host interrupts, EPT faults, PAUSE-loop exits, preemption of the vCPU thread | handled inside KVM, not counted, invisible to the guest | runs twice identical, pinned and under load |
| when an injected interrupt lands | only at exits; injected only where the CPU takes it before the next instruction, else at the architectural interrupt-window exit | `tests/engine.rs`; runs twice identical |
| an unfinished I/O/MMIO/MSR instruction at a decision or snapshot | completed at every exit with `immediate_exit` | `snap_and_resume_continue_the_same_run`; S1 run equals fresh boot |
| what KVM leaves in `kvm_run` at an exit (`ready_for_interrupt_injection`, `if_flag`), which the interrupt rule reads at the first loop top after a restore, before any `KVM_RUN` sets them again (a fresh vCPU says 0: "cannot take an interrupt now") | a snapshot keeps them and a restore gives them back to the fresh vCPU, as the rewind mode's checkpoint does (until this fix, a run restored at a stop where an interrupt was pending asked for the interrupt window, one exit more, where the run that took the snapshot injected at once; "A run from S1 against a fresh boot" below) | `a_run_from_s1_equals_a_fresh_boot_wherever_s1_is_taken` (the scripted vCPU keeps the flags as KVM does); S1 run equals fresh boot over a sweep of exit steps |
| MSRs KVM answers from the host (IA32_TSC, PLATFORM_INFO, ARCH_CAPABILITIES, UCODE_REV, MISC_ENABLE, the PMU's, KVM's own) | MSR filter with default deny, every denied access to the engine's fixed model, unknown MSRs #GP | `msr` tests; `HYDO_KVM_TRACE_UNKNOWN` lists the guest's accesses (one at boot: 0x140) |
| CPUID (vendor, model, features, caches, topology, the hybrid core-type leaf 0x1A) | one fixed table on every host, checked against what the host's KVM supports | `cpuid` tests; P-core and E-core runs equal |
| the PMU (RDPMC, counters) | leaf 0xA zero; KVM's PMU disabled where `KVM_CAP_PMU_CAPABILITY` allows; CR4.PCE clear | `cpuid` tests |
| RDRAND, RDSEED | hidden; on Intel KVM makes them fault | `cpuid` tests; audit |
| MONITOR/MWAIT, WAITPKG (TPAUSE, UMWAIT) | hidden; KVM intercepts MWAIT | `cpuid` tests |
| XSAVE state size and features, AVX | hidden at v2 (as hvx's default); FXSAVE state only. At v3 (Milestone 189): x87, SSE and AVX in the standard format, and the sources of the table in "x86-64-v3" | `cpuid` tests |
| stale TLB entries after a permission upgrade (spurious page faults the guest counts) | the guest kernel flushes at every change of a present entry | 4 of 100 E-core runs differed before, 0 of 150 after |
| accessed bits cleared without a flush (reclaim decides by them; the CPU sets them again only on a TLB miss) | the guest kernel flushes the page in `ptep_clear_flush_young` (M159) | the patch (found in the review; it needs memory pressure in the guest) |
| a thread that yields while it waits for a timeout | every `sched_yield` reads the clock (an exit) | the patch |
| the clock page (epoch 12): reads and system calls counted in guest memory | the engine writes the page at exits only; a read counts as an exit; the next event ends the room | `the_clock_page_gives_the_clock_and_ticks_of_reads_that_exit`; one value per schedule on AMD and Intel runners (Milestone 564) |
| the console's strings (epoch 12) | Bytes move only at an OUT or IN of `0x5fc`, in order. Typed bytes leave the receive queue as the RBR reads took them. | `the_console_strings_give_the_same_bytes_in_one_exit_each`, `typed_input_comes_through_the_clock_page_in_one_exit`; one value per schedule on AMD and Intel runners (Milestone 569) |
| a thread that spins without exits on a flag another thread sets | the spin observer: proven exact cycles become idle, deterministically | `an_exit_free_spin_is_resolved...`; the stack boots |
| the observer's own steps (a fault while stepping pushed the trap flag into guest RAM, until M159) | steps run to hardware instruction breakpoints, so a fault is delivered as in free running; no stepping when the guest uses TF or DR7 | `spin::tests::lengths_and_ends`; the stack's spins resolved, runs twice identical |
| the FPU state in a snapshot (`KVM_SET_FPU` does not set the XSAVE header's component bits, so a fresh vCPU could load the x87/SSE initial state instead; `KVM_GET_FPU` reads the raw buffer) | `KVM_GET_XSAVE`/`KVM_SET_XSAVE`; the fingerprint hashes the canonical legacy area without MXCSR_MASK (M159) | S1 run equals fresh boot |
| KVM's paravirtual hypercalls (`KVM_HC_CLOCK_PAIRING` writes the host's clock into guest memory) | `KVM_CAP_ENFORCE_PV_FEATURE_CPUID`: with no KVM leaf in the table, none is offered (M159) | the capability is required |
| the wall clock (CMOS RTC) | a constant from the engine's port | the patch |
| the kernel's delay-loop calibration | preset `loops_per_jiffy` | boots finish |
| the random pool | seeded only from the exit clock and the guest's own inputs; RDRAND/RDSEED absent | runs twice identical |
| guest RAM's initial contents | anonymous zero pages | — |
| a kick (the watchdog's signal) | not an exit: nothing changes in the guest, nothing is counted | the run loop |
| a kick at an instruction that moves a debug register (a look's breakpoint came back as the guest's own: a SPIN in `cpu_init`, or another fingerprint) | the look gives up there, and other breakpoints wait for the next run (M515, tentative number). From the fingerprint epoch 10 KVM's guest debugging stays on | 1,600 boots with a kick storm: 22 bad runs without the rule, none with it. "The guest's debug registers" |
| the host's KVM version and CPU microarchitecture (undefined flag results, FPU pointers) | not closed in the host's form: a fingerprint is this engine's on one kind of host; verdicts compare everywhere. The portable form (`HYDO_KVM_PORTABLE_FP=1`, Milestone 457; the default from the fingerprint epoch 9, Milestone 474) reads the vendors' FXSAVE bytes, segments, undefined flags and DR6 alike | see "Where fingerprints compare" and "Fingerprints across CPU vendors" |
| counter loops without exits (the state at a kick depends on when it came) | the rewind mode: back to a checkpoint, the same exits again, the interrupt at the first arrival at the loop's canonical instruction (M161); without the mode the run ends at once as a SPIN and the host runs it again in the mode | `counter_loop` tests; `a_counter_loop_is_...`; ledger-spin on KVM, each schedule twice on a performance and an efficiency core |
| loops without exits that store (a polling loop that rewrites the same bytes, calls functions, uses AVX) | the full-state cycles (M194; on by default since the fingerprint epoch 2, M204; `HYDO_KVM_SPIN_STATE=0` turns them off): proven when the whole vCPU state and every page written in a pass repeat, resolved at the period's canonical state as an exact cycle; without them the run ends as SPIN | `saves_flags` test; TigerBeetle's single replica, five schedules twice each and from S1 |
| what KVM keeps of a finished event (the last re-injected exception's vector and error code, the last interrupt's vector, reported with nothing injected or pending) | left out of every fingerprint since the fingerprint epoch 2 (`CpuState::without_stale_events`, M204); an image built before is fingerprinted as it was then | TigerBeetle: two fingerprints differing only there before, one after |
| what the host's memory holds for a snapshot | not the guest's: RAM bases, private pages and the copy-on-write disk give the same bytes as full copies; the fingerprint reads every byte (zero pages of a base without reading them) | `mem` and `disk` tests; every M159 fingerprint again |

## Where fingerprints compare

A run's fingerprint hashes the console, every vCPU register (with the FPU's last-instruction
pointers), the engine's machine state, the devices (the disk with its volatile write cache) and
all guest RAM. Two runs compare when they ran on this engine with the same kernel, the same CPUID
table and step, on hosts whose CPUs execute the guest's instructions alike. Instructions with
architecturally undefined results (flags after MUL or a shift, BSF of zero) and the FPU's
last-instruction pointers can differ between CPU microarchitectures and vendors; compilers do not
rely on the former, and the latter are saved by the guest's context switches into its RAM. So:
within one host, and between the cores of a hybrid CPU (measured below), fingerprints compare;
across vendors or generations, compare verdicts (as `hydo repro` does across fingerprint epochs).
Measured at 0.3.2 on GitHub's runners: on Intel the Redis quickstart's schedules gave one
fingerprint per CPU model (a Xeon Platinum 8370C, a Xeon 6975P-C and the i7-13700HX each differ),
while the AMD EPYC 7763, 9V45 and 9V74 agree with each other. The Intel models differed only in
DR6 bits 11 (bus-lock detection) and 16 (RTM), status bits of features the guest's CPUID does not
offer. KVM on Intel reads DR6 back from the hardware, and a CPU with the feature keeps the 0 the
guest wrote. Since the fingerprint epoch 3 the fingerprint hashes DR6 with both bits set, as a
CPU without the features reads them (`CpuState::without_host_dr6`, Milestone 252). An image built
before keeps the host's bits. Between AMD and Intel the guest's RAM differs (below), and the
portable form of the fingerprint reads both alike ("Fingerprints across CPU vendors").
Other host differences the guest can see and CPUID cannot hide: the MXCSR_MASK the guest's own
FXSAVE writes into its RAM (the engine leaves it out of the vCPU part of the fingerprint, but not
out of RAM), and how a KVM version batches string I/O and splits MMIO accesses (the number of
exits, so the clock, could change with the host kernel's KVM). A fingerprint of this engine never
compares with one of hvx or the Mac engine: `hydo repro` of a run or an exploration recorded by
another engine compares verdicts and says why (Milestone 159), and refuses to type another
engine's control transcript (its stops are counted in that engine's clock).

Everything that defines the guest's state is in a snapshot and in the fingerprint: the general
registers, the segment registers with their hidden parts, the descriptor tables, CR0, CR2-CR4,
CR8, EFER and APIC_BASE (`kvm_sregs`, with the pending-interrupt bitmap), the x87, SSE and MXCSR
state (from `KVM_GET_XSAVE`; at v2 XCR0 stays at its reset value 1, since the guest cannot
enable XSAVE; at v3 XCR0 and the AVX state too, "x86-64-v3"), the KVM-owned MSRs (SYSENTER, PAT, STAR, LSTAR, CSTAR, SFMASK, KERNEL_GS_BASE; FS and GS
bases are in the segments), the pending events (exception, interrupt, NMI, the interrupt shadow,
a pending triple fault), the debug registers, the engine's machine state (the clock, the exit
count, the timer, the PIC, the UART, the MSR model), the devices with the disk's volatile cache,
and all guest RAM. The guest's TSC is not (the guest never reads it), and neither are SMM state
and SIPI (no SMM, one vCPU).

## Fingerprints across CPU vendors (Milestones 457 and 460, tentative numbers)

A run of one schedule makes the same VM exits on an AMD host and on an Intel host. Milestone 457
traced every exit of the quickstart's Redis schedules on an AMD EPYC 9V45 and on two Xeon
6975P-C runners. Each schedule made the same exits at the same instruction addresses on all
three, 26,432 exits for `disk=none | run`, and the same interrupts at the same exits. The control transcripts (`ctl=`), the stops and the typed input were equal, and
so was the CPUID table that KVM held. Only the lines of the spin observer differ, because it
looks at host-timed kicks and changes nothing in the guest. The end states differ only in bytes
that the CPU writes, and the guest decides nothing by them:

| part | AMD | Intel |
|---|---|---|
| MXCSR_MASK at byte 28 of every FXSAVE image in RAM (each task's saved FPU state, signal frames) | `0x0002ffff` (bit 17, the misaligned-SSE mode) | `0x0000ffff` |
| the guest kernel's `mxcsr_feature_mask`, a 4-byte word it copies at boot | `0x0002ffff` | `0x0000ffff` |
| FIP, FDP and FOP (bytes 6 to 23 of an FXSAVE image; the vCPU's own FPU state) | 0 unless an x87 exception is pending | the last x87 instruction's address, for example `0x617fb2` in a Redis task |
| the hidden parts of unusable segments (a null DS, ES, FS, GS or LDT) | all 0 | limit `0xffffffff`, D/B and G set |
| DR6 bits 11 and 16 | set | the CPU model's (Milestone 252) |
| AF (RFLAGS bit 4) after an instruction that leaves it undefined, such as AND, OR, XOR and TEST: in the vCPU's RFLAGS and in RFLAGS that the guest kernel saved on its stacks | set in the runs measured, for example `0x16` | clear, for example `0x06` |
| ZF and PF (RFLAGS bits 6 and 2) after MUL or IMUL, which leave SF, ZF, AF and PF undefined: in RFLAGS that `remove_entity_load_avg` saved after the scheduler's multiplications, in runs on 4 vCPUs (Milestone 460) | `0x02` | `0x46` |
| at x86-64-v3, XSTATE_BV in the header of each XSAVE image (in RAM and in the vCPU's state): whether the core tracks the x87 state as initial (Milestone 460) | `0x2` | `0x3` |

With `HYDO_KVM_PORTABLE_FP=1` the engine hashes the same parts in a view where each of these
reads as one value (`src/portable.rs`):

- every 4-byte aligned word `0x0002ffff` in RAM reads as `0x0000ffff`;
- bytes 6 to 23 of every FXSAVE image in RAM read as zeros. An image is a 16-byte aligned block
  whose bytes 28 to 31 hold one of the two masks. Its MXCSR (bytes 24 to 27) has no bit outside
  `0x0002ffff`, its byte 5 is 0, and its FCW has bits 13 to 15 clear. An image can begin in
  the 16 bytes before a page, so a page's view reads its neighbours' edges;
- SF, ZF, AF and PF (the flags that MUL leaves undefined) read as 0 in every 8-byte aligned word
  of RAM that has the shape of RFLAGS. Such a word has bit 1 set, and bits 3, 5, 12 to 15, 17,
  19, 20 and 22 to 63 clear. CF and OF still count. Until Milestone 460 the rule read AF alone;
- in a v3 guest, bits 0 and 1 of XSTATE_BV (x87 and SSE) read as set in each XSAVE image. An
  XSAVE image is a 64-byte aligned FXSAVE image followed by a header: XSTATE_BV with no bit
  outside x87, SSE and AVX, and the other 63 bytes of the header zero. The header can be in the
  page after the image's first 512 bytes. The flags rule leaves such a header alone;
- the vCPU's FIP, FDP and FOP read as zeros, the hidden parts of an unusable segment as zeros,
  SF, ZF, AF and PF in RFLAGS as 0, DR6's host bits as set, and in a v3 vCPU bits 0 and 1 of its
  XSAVE header's XSTATE_BV as set.

The view is one function on every host, so two runs that differ only in those bytes give one
portable fingerprint, and two runs that differ anywhere else give two. What it gives up: a change
confined to such a word, or to those 18 bytes of a block that looks like an FXSAVE image, is not
seen, and neither is a change of bits 2, 4, 6 or 7 alone in a small number that has the shape
of RFLAGS, for example 2 against 6, nor a change of the x87 or SSE bit alone in an XSAVE header.
A portable fingerprint starts its hash with `hydo-kvm-p1` instead of `hydo-kvm-v1`, so it
never equals a fingerprint of the host's form. Until Milestone 474 it read every nonzero page of
RAM, also the pages of a RAM base whose page hashes the host's form takes from the base. Since
then a RAM base keeps the portable leaves of its pages too ("The portable form by default from
the epoch 9").

`hydo run` and `hydo explore` record the form in the run's engine arguments (`--fp portable`).
`hydo repro` repeats a run in the form it was recorded in, whatever the environment says. It
compares a KVM run of the host's form from a CPU of the other vendor by its verdict, and prints a
line that says why. For an image of the epoch 8 or before, nothing changes without the variable:
the host's form gives every recorded value.

The explorer treats runs of the portable form from either vendor as runs of one machine
(Milestone 460):

- its result cache (`HYDO_EXPLORE_CACHE`) keys a KVM run of the host's form by the CPU's vendor
  and model, and a run of the portable form by the form (`cpu=portable`). A result cached on an
  AMD host then answers the same run on an Intel host, and back;
- `hydo explore --merge` of parts from both vendors names the vendors and says that fingerprints
  compare only on one machine. For parts of the portable form it says nothing;
- `hydo repro` of a merged exploration takes each failure's CPU from the part that ran its seed.
  A failure of the host's form from the other vendor's part then compares by its verdict.

Measured on GitHub's runners (Milestone 457): each of the 13 recorded KVM schedules of the Redis
quickstart gave one portable fingerprint, twice each, on AMD EPYC 9V74, 9V45 and 7763 and on Intel
Xeon 6975P-C and Xeon Platinum 8370C. The stack's two reproducer images gave one portable
fingerprint each on AMD EPYC 9V74 and 7763 and on Intel Xeon 6975P-C and 6973P-C. The host's
form gave the recorded values on every AMD runner.

Measured on GitHub's runners (Milestone 460, run 50253275723), with the flags and header rules:
35 schedules gave one portable fingerprint, twice each, on AMD EPYC 9V74 and 7763 and on Intel
Xeon 6975P-C, Xeon Platinum 8370C and 8573C. They were the 13 recorded schedules of the Redis
quickstart on 1 vCPU, 13 schedules on 2 and 4 vCPUs, and 9 at x86-64-v3 (two images, one
schedule on 2 vCPUs). A system of two services, a Redis primary and its replica, gave one
portable fingerprint for each of 5 schedules on 1, 2 and 4 vCPUs. The stack's two reproducer
images gave one portable fingerprint each on 1 vCPU. At v3 the host's form differs between Intel models too
(the Xeon Platinum 8573C against the Xeon 6975P-C and Xeon Platinum 8370C), and the portable
form does not.

Not covered (docs/OPEN-ITEMS.md, open item 261):

- a stale copy of an FXSAVE image whose mask was written over and whose x87 pointers were not.
  Without the mask nothing marks the pointers, which are ordinary 8-byte words, so no rule of the
  view can find them without hiding differences in pointers everywhere in RAM. Milestone 538
  (tentative number) found such a copy and reads the common kind alike from the fingerprint epoch
  10 ("Stale FXSAVE images from the epoch 10"). Milestone 548 (tentative number) found no fix at
  the source on stock KVM ("The x87 pointers in a guest's own save images");
- CF and OF after DIV, BSF or BSR, which leave them undefined. No run showed a difference there;
- a guest program that reads its own FXSAVE image or XSAVE header and branches on MXCSR_MASK,
  FIP or XSTATE_BV. It would run otherwise on the two vendors; no such program is known.

## The portable form by default from the epoch 9 (Milestone 474, tentative number)

An image built at the fingerprint epoch 9 or later gets the portable form without
`HYDO_KVM_PORTABLE_FP` (`hydo_image::EpochDefaults::kvm_portable_fp`). The variable still
decides when it is set: `0` gives the host's form, and any other value the portable form. An image
of the epoch 8 or before keeps the host's form by default, so every recorded value stays.
`hydo_image::EPOCH` is still 8, so no hydo builds such an image yet (open item 105).

The engine and the commands decide the form by one rule (`hydo_engine::kvm::portable_at`):

- the engine reads the variable, and without it the image's epoch (`Start::image_epoch`);
- `hydo run`, `hydo repro --transcript`, `hydo repro --regressions` and `hydo explore` add
  `--fp portable` to the engine arguments they record when the rule gives the portable form;
- `hydo repro` of a run directory or an exploration repeats the form that its arguments record.

The epoch 9 changes nothing else on KVM. An image and its copy whose record says the epoch 9 make
the same exits and give the same control transcript, and their verdicts are the same.

**No CMOS clock on KVM.** Milestone 470 (tentative number) gave hvx a CMOS clock at the epoch 9,
because the hvx guest kernel waited two seconds of guest time for the clock in every boot. The
KVM guest kernel never reads the clock. Its patch takes the wall clock from the port `0x5e4`
(`x86_platform.get_wallclock`) and sets `x86_platform.legacy.rtc` to 0, and its configuration
has no `CONFIG_RTC_CLASS` and no `CONFIG_PM`. The boots of the Redis example and of the stack's
image ran with `HYDO_KVM_TRACE_UNKNOWN=1` on AMD and Intel runners, at both epochs. They
touched one port that the engine does not know: two reads of `0x87`. So the engine answers the ports
`0x70` and `0x71` as before, and an image of the epoch 9 boots exactly as one of the epoch 8.

**Saved RFLAGS in a register.** The default found one more difference between the vendors. In two
schedules of the Redis example with disk faults, the run ended while the guest kernel kept saved
RFLAGS in RBP: `0x2` on Intel and `0x12` on AMD, AF being undefined. The view now reads the flags
of `UNDEFINED` as 0 in every general register with the shape of RFLAGS, as it does in RAM
(`portable::flags_word`). It gives up the same thing as in RAM: a difference confined to those
bits of a small number in a register is not seen.

**What the portable form costs.** The host's form takes the hash of each page of a RAM base from
the base, made once per base (Milestone 294). The portable form read every nonzero page at every
fingerprint, because the view of a page can differ from its bytes. Since this milestone a RAM base
also keeps its pages' portable leaves (`RamBase::portable_leaves`), each made at the first portable
fingerprint. A page whose neighbours and itself are the base's takes its leaf from there
(`Mem::portable_tree_hash`). A page next to one of RAM's own pages is read again, because its view
reads the edges of the pages beside it. On GitHub's runners, the Redis example's two fingerprints
of a run took about 7 ms and 9 ms to 17 ms in the host's form. In the portable form they took
17 ms to 23 ms each before the change, and 19 ms to 25 ms and 10 ms to 18 ms after it. The first
fingerprint of a base makes its portable leaves. The stack's image took 70 ms to 100 ms in the
host's form, and 180 ms to 290 ms in the portable form with or without the change. That image's runs write
most of the pages that they hash, so the view reads them either way. In both images a whole
`hydo run` took as long at the epoch 9 as at the epoch 8, within the runners' noise.

## Stale FXSAVE images from the epoch 10 (Milestone 538, tentative number)

Milestone 534 (tentative number) explored the voting app's image (Docker's example voting app:
Python, Node.js, .NET, Redis and PostgreSQL) with the seeds 1 to 40 on GitHub's runners. An Intel
Xeon 6975P-C gave other `fp` and `wfp` values than AMD EPYC 7763 and 9V74 hosts for 65 of 70
schedules. The verdicts and the control transcripts were the same. The voting app has no KVM value
in `hydo/onboard/recorded.json`, so the pass of Milestone 497 never ran it.

**Where the runs diverge.** `disk=none dseed=0 | run` gave `71b1a705ea4a08aa` on four Intel models
(Xeon 6975P-C, 6973P-C, Platinum 8370C and 8573C) and `02ac631a54258e9f` on AMD EPYC 9V45 and 9V74,
twice on each runner. A temporary hash of the portable RAM and vCPU at each of the run's 4,179 stops
found the first difference at stop 3,307, at the exit 211,584. From there the RAM differed in one
8-byte word to the end of the run, and the vCPU's portable state never differed. The word was at
byte `0xce8` of the guest page `0x17b5f000`:

| | bytes `0xce0` to `0xcff` of the page |
|---|---|
| Intel | `7f03 0000 0000 0000` `4be7 cf51 0000 0000` `0000 0000 0000 0000` `4c3e 9851 477f 0000` |
| AMD | `7f03 0000 0000 0000` `0000 0000 0000 0000` `0000 0000 0000 0000` `4c3e 9851 477f 0000` |

These are the first 32 bytes of an FXSAVE image in the 32-bit format: the x87 control word
`0x037f` and, on Intel, FIP `0x51cfe74b`. Bytes 24 to 31, where MXCSR and MXCSR_MASK were, hold a
return address into the C library. A walk of the guest's page tables at the workload's end named
the writer:

- The process was the .NET worker: its program needs `libstdc++.so.6`, and `libcoreclr.so` was
  loaded.
- The page was a thread's stack. The frame was glibc's `_dl_runtime_resolve_fxsave`, the
  lazy-binding trampoline that glibc uses on a CPU without XSAVE (the guest's x86-64-v2 CPU). It
  saves seven argument registers and then runs `fxsave 0x40(%rsp)`, and its return address from
  `_dl_fixup` was 72 bytes below the image.
- FIP was `libstdc++.so.6` plus `0xcd74b`, a `fistp` after an `fldcw`: an x87 conversion that
  the worker had run before the call.

The stack's next frames wrote over the image from byte 24 on. The portable view of Milestone 457
finds an image by its mask, so it no longer found this one, and Intel's FIP stayed where AMD wrote
zeros. This is the stale copy that open item 261 named. The Redis example and the stack have no
x87 instruction before a lazy binding, so their FIP stayed 0 on both vendors.

**The rule.** The rule holds from the fingerprint epoch 10 (`hydo_image::EpochDefaults::kvm_stale_fxsave`).
The view then reads bytes 6 to 23 as zeros in every 16-byte aligned block with the shape of what is
left of such an image (`portable::stale_image_at`):

- an x87 control word with the six exception masks set, the reserved bit 6 set, and the bits 7
  and 12 to 15 clear. The precision is double or extended, and the rounding is any. FNINIT and the
  C libraries leave `0x037f`;
- the tag byte 0, an empty register stack, as the calling convention leaves it at every call;
- the reserved byte 5 zero and a last opcode of 11 bits;
- the bytes 14, 15, 22, and 23 zero. In the 64-bit format they are the top of the two pointers,
  which a program's addresses below 2^47 leave zero. In the 32-bit format they are reserved.

An image of the epoch 9 or before keeps the view that its values were recorded with. The rule cannot
see a change in bytes 6 to 23 of a data block with that shape. An example is the number 895
(`0x37f`) followed by two pointers. A scan of the voting app's RAM at S1 and at the workload's end
found 80 and 88 such blocks in 2 GiB. A rule without the tag byte and the top bytes took 576 and 596.

**Measured** (GitHub's runners, with `hydo_image::EPOCH` raised to 10 in a one-off branch). The
voting app's exploration of the seeds 1 to 40 gave one list of 99 runs on AMD EPYC 9V45 (twice) and
9V74 and on an Intel Xeon 6975P-C. Without the rule, four Intel runners gave one list and four AMD
runners another: 37 of the 40 seeds had another `fp`. Milestone 522's KVM list of the epoch 10 gave
one list on an AMD EPYC 7763 and three Intel Xeon Platinum runners. Each of its 19 values moved
with the rule (docs/HISTORY.md, Milestone 538).

**What it does not cover.** These still read otherwise on the two vendors (open item 261):

- a stale image whose tag byte is not 0, such as a kernel's copy of a task preempted inside x87
  code;
- a stale image whose control word was written over too;
- FIP or FDP that a program copies to another place.

## The x87 pointers in a guest's own save images (Milestone 548, tentative number)

Pulsar's clean run (`disk=none | run`) gave one `fp` on Intel hosts and another on AMD hosts at
the epoch 10, with Milestone 538's rule. The verdicts, `ctl` and the stop counts were the same. Two
8-byte words differed in the RAM at stop 26,000 (Milestone 544's check). Each was FIP of an
FXSAVE image in the 64-bit format, on what had been a Java thread's stack. Later frames had
written over the image's control word, so the rule did not find it. No process mapped those pages
any more (docs/HISTORY.md, Milestone 548).

**What the CPUs store.** A small program ran one x87 instruction, then each save instruction, and
printed the image. It ran on GitHub's runners and in a KVM guest at x86-64-v2 and v3.

| | Intel Xeon 6975P-C, 8573C, 8370C | AMD EPYC 7763, 9V74, 9V45 |
|---|---|---|
| FIP after `fstp`, `fistp`, `fprem`, `fsqrt`, or a masked divide by 0 | the instruction's address | 0 |
| the same after 200 `sched_yield` calls and a sleep | the instruction's address | 0 |
| FIP after `fninit`, or after XRSTOR of the x87 part's initial state | 0 | 0 |
| FIP after FXRSTOR64 of an image with FIP `0x1122334455` | `0x1122334455` | 0 |
| FIP with an unmasked exception pending | the instruction's address | the instruction's address |
| FDP after these instructions | 0 | 0 |

FXSAVE64, FXSAVE, XSAVE, XSAVEOPT, and XSAVEC store the same FIP. XSAVE without the x87 bit in its
mask leaves bytes 0 to 23 of the image as they were. The guest saw the same values as the host.

**What does not remove the difference.**

- The CPUID bits of leaf 7 that Intel defines for the x87 pointers report what the CPU does. They
  do not change it. `FDP_EXCPTN_ONLY` (EBX bit 6) concerns FDP only, and "FCS and FDS deprecated"
  (EBX bit 13) concerns the selectors. The Xeon 6975P-C has both bits, the 8573C has only bit 13,
  and both store FIP. The engine's CPUID table shows the guest neither bit, and the guest's FIP
  was the host's.
- XSAVE instead of FXSAVE. Every save form stores FIP while the x87 state is not in its initial
  state, and FIP itself makes it so. HotSpot runs FXSAVE64 on every CPU (its `push_FPU_state`).
  At x86-64-v3, glibc's lazy binding saves with XSAVE without the x87 bit, which would remove
  Milestone 538's case, but not HotSpot's.
- Trapping FXSAVE. VMX and SVM have no exit for FXSAVE. Only CR0.TS or CR0.EM make it fault, and
  they make every SSE instruction fault too. KVM gives a user-space engine no way to intercept
  that fault.
- Clearing FIP at each VM exit or in the guest kernel at each task switch. An x87 instruction and
  a save in user code between two exits leave Intel's FIP in the image. The test program saved
  right after the instruction, with no exit between.
- A guest kernel that writes zeros into what it frees. It removes the images of ended threads and
  processes, but not the copies in live memory, and Pulsar still gave one value per vendor:

  | kernel | Pulsar's runs on GitHub's runners |
  |---|---|
  | Linux's `init_on_free=1` | It also zeroes all of RAM while memblock frees it at boot. Pulsar's guest has 5 GiB. On 6 of 9 runners its boot ran longer than the engine's 10 s without a VM exit and ended as a SPIN, a host-timed end. |
  | a patch that zeroes every page freed after boot | Intel and AMD gave other `fp` values for the clean run and campaign U's seed 40. |
  | a patch that zeroes every page and slab object freed after boot | Intel and AMD gave other `fp` values for seed 40. The clean run ended as a SPIN in 7 of 8 runs. Once, on an AMD host, it ran to its end. The zeroing makes long stretches without an exit, whose end is host-timed. |

  With the second patch, the guest RAM at stop 465,000 of seed 40 differed in 6 words of the
  portable view. The hosts were an Intel Xeon Platinum 8573C and an AMD EPYC 9V45. Each was at byte 8 of a
  16-byte block, where an FXSAVE image keeps FIP. Four held `0x00007fffeae7fea7` on Intel and 0
  on AMD, an address in HotSpot's code. The pages around them held stack frames, not zeros, so the
  guest had not freed them.

So the guest's own save images keep the vendor's FIP on stock KVM, and nothing in this list
removes it without a cost in determinism. A guest may run x87 instructions and then save its x87
state. Where the rules of Milestones 457 and 538 do not find the copy, its KVM fingerprints stay
one value per CPU vendor. The verdicts and `ctl` are the same on both vendors. No change was
kept (docs/HISTORY.md, Milestone 548; open item 261).

## The protocol

`src/serve.rs` is the Mac engine's `serve` with this machine: the controlled boot (the host's
SNAP S0/S1, READY), CTL, RESUME, the lock-step stops (EVENT, SENT, STOP; SEND, ACK, SNAP, CONT,
END), DISKOFF and CUT with the recovery boot, the same RESULT lines with `stops=`, `typed=`,
`inh=`. Differences: the cadence stop is due when the exit count crosses a multiple of `rb=`
(an instruction that needs two exits can step over one); the default cadence of agent images is 64
exits, as on the Mac. `spin=rewind` runs a schedule's phases in the rewind mode (Milestone 161;
refused before); the mode's checkpoints are taken after the stop hook and its replays do not call
it, so the stops, the typed input and `inh=` are those of the run, and a schedule that completes
plainly gives the same fingerprint with the mode on. A run from the worker's S1 and the same
schedule from a fresh boot give the same fingerprint (tested on the scripted vCPU and on KVM; until
the fix described in "A run from S1 against a fresh boot", only when no interrupt was pending at
the stop where the host took S1).

`DUMP <path>` at a stop (Milestone 398, tentative number) writes every vCPU's registers
(`KVM_GET_REGS`, `KVM_GET_SREGS`) and guest RAM to a file in hvx's format, for `hydo inspect
stacks` (`docs/design/inspect-stacks.md`). It only reads the vCPUs and RAM: a replay with a dump
at every tenth stop ended with the recorded fingerprint.

## Using it

- `hydo run --backend kvm …`, `hydo repro --backend kvm …`, `hydo explore --backend kvm …`,
  `hydo doctor --backend kvm`, or `HYDO_BACKEND=kvm` for all of them (Linux). The Mac has one
  engine.
- `hydo doctor --backend kvm` checks x86_64 Linux, VT-x or AMD-V, `/dev/kvm` and that this user can
  open it, what KVM offers (it opens the device and asks; no VM is made), the guest kernel by
  sha256 and the initramfs.
- The engine runs on a thread of the `hydo` process (KVM allows several VMs in one process);
  `HYDO_KVM=process` runs the program `hydo-kvm` instead, with the Mac engine's command line plus
  the disk: `hydo-kvm [--ram-mib N] [--cpu v3] --control boot serve|one <bzImage-kvm> <initramfs>
  <disk|-> <outdir> ["<schedule>"]`.
- The explorer draws schedules for it as for the Mac (the tokens both apply: no `cf=`, `pp=`,
  `xt*`; forced preemption points `pct=` instead), with hvx's images.
- An image that asks for several vCPUs is refused by the engine itself (for `hydo run`, the
  explorer and hydo-bench alike), not run on fewer (Milestone 159). An image with `guest.cpu: v3`
  runs at x86-64-v3 (`hydo-kvm --cpu v3`, Milestone 189) on a host whose KVM has AVX2, and is
  refused elsewhere with what the host lacks; `hydo doctor --backend kvm` says which.
- A run that ends as a SPIN (a counter loop the engine proved, Milestone 161) is run again by the
  host with `spin=rewind` (`hydo run`, `hydo repro`, the explorer and hydo-bench alike), and the
  second run is the one reported, as on the Mac; `HVM_SPIN_REWIND=0` turns that off for both
  engines. A schedule can also carry `spin=rewind` itself.
- `hydo repro` without `--backend kvm` of a KVM run (or with it, of an hvx run) runs the other
  engine and compares verdicts, not fingerprints, and says so; a control transcript is typed
  again only by the engine that recorded it.
- Where it runs: x86_64 Linux with `/dev/kvm` openable by the user and KVM from Linux 5.10 on
  (the user-space MSR exits and the MSR filter; `KVM_CAP_XSAVE` and
  `KVM_CAP_ENFORCE_PV_FEATURE_CPUID` too). In a VM, the provider must expose nested
  virtualization. It is not in either release tarball yet: a release needs `bzImage-kvm` in its
  `guest/`.
- Variables (hydo-config's registry, group `Kvm`): `HYDO_BACKEND`, `HYDO_KVM`, `HYDO_KVM_ENGINE`,
  `HYDO_KVM_KERNEL`, `HYDO_KVM_DEV`, `HYDO_KVM_STEP`, `HYDO_KVM_RUN_EXITS`, `HYDO_KVM_SPIN_SECS`,
  `HYDO_KVM_SPIN_MS`, `HYDO_KVM_TRACE`, `HYDO_KVM_ECHO`, `HYDO_KVM_DIAG`, `HYDO_KVM_DIAG_RAM`,
  `HYDO_KVM_TRACE_UNKNOWN`, `HYDO_KVM_PHASES` (Milestone 472, tentative number: "Where a run's
  host time goes"), `HYDO_KVM_SPIN_STATE` (`0` turns the full-state cycles off: "Loops
  that store"), `HYDO_KVM_CRAWL_SECS` (Milestone 452, tentative number: the host seconds of
  computing with a guest clock below a thousandth of host speed before the run ends as a SPIN;
  default 300, `0` off); the ABI probe's `HYDO_KVM_HEADERS` (tests). Since Milestone 452
  `HYDO_KVM_ECHO` also works under `hydo run`, which runs the engine in its own process: the
  console goes to the run's engine log.
- `--image-epoch N` (the program's option; `hydo` passes it for an image built before the
  fingerprint epoch 2): run the image as that epoch did (Milestone 204).

## x86-64-v3 (`guest.cpu: v3`, Milestone 189)

Programs built for newer CPUs need AVX2 at start: TigerBeetle's release binary, the official
Restate image, and anything compiled with `-march=x86-64-v3` stop with "illegal instruction" on a
v2 guest. Until Milestone 189 the KVM engine refused such images; now it gives them hvx's
x86-64-v3 CPU (Milestone 68) on a host whose KVM has AVX2. A v2 guest is exactly what it was:
the same CPUID table, the same vCPU state, the same fingerprints.

**What the guest sees.** `cpuid::table_for(Level::V3)`: the v2 table plus FMA, MOVBE, XSAVE, AVX
and F16C (leaf 1), BMI1, AVX2 and BMI2 (leaf 7), LZCNT (leaf 0x80000001), the basic leaves up to
0xD, and the XSAVE leaf for x87, SSE and AVX only, in the standard format (an 832-byte area, AVX at
offset 576; sub-leaf 1 zero: no XSAVEOPT, XSAVEC, XGETBV1 or XSAVES). No AVX-512, MPX, PKRU or AMX.
The vendor and everything hidden at v2 stay as at v2 (no TSC, no APIC, no RDRAND or RDSEED, no
PMU, no topology). KVM itself keeps two values of the table in step with the guest, as hardware
does: OSXSAVE mirrors the guest's CR4.OSXSAVE, and CPUID.0xD.0:EBX is the area's size for the
guest's current XCR0 (576 or 832 bytes). Both are functions of the guest's own state. The guest
kernel says "x86/fpu: Enabled xstate features 0x7, context size is 832 bytes, using 'standard'
format", `/proc/cpuinfo` lists `fma movbe xsave avx f16c abm bmi1 avx2 bmi2`, and glibc reports
x86-64-v3 as supported, as under hvx.

**How it is set.** `hydo-kvm --cpu v3` (the engine options carry it for `hydo run`, `hydo repro`,
the explorer and hydo-bench, from the image's manifest as for hvx). `sys::Kvm::with_level` checks
the host's `KVM_GET_SUPPORTED_CPUID` for every v3 bit, for XCR0 x87|SSE|AVX, and that the host's
XSAVE layout puts AVX at offset 576, and it needs `KVM_CAP_XCRS`; a host without them is refused
with the list of what it lacks (`hydo doctor --backend kvm` says whether v3 can run there). The
guest enables XSAVE components itself with XSETBV, which KVM handles in the kernel against the
table (a bit outside x87|SSE|AVX is a #GP), so XCR0 is guest state.

**Snapshots and fingerprints.** A v3 vCPU's state adds XCR0 (`KVM_GET_XCRS`/`KVM_SET_XCRS`,
restored before the XSAVE image); the YMM upper halves were already in the XSAVE image the engine
keeps (`KVM_GET_XSAVE`, 4096 bytes, standard format). The fingerprint of a v3 vCPU adds XCR0, the
header's XSTATE_BV restricted to x87|SSE|AVX (what the guest's own XSAVE writes; KVM may add PKRU on
a host with protection keys, which the guest cannot see) and the AVX state. A v2 state hashes as
before: `CpuState.xcr0` is 0 there, and the hash then reads nothing beyond the legacy area
(`cpu::tests::a_v2_state_hashes_as_before_v3`).

**What a v3 guest can see of the host, and how each is handled.**

| source | how it is handled | test |
|---|---|---|
| the feature bits, the XSAVE leaf, the vendor | one fixed v3 table on every host, checked against the host's KVM | `cpuid::tests::v3_*` |
| XCR0 | set by the guest's XSETBV (in KVM, no exit, no clock), limited by the table; in snapshots and in the fingerprint | S1 run equals fresh boot |
| the YMM upper halves | in the XSAVE image of every snapshot; in the fingerprint | S1 run equals fresh boot; `a_v3_state_hashes_...` |
| the XSAVE area's size and layout (Intel and AMD) | standard format only (no XSAVEC/XSAVES), AVX at 576 on both vendors, checked on the host | `v3_check_names_what_is_missing` |
| XSAVEOPT's "modified" optimization (whether it writes depends on the last XRSTOR, which host exits and context switches change) | hidden (CPUID.0xD.1 zero), so the guest kernel and glibc use plain XSAVE; VT-x cannot make XSAVEOPT or XSAVEC fault, so a program that uses them without checking CPUID could see it | the guest kernel's "standard" line |
| which components a core tracks as being in their initial state (XINUSE, the init optimization: the header's XSTATE_BV that the guest's own XSAVE writes into its RAM) | the core design's choice. On the build machine's hybrid Core i7-13700HX the x87 bit of a saved area is 0 on a performance core and 1 on an efficiency core, so the same run gave one fingerprint on each kind, and a third when the vCPU thread moved between them. A v3 vCPU thread is bound to one kind of core at its first run: the performance cores the process may use, else its efficiency cores (`hybrid::choose`, the CPUs in the engine's host line); across CPU models, as before, compare verdicts | unpinned runs equal the runs pinned to a performance core; pinned to CPU 16 they are the efficiency cores' own value |
| XGETBV with ECX=1 (reads XINUSE) | hidden (XGETBV1 is not in the table) but VT-x cannot make it fault: a program that executes it without checking CPUID reads the core's tracking | — |
| MXCSR_MASK (also written by XSAVE) | as at v2: left out of the vCPU part of the fingerprint, in RAM when the guest saves it | — |
| AVX frequency changes | timing only, which the exit clock does not see | — |
| the spin observer | its decoder knows no VEX instruction: a loop without exits that uses AVX is not resolved and ends as a SPIN, as any undecoded loop | — |

**Measured** (the build machine, Core i7-13700HX, Linux 6.6.35, `bzImage-kvm` `d50fbc67…`; every
schedule from a fresh boot unless marked S1, which is a run from the explorer's worker snapshot):

| image (sha256) | schedule | verdict | fp |
|---|---|---|---|
| the avx2 example (`2dcb4305…`, M140's build) | `disk=none \| run` | OK, 8 AVX2/FMA steps equal the scalar ones; xstate 0x7, 832 bytes, standard format | `963aa26e9b7a5a08` (twice, twice pinned to CPU 0, and S1) |
| | the same, pinned to CPU 16 (an efficiency core) | OK | `2068294767586e14` (twice) |
| | `disk=none \| run T=4:3600` | OK | `9da9f9e442eb9aa4` (twice, twice on CPU 0, S1); CPU 16 `8ee59a997783b9cd` (twice) |
| | `disk=none \| run` with `hydo explore --cpu v2` (the control) | VIOLATION `acked=0 good=0` (no AVX2) | `9398a9f5d5df5774` |
| restate-oci (`77978db5…`, the official image built for Broadwell) | `disk=none \| run` | OK, 6 of 6 steps answered | `62acce98929d1369` (twice) |
| | `disk=none \| run K=restate@2+2` | OK, 4 of 6 | `69c72be4dbd8e583` (twice) |
| | `disk=cut \| run C=4` | OK, 4 of 6 | `04f9abeff6e9c10b` (twice) |

The verdicts are hvx's for the same images (docs/REBASELINE.md 13.2). The 20 unbound runs of the
clock schedule after the binding gave `9da9f9e442eb9aa4` every time.

Before the binding to one kind of core, unbound runs of the avx2 image gave `c23937045b3bd29c`
twice, and the clock schedule gave the performance cores' value 14 times and another value once:
the thread had moved between the two kinds during those runs.

Every recorded v2 value of this document is unchanged with the v3 code in the engine:
`hv/kvm/kvm-check.sh` gave 16 of 16 (with the ledger-spin check, CPUs 0 and 16) and every recorded
KVM value of `hydo/onboard/recorded.json` (the release's Redis image's eight schedules, the netem
image, the S1 run `ac512c2616cef6a4`, the exploration's 46 runs and `hydo repro` 14 of 14), and the
stack's pinned reproducers' schedule gave `c3419179cf1a55ba` (VIOLATION, order 11) and
`c0746a7568ccf3b8` (OK), each twice.

`hv/kvm/v3-check.sh` checks v3 end to end on any KVM host, Intel or AMD: the doctor, two fresh
boots and a run from S1 of a v3 image (`hv/kvm/v3/hydo.yaml`, the avx2 example without its Nix
glibc, built by the release on the machine), a clock step twice, and the v2 control. On the build
machine it gave 5 of 5 (its image `1ae6a578…`, `disk=none | run` `856667408ac3beaa` from fresh
boots and from S1).

**TigerBeetle does not run on this engine, at any CPU level.** Its three-replica image of
Milestone 179 (`4dfaec44…`, 8 GiB, v3) boots on it and starts `tigerbeetle format` in the first
replica's `setup:`, whose AVX2 code runs (the vCPU was found in its `vmovdqu` stores), and then
makes no VM exit again: the run ends `ERROR boot: SPIN` after `HYDO_KVM_SPIN_SECS` (10 s by
default; with 600 s it spun until stopped, with constant memory). `format` waits for its disk writes
by polling io_uring's completion queue from user space without a system call (TigerBeetle's
`io.tick()`, Zig's `copy_cqes` with no wait). On this engine the disk's completion interrupt is
raised 16 exits after the request, and a completion reaches user space only when the guest kernel
is entered again; a loop with no exit and no system call gets neither, so it waits forever. On hvx
the PMU clock interrupts it. The spin observer cannot prove the loop a cycle (it stores to memory,
calls functions and uses VEX instructions), so it is the class "anything else that runs without
exits ends the run as invalid" (docs/OPEN-ITEMS.md open item 45 (c)), not a v3 problem. A remedy needs an
exit at a point the guest alone fixes inside such a loop: a proof of exact cycles that also
covers stores (writes that put back the same bytes) and AVX registers, or a branch-counting
interrupt as hvx's. Milestone 194 built the first as a prototype (`HYDO_KVM_SPIN_STATE=1`, "Loops
that store: full-state cycles"); with it the single-replica image runs on this engine.

**On an AMD host (GitHub's runners).** Run on 2026-11-08 (Milestone 194, a temporary workflow on a
branch deleted afterwards; the results are below the steps). The steps, on `ubuntu-24.04` (AMD EPYC
there), with the branch checked out:

1. Give the runner's user `/dev/kvm`: write the udev rule
   `KERNEL=="kvm", GROUP="kvm", MODE="0666", OPTIONS+="static_node=kvm"` to
   `/etc/udev/rules.d/99-kvm4all.rules` with sudo, then `sudo udevadm control --reload-rules` and
   `sudo udevadm trigger --name-match=kvm`.
2. Install the published Linux release (it has `guest/bzImage-kvm`): download
   `hydo-linux-0.2.0.tar.gz` from the GitHub release `v0.2.0`, unpack it, and run
   `./hydo-linux-0.2.0/install.sh --no-module --prefix "$HOME/hydo-rel"`.
3. Build this tree's `hydo` as a static program: `sudo apt-get install -y musl-tools`,
   `rustup target add x86_64-unknown-linux-musl`, then
   `CC_x86_64_unknown_linux_musl=musl-gcc cargo build --release --locked -p hydo --target x86_64-unknown-linux-musl`.
4. Run the check: `HYDO=target/x86_64-unknown-linux-musl/release/hydo REL="$HOME/hydo-rel"
   OUT="$RUNNER_TEMP/v3" sh hv/kvm/v3-check.sh` (it compiles `hydoavx` with the runner's `cc`
   and builds the image with the release), and keep `$RUNNER_TEMP/v3/v3-check.log` as an artifact,
   with `grep -m1 'model name' /proc/cpuinfo`.

On the runners the release assets were downloaded with `gh release download` (the plain download
URLs answered 504 that day), `kvm-check.sh` was started by its absolute path (before the fix in
Milestone 194 it found the ledger-spin example only that way), and the ledger-spin programs were
compiled with the runner's gcc 13.3 (`GCC=gcc sh hv/kvm/spin/build.sh`), so that image has other
bytes than the pinned build.

**Results** (this branch's static `hydo`, the code of Milestone 194 at `e38b6e4d`; the published
0.2.0 release; nested virtualization in the runners' VMs, Linux 7.0.0-1017-azure, 4 vCPUs; nine
runner jobs over three workflow runs on three CPU models: AMD EPYC 7763, 9V74 and 9V45; a run whose
release download failed with 504 is not counted). `hydo explore --schedule "disk=none | run"`
printed the run's result and then exited 1 with "cannot read the schedule ...: no dseed=" (a
schedule without `dseed=`; not looked into, the result line was read):

| check | result on every runner and CPU model |
|---|---|
| `kvm-check.sh`, `HYDO_KVM_SPIN_STATE` off | 16 of 16 on all three models (the first run, before the path fix, 15 of 16 with only the ledger-spin image missing, on 9V74 and 7763) |
| Redis (`d255fb2b…`) `disk=none \| run` | OK `93da6e186fe00d1a` (the published 0.2.0's value on these runners) |
| `disk=cut \| run C=12 R=everysec` | VIOLATION k:1 `ea0afd368b0ab9b1`, also 10 of 10 on each of CPUs 0 and 1 |
| from S1 | `c38398d54f65b65a`, the fresh boot's |
| `K=redis@5+2`, `P=redis@4+3`, `T=6:3600`, `disk=ioerr:20 dseed=7`, `tj=1234 tjpm=300`, `pct=99 pctn=4` | `b0ded09c81feee03`, `3e24cfb5426583f9`, `af721c855db6470c`, `d7f681e813a3d913`, `a00ee8a0780e05c3`, `ed578e96dad5e3e8`, each twice (the Intel verdicts) |
| exploration, seeds 1-20, 2 workers | 46 runs, `hydo repro` 14 of 14 with the recorded fingerprint |
| netem image (`bd4c979f…`) | OK `0ae295b2d6b8280e` twice |
| ledger-spin (`ef05d20c…`, the runner's gcc) | OK `0ee1692e3f434c9a`, 4 of 4 through the rewind mode |
| `v3-check.sh` (image `1ae6a578…`, the build machine's bytes) | 5 of 5: `disk=none \| run` OK `bbe57a517805cd64` from fresh boots and from S1, `T=4:3600` `6b7c5fa1ce83371c` twice, the v2 control fails (Intel: `856667408ac3beaa`) |
| TigerBeetle's single replica (`9bb2da8a…`, the build machine's bytes) with `HYDO_KVM_SPIN_STATE=1` | `disk=none \| run` OK `adf23d40c773219d` twice; `K=tigerbeetle_0@5+3` OK `abc2842bcb614ec0` twice; `disk=cut \| run C=10` OK `37e02cc8895a8935` twice; from the worker's S1 (a third workflow run, on 7763, 9V74 and 7763) `adf23d40c773219d`, the fresh boot's; 120 to 200 s of wall time per run (about 20 s on the build machine) |

Every value was the same on all three CPU models: on these
runners an AMD host gives one set of fingerprints for v2 and for v3 alike, other than Intel's and
with Intel's verdicts. The XINUSE tracking that splits a v3 guest's fingerprints between the two
core types of the build machine's hybrid Intel CPU does not differ between these AMD models.

Left: several vCPUs stay hvx's.

## The CPU's caches (`guest.cpu_cache`, Milestone 203)

Without the key the table describes no caches: leaf 2 has no descriptors, leaf 4 ends at sub-leaf
0, and leaf 0x8000_0006 is zero. The key is on by default for images built at the fingerprint
epoch 2 and later (Milestone 204). With it (`hydo-kvm --cpu-cache on`,
`cpuid::table_with`) leaf 2 says "read leaf 4", leaf 4 lists a 32 KiB L1 data and instruction
cache, a 256 KiB L2 and an 8 MiB L3, and leaf 0x8000_0006 gives the L2 again. The values are the
hvx module's (`hydo_hvx::abi::HVX_CPUID4_SUB`, checked against `hvx_abi.h` by `hydo-hvx`'s ABI
test), so both engines describe the same caches. Nothing in the table depends on the host, so it
adds no source of nondeterminism. The table without the key is byte for byte the one before
(`tests::table_is_fixed`), so an image built before epoch 2 keeps its recorded values.

The key exists because the glibc 2.28 of Red Hat Enterprise Linux 8 and its rebuilds takes 0 as
its non-temporal copy threshold when CPUID describes no caches, and its AVX `memcpy` then fails.
On the build machine an AlmaLinux 8.10 image at `guest.cpu: v3` gave, each run twice from a fresh
boot with one fingerprint: without the key VIOLATION `06e3244d55cdbe7e` (the Python copy test
crashed, `getconf` reported cache sizes of 0), with it OK `9037e4e693bab2e0` (`getconf`: 32768,
32768, 262144, 8388608).

## Several vCPUs

KVM gives no instruction-exact clock, so the engine cannot give turns of an exact length of guest
work as hvx does (hvx counts retired branches with the PMU, M66). Since Milestone 219 it runs
several vCPUs in turns of counted exits instead, with `--vcpus N` (2 to 8) and the SMP guest kernel
`bzImage-kvm-smp`: `docs/design/kvm-vcpus.md` describes it, with its runs. Without the option the
engine has one vCPU and runs exactly the code of before.

A proven exit-free loop ends its vCPU's turn when another vCPU is runnable. Since Milestone 464
(tentative number) the parking rule also jumps the clock when every runnable vCPU spins in a
proven loop over unchanged memory, as one vCPU's idle does (`docs/design/kvm-vcpus.md`, "The
parking rule"). With `HYDO_KVM_TRACE` the trace has a line for each look, each turn, and each
such jump, and each vCPU's registers and code at a SPIN.

## AMD hosts

The table says `GenuineIntel` on every host, so the guest runs the same kernel paths everywhere.
On AMD, KVM's cross-vendor support covers what a 64-bit Linux guest with this table could hit
(SYSENTER in 64-bit mode is not used: no 32-bit compatibility). The differences that remain are
the hardware's (undefined flags, as above) and one gap: AMD has no RDRAND or RDSEED exiting, so a
user program that executes RDRAND without checking CPUID gets hardware random bits there (glibc,
OpenSSL and the Go and Rust runtimes check CPUID first). GitHub's AMD runners ran it at v2 on
2026-11-08 (docs/OPEN-ITEMS.md, open item 45): the same verdicts as on Intel, fingerprints of their own. At
v3 the standard XSAVE format is the same on both vendors (the engine checks the AVX offset on the
host); which components a core tracks as initial, and MXCSR_MASK, are the core's, so a v3 guest's
fingerprints are per CPU kind there too. A v3 guest ran on AMD in Milestone 194 (GitHub's runners,
EPYC 7763, 9V74 and 9V45: `hv/kvm/v3-check.sh` 5 of 5, one fingerprint on all three models;
"On an AMD host" above).

## Code structure

- `abi.rs` the KVM ABI subset (pure; `tests/abi.rs` compares it with `<linux/kvm.h>`);
- `sys.rs` the ioctls, the `kvm_run` page, kicks: with `mem.rs` the only `unsafe` code;
- `cpu.rs` the `Cpu` and `Hypervisor` traits and `CpuState`; `script.rs` a scripted vCPU (its
  steps run to the next operation's address, as KVM's run to a breakpoint);
- `mem.rs` guest RAM, the RAM bases snapshots share, and RAM images (with `sys.rs` the only
  `unsafe` code); the disk's copy-on-write blocks are hydo-hvm's `disk`;
- `cpuid.rs` (the v2 and v3 tables), `msr.rs`, `pic.rs`, `uart.rs`, `machine.rs`, `layout.rs`,
  `boot.rs`, `kernel.rs`; `hybrid.rs` which kind of core a v3 vCPU runs on;
- `vmm.rs` the machine, the run loop (generic over the vCPU) and the rewind mode; `spin.rs` the
  spin observer's rules, the decoder's data flow and the counter-loop proof;
- `portable.rs` the portable fingerprint's view of RAM and of the vCPU state (Milestone 457);
- `phases.rs` where a run's host time goes (`HYDO_KVM_PHASES`, Milestone 472);
- `serve.rs` the protocol; `bin/hydo-kvm.rs` the program.

Everything but `sys.rs` builds and is tested on any system: the run loop, devices, interrupt rule,
snapshots, fingerprints, the spin observer and the protocol run on the scripted vCPU in
`tests/engine.rs`.

## The check on a KVM machine

`hv/kvm/kvm-check.sh` does it end to end on any x86_64 Linux machine where the user can open
`/dev/kvm` (no root, no module): the doctor; the quickstart's Redis image built by the release; two
boots from scratch identical; the quickstart's two schedules each twice identical; a run from the
worker's S1 equal to the fresh boot; the power-cut schedule ten times on each listed CPU; an
exploration of 20 seeds with 2 workers and `hydo repro` of it; a kill, a pause, a clock step, an
I/O error, tick jitter and forced preemption points, each twice; a network fault (the release's
`hydo-netem.yaml`) twice. It needs: nested virtualization when the machine is a VM (Intel VT-x
or AMD-V exposed to the guest), the Linux release unpacked, `bzImage-kvm` in its `guest/`, and this
tree's `hydo`. On the build machine it takes about 2 minutes. With `SPIN_BIN=<dir>` (the two
programs of `hv/kvm/spin/build.sh`) it also builds the ledger-spin example and checks that its
counter loops are resolved in the rewind mode with one fingerprint on every CPU of `CPUS`
(Milestone 161; 16 checks).

## Phase 2: the runs on the build machine

The build machine: a 13th Gen Intel Core i7-13700HX (hybrid: performance cores are CPUs 0-15 with
Hyper-Threading, efficiency cores CPUs 16-23), NixOS, Linux 6.6.35, `/dev/kvm` usable by the login
user (no root used). Release `hydo-linux-0.1.0` (`e9538ed9…`), the Redis image built by it
(`d255fb2b…`, the quickstart's bytes); final kernel of phase 2 `319b234e…` (Milestone 159 pinned `d50fbc67…`; its values are in the last section).

| check | result |
|---|---|
| `hydo doctor --backend kvm` | all checks passed |
| `disk=none \| run`, two fresh boots | `e83662dd590459b9` twice, OK acked=20 |
| `disk=cut \| run C=12 R=everysec`, 10 runs on CPU 0 and 10 on CPU 16 | `3d182f077f11bd93` all 22, VIOLATION key k:1 lost (hvx: the same verdict) |
| `disk=none dseed=1 \| run` from the worker's S1 and from a fresh boot | `54b23fde79633d11` both |
| `K=redis@5+2`, `P=redis@4+3`, `T=6:3600`, `disk=ioerr:20 dseed=7`, `tj=1234 tjpm=300`, `pct=99 pctn=4`, each twice | `1ac74b78a5d8b93d`, `3aab5eacc751c221`, `cd8bb36b76e0330f`, `f497abecdf327a82`, `68743a7fd3d5357b`, `21c58cec1be78116`, each twice the same |
| netem image, `N=redis@3-6:delay,300ms`, twice | `ff5b507ffd7ddda5` twice, OK retrans=0 |
| exploration, seeds 1-20, swarm, 2 workers | 38 runs in 17 s (4,435 runs/hour, 0.7 s per run, worker boot 1.2 s); 9 failures (io-errors 3, lying-disk 4, unsafe-knob 2), all reproduced; minimal schedules `disk=lying:3 dseed=eac0b527c5ac67d9 \| run C=20` and `disk=cut dseed=1f16055b6d41c6d9 \| run C=9 R=no`, hvx's two, each twice identical; `hydo repro` 11 of 11 with the recorded fingerprint |
| the same exploration twice (earlier kernel) | the same 40 fingerprints and the same report |
| the pinned reproducer schedule `disk=none dseed=4d5cb825dfaab05b \| run K=redis@11+1 C=24` on the stack images (MySQL 8.4, Kafka 3.5 on the JVM, Redis, the Go order service), twice on CPU 2 and twice on CPU 18 | old order service: `fa7e8cd18379d640` four times, VIOLATION order=11 is in kafka but the client was never ACKed (hvx: the same verdict); fixed one: `ac8e66b59f4f7a38` four times, OK |
| an exploration of the stack image (old order service), seeds 1-6, one worker | 6 schedules in 46 s (4.8 s per run, worker boot 12.8 s); 1 failure (io-errors, `ERROR front restart failed`), reproduced |

## Milestone 159: the review and the second verification

The engine was transplanted onto the rewritten history (first verified unchanged: with the phase-2
kernel `319b234e…` rebuilt from the transplanted recipe, every value of the table above came out
again), then reviewed with the code read on its own. What the review changed (docs/HISTORY.md
"Milestone 159" has each finding with its reasoning):

1. The spin observer steps to hardware instruction breakpoints instead of the trap flag ("Exit-free
   loops"): a fault during a step had left TF in an exception frame in guest RAM, depending on
   when the kick came.
2. The guest kernel flushes the TLB entry when it clears an accessed bit (a new kernel pin).
3. Snapshots take the FPU state with `KVM_GET_XSAVE`/`KVM_SET_XSAVE`; `KVM_SET_FPU` did not mark
   the x87/SSE components present in the XSAVE header.
4. `KVM_CAP_ENFORCE_PV_FEATURE_CPUID`: no KVM hypercall or PV MSR reaches the guest.
5. A bounds check in the guest page-table walk (a guest could panic the engine thread).
6. Several vCPUs and `guest.cpu: v3` are refused by the engine for every caller; `hydo repro` and
   `--transcript` know the engine a run was recorded by.

The values with the code and kernel of this milestone (the build machine, a 13th Gen Intel Core
i7-13700HX: performance cores CPUs 0-15, efficiency cores CPUs 16-23; Linux 6.6.35; the Linux
release of M158 for the guest files; nothing as root, no module touched):

| check | phase 2 (kernel `319b234e…`) | Milestone 159 (kernel `d50fbc67…`) |
|---|---|---|
| `hv/kvm/kvm-check.sh` | 15 of 15 | 15 of 15 |
| `disk=none \| run`, two fresh boots | `e83662dd590459b9` | `bfa03053d51bec8a`, OK acked=20 |
| `disk=cut \| run C=12 R=everysec` | `3d182f077f11bd93`, 22 runs | `8ed16d6da60c34c6`, 122 runs (60 on performance cores 0 and 2, 60 on efficiency cores 16 and 18, 2 unpinned), VIOLATION k:1 lost |
| S1 against a fresh boot | `54b23fde79633d11` | `ac512c2616cef6a4` |
| kill, pause, clock step, I/O error, tick jitter, preemption points | six values, each twice | `818c50920c9ced38`, `b72c5c7732e6a67f`, `49a776b9f1c8febd`, `b059f4d71358bc4d`, `06ee67ef4d1a50b2`, `aec48eb5ca42eca3`, each twice, the same verdicts |
| netem delay | `ff5b507ffd7ddda5` | `0fcb6905c8f54cd1`, OK retrans=0 |
| exploration, 20 seeds, 2 workers | 38 runs, 9 failures | 46 runs, 11 failures (hvx's classes and counts), hvx's two minimal schedules plus a third (data disk unmountable), repro 14 of 14; run twice: the same 46 fingerprints, reports equal but for wall-clock lines |
| stack, pinned reproducers' schedule, CPUs 2 and 18, twice each | old `fa7e8cd18379d640`, fixed `ac8e66b59f4f7a38` | old `c3419179cf1a55ba` VIOLATION order 11, fixed `c0746a7568ccf3b8` OK; 90 and 98 spins resolved per run with breakpoint steps |

Every fingerprint moved (the guest kernel's bytes and the hashed FPU state changed); every
verdict is the one of phase 2 and of hvx.

Left: an AMD host (never run; RDRAND, RDSEED and TSX cannot be made to fault there); several
vCPUs (no instruction-exact clock on KVM); counting loops without exits (the Mac's rewind mode is
not ported); snapshots keep the whole disk in memory; the engine is in neither release tarball.

## Milestone 161: counter loops and shared snapshots

What was built ("Counter loops: the rewind mode", "Memory: snapshots that share"): the
counter-loop proof and the rewind mode, `spin=rewind` accepted and the host's re-run of a SPIN
extended to this engine, a copy-on-write disk (in hydo-hvm, so the Mac engine's snapshots share
too) and RAM bases with private pages. The guest to prove it: `hv/kvm/spin/ledger-spin`,
the Mac's ledger-spin for x86_64, whose CGI busy-waits in user space for a timer signal in every
request, without a system call or a clock read (`hv/kvm/spin/spinvar.c`: `spin_load` an exact
cycle, `spin_count` the counter loop `mov edx,[fired]; add rax,1; test edx,edx; jne`, built by
`hv/kvm/spin/build.sh` with the pinned static gcc 13.2.0 and binutils 2.41: `97fc2b0e…` and
`f46111a9…`; the image `f16a3762…`, built twice with the same bytes by the Linux release of M158).

| check (the build machine; kernel `d50fbc67…`; the release of M158) | result |
|---|---|
| `hv/kvm/kvm-check.sh`, three times (the second and third time with the new ledger-spin check: 16 of 16; the third from the final tree) | 15 of 15, every value of Milestone 159's table: `bfa03053d51bec8a`, `8ed16d6da60c34c6` (22 runs each time: twice, 10 on CPU 0, 10 on CPU 16; and 3 in the measurements), S1 against a fresh boot `ac512c2616cef6a4`, `818c50920c9ced38`, `b72c5c7732e6a67f`, `49a776b9f1c8febd`, `b059f4d71358bc4d`, `06ee67ef4d1a50b2`, `aec48eb5ca42eca3`, `0fcb6905c8f54cd1`; the exploration 46 runs, `hydo repro` 14 of 14 |
| the exploration again (20 seeds, swarm, 2 workers), and once with the code before this milestone | the same 46 schedules and fingerprints, three times |
| the stack, the pinned reproducers' schedule, twice on CPU 2 and twice on CPU 18 | old `c3419179cf1a55ba` four times, VIOLATION order 11; fixed `c0746a7568ccf3b8` four times, OK (Milestone 159's values) |
| ledger-spin `disk=none \| run` without the rewind mode | `ERROR workload: SPIN` at once, the counter loop proven at `rip 0x4010cc` (the code before this milestone: the same SPIN after 10 s) |
| ledger-spin with the host's re-run in the rewind mode | `disk=none \| run` `f796ae624a9473d1` OK acked=30; `K=front@10+2` `cab50b0e332bc0b7` OK; `P=front@5+3` `603bcb8735ba9c4b` VIOLATION entry 5 stored twice (the example's planted bug); `T=8:3600` `9fa90d803a6ebb1d` OK; each four times, twice on CPU 2 and twice on CPU 18; in one run 79 counter loops proven and resolved, 478 checkpoints, 1,039 exits replayed |
| ledger-spin, exploration of 10 seeds with 2 workers, twice | the same 10 fingerprints, every run OK |
| the Mac engine with the copy-on-write disk (this tree's `hydo-hvm`, the Mac release of M158, each twice) | Redis `67e5d6469f1a90a5`, `C=12 R=everysec` `a6870a92a1bbf0ae`, `disk=lying:3 dseed=eac0b527c5ac67d9 \| run C=20` `0441476f5fd74d0b`, ledger-spin `aa732142c0f5567f` and `P=front@10+2` `3b4dd4910d2a6123`: docs/REBASELINE.md 13.4's values |

No fingerprint moved: the RAM and disk hashes read the same bytes in the same order, the
observer steps exactly as before and reports a counter loop only where it gave up before, and the
rewind mode is on only in runs the host starts with `spin=rewind`.

Left: the rewind mode on an AMD host and in a guest with several counter loops at once in one
pass (both untested); a loop without exits whose counter decides when it ends (a wait counted in
iterations) is not an infinite loop, so nothing is proven: it runs on and, when it lasts
`HYDO_KVM_SPIN_SECS`, ends the run as a SPIN, as before; S0 and
S1 are two RAM bases (S0 could be kept as the pages where it differs from S1); the image file's
page cache counts in each process's resident set (shared and reclaimable, but visible in RSS).

## Milestone 172: in the Linux release

The Linux release ships the engine from 0.2.0 on: `bin/hydo-kvm` (the program; by default the
engine runs inside `hydo`) and `guest/bzImage-kvm` (a pinned asset, `d50fbc67…`, with its own
entry in the component list and its recipe in the sources archive). `hydo doctor` reports the
engine's files and the state of `/dev/kvm`; the release's QUICKSTART has a section "Run without the
kernel module (KVM)". The 0.2.0 candidate, installed with `install.sh --no-module` on the build
machine, gave this document's values for the release's Redis image (`bfa03053d51bec8a`,
`8ed16d6da60c34c6`, netem `0fcb6905c8f54cd1`, the exploration's 46 runs twice the same);
docs/HISTORY.md "Milestone 172".

## A run from S1 against a fresh boot (after Milestone 172)

Found in the libSQL onboarding (`hydo/onboard/examples/libsql-replica/RESULTS.md`, friction 19): on
one image every schedule gave one fingerprint from a fresh boot (`hydo run`) and another from the
explorer's worker, which restores its S1 for every run; each was the same every time and the
verdicts agreed. So `hydo repro` of an explorer finding on such an image says DIFFERENT.

**The cause.** At a stop the host's commands (SNAP among them) are served at the top of the run
loop, before the interrupt rule. When an interrupt became pending at the exit before that stop
(for example an idle HLT whose clock jump reached the timer's deadline, the case of the test
below), the run that took S1 goes
on in the same vCPU, whose `kvm_run` still says what KVM said at that exit
(`ready_for_interrupt_injection` = 1), and injects the interrupt at once. A run restored from S1
loads the vCPU's whole state into a fresh vCPU, but `kvm_run`'s outputs are not part of that state:
a fresh vCPU says 0 until its first `KVM_RUN`. The interrupt rule therefore asked for the interrupt
window, KVM gave that exit at once, and the exit was counted: from there on the restored run was
one exit (2.5 µs of guest time) behind the fresh boot, which moves where events fall on the
cadence stops (the libSQL transcripts first differed at a cadence stop, `at=` 62848 against 62912,
one cadence apart) and with it everything after. Where nothing was pending at S1's stop the two
runs agree, which is why the Redis image's check at the default step passed. The rewind mode
(Milestone 161) already kept these flags with its checkpoints; snapshots did not.

**The fix** (`hydo/crates/hydo-kvm/src/vmm.rs`): `XSnap` keeps the vCPU's `run_flags()` and a
restore gives them back after loading the state, as the rewind mode does. The scripted vCPU of the
tests now keeps the flags as KVM does (set only when a run or a completion returns, 0 in a fresh
vCPU), and `a_run_from_s1_equals_a_fresh_boot_wherever_s1_is_taken` takes S1 at each of the first
40 stops of a boot with a stop at every exit: without the fix it fails where S1 lands on the
HLT whose clock jump makes the timer pending (one exit more, 84 stops against 83).

**The measurements** (the build machine; `HYDO_KVM_STEP`, the nanoseconds per exit, varied only to
move where S1 lands; each line a run from a worker's S1 by `hydo explore --schedule` and a fresh
boot by `hydo run`):

| image, schedule | before the fix | with the fix |
|---|---|---|
| the release's Redis image (`d255fb2b…`), `disk=none dseed=1 \| run`, steps 2300 to 2700 by 20 (21 steps) | 8 of 21 differ (2340, 2460, 2480, 2600, 2640, 2660, 2680, 2700) | 0 of 21 differ; every fresh-boot fingerprint the same as before the fix |
| the release's Redis image, the default step | `ac512c2616cef6a4` both | the same |
| the stack's pinned reproducers' schedule, old and fixed order service | `c3419179cf1a55ba`, `c0746a7568ccf3b8` both | the same |
| libsql-replica rebuilt from its folder: "set once" with `disk=none dseed=1 \| run` (the default step and six others) and `K=primary@10+4`; the final folder with `disk=none dseed=1 \| run` and `disk=cut dseed=1 \| run C=20` | all equal (this rebuild's S1 does not land on such a stop; the onboarding's image did) | all equal, the same values |

A fresh boot restores no snapshot until a power cut, whose recovery boot restores the host's S0
(the fix applies there too); none of the recorded values moved: `hv/kvm/kvm-check.sh` with the
fix (the release of M158 with this tree's `hydo`, CPUs 0 and 16, with the ledger-spin check) gave
16 of 16 and every value of this document (`bfa03053d51bec8a`, `8ed16d6da60c34c6` 22 times, S1
`ac512c2616cef6a4`, the six fault schedules, netem `0fcb6905c8f54cd1`, the exploration's 46 runs
with `hydo repro` 14 of 14, ledger-spin `f796ae624a9473d1`), and the stack's pinned reproducers'
schedule (a power cut) gave `c3419179cf1a55ba` and `c0746a7568ccf3b8` from S1 and from a fresh boot.
A run from S1 moves only on an image where it differed from the fresh boot, and then to the fresh
boot's value; an exploration recorded before the fix on such an image does not reproduce its
fingerprints any more (its verdicts do).
