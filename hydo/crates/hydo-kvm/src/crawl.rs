//! A guest clock that crawls (Milestone 452, tentative number; open item 252).
//!
//! The engine's clock moves only at VM exits ([`crate::vmm`], "The clock"). A program that
//! computes between exits gets little guest time for much host time, and a program that
//! computes for a fixed time of its own clock, as a benchmark does, then runs for a very long
//! host time. Syncthing measures its hashing speed at every start: three passes of 150 ms of its
//! own clock, each hashing 2 MiB between two reads of the clock. On KVM a read of the clock is an
//! exit worth 2.5 µs, so the three passes took about an hour of host time, and the readiness
//! check that waited for Syncthing's port never ended (Milestone 451 took it for a fault of
//! s6-overlay under `pid_namespace: true`).
//!
//! This watcher sums the host time of the exit-free stretches that the watchdog kicked (the
//! guest computed for at least `HYDO_KVM_SPIN_MS` without an exit), and compares it with the
//! guest time that passed meanwhile. When the guest's clock moved less than [`RATE`] of that
//! compute time over [`WINDOW`] host seconds of it, the engine says so once, with the address
//! where most kicks found the vCPU. When the clock keeps crawling for `HYDO_KVM_CRAWL_SECS` of
//! such compute, the run ends as a SPIN (invalid), which names the cause, instead of running on
//! for hours with no word.
//!
//! It decides on host time, as the SPIN of an exit-free stretch does: it changes no run that
//! ends before it, and a run it ends is invalid. Off (`HYDO_KVM_CRAWL_SECS=0`): nothing is
//! measured. Nothing here is in a snapshot or a fingerprint.

/// Host seconds of kicked compute in one measurement.
pub const WINDOW: f64 = 30.0;

/// The guest's clock crawls when it moved less than this share of the compute's host time.
pub const RATE: f64 = 0.001;

/// The default of `HYDO_KVM_CRAWL_SECS`: host seconds of kicked compute, all of it crawling,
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
#[derive(Debug, Default)]
pub struct Crawl {
    /// `HYDO_KVM_CRAWL_SECS` (0: off)
    limit: f64,
    /// kicked compute of the finished stretches in this window
    done: f64,
    /// the guest's clock at the window's start
    v0: u64,
    /// whether the current stretch was kicked
    kicked: bool,
    /// kicked compute that crawled, window after window
    crawled: f64,
    /// the guest's clock where the crawl started
    v_crawl: u64,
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
    /// A watcher with the limit `HYDO_KVM_CRAWL_SECS` (0 or less: off).
    pub fn new(limit: f64) -> Crawl {
        Crawl {
            limit: limit.max(0.0),
            ..Crawl::default()
        }
    }

    pub fn on(&self) -> bool {
        self.limit > 0.0
    }

    /// Milestone 462 (tentative number): what the clock's crawl measured, while it goes on (the
    /// last window of kicked compute crawled); None when it does not crawl or the watcher is off.
    pub fn crawling(&self) -> Option<&str> {
        (!self.what.is_empty()).then_some(self.what.as_str())
    }

    /// Whether the watchdog kicked the current stretch (the only stretches that count).
    pub fn kicked(&self) -> bool {
        self.kicked
    }

    /// The watchdog kicked the vCPU at `rip`.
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
    pub fn look(&mut self, free: f64, vtime: u64, step: u64) -> Look {
        if !self.on() {
            return Look::Fine;
        }
        let compute = self.done + free;
        if compute < WINDOW {
            return Look::Fine;
        }
        let moved = vtime.saturating_sub(self.v0) as f64 / 1e9;
        let hot = self.hot();
        let crawls = moved < compute * RATE;
        self.done = -free; // the stretch's time so far belongs to this window
        self.v0 = vtime;
        self.rips.clear();
        if !crawls {
            self.crawled = 0.0;
            self.what.clear();
            return Look::Fine;
        }
        if self.crawled == 0.0 {
            self.v_crawl = vtime.saturating_sub((moved * 1e9) as u64);
        }
        self.crawled += compute;
        let since = vtime.saturating_sub(self.v_crawl) as f64 / 1e9;
        let what = format!(
            "the guest's clock moved {:.1} ms in {:.0} s of host time in which the guest computed \
             between VM exits (the watchdog found it most often at rip {hot:#x}). This engine's \
             clock moves only at exits, {} µs each, so a program that computes for a fixed time \
             of its own clock, such as a benchmark at its start (Syncthing measures its hashing \
             speed for 3 x 150 ms), runs about {:.0} times as long in host time",
            since * 1e3,
            self.crawled,
            step as f64 / 1e3,
            (self.crawled / since.max(1e-9)).min(1e9),
        );
        self.what.clone_from(&what);
        if self.crawled >= self.limit {
            return Look::Stop(format!(
                "hydo-kvm: SPIN: {what}; after {:.0} s of it (HYDO_KVM_CRAWL_SECS) this run \
                 ends and is invalid. Turn the program's own measurement off, or give it a \
                 smaller fixed time",
                self.limit
            ));
        }
        if self.noted {
            return Look::Fine;
        }
        self.noted = true;
        Look::Note(format!("hydo-kvm: a crawling clock: {what}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kicked compute whose clock moves 2.5 µs per 10 ms: a note after the first window, a stop
    /// at the limit, and the address the kicks found most often in both lines.
    #[test]
    fn a_crawl_is_noted_then_ends_the_run() {
        let mut c = Crawl::new(90.0);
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
    }

    /// A clock that moves with the compute (an idle jump, many exits) never crawls, and a
    /// stretch that was not kicked counts nothing.
    #[test]
    fn a_moving_clock_or_no_kicks_say_nothing() {
        let mut c = Crawl::new(60.0);
        let mut v = 0u64;
        for _ in 0..20_000 {
            c.kick(0x10);
            v += 50_000_000; // 50 ms of guest time per kick
            assert_eq!(c.look(0.005, v, 2500), Look::Fine);
            c.stretch_end(0.01);
        }
        assert_eq!(c.crawling(), None);
        let mut c = Crawl::new(60.0);
        for _ in 0..20_000 {
            c.stretch_end(1.0); // never kicked
            assert_eq!(c.look(0.0, 0, 2500), Look::Fine);
        }
    }

    /// Off: no measurement at all.
    #[test]
    fn off_is_inert() {
        let mut c = Crawl::new(0.0);
        c.kick(1);
        c.stretch_end(1e6);
        assert_eq!(c.look(1e6, 0, 2500), Look::Fine);
        assert!(c.rips.is_empty() && c.done == 0.0);
    }
}
