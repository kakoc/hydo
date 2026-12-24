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

/// Addresses whose arrivals count at a time: the first of `loop=` that the running process maps.
/// The KVM engine has four debug registers: the system-call clock takes one, the context switch
/// one, and these two.
pub const ACTIVE: usize = 2;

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
    /// The clock at `at`, in the order of their addresses (Milestone 517, tentative number): the
    /// order in `loop=` changes nothing, so the addresses that one run found are one set.
    pub fn new(at: &[u64], k: u64, steps: u64) -> LoopClock {
        let mut at: Vec<u64> = at.to_vec();
        at.sort_unstable();
        at.dedup();
        at.truncate(MAX);
        LoopClock {
            at,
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

    /// Milestone 517 (tentative number): the loop search adds the address of a loop it found
    /// in the middle of a run ([`search`]). False: the address is there already, or there is no
    /// room.
    pub fn add(&mut self, pc: u64) -> bool {
        if self.has(pc) || self.at.len() >= MAX {
            return false;
        }
        let i = self.at.partition_point(|&a| a < pc);
        self.at.insert(i, pc);
        true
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

/// Milestone 517 (tentative number): whether the engine searches for every loop in one run.
/// On, a run that would end as a SPIN at a loop of user code goes on: the engine adds the loop's
/// address to its loop clock ([`LoopClock::add`]), which counts there from that point on, and
/// the next SPIN names the next loop. The run is invalid, and its verdict names every address
/// it found ([`crate::spin_loops_words`]), so the host runs the schedule again once with all of
/// them in `loop=`.
///
/// Milestone 546 (tentative number): the search is on only when `env` (`HYDO_LOOP_CLOCK`) is
/// [`SEARCH`]. The loop clock counts at a found loop from a point that the host's timing chose,
/// so the run after the first loop differs from run to run, and so can the further loops it
/// names. One Pulsar schedule on one KVM host ran again once with one loop and once with two,
/// and gave two values. Without the search, a run ends at its first SPIN at a loop, and the host
/// runs the schedule again from the start with that one loop added. Each such run is a function
/// of its schedule up to its SPIN, so the loops that a schedule ends with are the same in every
/// run. The image's epoch, which turns the host's runs again on (`hydo_image::EpochDefaults::
/// loop_clock`), no longer turns the search on.
pub fn search(env: Option<&str>) -> bool {
    env.map(str::trim) == Some(SEARCH)
}

/// The value of `HYDO_LOOP_CLOCK` that turns the loop search on (Milestone 546, tentative
/// number): faster for a guest with several loops, but the loops it names, and so the values of
/// the run again, can depend on the host's timing ([`search`]).
pub const SEARCH: &str = "search";

/// Milestone 517 (tentative number): the verdict of a run in which the loop search found the
/// loops `found` (in the order found): `ERROR <phase>: ` and their words
/// ([`crate::spin_loops_words`]), whatever the run's own verdict was, because the loop clock
/// counted at them only from a point that the host's timing chose. The phase is the verdict's
/// own when it is an `ERROR`, else `phase`. No loop found: the verdict as it is.
pub fn found_verdict(verdict: String, phase: &str, found: &[u64]) -> String {
    if found.is_empty() {
        return verdict;
    }
    let own = verdict
        .strip_prefix("ERROR ")
        .and_then(|r| r.split_once(':'))
        .map(|(p, _)| p)
        .filter(|p| !p.is_empty() && !p.contains(' '));
    format!(
        "ERROR {}: {}",
        own.unwrap_or(phase),
        crate::spin_loops_words(found)
    )
}

/// The addresses `at` as the engines' notes print them: `0x…`, separated by spaces (Milestone
/// 524, tentative number).
pub fn hex_list(at: &[u64]) -> String {
    at.iter()
        .map(|a| format!("{a:#x}"))
        .collect::<Vec<_>>()
        .join(" ")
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
/// - The loop's outermost frame ([`outer_frame`]): the highest stack pointer at which an address
///   was reached at least [`MIN_PASSES`] times. A function that the loop calls runs deeper. It
///   may be a helper that much other code calls, where a breakpoint would stop the guest often,
///   and it may loop in itself a varying number of times per pass.
/// - In that frame, the hot addresses: those reached at least 90 per cent as often as the
///   frame's most frequent one, or one time less. Every address of the loop's own path is
///   reached once per pass, so where the steps started changes each count by at most one. An
///   address of a branch taken in every other pass is reached about half as often, and stays
///   out.
/// - Of these, the smallest address. `ok` can refuse an address (the Mac engine takes only a
///   branch, which it can emulate).
pub fn canonical(steps: &[(u64, u64)], ok: &dyn Fn(u64) -> bool) -> Option<u64> {
    let (frame, most) = outer_frame(steps)?;
    // the frame's own addresses and how often each was reached
    let mut seen: std::collections::BTreeMap<u64, u64> = Default::default();
    for &(pc, sp) in steps {
        if is_user(pc) && sp == frame {
            *seen.entry(pc).or_insert(0) += 1;
        }
    }
    seen.iter()
        .filter(|(&pc, &n)| (n + 1 >= most || n * 10 >= most * 9) && ok(pc))
        .map(|(&pc, _)| pc)
        .min()
}

/// The loop's outermost frame in `steps`: the highest stack pointer at which some address of
/// user code was reached at least [`MIN_PASSES`] times, and that count (the frame's passes), or
/// None. A function that the loop calls runs at a lower stack pointer, and may loop in itself
/// many times per pass; a frame above the loop is left, and is not reached that often.
pub fn outer_frame(steps: &[(u64, u64)]) -> Option<(u64, u64)> {
    use std::collections::HashMap;
    let mut n: HashMap<(u64, u64), u64> = HashMap::new();
    for &(pc, sp) in steps {
        if is_user(pc) {
            *n.entry((sp, pc)).or_insert(0) += 1;
        }
    }
    let mut best: HashMap<u64, u64> = HashMap::new();
    for (&(sp, _), &c) in &n {
        let b = best.entry(sp).or_insert(0);
        *b = (*b).max(c);
    }
    best.into_iter()
        .filter(|&(_, c)| c >= MIN_PASSES)
        .max_by_key(|&(sp, _)| sp)
}

/// The address of the guest kernel's context switch (`__switch_to`) in the `System.map` beside
/// the kernel (`<kernel>.System.map`), or None. At its entry the incoming process's page tables
/// are loaded on x86-64 and on arm64 (`switch_mm` comes before `switch_to`).
pub fn switch_symbol(kernel: &std::path::Path) -> Option<u64> {
    let mut p = kernel.as_os_str().to_owned();
    p.push(".System.map");
    let map = std::fs::read_to_string(std::path::PathBuf::from(p)).ok()?;
    switch_in_map(&map)
}

/// [`switch_symbol`] of a `System.map`'s text.
pub fn switch_in_map(map: &str) -> Option<u64> {
    map.lines().find_map(|l| {
        let mut w = l.split_whitespace();
        let (a, t, n) = (w.next()?, w.next()?, w.next()?);
        (n == "__switch_to" && (t == "T" || t == "t"))
            .then(|| u64::from_str_radix(a, 16).ok())
            .flatten()
    })
}

/// Milestone 517 (tentative number): the arm64 kernel's context switch for the Mac engine's
/// choice: the addresses of `__switch_to` and `cpu_switch_to` in the `System.map` beside the
/// kernel, or None. `__switch_to` calls `cpu_switch_to` after `switch_mm`, so at that call the
/// incoming process's page tables are in `TTBR0_EL1` ([`switch_call`] finds the call).
pub fn switch_call_symbols(kernel: &std::path::Path) -> Option<(u64, u64)> {
    let mut p = kernel.as_os_str().to_owned();
    p.push(".System.map");
    let map = std::fs::read_to_string(std::path::PathBuf::from(p)).ok()?;
    switch_call_in_map(&map)
}

/// [`switch_call_symbols`] of a `System.map`'s text.
pub fn switch_call_in_map(map: &str) -> Option<(u64, u64)> {
    let find = |name: &str| {
        map.lines().find_map(|l| {
            let mut w = l.split_whitespace();
            let (a, t, n) = (w.next()?, w.next()?, w.next()?);
            (n == name && (t == "T" || t == "t"))
                .then(|| u64::from_str_radix(a, 16).ok())
                .flatten()
        })
    };
    Some((find("__switch_to")?, find("cpu_switch_to")?))
}

/// The first `B` or `BL` to `target` in the arm64 instructions `insns` that start at `base`:
/// its address, and whether it links (`BL`). The engine puts a breakpoint there and does the
/// branch itself, so no step is needed.
pub fn switch_call(insns: &[u32], base: u64, target: u64) -> Option<(u64, bool)> {
    insns.iter().enumerate().find_map(|(i, &w)| {
        let at = base + 4 * i as u64;
        let link = match w & 0xfc00_0000 {
            0x9400_0000 => true,
            0x1400_0000 => false,
            _ => return None,
        };
        let imm = ((w & 0x03ff_ffff) << 6) as i32 >> 6;
        (at.wrapping_add((imm as i64 * 4) as u64) == target).then_some((at, link))
    })
}

/// Single steps of a search for a loop's address at most ([`canonical`]).
pub const FIND_STEPS: usize = 200_000;

/// Whether the steps so far are enough for [`canonical`]: the outermost frame has 4,096 passes.
/// A frame above with fewer than [`MIN_PASSES`] passes in them would call a loop of more than
/// 1,024 turns in every pass.
pub fn enough(steps: &[(u64, u64)]) -> bool {
    outer_frame(steps).is_some_and(|(_, n)| n >= 4096)
}

/// Passes of the loop's outermost frame that [`canonical`] needs at least. A frame above the loop
/// is never reached again, and a pass can be long: Rocket.Chat's second loop on KVM took more
/// than 200,000 steps for 32 passes, and the frame chosen then depended on where the steps
/// started.
pub const MIN_PASSES: u64 = 4;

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
    fn the_context_switch_from_the_map() {
        let m = "ffffffff81000000 T _stext\nffffffff81023450 T __switch_to_asm\nffffffff8102a7b0 T __switch_to\n";
        assert_eq!(switch_in_map(m), Some(0xffff_ffff_8102_a7b0));
        assert_eq!(switch_in_map("ffffffff81000000 T _stext\n"), None);
    }

    #[test]
    fn the_addresses_are_a_set() {
        let mut l = LoopClock::new(&[0x30, 0x10, 0x20, 0x10], 64, 8);
        assert_eq!(l.at, vec![0x10, 0x20, 0x30]);
        assert!(l.add(0x18));
        assert!(!l.add(0x20), "there already");
        assert_eq!(l.at, vec![0x10, 0x18, 0x20, 0x30]);
        let mut full = LoopClock::new(&(1..=MAX as u64).collect::<Vec<_>>(), 64, 8);
        assert!(!full.add(0x1000), "no room");
        // Milestone 546 (tentative number): only `search` turns the search on
        assert!(search(Some("search")) && search(Some(" search ")));
        assert!(!search(Some("1")) && !search(Some("0")) && !search(None) && !search(Some("")));
    }

    #[test]
    fn a_run_that_found_loops_is_invalid() {
        let ok = "HYDO-ORACLE: OK invariants=2 held".to_string();
        assert_eq!(found_verdict(ok.clone(), "workload", &[]), ok);
        assert_eq!(
            found_verdict(ok, "workload", &[0x4010b8, 0x5000]),
            "ERROR workload: SPIN (guest loops without exits; run invalid; loops at 0x4010b8 0x5000, which loop= resolves)"
        );
        assert_eq!(
            found_verdict(
                format!("ERROR check: {}", crate::SPIN_WORDS),
                "workload",
                &[0x4010b8]
            ),
            format!("ERROR check: {}", crate::spin_loop_words(0x4010b8))
        );
        assert!(found_verdict("TIMEOUT recovery".into(), "boot", &[1]).starts_with("ERROR boot: "));
    }

    #[test]
    fn the_arm64_context_switch_call() {
        let m = "ffffffc080014610 T cpu_switch_to\nffffffc080407f9c T __switch_to\n";
        assert_eq!(
            switch_call_in_map(m),
            Some((0xffff_ffc0_8040_7f9c, 0xffff_ffc0_8001_4610))
        );
        assert_eq!(switch_call_in_map("ffffffc080407f9c T __switch_to\n"), None);
        // stp x29, x30, [sp, #-16]!; mov x29, sp; bl <target>; b <target>
        let base = 0x1000u64;
        let bl = |at: u64, to: u64| {
            0x9400_0000 | (((to.wrapping_sub(at) as i64 / 4) as u32) & 0x03ff_ffff)
        };
        let b = |at: u64, to: u64| {
            0x1400_0000 | (((to.wrapping_sub(at) as i64 / 4) as u32) & 0x03ff_ffff)
        };
        let code = [
            0xa9bf_7bfd,
            0x9100_03fd,
            bl(0x1008, 0x800),
            b(0x100c, 0x800),
        ];
        assert_eq!(switch_call(&code, base, 0x800), Some((0x1008, true)));
        assert_eq!(
            switch_call(&code[3..], 0x100c, 0x800),
            Some((0x100c, false))
        );
        assert_eq!(switch_call(&code, base, 0x900), None);
    }

    #[test]
    fn at_most_max_addresses() {
        let many: Vec<u64> = (1..=MAX as u64 + 3).collect();
        let l = LoopClock::new(&many, 64, 8);
        assert_eq!(l.at.len(), MAX);
        assert!(l.has(1) && !l.has(MAX as u64 + 1));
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
    fn a_callee_that_loops_in_itself_does_not_take_the_choice() {
        // each pass calls a helper that spins 1 to 50 times; the steps start in the helper
        let mut t: Vec<(u64, u64)> = Vec::new();
        for pass in 0..200u64 {
            for _ in 0..(1 + (pass * 7) % 50) {
                t.push((0x7f00_0000_1000, 0x6f00));
                t.push((0x7f00_0000_1004, 0x6f00));
            }
            t.push((0x5649_0000_0490, 0x7000));
            t.push((0x5649_0000_04a0, 0x7000));
        }
        for from in [0, 1, 7, 300, 1001] {
            assert_eq!(
                canonical(&t[from..], &|_| true),
                Some(0x5649_0000_0490),
                "from {from}"
            );
        }
        // four passes of the outer frame are enough; with fewer the helper's frame is the
        // outermost that loops
        assert_eq!(canonical(&t[..400], &|_| true), Some(0x5649_0000_0490));
        assert_eq!(canonical(&t[..40], &|_| true), Some(0x7f00_0000_1000));
    }

    #[test]
    fn a_few_long_passes_are_enough() {
        // 6 passes of 30,000 steps each, most of them in a helper: wherever the steps start,
        // the outer frame and its first address
        let mut pass: Vec<(u64, u64)> =
            vec![(0x5646_76c8_df00, 0x7ff0), (0x5646_76c8_df04, 0x7ff0)];
        for i in 0..29_998u64 {
            pass.push((0x5646_76c8_5d00 + (i % 7) * 4, 0x7f00));
        }
        let t: Vec<(u64, u64)> = pass.iter().cycle().take(pass.len() * 6).copied().collect();
        for from in [0, 1, 2, 15_000, 29_999] {
            assert_eq!(
                canonical(&t[from..from + 150_000], &|_| true),
                Some(0x5646_76c8_df00),
                "from {from}"
            );
        }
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
        let short: Vec<(u64, u64)> = (0..3).map(|_| (0x1000, 0)).collect();
        assert_eq!(canonical(&short, &|_| true), None);
    }
}
