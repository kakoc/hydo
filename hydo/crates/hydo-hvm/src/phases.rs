//! Where the host time of a boot or a run goes on the Mac engine (`HYDO_HVM_PHASES`, Milestone
//! 572, tentative number): a diagnostic of the host side only, as the KVM engine's of Milestones
//! 472 and 564. Nothing of it reaches the guest, a snapshot or a fingerprint; with the variable
//! unset the engine keeps no clock of its own work.
//!
//! The run loop adds the host time of each of its parts to one of the [`Part`]s and counts it. At
//! each `RESULT` the engine prints one line into its log with the parts since the last line:
//!
//! ```text
//! hydo-hvm: PHASES <tag> wall 1.20 s guest 9.10 s (idle jumps 7.90 s) exits 210345 |
//!   run 0.61 s (to an exit 0.52 s, kicked 0.01 s n 3) | deliver 0.05 s n 230111 | ... |
//!   to-counter 0.20 s n 98012 | counter 0.01 s n 98012 | ... | other 0.02 s |
//!   uart out-thr 4100 in-rbr 120 ... | sysclock stops 51020 svc 40210 events 12
//! ```
//!
//! - `run`: host time inside `hv_vcpu_run` until an exit of the guest (`to an exit`) or until the
//!   watchdog's kick (`kicked`). `to an exit` is split by the exit's kind into the `to-*` parts:
//!   `to-counter` (a read of the guest's counter, `CNTPCT_EL0`), `to-timer` (the timer's
//!   registers), `to-sysreg` (other system registers), `to-uart` (the console), `to-gicd` and
//!   `to-gicc` (the interrupt controller), `to-virtio` (the disks and the network), `to-mmio`,
//!   `to-hvc` (the guest's idle call and PSCI), `to-wfi`, `to-step` (single steps to an unmask
//!   instruction), `to-clockev` (the system-call clock's and the loop clock's events).
//! - the exits by the same kinds without `to-`: the engine's handling of each exit, from the
//!   return of `hv_vcpu_run` to the next turn of the loop, the devices' work included.
//! - `bp-run` and `bp`: the `hv_vcpu_run`s that ended at a stop of the system-call clock or the
//!   loop clock that is no exit of the guest, and the engine's work at each such stop.
//! - `deliver`: the interrupt rule at the loop's top, the marker's scan and the vCPU's setup.
//! - `aside`: the spin observer's looks, the function contracts' and the checkpoints' stops, and
//!   the handling of a kick.
//! - `host`: the stop hook at every exit without its lock-step stops; `stop`: the lock-step stops,
//!   the conversation with the host, without the snapshots taken there.
//! - `snap`, `restore`, `fp`: snapshots, restores and fingerprints. Inside `restore`: the new VM
//!   (`restore-vm`), the copy of the snapshot's pages (`restore-copy`), and the instruction cache
//!   made coherent with them (`restore-icache`).
//! - `wp-run` and `wp` (Milestone 576, tentative number, [`crate::written`]): the
//!   `hv_vcpu_run`s that ended at the guest's first write to a page since a sync point, which is
//!   no exit of the guest, and the engine's work there.
//!
//! Each part's time is its own: no part holds another, so `other` is the wall time less all of
//! them.
//!
//! At the line's end come the console's exits by register (`| uart`), the system-call clock's
//! stops, the system calls among them, and its events (`| sysclock`), and with a clock page
//! (Milestone 574, tentative number) its reads in memory, its system-call clock events, and the
//! console's strings and typed-input batches with their bytes (`| page`). Then the pages that
//! runs wrote (`| written`): the first writes that stopped the vCPU, the pages on the list at the
//! sync points, the pages the restores looked at and wrote (16 KiB each), and the 4 KiB pages the
//! fingerprints hashed from their bytes.

use std::cell::Cell;
use std::time::Instant;

/// The kinds of an exit of the guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Counter,
    Timer,
    Sysreg,
    Uart,
    Gicd,
    Gicc,
    Virtio,
    Mmio,
    Hvc,
    Wfi,
    Step,
    ClockEv,
    Other,
}

/// The number of exit kinds.
pub const NK: usize = 13;

const KIND_NAMES: [&str; NK] = [
    "counter", "timer", "sysreg", "uart", "gicd", "gicc", "virtio", "mmio", "hvc", "wfi", "step",
    "clockev", "other",
];

/// The parts of the engine's host time that are not one exit kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    RunExit,
    RunKick,
    Deliver,
    Aside,
    Host,
    Stop,
    Snap,
    Restore,
    Fp,
    BpRun,
    Bp,
    RestoreVm,
    RestoreCopy,
    RestoreIcache,
    WpRun,
    Wp,
}

const NP: usize = 16;

const PART_NAMES: [&str; NP] = [
    "to an exit",
    "kicked",
    "deliver",
    "aside",
    "host",
    "stop",
    "snap",
    "restore",
    "fp",
    "bp-run",
    "bp",
    "restore-vm",
    "restore-copy",
    "restore-icache",
    "wp-run",
    "wp",
];

/// The counts of the pages a run wrote (Milestone 576, tentative number; [`crate::written`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    /// the guest's first writes to a page that stopped the vCPU
    Faults,
    /// the pages on the list at a sync point
    Marked,
    /// the pages a restore looked at
    RestoreSeen,
    /// the pages a restore wrote
    RestoreWrote,
    /// the 4 KiB pages a fingerprint hashed from their bytes
    FpHashed,
}

const NC: usize = 5;

/// Whether `p` is a part of another part's time (of `restore`), so `other` does not count it again.
fn inside(p: usize) -> bool {
    (Part::RestoreVm as usize..=Part::RestoreIcache as usize).contains(&p)
}

/// The exit's kind from its exception class, its address and its syndrome (`ram` = the guest RAM's
/// range), as [`crate::vmm::Vmm`]'s window of the last exits names them.
pub fn kind(ec: u64, pa: u64, syndrome: u64, ram: (u64, u64)) -> Kind {
    use crate::layout::*;
    match ec {
        0x24 if (GICD_BASE..GICD_BASE + 0x1000).contains(&pa) => Kind::Gicd,
        0x24 if (GICC_BASE..GICC_BASE + 0x2000).contains(&pa) => Kind::Gicc,
        0x24 if (UART_BASE..UART_BASE + 0x100).contains(&pa) => Kind::Uart,
        0x24 if pa >= ram.1 || pa < ram.0 => Kind::Virtio,
        0x24 => Kind::Mmio,
        // op0 3, op1 3, CRn 14: the counter (CRm 0) and the timer (CRm 2)
        0x18 if (syndrome >> 10) & 15 == 14 && (syndrome >> 14) & 7 == 3 => {
            if (syndrome >> 1) & 15 == 0 && (syndrome >> 17) & 7 == 1 {
                Kind::Counter
            } else {
                Kind::Timer
            }
        }
        0x18 => Kind::Sysreg,
        0x16 => Kind::Hvc,
        0x01 => Kind::Wfi,
        0x32 | 0x33 => Kind::Step,
        _ => Kind::Other,
    }
}

/// The accumulated parts since the last line.
pub struct Phases {
    // cells: a fingerprint is taken through a shared reference
    t: [Cell<f64>; NP],
    n: [Cell<u64>; NP],
    to_t: [Cell<f64>; NK],
    h_t: [Cell<f64>; NK],
    nk: [Cell<u64>; NK],
    since: Instant,
    /// guest ticks and exits of the runs since the last line ([`Phases::guest`])
    ticks: u64,
    exits: u64,
    /// guest ticks the clock jumped at idle waits
    pub jump_ticks: u64,
    /// the console's exits by register: [out, in] x the 8 registers
    uart: [Cell<u64>; 16],
    /// the system-call clock's stops, system calls and events at the last line
    sc_last: (u64, u64, u64),
    /// the clock page's counts at the last line (Milestone 574, tentative number): reads in
    /// memory, events, strings out and their bytes, typed-input batches and their bytes
    pv_last: [u64; 6],
    /// the pages a run wrote ([`Count`])
    wp: [Cell<u64>; NC],
}

impl Default for Phases {
    fn default() -> Phases {
        Phases::new()
    }
}

impl Phases {
    pub fn new() -> Phases {
        Phases {
            t: std::array::from_fn(|_| Cell::new(0.0)),
            n: std::array::from_fn(|_| Cell::new(0)),
            to_t: std::array::from_fn(|_| Cell::new(0.0)),
            h_t: std::array::from_fn(|_| Cell::new(0.0)),
            nk: std::array::from_fn(|_| Cell::new(0)),
            since: Instant::now(),
            ticks: 0,
            exits: 0,
            jump_ticks: 0,
            uart: std::array::from_fn(|_| Cell::new(0)),
            sc_last: (0, 0, 0),
            pv_last: [0; 6],
            wp: std::array::from_fn(|_| Cell::new(0)),
        }
    }

    /// Count `n` more of `c`.
    pub fn count(&self, c: Count, n: u64) {
        let i = c as usize;
        self.wp[i].set(self.wp[i].get() + n);
    }

    /// Add `secs` of host time to `p`, and count it once.
    pub fn add(&self, p: Part, secs: f64) {
        let i = p as usize;
        self.t[i].set(self.t[i].get() + secs);
        self.n[i].set(self.n[i].get() + 1);
    }

    /// The host time of the parts `ps` so far: a part that holds others takes theirs out.
    pub fn sum(&self, ps: &[Part]) -> f64 {
        ps.iter().map(|p| self.t[*p as usize].get()).sum()
    }

    /// The `hv_vcpu_run` of `secs` before an exit of the kind `k`.
    pub fn to_exit(&self, k: Kind, secs: f64) {
        self.add(Part::RunExit, secs);
        let i = k as usize;
        self.to_t[i].set(self.to_t[i].get() + secs);
        self.nk[i].set(self.nk[i].get() + 1);
    }

    /// The engine's handling of an exit of the kind `k`.
    pub fn handled(&self, k: Kind, secs: f64) {
        let i = k as usize;
        self.h_t[i].set(self.h_t[i].get() + secs);
    }

    /// One access of the console's register `off`.
    pub fn uart(&self, read: bool, off: u64) {
        let i = (off as usize & 7) + if read { 8 } else { 0 };
        self.uart[i].set(self.uart[i].get() + 1);
    }

    /// A run loop's guest ticks and exits.
    pub fn guest(&mut self, ticks: u64, exits: u64) {
        self.ticks += ticks;
        self.exits += exits;
    }

    /// The line of the parts since the last one (then counted again from zero); `sc`: the
    /// system-call clock's stops, system calls and events so far; `pv`: the clock page's counts
    /// so far (reads in memory, events, strings out and their bytes, typed-input batches and
    /// their bytes).
    pub fn line(&mut self, tag: &str, sc: Option<(u64, u64, u64)>, pv: Option<[u64; 6]>) -> String {
        let wall = self.since.elapsed().as_secs_f64();
        let secs = |ticks: u64| ticks as f64 / crate::layout::CNTFRQ as f64;
        let mut s = format!(
            "hydo-hvm: PHASES {tag} wall {wall:.2} s guest {:.2} s (idle jumps {:.2} s) exits {}",
            secs(self.ticks),
            secs(self.jump_ticks),
            self.exits
        );
        let t = |p: Part| self.t[p as usize].get();
        let run = t(Part::RunExit) + t(Part::RunKick);
        s.push_str(&format!(
            " | run {run:.4} s (to an exit {:.4} s, kicked {:.4} s n {})",
            t(Part::RunExit),
            t(Part::RunKick),
            self.n[Part::RunKick as usize].get()
        ));
        let mut rest = 0.0;
        for i in 2..NP {
            let n = self.n[i].get();
            if n != 0 {
                s.push_str(&format!(
                    " | {} {:.4} s n {n}",
                    PART_NAMES[i],
                    self.t[i].get()
                ));
                if !inside(i) {
                    rest += self.t[i].get();
                }
            }
        }
        for k in 0..NK {
            let n = self.nk[k].get();
            if n != 0 {
                s.push_str(&format!(
                    " | to-{} {:.4} s n {n} | {} {:.4} s",
                    KIND_NAMES[k],
                    self.to_t[k].get(),
                    KIND_NAMES[k],
                    self.h_t[k].get()
                ));
                rest += self.h_t[k].get();
            }
        }
        let other = wall - run - rest;
        s.push_str(&format!(" | other {other:.4} s"));
        let u = |i: usize| self.uart[i].get();
        let regs: u64 = (0..16).map(u).sum();
        if regs != 0 {
            let named = u(0) + u(8) + u(8 + 5) + u(8 + 2) + u(1);
            s.push_str(&format!(
                " | uart out-thr {} in-rbr {} in-lsr {} in-iir {} out-ier {} other {}",
                u(0),
                u(8),
                u(8 + 5),
                u(8 + 2),
                u(1),
                regs - named
            ));
        }
        if let Some((h, c, e)) = sc {
            let (h0, c0, e0) = self.sc_last;
            // a restore makes a new count only through the clock's own reset: never below
            s.push_str(&format!(
                " | sysclock stops {} svc {} events {}",
                h.saturating_sub(h0),
                c.saturating_sub(c0),
                e.saturating_sub(e0)
            ));
        }
        if let Some(p) = pv {
            let d: Vec<u64> = (0..6)
                .map(|i| p[i].saturating_sub(self.pv_last[i]))
                .collect();
            s.push_str(&format!(
                " | page reads {} events {} out {} out-bytes {} in {} in-bytes {}",
                d[0], d[1], d[2], d[3], d[4], d[5]
            ));
        }
        let c = |x: Count| self.wp[x as usize].get();
        if (0..NC).any(|i| self.wp[i].get() != 0) {
            s.push_str(&format!(
                " | written faults {} marked {} restore-seen {} restore-wrote {} fp-hashed {}",
                c(Count::Faults),
                c(Count::Marked),
                c(Count::RestoreSeen),
                c(Count::RestoreWrote),
                c(Count::FpHashed)
            ));
        }
        let last = sc.unwrap_or((0, 0, 0));
        let pv_last = pv.unwrap_or(self.pv_last);
        *self = Phases::new();
        self.sc_last = last;
        self.pv_last = pv_last;
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::*;

    #[test]
    fn the_kinds_of_exits_are_named_by_class_address_and_register() {
        let ram = (RAM_BASE, RAM_BASE + (1 << 30));
        // mrs x0, cntpct_el0: op0 3 op2 1 op1 3 CRn 14 Rt 0 CRm 0, read
        let cntpct = (3 << 20) | (1 << 17) | (3 << 14) | (14 << 10) | 1;
        assert_eq!(kind(0x18, 0, cntpct, ram), Kind::Counter);
        // cntp_ctl_el0: CRm 2 op2 1
        let ctl = (3 << 20) | (1 << 17) | (3 << 14) | (14 << 10) | (2 << 1);
        assert_eq!(kind(0x18, 0, ctl, ram), Kind::Timer);
        assert_eq!(kind(0x18, 0, 0, ram), Kind::Sysreg);
        assert_eq!(kind(0x24, UART_BASE + 5, 0, ram), Kind::Uart);
        assert_eq!(kind(0x24, GICD_BASE, 0, ram), Kind::Gicd);
        assert_eq!(kind(0x24, GICC_BASE + 0x10, 0, ram), Kind::Gicc);
        assert_eq!(kind(0x24, 0x0a00_0000, 0, ram), Kind::Virtio);
        assert_eq!(kind(0x24, RAM_BASE + 0x1000, 0, ram), Kind::Mmio);
        assert_eq!(kind(0x16, 0, 0, ram), Kind::Hvc);
        assert_eq!(kind(0x01, 0, 0, ram), Kind::Wfi);
        assert_eq!(kind(0x32, 0, 0, ram), Kind::Step);
        assert_eq!(kind(0x3c, 0, 0, ram), Kind::Other);
    }

    #[test]
    fn a_line_adds_the_parts_and_starts_again() {
        let mut p = Phases::new();
        p.to_exit(Kind::Counter, 0.5);
        p.handled(Kind::Counter, 0.25);
        p.add(Part::RunKick, 0.125);
        p.add(Part::Fp, 0.0625);
        p.uart(false, 0);
        p.uart(true, 5);
        p.guest(CNTFRQ, 7);
        let l = p.line("r1", Some((10, 8, 1)), Some([100, 2, 3, 40, 1, 5]));
        assert!(l.starts_with("hydo-hvm: PHASES r1 wall "), "{l}");
        assert!(l.contains("guest 1.00 s"), "{l}");
        assert!(l.contains("exits 7"), "{l}");
        assert!(
            l.contains("to an exit 0.5000 s, kicked 0.1250 s n 1"),
            "{l}"
        );
        assert!(
            l.contains("| to-counter 0.5000 s n 1 | counter 0.2500 s"),
            "{l}"
        );
        assert!(l.contains("| fp 0.0625 s n 1"), "{l}");
        assert!(l.contains("| uart out-thr 1 in-rbr 0 in-lsr 1"), "{l}");
        assert!(l.contains("| sysclock stops 10 svc 8 events 1"), "{l}");
        assert!(
            l.contains("| page reads 100 events 2 out 3 out-bytes 40 in 1 in-bytes 5"),
            "{l}"
        );
        let l2 = p.line("r2", Some((15, 9, 1)), Some([150, 2, 3, 40, 1, 5]));
        assert!(l2.contains("exits 0"), "{l2}");
        assert!(!l2.contains("to-counter"), "{l2}");
        assert!(l2.contains("| sysclock stops 5 svc 1 events 0"), "{l2}");
        assert!(l2.contains("| page reads 50 events 0 out 0"), "{l2}");
    }
}
