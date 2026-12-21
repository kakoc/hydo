//! What the guest did in the last part of a phase that ran out of its host time (Milestone 491,
//! tentative number).
//!
//! The Mac and KVM engines count the last exits of a phase themselves (Milestone 484,
//! `hydo_engine_proto::budget`). hvx's VM loop runs in its kernel module, so the module records
//! them (`HVX_VM_EXIT_WINDOW`): counters since the VM was made, by exit reason too, and a ring of
//! its last [`HVX_EXITWIN_N`] events with the guest's address and mode. A phase on hvx ends at a
//! limit of host time (`HVX_EXPLORE_WALL_SECS`, `--run-limit`), not of exits, so [`Track`] reads
//! the counters at the phase's start and when the last tenth of its host time starts, and at the
//! limit turns the difference and the ring into a [`Summary`]. Its class says whether the guest
//! was busy or no timer interrupt reached it, as on the other engines. Reading the record changes
//! nothing in the guest.

use crate::abi::*;
use hydo_engine_proto::budget::{Pc, Summary};
use std::collections::HashMap;

/// The part of a phase's host time that the summary covers: its last tenth.
pub const WINDOW_PART: f64 = 0.1;

/// How many kinds and addresses a summary keeps (as `budget`'s own summaries).
const TOP: usize = 5;

/// The exit reasons that are the host's or a landing step's, not the guest's: an exception or
/// NMI (0), an external interrupt (1), a landing step of the branch clock (37, the Monitor Trap
/// Flag) and the preemption timer (52). The module counts them in its histogram but records no
/// event for them.
const NOT_GUEST: [usize; 4] = [0, 1, 37, 52];

/// The kind of an event in `budget`'s words ([`hydo_engine_proto::budget::kind_words`]), from
/// its VMX basic exit reason (or [`HVX_EXITWIN_TICK`]).
pub fn kind(reason: u32) -> &'static str {
    match reason {
        HVX_EXITWIN_TICK => "tick",
        0 => "exception",
        1 => "host-irq",
        7 => "window",
        10 => "cpuid",
        12 => "hlt",
        16 | 51 => "rdtsc",
        28 => "cr",
        30 => "pio",
        31 | 32 => "msr",
        37 => "step",
        40 => "pause",
        48 => "mmio",
        52 => "host-timer",
        55 => "xsetbv",
        57 | 61 => "rdrand",
        _ => "other",
    }
}

/// The virtual TSC's units in nanoseconds (its rate is [`HVX_CMOS_TSC_HZ`]).
fn tsc_ns(t: u64) -> u64 {
    (u128::from(t) * 1_000_000_000 / u128::from(HVX_CMOS_TSC_HZ)) as u64
}

/// The counters of one phase: read at its start and at the start of its last tenth.
#[derive(Default)]
pub struct Track {
    start: Option<hvx_exitwin>,
    win: Option<hvx_exitwin>,
    /// The class of the phase's summary when it ran out of its host time, for its verdict.
    pub class: Option<hydo_engine_proto::budget::Class>,
}

impl Track {
    /// A phase starts with the module's counters `w` (None: the VM has no record).
    pub fn begin(&mut self, w: Option<hvx_exitwin>) {
        *self = Track {
            start: w,
            ..Track::default()
        };
    }

    /// Whether the window's start is still to be read, `elapsed` seconds of host time into a
    /// phase of `limit` seconds.
    pub fn wants_window(&self, elapsed: f64, limit: f64) -> bool {
        self.start.is_some() && self.win.is_none() && elapsed >= limit * (1.0 - WINDOW_PART)
    }

    /// The window starts with the counters `w`.
    pub fn window(&mut self, w: hvx_exitwin) {
        self.win = Some(w);
    }

    /// Whether the phase's VM keeps the record.
    pub fn on(&self) -> bool {
        self.start.is_some()
    }

    /// The first event whose ring entry the summary may need: the phase's first (the module
    /// copies the newest [`HVX_EXITWIN_N`] at most).
    pub fn since(&self) -> u64 {
        self.start.map(|w| w.events).unwrap_or(0)
    }

    /// The summary of the phase `phase` that ran out of its host time, with the counters `end`
    /// and the ring's newest entries `ents` from [`Track::since`] on, oldest first; None without
    /// a record, or when the counters went back (the phase's VM was replaced, as by a reboot).
    ///
    /// The window is the phase's last tenth of host time, from the counters read when it began.
    /// When that tenth has fewer than [`HVX_EXITWIN_N`] events (the host held the guest at its
    /// stops, or the tenth was never reached), the window is the phase's last [`HVX_EXITWIN_N`]
    /// events at most, counted from the ring alone, whose entries carry the injected interrupts.
    pub fn summary(
        &self,
        phase: &str,
        end: &hvx_exitwin,
        ents: &[hvx_exitwin_ent],
    ) -> Option<Summary> {
        let start = self.start?;
        if end.events < start.events || self.win.is_some_and(|w| end.events < w.events) {
            return None;
        }
        let d = |a: u64, b: u64| a.saturating_sub(b);
        // the event number of ents[0]: the module copied the newest ones
        let first = end.events - ents.len() as u64;
        let mut kinds: HashMap<&'static str, u64> = HashMap::new();
        let counted = self
            .win
            .filter(|w| end.events - w.events >= HVX_EXITWIN_N as u64);
        let (mut sum, window) = match counted {
            Some(from) => {
                for (r, (&e, &f)) in end.hist.iter().zip(from.hist.iter()).enumerate() {
                    if !NOT_GUEST.contains(&r) && e > f {
                        *kinds.entry(kind(r as u32)).or_insert(0) += e - f;
                    }
                }
                let ticks = d(end.ticks, from.ticks);
                if ticks > 0 {
                    *kinds.entry("tick").or_insert(0) += ticks;
                }
                let s = Summary {
                    exits: d(end.events, from.events),
                    clock_ns: tsc_ns(d(end.tsc, from.tsc)),
                    timer_due: d(end.timer_due, from.timer_due),
                    timer_taken: d(end.timer_irqs, from.timer_irqs),
                    irqs: d(end.irqs, from.irqs),
                    idle: d(end.hlt, from.hlt),
                    user: d(end.user, from.user),
                    ..Summary::default()
                };
                let skip = from.events.saturating_sub(first) as usize;
                (s, &ents[skip.min(ents.len())..])
            }
            None => {
                let mut s = Summary {
                    exits: ents.len() as u64,
                    clock_ns: match (ents.first(), ents.last()) {
                        (Some(a), Some(b)) => tsc_ns(d(b.tsc, a.tsc)),
                        _ => 0,
                    },
                    ..Summary::default()
                };
                for e in ents {
                    let r = e.info & 0xffff;
                    *kinds.entry(kind(r)).or_insert(0) += 1;
                    s.timer_due += u64::from(e.info & HVX_EXITWIN_DUE != 0);
                    s.irqs += u64::from(e.info & HVX_EXITWIN_IRQ != 0);
                    s.timer_taken += u64::from(e.info & HVX_EXITWIN_TIMER != 0);
                    s.idle += u64::from(r == 12);
                    s.user += u64::from((e.info >> 16) & 3 == 3);
                }
                (s, ents)
            }
        };
        let mut kinds: Vec<(String, u64)> =
            kinds.into_iter().map(|(k, n)| (k.to_string(), n)).collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        kinds.truncate(TOP);
        let mut pcs: HashMap<(u64, bool), u64> = HashMap::new();
        for e in window {
            let kernel = (e.info >> 16) & 3 != 3;
            *pcs.entry((e.rip, kernel)).or_insert(0) += 1;
        }
        let mut pcs: Vec<Pc> = pcs
            .into_iter()
            .map(|((pc, kernel), count)| Pc {
                pc,
                kernel,
                count,
                name: None,
            })
            .collect();
        pcs.sort_by(|a, b| b.count.cmp(&a.count).then(a.pc.cmp(&b.pc)));
        pcs.truncate(TOP);
        sum.phase = phase.to_string();
        sum.budget = d(end.events, start.events);
        sum.kinds = kinds;
        sum.pcs = pcs;
        Some(sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydo_engine_proto::budget::{Class, HVX};

    fn counters(events: u64, tsc: u64) -> hvx_exitwin {
        let mut w = hvx_exitwin::zeroed();
        w.events = events;
        w.tsc = tsc;
        w
    }

    fn ent(rip: u64, cpl: u32, reason: u32, tsc: u64, flags: u32) -> hvx_exitwin_ent {
        hvx_exitwin_ent {
            rip,
            tsc,
            info: reason | (cpl << 16) | flags,
            aux: 0,
        }
    }

    const K: u64 = 0xffff_ffff_8100_0000;

    /// A last tenth of host time with many events: the counters' difference, and the addresses
    /// of the ring's entries in it. A guest whose timer interrupt stays due for a second of its
    /// clock, with only ticks of the branch clock, is stuck; with a timer interrupt every 4 ms it
    /// is busy.
    #[test]
    fn a_long_window_is_the_difference_of_two_reads() {
        let n = HVX_EXITWIN_N as u64;
        let mut t = Track::default();
        assert!(t.summary("workload", &counters(1, 1), &[]).is_none());
        t.begin(Some(counters(100, 1_000)));
        assert!(t.on() && !t.wants_window(8.9, 10.0) && t.wants_window(9.0, 10.0));
        assert_eq!(t.since(), 100);
        let mut w = counters(1_000, 16_000_000);
        w.hist[30] = 400; // I/O ports before the window
        w.hist[1] = 50;
        t.window(w);
        let mut end = counters(1_000 + 2 * n, 16_000_000 + 1_600_000_000);
        end.ticks = 2 * n;
        end.timer_due = 2 * n;
        end.hist[30] = 400;
        end.hist[1] = 9_000; // the host's interrupts are not the guest's
        end.hist[37] = 70_000; // nor landing steps
        let ents: Vec<_> = (0..n).map(|_| ent(K, 0, HVX_EXITWIN_TICK, 0, 0)).collect();
        let s = t.summary("workload", &end, &ents).unwrap();
        assert_eq!(
            (s.budget, s.exits, s.clock_ns),
            (900 + 2 * n, 2 * n, 1_000_000_000)
        );
        assert_eq!(s.kinds, vec![("tick".to_string(), 2 * n)]);
        assert!(s.pcs.len() == 1 && s.pcs[0].kernel && s.pcs[0].count == n);
        assert_eq!(s.class(), Class::Stuck);
        assert!(s.line(HVX).contains("ran out of its host time after"));
        let mut busy = end;
        busy.timer_irqs = 250;
        busy.irqs = 260;
        busy.timer_due = 10;
        busy.hist[12] = 2 * n;
        busy.hlt = 200;
        let b = t
            .summary("workload", &busy, &[ent(0x401000, 3, 10, 0, 0)])
            .unwrap();
        assert_eq!(b.class(), Class::Busy);
        assert_eq!(b.kinds[0], ("hlt".to_string(), 2 * n));
        assert!(!b.pcs[0].kernel);
        // counters that went back: another VM
        assert!(t.summary("workload", &counters(5, 0), &[]).is_none());
        // a VM without the record
        t.begin(None);
        assert!(!t.on() && !t.wants_window(100.0, 1.0));
    }

    /// A last tenth with few events (the host held the guest), or never reached: the ring's
    /// entries alone, with the interrupts marked on them.
    #[test]
    fn a_short_window_is_the_ring() {
        let mut t = Track::default();
        t.begin(Some(counters(100, 0)));
        t.window(counters(5_000, 0));
        let end = counters(5_000, 0); // nothing ran in the last tenth
        let ents: Vec<_> = (0..4_900u64)
            .map(|i| {
                let timer = i % 1_000 == 0;
                // the timer's interrupt was due at every event but the five it was taken at
                let f = if timer {
                    HVX_EXITWIN_IRQ | HVX_EXITWIN_TIMER
                } else {
                    HVX_EXITWIN_DUE
                };
                ent(
                    K + i % 3,
                    (i % 2) as u32 * 3,
                    if i % 7 == 0 { 12 } else { 30 },
                    i * 1_600_000,
                    f,
                )
            })
            .collect();
        let s = t.summary("boot", &end, &ents).unwrap();
        assert_eq!((s.budget, s.exits), (4_900, 4_900));
        assert_eq!(s.clock_ns, 4_899 * 1_000_000);
        assert_eq!((s.timer_taken, s.irqs, s.idle, s.user), (5, 5, 700, 2_450));
        assert_eq!(s.kinds[0], ("pio".to_string(), 4_200));
        assert_eq!(s.kinds[1], ("hlt".to_string(), 700));
        // 5 timer interrupts in 4.9 s of its clock, due at nearly every exit
        assert_eq!(s.timer_due, 4_895);
        assert_eq!(s.class(), Class::Stuck);
        // never reached: the same
        t.begin(Some(counters(100, 0)));
        assert_eq!(t.summary("boot", &end, &ents).unwrap().exits, 4_900);
    }
}
