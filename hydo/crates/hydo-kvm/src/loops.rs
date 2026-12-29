//! The loop clock (Milestone 514, tentative number): a guest thread that loops in user code
//! without a system call and without a VM exit moves the guest's clock, so the guest's timer
//! interrupt comes and its kernel can preempt the thread.
//!
//! # Why
//!
//! The engine's clock moves only at VM exits ([`crate::vmm`], "The clock"), and since Milestone
//! 498 at the system-call clock's events ([`crate::syscalls`]). A thread that spins in user code
//! on memory that another thread of the same vCPU must change makes neither. The other thread
//! needs the CPU, the guest kernel gives it the CPU at a timer tick, and the tick never comes.
//! The spin observer resolves such a loop only when its passes store nothing or the whole
//! machine repeats; a loop that changes memory in every pass (a counter, a random state, a
//! timestamp) is neither, and the run ends as a SPIN. Log4j2's asynchronous logger in Pulsar's
//! boot, RocketMQ's `TimerFlushService` and MongoDB's `OplogWriter` end this way on KVM.
//!
//! # The rule
//!
//! The schedule's host token `loop=<hex>[,<hex>]` names up to [`MAX`] addresses of user code. A
//! hardware breakpoint at each stops the vCPU at every arrival there, from the start of the
//! conversation (the boot, or the run of a fresh boot). The stop is no exit: the engine counts
//! it and resumes the vCPU over the instruction (`RFLAGS.RF`), as the system-call clock does.
//! The count starts at 0 at every VM exit. Every `k`-th arrival of a stretch without an exit is
//! a clock event ([`crate::cpu::Exit::LoopClock`]): it counts as one exit, the clock moves by
//! `steps` steps, and the interrupt rule runs as at any exit. The vCPU is in user mode with
//! interrupts on, so a due timer interrupt is taken at once, and the guest kernel can preempt
//! the thread. The numbers are the system-call clock's (64 arrivals move the clock 8 steps).
//!
//! The count is a function of the guest's execution alone, and the addresses are a part of the
//! schedule. So a schedule with `loop=` gives one fingerprint in every run, as any schedule does.
//!
//! # Where the address comes from
//!
//! When the engine is about to end a run as a SPIN with the vCPU in user mode, it steps the vCPU
//! with the trap flag for a few thousand instructions and picks one address of the loop with
//! [`canonical`]. The run ends as a SPIN whose words name the address
//! ([`hydo_engine_proto::spin_loop_words`]), and the host runs the schedule again with the
//! address in `loop=`. The SPIN is decided where the loop never ends, so the stuck stretch is the
//! same in every run; [`canonical`] picks the same address wherever in the loop the steps
//! started. The steps change the guest, but that run is not reported.
//!
//! # Where the count must not miss an arrival
//!
//! - A run that starts while KVM refuses the breakpoints counts nothing until the next exit
//!   ([`LoopClock::armed`]), as for the system-call clock.
//! - The spin observer's steps keep the breakpoints out. Its look gives up before it would step
//!   an instruction at one of the addresses, so the arrival is the breakpoint's when the guest
//!   goes on.
//! - A full-state look whose passes arrive at an address proves nothing: the arrivals move the
//!   clock.
//! - The function contracts and the branch tick use the debug registers too: the engine refuses
//!   `loop=` with either.

pub use hydo_engine_proto::loop_clock::{
    canonical, enough, hex_list, is_user, outer_frame, LoopClock, ACTIVE, FIND_STEPS, MAX,
    MIN_PASSES,
};
