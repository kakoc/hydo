//! A guest clock that crawls (Milestone 452, tentative number, on KVM; Milestone 469, tentative
//! number, on the Mac; open items 252 and 263).
//!
//! The KVM and Mac engines move the guest's clock only at VM exits. A program that computes
//! between exits gets little guest time for much host time, and a program that computes for a
//! fixed time of its own clock, as a benchmark does, then runs for a very long host time.
//! Syncthing measures its hashing speed at every start: three passes of 150 ms of its own clock,
//! each hashing 2 MiB between two reads of the clock. On KVM a read of the clock is an exit worth
//! 2.5 µs, so the three passes took about an hour of host time, and the readiness check that
//! waited for Syncthing's port never ended (Milestone 451 took it for a fault of s6-overlay under
//! `pid_namespace: true`).
//!
//! This watcher sums the host time of the exit-free stretches that the engine's watchdog kicked
//! (the guest computed for at least `HYDO_KVM_SPIN_MS` or `HVM_SPIN_MS` without an exit), and
//! compares it with the guest time that passed meanwhile. When the guest's clock moved less than
//! [`RATE`] of that compute time over [`WINDOW`] host seconds of it, the engine says so once,
//! with the address where most kicks found the vCPU. When the clock keeps crawling for the
//! engine's setting (`HYDO_KVM_CRAWL_SECS`, `HVM_CRAWL_SECS`) of such compute, the run ends as a
//! SPIN (invalid), which names the cause, instead of running on for hours with no word.
//!
//! One window in which the clock moved faster does not end a crawl; two in a row do (Milestone
//! 471, tentative number). A guest kernel that gets no timer tick while its programs compute
//! defers work to the tick: on the Mac a shell loop's `munmap` calls left the memory of their
//! mappings to callbacks of the kernel's RCU, which run after a tick. When a tick came at last,
//! the kernel ran about 3 million of them. It reads its clock once per 32 callbacks, an exit
//! each, so that one window's clock moved 273 ms, and the count of a crawl that went on started
//! from zero again.
//!
//! It decides on host time, as the SPIN of an exit-free stretch does: it changes no run that
//! ends before it, and a run it ends is invalid. Off (the setting `0`): nothing is measured.
//! Nothing here is in a snapshot or a fingerprint.

/// Which engine watches: the words of its lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Engine {
    /// the start of each line, such as `hydo-kvm`
    pub name: &'static str,
    /// the setting of the limit, such as `HYDO_KVM_CRAWL_SECS`
    pub setting: &'static str,
    /// the name of the vCPU's address, such as `rip`
    pub addr: &'static str,
}

/// The KVM engine's words (the lines of Milestone 452).
pub const KVM: Engine = Engine {
    name: "hydo-kvm",
    setting: "HYDO_KVM_CRAWL_SECS",
    addr: "rip",
};

/// The Mac engine's words.
pub const HVM: Engine = Engine {
    name: "hydo-hvm",
    setting: "HVM_CRAWL_SECS",
    addr: "pc",
};

/// Host seconds of kicked compute in one measurement.
pub const WINDOW: f64 = 30.0;

/// The guest's clock crawls when it moved less than this share of the compute's host time.
pub const RATE: f64 = 0.001;

/// The default of `HYDO_KVM_CRAWL_SECS` and `HVM_CRAWL_SECS`: host seconds of kicked compute, all of it crawling,
/// after which the run ends.
pub const DEFAULT_SECS: f64 = 300.0;

/// What [`Crawl::look`] decided.
#[derive(Debug, PartialEq)]
pub enum Look {
    /// nothing to say
    Fine,
    /// the first window that crawled: one line for the engine's log
    Note(String),
    /// the clock crawled for the whole limit: the run ends with this line
    Stop(String),
}

/// The watcher's state.
#[derive(Debug)]
pub struct Crawl {
    /// the engine's words
    engine: Engine,
    /// `HYDO_KVM_CRAWL_SECS` or `HVM_CRAWL_SECS` (0: off)
    limit: f64,
    /// kicked compute of the finished stretches in this window
    done: f64,
    /// the guest's clock at the window's start
    v0: u64,
    /// whether the current stretch was kicked
    kicked: bool,
    /// kicked compute of the windows that crawled since the crawl started
    crawled: f64,
    /// the guest time (ns) that passed in those windows
    moved_crawl: u64,
    /// the last window did not crawl, while a crawl went on: one more such window ends the
    /// crawl (Milestone 471, tentative number)
    paused: bool,
    /// the note was given
    noted: bool,
    /// where the kicks of this window found the vCPU, with their counts (at most [`RIPS`])
    rips: Vec<(u64, u32)>,
    /// what the last window that crawled measured, while the crawl goes on (empty: the clock
    /// does not crawl); the verdict of a phase out of host time names it (Milestone 462)
    what: String,
}

/// Different addresses kept per window.
const RIPS: usize = 64;

impl Crawl {
    /// The engine's watcher with its limit (0 or less: off).
    pub fn new(engine: Engine, limit: f64) -> Crawl {
        Crawl {
            engine,
            limit: limit.max(0.0),
            done: 0.0,
            v0: 0,
            kicked: false,
            crawled: 0.0,
            moved_crawl: 0,
            paused: false,
            noted: false,
            rips: Vec::new(),
            what: String::new(),
        }
    }

    /// Milestone 469 (tentative number): measure afresh from a phase's start, the guest's clock
    /// at `vtime` (ns). An engine serves several runs, and a crawl of an earlier run, whose clock
    /// may be ahead of this one's, must count nothing here.
    pub fn reset(&mut self, vtime: u64) {
        *self = Crawl {
            v0: vtime,
            ..Crawl::new(self.engine, self.limit)
        };
    }

    pub fn on(&self) -> bool {
        self.limit > 0.0
    }

    /// Milestone 462 (tentative number): what the clock's crawl measured, while it goes on (the
    /// last window of kicked compute crawled); None when it does not crawl or the watcher is off.
    pub fn crawling(&self) -> Option<&str> {
        (!self.what.is_empty()).then_some(self.what.as_str())
    }

    /// Milestone 471 (tentative number): the line that an engine writes before its SPIN of one
    /// stretch without an exit when the clock crawled before it (None otherwise). The stretch is
    /// then an effect of the crawl: a guest kernel gets no timer tick while the guest computes
    /// between exits, so its work that waits for the tick piles up. On the Mac a shell loop's
    /// freed memory waited for the kernel's RCU, and the kernel's memory reclaim then ran 10 s
    /// without an exit. The line starts as the watcher's own SPIN, so `hydo run` names it.
    pub fn spin_cause(&self) -> Option<String> {
        self.crawling().map(|w| {
            format!(
                "{}: SPIN: {w}. Then the guest ran without a VM exit for the engine's limit (the \
                 next line): its kernel gets no timer tick while the guest computes between exits, \
                 so its work that waits for the tick piles up, such as memory freed after an RCU \
                 grace period. This run is invalid",
                self.engine.name
            )
        })
    }

    /// Whether the watchdog kicked the current stretch (the only stretches that count).
    pub fn kicked(&self) -> bool {
        self.kicked
    }

    /// The watchdog kicked the vCPU at the address `rip`.
    pub fn kick(&mut self, rip: u64) {
        if !self.on() {
            return;
        }
        self.kicked = true;
        if let Some(r) = self.rips.iter_mut().find(|r| r.0 == rip) {
            r.1 += 1;
        } else if self.rips.len() < RIPS {
            self.rips.push((rip, 1));
        }
    }

    /// A stretch ended after `free` host seconds of the guest's own running.
    pub fn stretch_end(&mut self, free: f64) {
        if self.kicked {
            self.done += free;
            self.kicked = false;
        }
    }

    /// The address where most kicks of the window found the vCPU.
    fn hot(&self) -> u64 {
        self.rips
            .iter()
            .max_by_key(|r| r.1)
            .map(|r| r.0)
            .unwrap_or(0)
    }

    /// At a kick: `free` host seconds of the current stretch so far, `vtime` the guest's clock
    /// (ns), `step` the guest time of one exit (ns).
    ///
    /// The clock that moves less than [`RATE`] of the compute crawls whatever the compute: the
    /// watcher cannot tell a program that waits for a time of its own clock from an endless loop
    /// of the system (open item 263). Neither gets the guest time that its own limits need, so
    /// the run tells nothing of the system and is invalid; the line names the address where the
    /// guest computed.
    pub fn look(&mut self, free: f64, vtime: u64, step: u64) -> Look {
        if !self.on() {
            return Look::Fine;
        }
        let compute = self.done + free;
        if compute < WINDOW {
            return Look::Fine;
        }
        let moved_ns = vtime.saturating_sub(self.v0);
        let moved = moved_ns as f64 / 1e9;
        let hot = self.hot();
        let crawls = moved < compute * RATE;
        self.done = -free; // the stretch's time so far belongs to this window
        self.v0 = vtime;
        self.rips.clear();
        if !crawls {
            // Milestone 471 (tentative number): one window whose clock moved, such as the
            // kernel's late work after a tick, pauses a crawl; a second one in a row ends it
            if self.crawled > 0.0 && !self.paused {
                self.paused = true;
            } else {
                self.crawled = 0.0;
                self.moved_crawl = 0;
                self.paused = false;
                self.what.clear();
            }
            return Look::Fine;
        }
        self.paused = false;
        self.crawled += compute;
        self.moved_crawl += moved_ns;
        let since = self.moved_crawl as f64 / 1e9;
        let what = format!(
            "the guest's clock moved {:.1} ms in {:.0} s of host time in which the guest computed \
             between VM exits (the watchdog found it most often at {} {hot:#x}). This engine's \
             clock moves only at exits, {:.1} µs each, so a program that computes for a fixed time \
             of its own clock, such as a benchmark at its start (Syncthing measures its hashing \
             speed for 3 x 150 ms), runs about {:.0} times as long in host time",
            since * 1e3,
            self.crawled,
            self.engine.addr,
            step as f64 / 1e3,
            (self.crawled / since.max(1e-9)).min(1e9),
        );
        self.what.clone_from(&what);
        if self.crawled >= self.limit {
            return Look::Stop(format!(
                "{}: SPIN: {what}; after {:.0} s of it ({}) this run ends and is invalid. Turn \
                 the program's own measurement off, or give it a smaller fixed time",
                self.engine.name, self.limit, self.engine.setting
            ));
        }
        if self.noted {
            return Look::Fine;
        }
        self.noted = true;
        Look::Note(format!("{}: a crawling clock: {what}", self.engine.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kicked compute whose clock moves 2.5 µs per 10 ms: a note after the first window, a stop
    /// at the limit, and the address the kicks found most often in both lines.
    #[test]
    fn a_crawl_is_noted_then_ends_the_run() {
        let mut c = Crawl::new(KVM, 90.0);
        let (mut v, mut seen) = (0u64, Vec::new());
        for i in 0..40_000u64 {
            c.kick(if i % 3 == 0 { 0x1000 } else { 0x1304c0a });
            v += 2500;
            let l = c.look(0.005, v, 2500);
            c.stretch_end(0.01);
            if l != Look::Fine {
                seen.push(l);
            }
            if matches!(seen.last(), Some(Look::Stop(_))) {
                break;
            }
        }
        assert_eq!(seen.len(), 2, "{seen:?}");
        let Look::Note(n) = &seen[0] else {
            panic!("{seen:?}")
        };
        assert!(
            n.contains("rip 0x1304c0a") && n.contains("a crawling clock"),
            "{n}"
        );
        let Look::Stop(s) = &seen[1] else {
            panic!("{seen:?}")
        };
        assert!(
            s.starts_with("hydo-kvm: SPIN: ") && s.contains("HYDO_KVM_CRAWL_SECS"),
            "{s}"
        );
        // Milestone 462: the crawl goes on, and a phase out of host time can name it
        assert!(
            c.crawling()
                .is_some_and(|w| w.contains("rip 0x1304c0a") && w.contains("computed")),
            "{:?}",
            c.crawling()
        );
        // Milestone 471: a SPIN of one stretch without an exit names the crawl before it
        let b = c.spin_cause().unwrap_or_default();
        assert!(
            b.starts_with("hydo-kvm: SPIN: the guest's clock moved ")
                && b.contains("rip 0x1304c0a")
                && b.contains("RCU"),
            "{b}"
        );
    }

    /// Milestone 469 (tentative number): the Mac engine's lines name its program, its setting
    /// and the vCPU's `pc`; the guest time of one exit is 64 ticks of the 24 MHz counter.
    #[test]
    fn the_mac_engines_lines() {
        let mut c = Crawl::new(HVM, 60.0);
        let (mut v, mut seen) = (0u64, Vec::new());
        let step = 64 * 1_000_000_000 / 24_000_000;
        for _ in 0..40_000u64 {
            c.kick(0xffff_8000_1234);
            v += step;
            let l = c.look(0.005, v, step);
            c.stretch_end(0.01);
            if l != Look::Fine {
                seen.push(l);
            }
            if matches!(seen.last(), Some(Look::Stop(_))) {
                break;
            }
        }
        let [Look::Note(n), Look::Stop(s)] = &seen[..] else {
            panic!("{seen:?}")
        };
        assert!(
            n.starts_with("hydo-hvm: a crawling clock: ") && n.contains("pc 0xffff80001234"),
            "{n}"
        );
        assert!(n.contains("2.7 µs each"), "{n}");
        assert!(
            s.starts_with("hydo-hvm: SPIN: the guest's clock moved ")
                && s.contains("after 60 s of it (HVM_CRAWL_SECS)"),
            "{s}"
        );
    }

    /// A clock that moves with the compute (an idle jump, many exits) never crawls, and a
    /// stretch that was not kicked counts nothing.
    #[test]
    fn a_moving_clock_or_no_kicks_say_nothing() {
        let mut c = Crawl::new(KVM, 60.0);
        let mut v = 0u64;
        for _ in 0..20_000 {
            c.kick(0x10);
            v += 50_000_000; // 50 ms of guest time per kick
            assert_eq!(c.look(0.005, v, 2500), Look::Fine);
            c.stretch_end(0.01);
        }
        assert_eq!(c.crawling(), None);
        let mut c = Crawl::new(KVM, 60.0);
        for _ in 0..20_000 {
            c.stretch_end(1.0); // never kicked
            assert_eq!(c.look(0.0, 0, 2500), Look::Fine);
        }
    }

    /// Milestone 469 (tentative number): a reset forgets the crawl of an earlier run, and the
    /// first window measures from the guest's clock at the reset.
    #[test]
    fn a_reset_forgets_an_earlier_crawl() {
        let mut c = Crawl::new(KVM, 60.0);
        let mut v = 5_000_000_000u64;
        c.reset(v);
        for _ in 0..4_000u64 {
            c.kick(0x10);
            v += 2500;
            let _ = c.look(0.005, v, 2500);
            c.stretch_end(0.01);
        }
        assert!(c.crawling().is_some());
        // the next run restores a snapshot whose clock is behind and moves fast
        let mut v = 1_000_000_000u64;
        c.reset(v);
        assert_eq!(c.crawling(), None);
        for _ in 0..20_000u64 {
            c.kick(0x10);
            v += 50_000_000;
            assert_eq!(c.look(0.005, v, 2500), Look::Fine);
            c.stretch_end(0.01);
        }
        assert_eq!(c.crawling(), None);
    }

    /// Milestone 471 (tentative number): one window whose clock moved (the kernel's late work
    /// after a tick) pauses a crawl and counts nothing; two in a row end it.
    #[test]
    fn one_fast_window_pauses_a_crawl_and_two_end_it() {
        // windows of 30 s: 2 crawl, 1 fast, then crawl until the stop
        let run = |fast: &[usize]| {
            let mut c = Crawl::new(HVM, 120.0);
            let mut v = 0u64;
            for w in 0..40usize {
                for _ in 0..3_000 {
                    c.kick(0x10);
                    v += if fast.contains(&w) { 100_000 } else { 1_000 };
                    if let Look::Stop(s) = c.look(0.005, v, 2667) {
                        return (w, s);
                    }
                    c.stretch_end(0.01);
                }
            }
            panic!("no stop")
        };
        // 4 crawling windows end the run: the window after the fifth (one fast window between)
        let (w, s) = run(&[2]);
        assert_eq!(w, 5, "{s}");
        // the line counts the crawling windows only: about 4 x 3,000 kicks of 1 µs, not the
        // fast window's 300 ms
        assert!(s.contains("moved 12.") && s.contains(" ms in 120 s"), "{s}");
        // no fast window: the window after the fourth
        assert_eq!(run(&[]).0, 4);
        // two fast windows in a row start the count again
        assert_eq!(run(&[2, 3]).0, 8);
    }

    /// Off: no measurement at all.
    #[test]
    fn off_is_inert() {
        let mut c = Crawl::new(KVM, 0.0);
        c.kick(1);
        c.stretch_end(1e6);
        assert_eq!(c.look(1e6, 0, 2500), Look::Fine);
        assert!(c.rips.is_empty() && c.done == 0.0);
        assert_eq!(c.spin_cause(), None);
    }
}
