# Loops without VM exits on the Mac and KVM engines

This page is the status of Milestone 274 (tentative number), 2026-11-16. The KVM engine has the branch tick
(`guest.branch_tick`, opt-in). The Mac engine's spin observer resolves TigerBeetle's polling loop.
The Mac engine has no answer for a loop whose memory changes in every pass. Milestone 498
(tentative number) added the KVM engine's system-call clock for a thread that loops through
system calls ("The system-call clock" below). Milestone 507 (tentative number) gave the Mac
engine the same clock ("The system-call clock on the Mac engine" below). Milestone 514
(tentative number) added the loop clock of both engines for a thread that loops in user code
without a system call ("The loop clock" below). Milestone 557 (tentative number) gave the KVM
engine's loop clock room for three loops of one process.

## The problem

The Mac and KVM engines count the guest's time in VM exits, and they deliver every interrupt at an
exit. A VM exit is a return of the guest's CPU to the engine: an I/O access, a timer register, a
HLT. Guest code that makes no exit gets no time and no timer interrupt, so the guest kernel never
preempts it. Two programs show it:

- TigerBeetle polls io_uring's completion queue from user space (Milestone 194). On the Mac its
  boot ended `ERROR boot: SPIN` (open item 13).
- kine, the storage layer of k3s, loops on a closed Go channel after a watch is cancelled
  (Milestone 256). Go's `select` draws a random order of its cases in every pass, so the runtime's
  random state in memory changes in every pass.

hvx answers this with its PMU branch clock: the CPU's performance counter interrupts the guest
after a counted number of retired branches (Milestone 33).

The engines already resolve two kinds of such loops, with the spin observer. After 5 ms of host
time without an exit, the watchdog kicks the vCPU out of the guest, and the observer looks at the
loop. A loop that returns to the same state of the whole machine is a cycle. It waits forever.
So the observer delivers the interrupt at a canonical point of the cycle, which depends on the
cycle, not on when the kick came (Milestones 53 and 194). A loop that only counts in registers is
replayed from a checkpoint at the last exit (the rewind mode, Milestones 161 and 53). kine's loop
is neither: its memory differs after every pass, and how many passes ran before the kick depends
on the host.

## What the point must depend on

The interrupt must come at a point that the guest alone fixes. The kick comes at a host time, so
the kick cannot be the point. The point must follow from the guest's execution since its last
exit. For kine's loop, that means a count of something the guest does, from the last exit on. The
count must be exact on every host, and the engine must be able to stop the guest exactly at the
count. Three ways were measured.

## Option 1: a host counter of the guest's branches (KVM)

A `perf_event` on the engine's thread counts the guest's retired conditional branches in user mode
(`exclude_host`, `exclude_kernel`). `perf_event_paranoid` 2 lets a user count such events of its
own thread. Milestone 194 measured it on the build machine. This milestone measured GitHub's
runners with `hv/kvm/pmu/pmuprobe.c`, in the one-off workflow `tmp-exitfree-kvm` (run
43903881480, eight `ubuntu-24.04` jobs):

| host | jobs | a counter? | exact count | overflow skid | trap-flag step | exit, counter off / on / with a read |
|---|---|---|---|---|---|---|
| Intel Xeon 6975P-C | 3 | yes | `0x11c4`: 3,000 of 3,000 runs of 1,000 branches, 50 of 50 of 10^6 | 26 branches (one run 28) | 17.0 µs | 10.6 / 14.4 / 16.1 µs |
| Intel Xeon Platinum 8573C | 1 | no: "no PMU driver" | - | - | - | 5.3 µs / - / - |
| AMD EPYC 7763, 9V45, 9V74 | 4 | no: "PMU not available due to virtualization" | - | - | - | 5.6 to 6.8 µs / - / - |

- On the 6975P-C, `0x01c4` counted only taken branches (999 for 1,000), and `0x00c4` counted the
  loop's unconditional jump too. Only `0x11c4` (`BR_INST_RETIRED.COND`) was exact.
- The runners' own `perf_event_paranoid` is 4, which allows no event. A job sets it to 2 with
  `sudo`. Counting the guest's kernel too needs -1 or `CAP_PERFMON`.
- The skid is how far the guest runs past the counter's overflow before `KVM_RUN` returns. The
  guest never stops early, so the engine sets the overflow before the count and steps the rest.
- In four later runs every Xeon 6975P-C host had the counter, and no other host had one (a Xeon
  Platinum 8370C and the AMD EPYC models). How many of eight jobs got a 6975P-C varied from 1 to 6.

The counter costs every exit 3.8 µs while it counts, and a read of it 1.7 µs more, on these
nested hosts. A run without long stretches pays that and nothing else.

## Option 2: a guest PMU that the guest kernel programs (KVM)

KVM offers the guest a virtual PMU (the probe read CPUID leaf 0xA as version 2, 8 counters of 48
bits, on the 6975P-C). The guest kernel could program a counter and take its overflow interrupt.
This was not built, for two reasons. The interrupt goes through KVM's in-kernel local APIC, and the
engine has no in-kernel interrupt controller: its APIC and timer are its own. And the overflow
interrupt has the same skid as option 1, with no way for the engine to land on the count.

## Option 3: single steps from a fixed exit count

Without a counter, the engine would have to single-step the guest from its last exit to a fixed
instruction count. Every exit-free stretch that reaches the count must be stepped, and the engine
learns that a stretch is long only from the host-timed kick. So the count must be at least the
instructions a fast host runs before the kick: about 2.5·10^7 for a 5 ms kick. One tick would
take about 425 s on the runners (17 µs per step) and 60 s on the Mac (2.4 µs). This was not built.

## The Mac

Hypervisor.framework gives the engine no counter of the guest:

- The guest's PMU registers trap to the engine with nothing behind them (`hv/hvm/PROBE.md`, 3a).
  With guest EL2 on, the framework of macOS 15 emulates a guest PMU. EL2 needs an M3 or later;
  this Mac is an M2 Pro (`hv_vm_config_get_el2_supported` is 0).
- The host's counters, configured with root, never count the guest in the configurable counters,
  and the fixed instruction counter counts host work too, with a spread of thousands
  (Milestone 48).
- A software step costs 2.4 µs (420,000 steps per second, PROBE.md 4), and a stop at a hardware
  breakpoint 4.8 µs (Milestone 241). Both are exact, but option 3's cost applies.

So the Mac engine cannot interrupt kine's loop at a point the guest fixes. It can resolve
TigerBeetle's loop, which is a cycle of the whole machine. The Mac observer already compared the
pages a pass writes, but it armed its breakpoint at the kick's instruction. TigerBeetle's kicks
come inside `memset`, which one frame calls twice per pass, so consecutive arrivals there never
had the same registers, and every look gave up after 64 arrivals. The observer now moves its
breakpoint to the return address (`x30`) after 16 arrivals without a repeat, up to three times.
Where a look is armed decides only whether a cycle is found, never the canonical state it is
resolved at. A run that resolved a loop before resolves it at the same point.

## The branch tick, as built (KVM)

`guest.branch_tick: true` is a format-1 addition. `hydo build` writes the period, 2^26, into the
image's `/etc/hydo/branch-tick`. hydo-engine passes it to the KVM engine as `HYDO_BRANCH_TICK`.
The Mac engine refuses the image before any VM, and hvx ignores the key. The code is
`hydo/crates/hydo-kvm/src/branches.rs` and the `bt_` functions of `vmm.rs`.

**The rule.** After 2^26 retired conditional branches in user mode of one vCPU without one of
its exits, the engine stops that vCPU right after the branch that makes the count. It treats the
point as a proven loop: the clock jumps to its next event, as at an idle HLT, and the interrupt is
delivered at the next entry. With several vCPUs, the turn ends there when another vCPU can run.

**The count.** The engine opens the counter on its thread at the first run, pinned, and reads it
after every `KVM_RUN`. The difference goes to the vCPU that ran. An exit of a vCPU sets its count
to 0. Every snapshot and checkpoint is taken at an exit, so the count is in no snapshot and no
fingerprint.

**The overflow.** The watchdog's first kick of a stretch arms the counter's overflow 256 branches
before the tick (`HYDO_KVM_BRANCH_MARGIN`, a developer variable). The overflow's signal is the
watchdog's own signal, so `KVM_RUN` returns as at a kick. A stretch that passed the tick before the
kick could arm it ends the run as a SPIN, never silently. 2^26 branches take tens of
milliseconds of guest code, and the first kick comes after 5 ms of host time.

**The landing.** From the overflow's stop to the exact count, the engine single-steps the vCPU with
the trap flag (`KVM_GUESTDBG_SINGLESTEP`) and reads the counter after each step. The trap flag is
visible to the guest in three ways, and the landing handles each:

- `PUSHF` pushes the flag: after its step the engine clears the flag in the pushed word.
- `SYSCALL` copies RFLAGS into R11, and `POPF` could load the flag: the engine runs over them to a
  hardware breakpoint at the next instruction, without the trap flag.
- A fault of a stepped instruction pushes RFLAGS in its frame. Hardware breakpoints at the guest's
  handlers of #DE, #UD, #GP and #PF (read from its IDT) stop the vCPU at the handler's first
  instruction. The engine clears the flag in the frame, and runs to a breakpoint at the frame's
  return address.

`INT`, `INT3`, `UD2`, `IRET`, `SYSENTER` and `SYSRET` end the run as a SPIN: their exception or
return cannot be followed. A real exit during the landing ends the stretch, and the exit is handled
as any exit.

**The spin observer.** With the tick on, a kick whose count advanced since the previous kick
skips the observer: the tick ends that stretch. A look whose steps advanced the count proves
nothing. Without that, a cycle with branches would be resolved either by the observer or by the
tick, depending on which the host's timing reached first. A loop in the guest kernel, or one
without conditional branches, does not count, and the observer resolves it as before.

**Inert when off.** Without the key no counter is opened, no read is made, and the run loop's new
calls do nothing. The Redis release image (`f3a152d6…`, `kvm/release-redis`) gave the published
values with this tree on seven Intel hosts and one AMD host (run 43910568187).

## The proofs

- k3s-lease's `containers/hydo.yaml` with the key, on 2 vCPUs of a Xeon 6975P-C runner (run
  43917522895): the node was Ready at 3.1 s of guest time, the StatefulSet's 3 pods at 9.2 s, and a
  pod led on the Lease. `disk=none | run` gave `8c43fbd8700b2862` and OK three times, once with a
  margin of 1024 branches. Each boot had 32 to 63 ticks, each landed by about 1,500 steps (90 ms).
  Without the key the boot stops with `ERROR boot: SPIN`.
- An earlier run (43913419444) on five such hosts gave one fingerprint on every run with margins of
  256 and 3000 branches, up to 18,136 steps in one landing. A trap flag left in the guest would
  have made the margins differ.
- TigerBeetle 0.17.9's single replica on the Mac: five schedules, each twice from a fresh boot,
  one fingerprint each, verdict OK (`hydo/onboard/examples/tigerbeetle/RESULTS.md`).
- Nothing recorded moved: the recorded Mac values of `hvm/redis`, `hvm/ledger` and
  `hvm/ledger-spin` (16 schedules), and the published KVM values of the Redis release image on
  Intel and AMD runners.

## The work clock (Milestone 454)

The branch tick interrupts a loop. A program that measures its own speed needs something else:
its clock must move while it computes. Syncthing hashes 2 MiB between two reads of the clock
until 150 ms of its own time pass. Each read is an exit, and the engine's clock moved only 2.5 µs
per exit, so its start took about an hour.

`guest.work_clock: true` uses the same counter. At each exit the engine reads the counter and
moves the clock by 2 ns for each user-mode conditional branch the vCPU retired since its last
exit. A stretch that ends without an exit adds nothing: a resolved loop, a branch tick, and a
rewind jump the clock or replay the stretch. The count is read at the exit itself and at the end
of every stretch. The first version read it only after the run loop's `KVM_RUN`. Then the steps
of a spin observer's look, whose number the host's timing decides, went into the next exit's
count, and two runs of one schedule gave two fingerprints. Syncthing's image starts in 5 to 8 s
of host time on a Xeon 6975P-C, with one fingerprint per schedule on three hosts.

Without a counter the engine sees nothing of the guest's work between exits except the
watchdog's kick, which comes at a host time. A step that grows for clock reads in a row would
also speed up the clock of a program that polls it while it waits, so that was not built.

## The system-call clock (Milestone 498, tentative number, KVM)

**The problem.** A system call is no VM exit. A guest thread that loops through system calls
that neither block nor read the clock makes no exit. Then the guest's clock does not move, and
the timer interrupt does not come. When the thread waits for another thread of the same vCPU, it
waits forever: the guest kernel gives the other thread the CPU only at a timer tick. Erlang's
virtual machine does this. Its auxiliary thread `erts_aux_1` loops through `poll` and `read`
while it waits for the progress of the scheduler threads, and the schedulers wait on the run
queue for the vCPU. `hydo inspect stacks` of such a SPIN on KVM showed `erts_aux_1` running in
`erts_check_io` and `erts_sched_1` runnable in `scheduler_wait`. Erlang's busy waits are not the
cause: with `+sbwt none +sbwtdcpu none +sbwtdio none` one RabbitMQ node still ended as a SPIN,
and without the flags another build of it passed.

**The rule.** A hardware breakpoint at the guest kernel's system-call entry (the `LSTAR` MSR)
stops the vCPU at every `SYSCALL`. The stop is no exit of the guest: the engine counts it and
resumes the vCPU over the instruction with `RFLAGS.RF`, as the function contracts do. The count
starts at 0 at every VM exit. In a stretch without an exit, every system call whose count
reaches 64 is a clock event. It counts as one exit and moves the clock by 8 steps, as if each system call took an
eighth of an exit. The count starts again, and the interrupt rule runs as at any exit. The vCPU
stands at the kernel's entry with interrupts off, so a due timer interrupt waits for the kernel
to turn them on, through the interrupt window.

**Why it is deterministic.** The count is a function of the guest's execution alone. Every
system call stops at the breakpoint, and the count is 0 at every exit. Every snapshot and every
checkpoint of the rewind mode is taken at an exit, so the count is in no snapshot and no
fingerprint. Three cases needed care:

- KVM refuses the breakpoint while an exception waits to be delivered. A stretch that starts
  then counts nothing until its next exit. So a breakpoint that goes in at a later kick (a host
  time) never counts a part of a stretch.
- The full-state cycles of the spin observer prove a loop over a pass of free running. A pass
  that makes a counted system call is not resolved as a cycle, because the calls move the clock.
  The clock events end such a loop at points that the guest decides.
- The branch tick's landing steps with the trap flag over `SYSCALL`, and the function contracts
  use the same debug registers. The engine turns the clock off with either of them, with a line.
- A full-state look must not start where the vCPU has `RFLAGS.RF` set (Milestone 507, tentative
  number). On AMD hosts KVM resumes the guest's clock read, a `rep insl` whose count it has used
  up, at the same instruction with RF set. KVM emulates that instruction, and its emulation stops
  at the look's own breakpoint there without running it, whether RF is set or not. The vCPU then arrived in the
  same state again and again, and the look resolved a cycle of no length at a point that the
  kick's host time chose. One run of 62 of the Redis quickstart diverged this way. The look now
  gives up at such a kick, and at an arrival with RF set.

**What it costs and moves.** A run whose stretches all stay below 64 system calls runs as
before. A run with a longer stretch runs another way, so its values move: all 19 recorded KVM
values move with the clock. Every system call stops the vCPU, so a busy guest is slower. On
GitHub's runners one RabbitMQ node took 4.2 s instead of 3.1 s, and three nodes 41.7 s instead
of 29.7 s. The 38 runs of the recorded KVM list took 285 s to 385 s instead of 175 s to 234 s. The clock is the
default for an image built at the fingerprint epoch 10 (`hydo_image::EpochDefaults::
kvm_syscall_clock`). `HYDO_KVM_SYSCALL_CLOCK` turns it on (`64:8`, or another `k:steps`) or off (`0`)
for any image. The code is `hydo/crates/hydo-kvm/src/syscalls.rs`.

## The system-call clock on the Mac engine (Milestone 507, tentative number)

**The problem.** It is the problem of the KVM engine in the preceding section. Three RabbitMQ nodes ended `ERROR
boot: SPIN` on the Mac engine in Milestone 492, with `erts_aux_1` running in the system call
`read`, called from `erts_check_io`. One RabbitMQ node ends the same way.

**The breakpoint.** An arm64 `SVC` does not go through one entry address as `SYSCALL` does. It
goes through the kernel's vector for synchronous exceptions from user mode, at `VBAR_EL1` plus
`0x400`. Every page fault and every other synchronous exception from user mode goes there too.

- The engine reads `VBAR_EL1` at the first exit after the kernel sets it. It puts a hardware
  breakpoint at the vector, matched at EL1, in the breakpoint pair 1. The spin observer keeps the
  pair 0.
- The vector's instructions run with the guest's debug exceptions masked (`PSTATE.D`).
  Hypervisor.framework sends the stop to EL2, a higher level, so the stop comes anyway. The engine
  traps debug exceptions while the breakpoint is in.
- A stop whose `ESR_EL1` says `SVC` from AArch64 (class `0x15`) is a system call and counts. Other
  stops count nothing.
- arm64 has no flag that lets one instruction run past its breakpoint. Linux's EL0 vectors start
  with a branch (`b .Lskip_tramp_vectors_cleanup`), so the engine does the branch itself: it sets
  the PC to the branch's target. A stop costs one trip to the engine and no single step. A
  kernel whose vector starts with another instruction gets no clock, and the engine says so.

**The rule** is the KVM engine's. The count starts at 0 at every exit. Each 64 system calls of a
stretch without an exit make a clock event that moves the clock by 8 steps. At the event the vCPU
stays at the vector, and the stop when the vCPU goes on is the first call of the next stretch.

**Why it is deterministic.**

- The count is 0 at every exit, where every snapshot and every checkpoint is taken.
- The breakpoint is in the vCPU only while the guest runs. `MDSCR_EL1.MDE`, which the breakpoint
  needs, is left out of every save of the vCPU, as the function contracts' bit is.
- The spin observer does not look at a kick that came at the vector, because its own breakpoint
  would take the stop.
- A look whose passes make a system call proves nothing. Without this rule a loop with system
  calls could be resolved after as many passes as the kick's host time allowed.
- The function contracts use the same breakpoint pairs, so the engine turns the clock off with
  them.

**What it moves.** The default is on for an image built at the fingerprint epoch 10
(`hydo_image::EpochDefaults::hvm_syscall_clock`). `HVM_SYSCALL_CLOCK` turns it on (`64:8`) or off
(`0`) for any image. With it the recorded runs of the Mac quickstart's image move. The code is
`hydo/crates/hydo-hvm/src/syscalls.rs`.

**hvx does not need it.** hvx's clock counts the guest's retired branches with the PMU, so a
thread that loops through system calls moves the clock. One RabbitMQ node and three nodes pass
on hvx without a change (Milestone 507 in `docs/HISTORY.md`).

**The call of `el0_svc` (Milestone 572, tentative number, the fingerprint epoch 12).** The
vector takes every synchronous exception from user mode, and each stop there is a trip to the
engine. In an exploration of the Mac quickstart's Redis example, 1,022,000 of the 1,864,000 stops
were page faults and other exceptions that count nothing. In the voting app's exploration,
7,000,000 of 27,600,000 were. From the epoch 12 the breakpoint is at one instruction that only a
system call reaches: the call of `el0_svc` in the kernel's `el0t_64_sync_handler`.

- The engine reads both symbols from the kernel's `System.map` beside the kernel, as the loop
  clock reads `__switch_to`. It finds the call among the handler's instructions in guest RAM, at
  the first exit after the kernel sets `VBAR_EL1`. In the kernels of 0.16.0 the call is the
  handler's instruction number 70.
- The call is a `BL`, so the engine does it itself: it sets `x30` to the next instruction and the
  PC to `el0_svc`. A stop is still one trip.
- The rule does not change. An event leaves the vCPU at the call, a few instructions of the
  kernel's entry after the vector, with interrupts still masked.
- The loop clock (`loop=` and the loop search) chooses its addresses at every entry from user
  mode, so with it the breakpoint stays at the vector.
- A kernel without the symbols, or without the call, keeps the vector, and the engine's log says
  so.

The default is on for an image built at the fingerprint epoch 12
(`hydo_image::EpochDefaults::hvm_svc_call`). `HYDO_HVM_SVC_CALL` turns it on, or off with `0`, for
any image. With the variable set on the images of the epoch 11, the Redis example's 60 runs gave
the values of the vector. No exit and no interrupt comes between the vector and the call, so the
guest's state at each later exit was the same. The voting app's 57 runs all moved. An event leaves
the vCPU at another address, and a lock-step stop or a single step to an unmask instruction at
such an exit sees that. So the default waits for the epoch.

**The clock page (Milestone 574, tentative number, the fingerprint epoch 12).** With the guest
kernels of the epoch 12 the guest counts its system calls in a page of its memory. The `sys_k`-th
call since an exit is an HVC that makes the event. The engine puts no breakpoint into
the vCPU then. The call that makes the event counts as the first call of the next stretch, as the
breakpoint's second stop did. docs/design/mac-clock-page.md describes the page.

## The loop clock (Milestone 514, tentative number)

**The problem.** A thread that spins in user code makes no VM exit and no system call. When it
waits for another thread of the same vCPU, the system-call clock does not help either. The
guest's clock stands still, the timer tick never comes, and the guest kernel never gives the
other thread the CPU. The spin observer ends such a loop only when its passes store nothing or
the whole machine repeats. A loop that changes memory in every pass is neither, and the run ends
as a SPIN. On KVM, three boots ended this way:

- Pulsar: the thread `Log4j2-TF-1-AsyncLogger` of each ZooKeeper's Java virtual machine.
- RocketMQ: the broker's thread `TimerFlushService`, in compiled Java code.
- The example `rocketchat`: the thread `OplogWriter` of MongoDB, in
  `mongo::BasicLockableAdapter`.

In each case `hydo inspect stacks` showed other threads runnable and waiting for the vCPU.

**Why no counter.** A deterministic interrupt in such a loop needs a point that the guest alone
fixes. The watchdog's kick comes at a host time, so the point must follow from a count of the
guest's work since its last exit. Option 1 showed that only the Intel Xeon 6975P-C runners give
the KVM engine an exact counter. The section "The Mac" showed that the M2 Pro gives none. A look
that starts at the kick cannot count the passes before the kick. KVM's rewind mode can go back to
the last exit, but it still needs a counter to stop at one fixed pass many millions of passes on.

**The rule: a count at a known address.** The count can start at the last exit when the engine
knows the loop's address before the stretch starts. The schedule's host token
`loop=<hex>[,<hex>...]` names up to 32 addresses of user code. From the start of the
conversation, a hardware breakpoint at such an address stops the vCPU at every arrival there. The
stop is no exit. The count starts at 0 at every exit. Each arrival whose count reaches 64 moves
the clock by 8 steps and starts the count again, as the system-call clock does with its calls.
The vCPU is in user mode with interrupts on, so a due timer interrupt is taken at once.

- The KVM engine goes on over the instruction with `RFLAGS.RF`
  (`hydo/crates/hydo-kvm/src/loops.rs`).
- The Mac engine matches its breakpoints at EL0 and steps over the instruction: the breakpoint
  off, one software step, and the breakpoint on again (`hydo/crates/hydo-hvm/src/loops.rs`).

The count is a function of the guest's execution alone, and the addresses are a part of the
schedule. So a schedule with `loop=` gives one fingerprint in every run.

**Each process its own addresses.** Each Java virtual machine compiles its own copy of a
spinning method at its own address. The engines have few breakpoints: KVM has four debug
registers, and the system-call clock takes one. So at most two addresses are in at a time.

- The KVM engine puts in the first two, in the order of their addresses, that the current page
  tables map as code of user mode (present, user, not no-execute). Another process's loop can be
  at an address that this process maps as data, so a mapped address alone is not enough
  (Milestone 517, tentative number).
- It chooses again at every exit and at every system call. A process that `exec` replaced makes
  system calls before it spins.
- It also chooses at a breakpoint on the guest kernel's `__switch_to`, read from the `System.map`
  beside the kernel. There the incoming process's page tables are loaded already.
- The Mac engine puts in every address when two or fewer are given. With more, it chooses the
  same way (Milestone 517): code that EL0 may run (`UXN` clear) in the tables of `TTBR0_EL1`.
  - It chooses at every exit from EL0 and at every stop at the kernel's vector for exceptions
    from EL0. At a fault of an instruction fetch there, the page of `FAR_EL1` counts too: the
    kernel maps it before the process goes on.
  - It also chooses at the context switch. arm64 has no flag that lets an instruction run past
    its breakpoint. So the breakpoint is on the call of `cpu_switch_to` in `__switch_to`, both
    from the `System.map`, and the engine does the branch itself. `switch_mm` comes before that
    call, so `TTBR0_EL1` holds the incoming process's tables. The breakpoint takes the pair 4.
- The order of the addresses in `loop=` changes nothing: each engine keeps them in the order of
  their addresses.

Each choice is a function of the guest's state at that point, so it is the same in every run of
the schedule.

**Room for three loops of one process (Milestone 557, tentative number).** Bug campaign AA ran
Kestra 2.1.2 on KVM with 4 vCPUs and turns. Kestra is a Java program. One schedule spun at three
loops in its one Java virtual machine: two in compiled Java code (`0x7fffdc443108` and `0x7fffdc967f08`)
and one at `0x7ffff6e561cb`. The host added them one round at a time. The run with all three in
`loop=` still ended as a SPIN at `0x7ffff6e561cb`, twice with the fingerprint `9866a8dd9056455f`:

```text
ERROR check: SPIN (guest loops without exits; run invalid; a loop at 0x7ffff6e561cb, which loop= resolves)
```

The system-call clock took one debug register and the context switch one. So the KVM engine put
in the first two addresses that the process mapped, and it never counted the third. With 4
vCPUs, three threads of the process spun at once, so all three loops were needed.

- With the room on, a process that maps more addresses than fit beside the context switch's
  breakpoint gets that register too: three with the system-call clock, four without it.
- The engine then chooses again at the vCPU's next exit or system call. Until then, a process that
  the kernel switches to counts at the outgoing process's addresses. A loop of that process ends
  as a SPIN only when it starts before its first system call or exit.
- A process with one or two addresses keeps the context switch's breakpoint, so its runs do not
  change.
- A SPIN at an address of `loop=` that the registers did not hold says so in the engine's log.

The room changes how a run with such a process goes on, so it is the default for an image of the
fingerprint epoch 12 (`hydo_image::EpochDefaults::kvm_loop_room`). `HYDO_KVM_LOOP_ROOM=1` turns it
on for any image, and `0` turns it off. The Mac engine has more breakpoint pairs and is not
changed.

**Where the address comes from.** When an engine is about to end a run as a SPIN with the vCPU in
user mode, it single-steps the vCPU, up to 200,000 steps. It takes the loop's outermost frame. That
is the highest stack pointer at which an address was reached at least four times. A function that
the loop calls runs at a lower stack pointer and may loop in itself. In the outermost frame the
engine picks the smallest address that was reached about as often as the frame's most frequent
one (`hydo_engine_proto::loop_clock::canonical`). The SPIN's words then name it:

```text
SPIN (guest loops without exits; run invalid; a loop at 0x4010b8, which loop= resolves)
```

The host runs the schedule again with the address added to `loop=`
(`hydo_control::agent::loop_again`), for `hydo run` and for a worker's boot. A worker pool keeps
the addresses that its boots needed, and its next workers boot with them. The steps change the
guest, but that run is not reported.

**One run finds every loop (Milestone 517, tentative number).** Where the host runs a SPIN at a
loop again, the engines search on in the same run. At a SPIN at a loop of user code, the engine
adds the address to its loop clock, which counts there from that point on, and the run goes on.
The next SPIN names the next loop, and so on.

- The run is invalid: the loop clock counted at the new address from a point that the host's
  timing chose. Its verdict names every loop it found, for example `ERROR boot: SPIN (guest loops
  without exits; run invalid; loops at 0x210254 0x410254 0x610254, which loop= resolves)`
  (`hydo_engine_proto::loop_clock::found_verdict`).
- The host runs the schedule again once, with every address in `loop=`. A loop that only the
  run again reaches makes one more round.
- Since Milestone 524 (tentative number) a search run that found a loop ends at the end of the
  phase in which it found it. A loop of the boot ends it at S1, else it ends at the end of the
  workload. The rest of the run cannot make it valid. A loop of a later phase makes one more
  round. The
  engine's log says `the search run ends here` with the addresses.
- A SPIN at an address that the loop clock has already ends the run as before.
- After the first loop the search run is not the run again. The loop clock counts there from the
  SPIN on, where the run again counts from the start. A process that starts after that point
  can get other addresses in the run again. Its memory layout follows the guest kernel's random
  numbers, which the timing changes. Such a process's loop needs another search run, and its old address stays in `loop=`
  unused. Pulsar's boot on KVM needed four search runs so.
- From the epoch 10 the guest kernels boot with `norandmaps` (`EpochDefaults::norandmaps`), so the
  layout no longer follows the random numbers. Pulsar's eight Java virtual machines then spin at
  one address, and one search run names it.
- Milestone 517 turned the search on where the host runs a SPIN at a loop again:
  `HYDO_LOOP_CLOCK`, else the image's fingerprint epoch. Since Milestone 546 (tentative number)
  only `HYDO_LOOP_CLOCK=search` turns it on ("One loop per round" below).
- A worker's next run from S1 counts at its own `loop=` only (`loop_restart`). The addresses that
  an earlier run's search added go out, and so do the breakpoints of the clocks it made.

**One loop per round (Milestone 546, tentative number).** The rest of a search run after its
first loop follows the host's timing, so the further loops that it names can differ from run to
run. One host gave two values for one Pulsar schedule at the epoch 10: one search run named one
loop, and another named a second loop as well. The run again with both loops counted at the second
address too, and its guest took another path. No run again with the first loop alone ever spun
at the second address. So the second loop came only from the part of the search run that the
host's timing chose.

So the engines no longer search on by default. A run ends at its first SPIN at a loop of user
code, as before Milestone 517, and its verdict names that one loop. The host runs the schedule
again from the start with the loop added to `loop=`. A run again that spins at a further loop
makes one more round. Each round is a function of its schedule up to its SPIN. So a schedule
ends with the same loops, and the same values, in every run on a host.

- `hydo_engine_proto::loop_clock::search` decides for both engines. The image's epoch turns on
  only the host's runs again. `HYDO_LOOP_CLOCK=search` turns the search on for a quick look at
  a guest's loops. With it, the loops after the first can depend on the host's timing.
- A run without a SPIN at a loop is the same with the search on or off: the search sets no
  breakpoint before its first loop. A schedule whose search named exactly one loop gets the same
  `loop=`, and so the same value.
- A guest with several loops pays one round per loop, each up to its SPIN. The Mac's example
  `ledger-loop` spins at three loops in three processes, so its first command makes three
  rounds before the run again, where it made one. KVM's `ledger-loop`, Pulsar, and the example
  `rocketchat` spin at one loop each and pay nothing more.

**A worker's run that spins after S1.** The loop clock counts from the start of a conversation,
so a loop that a worker's run finds after S1 cannot join that worker's conversation. Since
Milestone 524 (tentative number) the pool keeps the loops that any of its runs found
(`AgentEngine::boot_loops`), and a worker runs every schedule on a boot that counts at them
(`AgentWorker::run_with`):

- A run that spins at a loop that the worker's boot lacks adds the loop to the pool's. The worker
  boots again with the pool's loops and runs the schedule again from S1.
- A worker whose boot lacks some of the pool's loops boots again before its next schedule
  (`catch_up`). So each worker pays one boot per new loop, not a search and a fresh boot per
  schedule.
- The schedule that the worker ran is the given one with the boot's loops in `loop=`
  (`Worker::ran_as`). The explorer reports that schedule, in `events.jsonl` and in a failure's
  record. `hydo run` of it counts at the same addresses from the start, so it gives the
  explorer's value.
- A schedule whose own `loop=` is not the boot's runs from a fresh boot, as `hydo run` of it does
  (`fresh_run`, Milestone 517). Its result is reported with the schedule it ran.
- A run of the state search or of a shrink that spins at a new loop goes the same way, as a
  plain run from S1. The snapshots of such a run go. Their states come from a run without the
  loop clock at that loop.

Milestone 517 ran such a run from a fresh boot and reported the given schedule. A schedule that
passes a loop without a SPIN gives another value with the loop in `loop=` than without it. So the
pool's loops can join the worker's runs only because the reported schedule names them.

**A failure's run again (Milestone 536, tentative number).** The explorer runs a failure again
to show that it repeats, and compares the fingerprint and the `ctl` value, the hash of the
control transcripts. Two more rules make the run again repeat the first run:

- A worker's run records the schedule that it ran, with the boot's loops, in its control
  transcript (`AgentWorker::as_run`). Before, the transcript named the given schedule, and the
  run again of the reported schedule named it with `loop=`. The fingerprints were the same and
  the `ctl` values were not, so no such failure counted as repeated.
- The run again runs the reported schedule as given (`Worker::run_exact`). A first run before
  the pool knew a loop ran without the loop clock, and its schedule has no `loop=`. On a worker
  whose boot counts at loops, its run again runs from a fresh boot without them, as `hydo run`
  of it does. Before, it ran on the worker's boot and counted at the loops.

**Why it is deterministic.**

- A stretch that starts while KVM refuses the breakpoints counts nothing until its next exit.
- The spin observer's steps keep the breakpoints out. A look gives up before it would step an
  instruction at one of the addresses.
- A full-state look gives up at a kick at one of the addresses. A look whose passes arrive at an
  address proves nothing, because the arrivals move the clock.
- The function contracts and the branch tick use the debug registers. The engine turns the loop
  clock off with them.
- On the Mac a step over an instruction that a kick interrupts goes on when the guest does.

**Where it is not the same on every host.** The SPIN itself is decided after 10 s of the guest's
own running without an exit. A stretch that ends by itself but runs longer than that on a slow
host ends as a SPIN there, and the engine names its loop. Then two hosts run the schedule with
different `loop=`, and their values differ. The printed schedule with `loop=` gives the same value
on every host. Raising `HYDO_KVM_SPIN_SECS` avoids such a SPIN on a slow host.

**The host's own time (Milestone 536, tentative number).** The KVM engine measures a stretch from
its last exit. Before Milestone 536 the measure also held the host's work at a stop, such as a
snapshot's file, and the time between two runs of a worker. So the first kick of the next stretch
could end a run as a SPIN after 5 ms of the guest's own running. A worker's run from S1 and a run
that took snapshots met it, and a fresh boot's run did not. The engine now leaves the host's time
out of the stretch, and a restore starts a new stretch with the clocks' counts at 0
(`Vmm::host_time`). The Mac engine counts kicks, not host time, and needed no change.

Since Milestone 524 (tentative number) every printed schedule carries its `loop=`. `hydo run`
prints the schedule of its run again, and records it in `result.json`, so `hydo repro` of the run
folder counts at the same addresses on another host. The explorer reports the schedule that each
worker ran. What stays host-dependent is the SPIN limit. A stretch that ends by itself can take
longer than the limit on one host only. Then two hosts that run a schedule without `loop=` name
different loops and give different values. Since Milestone 546 (tentative number) the search adds
no such difference on one host. Pulsar's KVM values also differ
between AMD and Intel hosts with the same `loop=` (Milestone 517).

**When it applies.** The host's runs again with `loop=` are the default for an image of the
fingerprint epoch 10 (`hydo_image::EpochDefaults::loop_clock`). `HYDO_LOOP_CLOCK=1` turns them on
for older images. A run that ended without a SPIN never gets `loop=`, so its values do not move.
hvx refuses `loop=`: its clock counts the guest's branches, so a loop in user code moves it.

**What it costs.** Each loop costs the time to its SPIN, about 10 s to 30 s of host time. With
the search (Milestone 517) all of them came in one run, and then the run again from the start.
Since Milestone 546 (tentative number) each loop is one round, a run from the start up to its
SPIN. Since
Milestone 524 (tentative number) a search run ends at the end of the phase in which it found its
loops. So a loop of the boot costs a boot, not a whole run. An arrival costs a stop of the vCPU.

| Case | Before Milestone 524 | After | Fingerprint |
|---|---|---|---|
| Pulsar on KVM, `norandmaps`, Intel Xeon 6975P-C | 2,482 s | 1,625 s | `1fde906248d7f10d` both |
| Pulsar on KVM, the epoch 9's layout, the same host | more than 6,000 s (stopped) | 3,404 s | `f0c128e8c2aad51f` after |
| `ledger-loop` exploration of 6 seeds on KVM | 81 s, 94 s | 33 s, 41 s | the same per run |
| `ledger-loop` exploration of 4 seeds on the Mac | 329 s (Milestone 517) | 92 s | the same per run |

The `ledger-loop` example's runs, with about 320,000 arrivals each, took 2 s to 7 s on KVM and
1 s to 4 s on the Mac. Its `hydo run` with the search took the same time before and after: 31 s
to 34 s on KVM, and 82 s on the Mac. Its loops come in the workload, and its checks are short.

## Limits of the branch tick

- Intel only. AMD's count is exact only with a setting that needs root (rr's `SpecLockMap` note),
  and no AMD runner had a counter to measure.
- Only user mode is counted. An exit-free loop in the guest kernel stays the observer's.
- A fault of a stepped instruction other than the four vectors leaves the trap flag in its frame.
- Function contracts (Milestone 255) and the tick both need the debug registers; the engine
  refuses the two together.
- Only the Xeon 6975P-C was measured. Skylake to Comet Lake use another event (`0x01c4`), not
  measured.
- The Mac engine has no answer for a loop whose memory changes in every pass. The emulated guest
  PMU of an M3 or later is the one route left, and it was not measured.

docs/OPEN-ITEMS.md open items 13, 119 and 138 hold what is left.
