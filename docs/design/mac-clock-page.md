# The clock page and the console's strings on the Mac engine (design)

Status: built in Milestone 574 (tentative number). It is on for an image built at the fingerprint
epoch 12 (`hydo_image::EpochDefaults::hvm_clock_page`). `HYDO_HVM_CLOCK_PAGE=0` turns it off, and
`HYDO_HVM_CONSOLE_STRINGS=0` keeps the console on the UART's registers. The engine's code is
`hydo/crates/hydo-hvm/src/clockpage.rs`, and the guest kernel's patch is
`hv/hvm/explore/apply-clockpage.py`. It is the arm64 counterpart of the KVM engine's clock page and
console strings (`docs/design/kvm-engine.md`, Milestones 564 and 569).

## The problem

The Mac engine's clock counts VM exits. A VM exit is a trip from the guest to the engine and
back. A single step measures one trip at about 1.2 µs on this M2 Pro (Milestone 572). Three kinds
of trip remained after Milestone 572's cuts:

- A read of the guest's counter. The guest kernel reads only `CNTPCT_EL0`, which
  Hypervisor.framework traps, and the vDSO's counter is off, so each `clock_gettime` of a program
  is a system call and a trapped read (`hv/hvm/linux/apply-cntpct.py`).
- A stop of the system-call clock at the kernel's call of `el0_svc` (Milestone 572,
  `docs/design/exit-free-loops.md`).
- The console. The guest's 16550 UART is memory-mapped I/O, so each access of one of its
  registers is an exit. Typed input costs a read of the receive register and a read of the status
  register for each byte.

In Milestone 572's explorations, the reads and the stops were about 40 million trips in the voting
app's exploration and 1.07 million in Redis's. That is about 26 % and 11 % of their engine time.
The typed input made 844,000 of Redis's 1,201,000 console exits.

## The protocol

A kernel of the epoch 12 calls the HVC function `0xC6000021` at an early initcall, with the
physical address of one page of its own memory in `x1`. The engine answers with its version:

- 3: the clock page and the console's strings, the default;
- 2: the clock page alone (`HYDO_HVM_CONSOLE_STRINGS=0`);
- 0: no page. The kernel then reads the counter and uses the UART as before.

The engine offers the page only where its reads give exactly the values of trapped reads. It does
not offer it with the seeded clock reads (`guest.clock_jitter`), the loop clock (`loop=`), the loop
search, or the spin observer's rewind mode. The Mac engine has one vCPU, so nothing else runs
while the guest reads the page.

The page holds six 64-bit fields, then the console's two areas:

| offset | field | written by | meaning |
|---|---|---|---|
| 0 | `now` | the engine | the clock after the last exit, in counter ticks |
| 8 | `room` | the engine | the reads that may stay in memory before the next must be an exit |
| 16 | `reads` | the guest | the reads in memory since the last exit |
| 24 | `sys` | the guest | the system calls since the last exit or read |
| 32 | `step` | the engine | the ticks of one exit |
| 40 | `sys_k` | the engine | the k of the system-call clock |
| 64 | `cons` | the guest | 3,776 bytes of console output |
| 3840 | `rx` | the engine | 256 bytes of typed input |

## A read of the clock

The kernel's one reader of the counter, `arch_counter_get_cntpct`, serves the clocksource,
`sched_clock`, `get_cycles`, and user space's trapped reads of `CNTVCT_EL0`. With the page it adds
one to `reads`. While the count is at most `room`, it returns `now + reads × step` and sets `sys`
to 0. Else it reads `CNTPCT_EL0`, which is a trapped read and an exit.

At every real exit the engine first adds `reads` to its exit count and to its clock, one step each,
and sets `reads` and `sys` to 0. Then it counts the exit itself. So the n-th read since an exit
gives the value that the trapped read gives when every read is an exit. The exit count after each
read is that one's too.

## The room

A read in memory stands for an exit that the engine does not see. So it must be an exit where
nothing would have happened at the run loop's top. Before the vCPU runs after an exit, the engine
writes `now` and a room that ends before each of these:

- the timer's deadline with its tick-jitter delay, and a device's completion
  (`Vmm::next_event`);
- the hang limit of a held disk request (`hang=`);
- the next forced preemption point (`pct=`), by exit count;
- the phase's exit budget.

The first read that would reach one of them is a trapped read. So the timer's interrupt comes at
the same exit and the same instruction. The room is 0 in three cases:

- an interrupt is pending;
- the engine single-steps the guest to an unmask instruction;
- the page is registered, but this engine does not serve it.

Without any of them the room is 65,536 reads.

The lock-step protocol's stops are no such event. The explorer's schedules stop every 64 exits
(`rb=64`), and each stop is a trip to the host. A cadence stop and a send that becomes due come at
the first real exit at or after their exit count, as on KVM. So a stop and typed input come at
another exit than before, and the values of the epoch 12 move.

The spin observer can resolve a loop without exits and move the clock to the next event. The
engine adds the page's reads to its count first, because they came before the loop.

## The system-call clock

`el0_svc` adds one to `sys` before anything else, with interrupts still masked. At the `sys_k`-th
call it makes the HVC `0xC6000022`, an exit that moves the clock by the system-call clock's steps:
8 steps for every 64 calls. This is the event that the breakpoint at the call of `el0_svc` made
before. With the page the engine puts no breakpoint into the vCPU.

After the event the engine sets `sys` to 1. The breakpoint's stop came again when the vCPU went on
at the call, so the call that made the event counted as the first call of the next stretch. The
count keeps that rule.

## The console's strings

From the version 3 the 8250 driver of the guest kernel moves the console's bytes through the page:

- The kernel's log (`serial8250_console_write`) and a write to the tty (`serial8250_tx_chars`)
  copy the bytes to `cons`. The HVC `0xC6000023` with the count `n` hands them over, and the
  engine appends them to the console as `n` writes of the transmit register would. The log gets a
  `\r` before each `\n`, as the driver writes a line.
- `__start_tx` writes the pending bytes at once, without the transmitter's interrupt.
- At the UART's interrupt, the HVC `0xC6000024` moves up to 256 bytes from the engine's receive
  queue into `rx` and gives their count. The bytes leave the queue in the order the receive
  register's reads took them.

The UART's registers stay. The driver reads the interrupt-identification register at each
interrupt, and the early console and the first lines of the real console write the transmit
register before the page's registration.

## What a guest sees

The clock's values at every read are the values of reads that exit. The console and the agent get
the same bytes in the same order. What changes are the exits:

- A read in memory is no exit, so the guest runs on without a trip to the engine. Its effects on
  the exit count and the clock are the same.
- A string or a batch of typed input is one exit instead of one or more for each byte. The clock
  counts exits, so it moves less while the guest writes or reads its console.
- The kernel is another build, so the guest's RAM differs.

So every Mac value of the epoch 12 moves. An image of the epoch 11 or before boots a kernel
without the patch, which never calls the HVC, so every one of its values stays. The page's address
and version are in the machine's state, so a snapshot keeps them. The fingerprints mix them only
when they are set.

## Why the reads stay exact

- Nothing comes between a read's loads and its stores. An interrupt comes only at an exit, and a
  read in memory makes none. A kick of the watchdog changes nothing in the guest, and the engine
  writes the page only after a real exit or a jump of the clock.
- The engine single-steps the guest only with the room at 0, so a step never stops a read in the
  middle.
- A loop that polls the clock makes an exit at most `room` reads later, so it never spins without
  exits. At a kick, the engine compares the page's `reads` and `sys` with their values at the
  last kick. When they moved, the guest runs on without a look of the spin observer
  (`Vmm::pv_moved`).
