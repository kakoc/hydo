//! The machine around one vCPU: guest RAM, the devices (the 8259 PIC, the 16550, hydo's clock
//! and timer, the Mac engine's virtio-mmio disk and network), the exit clock, the interrupt
//! delivery rule, tick jitter and forced preemption points, snapshots and fingerprints, and the
//! run loop. It is generic over the vCPU ([`Cpu`], [`Hypervisor`]): KVM's on Linux, a scripted
//! one in the tests. The structure follows hydo-hvm's `vmm` (the Mac engine), function for
//! function where the two machines agree.
//!
//! # The clock
//!
//! The guest's clock is `Mach::vtime` in nanoseconds; it advances by the step (HYDO_KVM_STEP,
//! default 2500 ns) at every VM exit that reaches the engine and at nothing else. The guest
//! kernel reads it on HYDO_PORT_CLOCK, an exit itself, so a guest that polls the clock sees it
//! move. Exits KVM handles in the kernel (EPT faults, host interrupts, PAUSE loops) are not
//! counted: they do not depend on the guest alone. A kick from the host (the spin watchdog) is
//! not counted either.
//!
//! # The clock page (Milestone 564, tentative number)
//!
//! A guest kernel of the fingerprint epoch 12 reads the clock from a page of its own memory
//! instead of the port, when the engine offers the page ([`VmOpts::clock_page`]: one vCPU, no
//! clock jitter, no work clock, no branch tick). The engine counts each such read as an exit the
//! guest did not need to make: at its next real exit it adds the reads to the exit count and the
//! clock (one step each), so the n-th read since an exit gives the value the port would give if
//! every read were an exit. At every exit the engine writes the clock and the room: how many
//! reads may stay in memory before the next one must be an exit, so that the timer's interrupt,
//! a device's completion and a preemption point of the schedule come at the read where they came
//! when every read was an exit. The guest also counts its system calls there; the system-call
//! clock's event is then an OUT of the guest's ([`crate::layout::PORT_SYSCLOCK`]) instead of a
//! breakpoint's stop. The page's values are written only at exits and depend on the guest's
//! state alone.
//!
//! # The console's strings (Milestone 569, tentative number)
//!
//! Where the engine offers the clock page, it also offers the console's strings
//! ([`VmOpts::console_strings`]; the interface version 3). The guest's 8250 driver then copies
//! a whole string (a line of the kernel's log, a write of the agent to its tty) to the rest of
//! the clock page and writes the count to [`crate::layout::PORT_CONS`]: one exit, where the
//! 16550 took one exit for each byte and more for its status and interrupt registers. The
//! engine appends the bytes to the console at that exit, in the order the guest wrote them. An
//! IN of the same port takes up to [`crate::layout::PV_RX_LEN`] bytes of the host's typed input
//! into the page in one exit, where each byte took a read of the receive and status registers.
//!
//! # The interrupt delivery rule
//!
//! Interrupts are decided only at exits, from the devices' levels at that exit: when the PIC has
//! a vector and the vCPU can take it now (KVM's `ready_for_interrupt_injection`: IF set, no STI
//! or MOV SS shadow, nothing being injected), the engine acknowledges it and injects it, and the
//! guest takes it before its next instruction; when it cannot, the engine asks for an
//! interrupt-window exit, which the CPU takes at the first instruction boundary where the guest
//! can (an architectural VM exit, as exact as any other), and decides again there. Every exit
//! that leaves an instruction to finish (I/O, MMIO, MSR) is finished first ([`Cpu::complete`]),
//! so the decision always sees the state after the instruction; a SNAP and its RESUME see the same
//! state as the run that went on (the removed KVM monitor learnt this: a snapshot taken between
//! the two halves of an I/O instruction re-ran it after the restore).
//!
//! # Idle
//!
//! KVM has no in-kernel interrupt controller here, so a HLT comes to the engine: with an
//! interrupt pending, the loop injects it; else the clock jumps to the next event the guest can
//! wait for (the timer's deadline, a device's completion) as on the Mac; with nothing armed the
//! run stops (`STOP_IDLE`); a HLT with interrupts off is a halted machine (`STOP_HALT`).
//!
//! # Exit-free loops
//!
//! A guest that computes without a VM exit cannot be preempted at a deterministic instruction:
//! interrupts arrive only at exits. The watchdog kicks the vCPU after HYDO_KVM_SPIN_MS of host
//! time without an exit, and the spin observer ([`crate::spin`], [`Vmm::observe`]) single-steps
//! it: a proven exact cycle (a spin on a flag another task must set) is treated as an idle HLT at
//! the cycle's canonical state. Kicks and steps are not exits. A guest still without an exit after
//! HYDO_KVM_SPIN_SECS of its own running ends the run as a SPIN (invalid); the observer's looks do
//! not count, and [`SPIN_WALL`] times that in host time ends it too. A full-state look gets at
//! most the time the guest has run freely in the stretch (Milestone 265: before, its 2 s looks
//! made a 4 GiB guest's memory setup, about 1 s of running, last more than 10 s on GitHub's
//! runners).
//!
//! # The rewind mode (counter loops, Milestone 161)
//!
//! A proven counter loop (`while (flag) n++`: [`crate::spin::counter_loop`]) cannot be resolved
//! where the kick found it, since how far it had counted depends on the kick's host time. Without
//! the rewind mode the run ends at once as a SPIN, and the host runs the schedule again with
//! `spin=rewind` (hydo-control, as for the Mac engine). In the rewind mode ([`Rewind`]) the
//! engine keeps a checkpoint at a loop top: the vCPU (and the `kvm_run` outputs the interrupt
//! rule reads), the machine state, the devices (the copy-on-write disk is a cheap copy), tick
//! jitter, preemption points and the receive queue, and guest RAM as a second mapping kept equal
//! to RAM at the checkpoint (the pages written since are KVM's dirty-page log plus the pages the
//! devices wrote). It is taken at the start of every `run_until`, at the loop top after every
//! stop of the lock-step protocol (the host may have typed input there), after every rewind, and
//! every [`CK_EVERY`] exits. A proven counter loop then rewinds: the written pages back from the
//! copy, the vCPU into a fresh VM, and the run goes on from the checkpoint with the stop hook not
//! called up to the exit count where the loop was found (the host saw those exits already: the
//! guest makes them again, exactly as before), then with a hardware breakpoint at the loop's
//! canonical instruction. At its first arrival there with interrupts enabled the clock jumps to
//! the next event, as at an idle HLT, and the interrupt is delivered. The delivery point is fixed
//! by the guest alone; the host's timing decides only how much is replayed. A run without a
//! counter loop gives the same fingerprint with the mode on or off.
//!
//! # Several vCPUs (docs/design/kvm-vcpus.md)
//!
//! With `VmOpts::vcpus` above 1 the VM has that many vCPUs, run one at a time from this thread
//! in turns ([`crate::smp`]): the running vCPU is `cur`, every counted exit of it advances the
//! one clock and counts against its turn, and the turn ends after `q` exits, at a HLT, at an OUT
//! to HYDO_PORT_RELAX (the SMP guest kernel's `cpu_relax()`), or at a spin the observer proves
//! while another vCPU can run. Each vCPU has a local APIC in x2APIC mode that the engine emulates
//! ([`crate::apic`]: its MSR accesses come here), the 8259 PIC reaches vCPU 0 only (its LINT0 in
//! ExtINT mode), and the interrupt rule above runs for the vCPU about to run. INIT and STARTUP
//! IPIs start the other vCPUs in real mode. With one vCPU none of this runs: the machine, its
//! snapshots and its fingerprints are the ones of before.

use crate::cpu::{Cpu, CpuState, Exit, Hypervisor, Reply};
use crate::fnv::{fnv, fnv_u64, mix64, OFFSET};
use crate::layout::*;
use crate::machine::{Mach, Tjit};
use crate::mem::{Mem, RamBase, RamImage, PAGE};
use crate::msr;
use crate::pic::Pic;
use crate::smp::{Run, Smp};
use crate::uart;
use crate::{fatal, Diag};
use hydo_hvm::machine::{Pct, PctLog, Where};
use hydo_hvm::virtio::{self, Ram, VStats, Virtio};
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The run loop's settings.
#[derive(Clone, Debug)]
pub struct VmOpts {
    pub ram_size: u64,
    pub step: u64,
    pub spin_secs: f64,
    /// host seconds without an exit before the spin observer looks (HYDO_KVM_SPIN_MS)
    pub spin_look: f64,
    pub trace: Option<String>,
    pub trace_unknown: bool,
    /// HYDO_KVM_GAPS: log exit-free stretches at least this many host seconds long
    /// ([`crate::gaps`]; None: off)
    pub gaps: Option<f64>,
    /// HYDO_KVM_SPIN_STATE: the spin observer's full-state cycles ([`Vmm::observe_state`])
    pub spin_state: bool,
    /// The fingerprint keeps KVM's leftover event fields ([`CpuState::without_stale_events`]):
    /// only for an image built before fingerprint epoch 2 (Milestone 204).
    pub stale_events: bool,
    /// The fingerprint keeps DR6's host bits ([`CpuState::without_host_dr6`]): only for an image
    /// built before fingerprint epoch 3 (Milestone 252).
    pub host_dr6: bool,
    /// The fingerprint hashes RAM by a tree of page hashes (`hydo_hvm::ramtree`): the pages not
    /// written since the base by their known hashes, the others on several threads. An image
    /// built at the fingerprint epoch 4 or later (Milestone 294).
    pub ram_tree: bool,
    /// The portable fingerprint ([`crate::portable`], Milestone 457, tentative number): the same
    /// value on AMD and Intel hosts. `HYDO_KVM_PORTABLE_FP` when it is set, else the image's epoch:
    /// on from epoch 9 (Milestone 474, tentative number), the host's form before.
    pub portable_fp: bool,
    /// The portable fingerprint reads stale FXSAVE images' x87 pointers as zeros
    /// ([`crate::portable::Rules::stale`], Milestone 538, tentative number): an image built at the
    /// fingerprint epoch 10 or later.
    pub stale_fxsave: bool,
    pub cmdline: String,
    pub virtio: virtio::Config,
    /// the vCPUs (1: the machine of every recorded value; more: [`crate::smp`])
    pub vcpus: usize,
    /// `guest.branch_tick` (Milestone 274, [`crate::branches`]): the tick's period in the guest's
    /// user-mode conditional branches; None: off, as every recorded value was taken
    pub branch_tick: Option<u64>,
    /// branches before the tick where its overflow is set (`HYDO_KVM_BRANCH_MARGIN`; the default
    /// [`crate::branches::MARGIN`]): the steps cover the rest, so a run gives its fingerprint
    /// with any margin above the overflow's skid
    pub branch_margin: u64,
    /// `HYDO_KVM_CRAWL_SECS` ([`crate::crawl`]; 0: off)
    pub crawl_secs: f64,
    /// `guest.clock_jitter` (Milestone 454): each read of the clock port first moves the clock by
    /// a seeded amount of 0 to [`JITTER_MASK`] ns, a function of the clock and the vCPU
    /// ([`jitter`]); false: off, as every recorded value was taken
    pub clock_jitter: bool,
    /// `guest.work_clock` (Milestone 454): at each exit the clock also moves by this many ns per
    /// user-mode conditional branch the vCPU retired since its last exit, counted by the branch
    /// tick's counter; None: off, as every recorded value was taken
    pub work_clock: Option<u64>,
    /// `HYDO_KVM_PHASES` (Milestone 472, tentative number): where the engine's host time goes
    /// ([`crate::phases`]); false: the engine keeps no clock of its own work
    pub phases: bool,
    /// The system-call clock ([`crate::syscalls`], Milestone 498, tentative number): the system
    /// calls of a stretch without an exit that make one clock event; None: off, as every
    /// recorded value was taken
    pub syscall_clock: Option<(u64, u64)>,
    /// The loop clock ([`crate::loops`], Milestone 514, tentative number): the addresses of the
    /// schedule's `loop=`, and the arrivals per event and the steps per event; empty: off, as
    /// every recorded value was taken
    pub loops: Vec<u64>,
    pub loop_clock: (u64, u64),
    /// The guest kernel's context switch (`__switch_to`, from its `System.map`): with the loop
    /// clock on, a breakpoint there chooses the addresses of `loop=` that the incoming process
    /// maps ([`crate::loops`]); None: the first addresses mapped at each exit only
    pub loop_hook: Option<u64>,
    /// KVM's guest debugging stays on between the engine's breakpoints ([`Cpu::keep_debug_on`],
    /// Milestone 515, tentative number); false: off between them, as every recorded value was
    /// taken
    pub guest_debug: bool,
    /// Milestone 517 (tentative number): the loop search ([`crate::loops`], "One run finds every
    /// loop"): a SPIN at a loop of user code does not end the run; the loop clock counts at the
    /// loop from there on, and the run goes on to the next. Off: a SPIN at a loop ends the run,
    /// as in Milestone 514.
    pub loop_search: bool,
    /// Milestone 557 (tentative number): the loop clock's room ([`Vmm::lc_choose`]): a process
    /// that maps more addresses of `loop=` than fit beside the context switch's breakpoint gets
    /// that debug register too. Off: the first [`crate::loops::ACTIVE`] addresses and the
    /// context switch, as every recorded value was taken.
    pub loop_room: bool,
    /// Milestone 564 (tentative number): the engine offers the clock page ("The clock page" in
    /// this module's documentation) to a guest kernel that asks for it. Off: the interface
    /// version 1, as every recorded value was taken.
    pub clock_page: bool,
    /// Milestone 569 (tentative number): where the clock page is offered, the engine offers the
    /// console's strings too ("The console's strings" in this module's documentation). Off: the
    /// interface version 2, every console byte a write of the 16550's register.
    pub console_strings: bool,
    /// Milestone 576 (tentative number): a restore to the base guest RAM is mapped from already
    /// gives back only the pages written since ([`crate::mem::Mem::drop_pages`]) instead of
    /// mapping all of RAM again. The bytes are the same. Off: as before.
    pub written_pages: bool,
}

/// The debug registers that KVM gives the engine for its breakpoints (DR0 to DR3).
pub const DEBUG_REGS: usize = 4;

/// The largest seeded amount of a clock read with `guest.clock_jitter`, in ns (Milestone 454).
pub const JITTER_MASK: u64 = 1023;
/// The key of the seeded amounts (`jitterts`, as hvx's `HVX_TSC_JITTER_KEY`).
pub const JITTER_KEY: u64 = 0x6a69_7474_6572_7473;

/// The seeded amount of a clock read of vCPU `cpu` at the clock's value `now` (Milestone 454):
/// splitmix64 of the key, the vCPU and the clock, 0 to [`JITTER_MASK`] ns. A pure function of
/// the machine's state, so a restored snapshot reads the same amounts and no state is added.
pub fn jitter(cpu: usize, now: u64) -> u64 {
    let mut x = (JITTER_KEY ^ ((cpu as u64) << 56) ^ now).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) & JITTER_MASK
}

/// What the watchdog calls to kick the current vCPU out of `KVM_RUN` (None between vCPUs).
type Kicker = Arc<std::sync::Mutex<Option<Box<dyn Fn() + Send + Sync>>>>;

/// The watchdog's shared state.
struct Watch {
    exits: AtomicU64,
    armed: AtomicBool,
    stop: AtomicBool,
    /// host seconds without an exit before a kick (f64 bits): the observer's delay, doubled
    /// after each observation that proved nothing
    wait: AtomicU64,
}

pub struct Vmm {
    pub ram: Mem,
    pub ram_size: u64,
    hv: Box<dyn Hypervisor>,
    /// the VM's vCPUs, vCPU 0 first (one, or [`VmOpts::vcpus`])
    cpus: Vec<Box<dyn Cpu>>,
    /// the vCPU that runs now (always 0 with one vCPU)
    cur: usize,
    /// the vCPUs a fresh VM gets
    ncpu: usize,
    /// several vCPUs: the scheduler, the local APICs and the other vCPUs' MSR models (None: one)
    pub smp: Option<Box<Smp>>,
    pub m: Mach,
    pub step: u64,
    pub console: Vec<u8>,
    echo: Option<Box<dyn Write + Send>>,
    trace: Option<std::io::BufWriter<std::fs::File>>,
    trace_unknown: bool,
    pub tj: Tjit,
    pub pct: Pct,
    /// `HYDO_PREEMPT_RECORD`: the records of the run's forced preemption points (None: off;
    /// in no snapshot and no fingerprint)
    pub pct_log: PctLog,
    pub rx: uart::Rx,
    pub vio: Virtio,
    pub max_exits: u64,
    spin_secs: f64,
    spin_look: f64,
    /// where the current exit-free stretch started: the last exit, moved on by the host's own
    /// time since then (Milestone 536, tentative number: the host's work at a stop and between
    /// two calls of [`Vmm::run_until`]), so that only the guest's time counts
    last_exit: Instant,
    /// host seconds the spin observer's looks took since `last_exit`: the rest of that time the
    /// guest ran freely ([`Vmm::free_secs`])
    look_secs: f64,
    /// Milestone 536 (tentative number): where the last [`Vmm::run_until`] returned; the next
    /// call moves `last_exit` on by the host's time since then
    paused_at: Option<Instant>,
    pub kicks: u64,
    /// HYDO_KVM_TRACE_UNKNOWN: where the vCPU was at the kicks of an exit-free stretch
    spin_rips: Vec<u64>,
    watch: Arc<Watch>,
    wd: Option<std::thread::JoinHandle<()>>,
    kicker: Kicker,
    pub diag: Diag,
    /// the base guest RAM is mapped from ([`crate::mem`]; None: anonymous memory since the boot)
    base: Option<Arc<RamBase>>,
    /// the rewind mode ([`Rewind`])
    pub rw: Rewind,
    /// counts the lock-step stops (the host's conversations): the stop hook adds one at each, and
    /// the rewind mode takes a checkpoint after it
    pub stops: u64,
    /// console bytes echoed so far (a replay of the rewind mode does not echo them again)
    echoed: u64,
    /// HYDO_KVM_SPIN_STATE: the observer also proves full-state cycles ([`Vmm::observe_state`])
    spin_state: bool,
    /// [`VmOpts::stale_events`]
    stale_events: bool,
    /// [`VmOpts::host_dr6`]
    host_dr6: bool,
    /// [`VmOpts::ram_tree`]
    ram_tree: bool,
    /// [`VmOpts::portable_fp`]
    portable_fp: bool,
    /// [`VmOpts::stale_fxsave`]
    stale_fxsave: bool,
    /// full-state cycles proven and resolved (statistics)
    pub state_cycles: u64,
    /// full-state looks that proved nothing (statistics)
    pub state_gave_up: u64,
    /// the full-state looks' arrivals at their kick's instruction (statistics)
    pub state_arrivals: u64,
    /// why the last full-state look proved nothing (the trace)
    state_why: &'static str,
    /// Function contracts (`HYDO_CONTRACTS`, Milestone 255): in no snapshot and no fingerprint.
    pub ct: Option<Box<crate::contracts::Ct>>,
    /// `HYDO_KVM_GAPS`: where the host time of long exit-free stretches went ([`crate::gaps`])
    gaps: crate::gaps::Gaps,
    /// the branch tick's period ([`VmOpts::branch_tick`])
    bt_period: Option<u64>,
    /// [`VmOpts::branch_margin`]
    bt_margin: u64,
    /// the branch tick's counter and counts, opened at the first run (on the vCPUs' thread)
    pub bt: Option<Box<crate::branches::Bt>>,
    /// a guest clock that crawls ([`crate::crawl`], Milestone 452): in no snapshot and no
    /// fingerprint
    crawl: crate::crawl::Crawl,
    /// Milestone 484 (tentative number): the last exits of the current phase
    /// ([`hydo_engine_proto::budget`]), for the line of a phase that used up its exit budget.
    /// It only counts: in no snapshot and no fingerprint.
    pub bw: hydo_engine_proto::budget::Window,
    /// Milestone 462 (tentative number): the host time at which the run loop ends the current
    /// phase with [`STOP_HOST_TIME`] (`HYDO_KVM_WALL_SECS`, `--run-limit`; None: no limit, as
    /// every recorded value was taken). In no snapshot and no fingerprint.
    pub deadline: Option<Instant>,
    /// [`VmOpts::clock_jitter`]
    cj: bool,
    /// [`VmOpts::work_clock`]
    wc_ns: Option<u64>,
    /// the branches the work clock counted (statistics)
    pub wc_branches: u64,
    /// `HYDO_KVM_PHASES` ([`crate::phases`]): in no snapshot and no fingerprint
    pub ph: Option<Box<crate::phases::Phases>>,
    /// the system-call clock ([`VmOpts::syscall_clock`]): its count is 0 at every exit, so it is
    /// in no snapshot and no fingerprint
    pub sc: Option<crate::syscalls::SysClock>,
    /// the loop clock ([`VmOpts::loops`]): its count is 0 at every exit, so it is in no
    /// snapshot and no fingerprint
    pub lc: Option<crate::loops::LoopClock>,
    /// the loops that this run found, in the order found: the loop search's
    /// ([`VmOpts::loop_search`]) and the one a SPIN ended the run at ([`STOP_SPIN_LOOP`])
    pub loops_found: Vec<u64>,
    /// [`VmOpts::loop_hook`], and the addresses of `loop=` in the debug registers now
    lc_hook: Option<u64>,
    lc_active: Vec<u64>,
    /// [`VmOpts::loop_room`]; whether the context switch's breakpoint is in the debug registers
    /// now (out while the running process's addresses take its register); whether the engine's
    /// log has said so
    loop_room: bool,
    lc_hook_in: bool,
    lc_room_said: bool,
    /// [`VmOpts::guest_debug`]: every vCPU of every fresh VM keeps KVM's guest debugging on
    guest_debug: bool,
    /// [`VmOpts::loop_search`]; the conversation's own `loop=` (the start schedule's), which a
    /// new run from a snapshot goes back to; and whether the search made the system-call clock
    /// (without its events) for the loop clock's choice
    loop_search: bool,
    lc_start: Vec<u64>,
    sc_by_search: bool,
    /// Milestone 564 (tentative number): whether the engine offers the clock page
    /// ([`VmOpts::clock_page`] with one vCPU and none of the clocks that need every read)
    pv_ok: bool,
    /// the system-call clock's k and steps for the guest's own count (None: off)
    pv_sys: Option<(u64, u64)>,
    /// the system-call clock of the breakpoints, kept aside while the clock page counts
    pv_sc_saved: Option<crate::syscalls::SysClock>,
    /// the page needs its clock and room again (an exit, a restore, a jump of the clock)
    pv_due: bool,
    /// the system-call clock's breakpoint goes out of the vCPUs before the next run
    pv_bps: bool,
    /// the page's counts at the last kick, and the kicks that ran on without a look
    pv_kick_seen: (u64, u64),
    pub pv_kicks_run_on: u64,
    /// the clock and exits the page was last written at
    pv_at: (u64, u64),
    /// statistics: reads counted from the page, the system-call clock's events from it
    pub pv_reads: u64,
    pub pv_events: u64,
    /// Milestone 569 (tentative number): whether the engine offers the console's strings (only
    /// with the clock page); statistics: the strings and their bytes
    /// [`VmOpts::written_pages`] (Milestone 576, tentative number)
    written_pages: bool,
    cons_ok: bool,
    pub cons_writes: u64,
    pub cons_bytes: u64,
    pub cons_reads: u64,
    pub cons_rx_bytes: u64,
}

/// What a kick means with the branch tick on ([`Vmm::bt_kick`]).
enum BtKick {
    /// the spin observer looks, as without the tick
    Observe,
    /// the count advances: the tick, not the observer, ends the stretch
    Advancing,
    /// the vCPU is at the tick's exact count
    Landed,
    /// a real exit came while the engine stepped to the count
    Exit(Exit),
    /// the run ends
    Stop(i32),
}

/// A snapshot of the machine (the vCPU, the engine's state, RAM, the devices, the console). RAM
/// is a base and the pages that differ from it ([`RamImage`]), the disk a copy-on-write copy:
/// a snapshot costs what the run changed, not the size of RAM and the disk.
#[derive(Default)]
pub struct XSnap {
    /// vCPU 0
    pub cpu: CpuState,
    /// vCPUs 1 to N-1 and their `kvm_run` flags (several vCPUs)
    pub aps: Vec<(CpuState, [u8; 3])>,
    /// the several-vCPU state ([`crate::smp`]; None with one vCPU)
    pub smp: Option<Box<Smp>>,
    /// what KVM said at the last exit (`ready_for_interrupt_injection`, `if_flag`) and the window
    /// request ([`crate::cpu::Cpu::run_flags`]): not part of the vCPU's state that `KVM_SET_*`
    /// loads, but the interrupt rule reads them at the first loop top after a restore, before
    /// any `KVM_RUN` has set them again. A fresh vCPU has them all 0 ("cannot take an interrupt
    /// now"), so a run restored at a stop where an interrupt was pending asked for the window (an
    /// exit more) where the run that took the snapshot injected at once.
    pub flags: [u8; 3],
    pub m: Mach,
    pub ram: RamImage,
    pub vio: Option<virtio::Save>,
    pub con: Vec<u8>,
}

/// Exits between two checkpoints of the rewind mode when no stop comes sooner.
pub const CK_EVERY: u64 = 1024;

/// RFLAGS.RF, the resume flag: set, the next instruction runs past an instruction breakpoint at
/// it (Milestone 507, tentative number: a full-state look gives up when the vCPU has it).
const RFLAGS_RF: u64 = 1 << 16;

/// A stretch without exits ends the run as a SPIN after `spin_secs` of the guest's own running
/// ([`Vmm::free_secs`]), or after this many times `spin_secs` of host time, whichever comes first.
pub const SPIN_WALL: f64 = 3.0;

/// A checkpoint of the rewind mode (RAM is the mode's copy, [`Rewind::shadow`]).
struct Ck {
    cpu: CpuState,
    flags: [u8; 3],
    m: Mach,
    vio: Option<virtio::Save>,
    vs: VStats,
    tj: Tjit,
    pct: Pct,
    rx: uart::Rx,
    /// the loop top's `resume` (after a kick: no interrupt decision)
    resume: bool,
    /// the function contracts' records and calls in progress (Milestone 255)
    ct: Option<crate::contracts::Mark>,
}

/// The rewind mode's state (see the module documentation). Nothing of it is guest state: it is
/// in no snapshot and no fingerprint.
#[derive(Default)]
pub struct Rewind {
    /// the mode is on (`spin=rewind`)
    pub on: bool,
    /// the copy of RAM and the dirty-page log are in step with the checkpoint
    valid: bool,
    ck: Option<Box<Ck>>,
    /// guest RAM as at the checkpoint (a private mapping of the same base)
    shadow: Option<Mem>,
    /// pages the devices wrote since the checkpoint
    dev_dirty: Vec<u64>,
    /// a checkpoint is due at the next loop top
    due: bool,
    /// the exit count of the loop top where a counter loop was found: replayed up to it without
    /// the stop hook
    replay_to: Option<u64>,
    /// the loop's canonical instruction, armed at `replay_to`'s loop top
    target: Option<u64>,
    armed: bool,
    pub proven: u64,
    pub resolved: u64,
    pub checkpoints: u64,
    pub replayed_exits: u64,
    ck_exits: u64,
}

fn watchdog(w: Arc<Watch>, kicker: Kicker) {
    let mut last = u64::MAX;
    let mut since = Instant::now();
    while !w.stop.load(Ordering::Relaxed) {
        let wait = f64::from_bits(w.wait.load(Ordering::Relaxed));
        std::thread::sleep(Duration::from_secs_f64((wait / 4.0).clamp(0.001, 0.25)));
        if !w.armed.load(Ordering::Relaxed) {
            last = u64::MAX;
            since = Instant::now();
            continue;
        }
        let x = w.exits.load(Ordering::Relaxed);
        if x != last {
            last = x;
            since = Instant::now();
            continue;
        }
        if since.elapsed().as_secs_f64() > wait {
            if let Some(k) = kicker.lock().ok().as_ref().and_then(|k| k.as_ref()) {
                k();
            }
            since = Instant::now();
        }
    }
}

impl Vmm {
    /// Milestone 462 (tentative number): what the crawl watcher measured while the guest's clock
    /// crawls ([`crate::crawl::Crawl::crawling`]).
    pub fn crawling(&self) -> Option<&str> {
        self.crawl.crawling()
    }

    /// Milestone 469 (tentative number): a phase of a run starts; the crawl watcher measures it
    /// from here, so a crawl of an earlier run that this engine served counts nothing.
    pub fn crawl_restart(&mut self) {
        self.crawl.reset(self.m.vtime);
    }

    /// The VM with the kernel, the initramfs and the command line loaded, the devices, and a
    /// vCPU at the kernel's 64-bit entry.
    pub fn new(
        o: &VmOpts,
        kernel: &[u8],
        initrd: &[u8],
        hv: Box<dyn Hypervisor>,
        diag: Diag,
        echo: Option<Box<dyn Write + Send>>,
    ) -> Vmm {
        let vio = match Virtio::setup(&o.virtio) {
            Ok(v) => v,
            Err(e) => fatal(1, &e.replace("hvm:", "hydo-kvm:")),
        };
        let ram = match Mem::anon(o.ram_size as usize) {
            Ok(m) => m,
            Err(e) => fatal(1, &format!("hydo-kvm: guest RAM: {e}")),
        };
        let trace = o
            .trace
            .as_ref()
            .and_then(|p| std::fs::File::create(p).ok().map(std::io::BufWriter::new));
        let watch = Arc::new(Watch {
            exits: AtomicU64::new(0),
            armed: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            wait: AtomicU64::new(o.spin_look.to_bits()),
        });
        let kicker: Kicker = Arc::new(std::sync::Mutex::new(None));
        let (w2, k2) = (watch.clone(), kicker.clone());
        let wd = std::thread::Builder::new()
            .name("kvm-watchdog".into())
            .spawn(move || watchdog(w2, k2))
            .ok();
        let ncpu = o.vcpus.clamp(1, crate::smp::MAX_VCPUS);
        let mut vm = Vmm {
            ram,
            ram_size: o.ram_size,
            hv,
            cpus: Vec::new(),
            cur: 0,
            ncpu,
            smp: (ncpu > 1).then(|| Box::new(Smp::new(ncpu))),
            m: Mach::default(),
            step: o.step,
            console: vec![0u8; CONSOLE_MAX],
            echo,
            trace,
            trace_unknown: o.trace_unknown,
            tj: Tjit::default(),
            pct: Pct::default(),
            pct_log: None,
            rx: uart::Rx::default(),
            vio,
            max_exits: 200_000_000,
            spin_secs: o.spin_secs,
            spin_look: o.spin_look,
            last_exit: Instant::now(),
            look_secs: 0.0,
            paused_at: None,
            kicks: 0,
            spin_rips: Vec::new(),
            watch,
            wd,
            kicker,
            diag,
            base: None,
            rw: Rewind::default(),
            stops: 0,
            echoed: 0,
            spin_state: o.spin_state,
            stale_events: o.stale_events,
            host_dr6: o.host_dr6,
            ram_tree: o.ram_tree,
            portable_fp: o.portable_fp,
            stale_fxsave: o.stale_fxsave,
            state_cycles: 0,
            state_gave_up: 0,
            state_arrivals: 0,
            state_why: "",
            ct: None,
            gaps: crate::gaps::Gaps::new(o.gaps),
            bt_period: o.branch_tick,
            bt_margin: o.branch_margin.max(32),
            bt: None,
            crawl: crate::crawl::Crawl::new(crate::crawl::KVM, o.crawl_secs),
            bw: hydo_engine_proto::budget::Window::default(),
            deadline: None,
            cj: o.clock_jitter,
            wc_ns: o.work_clock,
            wc_branches: 0,
            ph: o
                .phases
                .then(|| Box::new(crate::phases::Phases::new(0, 0, Vec::new()))),
            sc: o
                .syscall_clock
                .map(|(k, s)| crate::syscalls::SysClock::new(k, s)),
            lc: (!o.loops.is_empty())
                .then(|| crate::loops::LoopClock::new(&o.loops, o.loop_clock.0, o.loop_clock.1)),
            loops_found: Vec::new(),
            lc_hook: o.loop_hook,
            lc_active: Vec::new(),
            loop_room: o.loop_room,
            lc_hook_in: true,
            lc_room_said: false,
            guest_debug: o.guest_debug,
            loop_search: o.loop_search,
            lc_start: o.loops.clone(),
            sc_by_search: false,
            pv_ok: o.clock_page
                && ncpu == 1
                && !o.clock_jitter
                && o.work_clock.is_none()
                && o.branch_tick.is_none(),
            pv_sys: o.syscall_clock,
            pv_sc_saved: None,
            pv_due: false,
            pv_bps: false,
            pv_kick_seen: (0, 0),
            pv_kicks_run_on: 0,
            pv_at: (0, 0),
            pv_reads: 0,
            pv_events: 0,
            cons_ok: false,
            written_pages: o.written_pages,
            cons_writes: 0,
            cons_bytes: 0,
            cons_reads: 0,
            cons_rx_bytes: 0,
        };
        vm.cons_ok = vm.pv_ok && o.console_strings;
        let mut cmdline = cmdline(&o.cmdline, vm.vio.ndev());
        if ncpu > 1 {
            // the engine's x2APIC needs no interrupt remapping; the PIC goes to vCPU 0's LINT0
            // only with the I/O APIC turned off (docs/design/kvm-vcpus.md)
            cmdline.push_str(" x2apic_phys noapic");
        }
        match crate::boot::load_n(vm.ram.bytes_mut(), kernel, initrd, &cmdline, ncpu) {
            Ok(line) => vm.say(&line),
            Err(e) => fatal(1, &e),
        }
        vm.vio.bind(o.step);
        // Milestone 313: hang=<k>+<ms> counts milliseconds of the guest clock, in nanoseconds here
        vm.vio.ticks_per_s = 1_000_000_000;
        let h = vm.hv.describe();
        vm.say(&h);
        vm.fresh_vm();
        let mut s = vm.cpu().save();
        s.regs = crate::boot::regs();
        s.sregs = crate::boot::sregs();
        if let Some(sm) = &vm.smp {
            // the local APIC on in x2APIC mode: KVM shows the APIC in CPUID from this base
            s.sregs.apic_base = sm.apic[0].base;
        }
        vm.cpu_mut().load(&s);
        for i in 1..vm.cpus.len() {
            let base = vm.smp.as_ref().map_or(0, |sm| sm.apic[i].base);
            let mut a = vm.cpus[i].save();
            a.sregs.apic_base = base;
            vm.cpus[i].load(&a);
        }
        vm
    }

    /// A fresh VM and vCPU around the same RAM (the boot, and every restore).
    pub fn fresh_vm(&mut self) {
        self.cpus.clear();
        let (p, n) = (self.ram.ptr(), self.ram.len());
        // SAFETY: the RAM mapping lives as long as this value, which drops its vCPUs first
        let made = unsafe {
            if self.ncpu > 1 {
                self.hv.fresh_n(p, n, self.ncpu)
            } else {
                self.hv.fresh(p, n).map(|c| vec![c])
            }
        };
        let c = match made {
            Ok(c) => c,
            Err(e) => fatal(1, &e),
        };
        // one thread runs every vCPU, so vCPU 0's kicker reaches whichever runs
        if let Ok(mut k) = self.kicker.lock() {
            *k = Some(c[0].kicker());
        }
        self.cpus = c;
        if self.guest_debug {
            // before the first run: KVM never hands the guest the hardware's debug registers
            for c in self.cpus.iter_mut() {
                c.keep_debug_on();
            }
        }
    }

    pub(crate) fn cpu(&self) -> &dyn Cpu {
        &*self.cpus[self.cur]
    }
    pub(crate) fn cpu_mut(&mut self) -> &mut dyn Cpu {
        &mut *self.cpus[self.cur]
    }

    /// Write the stop's state to `path` (`DUMP`, docs/design/inspect-stacks.md): every vCPU's
    /// registers, vCPU 0 first, and guest RAM. It only reads the vCPUs and RAM; the file's length.
    pub fn dump(&self, path: &str) -> Result<u64, String> {
        let x = self.m.exits;
        let cpus: Vec<String> = self
            .cpus
            .iter()
            .map(|c| crate::dump::vcpu_json(&c.regs(), &c.sregs(), x))
            .collect();
        let t = self.ph.is_some().then(Instant::now);
        // the pages that may hold a nonzero byte: the base's nonzero pages and RAM's own; any
        // other page reads as zero (Milestone 472, tentative number)
        let own = self.ram.private_pages(self.base.as_deref());
        let mut mine = vec![0u64; (self.ram.len() / PAGE).div_ceil(64)];
        for &k in &own {
            mine[k as usize / 64] |= 1 << (k % 64);
        }
        let base = self.base.as_deref();
        let maybe = |k: usize| {
            mine.get(k / 64).is_some_and(|w| w & (1 << (k % 64)) != 0)
                || base.is_some_and(|b| b.nonzero(k))
        };
        let r = crate::dump::write_some(self.ram.bytes(), &cpus, path, &maybe);
        self.ph_add(crate::phases::Part::Dump, t);
        r
    }

    /// `RESOURCES <path>` (Milestone 534, tentative number; the Mac engine's of Milestone 511):
    /// the resource account of this stop, read from guest RAM in this process as the host reads
    /// it from a [`Vmm::dump`], written to `path` as JSON; the file's length. It only reads, as
    /// the dump does; its host time counts as the `dump` part.
    pub fn resources(
        &self,
        kernel: &hydo_contracts::stacks::Parsed,
        path: &str,
    ) -> Result<u64, String> {
        let x = self.m.exits;
        let cpus: Vec<String> = self
            .cpus
            .iter()
            .map(|c| crate::dump::vcpu_json(&c.regs(), &c.sregs(), x))
            .collect();
        let t = self.ph.is_some().then(Instant::now);
        let r = crate::dump::resources(self.ram.bytes(), &cpus, kernel, path);
        self.ph_add(crate::phases::Part::Dump, t);
        r
    }

    /// The vCPU that runs now (0 with one vCPU).
    pub fn current(&self) -> usize {
        self.cur
    }

    pub fn say(&self, s: &str) {
        crate::say(&self.diag, s);
    }

    pub fn trace_line(&mut self, s: &str) {
        if self.rw.replay_to.is_some() {
            return; // a replay of the rewind mode: traced the first time
        }
        if let Some(t) = &mut self.trace {
            let _ = writeln!(t, "{s}");
        }
    }

    // ---------------- typed input (the lock-step SEND) ----------------
    pub fn rx_room(&self) -> u32 {
        self.rx.room()
    }
    pub fn rx_push(&mut self, c: u8) {
        self.rx.push(c)
    }

    // ---------------- the timer, tick jitter and preemption points ----------------
    /// The clock value at which the timer's interrupt is raised: the deadline, plus the delay.
    pub fn timer_due(&self) -> u64 {
        if !self.tj.on {
            return self.m.timer_cval;
        }
        self.m.timer_cval.wrapping_add(
            self.tj
                .delay(self.m.timer_cval / TJ_PERIOD, self.step)
                .wrapping_mul(self.step),
        )
    }
    fn pct_at_exit(&mut self) {
        if !self.pct.due(self.m.exits) {
            return;
        }
        let timer = match &self.smp {
            None => (self.m.timer_armed != 0, self.timer_due()),
            Some(sm) => {
                let d = sm.apic[self.cur].timer_deadline();
                (d != 0, d)
            }
        };
        let at = if self.pct_log.is_some() {
            self.cpu().where_now()
        } else {
            Where::default()
        };
        let mut vtime = self.m.vtime;
        self.pct
            .at_exit(self.m.exits, timer, &mut vtime, &mut self.pct_log, at);
        self.m.vtime = vtime;
    }
    fn timer_level(&mut self) -> bool {
        if self.m.timer_armed == 0 {
            return false;
        }
        if !self.tj.on {
            return self.m.vtime >= self.m.timer_cval;
        }
        let lv = self.m.vtime >= self.timer_due();
        if lv
            && self.m.vtime >= self.m.timer_cval
            && self.tj.delay(self.m.timer_cval / TJ_PERIOD, self.step) != 0
        {
            let k = self.m.timer_cval / TJ_PERIOD;
            if k != self.tj.last_applied_k {
                self.tj.applied += 1;
                self.tj.last_applied_k = k;
            }
        }
        lv
    }

    /// The devices' lines into the PIC (level-triggered).
    fn update_levels(&mut self) {
        if let Some(sm) = self.smp.as_mut() {
            let now = self.m.vtime;
            for a in sm.apic.iter_mut() {
                a.tick(now);
            }
        }
        let mut l: u16 = 0;
        if self.timer_level() {
            l |= 1 << TIMER_IRQ;
        }
        if uart::level(&self.m.uart, &self.rx) {
            l |= 1 << uart::IRQ;
        }
        let now = self.m.vtime;
        let mut ram = Ram {
            b: self.ram.bytes_mut(),
            base: 0,
            high: ram_high(self.ram_size),
            dirty: self.rw.on.then_some(&mut self.rw.dev_dirty),
        };
        self.vio.poll(&mut ram, now);
        for d in 0..self.vio.ndev().min(VIRTIO_IRQ.len()) {
            if self.vio.level(d) {
                l |= 1 << VIRTIO_IRQ[d];
            }
        }
        self.m.pic.set_levels(l);
    }

    /// The vector the guest would take now, if any (with several vCPUs: the running vCPU).
    pub fn irq_pending(&mut self) -> Option<u8> {
        if self.smp.is_some() {
            let i = self.cur;
            return self.pending_for(i).map(|(v, _)| v);
        }
        self.update_levels();
        self.m.pic.pending()
    }

    /// Several vCPUs: the vector vCPU `i` would take now and whether it is the PIC's. Its
    /// APIC's vector comes first, then the PIC's, for vCPU 0 only and only through an ExtINT
    /// LINT0 (QEMU's user-space APIC orders them the same way).
    fn pending_for(&mut self, i: usize) -> Option<(u8, bool)> {
        self.update_levels();
        let sm = self.smp.as_ref()?;
        if let Some(v) = sm.apic[i].pending() {
            return Some((v, false));
        }
        if i == 0 && sm.apic[0].extint() {
            return self.m.pic.pending().map(|v| (v, true));
        }
        None
    }

    /// The interrupt delivery rule at the top of the run loop (see the module documentation).
    fn deliver(&mut self) {
        if self.smp.is_some() {
            return self.deliver_smp();
        }
        if self.irq_pending().is_none() {
            self.cpu_mut().request_window(false);
            return;
        }
        if !self.cpu().interruptible() {
            self.cpu_mut().request_window(true);
            return;
        }
        let Some((vector, line)) = self.m.pic.ack() else {
            return;
        };
        if line == TIMER_IRQ {
            self.m.timer_armed = 0; // the one-shot timer is disarmed by its delivery
        }
        self.m.n_irq += 1;
        self.bw.irq(self.m.exits, line == TIMER_IRQ);
        if self.trace.is_some() {
            let (ex, rip) = (self.m.exits, self.cpu().rip());
            self.trace_line(&format!(
                "IRQ {line} vector {vector:#x} at exit {ex} rip {rip:x}"
            ));
        }
        self.cpu_mut().request_window(false);
        self.cpu_mut().inject(vector);
    }

    /// The rule for the running vCPU of a machine with several vCPUs.
    fn deliver_smp(&mut self) {
        let i = self.cur;
        let Some((vector, pic)) = self.pending_for(i) else {
            self.cpu_mut().request_window(false);
            return;
        };
        if !self.cpu().interruptible() {
            self.cpu_mut().request_window(true);
            return;
        }
        let mut timer = false;
        if pic {
            let Some((v, line)) = self.m.pic.ack() else {
                return;
            };
            if line == TIMER_IRQ {
                self.m.timer_armed = 0;
                timer = true;
            }
            debug_assert_eq!(v, vector);
        } else if let Some(sm) = self.smp.as_mut() {
            sm.apic[i].ack();
            timer = vector == sm.apic[i].timer_vector();
        }
        self.bw.irq(self.m.exits, timer);
        if let Some(sm) = self.smp.as_mut() {
            sm.spun[i] = None;
        }
        self.m.n_irq += 1;
        if self.trace.is_some() {
            let (ex, rip) = (self.m.exits, self.cpu().rip());
            self.trace_line(&format!(
                "IRQ vector {vector:#x} to vCPU {i} at exit {ex} rip {rip:x}"
            ));
        }
        self.cpu_mut().request_window(false);
        self.cpu_mut().inject(vector);
    }

    /// Several vCPUs: whether vCPU `i` can run now (ready, or halted with interrupts on and an
    /// interrupt deliverable to it).
    fn runnable(&mut self, i: usize) -> bool {
        let run = self.smp.as_ref().map(|sm| sm.run[i]);
        match run {
            Some(Run::Ready) => true,
            Some(Run::Halted) => self.pending_for(i).is_some(),
            _ => false,
        }
    }

    /// Several vCPUs, at the loop top: when the turn ended or the running vCPU cannot run, the
    /// next vCPU that can (round robin from the one after), or, when none can, the clock's jump
    /// to the next event, as at one vCPU's idle HLT. Some(stop) when nothing can run again.
    fn schedule(&mut self) -> Option<i32> {
        loop {
            let (end, n) = {
                let sm = self.smp.as_ref()?;
                (sm.end, sm.n())
            };
            let cur = self.cur;
            if !end && self.runnable(cur) {
                if let Some(sm) = self.smp.as_mut() {
                    if sm.run[cur] == Run::Halted {
                        sm.switch_to(cur); // woken in its own turn: a new turn
                    }
                }
                return None;
            }
            let next = (1..=n).map(|k| (cur + k) % n).find(|&j| self.runnable(j));
            if self.trace.is_some() {
                let (ex, v) = (self.m.exits, self.m.vtime);
                let runs = self
                    .smp
                    .as_ref()
                    .map(|sm| format!("{:?} turns {}", sm.run, sm.turns))
                    .unwrap_or_default();
                self.trace_line(&format!(
                    "{ex} TURN vCPU {cur} -> {next:?} vtime {v} {runs}"
                ));
            }
            if let Some(j) = next {
                if let Some(sm) = self.smp.as_mut() {
                    sm.switch_to(j);
                }
                self.cur = j;
                return None;
            }
            // nobody can run: the next event any vCPU or device waits for
            let all_stopped = self.smp.as_ref().is_some_and(|sm| {
                sm.run
                    .iter()
                    .all(|r| matches!(r, Run::Stopped | Run::WaitSipi))
            });
            if all_stopped {
                return Some(STOP_HALT);
            }
            let t = self.next_event();
            if t > self.m.vtime {
                self.m.vtime = t;
                self.m.n_hlt_jump += 1;
                continue;
            }
            // nothing armed, or a due event no vCPU can take (masked, or in service)
            return Some(STOP_IDLE);
        }
    }

    /// Several vCPUs: whether a vCPU other than the running one can run now.
    fn others_runnable(&mut self) -> bool {
        let n = self.smp.as_ref().map_or(1, |sm| sm.n());
        (0..n).any(|j| j != self.cur && self.runnable(j))
    }

    /// The parking rule (Milestone 464, tentative number): whether a vCPU other than the running
    /// one can run and change something: it is runnable and not quiet (parked in a proven cycle
    /// over memory no vCPU changed since, with no interrupt it can take).
    fn others_progress(&mut self) -> bool {
        let n = self.smp.as_ref().map_or(1, |sm| sm.n());
        (0..n).any(|j| {
            if j == self.cur || !self.runnable(j) {
                return false;
            }
            let quiet = self.smp.as_ref().is_some_and(|sm| sm.quiet(j));
            if !quiet {
                return true;
            }
            // a parked vCPU with interrupts on takes a pending interrupt at its turn
            self.pending_for(j).is_some() && self.cpus[j].regs().rflags & (1 << 9) != 0
        })
    }

    /// The parking rule: the running vCPU is where its last look parked it, and nothing ran or
    /// was delivered to it since.
    fn at_parked(&mut self) -> bool {
        if self.smp.is_none() || self.bt.is_some() || self.rw.on || self.ct.is_some() {
            return false;
        }
        let Some(p) = self.smp.as_ref().and_then(|sm| sm.spun[self.cur]) else {
            return false;
        };
        let r = self.cpu().regs();
        crate::spin::state_hash(&r) == p.hash && self.cpu().cr3() == p.cr3
    }

    /// Several vCPUs: end the running vCPU's turn at the next loop top.
    fn end_turn(&mut self) {
        if let Some(sm) = self.smp.as_mut() {
            sm.end = true;
        }
    }

    /// The next clock value the guest can wait for, 0 when nothing is armed.
    pub fn next_event(&mut self) -> u64 {
        let mut next = if self.m.timer_armed != 0 {
            self.timer_due()
        } else {
            0
        };
        if let Some(sm) = &self.smp {
            for a in &sm.apic {
                let d = a.timer_deadline();
                if d != 0 && (next == 0 || d < next) {
                    next = d;
                }
            }
        }
        let now = self.m.vtime;
        let ram = Ram {
            b: self.ram.bytes_mut(),
            base: 0,
            high: ram_high(self.ram_size),
            dirty: None,
        };
        let vd = self.vio.next_due(&ram, now);
        if vd != 0 && (next == 0 || vd < next) {
            next = vd;
        }
        next
    }

    /// A HLT: Some(stop) when the run ends here.
    fn idle(&mut self) -> Option<i32> {
        self.m.n_hlt += 1;
        self.bw.idle(self.m.exits);
        if self.smp.is_some() {
            // the turn ends; the scheduler runs another vCPU or moves the clock
            let i = self.cur;
            let off = !self.cpu().if_flag();
            if !off && self.pending_for(i).is_some() {
                return None; // the loop's top delivers it
            }
            if let Some(sm) = self.smp.as_mut() {
                sm.run[i] = if off { Run::Stopped } else { Run::Halted };
                sm.end = true;
            }
            return None;
        }
        if !self.cpu().if_flag() {
            return Some(STOP_HALT); // cli; hlt: nothing can wake it
        }
        if self.irq_pending().is_some() {
            return None; // the loop's top delivers it
        }
        let next = self.next_event();
        if next > self.m.vtime {
            if let Some(ph) = self.ph.as_mut() {
                ph.jump_ns += next - self.m.vtime;
            }
            self.m.vtime = next;
            self.m.n_hlt_jump += 1;
            return None;
        }
        if next == 0 {
            return Some(STOP_IDLE);
        }
        None
    }

    // ---------------- exits ----------------
    fn console_put(&mut self, v: u8) {
        if (self.m.console_len as usize) < CONSOLE_MAX {
            self.console[self.m.console_len as usize] = v;
            self.m.console_len += 1;
        }
        if self.m.console_len <= self.echoed {
            return; // a replay of the rewind mode: echoed the first time
        }
        self.echoed = self.m.console_len;
        if let Some(e) = &mut self.echo {
            let _ = e.write_all(&[v]);
            if v == b'\n' {
                let _ = e.flush();
            }
        }
    }

    fn unknown(&mut self, what: String) {
        self.m.n_unknown += 1;
        if self.trace_unknown {
            let rip = self.cpu().rip();
            self.say(&format!(
                "hydo-kvm: {what} at exit {} rip {rip:#x}",
                self.m.exits
            ));
        }
    }

    /// One element of a port read.
    fn port_in(&mut self, port: u16, size: u8, k: u32) -> u64 {
        match port {
            p if Pic::handles(p) => self.m.pic.read(p) as u64,
            p if (uart::BASE..uart::BASE + 8).contains(&p) => {
                if let Some(ph) = self.ph.as_ref() {
                    ph.uart(true, p - uart::BASE);
                }
                uart::read(&self.m.uart, &mut self.rx, p - uart::BASE) as u64
            }
            PORT_CLOCK => {
                if k == 0 {
                    self.m.n_clock += 1;
                    if self.cj {
                        // Milestone 454: the seeded amount of this read (guest.clock_jitter)
                        let j = jitter(self.cur, self.m.vtime);
                        self.m.vtime = self.m.vtime.wrapping_add(j);
                    }
                }
                let t = self.m.vtime;
                if k.is_multiple_of(2) {
                    t & 0xffff_ffff
                } else {
                    t >> 32
                }
            }
            PORT_WALL => {
                if k.is_multiple_of(2) {
                    WALL_EPOCH & 0xffff_ffff
                } else {
                    WALL_EPOCH >> 32
                }
            }
            // the typed input in the clock page (Milestone 569, tentative number)
            PORT_CONS if self.m.pv != 0 && k == 0 => self.cons_read(),
            // the interface version: 2 offers the clock page (Milestone 564, tentative number),
            // 3 the console's strings too (Milestone 569, tentative number)
            PORT_CTL => match (self.pv_ok, self.cons_ok) {
                (true, true) => 3,
                (true, false) => 2,
                _ => 1,
            },
            _ => {
                self.unknown(format!("IN from port {port:#x}"));
                u64::MAX >> (64 - 8 * size as u32)
            }
        }
    }

    /// One element of a port write.
    fn port_out(&mut self, port: u16, v: u64) {
        match port {
            p if Pic::handles(p) => self.m.pic.write(p, v as u8),
            p if (uart::BASE..uart::BASE + 8).contains(&p) => {
                if let Some(ph) = self.ph.as_ref() {
                    ph.uart(false, p - uart::BASE);
                }
                if let Some(c) = uart::write(&mut self.m.uart, p - uart::BASE, v as u8) {
                    self.console_put(c);
                }
            }
            PORT_TIMER => {
                let d = v as u32 as u64;
                if d == 0 {
                    self.m.timer_armed = 0;
                } else {
                    self.m.timer_armed = 1;
                    self.m.timer_cval = self.m.vtime.wrapping_add(d);
                }
            }
            PORT_CTL => {
                if v as u32 == 1 || v as u32 == 2 {
                    self.m.halted = v as u32;
                }
            }
            // the SMP guest kernel's cpu_relax(): this vCPU waits for another one
            PORT_RELAX if self.smp.is_some() => self.end_turn(),
            PORT_PV if self.pv_ok && self.m.pv == 0 => self.pv_register(v as u32 as u64),
            // counted in `count` with the system-call clock's steps
            PORT_SYSCLOCK if self.m.pv != 0 => self.pv_events += 1,
            // a guest of the version 3 (also in a snapshot that an engine restores without the
            // offer: the guest decided at its boot)
            PORT_CONS if self.m.pv != 0 => self.cons_write(v as u32 as u64),
            _ => self.unknown(format!("OUT {v:#x} to port {port:#x}")),
        }
    }

    fn handle_io(&mut self, port: u16, size: u8, out: bool, count: u32, data: &[u8]) {
        self.m.n_io += 1;
        let sz = size as usize;
        if out {
            for k in 0..count as usize {
                let mut b = [0u8; 8];
                b[..sz].copy_from_slice(&data[k * sz..k * sz + sz]);
                self.port_out(port, u64::from_le_bytes(b));
            }
            return;
        }
        let mut r = Vec::with_capacity(sz * count as usize);
        for k in 0..count {
            let v = self.port_in(port, size, k);
            r.extend_from_slice(&v.to_le_bytes()[..sz]);
        }
        self.cpu_mut().reply(Reply::Io(r));
    }

    fn handle_mmio(&mut self, addr: u64, len: u8, write: bool, data: [u8; 8]) {
        self.m.n_mmio += 1;
        let n = self.vio.ndev() as u64;
        let end = VIRTIO_BASE + n * virtio::MMIO_SIZE;
        let mut v = u64::from_le_bytes(data);
        if (VIRTIO_BASE..end).contains(&addr) {
            // the Mac engine's devices, at their own addresses
            let ipa = virtio::MMIO_BASE + (addr - VIRTIO_BASE);
            let now = self.m.vtime;
            let mut ram = Ram {
                b: self.ram.bytes_mut(),
                base: 0,
                high: ram_high(self.ram_size),
                dirty: self.rw.on.then_some(&mut self.rw.dev_dirty),
            };
            self.vio.mmio(&mut ram, ipa, write, len as u32, &mut v, now);
        } else {
            self.unknown(format!(
                "MMIO {} at {addr:#x}",
                if write { "write" } else { "read" }
            ));
            v = 0;
        }
        if !write {
            self.cpu_mut().reply(Reply::Mmio(v.to_le_bytes()));
        }
    }

    fn handle_msr(&mut self, index: u32, value: Option<u64>) {
        self.m.n_msr += 1;
        let now = self.m.vtime;
        if self.smp.is_some()
            && (index == crate::apic::MSR_APIC_BASE
                || (crate::apic::X2APIC_FIRST..=crate::apic::X2APIC_LAST).contains(&index))
        {
            return self.apic_msr(index, value);
        }
        let i = self.cur;
        let model = match self.smp.as_mut() {
            Some(sm) if i > 0 => &mut sm.msrs[i],
            _ => &mut self.m.msrs,
        };
        let a = match value {
            None => model.read(index, now),
            Some(v) => model.write(index, v),
        };
        if !msr::Msrs::known(index) {
            self.unknown(format!(
                "{} MSR {index:#x} (#GP)",
                if value.is_some() { "WRMSR" } else { "RDMSR" }
            ));
        }
        let r = match a {
            msr::Answer::Value(v) => Reply::Msr {
                value: v,
                fault: false,
            },
            msr::Answer::Fault => Reply::Msr {
                value: 0,
                fault: true,
            },
        };
        self.cpu_mut().reply(r);
    }

    /// An access to the running vCPU's local APIC (several vCPUs).
    fn apic_msr(&mut self, index: u32, value: Option<u64>) {
        let (i, now) = (self.cur, self.m.vtime);
        let Some(sm) = self.smp.as_mut() else {
            return;
        };
        let n = sm.n();
        let reply = match value {
            None => match sm.apic[i].rdmsr(index, now) {
                Some(v) => Reply::Msr {
                    value: v,
                    fault: false,
                },
                None => Reply::Msr {
                    value: 0,
                    fault: true,
                },
            },
            Some(v) => match sm.apic[i].wrmsr(index, v, now) {
                crate::apic::Wrote::Done => Reply::Msr {
                    value: 0,
                    fault: false,
                },
                crate::apic::Wrote::Fault => Reply::Msr {
                    value: 0,
                    fault: true,
                },
                crate::apic::Wrote::Unsupported(msg) => {
                    let rip = self.cpu().rip();
                    fatal(3, &format!("{msg} (vCPU {i}, rip {rip:#x})"))
                }
                crate::apic::Wrote::Send(snd) => {
                    for t in crate::smp::targets(snd.dest, i, n) {
                        self.ipi(i, t, snd.kind);
                    }
                    Reply::Msr {
                        value: 0,
                        fault: false,
                    }
                }
            },
        };
        self.cpu_mut().reply(reply);
    }

    /// An IPI of vCPU `from` arrives at vCPU `t`.
    fn ipi(&mut self, from: usize, t: usize, kind: crate::apic::Kind) {
        use crate::apic::Kind;
        if self.trace.is_some() {
            let ex = self.m.exits;
            self.trace_line(&format!(
                "IPI {kind:?} from vCPU {from} to vCPU {t} at exit {ex}"
            ));
        }
        let Some(sm) = self.smp.as_mut() else {
            return;
        };
        match kind {
            Kind::Fixed(v) => sm.apic[t].post(v),
            Kind::Nmi => fatal(
                3,
                &format!("hydo-kvm: an NMI IPI from vCPU {from} to vCPU {t} is not emulated yet"),
            ),
            Kind::Init => {
                if sm.started[t] {
                    fatal(
                        3,
                        &format!(
                            "hydo-kvm: an INIT to vCPU {t}, which already ran (CPU hot-unplug), is not emulated"
                        ),
                    );
                }
                sm.run[t] = Run::WaitSipi;
                sm.apic[t].init();
            }
            Kind::Startup(v) => {
                if sm.run[t] != Run::WaitSipi {
                    return; // a STARTUP to a running vCPU is ignored (Linux sends two)
                }
                sm.run[t] = Run::Ready;
                let base = sm.apic[t].base;
                // the state after INIT and STARTUP: the reset state with CS = V << 8, IP 0
                let mut a = self.cpus[t].save();
                a.regs = crate::abi::kvm_regs {
                    rflags: 0x2,
                    ..crate::abi::kvm_regs::default()
                };
                a.sregs.cs.selector = (v as u16) << 8;
                a.sregs.cs.base = (v as u64) << 12;
                a.sregs.cs.limit = 0xffff;
                a.sregs.apic_base = base;
                self.cpus[t].load(&a);
            }
        }
    }

    // ---------------- the run loop ----------------
    /// Run until `hook` says stop (`STOP_MARKER`) or the guest stops: the stop reason.
    pub fn run_until(&mut self, hook: &mut dyn FnMut(&mut Vmm) -> bool) -> i32 {
        // Milestone 536 (tentative number): the host's time between two calls is not the
        // guest's running; a stretch that a stop interrupted goes on counting from here
        if let Some(t) = self.paused_at.take() {
            self.host_time(t.elapsed());
        }
        let r = self.run_until_stop(hook);
        // the function contracts (Milestone 255): a stop between a contract's hit and its
        // instruction leaves the guest's own state
        self.ct_settle();
        self.paused_at = Some(Instant::now());
        r
    }

    /// Milestone 536 (tentative number): `dt` of the host's own time (its work at a stop, or
    /// between two runs) is no part of the current stretch. Without this the first stretch
    /// after a long stop counted the host's time as the guest's, and its first kick could end
    /// the run as a SPIN that a run without the stop's work (a run that took no snapshot, or a
    /// fresh boot's) did not have.
    fn host_time(&mut self, dt: Duration) {
        self.last_exit = self.last_exit.checked_add(dt).unwrap_or_else(Instant::now);
    }

    fn run_until_stop(&mut self, hook: &mut dyn FnMut(&mut Vmm) -> bool) -> i32 {
        let mut resume = false;
        self.bt_open();
        if self.rw.on {
            self.rw_enter();
        }
        loop {
            if self.m.halted != 0 {
                return STOP_HALT;
            }
            if self.m.exits >= self.max_exits {
                return STOP_LIMIT;
            }
            // Milestone 462 (tentative number): the phase's host time is used up; decided on host
            // time, so it changes no run that ends before it
            if self.deadline.is_some_and(|d| Instant::now() >= d) {
                return STOP_HOST_TIME;
            }
            // Milestone 313: a request of hang= that never completes, waited on long enough
            if self
                .vio
                .hung_for(self.m.vtime)
                .is_some_and(|w| w >= self.vio.hang_limit())
            {
                return STOP_HUNG;
            }
            // a replay of the rewind mode: the host saw these exits' stops already
            let replaying = self.rw.replay_to.is_some_and(|x| self.m.exits <= x);
            if !replaying {
                let n = self.stops;
                let t_hook = Instant::now();
                let marker = hook(self);
                self.ph_add(
                    crate::phases::Part::Host,
                    self.ph.is_some().then_some(t_hook),
                );
                // Milestone 536 (tentative number): the host's work at the stop (a snapshot's
                // file, its checks) is not the stretch's
                self.host_time(t_hook.elapsed());
                if marker {
                    return STOP_MARKER;
                }
                if self.stops != n {
                    self.rw.due = true; // the host may have typed input
                }
                // (not where a kick left the guest: a checkpoint is at a loop top of an exit)
                if self.rw.on
                    && !resume
                    && (self.rw.due || self.m.exits >= self.rw.ck_exits + CK_EVERY)
                {
                    self.rw_checkpoint(resume);
                }
            }
            if !resume {
                if self.smp.is_some() {
                    if let Some(stop) = self.schedule() {
                        return stop;
                    }
                }
                let t_del = self.ph.is_some().then(Instant::now);
                self.deliver();
                self.ph_add(crate::phases::Part::Deliver, t_del);
            }
            // the parking rule (Milestone 464, tentative number): a vCPU at the canonical state
            // of its proven cycle looks before it runs, so that a turn in which it only spins is
            // known to have stored nothing
            let synth = !resume && self.at_parked();
            if !synth {
                // the system-call clock (Milestone 498, tentative number): its breakpoint, and
                // whether a new stretch counts
                self.sc_arm(!resume);
            }
            resume = false;
            if let Some(t) = self.rw.target {
                if !self.rw.armed && self.rw.replay_to == Some(self.m.exits) {
                    // the replay is at the loop top where the counter loop was found: stop at
                    // the loop's canonical instruction
                    self.cpu_mut()
                        .step_to(Some(&crate::spin::Step { at: [t, 0], n: 1 }));
                    self.rw.armed = true;
                }
            }
            if self.m.pv != 0 {
                self.pv_write();
            }
            self.watch.armed.store(true, Ordering::Relaxed);
            let t_run = (self.gaps.on() || self.ph.is_some()).then(Instant::now);
            if !synth {
                let cur = self.cur;
                if let Some(sm) = self.smp.as_mut() {
                    sm.ran(cur);
                }
            }
            let plain = self.ct.is_none() && self.sc.is_none() && self.lc.is_none();
            let e = if synth {
                Exit::Kick
            } else if plain {
                self.cpu_mut().run()
            } else {
                // the function contracts (Milestone 255): a breakpoint's stop is no exit of
                // the guest; the engine reads and the guest goes on
                self.run_ct()
            };
            if let Some(t) = t_run {
                let dt = t.elapsed().as_secs_f64();
                self.gaps.t_run += dt;
                if let Some(ph) = self.ph.as_mut() {
                    let p = if e == Exit::Kick {
                        crate::phases::Part::RunKick
                    } else {
                        crate::phases::Part::RunExit
                    };
                    ph.add(p, dt);
                    // Milestone 564 (tentative number): the last KVM_RUN, by the exit's kind
                    if let Some(k) = crate::phases::Phases::to_part(&e) {
                        let last = if plain { dt } else { ph.last_run.get() };
                        ph.add(k, last);
                    }
                }
            }
            self.watch.armed.store(false, Ordering::Relaxed);
            if let Some(bt) = self.bt.as_mut() {
                bt.account(self.cur);
            }
            if self.rw.armed {
                match e {
                    Exit::Debug => {
                        match self.rw_hit() {
                            Ok(r) => resume = r,
                            Err(s) => return s,
                        }
                        continue;
                    }
                    Exit::Kick => {
                        self.kicks += 1;
                        resume = true;
                        if self.last_exit.elapsed().as_secs_f64() > self.spin_secs {
                            let ex = self.m.exits;
                            self.say(&format!(
                                "hydo-kvm: SPIN: the rewind's replay did not reach the counter loop's canonical instruction in {:.0} s (exit {ex}); this run is invalid",
                                self.spin_secs
                            ));
                            return STOP_SPIN;
                        }
                        continue;
                    }
                    _ => {
                        // the replay made an exit the first run did not make before the loop:
                        // not the same run any more; the exit is handled as any exit
                        let ex = self.m.exits;
                        self.say(&format!(
                            "hydo-kvm: rewind: an exit before the counter loop's canonical instruction (exit {ex}); the loop stays unresolved"
                        ));
                        self.cpu_mut().step_to(None);
                        self.rw.armed = false;
                        self.rw.target = None;
                        self.rw.replay_to = None;
                    }
                }
            }
            if e == Exit::Kick {
                // not an exit of the guest: nothing changed in it
                self.kicks += 1;
                resume = true;
                if self.gaps.on() {
                    self.gaps.kicks += 1;
                    if self.gaps.s0.is_none() {
                        let k = self.cpu().kvm_stats();
                        self.gaps.s0 = Some((Instant::now(), crate::gaps::Sample::take(k)));
                    }
                }
                if self.trace_unknown && self.spin_rips.len() < 16 {
                    let rip = self.cpu().rip();
                    self.spin_rips.push(rip);
                }
                let wall = self.last_exit.elapsed().as_secs_f64();
                if !synth
                    && (self.free_secs() > self.spin_secs || wall > SPIN_WALL * self.spin_secs)
                {
                    let (rip, free) = (self.cpu().rip(), self.free_secs());
                    // Milestone 471 (tentative number): a stretch without an exit after a crawl
                    // is the crawl's effect; the watcher's line names it first
                    if let Some(l) = self.crawl.spin_cause() {
                        self.say(&l);
                    }
                    self.say(&format!(
                        "hydo-kvm: SPIN: no VM exit for {free:.2} s of the guest's own running ({wall:.2} s of host time) at exit {}, rip {rip:#x} -- \
                         the guest loops without exits; this run is not deterministic from here and is invalid",
                        self.m.exits
                    ));
                    if self.trace_unknown {
                        let d = self.spin_report();
                        self.say(&d);
                    }
                    self.trace_vcpus();
                    self.gap_end("SPIN");
                    // Milestone 514 (tentative number): a loop of user code gets its address, so
                    // that the host can run the schedule again with the loop clock there
                    if let Some(at) = self.loop_find() {
                        // Milestone 517 (tentative number): the loop search goes on with the
                        // loop clock at the loop, to find the next one in this same run
                        if self.loop_add(at) {
                            let ex = self.m.exits;
                            self.say(&format!(
                                "hydo-kvm: SPIN: the thread loops in user code at {at:#x} without a system call (exit {ex}); \
                                 the loop search counts there from now on and goes on to the next loop (this run is invalid; \
                                 the host runs the schedule again with every loop it finds in loop=)"
                            ));
                            continue;
                        }
                        if !self.loops_found.contains(&at) {
                            self.loops_found.push(at);
                        }
                        if self.lc.as_ref().is_some_and(|l| l.has(at)) && !self.loop_at(at) {
                            // Milestone 557 (tentative number): loop= names it, but the debug
                            // registers held the process's other addresses
                            let held = crate::loops::hex_list(&self.lc_active);
                            let how = if self.loop_room {
                                "the process maps more addresses than the debug registers hold"
                            } else {
                                "HYDO_KVM_LOOP_ROOM=1 (on from the epoch 12) gives a process three addresses"
                            };
                            self.say(&format!(
                                "hydo-kvm: SPIN: loop= names {at:#x}, but the debug registers held the loop clock's other addresses \
                                 of this process ({held}), so its arrivals were not counted; {how}"
                            ));
                        }
                        self.say(&format!(
                            "hydo-kvm: SPIN: the thread loops in user code at {at:#x} without a system call; \
                             the host can run the schedule again with loop={at:x}, which lets the guest's clock move there"
                        ));
                        return STOP_SPIN_LOOP;
                    }
                    return STOP_SPIN;
                }
                // Milestone 452 (tentative number): a guest clock that crawls while the guest
                // computes between exits gets a line, and in the end a SPIN that names it
                if self.crawl.on() && !synth {
                    let rip = self.cpu().rip();
                    self.crawl.kick(rip);
                    match self.crawl.look(self.free_secs(), self.m.vtime, self.step) {
                        crate::crawl::Look::Fine => {}
                        crate::crawl::Look::Note(l) => self.say(&l),
                        crate::crawl::Look::Stop(l) => {
                            self.say(&l);
                            self.trace_vcpus();
                            self.gap_end("SPIN");
                            return STOP_SPIN;
                        }
                    }
                }
                // the branch tick (Milestone 274): a count that advances is the tick's
                if self.bt.is_some() && self.bt_period.is_some() {
                    match self.bt_kick() {
                        BtKick::Observe => {}
                        BtKick::Advancing => continue,
                        BtKick::Stop(s) => return s,
                        BtKick::Exit(e) => {
                            self.set_wait(self.spin_look);
                            self.gap_end("an exit while stepping to the branch tick");
                            self.wc_take();
                            self.new_stretch();
                            self.spin_rips.clear();
                            if let Some(s) = self.exit(e) {
                                return s;
                            }
                            resume = false;
                            continue;
                        }
                        BtKick::Landed => {
                            if let Some(s) = self.bt_tick() {
                                return s;
                            }
                            resume = false;
                            continue;
                        }
                    }
                }
                // Milestone 564 (tentative number): a guest that counted clock reads or system
                // calls in the clock page since the last kick runs on. Every pass of a loop that
                // reads the clock stores into the page, so no look can prove a cycle of it, and
                // the read at the end of its room is an exit.
                if !synth && self.pv_moved() {
                    continue;
                }
                // the spin observer (crate::spin): is this a provable cycle?
                let t_obs = Instant::now();
                let bt0 = self.bt_count();
                let mut seen = self.observe();
                let dt = t_obs.elapsed().as_secs_f64();
                if let Some(ph) = self.ph.as_mut() {
                    ph.add(crate::phases::Part::Look, dt);
                }
                self.look_secs += dt;
                self.gaps.t_obs += dt;
                self.gaps.looks += 1;
                if self.lc.is_some() && matches!(seen, crate::spin::Outcome::Counter(Some(_))) {
                    // the loop clock (Milestone 514, tentative number): the rewind mode's
                    // breakpoint does not fit beside its own; a loop that never ends is named at
                    // its SPIN and goes into loop=
                    seen = crate::spin::Outcome::GaveUp;
                }
                if synth && matches!(seen, crate::spin::Outcome::Counter(_)) {
                    // a look before the vCPU ran: a counter loop is not proven to last (the
                    // kick's look after free running decides it, as before)
                    seen = crate::spin::Outcome::GaveUp;
                }
                let by_regs = seen == crate::spin::Outcome::Resolved;
                if seen == crate::spin::Outcome::GaveUp && self.spin_state && !synth {
                    let cur = self.cur;
                    if let Some(sm) = self.smp.as_mut() {
                        sm.ran(cur); // the full-state look runs the guest, which stores
                    }
                    // HYDO_KVM_SPIN_STATE: a loop that stores, when the whole machine repeats
                    let t_state = Instant::now();
                    seen = self.observe_state();
                    let dt = t_state.elapsed().as_secs_f64();
                    if let Some(ph) = self.ph.as_mut() {
                        ph.add(crate::phases::Part::State, dt);
                    }
                    self.look_secs += dt;
                    self.gaps.t_state += dt;
                    self.gaps.states += 1;
                }
                if self.bt_period.is_some()
                    && bt0 != self.bt_count()
                    && !matches!(
                        seen,
                        crate::spin::Outcome::Exit(_) | crate::spin::Outcome::GaveUp
                    )
                {
                    // the branch tick: a loop whose passes count branches is the tick's, which
                    // comes at a count fixed by the guest; the observer's look is only running
                    seen = crate::spin::Outcome::GaveUp;
                }
                if self.trace.is_some() {
                    let (ex, rip, cur, v) =
                        (self.m.exits, self.cpu().rip(), self.cur, self.m.vtime);
                    let runs = self
                        .smp
                        .as_ref()
                        .map(|sm| format!("{:?}", sm.run))
                        .unwrap_or_default();
                    let sc = self
                        .sc
                        .as_ref()
                        .map(|s| format!(" sc {} of {}", s.n, s.hits))
                        .unwrap_or_default();
                    self.trace_line(&format!(
                        "{ex} LOOK vCPU {cur} {seen:?} rip {rip:x} vtime {v} {runs} look {dt:.4}{sc}"
                    ));
                }
                match seen {
                    crate::spin::Outcome::Resolved => {
                        self.m.n_spin += 1;
                        self.set_wait(self.spin_look);
                        self.gap_end("a cycle resolved");
                        self.new_stretch();
                        if by_regs {
                            let (cur, r, cr3) = (self.cur, self.cpu().regs(), self.cpu().cr3());
                            if let Some(sm) = self.smp.as_mut() {
                                sm.park(cur, crate::spin::state_hash(&r), cr3);
                            }
                        }
                        let mut stuck = false;
                        if self.smp.is_some() && self.others_runnable() {
                            if self.others_progress() {
                                // the loop waits for another vCPU: the turn ends at its
                                // canonical state, which the guest alone fixes
                                self.end_turn();
                                resume = false;
                                continue;
                            }
                            // the parking rule: every vCPU that can run spins in a proven cycle
                            // over memory no vCPU changed since; only an interrupt ends one
                            stuck = true;
                            if self.trace.is_some() {
                                let (ex, v, cur) = (self.m.exits, self.m.vtime, self.cur);
                                self.trace_line(&format!(
                                    "{ex} PARKED all vCPUs that can run, at vCPU {cur}, vtime {v}"
                                ));
                            }
                        }
                        if !stuck && self.smp.is_some() && self.cpu().regs().rflags & (1 << 9) == 0
                        {
                            // no other vCPU can run and this one cannot take an interrupt
                            let rip = self.cpu().rip();
                            self.say(&format!(
                                "hydo-kvm: spin: a proven cycle with interrupts off and no other vCPU to run (deadlock) at rip {rip:#x}"
                            ));
                            return STOP_IDLE;
                        }
                        let next = self.next_event();
                        if next > self.m.vtime {
                            if let Some(ph) = self.ph.as_mut() {
                                ph.jump_ns += next - self.m.vtime;
                            }
                            self.m.vtime = next; // as at an idle HLT
                        } else if stuck {
                            let rip = self.cpu().rip();
                            self.say(&format!(
                                "hydo-kvm: spin: every vCPU that can run is in a proven cycle and no event can end one (deadlock) at rip {rip:#x}"
                            ));
                            return STOP_IDLE;
                        } else if self.irq_pending().is_none() {
                            // nothing armed, or an event that is due but cannot interrupt (its
                            // line masked or in service): nothing can end the cycle
                            let rip = self.cpu().rip();
                            self.say(&format!(
                                "hydo-kvm: spin: a proven cycle that no interrupt can end (deadlock) at rip {rip:#x}"
                            ));
                            return STOP_IDLE;
                        }
                        resume = false;
                    }
                    crate::spin::Outcome::Deadlock | crate::spin::Outcome::Counter(None) => {
                        let rip = self.cpu().rip();
                        self.say(&format!(
                            "hydo-kvm: spin: a proven cycle with interrupts off (deadlock) at rip {rip:#x}"
                        ));
                        return STOP_IDLE;
                    }
                    crate::spin::Outcome::Counter(Some(canon)) => {
                        self.rw.proven += 1;
                        if !self.rw.on || !self.rw.valid || self.rw.ck.is_none() {
                            let (rip, ex) = (self.cpu().rip(), self.m.exits);
                            self.say(&format!(
                                "hydo-kvm: SPIN: a counter loop (proven infinite) at rip {rip:#x}, exit {ex} -- \
                                 only the rewind mode (spin=rewind) resolves it; this run is invalid"
                            ));
                            return STOP_SPIN_COUNTER;
                        }
                        if self.rw.replay_to.is_some() {
                            // a replay found a loop the first run did not: never expected
                            let ex = self.m.exits;
                            self.say(&format!(
                                "hydo-kvm: rewind: a counter loop found while replaying (exit {ex}); this run is invalid"
                            ));
                            return STOP_SPIN;
                        }
                        resume = self.rw_rewind(canon);
                    }
                    crate::spin::Outcome::GaveUp => {
                        if !synth {
                            let w = (self.wait() * 2.0).min(self.spin_secs / 4.0);
                            self.set_wait(w);
                        }
                    }
                    crate::spin::Outcome::Exit(e) => {
                        let cur = self.cur;
                        if let Some(sm) = self.smp.as_mut() {
                            sm.ran(cur);
                        }
                        self.set_wait(self.spin_look);
                        self.gap_end("an exit while observing");
                        self.wc_take();
                        self.new_stretch();
                        self.spin_rips.clear();
                        if let Some(s) = self.exit(e) {
                            return s;
                        }
                        resume = false;
                    }
                }
                continue;
            }
            if self.wait() != self.spin_look {
                self.set_wait(self.spin_look);
            }
            if self.gaps.on() {
                self.gap_end("an exit");
            }
            self.wc_take();
            self.new_stretch();
            self.spin_rips.clear();
            if let Some(s) = self.exit(e) {
                return s;
            }
        }
    }

    // ---------------- the rewind mode ----------------
    /// Turn the rewind mode on or off (a run's phases, `spin=rewind`).
    pub fn set_rewind(&mut self, on: bool) {
        if self.rw.on == on || (on && self.smp.is_some()) {
            // several vCPUs: no rewind mode yet (a counter loop ends the run as a SPIN)
            return;
        }
        if !on {
            if self.rw.valid {
                self.cpu_mut().dirty_log(false);
            }
            let st = (
                self.rw.proven,
                self.rw.resolved,
                self.rw.checkpoints,
                self.rw.replayed_exits,
            );
            self.rw = Rewind::default();
            (
                self.rw.proven,
                self.rw.resolved,
                self.rw.checkpoints,
                self.rw.replayed_exits,
            ) = st;
            return;
        }
        self.rw.on = true;
    }

    /// At the start of `run_until` in the rewind mode: the dirty-page log on and RAM's copy equal
    /// to RAM (when a restore made them invalid), and a checkpoint due.
    fn rw_enter(&mut self) {
        if !self.rw.valid {
            self.cpu_mut().dirty_log(true);
            let mut sh = match self.rw.shadow.take() {
                Some(m) => m,
                None => match Mem::anon(self.ram.len()) {
                    Ok(m) => m,
                    Err(e) => fatal(1, &format!("hydo-kvm: the rewind mode's copy of RAM: {e}")),
                },
            };
            if let Some(b) = &self.base {
                if let Err(e) = sh.map_base(b) {
                    fatal(1, &format!("hydo-kvm: the rewind mode's copy of RAM: {e}"));
                }
            } else {
                sh.bytes_mut().fill(0);
            }
            for k in self.ram.private_pages(self.base.as_deref()) {
                let k = k as usize;
                sh.bytes_mut()[k * PAGE..(k + 1) * PAGE].copy_from_slice(self.ram.page(k));
            }
            self.rw.shadow = Some(sh);
            self.rw.dev_dirty.clear();
            self.rw.valid = true;
        }
        self.rw.due = true;
    }

    /// The pages written since the last checkpoint (KVM's log and the devices'), sorted, once
    /// each; both logs start afresh.
    fn rw_dirty(&mut self) -> Vec<u64> {
        let mut d = std::mem::take(&mut self.rw.dev_dirty);
        self.cpu_mut().take_dirty(&mut d);
        d.sort_unstable();
        d.dedup();
        let n = (self.ram.len() / PAGE) as u64;
        d.retain(|&p| p < n);
        d
    }

    /// A checkpoint at this loop top (after the stop hook, before the interrupt decision).
    fn rw_checkpoint(&mut self, resume: bool) {
        let d = self.rw_dirty();
        if let Some(sh) = self.rw.shadow.as_mut() {
            let live = self.ram.bytes();
            for &p in &d {
                let o = p as usize * PAGE;
                sh.bytes_mut()[o..o + PAGE].copy_from_slice(&live[o..o + PAGE]);
            }
        }
        let ck = Ck {
            cpu: self.cpu().save(),
            flags: self.cpu().run_flags(),
            m: self.m,
            vio: self.vio.attached().then(|| self.vio.save()),
            vs: self.vio.vs,
            tj: self.tj,
            pct: self.pct,
            rx: self.rx.clone(),
            resume,
            ct: self.ct.as_ref().map(|c| c.mark()),
        };
        self.rw.ck = Some(Box::new(ck));
        self.rw.ck_exits = self.m.exits;
        self.rw.due = false;
        self.rw.checkpoints += 1;
    }

    /// Back to the checkpoint, to replay up to this exit count and stop at `canon` there: the
    /// loop top's `resume`.
    fn rw_rewind(&mut self, canon: u64) -> bool {
        let x = self.m.exits;
        let d = self.rw_dirty();
        if let Some(sh) = self.rw.shadow.as_ref() {
            let live = self.ram.bytes_mut();
            for &p in &d {
                let o = p as usize * PAGE;
                live[o..o + PAGE].copy_from_slice(&sh.bytes()[o..o + PAGE]);
            }
        }
        let ck = self.rw.ck.take().expect("a checkpoint");
        self.fresh_vm();
        self.cpu_mut().dirty_log(true);
        self.cpu_mut().load(&ck.cpu);
        self.cpu_mut().set_run_flags(ck.flags);
        if let (Some(ct), Some(m)) = (self.ct.as_mut(), ck.ct.as_ref()) {
            // the replay records the calls after the checkpoint again
            ct.rewind(m);
        }
        self.m = ck.m;
        self.pv_restored();
        if let Some(v) = &ck.vio {
            self.vio.restore(v);
        }
        self.vio.vs = ck.vs;
        self.tj = ck.tj;
        self.pct = ck.pct;
        // the replay fires the points after the checkpoint again: their records go too
        if let Some(l) = self.pct_log.as_mut() {
            l.retain(|r| r.exit <= ck.m.exits);
        }
        self.rx = ck.rx.clone();
        let resume = ck.resume;
        self.rw.ck = Some(ck);
        self.rw.replayed_exits += x - self.m.exits;
        self.rw.replay_to = Some(x);
        self.rw.target = Some(canon);
        self.rw.armed = false;
        self.set_wait(self.spin_look);
        self.new_stretch();
        if let Some(bt) = self.bt.as_mut() {
            bt.reset_all(); // the checkpoint is at an exit: every count since an exit is 0
        }
        if self.trace.is_some() {
            let from = self.m.exits;
            if let Some(t) = &mut self.trace {
                let _ = writeln!(
                    t,
                    "REWIND a counter loop at exit {x}: back to exit {from}, canonical rip {canon:x}"
                );
            }
        }
        resume
    }

    /// The replay reached the canonical instruction (it has not executed): deliver as at an idle
    /// HLT when interrupts are on; else run on to the next arrival. Ok(resume), or the stop.
    fn rw_hit(&mut self) -> Result<bool, i32> {
        let t = self.rw.target.expect("a target");
        if self.cpu().regs().rflags & (1 << 9) == 0 {
            // interrupts off here (the way to the loop passes it): on to the next arrival
            self.cpu_mut()
                .step_to(Some(&crate::spin::Step { at: [t, 0], n: 1 }));
            return Ok(true);
        }
        self.cpu_mut().step_to(None);
        self.rw.armed = false;
        self.rw.target = None;
        self.rw.replay_to = None;
        self.rw.resolved += 1;
        self.rw.due = true;
        self.m.n_spin += 1;
        self.set_wait(self.spin_look);
        self.new_stretch();
        let next = self.next_event();
        if next > self.m.vtime {
            self.m.vtime = next;
        } else if self.irq_pending().is_none() {
            self.say(&format!(
                "hydo-kvm: spin: a counter loop that no interrupt can end (deadlock) at rip {t:#x}"
            ));
            return Err(STOP_IDLE);
        }
        Ok(false)
    }

    /// The console's strings (Milestone 569, tentative number): the first `n` bytes of the clock
    /// page's console area go to the console, as `n` writes of the 16550's register would.
    fn cons_write(&mut self, n: u64) {
        let a = self.m.pv + PV_CONS;
        if !self.m.pv.is_multiple_of(PAGE as u64) || n > PV_CONS_LEN {
            self.unknown(format!("console strings of {n} bytes at {a:#x}"));
            return;
        }
        let (a, n) = (a as usize, n as usize);
        let b = self.ram.bytes()[a..a + n].to_vec();
        for c in b {
            self.console_put(c);
        }
        self.cons_writes += 1;
        self.cons_bytes += n as u64;
        if let Some(ph) = self.ph.as_ref() {
            ph.cons(n as u64);
        }
    }

    /// The typed input (Milestone 569, tentative number): up to [`PV_RX_LEN`] bytes of the
    /// receive queue go to the clock page's receive area, as as many reads of the 16550's
    /// receive register would take them; the count is the IN's value.
    fn cons_read(&mut self) -> u64 {
        if !self.m.pv.is_multiple_of(PAGE as u64) {
            self.unknown(format!("typed input for a clock page at {:#x}", self.m.pv));
            return 0;
        }
        let n = (self.rx.len() as u64).min(PV_RX_LEN) as usize;
        let a = (self.m.pv + PV_RX) as usize;
        for i in 0..n {
            let c = self.rx.pop();
            self.ram.bytes_mut()[a + i] = c;
        }
        if n != 0 && self.rw.on {
            // the rewind mode copies back the pages the engine wrote, as the devices'
            self.rw.dev_dirty.push(a as u64 / PAGE as u64);
        }
        self.cons_reads += 1;
        self.cons_rx_bytes += n as u64;
        if let Some(ph) = self.ph.as_ref() {
            ph.cons_rx(n as u64);
        }
        n as u64
    }

    /// The clock page (Milestone 564, tentative number): the guest registers it at its boot.
    fn pv_register(&mut self, gpa: u64) {
        // in the RAM below the devices, inside one page (the RAM buffer's offset is the address)
        let end = gpa.wrapping_add(PV_LEN);
        let low = self.ram_size.min(RAM_LOW_TOP);
        if gpa == 0
            || !gpa.is_multiple_of(8)
            || end > low
            || gpa / PAGE as u64 != (end - 1) / PAGE as u64
        {
            self.unknown(format!("a clock page at {gpa:#x}"));
            return;
        }
        self.m.pv = gpa;
        let (k, _) = self.pv_sys.unwrap_or((u64::MAX, 1));
        for (off, v) in [
            (PV_NOW, 0),
            (PV_ROOM, 0),
            (PV_READS, 0),
            (PV_SYS, 0),
            (PV_STEP, self.step),
            (PV_SYS_K, k),
        ] {
            self.pv_put(off, v);
        }
        self.pv_restored();
        self.say(&format!(
            "hydo-kvm: the clock page at {gpa:#x}: the guest counts its clock reads and system calls in memory"
        ));
    }

    fn pv_get(&self, off: u64) -> u64 {
        let a = (self.m.pv + off) as usize;
        u64::from_le_bytes(self.ram.bytes()[a..a + 8].try_into().expect("8 bytes"))
    }

    fn pv_put(&mut self, off: u64, v: u64) {
        let a = (self.m.pv + off) as usize;
        self.ram.bytes_mut()[a..a + 8].copy_from_slice(&v.to_le_bytes());
        if self.rw.on {
            // the rewind mode copies back the pages the engine wrote, as the devices'
            self.rw.dev_dirty.push(a as u64 / PAGE as u64);
        }
    }

    /// After a restore or a rewind (and at the registration): the page needs its clock and
    /// room, and the system-call clock's breakpoint goes out while the page counts the calls
    /// (and comes back for a machine from before the registration).
    fn pv_restored(&mut self) {
        self.pv_due = true;
        if self.m.pv != 0 {
            if self.pv_sc_saved.is_none() && !self.sc_by_search {
                if let Some(sc) = self.sc.take() {
                    if self.lc.is_some() {
                        // the loop clock chooses its addresses at every system call: the
                        // breakpoint stays, without events
                        let mut s = sc.clone();
                        s.k = u64::MAX;
                        self.sc = Some(s);
                    }
                    self.pv_sc_saved = Some(sc);
                    // the breakpoint at the system-call entry goes out of the running vCPU too,
                    // before its next run (the registration's OUT is not completed yet)
                    self.pv_bps = true;
                }
            }
        } else if let Some(sc) = self.pv_sc_saved.take() {
            self.sc = Some(sc);
        }
    }

    /// At a real exit, before it is counted: the reads the guest made in memory since the last
    /// exit count as exits, one step each, and its count of system calls starts again.
    fn pv_fold(&mut self) {
        if self.m.pv == 0 {
            return;
        }
        self.pv_due = true;
        self.pv_kick_seen = (0, 0);
        let reads = self.pv_get(PV_READS);
        if reads != 0 {
            self.pv_put(PV_READS, 0);
            self.pv_reads += reads;
            self.m.n_clock += reads;
            self.m.exits += reads;
            self.m.vtime = self.m.vtime.wrapping_add(self.step.wrapping_mul(reads));
            self.watch.exits.fetch_add(reads, Ordering::Relaxed);
        }
        if self.pv_get(PV_SYS) != 0 {
            self.pv_put(PV_SYS, 0);
        }
    }

    /// At a kick: whether the guest's counts in the clock page moved since the last kick or exit
    /// (the observer's choice only: a look changes nothing in a run that it does not resolve).
    fn pv_moved(&mut self) -> bool {
        if self.m.pv == 0 {
            return false;
        }
        let now = (self.pv_get(PV_READS), self.pv_get(PV_SYS));
        let moved = now != self.pv_kick_seen;
        self.pv_kick_seen = now;
        if moved {
            self.pv_kicks_run_on += 1;
        }
        moved
    }

    /// Before the guest runs: the clock, and the reads that may stay in memory before the
    /// next must be an exit. Written only after an exit or a jump of the clock, never after a
    /// kick alone, so the values depend on the guest's state at exits only.
    fn pv_write(&mut self) {
        if std::mem::take(&mut self.pv_bps) {
            let b = self.clock_bps();
            for i in 0..self.cpus.len() {
                self.cpus[i].set_contract_bps(&b);
            }
        }
        let at = (self.m.vtime, self.m.exits);
        if !self.pv_due && at == self.pv_at {
            return;
        }
        self.pv_due = false;
        self.pv_at = at;
        let now = self.m.vtime;
        let mut room = PV_ROOM_MAX;
        let next = self.next_event();
        if next != 0 {
            // the n-th read gives now + n * step; the first that reaches `next` is an exit
            room = room.min(next.saturating_sub(now).saturating_sub(1) / self.step.max(1));
        }
        if self.pct.on && self.pct.next < self.pct.n {
            // the read whose count is a preemption point is an exit
            let p = self.pct.pt[self.pct.next as usize];
            room = room.min(p.saturating_sub(self.m.exits).saturating_sub(1));
        }
        room = room.min(
            self.max_exits
                .saturating_sub(self.m.exits)
                .saturating_sub(1),
        );
        self.pv_put(PV_NOW, now);
        self.pv_put(PV_ROOM, room);
    }

    /// Count one exit (the clock) and trace it.
    fn count(&mut self, e: &Exit) {
        self.pv_fold();
        self.watch.exits.fetch_add(1, Ordering::Relaxed);
        self.m.exits += 1;
        if let Some(sm) = self.smp.as_mut() {
            sm.count();
        }
        // the system-call clock's event moves the clock a step per system call of its batch
        let steps = match (e, self.sc.as_ref(), self.lc.as_ref()) {
            (Exit::SysClock, Some(sc), _) => sc.steps,
            (Exit::LoopClock, _, Some(lc)) => lc.steps,
            (
                Exit::Io {
                    port: PORT_SYSCLOCK,
                    out: true,
                    ..
                },
                _,
                _,
            ) if self.m.pv != 0 => self.pv_sys.map_or(1, |s| s.1),
            _ => 1,
        };
        if let Some(sc) = self.sc.as_mut() {
            sc.reset();
        }
        if let Some(lc) = self.lc.as_mut() {
            lc.reset();
        }
        self.m.vtime = self.m.vtime.wrapping_add(self.step.wrapping_mul(steps));
        self.pct_at_exit();
        if self.bw.counts(self.m.exits) {
            self.budget_exit(e);
        }
        if self.trace.is_some() {
            let (ex, rip) = (self.m.exits, self.cpu().rip());
            let line = match e {
                Exit::Io {
                    port, out, count, ..
                } => format!(
                    "{ex} io {} {port:#x} x{count} {rip:x}",
                    if *out { "out" } else { "in" }
                ),
                Exit::Mmio { addr, write, .. } => format!(
                    "{ex} mmio {} {addr:#x} {rip:x}",
                    if *write { "w" } else { "r" }
                ),
                Exit::RdMsr { index } => format!("{ex} rdmsr {index:#x} {rip:x}"),
                Exit::WrMsr { index, value } => {
                    format!("{ex} wrmsr {index:#x}={value:#x} {rip:x}")
                }
                other => format!("{ex} {other:?} {rip:x}"),
            };
            self.trace_line(&line);
        }
    }

    /// Milestone 484 (tentative number): one exit in the window of the phase's last exits
    /// ([`hydo_engine_proto::budget::Window`]): its kind, the guest's address and mode, and
    /// whether the timer's interrupt was due and not taken (one vCPU; with several the count of
    /// timer interrupts taken tells it). It only reads the vCPU.
    fn budget_exit(&mut self, e: &Exit) {
        let kind = match e {
            Exit::Io { port, .. } => match *port {
                PORT_CLOCK | PORT_WALL => "counter",
                0x5e0..=0x5ff => "pio-hydo",
                0x3f8..=0x3ff => "pio-serial",
                0x40..=0x43 => "pio-pit",
                0x20 | 0x21 | 0xa0 | 0xa1 => "pio-pic",
                0x70 | 0x71 => "pio-cmos",
                _ => "pio",
            },
            Exit::Mmio { addr, .. } => match *addr {
                0xfee0_0000..=0xfee0_0fff => "lapic",
                0xfec0_0000..=0xfec0_0fff => "ioapic",
                a if (VIRTIO_BASE..VIRTIO_BASE + 0x10_0000).contains(&a) => "virtio",
                _ => "mmio",
            },
            Exit::RdMsr { .. } | Exit::WrMsr { .. } => "msr",
            Exit::Hlt => "hlt",
            Exit::IrqWindow => "window",
            _ => "other",
        };
        let rip = self.cpu().rip();
        let due = self.smp.is_none() && self.m.timer_armed != 0 && self.m.vtime >= self.timer_due();
        let (ex, now) = (self.m.exits, self.m.vtime);
        self.bw
            .exit(ex, now, kind, rip, rip >= 0xffff_8000_0000_0000, due);
    }

    /// Milestone 484 (tentative number): the summary of the phase's last exits, at its end.
    pub fn budget_summary(&self, phase: &str) -> hydo_engine_proto::budget::Summary {
        self.bw.summary(phase, self.m.vtime)
    }

    /// Handle one exit of the guest (and the exits its instruction's completion needs): Some(stop)
    /// when the run ends here.
    fn exit(&mut self, first: Exit) -> Option<i32> {
        let mut e = first;
        loop {
            if matches!(e, Exit::Kick | Exit::Debug | Exit::Contract(_)) {
                return None; // not an exit of the guest
            }
            self.count(&e);
            let t_ex = self.ph.is_some().then(Instant::now);
            let part = match &e {
                Exit::Io { port, .. } => crate::phases::Phases::port_part(*port),
                Exit::Mmio { .. } => crate::phases::Part::Mmio,
                Exit::RdMsr { .. } | Exit::WrMsr { .. } => crate::phases::Part::Msr,
                Exit::Hlt => crate::phases::Part::Hlt,
                _ => crate::phases::Part::Window,
            };
            match e {
                Exit::Io {
                    port,
                    size,
                    out,
                    count,
                    data,
                } => self.handle_io(port, size, out, count, &data),
                Exit::Mmio {
                    addr,
                    len,
                    write,
                    data,
                } => self.handle_mmio(addr, len, write, data),
                Exit::RdMsr { index } => self.handle_msr(index, None),
                Exit::WrMsr { index, value } => self.handle_msr(index, Some(value)),
                Exit::Hlt => {
                    let r = self.idle();
                    self.ph_add(part, t_ex);
                    return r;
                }
                Exit::IrqWindow => {
                    self.m.n_window += 1;
                    self.ph_add(part, t_ex);
                    return None;
                }
                Exit::Shutdown => {
                    self.m.halted = 3;
                    return Some(STOP_HALT);
                }
                Exit::Kick | Exit::Debug | Exit::Contract(_) => return None,
                Exit::SysClock => {
                    // counted above: the clock moved; the interrupt rule runs at the loop top
                    if let Some(sc) = self.sc.as_mut() {
                        sc.events += 1;
                    }
                    self.ph_add(part, t_ex);
                    return None;
                }
                Exit::LoopClock => {
                    // the loop clock's event (Milestone 514, tentative number): as above
                    if let Some(lc) = self.lc.as_mut() {
                        lc.events += 1;
                    }
                    self.ph_add(part, t_ex);
                    return None;
                }
                Exit::Fail(msg) => {
                    let rip = self.cpu().rip();
                    fatal(
                        3,
                        &format!(
                            "hydo-kvm: {msg} after {} exits (rip {rip:#x})",
                            self.m.exits
                        ),
                    )
                }
            }
            self.ph_add(part, t_ex);
            // finish the instruction before anything else looks at the guest
            let t_c = self.ph.is_some().then(Instant::now);
            let next = self.cpu_mut().complete();
            self.ph_add(crate::phases::Part::Complete, t_c);
            match next {
                None => return None,
                Some(next) => e = next,
            }
        }
    }

    /// The system-call clock ([`crate::syscalls`]) before a run: the guest kernel's entry, once
    /// it has set `LSTAR`, in the vCPU's debug registers; at the start of a stretch (`fresh`, not
    /// a run that goes on after a kick) whether the breakpoint is in, so that the stretch counts.
    fn sc_arm(&mut self, fresh: bool) {
        if self.sc.as_ref().is_some_and(|s| s.entry.is_none()) {
            // the kernel sets it once at boot, long before its first process makes a call
            let lstar = self
                .cpu()
                .save()
                .msrs
                .iter()
                .find(|m| m.0 == crate::msr::IA32_LSTAR)
                .map(|m| m.1)
                .filter(|&a| a != 0);
            if let Some(at) = lstar {
                if let Some(sc) = self.sc.as_mut() {
                    sc.entry = Some(at);
                }
                let (k, st) = self.sc.as_ref().map_or((0, 0), |s| (s.k, s.steps));
                self.say(&format!(
                    "hydo-kvm: the system-call clock: every {k}th system call without an exit moves the clock by {st} steps (entry {at:#x})"
                ));
            }
        }
        if fresh {
            // the loop clock: the addresses the current process maps, chosen at every exit
            self.lc_choose();
        }
        let bps = self.clock_bps();
        if bps.is_empty() {
            return;
        }
        self.cpu_mut().set_contract_bps(&bps);
        if fresh {
            let on = self.cpu().contract_bps_in();
            if let Some(sc) = self.sc.as_mut() {
                sc.armed = on && sc.entry.is_some();
            }
            // the loop clock (Milestone 514, tentative number): the same breakpoints' stretch
            if let Some(lc) = self.lc.as_mut() {
                lc.armed = on;
            }
        }
    }

    /// Milestone 514 (tentative number): where the engine ends a run as a SPIN, the address of the
    /// loop of user code that the vCPU runs ([`crate::loops::canonical`]), or None (the vCPU is in
    /// the guest kernel, cannot be stepped, or makes an exit). The trap-flag steps change the
    /// guest; the run ends here, and it is not reported.
    fn loop_find(&mut self) -> Option<u64> {
        /// steps at most ([`crate::loops::FIND_STEPS`])
        const STEPS: usize = crate::loops::FIND_STEPS;
        if !crate::loops::is_user(self.cpu().rip())
            || !self.cpu().can_single_step()
            || self.ct.is_some()
            || self.bt.is_some()
        {
            return None;
        }
        let t0 = Instant::now();
        let mut steps: Vec<(u64, u64)> = Vec::with_capacity(4096);
        let mut exited = false;
        self.cpu_mut().single_step(true);
        while steps.len() < STEPS && t0.elapsed().as_secs_f64() < 10.0 {
            let r = self.cpu().regs();
            steps.push((r.rip, r.rsp));
            if steps.len().is_multiple_of(8192) && crate::loops::enough(&steps) {
                break;
            }
            match self.run_ct() {
                Exit::Debug | Exit::Kick => {}
                _ => {
                    // an exit: the stretch ends by itself, so it was no loop that waits
                    exited = true;
                    break;
                }
            }
        }
        self.cpu_mut().single_step(false);
        let at = if exited {
            None
        } else {
            crate::loops::canonical(&steps, &|_| true)
        };
        if self.trace.is_some() {
            let ex = self.m.exits;
            self.trace_line(&format!(
                "LOOP-FIND at exit {ex}: {} steps in {:.2} s, outer frame {:?}, found {:?}",
                steps.len(),
                t0.elapsed().as_secs_f64(),
                crate::loops::outer_frame(&steps),
                at.map(|a| format!("{a:#x}"))
            ));
        }
        at
    }

    /// Milestone 517 (tentative number): the loop search's step at a loop `at` that a SPIN found
    /// ([`VmOpts::loop_search`]). The loop clock gets the address and counts there from this
    /// point on; the SPIN's timer starts again, and the run goes on. False: no search (off, the
    /// debug registers are the contracts' or the branch tick's), or the address is in the loop
    /// clock already or there is no room: the SPIN ends the run.
    fn loop_add(&mut self, at: u64) -> bool {
        if !self.loop_search || self.ct.is_some() || self.bt.is_some() || self.rw.on {
            return false;
        }
        match self.lc.as_mut() {
            Some(lc) => {
                if !lc.add(at) {
                    return false;
                }
            }
            None => {
                let (k, st) = (crate::syscalls::DEFAULT_K, crate::syscalls::DEFAULT_STEPS);
                self.lc = Some(crate::loops::LoopClock::new(&[at], k, st));
            }
        }
        if self.sc.is_none() {
            // the choice at every system call, as when loop= was there from the start
            self.sc = Some(crate::syscalls::SysClock::new(u64::MAX, 1));
            self.sc_by_search = true;
        }
        self.loops_found.push(at);
        self.lc_choose();
        let b = self.clock_bps();
        self.cpu_mut().set_contract_bps(&b);
        let on = self.cpu().contract_bps_in();
        self.new_stretch();
        if let Some(lc) = self.lc.as_mut() {
            lc.armed = on;
        }
        true
    }

    /// The loop search off (the debug registers are the contracts' or the branch tick's).
    pub fn no_loop_search(&mut self) {
        self.loop_search = false;
    }

    /// Whether the loop search is on ([`VmOpts::loop_search`]).
    pub fn loop_search_on(&self) -> bool {
        self.loop_search
    }

    /// Milestone 517 (tentative number): a new run from a snapshot (a worker's run from S1, a
    /// RESUME) counts at the conversation's own `loop=` only. The addresses that the loop search
    /// added in an earlier run of the conversation go out, and so do the breakpoints of the
    /// clocks it made.
    pub fn loop_restart(&mut self) {
        let start = self.lc_start.clone();
        let added = self.lc.as_ref().is_some_and(|l| l.at.len() != start.len());
        self.loops_found.clear();
        if !added && !self.sc_by_search {
            return;
        }
        if start.is_empty() {
            self.lc = None;
        } else if let Some(lc) = self.lc.as_mut() {
            *lc = crate::loops::LoopClock::new(&start, lc.k, lc.steps);
        }
        if std::mem::take(&mut self.sc_by_search) {
            self.sc = None;
        }
        self.lc_active.clear();
        self.lc_hook_in = true;
        let b = self.clock_bps();
        for i in 0..self.cpus.len() {
            self.cpus[i].set_contract_bps(&b);
        }
    }

    /// The breakpoints of the system-call clock and the loop clock ([`crate::loops`]): the
    /// kernel's system-call entry, once known, and the addresses of `loop=`.
    pub(crate) fn clock_bps(&self) -> Vec<u64> {
        let mut b: Vec<u64> = self.sc.as_ref().and_then(|s| s.entry).into_iter().collect();
        if self.lc.is_some() {
            if self.lc_hook_in {
                b.extend(self.lc_hook);
            }
            b.extend(self.lc_active.iter().copied());
        }
        b
    }

    /// Whether `pc` is an address of the loop clock in the debug registers now
    /// ([`crate::loops`]).
    pub(crate) fn loop_at(&self, pc: u64) -> bool {
        self.lc.is_some() && self.lc_active.contains(&pc)
    }

    /// Whether `pc` is the loop clock's context-switch breakpoint.
    pub(crate) fn loop_hook_at(&self, pc: u64) -> bool {
        self.lc.is_some() && self.lc_hook_in && self.lc_hook == Some(pc)
    }

    /// The loop clock (Milestone 514, tentative number): the addresses of `loop=` that the
    /// current page tables map, the first [`crate::loops::ACTIVE`] in their order, go into the
    /// debug registers. A function of the guest's state: at every exit and at every context
    /// switch, so each process counts the arrivals at its own loops.
    ///
    /// Milestone 557 (tentative number), with [`VmOpts::loop_room`]: KVM has four debug
    /// registers, and the system-call clock's entry takes one. When the process maps more
    /// addresses than fit beside the context switch's breakpoint, its addresses take that
    /// register too, up to all the registers left. The choice is then made again at the vCPU's
    /// next exit or system call, not at the next context switch: a process that the kernel
    /// switches to counts at the outgoing process's addresses until then. Still a function of
    /// the guest's state at the choice.
    pub(crate) fn lc_choose(&mut self) {
        let Some(lc) = self.lc.as_ref() else { return };
        let cr3 = self.cpu().cr3();
        let ram = self.ram.bytes();
        // without page tables (CR3 0: the scripted vCPU) every address counts; else only code
        // that user mode may run (Milestone 517, tentative number: another process's loop may be
        // at an address that this one maps as data)
        let mapped = lc
            .at
            .iter()
            .copied()
            .filter(|&a| cr3 == 0 || user_code(ram, cr3, a));
        if !self.loop_room {
            self.lc_active = mapped.take(crate::loops::ACTIVE).collect();
            self.lc_hook_in = true;
            return;
        }
        let sc = usize::from(self.sc.as_ref().is_some_and(|s| s.entry.is_some()));
        let room = DEBUG_REGS - sc;
        let beside = room - usize::from(self.lc_hook.is_some());
        let want: Vec<u64> = mapped.take(room).collect();
        let n = want.len();
        self.lc_hook_in = n <= beside;
        self.lc_active = want;
        if !self.lc_hook_in && !self.lc_room_said {
            self.lc_room_said = true;
            let at = crate::loops::hex_list(&self.lc_active);
            self.say(&format!(
                "hydo-kvm: the loop clock: this process maps {n} addresses of loop= ({at}), more than the {beside} that fit beside \
                 the context switch's breakpoint; they take its debug register too, and the engine chooses again at the next exit \
                 or system call (Milestone 557)"
            ));
        }
    }

    /// `HYDO_KVM_PHASES`: the host time since `t0` to the part `p` ([`crate::phases`]).
    fn ph_add(&self, p: crate::phases::Part, t0: Option<Instant>) {
        if let (Some(ph), Some(t)) = (self.ph.as_ref(), t0) {
            ph.add(p, t.elapsed().as_secs_f64());
        }
    }

    /// `HYDO_KVM_PHASES`: the line of the parts since the last one ([`crate::phases`]).
    pub fn phases_line(&mut self, tag: &str) -> Option<String> {
        self.ph.as_ref()?;
        let k = self.cpu().kvm_stats();
        let (v, x, a) = (self.m.vtime, self.m.exits, self.state_arrivals);
        self.ph.as_mut().map(|ph| {
            let mut l = ph.line(tag, v, x, k);
            l.push_str(&format!(" | state arrivals {}", a - ph.arrivals));
            ph.arrivals = a;
            l
        })
    }

    fn wait(&self) -> f64 {
        f64::from_bits(self.watch.wait.load(Ordering::Relaxed))
    }

    /// A new exit-free stretch starts (at an exit, or where a proven loop was resolved).
    fn new_stretch(&mut self) {
        if self.crawl.kicked() {
            let free = self.free_secs();
            self.crawl.stretch_end(free);
        }
        self.last_exit = Instant::now();
        self.look_secs = 0.0;
        if let Some(sc) = self.sc.as_mut() {
            sc.reset();
        }
        if let Some(lc) = self.lc.as_mut() {
            lc.reset();
        }
        let cur = self.cur;
        if let Some(bt) = self.bt.as_mut() {
            if self.wc_ns.is_some() {
                // the work clock: the branches of this stretch that no exit took (a spin
                // observer's look, whose length the host's timing decides) stay out of the next
                bt.account(cur);
            }
            bt.reset(cur);
        }
    }

    /// Host seconds of the current stretch in which the guest ran freely: its whole host time
    /// less the spin observer's looks, in which the guest goes on only from one breakpoint or
    /// step to the next (Milestone 265: in a 4 GiB guest's memory setup the full-state looks took
    /// 8 of 8.1 s).
    fn free_secs(&self) -> f64 {
        (self.last_exit.elapsed().as_secs_f64() - self.look_secs).max(0.0)
    }

    /// The end of an exit-free stretch: its line when `HYDO_KVM_GAPS` is on and it was long.
    fn gap_end(&mut self, why: &str) {
        if !self.gaps.on() {
            return;
        }
        let wall = self.last_exit.elapsed().as_secs_f64();
        if wall >= self.gaps.min.unwrap_or(f64::MAX) {
            let now = self
                .gaps
                .s0
                .is_some()
                .then(|| crate::gaps::Sample::take(self.cpu().kvm_stats()));
            let (ex, rip) = (self.m.exits, self.cpu().rip());
            if let Some(l) = self.gaps.line(wall, ex, rip, why, now) {
                self.say(&l);
            }
        }
        self.gaps.reset();
    }
    fn set_wait(&self, w: f64) {
        self.watch.wait.store(w.to_bits(), Ordering::Relaxed);
    }

    // ---------------- the branch tick (Milestone 274, crate::branches) ----------------

    /// Open the branch tick's counter on this thread at the first run (the tick is on).
    fn bt_open(&mut self) {
        if self.bt_period.is_none() && self.wc_ns.is_none() {
            return;
        }
        if self.bt.is_some() {
            return;
        }
        let p = self.bt_period.unwrap_or(u64::MAX);
        if p <= self.bt_margin * 4 {
            fatal(
                1,
                &format!("hydo-kvm: the branch tick's period {p} is too short"),
            );
        }
        if self.ct.is_some() {
            fatal(
                1,
                "hydo-kvm: the branch tick (guest.branch_tick) and function contracts both need the debug registers; \
                 run the image without the contracts' plan",
            );
        }
        match self.hv.branches() {
            Ok(c) => {
                let line = c.describe();
                if let Some(p) = self.bt_period {
                    self.say(&format!("hydo-kvm: {line}, a tick every {p}"));
                }
                if let Some(ns) = self.wc_ns {
                    self.say(&format!(
                        "hydo-kvm: {line}: the work clock (guest.work_clock) adds {ns} ns per branch at each exit"
                    ));
                }
                self.bt = Some(Box::new(crate::branches::Bt::new(c, self.ncpu)));
            }
            Err(e) if self.bt_period.is_none() => fatal(
                1,
                &format!("hydo-kvm: the work clock (guest.work_clock) needs the branch tick's counter: {e}"),
            ),
            Err(e) => fatal(1, &format!("hydo-kvm: {e}")),
        }
    }

    /// The work clock (`guest.work_clock`, Milestone 454) at an exit of the running vCPU, before
    /// its new stretch: the clock moves by its branches since its last exit. A stretch that ends
    /// without an exit (a resolved loop, a branch tick, a rewind) adds nothing: the clock jumps
    /// to its next event there, or the count is of a run that is replayed.
    fn wc_take(&mut self) {
        let Some(ns) = self.wc_ns else { return };
        let cur = self.cur;
        let Some(bt) = self.bt.as_mut() else { return };
        // the counter now: a spin observer's steps since the last KVM_RUN of the loop ran guest
        // code too, and the exit may have come during them
        let n = bt.account(cur);
        self.wc_branches += n;
        self.m.vtime = self.m.vtime.wrapping_add(n.wrapping_mul(ns));
        if self.trace.is_some() {
            let line = format!("{} wc {n}", self.m.exits);
            self.trace_line(&line);
        }
    }

    /// The counter's value now, with the running vCPU's count brought up to date (0: no tick).
    fn bt_count(&mut self) -> u64 {
        let cur = self.cur;
        match self.bt.as_mut() {
            Some(bt) => {
                bt.account(cur);
                bt.last
            }
            None => 0,
        }
    }

    /// A kick with the branch tick on: arm the counter's overflow before the tick, or step to the
    /// tick's exact count when the overflow brought the vCPU near it.
    fn bt_kick(&mut self) -> BtKick {
        let (cur, p, margin) = (self.cur, self.bt_period.unwrap_or(u64::MAX), self.bt_margin);
        let Some(bt) = self.bt.as_mut() else {
            return BtKick::Observe;
        };
        let since = bt.account(cur);
        let advancing = since > bt.at_kick;
        bt.at_kick = since;
        let near = p - margin;
        if since > p {
            let (rip, ex) = (self.cpu().rip(), self.m.exits);
            self.say(&format!(
                "hydo-kvm: SPIN: the branch tick passed its count ({since} of {p} branches) before the engine could stop the vCPU, at exit {ex}, rip {rip:#x}; this run is invalid"
            ));
            return BtKick::Stop(STOP_SPIN);
        }
        if since >= near {
            let t = Instant::now();
            let r = self.bt_land(p);
            let dt = t.elapsed().as_secs_f64();
            self.look_secs += dt;
            if let Some(bt) = self.bt.as_mut() {
                bt.landing_secs += dt;
            }
            return r;
        }
        if !bt.armed {
            bt.ctr.alarm(Some(near - since));
            bt.armed = true;
        }
        if advancing {
            BtKick::Advancing
        } else {
            BtKick::Observe
        }
    }

    /// Guest bytes at a virtual address through the current page tables.
    fn bt_read(&self, va: u64, n: usize) -> Option<Vec<u8>> {
        let (ram, cr3) = (self.ram.bytes(), self.cpu().cr3());
        let mut out = Vec::with_capacity(n);
        for k in 0..n as u64 {
            let pa = translate(ram, cr3, va.wrapping_add(k))?;
            out.push(*ram.get(pa as usize)?);
        }
        Some(out)
    }

    /// Clear RFLAGS.TF (bit 8) in the 8 bytes of guest memory at `va`.
    fn bt_clear_tf(&mut self, va: u64) -> bool {
        let cr3 = self.cpu().cr3();
        let Some(pa) = translate(self.ram.bytes(), cr3, va) else {
            return false;
        };
        let b = self.ram.bytes_mut();
        match b.get_mut(pa as usize + 1) {
            Some(x) => {
                *x &= !1; // bit 8 is bit 0 of the second byte
                true
            }
            None => false,
        }
    }

    /// The handlers of [`crate::branches::VECTORS`] from the guest's IDT.
    fn bt_handlers(&self) -> Option<Vec<u64>> {
        let base = self.cpu().save().sregs.idt.base;
        crate::branches::VECTORS
            .iter()
            .map(|&(v, _)| {
                let g = self.bt_read(base + 16 * v as u64, 16)?;
                crate::branches::gate_target(&g)
            })
            .collect()
    }

    /// Step the running vCPU to exactly `p` branches since its last exit: trap-flag steps from
    /// where the overflow stopped it (docs/design/exit-free-loops.md, "Landing").
    fn bt_land(&mut self, p: u64) -> BtKick {
        use crate::branches::{TfStep, MAX_STEPS, VECTORS};
        let cur = self.cur;
        let fail = |vm: &mut Vmm, why: String| {
            vm.cpu_mut().step_to(None);
            let (rip, ex) = (vm.cpu().rip(), vm.m.exits);
            vm.say(&format!(
                "hydo-kvm: SPIN: the branch tick cannot reach its count: {why} (exit {ex}, rip {rip:#x}); this run is invalid"
            ));
            BtKick::Stop(STOP_SPIN)
        };
        let Some(handlers) = self.bt_handlers() else {
            return fail(self, "the guest's IDT is not readable".into());
        };
        if let Some(bt) = self.bt.as_mut() {
            if bt.armed {
                bt.ctr.alarm(None);
                bt.armed = false;
            }
        }
        let mut steps = 0u64;
        let r = loop {
            let since = match self.bt.as_mut() {
                Some(bt) => bt.account(cur),
                None => return BtKick::Observe,
            };
            if since == p {
                break BtKick::Landed;
            }
            if since > p {
                break fail(self, format!("{since} branches, past {p}"));
            }
            steps += 1;
            if steps > MAX_STEPS {
                break fail(self, format!("{MAX_STEPS} steps"));
            }
            let regs = self.cpu().regs();
            if steps == 1 && self.cpu().save().sregs.cs.selector & 3 != 3 {
                // the overflow's signal came after the guest entered its kernel, which the count
                // leaves out: an overflow at the next user-mode branch brings it back in user
                // mode, short of the count while the margin left is more than the skid
                if p - since > 64 {
                    if let Some(bt) = self.bt.as_mut() {
                        bt.ctr.alarm(Some(1));
                        bt.armed = true;
                    }
                    break BtKick::Advancing;
                }
                break fail(self, "the vCPU is in its kernel near the count".into());
            }
            let code = self.bt_read(regs.rip, 15).unwrap_or_default();
            let class = crate::branches::tf_step(&code);
            let e = match class {
                TfStep::Refuse => {
                    break fail(
                        self,
                        format!("an instruction the steps cannot follow ({code:02x?})"),
                    )
                }
                TfStep::RunOver(n) => {
                    if let Some(bt) = self.bt.as_mut() {
                        bt.runovers += 1;
                    }
                    let to = regs.rip.wrapping_add(n as u64);
                    self.cpu_mut()
                        .step_to(Some(&crate::spin::Step { at: [to, 0], n: 1 }));
                    self.cpu_mut().run()
                }
                TfStep::Plain | TfStep::Pushf(_) => {
                    self.cpu_mut().land_step(&handlers);
                    self.cpu_mut().run()
                }
            };
            match e {
                Exit::Debug => {}
                Exit::Kick => continue,
                other => {
                    self.cpu_mut().step_to(None);
                    break BtKick::Exit(other);
                }
            }
            let dr6 = self.cpu().last_dr6();
            let hit = (0..VECTORS.len()).find(|&k| dr6 & (1 << k) != 0);
            if class == TfStep::Plain || matches!(class, TfStep::Pushf(_)) {
                if let Some(k) = hit {
                    // a fault of the stepped instruction: its frame (from RSP: the error code,
                    // RIP, CS, RFLAGS) has the trap flag; take it out before the handler runs,
                    // then let the handler run to the guest's return
                    let r = self.cpu().regs();
                    let at = r.rsp + if VECTORS[k].1 { 8 } else { 0 };
                    let Some(fr) = self.bt_read(at, 24) else {
                        break fail(self, "the fault's frame is not readable".into());
                    };
                    let ret = u64::from_le_bytes(fr[0..8].try_into().unwrap());
                    let cs = u64::from_le_bytes(fr[8..16].try_into().unwrap());
                    if cs & 3 != 3 || !self.bt_clear_tf(at + 16) {
                        break fail(
                            self,
                            "a fault in the stepped code not from user mode".into(),
                        );
                    }
                    if let Some(bt) = self.bt.as_mut() {
                        bt.fixed_frames += 1;
                    }
                    self.cpu_mut()
                        .step_to(Some(&crate::spin::Step { at: [ret, 0], n: 1 }));
                    match self.cpu_mut().run() {
                        Exit::Debug => continue,
                        Exit::Kick => {
                            // the handler did not return there (a signal): the count is the
                            // judge at the next kick
                            self.cpu_mut().step_to(None);
                            break BtKick::Advancing;
                        }
                        other => {
                            self.cpu_mut().step_to(None);
                            break BtKick::Exit(other);
                        }
                    }
                }
                if let TfStep::Pushf(w) = class {
                    let rsp = self.cpu().regs().rsp;
                    if w == 8 && !self.bt_clear_tf(rsp) {
                        break fail(self, "PUSHF's word is not writable".into());
                    }
                    if w == 2 {
                        let cr3 = self.cpu().cr3();
                        if let Some(pa) = translate(self.ram.bytes(), cr3, rsp + 1) {
                            if let Some(x) = self.ram.bytes_mut().get_mut(pa as usize) {
                                *x &= !1;
                            }
                        }
                    }
                }
            }
        };
        self.cpu_mut().step_to(None);
        if let Some(bt) = self.bt.as_mut() {
            bt.steps += steps;
            bt.max_steps = bt.max_steps.max(steps);
        }
        r
    }

    /// The vCPU is at the tick's count: as at a proven loop, the clock jumps to its next event
    /// and the interrupt is delivered at the next entry (with several vCPUs the turn ends when
    /// another can run). Some(stop) when the run ends.
    fn bt_tick(&mut self) -> Option<i32> {
        let line = self.bt.as_mut().and_then(|bt| {
            bt.ticks += 1;
            (bt.ticks <= 3 || bt.ticks.is_power_of_two()).then(|| bt.stats())
        });
        if let Some(l) = line {
            let (ex, rip, cur) = (self.m.exits, self.cpu().rip(), self.cur);
            self.say(&format!(
                "hydo-kvm: {l}; this tick at exit {ex}, vCPU {cur}, rip {rip:#x}"
            ));
        }
        self.m.n_spin += 1;
        self.set_wait(self.spin_look);
        self.gap_end("the branch tick");
        self.new_stretch();
        if self.trace.is_some() {
            let (ex, rip) = (self.m.exits, self.cpu().rip());
            self.trace_line(&format!("{ex} branch-tick {rip:x}"));
        }
        if self.smp.is_some() && self.others_runnable() {
            self.end_turn();
            return None;
        }
        let next = self.next_event();
        if next > self.m.vtime {
            self.m.vtime = next; // as at an idle HLT
        }
        None
    }

    /// One look of the spin observer ([`crate::spin`]): single-step pure instructions until the
    /// register state cycles (then step to the cycle's canonical state), an instruction is not
    /// pure, a real exit comes, or the budget is spent. Neither the steps nor the kicks are exits.
    /// A counter loop ([`crate::spin::counter_loop`]) is reported only when the budget is spent
    /// without an exact cycle, so a loop the exact rule resolves is resolved as before.
    pub fn observe(&mut self) -> crate::spin::Outcome {
        use crate::spin::{cycle, state_hash, Flow, Outcome, STEPS};
        if !self.cpu().may_step() {
            return Outcome::GaveUp;
        }
        let cr3 = self.cpu().cr3();
        let mut hs: Vec<u64> = Vec::with_capacity(64);
        let mut ifs: Vec<bool> = Vec::with_capacity(64);
        let mut states: Vec<crate::abi::kvm_regs> = Vec::with_capacity(64);
        let mut flows: Vec<Flow> = Vec::with_capacity(64);
        let mut counter: Option<Option<u64>> = None;
        let mut target: Option<u64> = None;
        let mut steps = 0usize;
        let mut kicked = false;
        let out = loop {
            let r = self.cpu().regs();
            let h = state_hash(&r);
            if target == Some(h) {
                break Outcome::Resolved;
            }
            // after a kick the step may not have happened: the same state is not a new one
            let again = kicked && hs.last() == Some(&h);
            kicked = false;
            let fresh = target.is_none() && !again;
            if fresh {
                hs.push(h);
                ifs.push(r.rflags & (1 << 9) != 0);
                states.push(r);
                if let Some((start, p)) = cycle(&hs) {
                    let mut canon = (start..start + p).filter(|&i| ifs[i]).map(|i| hs[i]).min();
                    if canon.is_none() && self.smp.is_some() {
                        // several vCPUs: a cycle with interrupts off waits for another vCPU; its
                        // turn ends at the smallest state of the cycle
                        canon = (start..start + p).map(|i| hs[i]).min();
                    }
                    match canon {
                        None => break Outcome::Deadlock,
                        Some(c) if c == h => break Outcome::Resolved,
                        Some(c) => target = Some(c),
                    }
                } else if counter.is_none() {
                    counter = counter_of(&states, &flows);
                }
            }
            steps += 1;
            if steps >= STEPS {
                break match counter {
                    Some(c) if target.is_none() => Outcome::Counter(c),
                    _ => Outcome::GaveUp,
                };
            }
            if self.loop_at(r.rip) || self.loop_hook_at(r.rip) {
                // the loop clock (Milestone 514, tentative number): its breakpoints are out
                // while the observer steps, so the arrival here is the breakpoint's when the
                // guest goes on; such a loop moves the clock, and is no cycle
                break Outcome::GaveUp;
            }
            let Some((step, flow)) = self.cpu().next_step(self.ram.bytes(), cr3) else {
                break Outcome::GaveUp;
            };
            if fresh {
                flows.push(flow);
            }
            self.cpu_mut().step_to(Some(&step));
            match self.run_ct() {
                Exit::Debug => {}
                Exit::Kick => kicked = true,
                e => break Outcome::Exit(e),
            }
        };
        self.cpu_mut().step_to(None);
        out
    }

    /// The full-state cycle (HYDO_KVM_SPIN_STATE, a prototype; docs/design/kvm-engine.md, "Loops
    /// that store: full-state cycles"), tried when [`Vmm::observe`] proved nothing. A loop that
    /// stores to memory (a call's return address, a buffer filled with the same bytes in every
    /// pass) or uses instructions the decoder does not know (VEX) is infinite when the whole
    /// machine returns to a state it was in: on one vCPU without an exit nothing else changes
    /// RAM or the devices, so the next pass is the same computation again.
    ///
    /// The proof: the vCPU's whole state at the kick (`s0`: registers, segment and control
    /// registers, the XSAVE image, the KVM-owned MSRs, the pending events) and a hardware
    /// breakpoint at its instruction; at each arrival whose whole vCPU state equals `s0`, KVM's
    /// dirty-page log names the pages written since the arrival before, and their bytes are
    /// compared with a copy taken then. When every page written since was in the copy with the
    /// same bytes, RAM is what it was at the arrival before, so the machine state repeats
    /// exactly. Then one period is walked with trap-flag single steps (no instruction of the
    /// period saves RFLAGS: [`crate::spin::saves_flags`]; no fault or exception can be in it,
    /// since the guest kernel's handlers count them in memory) and the vCPU is stepped to the
    /// period's canonical state: the smallest register-state hash among the states with
    /// interrupts enabled; when that hash occurs at several points, the whole vCPU state and the
    /// pages the period writes tell them apart ([`Vmm::state_walk`]). That state is a function of
    /// the cycle alone, not of where the kick came.
    pub fn observe_state(&mut self) -> crate::spin::Outcome {
        use crate::spin::{Outcome, Step};
        /// arrivals at the kick's instruction before giving up
        const ARRIVALS: u64 = 200_000;
        /// pages a pass may write (a larger loop is not a polling loop)
        const MAX_PAGES: usize = 1024;
        /// matches (passes) before giving up: the first pass may write pages the next do not
        const MATCHES: u32 = 8;
        if !self.cpu().can_single_step() || !self.cpu().may_step() {
            self.state_why = "the vCPU cannot be stepped";
            return Outcome::GaveUp;
        }
        if self.cpu().dr_unsettled() {
            // Milestone 515 (tentative number): a kick at an instruction that moves a debug
            // register, with KVM's guest debugging off. KVM may have given the guest the
            // hardware's debug registers for this instruction ([`Cpu::dr_unsettled`]): the look's
            // breakpoint would go into registers the guest then writes, and at the next VM exit
            // KVM would read it back as the guest's own. The guest then took its own debug
            // exception at the instruction, again after every return of its handler: a boot of
            // 600 ended as a SPIN in `cpu_init` on an Intel host.
            self.state_why = "a kick at an instruction that moves a debug register";
            self.state_gave_up += 1;
            return Outcome::GaveUp;
        }
        let t0 = Instant::now();
        // at most as long as the guest has run freely in this stretch (Milestone 265): a loop the
        // proof needs long for is proven at a later look, from the same state whenever it comes,
        // and a stretch that ends by itself is not slowed by more than a factor of about two
        let budget = (self.spin_secs / 4.0)
            .clamp(0.05, 2.0)
            .min(self.free_secs().max(self.spin_look));
        self.state_why = "";
        // the rewind mode's log when it is on (its checkpoint then gets the pages too)
        let shared = self.rw.on && self.rw.valid;
        let s0 = self.cpu().save();
        let r0 = s0.regs.rip;
        if self.sc.as_ref().is_some_and(|c| c.entry == Some(r0)) {
            // the system-call clock (Milestone 498, tentative number): a kick at the kernel's
            // system-call entry, where the clock's breakpoint stops the vCPU too. The look's own
            // breakpoint there would take that stop, and a call would go uncounted at a point
            // that the kick's host time chose. Such a loop makes system calls, which the clock
            // ends anyway.
            self.state_why = "a kick at the system-call entry (the system-call clock's)";
            self.state_gave_up += 1;
            return Outcome::GaveUp;
        }
        if self.loop_at(r0) || self.loop_hook_at(r0) || self.clock_bps().len() >= DEBUG_REGS {
            // the loop clock (Milestone 514, tentative number): as for the system-call entry;
            // and with four of its breakpoints in, the look's own does not fit
            self.state_why = "a kick at an address of loop= (the loop clock's)";
            self.state_gave_up += 1;
            return Outcome::GaveUp;
        }
        if s0.regs.rflags & RFLAGS_RF != 0 {
            // Milestone 507 (tentative number): the vCPU stands in the middle of an instruction
            // that KVM emulates. On AMD hosts KVM resumes a `rep insl` whose count it has used up
            // at the same instruction with RF set (the guest's clock read, after its exit).
            // Emulating that instruction, KVM stops at the look's own breakpoint there without
            // doing it, RF or not, so the vCPU arrives again and again without moving: a cycle of
            // no length, which the look would resolve at a point the kick's host time chose.
            self.state_why = "the vCPU is in the middle of an instruction (RF)";
            self.state_gave_up += 1;
            return Outcome::GaveUp;
        }
        let mut arrivals = 0u64;
        // Milestone 472 (tentative number): first to an arrival in the kick's whole state, without
        // KVM's dirty-page log. A proof needs two such arrivals in a row with the same pages, so a
        // stretch that never comes back to its state needs no log. Turning the log on
        // write-protected all of guest RAM, so every page the guest then wrote took a fault: in
        // Twenty's boot on KVM 44 million faults, in 12,166 looks that each proved nothing.
        let first = loop {
            self.cpu_mut().step_to(Some(&Step { at: [r0, 0], n: 1 }));
            self.watch.armed.store(true, Ordering::Relaxed);
            let e = self.run_ct();
            self.watch.armed.store(false, Ordering::Relaxed);
            match e {
                Exit::Debug => {}
                Exit::Kick => {
                    if t0.elapsed().as_secs_f64() > budget {
                        self.state_why = "out of time";
                        break Some(Outcome::GaveUp);
                    }
                    continue;
                }
                e => break Some(Outcome::Exit(e)),
            }
            arrivals += 1;
            self.state_arrivals += 1;
            if self.cpu().regs().rflags & RFLAGS_RF != 0 {
                // the vCPU did not move: the instruction at r0 did not run (see above)
                self.state_why = "an arrival without a pass (RF)";
                break Some(Outcome::GaveUp);
            }
            if arrivals > ARRIVALS || t0.elapsed().as_secs_f64() > budget {
                self.state_why = "no repeat in time";
                break Some(Outcome::GaveUp);
            }
            if self.cpu().regs() == s0.regs && self.cpu().save() == s0 {
                break None;
            }
        };
        let logged = first.is_none();
        // the system calls before the proof's passes ([`crate::syscalls`])
        let sc_hits0 = self.sc.as_ref().map(|s| s.counted);
        let lc_hits0 = self.lc.as_ref().map(|s| s.counted);
        let mut copy: std::collections::BTreeMap<u64, Vec<u8>> = Default::default();
        let mut matches = 0u32;
        let mut period: Vec<u64> = Vec::new();
        let mut out = match first {
            Some(o) => o,
            None => {
                // the proof, from this arrival: the pages each pass writes, from KVM's log
                if !shared {
                    self.cpu_mut().dirty_log(true);
                }
                let _ = self.state_dirty(shared);
                loop {
                    self.cpu_mut().step_to(Some(&Step { at: [r0, 0], n: 1 }));
                    self.watch.armed.store(true, Ordering::Relaxed);
                    let e = self.run_ct();
                    self.watch.armed.store(false, Ordering::Relaxed);
                    match e {
                        Exit::Debug => {}
                        Exit::Kick => {
                            if t0.elapsed().as_secs_f64() > budget {
                                self.state_why = "out of time";
                                break Outcome::GaveUp;
                            }
                            continue;
                        }
                        e => break Outcome::Exit(e),
                    }
                    arrivals += 1;
                    self.state_arrivals += 1;
                    if self.cpu().regs().rflags & RFLAGS_RF != 0 {
                        self.state_why = "an arrival without a pass (RF)";
                        break Outcome::GaveUp;
                    }
                    if arrivals > ARRIVALS || t0.elapsed().as_secs_f64() > budget {
                        self.state_why = "no repeat in time";
                        break Outcome::GaveUp;
                    }
                    if self.cpu().regs() != s0.regs || self.cpu().save() != s0 {
                        continue;
                    }
                    let d = self.state_dirty(shared);
                    if d.len() > MAX_PAGES {
                        self.state_why = "a pass wrote too many pages";
                        break Outcome::GaveUp;
                    }
                    let ram = self.ram.bytes();
                    let page = |p: u64| &ram[p as usize * PAGE..(p as usize + 1) * PAGE];
                    if matches > 0
                        && d.iter()
                            .all(|p| copy.get(p).is_some_and(|c| c[..] == *page(*p)))
                    {
                        period = d;
                        break Outcome::Resolved; // proven; the walk below finds the canonical state
                    }
                    for &p in &d {
                        copy.insert(p, page(p).to_vec());
                    }
                    matches += 1;
                    // one more than before Milestone 472: the log starts at an arrival here,
                    // so the first pass gives the copies that the part of a pass from the kick
                    // gave before
                    if matches > MATCHES + 1 {
                        self.state_why = "RAM did not repeat";
                        break Outcome::GaveUp;
                    }
                }
            }
        };
        self.cpu_mut().step_to(None);
        if out == Outcome::Resolved && self.sc.as_ref().map(|s| s.counted) != sc_hits0 {
            // the system-call clock: a pass that makes a system call moves the clock, so it is
            // no cycle; the calls' clock events end the loop at points the guest decides
            self.state_why = "a system call in the pass (the system-call clock's)";
            out = Outcome::GaveUp;
        }
        if out == Outcome::Resolved && self.lc.as_ref().map(|s| s.counted) != lc_hits0 {
            // the loop clock (Milestone 514, tentative number): the same for an arrival at an
            // address of loop=
            self.state_why = "an address of loop= in the pass (the loop clock's)";
            out = Outcome::GaveUp;
        }
        if out == Outcome::Resolved {
            out = self.state_walk(&s0, &period, t0, budget);
        }
        if logged || shared {
            let _ = self.state_dirty(shared);
        }
        if logged && !shared {
            self.cpu_mut().dirty_log(false);
        }
        match out {
            Outcome::Resolved => self.state_cycles += 1,
            Outcome::GaveUp => self.state_gave_up += 1,
            _ => {}
        }
        if self.trace.is_some() {
            let (ex, rip) = (self.m.exits, self.cpu().rip());
            self.trace_line(&format!(
                "STATE-CYCLE {out:?} at exit {ex}: kick at {r0:x}, {arrivals} arrivals, {matches} matches, now at {rip:x} {}",
                self.state_why
            ));
        }
        out
    }

    /// The pages the guest wrote since the last call (KVM's log), sorted, once each; with the
    /// rewind mode's log (`shared`) they are kept for its next checkpoint too.
    fn state_dirty(&mut self, shared: bool) -> Vec<u64> {
        let mut d = Vec::new();
        self.cpu_mut().take_dirty(&mut d);
        if shared {
            self.rw.dev_dirty.extend_from_slice(&d);
        }
        d.sort_unstable();
        d.dedup();
        let n = (self.ram.len() / PAGE) as u64;
        d.retain(|&p| p < n);
        d
    }

    /// One period of a proven full-state cycle from `s0` (where the vCPU is), by single steps,
    /// then on to the period's canonical state ([`Vmm::observe_state`]).
    fn state_walk(
        &mut self,
        s0: &CpuState,
        pages: &[u64],
        t0: Instant,
        budget: f64,
    ) -> crate::spin::Outcome {
        use crate::spin::{saves_flags, state_hash, syscall_len, Outcome};
        /// instructions in one period at most
        const WALK: usize = 1 << 20;
        let cr3 = self.cpu().cr3();
        let mut hs: Vec<u64> = Vec::new();
        let mut ifs: Vec<bool> = Vec::new();
        self.cpu_mut().single_step(true);
        // one step; Err(the outcome) when the walk ends here
        let step = |v: &mut Vmm| -> Result<(), Outcome> {
            let rip = v.cpu().regs().rip;
            let mut code = Vec::with_capacity(15);
            for k in 0..15 {
                match translate(v.ram.bytes(), cr3, rip.wrapping_add(k)) {
                    Some(pa) => code.push(v.ram.bytes()[pa as usize]),
                    None => break,
                }
            }
            if let Some(n) = syscall_len(&code) {
                // over the system call to the instruction after it (the kernel's part of the
                // period is not walked; it is the same in every pass)
                v.cpu_mut().step_to(Some(&crate::spin::Step {
                    at: [rip.wrapping_add(n), 0],
                    n: 1,
                }));
                let r = loop {
                    v.watch.armed.store(true, Ordering::Relaxed);
                    let e = v.run_ct();
                    v.watch.armed.store(false, Ordering::Relaxed);
                    match e {
                        Exit::Debug => break Ok(()),
                        Exit::Kick if t0.elapsed().as_secs_f64() <= budget * 4.0 => continue,
                        Exit::Kick => break Err(Outcome::GaveUp),
                        e => break Err(Outcome::Exit(e)),
                    }
                };
                v.cpu_mut().step_to(None);
                v.cpu_mut().single_step(true);
                return r;
            }
            if code.is_empty() || saves_flags(&code) {
                v.state_why = "an instruction that saves RFLAGS";
                return Err(Outcome::GaveUp);
            }
            loop {
                match v.run_ct() {
                    Exit::Debug => return Ok(()),
                    Exit::Kick => continue, // a late kick: nothing ran
                    e => return Err(Outcome::Exit(e)),
                }
            }
        };
        let out = 'walk: {
            loop {
                let r = self.cpu().regs();
                if !hs.is_empty() && r == s0.regs && self.cpu().save() == *s0 {
                    break; // a whole period
                }
                hs.push(state_hash(&r));
                ifs.push(r.rflags & (1 << 9) != 0);
                if hs.len() > WALK || t0.elapsed().as_secs_f64() > budget * 4.0 {
                    self.state_why = "the period is too long";
                    break 'walk Outcome::GaveUp;
                }
                if let Err(o) = step(self) {
                    break 'walk o;
                }
            }
            let mut canon = hs
                .iter()
                .zip(&ifs)
                .filter(|(_, &i)| i)
                .map(|(&h, _)| h)
                .min();
            if canon.is_none() && self.smp.is_some() {
                // several vCPUs: a cycle with interrupts off waits for another vCPU; any of its
                // states may be where the turn ends
                for v in ifs.iter_mut() {
                    *v = true;
                }
                canon = hs.iter().copied().min();
            }
            let Some(c) = canon else {
                break 'walk Outcome::Deadlock;
            };
            // the vCPU is at s0 again, the start of the period: index 0
            let tied: Vec<usize> = (0..hs.len()).filter(|&i| hs[i] == c && ifs[i]).collect();
            let target = if tied.len() == 1 {
                tied[0]
            } else {
                // the same registers at several points of the period (a function called twice
                // from one frame): those points differ in the rest of the vCPU's state or in
                // the pages the period writes, so a second walk tells them apart by both
                let mut keys: Vec<(u64, usize)> = Vec::with_capacity(tied.len());
                for i in 0..hs.len() {
                    if tied.contains(&i) {
                        let mut k = self.cpu().save().without_stale_events().hash(OFFSET);
                        let ram = self.ram.bytes();
                        for &p in pages {
                            let o = p as usize * PAGE;
                            k = mix64(&ram[o..o + PAGE], k);
                        }
                        keys.push((k, i));
                    }
                    if let Err(o) = step(self) {
                        break 'walk o;
                    }
                }
                keys.sort_unstable();
                if keys.len() < 2 || keys[0].0 == keys[1].0 {
                    self.state_why = "no single canonical state";
                    break 'walk Outcome::GaveUp; // two points with one state: no canonical point
                }
                keys[0].1
            };
            for _ in 0..target {
                if let Err(o) = step(self) {
                    break 'walk o;
                }
            }
            if state_hash(&self.cpu().regs()) != c {
                // the walk is deterministic: never expected
                self.state_why = "the second walk differs";
                break 'walk Outcome::GaveUp;
            }
            Outcome::Resolved
        };
        self.cpu_mut().single_step(false);
        out
    }

    /// What the vCPU was doing in an exit-free stretch (HYDO_KVM_TRACE_UNKNOWN, at a SPIN): the
    /// sampled instruction pointers, the registers, and the code and stack bytes through the
    /// guest's page tables.
    fn spin_report(&self) -> String {
        self.vcpu_report(self.cur)
    }

    /// Diagnostics (`HYDO_KVM_TRACE`): every vCPU's report into the trace file.
    fn trace_vcpus(&mut self) {
        if self.trace.is_none() {
            return;
        }
        for i in 0..self.cpus.len() {
            let r = self.vcpu_report(i);
            self.trace_line(&r);
        }
        let _ = self.trace.as_mut().map(std::io::Write::flush);
    }

    /// [`Vmm::spin_report`] of vCPU `i` (with several vCPUs, each one's at a SPIN).
    fn vcpu_report(&self, i: usize) -> String {
        use std::fmt::Write as _;
        let s = self.cpus[i].save();
        let r = &s.regs;
        let mut t = String::new();
        let _ = write!(t, "hydo-kvm: vCPU {i}");
        if let Some(sm) = &self.smp {
            let _ = write!(t, " ({:?}, {} exits)", sm.run[i], sm.exits[i]);
        }
        if i == self.cur {
            let _ = write!(t, " spin samples");
            for x in &self.spin_rips {
                let _ = write!(t, " {x:#x}");
            }
        }
        let _ = write!(
            t,
            "\nhydo-kvm: rip {:#x} rsp {:#x} rbp {:#x} rax {:#x} rbx {:#x} rcx {:#x} rdx {:#x} rsi {:#x} rdi {:#x} rflags {:#x} cr3 {:#x} cpl {}",
            r.rip, r.rsp, r.rbp, r.rax, r.rbx, r.rcx, r.rdx, r.rsi, r.rdi, r.rflags,
            s.sregs.cr3, s.sregs.cs.dpl
        );
        let ram = self.ram.bytes();
        for (what, va, n) in [
            ("code", r.rip.wrapping_sub(32), 80u64),
            ("stack", r.rsp, 512),
            ("rdi", r.rdi, 64),
            ("rsi", r.rsi, 64),
        ] {
            let _ = write!(t, "\nhydo-kvm: {what} at {va:#x}:");
            for k in 0..n {
                match translate(ram, s.sregs.cr3, va + k) {
                    Some(pa) => {
                        let _ = write!(t, " {:02x}", ram[pa as usize]);
                    }
                    None => {
                        let _ = write!(t, " --");
                    }
                }
            }
        }
        t
    }

    // ---------------- snapshots ----------------
    /// Take a snapshot. `as_base` (the host's S0 and S1, which every run restores): its RAM
    /// becomes a new base ([`crate::mem::RamBase`]) that guest RAM is then mapped from, so the
    /// runs from it cost only the pages they write; else (and with a base already) the snapshot
    /// keeps the pages that differ from the current base. The first snapshot of a boot is always
    /// a base.
    pub fn snapshot(&mut self, s: &mut XSnap, as_base: bool) {
        let t = self.ph.is_some().then(Instant::now);
        self.snapshot_inner(s, as_base);
        self.ph_add(crate::phases::Part::Snap, t);
    }

    fn snapshot_inner(&mut self, s: &mut XSnap, as_base: bool) {
        s.cpu = self.cpus[0].save();
        s.flags = self.cpus[0].run_flags();
        s.aps = self.cpus[1..]
            .iter()
            .map(|c| (c.save(), c.run_flags()))
            .collect();
        s.smp = self.smp.clone();
        s.m = self.m;
        let own = self.ram.private_pages(self.base.as_deref());
        if as_base || self.base.is_none() {
            let base = {
                let (live, old) = (&self.ram, self.base.as_deref());
                RamBase::build(self.ram.len(), |k, put| {
                    if own.binary_search(&(k as u32)).is_ok() {
                        put(live.page(k));
                    } else if let Some(b) = old.filter(|b| b.nonzero(k)) {
                        put(b.page(k));
                    }
                })
            };
            let base = match base {
                Ok(b) => Arc::new(b),
                Err(e) => fatal(1, &format!("hydo-kvm: a RAM image for a snapshot: {e}")),
            };
            // guest RAM reads the new base from now on (the same bytes: the guest sees nothing;
            // KVM follows the new mapping)
            if let Err(e) = self.ram.map_base(&base) {
                fatal(
                    1,
                    &format!("hydo-kvm: guest RAM from a snapshot's image: {e}"),
                );
            }
            self.base = Some(base.clone());
            s.ram = RamImage {
                base: Some(base),
                pages: Vec::new(),
                data: Vec::new(),
            };
        } else {
            let mut data = Vec::with_capacity(own.len() * PAGE);
            for &k in &own {
                data.extend_from_slice(self.ram.page(k as usize));
            }
            s.ram = RamImage {
                base: self.base.clone(),
                pages: own,
                data,
            };
        }
        s.vio = self.vio.attached().then(|| self.vio.save());
        s.con = self.console[..self.m.console_len as usize].to_vec();
        if self.smp.is_some() {
            // several vCPUs: the machine goes on in a fresh VM with the snapshot's vCPU states
            // loaded, exactly as every run restored from the snapshot starts. On an Intel host a
            // run from the explorer worker's S1 ended with another fingerprint than the fresh
            // boot that went on from its own S1 (Milestone 227), with the same verdict, turns
            // and control transcript: KVM's vCPU state after KVM_SET_* is not always what
            // KVM_GET_* read before, and a fresh VM is not the VM that ran. With one vCPU the
            // machine goes on in its VM, as every recorded value was made.
            self.fresh_vm();
            self.load_cpus(s);
        }
    }

    /// Load a snapshot's vCPU states and `kvm_run` flags into the VM's vCPUs (a fresh VM).
    fn load_cpus(&mut self, s: &XSnap) {
        self.cpus[0].load(&s.cpu);
        self.cpus[0].set_run_flags(s.flags);
        for (i, (c, f)) in s.aps.iter().enumerate() {
            if let Some(cpu) = self.cpus.get_mut(i + 1) {
                cpu.load(c);
                cpu.set_run_flags(*f);
            }
        }
        if !s.aps.is_empty() {
            self.note_round_trip(s);
        }
    }

    /// Several vCPUs: say (on the engine's diagnostics, at most 16 times per process) which
    /// parts of a vCPU's state read back from KVM differ from the state just loaded. They are
    /// what KVM changes in a load, which the fingerprint sees and the guest may not.
    fn note_round_trip(&self, s: &XSnap) {
        static NOTES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let states = std::iter::once(&s.cpu).chain(s.aps.iter().map(|(c, _)| c));
        for (i, want) in states.enumerate() {
            let Some(cpu) = self.cpus.get(i) else {
                continue;
            };
            let got = cpu.save();
            let d = crate::cpu::differences(want, &got);
            if d.is_empty() || NOTES.fetch_add(1, Ordering::Relaxed) >= 16 {
                continue;
            }
            self.say(&format!(
                "hydo-kvm: vCPU {i} read back after a load differs at exit {}: {}",
                self.m.exits,
                d.join("; ")
            ));
        }
    }

    /// Restore a snapshot into a fresh VM (input typed but not read is dropped, as on the Mac):
    /// guest RAM mapped from the snapshot's base again (every page the runs since wrote is
    /// dropped at once) and its own pages written back.
    pub fn restore(&mut self, s: &XSnap) {
        let t = self.ph.is_some().then(Instant::now);
        let old = (self.m.vtime, self.m.exits);
        self.restore_inner(s);
        self.ph_add(crate::phases::Part::Restore, t);
        let new = (self.m.vtime, self.m.exits);
        if let Some(ph) = self.ph.as_mut() {
            // the guest's time and exits count on from the snapshot's
            ph.rebase(old, new);
        }
    }

    fn restore_inner(&mut self, s: &XSnap) {
        self.cpus.clear();
        let t = self.ph.is_some().then(Instant::now);
        match &s.ram.base {
            Some(b) => {
                // Milestone 576 (tentative number): RAM mapped from this base already differs
                // from it only on the pages the page map names (written since), so only those go
                // back to it; every other page stays mapped, and the next run does not fault it in
                // again
                let same =
                    self.written_pages && self.base.as_ref().is_some_and(|c| Arc::ptr_eq(c, b));
                let r = if same {
                    let own = self.ram.private_pages(Some(b));
                    if let Some(ph) = self.ph.as_ref() {
                        ph.own_pages(false, own.len() as u64);
                    }
                    self.ram.drop_pages(b, &own)
                } else {
                    self.ram.map_base(b)
                };
                if let Err(e) = r {
                    fatal(
                        1,
                        &format!("hydo-kvm: guest RAM from a snapshot's image: {e}"),
                    );
                }
            }
            None => {
                // a snapshot without an image (never made by `snapshot`): zero RAM
                match Mem::anon(self.ram.len()) {
                    Ok(m) => self.ram = m,
                    Err(e) => fatal(1, &format!("hydo-kvm: guest RAM: {e}")),
                }
            }
        }
        self.ph_add(crate::phases::Part::RestoreMap, t);
        let t = self.ph.is_some().then(Instant::now);
        {
            let live = self.ram.bytes_mut();
            for (i, &k) in s.ram.pages.iter().enumerate() {
                let o = k as usize * PAGE;
                live[o..o + PAGE].copy_from_slice(&s.ram.data[i * PAGE..(i + 1) * PAGE]);
            }
        }
        self.ph_add(crate::phases::Part::RestoreCopy, t);
        self.base = s.ram.base.clone();
        let t = self.ph.is_some().then(Instant::now);
        self.fresh_vm();
        self.ph_add(crate::phases::Part::RestoreVm, t);
        self.load_cpus(s);
        self.smp = s.smp.clone();
        self.cur = s.smp.as_ref().map_or(0, |sm| sm.cur);
        self.m = s.m;
        self.pv_restored();
        let n = self.m.console_len as usize;
        self.console[..n].copy_from_slice(&s.con[..n]);
        self.echoed = self.m.console_len;
        if let Some(v) = &s.vio {
            self.vio.restore(v);
        }
        self.rx.clear();
        // the rewind mode's copy and log describe the RAM before: made again at the next phase
        self.rw.valid = false;
        self.rw.shadow = None;
        self.rw.ck = None;
        self.rw.replay_to = None;
        self.rw.target = None;
        self.rw.armed = false;
        if let Some(bt) = self.bt.as_mut() {
            bt.reset_all(); // a snapshot is taken at an exit
        }
        // Milestone 536 (tentative number): a snapshot is taken at an exit, so a new stretch
        // starts at its restore. The clocks' counts of the run before (one that ended in the
        // middle of a stretch, as at a SPIN) and its stretch's host time do not go on here.
        if let Some(sc) = self.sc.as_mut() {
            sc.reset();
        }
        if let Some(lc) = self.lc.as_mut() {
            lc.reset();
        }
        self.last_exit = Instant::now();
        self.look_secs = 0.0;
        self.paused_at = None;
    }

    /// What guest RAM costs: the base's nonzero pages and RAM's own pages (pages of 4 KiB).
    pub fn ram_pages(&self) -> (usize, usize) {
        let base = self.base.as_ref().map(|b| b.pages()).unwrap_or(0);
        (base, self.ram.private_pages(self.base.as_deref()).len())
    }

    // ---------------- fingerprints ----------------
    /// All of guest RAM into the hash. From the fingerprint epoch 4 by its tree of page hashes
    /// ([`Mem::tree_hash`]). Before, page by page in order (the same value as `mix64` over
    /// the whole RAM: every page is a multiple of 8 bytes): RAM's own pages from RAM, the others
    /// from the base, the base's zero pages without reading them.
    fn ram_hash(&self, mut h: u64) -> u64 {
        if self.ram_tree {
            // Milestone 576 (tentative number): the page map's read on its own clock
            let t = self.ph.is_some().then(Instant::now);
            let own = self.ram.private_pages(self.base.as_deref());
            self.ph_add(crate::phases::Part::FpMap, t);
            if let Some(ph) = self.ph.as_ref() {
                ph.own_pages(true, own.len() as u64);
            }
            return self.ram.tree_hash_own(h, self.base.as_deref(), &own);
        }
        static ZERO: [u8; PAGE] = [0; PAGE];
        let own = self.ram.private_pages(self.base.as_deref());
        let mut i = 0;
        for k in 0..self.ram.len() / PAGE {
            let page = if i < own.len() && own[i] as usize == k {
                i += 1;
                self.ram.page(k)
            } else {
                match self.base.as_deref().filter(|b| b.nonzero(k)) {
                    Some(b) => b.page(k),
                    None => &ZERO,
                }
            };
            h = mix64(page, h);
        }
        h
    }

    /// All of guest RAM into the portable fingerprint ([`crate::portable::view`]): each page as
    /// the view reads it, by the tree of page hashes (an image of epoch 4 or later,
    /// [`Mem::portable_tree_hash`], whose base pages hash once per base since Milestone 474,
    /// tentative number) or page by page, which reads every nonzero page. `xsave`: a v3 guest.
    fn ram_hash_portable(&self, h: u64, xsave: bool) -> u64 {
        use crate::portable::view;
        let rules = crate::portable::Rules {
            xsave,
            stale: self.stale_fxsave,
        };
        if self.ram_tree {
            // the base's pages by their portable leaves, made once per base (Milestone 474,
            // tentative number)
            return self.ram.portable_tree_hash(h, self.base.as_deref(), rules);
        }
        let n = self.ram.len() / PAGE;
        let mut own = vec![0u64; n.div_ceil(64)];
        for k in self.ram.private_pages(self.base.as_deref()) {
            own[k as usize / 64] |= 1 << (k % 64);
        }
        let base = self.base.as_deref();
        let ram = self.ram.bytes();
        let page = |k: usize| -> Option<&[u8]> {
            if k >= n {
                None
            } else if own[k / 64] & (1 << (k % 64)) != 0 {
                Some(&ram[k * PAGE..(k + 1) * PAGE])
            } else {
                base.filter(|b| b.nonzero(k)).map(|b| b.page(k))
            }
        };
        let leaf = |k: usize, f: &dyn Fn(&[u8]) -> u64| -> Option<u64> {
            let p = page(k)?;
            let prev = k.checked_sub(1).and_then(page);
            let mut out = [0u8; PAGE];
            Some(if view(prev, p, page(k + 1), rules, &mut out) {
                f(&out)
            } else {
                f(p)
            })
        };
        static ZERO: [u8; PAGE] = [0; PAGE];
        let mut h = h;
        for k in 0..n {
            let before = h;
            h = leaf(k, &|p| mix64(p, before)).unwrap_or_else(|| mix64(&ZERO, before));
        }
        h
    }

    /// The run engine's fingerprint (hydo-hvm's `xfp` with this machine's parts): the console,
    /// the vCPU, the machine state without statistics, the RAM size, the devices and all RAM.
    pub fn xfp(&self) -> u64 {
        let t = self.ph.is_some().then(Instant::now);
        let fp = self.xfp_inner();
        if let (Some(ph), Some(t)) = (self.ph.as_ref(), t) {
            ph.add(crate::phases::Part::Fp, t.elapsed().as_secs_f64());
        }
        fp
    }

    fn xfp_inner(&self) -> u64 {
        let mut s = self.cpus[0].save();
        if !self.stale_events || self.spin_state {
            // KVM's leftovers of a finished event depend on the host (CpuState docs): left out
            // since fingerprint epoch 2; an epoch-1 image keeps them unless the full-state cycles
            // (which turn the dirty-page log on at host-timed kicks) run, as at epoch 1
            s = s.without_stale_events();
        }
        if !self.host_dr6 {
            // DR6's bits of features the guest does not have read as the host's CPU left them
            // (open item 102): left out since fingerprint epoch 3
            s = s.without_host_dr6(self.cpus[0].host_dr6_bits());
        }
        if self.portable_fp {
            // Milestone 457: what the CPU writes otherwise on AMD and Intel reads as one value
            s = s.portable();
        }
        let mut h = fnv(
            if self.portable_fp {
                crate::portable::PREFIX
            } else {
                b"hydo-kvm-v1"
            },
            OFFSET,
        );
        h = fnv_u64(self.m.console_len, h);
        h = fnv(&self.console[..self.m.console_len as usize], h);
        h = s.hash(h);
        h = fnv(&self.m.without_stats().bytes(), h);
        h = fnv_u64(self.ram_size, h);
        if self.vio.attached() {
            h = self.vio.hash(h);
        }
        let mut h = if self.portable_fp {
            // a v3 guest (XCR0 is 0 at v2) saves XSAVE images in its RAM
            self.ram_hash_portable(h, s.xcr0 != 0)
        } else {
            self.ram_hash(h)
        };
        if let Some(sm) = &self.smp {
            self.tsd_guard(sm);
            // several vCPUs: the other vCPUs and the several-vCPU state, after every part of a
            // one-vCPU fingerprint (none of it exists with one vCPU)
            h = fnv(b"smp", h);
            for c in &self.cpus[1..] {
                let mut s = c.save().without_stale_events();
                if !self.host_dr6 {
                    s = s.without_host_dr6(c.host_dr6_bits());
                }
                if self.portable_fp {
                    s = s.portable();
                }
                h = s.hash(h);
            }
            h = fnv(&sm.bytes(), h);
        }
        h
    }

    /// Several vCPUs, at every fingerprint: when vCPU 0 has CR4.TSD set (the guest kernel makes
    /// user-space RDTSC fault and emulates it with the exit clock), every vCPU that started must
    /// have it too. A vCPU without it reads the host's TSC in user space with no exit to show it,
    /// so the run is not deterministic; it ends here (the determinism bug of Milestone 219, where
    /// the guest kernel set TSD on the boot CPU only). User code seldom makes an exit, so a check
    /// of user code at the turn ends would not see it.
    fn tsd_guard(&self, sm: &Smp) {
        if !self.cpus[0].tsd() {
            return;
        }
        for i in 1..self.cpus.len() {
            let up = sm.started.get(i).copied().unwrap_or(false)
                && sm.run.get(i).is_some_and(|r| *r != Run::WaitSipi);
            if up && !self.cpus[i].tsd() {
                fatal(
                    3,
                    &format!(
                        "hydo-kvm: vCPU {i} runs with CR4.TSD clear while vCPU 0 has it set: its user-space RDTSC reads the host's TSC; the guest kernel must set TSD on every CPU"
                    ),
                );
            }
        }
    }

    /// The parts of the end state, for HYDO_KVM_DIAG.
    pub fn diag_lines(&self, phase: &str) -> String {
        use std::fmt::Write as _;
        let s = self.cpu().save();
        let mut t = String::new();
        let cl = self.m.console_len;
        let _ = writeln!(
            t,
            "{phase} console {:016x} len {cl}",
            fnv(&self.console[..cl as usize], OFFSET)
        );
        let _ = writeln!(t, "{phase} cpu {:016x}", s.hash(OFFSET));
        let _ = writeln!(t, "{phase} regs {:?}", s.regs);
        let _ = writeln!(
            t,
            "{phase} sregs {:016x} xsave {:016x} xcr0 {:#x} msrs {:x?}",
            fnv(format!("{:?}", s.sregs).as_bytes(), OFFSET),
            fnv(format!("{:?}", s.xsave).as_bytes(), OFFSET),
            s.xcr0,
            s.msrs
        );
        let _ = writeln!(t, "{phase} events {:?}", s.events);
        let _ = writeln!(t, "{phase} debugregs {:x?}", s.debugregs);
        // every part of the fingerprint's vCPU state on its own line, so that two hosts' lines
        // name the part that differs (open item 102)
        let sr = &s.sregs;
        for (name, g) in [
            ("cs", &sr.cs),
            ("ds", &sr.ds),
            ("es", &sr.es),
            ("fs", &sr.fs),
            ("gs", &sr.gs),
            ("ss", &sr.ss),
            ("tr", &sr.tr),
            ("ldt", &sr.ldt),
        ] {
            let _ = writeln!(
                t,
                "{phase} seg {name} sel {:#06x} base {:#x} limit {:#x} type {} p {} dpl {} db {} s {} l {} g {} avl {} unusable {}",
                g.selector, g.base, g.limit, g.type_, g.present, g.dpl, g.db, g.s, g.l, g.g,
                g.avl, g.unusable
            );
        }
        let _ = writeln!(
            t,
            "{phase} dt gdt {:#x}/{:#x} idt {:#x}/{:#x}",
            sr.gdt.base, sr.gdt.limit, sr.idt.base, sr.idt.limit
        );
        let _ = writeln!(
            t,
            "{phase} cr cr0 {:#x} cr2 {:#x} cr3 {:#x} cr4 {:#x} cr8 {:#x} efer {:#x} apic_base {:#x} irq_bitmap {:x?}",
            sr.cr0, sr.cr2, sr.cr3, sr.cr4, sr.cr8, sr.efer, sr.apic_base, sr.interrupt_bitmap
        );
        let f = &s.fpu;
        let _ = writeln!(
            t,
            "{phase} fpu fcw {:#x} fsw {:#x} ftwx {:#x} fop {:#x} fip {:#x} fdp {:#x} mxcsr {:#x} fpr {:016x} xmm {:016x}",
            f.fcw,
            f.fsw,
            f.ftwx,
            f.last_opcode,
            f.last_ip,
            f.last_dp,
            f.mxcsr,
            fnv(format!("{:?}", f.fpr).as_bytes(), OFFSET),
            fnv(format!("{:?}", f.xmm).as_bytes(), OFFSET)
        );
        // the XSAVE image's legacy area and header (576 bytes): MXCSR_MASK and the words the
        // fingerprint leaves out are here too
        let n = s.xsave.len().min(144);
        let _ = writeln!(t, "{phase} xsave-head {:08x?}", &s.xsave[..n]);
        let cpuid = self.cpu().cpuid_now();
        let mut ch = OFFSET;
        for e in &cpuid {
            for v in [e.function, e.index, e.flags, e.eax, e.ebx, e.ecx, e.edx] {
                ch = fnv(&v.to_le_bytes(), ch);
            }
        }
        let _ = writeln!(t, "{phase} cpuid {ch:016x} entries {}", cpuid.len());
        for e in &cpuid {
            let _ = writeln!(
                t,
                "{phase} cpuid {:08x}.{:x} flags {:x} {:08x} {:08x} {:08x} {:08x}",
                e.function, e.index, e.flags, e.eax, e.ebx, e.ecx, e.edx
            );
        }
        let mb = self.m.without_stats().bytes();
        let mb: String = mb.iter().map(|b| format!("{b:02x}")).collect();
        let _ = writeln!(t, "{phase} mach-bytes {mb}");
        if self.vio.attached() {
            let _ = writeln!(t, "{phase} vio {:016x}", self.vio.hash(OFFSET));
        }
        let _ = writeln!(t, "{phase} ram-all {:016x}", self.ram_hash(OFFSET));
        if self.portable_fp {
            // the RAM as the portable fingerprint reads it (Milestone 460, tentative number)
            let _ = writeln!(
                t,
                "{phase} ram-portable {:016x} cpu-portable {:016x}",
                self.ram_hash_portable(OFFSET, s.xcr0 != 0),
                s.clone().portable().hash(OFFSET)
            );
        }
        let _ = writeln!(
            t,
            "{phase} mach {:016x} exits {} vtime {}",
            fnv(&self.m.without_stats().bytes(), OFFSET),
            self.m.exits,
            self.m.vtime
        );
        if let Some(sm) = &self.smp {
            // several vCPUs: each vCPU's state (the lines above are the running vCPU's) and the
            // several-vCPU state, so that two runs' diagnostics show which part differs
            for (i, c) in self.cpus.iter().enumerate() {
                let s = c.save().without_stale_events();
                let _ = writeln!(
                    t,
                    "{phase} vcpu{i} {:016x} sregs {:016x} xsave {:016x} run {:?} regs {:?}",
                    s.hash(OFFSET),
                    fnv(format!("{:?}", s.sregs).as_bytes(), OFFSET),
                    fnv(format!("{:?}", s.xsave).as_bytes(), OFFSET),
                    sm.run[i],
                    s.regs
                );
                let _ = writeln!(
                    t,
                    "{phase} vcpu{i} apic {:016x}",
                    fnv(&sm.apic[i].bytes(), OFFSET)
                );
                // the vCPU as the portable fingerprint reads it, and its XSAVE header's
                // XSTATE_BV (a v3 guest; Milestone 460, tentative number)
                let bv = s
                    .xsave
                    .get(crate::cpu::XSTATE_BV_WORD)
                    .copied()
                    .unwrap_or(0);
                let _ = writeln!(
                    t,
                    "{phase} vcpu{i} portable {:016x} xstate_bv {bv:#x} fpu fip {:#x} fop {:#x}",
                    s.clone().portable().hash(OFFSET),
                    s.fpu.last_ip,
                    s.fpu.last_opcode
                );
            }
            let _ = writeln!(
                t,
                "{phase} smp {:016x} cur {} left {} turns {} exits {:?}",
                fnv(&sm.bytes(), OFFSET),
                sm.cur,
                sm.left,
                sm.turns,
                sm.exits
            );
        }
        let ram = self.ram.bytes();
        let mut o = 0usize;
        while o < ram.len() {
            let e = (o + (1 << 20)).min(ram.len());
            let _ = writeln!(t, "{phase} ram@{o:08x} {:016x}", mix64(&ram[o..e], OFFSET));
            o = e;
        }
        t
    }

    /// The statistics line of a phase.
    pub fn stats(&self) -> String {
        let m = &self.m;
        let mut t = format!(
            "exits {} io {} mmio {} msr {} hlt {} (jumps {}) windows {} irqs {} clock reads {} unknown {} kicks {} spins resolved {}",
            m.exits, m.n_io, m.n_mmio, m.n_msr, m.n_hlt, m.n_hlt_jump, m.n_window, m.n_irq,
            m.n_clock, m.n_unknown, self.kicks, m.n_spin
        );
        if self.spin_state {
            t.push_str(&format!(
                " full-state cycles resolved {} (looks that proved nothing {})",
                self.state_cycles, self.state_gave_up
            ));
        }
        if let Some(bt) = &self.bt {
            t.push_str(&format!(" {}", bt.stats()));
        }
        if let Some(sc) = &self.sc {
            t.push_str(&format!(
                " system calls {} (clock events {}, every {}th)",
                sc.hits, sc.events, sc.k
            ));
        }
        if self.m.pv != 0 {
            t.push_str(&format!(
                " clock page: reads {}, system-call clock events {}, kicks without a look {}",
                self.pv_reads, self.pv_events, self.pv_kicks_run_on
            ));
        }
        if self.cons_writes != 0 || self.cons_reads != 0 {
            t.push_str(&format!(
                " console strings: {} writes, {} bytes; {} reads, {} typed bytes",
                self.cons_writes, self.cons_bytes, self.cons_reads, self.cons_rx_bytes
            ));
        }
        if let Some(ns) = self.wc_ns {
            t.push_str(&format!(
                " work clock: {} branches, {} ns each",
                self.wc_branches, ns
            ));
        }
        if let Some(sm) = &self.smp {
            t.push_str(&format!(
                " turns {} exits per vCPU {:?}",
                sm.turns, sm.exits
            ));
        }
        if self.rw.on || self.rw.proven != 0 {
            let r = &self.rw;
            t.push_str(&format!(
                " counter loops proven {} resolved {} (rewind mode {}, checkpoints {}, exits replayed {})",
                r.proven,
                r.resolved,
                if r.on { "on" } else { "off" },
                r.checkpoints,
                r.replayed_exits
            ));
        }
        t
    }
}

/// A counter loop ending at the last of `states` (`flows[i]` the instruction executed at
/// `states[i]`): two passes back to the same instruction that [`crate::spin::counter_loop`]
/// proves infinite, and the pass's canonical instruction ([`crate::spin::canonical_pc`]).
fn counter_of(states: &[crate::abi::kvm_regs], flows: &[crate::spin::Flow]) -> Option<Option<u64>> {
    let n = states.len().checked_sub(1)?;
    let rip = states[n].rip;
    let mut tried = 0;
    for p in 1..=(n / 2).min(1024) {
        if states[n - p].rip != rip {
            continue;
        }
        tried += 1;
        if tried > 16 {
            break;
        }
        if crate::spin::counter_loop(&states[n - 2 * p..=n], &flows[n - 2 * p..n]) {
            return Some(crate::spin::canonical_pc(&states[n - p..n]));
        }
    }
    None
}

/// The devices' view of RAM in two blocks (`hydo_hvm::virtio::Ram::high`) for a guest of more
/// than 3 GiB: the same rule as [`crate::layout::ram_offset`].
fn ram_high(ram_size: u64) -> Option<(u64, u64)> {
    let b = crate::layout::ram_blocks(ram_size);
    b.get(1).map(|&(at, off, _)| (off, at))
}

/// A guest virtual address through the guest's 4-level page tables at `cr3`: the offset in
/// `ram` (the RAM buffer, [`crate::layout::ram_offset`]) of the physical address it maps to, or
/// None when it is not mapped to RAM.
pub fn translate(ram: &[u8], cr3: u64, va: u64) -> Option<u64> {
    const ADDR: u64 = 0x000f_ffff_ffff_f000;
    let len = ram.len() as u64;
    let rd = |pa: u64| -> Option<u64> {
        let o = crate::layout::ram_offset(len, pa, 8)?;
        ram.get(o..o + 8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    };
    let off = |pa: u64| crate::layout::ram_offset(len, pa, 1).map(|o| o as u64);
    let mut table = cr3 & ADDR;
    for (level, shift) in [(4u32, 39u32), (3, 30), (2, 21), (1, 12)] {
        let e = rd(table + ((va >> shift) & 0x1ff) * 8)?;
        if e & 1 == 0 {
            return None;
        }
        if (level == 3 || level == 2) && e & 0x80 != 0 {
            let size = 1u64 << shift;
            let pa = (e & ADDR & !(size - 1)) | (va & (size - 1));
            // a large page may point past guest RAM (the guest writes its page tables)
            return off(pa);
        }
        table = e & ADDR;
    }
    off(table | (va & 0xfff))
}

/// Milestone 517 (tentative number): whether the 4-level page tables at `cr3` map `va` as code
/// that user mode may run: present, user, and not no-execute at every level.
pub fn user_code(ram: &[u8], cr3: u64, va: u64) -> bool {
    const ADDR: u64 = 0x000f_ffff_ffff_f000;
    const NX: u64 = 1 << 63;
    let len = ram.len() as u64;
    let rd = |pa: u64| -> Option<u64> {
        let o = crate::layout::ram_offset(len, pa, 8)?;
        ram.get(o..o + 8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    };
    let mut table = cr3 & ADDR;
    for (level, shift) in [(4u32, 39u32), (3, 30), (2, 21), (1, 12)] {
        let Some(e) = rd(table + ((va >> shift) & 0x1ff) * 8) else {
            return false;
        };
        if e & 1 == 0 || e & 4 == 0 || e & NX != 0 {
            return false;
        }
        if (level == 3 || level == 2) && e & 0x80 != 0 {
            return true;
        }
        table = e & ADDR;
    }
    true
}

impl Drop for Vmm {
    fn drop(&mut self) {
        self.watch.stop.store(true, Ordering::Relaxed);
        if let Some(t) = &mut self.trace {
            let _ = t.flush();
        }
        self.cpus.clear();
        if let Ok(mut k) = self.kicker.lock() {
            *k = None;
        }
        if let Some(j) = self.wd.take() {
            let _ = j.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milestone 454: a seeded clock read's amount is a pure function of the vCPU and the clock,
    /// at most JITTER_MASK, and it varies from one value of the clock to the next (Go's FIPS
    /// entropy test fails on 41 equal low bytes in a row).
    #[test]
    fn clock_read_amounts_are_seeded_bounded_and_varied() {
        let mut seen = std::collections::BTreeSet::new();
        let mut t = 1_000_000u64;
        for _ in 0..1024 {
            let j = jitter(0, t);
            assert!(j <= JITTER_MASK);
            assert_eq!(j, jitter(0, t));
            seen.insert(j);
            t += 2500 + j;
        }
        assert!(seen.len() > 600, "{} distinct amounts", seen.len());
        assert_ne!(
            (0..64).map(|k| jitter(0, k)).collect::<Vec<_>>(),
            (0..64).map(|k| jitter(1, k)).collect::<Vec<_>>()
        );
    }

    fn put(ram: &mut [u8], gpa: u64, v: u64) {
        let o = crate::layout::ram_offset(ram.len() as u64, gpa, 8).unwrap();
        ram[o..o + 8].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn page_tables_and_pages_above_4_gib_are_read_from_the_high_block() {
        let len = 4usize << 30; // 3 GiB low, 1 GiB at 4 GiB
        let mut ram = vec![0u8; len];
        let hi = crate::layout::RAM_HIGH_BASE;
        // PML4 at 0x1000 -> PDPT in the high block -> PD at 0x3000 -> PT in the high block
        put(&mut ram, 0x1000, (hi + 0x2000) | 3);
        put(&mut ram, hi + 0x2000, 0x3000 | 3);
        put(&mut ram, 0x3000, (hi + 0x5000) | 3);
        put(&mut ram, hi + 0x5000, (hi + 0x10_0000) | 3); // va 0 -> 4 GiB + 1 MiB
        put(&mut ram, hi + 0x5000 + 8, 0xC000_0000 | 3); // va 0x1000 -> the hole
        put(&mut ram, 0x3000 + 8, (hi + 0x20_0000) | 0x83); // va 2 MiB: a 2 MiB page
        let off = |gpa| crate::layout::ram_offset(len as u64, gpa, 1).map(|o| o as u64);
        assert_eq!(translate(&ram, 0x1000, 0x123), off(hi + 0x10_0123));
        assert_eq!(off(hi + 0x10_0123), Some(0xC000_0000 + 0x10_0123));
        assert_eq!(translate(&ram, 0x1000, 0x1000), None, "the hole is not RAM");
        assert_eq!(translate(&ram, 0x1000, 0x20_0042), off(hi + 0x20_0042));
        // below 3 GiB the offset is the address, as it always was
        let mut small = vec![0u8; 64 << 20];
        put(&mut small, 0x1000, 0x2000 | 3);
        put(&mut small, 0x2000, 0x3000 | 3);
        put(&mut small, 0x3000, 0x83);
        assert_eq!(translate(&small, 0x1000, 0x1234), Some(0x1234));
        assert_eq!(translate(&small, 0x1000, 0x40_0000), None);
    }

    #[test]
    fn the_devices_see_the_same_two_blocks() {
        use hydo_hvm::virtio::Ram;
        let len = 4u64 << 30;
        let mut b = vec![0u8; len as usize];
        let high = ram_high(len);
        assert_eq!(high, Some((0xC000_0000, 0x1_0000_0000)));
        assert_eq!(ram_high(3 << 30), None);
        let ram = Ram {
            b: &mut b,
            base: 0,
            high,
            dirty: None,
        };
        for (gpa, n) in [
            (0u64, 8u64),
            (0xC000_0000 - 8, 8),
            (0xC000_0000 - 4, 8),
            (0xC000_0000, 4),
            (0xD000_0000, 4),
            (0x1_0000_0000 - 4, 8),
            (0x1_0000_0000, 4096),
            (0x1_4000_0000 - 8, 8),
            (0x1_4000_0000 - 4, 8),
        ] {
            assert_eq!(
                ram.offset(gpa, n),
                crate::layout::ram_offset(len, gpa, n),
                "{gpa:#x}+{n}"
            );
        }
    }
}
