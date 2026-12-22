//! The loop clock's count and its choice of a loop's address, shared by the KVM and Mac engines
//! (Milestone 514, tentative number; docs/design/exit-free-loops.md, "The loop clock").
//!
//! A thread that loops in user code without a system call and without a VM exit gets no timer
//! interrupt: the engines' clocks move only at exits and at the system-call clock's events
//! ([`crate::syscall_clock`]). The schedule's `loop=` names addresses of such loops. Each engine
//! puts a hardware breakpoint at each, from the start of the conversation, and counts the
//! arrivals without an exit. In a stretch without an exit, the `k`-th arrival is a clock event:
//! one exit that moves the clock by `steps` steps (the system-call clock's numbers). The count is
//! 0 at every exit, so it is in no snapshot and no fingerprint. [`canonical`] picks the address
//! of a loop where an engine is about to end a run as a SPIN. Each engine has its own
//! breakpoints (`hydo_kvm::loops`, `hydo_hvm::loops`).

/// Addresses in one `loop=` at most ([`hydo_schedule::LOOP_MAX`]).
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

/// Whether `pc` is an address of user code: the lower half of the address space on x86-64 and
/// on arm64 (the kernel's addresses have the top bit set on both).
pub fn is_user(pc: u64) -> bool {
    pc >> 63 == 0
}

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
        if !is_user(pc) {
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
