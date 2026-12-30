//! Where the host time of a boot or a run goes (`HYDO_KVM_PHASES`, Milestone 472, tentative
//! number): a diagnostic of the host side only. Nothing of it reaches the guest, a snapshot or a
//! fingerprint; with the variable unset the engine keeps no clock of its own work.
//!
//! The engine adds the host time of each part of its run loop to one of the [`Part`]s, and
//! counts each part. At each `RESULT` and at the boot's snapshot S1 it prints one line into the
//! engine's log with the parts since the last line:
//!
//! ```text
//! hydo-kvm: PHASES <tag> wall 41.20 s guest 63.10 s (idle jumps 51.90 s) exits 4471020 |
//!   run 25.10 s (to an exit 12.30 s, kicked 12.80 s) | complete 3.10 s | io-clock 0.40 s ... |
//!   look 0.20 s (n 31) | host 1.20 s (n 70012) | kvm exits 9123411 pf_taken 801234 ...
//! ```
//!
//! - `run`: host time inside `KVM_RUN` until an exit that reaches the engine (`to an exit`), or
//!   until the watchdog's kick (`kicked`): the guest's own work, and the cost of the exits;
//! - `complete`: the second `KVM_RUN` that finishes an I/O, MMIO or MSR instruction;
//! - the exits by kind (`io-clock`, `io-pic`, `io-uart`, `io-timer`, `io-other`, `mmio`, `msr`,
//!   `hlt`, `window`): the engine's handling of each, the devices' work included;
//! - `deliver`: the interrupt rule at the loop's top (the devices' levels, the virtio queues);
//! - `look`, `state`: the spin observer's looks and full-state looks;
//! - `host`: the stop hook at every exit, with the conversation with the host at the lock-step
//!   stops; its parts `stop` (the stops, one for each), `lines` (the console's lines sent to the
//!   host at the stops) and `wait` (the waits for the host's next command, one for each command);
//! - `snap`, `restore`, `fp`, `dump`: snapshots, restores, fingerprints, and the `DUMP`s of a
//!   stop's state for the host's resource account;
//! - `kvm`: KVM's own counters over the same time (`KVM_GET_STATS_FD`), among them the exits
//!   that KVM handled in the kernel and the page faults of guest RAM.
//!
//! Milestone 564 (tentative number) splits the time `to an exit` further. These parts are inside
//! it, so the line's `other` does not count them again:
//!
//! - `bp-run` and `bp`: the `KVM_RUN`s that ended at a breakpoint's stop of the system-call clock,
//!   the loop clock or the function contracts, and the engine's work at each such stop (the
//!   registers read and written, the breakpoints set). A stop is no exit of the guest.
//! - `to-clock`, `to-uart`, `to-timer`, `to-pic`, `to-io`, `to-mmio`, `to-msr`, `to-hlt`,
//!   `to-window`, `to-clockev` and `to-debug`: the last `KVM_RUN` before each exit, by the
//!   exit's kind (`to-clockev`: the clock events of the system-call clock and the loop clock).
//!
//! Milestone 569 (tentative number) counts the console's exits by register (`| uart` at the
//! line's end): the writes of the transmit register (`out-thr`), the reads of the receive,
//! status and interrupt registers (`in-rbr`, `in-lsr`, `in-iir`), the writes of the interrupt
//! enable register (`out-ier`), the others, the console's strings with their bytes (`strings`,
//! `bytes`), and the reads of typed input through the clock page with their bytes (`reads`,
//! `typed`).
//!
//! Milestone 576 (tentative number) splits `restore` into `restore-map` (guest RAM mapped from
//! the snapshot's base again, or the pages written since given back to it), `restore-copy` (the
//! snapshot's own pages written back) and `restore-vm` (the fresh VM), and `fp` by `fp-map` (the
//! kernel's page map read for RAM's own pages). These parts are inside `restore` and `fp`. At
//! the line's end, `| ram` gives the pages of RAM's own (4 KiB) at the restores and at the
//! fingerprints.

use std::cell::Cell;
use std::time::Instant;

/// The parts of the engine's host time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    RunExit,
    RunKick,
    Complete,
    IoClock,
    IoPic,
    IoUart,
    IoTimer,
    IoOther,
    Mmio,
    Msr,
    Hlt,
    Window,
    Deliver,
    Look,
    State,
    Host,
    Stop,
    Lines,
    Wait,
    Snap,
    Restore,
    Fp,
    Dump,
    BpRun,
    Bp,
    ToClock,
    ToUart,
    ToTimer,
    ToPic,
    ToIo,
    ToMmio,
    ToMsr,
    ToHlt,
    ToWindow,
    ToClockEv,
    ToDebug,
    RestoreMap,
    RestoreCopy,
    RestoreVm,
    FpMap,
}

const N: usize = 40;

/// The parts in their order (the index of a part is its number).
const PARTS: [Part; N] = [
    Part::RunExit,
    Part::RunKick,
    Part::Complete,
    Part::IoClock,
    Part::IoPic,
    Part::IoUart,
    Part::IoTimer,
    Part::IoOther,
    Part::Mmio,
    Part::Msr,
    Part::Hlt,
    Part::Window,
    Part::Deliver,
    Part::Look,
    Part::State,
    Part::Host,
    Part::Stop,
    Part::Lines,
    Part::Wait,
    Part::Snap,
    Part::Restore,
    Part::Fp,
    Part::Dump,
    Part::BpRun,
    Part::Bp,
    Part::ToClock,
    Part::ToUart,
    Part::ToTimer,
    Part::ToPic,
    Part::ToIo,
    Part::ToMmio,
    Part::ToMsr,
    Part::ToHlt,
    Part::ToWindow,
    Part::ToClockEv,
    Part::ToDebug,
    Part::RestoreMap,
    Part::RestoreCopy,
    Part::RestoreVm,
    Part::FpMap,
];

const NAMES: [&str; N] = [
    "to an exit",
    "kicked",
    "complete",
    "io-clock",
    "io-pic",
    "io-uart",
    "io-timer",
    "io-other",
    "mmio",
    "msr",
    "hlt",
    "window",
    "deliver",
    "look",
    "state",
    "host",
    "stop",
    "lines",
    "wait",
    "snap",
    "restore",
    "fp",
    "dump",
    "bp-run",
    "bp",
    "to-clock",
    "to-uart",
    "to-timer",
    "to-pic",
    "to-io",
    "to-mmio",
    "to-msr",
    "to-hlt",
    "to-window",
    "to-clockev",
    "to-debug",
    "restore-map",
    "restore-copy",
    "restore-vm",
    "fp-map",
];

/// KVM's counters a line shows (when they moved).
const KVM_SHOWN: [&str; 14] = [
    "exits",
    "io_exits",
    "mmio_exits",
    "halt_exits",
    "irq_exits",
    "irq_window_exits",
    "signal_exits",
    "request_irq_exits",
    "pf_taken",
    "pf_fixed",
    "pf_guest",
    "nested_run",
    "vm.pages_4k",
    "vm.pages_2m",
];

/// The accumulated parts since the last line.
pub struct Phases {
    // cells: a fingerprint is taken through a shared reference
    t: [Cell<f64>; N],
    n: [Cell<u64>; N],
    since: Instant,
    vtime: u64,
    exits: u64,
    /// guest nanoseconds the clock jumped at idle HLTs and resolved loops
    pub jump_ns: u64,
    /// the guest time and exits of the stretches before a restore ([`Phases::rebase`])
    done: (u64, u64),
    /// the full-state looks' arrivals counted at the last line (the engine's own count)
    pub arrivals: u64,
    /// the host time of the last `KVM_RUN` that ended at an exit of the guest (Milestone 564)
    pub last_run: Cell<f64>,
    kvm: Vec<(String, u64)>,
    /// the console's exits by register (Milestone 569): [out, in] x the 8 registers, then the
    /// console's strings and their bytes, the typed input's reads and their bytes
    uart: [Cell<u64>; 20],
    /// Milestone 576 (tentative number): the pages of RAM's own (written since its base) at the
    /// restores and at the fingerprints
    own: [Cell<u64>; 2],
}

impl Phases {
    pub fn new(vtime: u64, exits: u64, kvm: Vec<(String, u64)>) -> Phases {
        Phases {
            t: std::array::from_fn(|_| Cell::new(0.0)),
            n: std::array::from_fn(|_| Cell::new(0)),
            since: Instant::now(),
            vtime,
            exits,
            jump_ns: 0,
            done: (0, 0),
            arrivals: 0,
            last_run: Cell::new(0.0),
            kvm,
            uart: std::array::from_fn(|_| Cell::new(0)),
            own: std::array::from_fn(|_| Cell::new(0)),
        }
    }

    /// One access of the console's register `off` (Milestone 569, tentative number).
    pub fn uart(&self, input: bool, off: u16) {
        let i = (off as usize & 7) + if input { 8 } else { 0 };
        self.uart[i].set(self.uart[i].get() + 1);
    }

    /// One of the console's strings of `n` bytes (Milestone 569, tentative number).
    pub fn cons(&self, n: u64) {
        self.uart[16].set(self.uart[16].get() + 1);
        self.uart[17].set(self.uart[17].get() + n);
    }

    /// One read of `n` typed bytes through the clock page (Milestone 569, tentative number).
    pub fn cons_rx(&self, n: u64) {
        self.uart[18].set(self.uart[18].get() + 1);
        self.uart[19].set(self.uart[19].get() + n);
    }

    /// Add `secs` of host time to `p`, and count it once.
    pub fn add(&self, p: Part, secs: f64) {
        let i = p as usize;
        self.t[i].set(self.t[i].get() + secs);
        self.n[i].set(self.n[i].get() + 1);
    }

    /// A restore: the guest's clock and exit count were `old` and go on from `new` (each a
    /// pair of the clock and the exits). The line's guest time and exits add both stretches.
    pub fn rebase(&mut self, old: (u64, u64), new: (u64, u64)) {
        self.done.0 += old.0.wrapping_sub(self.vtime);
        self.done.1 += old.1.wrapping_sub(self.exits);
        self.vtime = new.0;
        self.exits = new.1;
    }

    /// Whether `p` is a part of the time `to an exit` (Milestone 564, tentative number).
    pub fn inside_run(p: Part) -> bool {
        (Part::BpRun as usize..=Part::ToDebug as usize).contains(&(p as usize))
    }

    /// Whether `p` is a part of `restore` or `fp` (Milestone 576, tentative number).
    pub fn inside_other(p: Part) -> bool {
        (p as usize) >= Part::RestoreMap as usize
    }

    /// Count `n` pages of `RAM`'s own at a restore (`at_fp` false) or a fingerprint (Milestone
    /// 576, tentative number).
    pub fn own_pages(&self, at_fp: bool, n: u64) {
        let c = &self.own[at_fp as usize];
        c.set(c.get() + n);
    }

    /// The part of the last `KVM_RUN` before the exit `e` (Milestone 564, tentative number).
    pub fn to_part(e: &crate::cpu::Exit) -> Option<Part> {
        use crate::cpu::Exit;
        Some(match e {
            Exit::Io { port, .. } => match Phases::port_part(*port) {
                Part::IoClock => Part::ToClock,
                Part::IoUart => Part::ToUart,
                Part::IoTimer => Part::ToTimer,
                Part::IoPic => Part::ToPic,
                _ => Part::ToIo,
            },
            Exit::Mmio { .. } => Part::ToMmio,
            Exit::RdMsr { .. } | Exit::WrMsr { .. } => Part::ToMsr,
            Exit::Hlt => Part::ToHlt,
            Exit::IrqWindow => Part::ToWindow,
            Exit::SysClock | Exit::LoopClock => Part::ToClockEv,
            Exit::Debug => Part::ToDebug,
            _ => return None,
        })
    }

    /// The part of a port's exit.
    pub fn port_part(port: u16) -> Part {
        match port {
            crate::layout::PORT_CLOCK => Part::IoClock,
            crate::layout::PORT_TIMER => Part::IoTimer,
            p if crate::pic::Pic::handles(p) => Part::IoPic,
            p if (crate::uart::BASE..crate::uart::BASE + 8).contains(&p) => Part::IoUart,
            // Milestone 569 (tentative number): the console's strings are the console's exits
            crate::layout::PORT_CONS => Part::IoUart,
            _ => Part::IoOther,
        }
    }

    /// The line of the parts since the last one (then counted again from zero).
    pub fn line(&mut self, tag: &str, vtime: u64, exits: u64, kvm: Vec<(String, u64)>) -> String {
        let wall = self.since.elapsed().as_secs_f64();
        let guest = (self.done.0 + vtime.wrapping_sub(self.vtime)) as f64 / 1e9;
        let nx = self.done.1 + exits.wrapping_sub(self.exits);
        let mut s = format!(
            "hydo-kvm: PHASES {tag} wall {wall:.2} s guest {guest:.2} s (idle jumps {:.2} s) exits {nx}",
            self.jump_ns as f64 / 1e9
        );
        let t = |i: usize| self.t[i].get();
        let run = t(0) + t(1);
        s.push_str(&format!(
            " | run {run:.2} s ({} {:.2} s, {} {:.2} s n {})",
            NAMES[0],
            t(0),
            NAMES[1],
            t(1),
            self.n[1].get()
        ));
        let mut rest = 0.0;
        for i in 2..N {
            let n = self.n[i].get();
            if n != 0 {
                s.push_str(&format!(" | {} {:.2} s n {n}", NAMES[i], t(i)));
                if ![Part::Stop, Part::Lines, Part::Wait].contains(&PARTS[i])
                    && !Phases::inside_run(PARTS[i])
                    && !Phases::inside_other(PARTS[i])
                {
                    // the waits are a part of `host`, the new parts of `to an exit`
                    rest += t(i);
                }
            }
        }
        let other = wall - run - rest;
        s.push_str(&format!(" | other {other:.2} s"));
        let old = |name: &str| {
            self.kvm
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| *v)
                .unwrap_or(0)
        };
        let mut kv = String::new();
        for (k, v) in &kvm {
            if KVM_SHOWN.contains(&k.as_str()) {
                // a restore makes a fresh VM, whose counters start at 0
                let o = old(k);
                let d = if k.starts_with("vm.pages") || *v < o {
                    *v
                } else {
                    v - o
                };
                if d != 0 {
                    kv.push_str(&format!(" {k} {d}"));
                }
            }
        }
        if !kv.is_empty() {
            s.push_str(" | kvm");
            s.push_str(&kv);
        }
        let u = |i: usize| self.uart[i].get();
        let regs: u64 = (0..16).map(u).sum();
        if regs + u(16) + u(18) != 0 {
            let named = u(0) + u(8) + u(8 + 5) + u(8 + 2) + u(1);
            s.push_str(&format!(
                " | uart out-thr {} in-rbr {} in-lsr {} in-iir {} out-ier {} other {} strings {} bytes {} reads {} typed {}",
                u(0),
                u(8),
                u(8 + 5),
                u(8 + 2),
                u(1),
                regs - named,
                u(16),
                u(17),
                u(18),
                u(19)
            ));
        }
        let (ro, fo) = (self.own[0].get(), self.own[1].get());
        if ro != 0 || fo != 0 {
            s.push_str(&format!(" | ram own-at-restore {ro} own-at-fp {fo}"));
        }
        let arrivals = self.arrivals;
        *self = Phases::new(vtime, exits, kvm);
        self.arrivals = arrivals;
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_each_part_once_and_starts_again() {
        let mut p = Phases::new(1_000, 10, vec![("exits".into(), 5)]);
        p.add(Part::RunExit, 1.5);
        p.add(Part::RunKick, 0.5);
        p.add(Part::IoClock, 0.25);
        p.add(Part::IoClock, 0.25);
        p.jump_ns = 2_000_000_000;
        let l = p.line(
            "boot",
            3_000_001_000,
            110,
            vec![("exits".into(), 55), ("vm.pages_4k".into(), 7)],
        );
        assert!(l.starts_with("hydo-kvm: PHASES boot wall "), "{l}");
        assert!(
            l.contains("guest 3.00 s (idle jumps 2.00 s) exits 100"),
            "{l}"
        );
        assert!(
            l.contains("run 2.00 s (to an exit 1.50 s, kicked 0.50 s n 1)"),
            "{l}"
        );
        assert!(l.contains("io-clock 0.50 s n 2"), "{l}");
        assert!(!l.contains("mmio"), "{l}");
        assert!(l.contains("kvm exits 50 vm.pages_4k 7"), "{l}");
        p.rebase((5_000_001_000, 200), (1_000_001_000, 50));
        let l2 = p.line("r1", 2_000_001_000, 60, vec![("exits".into(), 55)]);
        // 2 s and 90 exits before the restore, 1 s and 10 exits after it
        assert!(
            l2.contains("guest 3.00 s (idle jumps 0.00 s) exits 100"),
            "{l2}"
        );
        assert!(!l2.contains("io-clock"), "{l2}");
        assert!(!l2.contains("| kvm"), "{l2}");
    }

    #[test]
    fn the_parts_inside_the_run_are_not_counted_twice() {
        let mut p = Phases::new(0, 0, vec![]);
        p.add(Part::RunExit, 2.0);
        p.add(Part::ToClock, 1.0);
        p.add(Part::BpRun, 0.5);
        p.add(Part::Bp, 0.25);
        let l = p.line("t", 0, 0, vec![]);
        assert!(l.contains("| to-clock 1.00 s n 1"), "{l}");
        assert!(l.contains("| bp-run 0.50 s n 1 | bp 0.25 s n 1"), "{l}");
        let other: f64 = l
            .split("other ")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(other < 0.0 && other > -2.1, "{l}");
        assert_eq!(Phases::to_part(&crate::cpu::Exit::Hlt), Some(Part::ToHlt));
        assert_eq!(Phases::to_part(&crate::cpu::Exit::Kick), None);
    }

    #[test]
    fn ports_have_their_parts() {
        assert_eq!(Phases::port_part(crate::layout::PORT_CLOCK), Part::IoClock);
        assert_eq!(Phases::port_part(crate::layout::PORT_TIMER), Part::IoTimer);
        assert_eq!(Phases::port_part(0x20), Part::IoPic);
        assert_eq!(Phases::port_part(crate::uart::BASE + 5), Part::IoUart);
        assert_eq!(Phases::port_part(crate::layout::PORT_CONS), Part::IoUart);
        assert_eq!(Phases::port_part(0x80), Part::IoOther);
    }
}
