//! The system-call clock (Milestone 498, tentative number): a guest thread that loops through
//! system calls without a VM exit moves the guest's clock, so the guest's timer interrupt comes
//! and its kernel can preempt the thread.
//!
//! # Why
//!
//! The engine's clock moves only at VM exits ([`crate::vmm`], "The clock"). A system call is no
//! VM exit: `SYSCALL` enters the guest kernel, and a call that neither blocks nor reads the clock
//! (`poll` with a zero timeout, a `read` of a pipe that has data, `futex` wakes) returns without
//! one. A thread that loops through such calls while it waits for another thread of the same
//! vCPU therefore waits forever: the other thread needs the CPU, the kernel gives it the CPU at a
//! timer tick, and the tick comes only when the clock reaches it. The run ends as a SPIN.
//!
//! Erlang's virtual machine does this. Its auxiliary thread `erts_aux_1` waits for the progress
//! of the schedulers in a loop of `poll` and `read` calls, while the scheduler threads wait on
//! the run queue for the vCPU. On a real CPU the tick takes the CPU from the auxiliary thread
//! after a few milliseconds. RabbitMQ's boot ended as a SPIN on KVM for this reason, with or
//! without Erlang's busy waits (`+sbwt none`), on Intel and AMD hosts.
//!
//! # The rule
//!
//! A hardware breakpoint at the guest kernel's system-call entry (the `LSTAR` MSR, which the
//! kernel sets once at boot) stops the vCPU at every `SYSCALL`. The stop is no exit of the
//! guest: the engine counts it and resumes the vCPU over the instruction (`RFLAGS.RF`, as the
//! function contracts' breakpoints do, [`crate::contracts`]). The count starts at 0 at every VM
//! exit. Every `k`-th system call of a stretch without a VM exit is a clock event
//! ([`crate::cpu::Exit::SysClock`]): it counts as one exit, the clock moves by `steps` steps
//! (by default 8 for 64 calls: a system call costs an eighth of an exit's step, about 312 ns),
//! the count starts again, and the interrupt rule runs as at any exit. The vCPU is at the kernel's entry then, with
//! interrupts off, so a due timer interrupt is taken at the first instruction where the kernel
//! enables them again, through the interrupt window.
//!
//! The count is a function of the guest's execution alone: every system call stops at the
//! breakpoint, and the count is 0 at every exit, where every snapshot and every checkpoint of
//! the rewind mode is taken. So it is in no snapshot and no fingerprint, and a run restored from
//! a snapshot counts as the run that took it.
//!
//! A stretch with fewer than `k` system calls runs as it did before, so a run whose stretches
//! all stay below `k` keeps its fingerprint. A run with a longer stretch moves.
//!
//! # Where the count must not miss a call
//!
//! - A run that starts while KVM refuses the breakpoints (an exception waits to be delivered)
//!   counts nothing until the next exit ([`SysClock::armed`]), so a breakpoint that goes in at a
//!   later kick (a host time) does not count part of a stretch.
//! - The spin observer's single steps keep the breakpoints out, but they step only loads,
//!   compares and jumps, never `SYSCALL`.
//! - A full-state cycle whose pass makes a system call is not resolved by the observer: the
//!   system calls move the clock, and the cycle is no cycle of the guest's execution any more
//!   ([`crate::vmm::Vmm::observe_state`]).
//! - The branch tick's landing steps with the trap flag over `SYSCALL`, and the function
//!   contracts use the same debug registers: the engine turns the system-call clock off with
//!   either ([`crate::serve`]).

/// The number of system calls in a stretch without an exit that makes one clock event, by
/// default.
pub const DEFAULT_K: u64 = 64;

/// The steps of the clock that one event moves, by default: an eighth of an exit's step per
/// system call, about 312 ns at the default step of 2,500 ns, near what a system call takes on
/// a real CPU. A clock that ran faster would make a program's timeouts expire after less of its
/// work than on a real machine.
pub const DEFAULT_STEPS: u64 = 8;

/// `HYDO_KVM_SYSCALL_CLOCK`'s value other than `0`: `k` (the event moves the clock by `k`
/// steps), `k:steps`, or anything else for the defaults.
pub fn parse(v: &str) -> (u64, u64) {
    let mut it = v.trim().splitn(2, ':');
    let k = it
        .next()
        .and_then(|w| w.trim().parse::<u64>().ok())
        .filter(|&k| k > 0);
    let s = it
        .next()
        .and_then(|w| w.trim().parse::<u64>().ok())
        .filter(|&s| s > 0);
    match (k, s) {
        (Some(k), Some(s)) => (k, s),
        (Some(k), None) => (k, k),
        _ => (DEFAULT_K, DEFAULT_STEPS),
    }
}

/// The system-call clock's state. Only `entry` outlives an exit; the count is 0 at every exit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SysClock {
    /// system calls per clock event
    pub k: u64,
    /// steps of the clock per event
    pub steps: u64,
    /// the guest kernel's system-call entry (`LSTAR`), once the kernel has set it
    pub entry: Option<u64>,
    /// system calls since the last exit
    pub n: u64,
    /// whether the breakpoint was in the vCPU when the current stretch started: a stretch
    /// without it counts nothing
    pub armed: bool,
    /// stops at the breakpoint (statistics)
    pub hits: u64,
    /// system calls counted, in stretches that count ([`SysClock::armed`]): the full-state
    /// cycles compare it before and after a pass
    pub counted: u64,
    /// clock events (statistics)
    pub events: u64,
}

impl SysClock {
    pub fn new(k: u64, steps: u64) -> SysClock {
        SysClock {
            k: k.max(1),
            steps: steps.max(1),
            entry: None,
            n: 0,
            armed: false,
            hits: 0,
            counted: 0,
            events: 0,
        }
    }

    /// A stop at the breakpoint: whether this call is the clock event. The caller resumes the
    /// vCPU over the instruction when it is not; when it is, the vCPU stays before it, and the
    /// next run stops there again and counts that stop as the first call after the event.
    pub fn hit(&mut self) -> bool {
        self.hits += 1;
        if !self.armed {
            return false;
        }
        self.counted += 1;
        self.n += 1;
        self.n >= self.k
    }

    /// An exit, or the clock event itself: the count starts again.
    pub fn reset(&mut self) {
        self.n = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kth_call_of_a_stretch_is_the_event() {
        let mut s = SysClock::new(3, 3);
        s.armed = true;
        assert!(!s.hit());
        assert!(!s.hit());
        assert!(s.hit());
        s.reset();
        assert!(!s.hit());
        s.reset(); // an exit
        assert!(!s.hit());
        assert!(!s.hit());
        assert!(s.hit());
        assert_eq!(s.hits, 7);
    }

    #[test]
    fn the_variable_s_values() {
        assert_eq!(parse("16"), (16, 16));
        assert_eq!(parse("16:2"), (16, 2));
        assert_eq!(parse(" 64 : 8 "), (64, 8));
        assert_eq!(parse("on"), (DEFAULT_K, DEFAULT_STEPS));
        assert_eq!(parse("8:0"), (8, 8));
    }

    #[test]
    fn a_stretch_without_the_breakpoint_counts_nothing() {
        let mut s = SysClock::new(1, 1);
        assert!(!s.hit());
        assert_eq!(s.n, 0);
        s.armed = true;
        assert!(s.hit());
    }
}
