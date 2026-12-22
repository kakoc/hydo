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

/// Addresses in one `loop=` at most: the debug registers are four, the system-call clock takes
/// one, and a full-state look of the spin observer takes one.
pub const MAX: usize = hydo_schedule::LOOP_MAX;

/// The loop clock's state. Only `at` outlives an exit; the count is 0 at every exit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopClock {
    /// the addresses of user code whose arrivals count
    pub at: Vec<u64>,
    /// arrivals per clock event
    pub k: u64,
    /// steps of the clock per event
    pub steps: u64,
    /// arrivals since the last exit
    pub n: u64,
    /// whether the breakpoints were in the vCPU when the current stretch started: a stretch
    /// without them counts nothing
    pub armed: bool,
    /// stops at the breakpoints (statistics)
    pub hits: u64,
    /// arrivals counted, in stretches that count: the full-state cycles compare it before and
    /// after a pass
    pub counted: u64,
    /// clock events (statistics)
    pub events: u64,
}

impl LoopClock {
    pub fn new(at: &[u64], k: u64, steps: u64) -> LoopClock {
        LoopClock {
            at: at.iter().take(MAX).copied().collect(),
            k: k.max(1),
            steps: steps.max(1),
            n: 0,
            armed: false,
            hits: 0,
            counted: 0,
            events: 0,
        }
    }

    /// Whether `pc` is one of the addresses.
    pub fn has(&self, pc: u64) -> bool {
        self.at.contains(&pc)
    }

    /// A stop at a breakpoint: whether this arrival is the clock event. The caller resumes the
    /// vCPU over the instruction when it is not; when it is, the vCPU stays before it, and the
    /// next run stops there again and counts that stop as the first arrival after the event.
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

/// The boundary of user addresses: x86-64's lower half.
pub const USER_TOP: u64 = 1 << 47;

/// One address of a loop, from the instruction pointers and stack pointers of consecutive steps
/// of one thread that loops (`(pc, sp)`; kernel addresses are skipped), or None.
///
/// The address must be the same wherever in the loop the steps started, and the loop must pass
/// it in every pass:
///
/// - The hot addresses are those reached at least 90 per cent as often as the most frequent
///   one. Every address of the loop's own path is reached once per pass, and the steps cover
///   many passes, so the start of the steps changes each count by at most one. An address of a
///   branch taken in every other pass is reached about half as often, and stays out.
/// - Among the hot addresses, those of the outermost frame: the highest stack pointer at which
///   one was reached. A function that the loop calls runs deeper. It may be a helper that much
///   other code calls, where a breakpoint would stop the guest often.
/// - Of these, the smallest address. `ok` can refuse an address (the Mac engine takes only a
///   branch, which it can emulate).
pub fn canonical(steps: &[(u64, u64)], ok: &dyn Fn(u64) -> bool) -> Option<u64> {
    use std::collections::BTreeMap;
    // per address: how often it was reached, and the stack pointer at its first arrival
    let mut seen: BTreeMap<u64, (u64, u64)> = BTreeMap::new();
    for &(pc, sp) in steps {
        if pc >= USER_TOP {
            continue;
        }
        let e = seen.entry(pc).or_insert((0, sp));
        e.0 += 1;
    }
    let most = seen.values().map(|v| v.0).max()?;
    if most < MIN_PASSES {
        return None; // too few passes to tell the loop's path
    }
    let hot: Vec<(u64, u64)> = seen
        .iter()
        .filter(|(_, v)| v.0 * 10 >= most * 9)
        .map(|(&pc, v)| (pc, v.1))
        .collect();
    let top = hot.iter().map(|h| h.1).max()?;
    hot.iter()
        .filter(|h| h.1 == top && ok(h.0))
        .map(|h| h.0)
        .min()
}

/// Passes of the loop that [`canonical`] needs at least.
pub const MIN_PASSES: u64 = 32;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kth_arrival_of_a_stretch_is_the_event() {
        let mut l = LoopClock::new(&[0x1000], 3, 2);
        l.armed = true;
        assert!(!l.hit());
        assert!(!l.hit());
        assert!(l.hit());
        l.reset();
        assert!(!l.hit());
        l.reset(); // an exit
        assert!(!l.hit());
        assert!(!l.hit());
        assert!(l.hit());
        assert_eq!((l.hits, l.counted), (7, 7));
        let mut off = LoopClock::new(&[0x1000], 1, 1);
        assert!(
            !off.hit(),
            "a stretch without the breakpoints counts nothing"
        );
        assert_eq!(off.counted, 0);
    }

    #[test]
    fn at_most_max_addresses() {
        let l = LoopClock::new(&[1, 2, 3, 4, 5], 64, 8);
        assert_eq!(l.at.len(), MAX);
        assert!(l.has(1) && !l.has(5));
    }

    /// A loop of `body` (addresses at one stack pointer) with a call of `callee` (deeper), from
    /// step `from` of the pass, for `passes` passes.
    fn trace(body: &[u64], callee: &[u64], from: usize, passes: usize) -> Vec<(u64, u64)> {
        let mut pass: Vec<(u64, u64)> = Vec::new();
        for (i, &a) in body.iter().enumerate() {
            pass.push((a, 0x7000));
            if i == 1 {
                for &c in callee {
                    pass.push((c, 0x6ff0));
                }
            }
        }
        pass.iter()
            .cycle()
            .skip(from)
            .take(pass.len() * passes)
            .copied()
            .collect()
    }

    #[test]
    fn the_address_does_not_depend_on_where_the_steps_start() {
        let body = [0x5000_1010, 0x5000_1014, 0x5000_1018, 0x5000_101c];
        // the helper lies below the loop: its address is smaller, but it is deeper
        let callee = [0x4000_0100, 0x4000_0104, 0x4000_0108];
        for from in 0..7 {
            assert_eq!(
                canonical(&trace(&body, &callee, from, 100), &|_| true),
                Some(0x5000_1010),
                "from {from}"
            );
        }
        // the engine may refuse an address: the next one of the outer frame
        assert_eq!(
            canonical(&trace(&body, &callee, 3, 100), &|a| a != 0x5000_1010),
            Some(0x5000_1014)
        );
    }

    #[test]
    fn a_branch_taken_every_other_pass_stays_out() {
        // passes alternate between two paths that share 0x2010 and 0x2018; 0x2000 is on one only
        let a = [(0x2000u64, 0x100u64), (0x2010, 0x100), (0x2018, 0x100)];
        let b = [(0x2010u64, 0x100u64), (0x2014, 0x100), (0x2018, 0x100)];
        let mut t: Vec<(u64, u64)> = Vec::new();
        for i in 0..200 {
            t.extend_from_slice(if i % 2 == 0 { &a } else { &b });
        }
        for from in 0..6 {
            assert_eq!(
                canonical(&t[from..], &|_| true),
                Some(0x2010),
                "from {from}"
            );
        }
    }

    #[test]
    fn kernel_addresses_and_short_traces_give_nothing() {
        let k: Vec<(u64, u64)> = (0..1000).map(|_| (0xffff_ffff_8100_0000, 0)).collect();
        assert_eq!(canonical(&k, &|_| true), None);
        let short: Vec<(u64, u64)> = (0..10).map(|_| (0x1000, 0)).collect();
        assert_eq!(canonical(&short, &|_| true), None);
    }
}
