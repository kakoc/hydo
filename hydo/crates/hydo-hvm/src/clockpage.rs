//! The clock page and the console's strings on the Mac engine (Milestone 574, tentative number,
//! the fingerprint epoch 12): the arm64 counterpart of the KVM engine's Milestones 564 and 569
//! (docs/design/kvm-engine.md, "The clock page" and "The console's strings").
//!
//! # Why
//!
//! The engine's clock counts VM exits, and every read of the guest's counter is one: the guest
//! kernel reads only `CNTPCT_EL0`, which Hypervisor.framework traps
//! (`CONFIG_ARM_ARCH_TIMER_FORCE_CNTPCT`), and the vDSO's counter is off, so `clock_gettime` is a
//! system call too. After Milestone 572's cuts the reads and the system-call clock's stops were
//! still about 40 million trips in an exploration of the voting app and 1.07 million in one of
//! Redis, and the typed input made most of the console's exits.
//!
//! # The protocol
//!
//! The guest kernels of the epoch 12 (`Image-explore-io-sc-pv` and its two twins, made with
//! `hv/hvm/explore/apply-clockpage.py`) call the HVC function [`HVC_PV`] at an early initcall
//! with the physical address of a page of their own memory. The engine answers with its version
//! ([`Vmm::pv_offer`]): 2 for the clock page, 3 for the clock page and the console's strings, 0
//! for none (`HYDO_HVM_CLOCK_PAGE=0`, an image before the epoch 12, or a configuration where the
//! page would not be exact). The page holds six 64-bit fields, then the console's two areas:
//!
//! | offset | field | written by | meaning |
//! |---|---|---|---|
//! | 0 | `now` | the engine, before the vCPU runs | the clock after the last exit, in counter ticks |
//! | 8 | `room` | the engine, before the vCPU runs | the reads that may stay in memory |
//! | 16 | `reads` | the guest | the reads in memory since the last exit |
//! | 24 | `sys` | the guest | the system calls since the last exit or read |
//! | 32 | `step` | the engine | the ticks of one exit |
//! | 40 | `sys_k` | the engine | the k of the system-call clock |
//! | 64 | `cons` | the guest | the console's output, [`CONS_LEN`] bytes |
//! | 3840 | `rx` | the engine | typed input, [`RX_LEN`] bytes |
//!
//! A read adds one to `reads`; while the count is at most `room` it gives `now + reads × step`
//! and sets `sys` to 0, else it is the trapped read. At every real exit the engine adds `reads`
//! to its exit count and its clock, one step each ([`Vmm::pv_fold`]), before it counts the exit
//! itself. So the n-th read since an exit gives the value the trapped read gives when every read
//! is an exit, and the exit count is that one's too.
//!
//! # The room
//!
//! A read in memory is an exit the engine does not see, so it must be one where nothing would
//! have happened at the run loop's top. [`Vmm::pv_room`] ends the room before:
//!
//! - the timer's deadline with its tick-jitter delay and a device's completion
//!   ([`Vmm::next_event`]), and the hang limit of a held disk request: the first read that reaches
//!   one is a trapped read, so the interrupt or the stop comes at the exit where it came before;
//! - the next forced preemption point and the phase's exit budget, by exit count;
//! - with an interrupt pending, while the engine single-steps the guest, and when the page is
//!   registered but this engine does not serve it ([`Vmm::pv_serves`]), the room is 0.
//!
//! Without any of them the room is [`ROOM_MAX`] reads.
//!
//! The lock-step protocol's stops are no such event. A cadence stop and a send that becomes due
//! come at the first real exit at or after their exit count, as on KVM. Ending the room before
//! each of them would keep a stop for every 64 exits of the explorer's cadence, reads included,
//! and each stop is a trip to the host.
//!
//! # The system-call clock
//!
//! `el0_svc` adds one to `sys` before anything else, with interrupts still masked. At the
//! `sys_k`-th call it makes the HVC [`HVC_SYSCLOCK`], an exit that moves the clock by the
//! system-call clock's steps, the event the breakpoint made before ([`crate::syscalls`]). With
//! the page the engine puts no breakpoint into the vCPU. After the event the engine sets `sys` to
//! 1: the call that made it counts as the first one of the next stretch, as at the breakpoint,
//! whose stop came again when the vCPU went on.
//!
//! # The console's strings
//!
//! From the version 3 the 8250 driver of the guest's 16550 hands whole strings to the engine:
//! [`HVC_CONS_OUT`] with a count `n` appends the first `n` bytes of `cons` to the console, as
//! `n` writes of the transmit register would. [`HVC_CONS_IN`] moves up to [`RX_LEN`] bytes of
//! typed input from the receive queue into `rx` and gives their count. The UART's registers stay,
//! and the guest's driver uses them before the registration and for the interrupt's cause.
//!
//! # What stays the same
//!
//! The page's address and version are in the machine's state ([`crate::machine::Mach::pv`]), so
//! a snapshot keeps them; the fingerprints mix them only when they are set. A guest of the epoch
//! 11 or before never asks for a page, so every one of its values stays.

use crate::layout::RAM_BASE;
use crate::vmm::Vmm;

/// The HVC function of the registration: `x1` = the page's guest-physical address; returns the
/// version offered (2 or 3), or 0.
pub const HVC_PV: u32 = 0xc600_0021;
/// The system-call clock's event.
pub const HVC_SYSCLOCK: u32 = 0xc600_0022;
/// The console's output: `x1` = the count of bytes in `cons`.
pub const HVC_CONS_OUT: u32 = 0xc600_0023;
/// The console's typed input: returns the count of bytes put into `rx`.
pub const HVC_CONS_IN: u32 = 0xc600_0024;

/// The version of the clock page alone, and of the page with the console's strings.
pub const VER_PAGE: u64 = 2;
pub const VER_CONS: u64 = 3;

/// The page's fields (byte offsets).
pub const NOW: usize = 0;
pub const ROOM: usize = 8;
pub const READS: usize = 16;
pub const SYS: usize = 24;
pub const STEP: usize = 32;
pub const SYS_K: usize = 40;
/// The console's output area and its length, and the input area and its length.
pub const CONS: usize = 64;
pub const CONS_LEN: usize = 3776;
pub const RX: usize = CONS + CONS_LEN;
pub const RX_LEN: usize = 256;
/// The page's size.
pub const PAGE: u64 = 4096;

/// The reads that may stay in memory when no event is near.
pub const ROOM_MAX: u64 = 65_536;

/// The room for a page written at the exit count `x` and the clock `v`: the reads that may stay
/// in memory before the next must be an exit. The n-th read is the exit `x + n` at the clock
/// `v + n × step`, so it must be a trapped read when `x + n` reaches `until` (the first exit
/// count where the engine must see an exit: a preemption point, the exit budget) or
/// `v + n × step` reaches `next` (the first clock value where something happens; 0: none).
pub fn room(x: u64, v: u64, step: u64, until: u64, next: u64) -> u64 {
    let mut r = ROOM_MAX;
    if until <= x.saturating_add(1) {
        return 0;
    }
    r = r.min(until - x - 1);
    if next != 0 {
        if next <= v || step == 0 {
            return 0;
        }
        r = r.min((next - v - 1) / step);
    }
    r
}

/// The counts of the page's work since the engine started (`HYDO_HVM_PHASES`'s line).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PvStats {
    /// reads in memory, folded into the exit count
    pub reads: u64,
    /// the system-call clock's events made through the page
    pub events: u64,
    /// console strings and their bytes
    pub outs: u64,
    pub out_bytes: u64,
    /// typed-input batches and their bytes
    pub ins: u64,
    pub in_bytes: u64,
}

impl Vmm {
    fn pv_off(&self, field: usize) -> Option<usize> {
        if self.m.pv == 0 {
            return None;
        }
        Some((self.m.pv - RAM_BASE) as usize + field)
    }

    fn pv_get(&self, field: usize) -> u64 {
        let Some(o) = self.pv_off(field) else {
            return 0;
        };
        let b = self.ram.bytes();
        u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
    }

    fn pv_set(&mut self, field: usize, v: u64) {
        let Some(o) = self.pv_off(field) else {
            return;
        };
        self.ram.bytes_mut()[o..o + 8].copy_from_slice(&v.to_le_bytes());
        self.wp_host(o, 8);
    }

    /// Whether this engine serves the registered page: its reads and its system-call clock.
    /// Else the room stays 0 and `sys_k` the largest value, so the guest reads the counter and
    /// the breakpoint counts its system calls, as without the page (a snapshot of a guest that
    /// registered its page, run on with the loop clock).
    pub(crate) fn pv_serves(&self) -> bool {
        self.m.pv != 0 && self.pv_offer >= VER_PAGE && self.lc.is_none() && !self.sc_by_search
    }

    /// The registration (HVC [`HVC_PV`] with the address `pa`): the version offered.
    pub(crate) fn pv_register(&mut self, pa: u64) -> u64 {
        let ok = self.pv_offer >= VER_PAGE
            && pa.is_multiple_of(PAGE)
            && pa >= RAM_BASE
            && pa + PAGE <= RAM_BASE + self.ram_size;
        if !ok {
            return 0;
        }
        self.m.pv = pa;
        self.m.pv_ver = self.pv_offer;
        // the guest's own fields start at 0; the engine's are written before the vCPU runs
        for f in [READS, SYS] {
            self.pv_set(f, 0);
        }
        self.pv_seen = (0, 0);
        // the system calls are counted in the page from here on: no breakpoint
        self.sc_disarm();
        self.say(&format!(
            "hvm: the clock page at 0x{pa:x} (version {}): the guest reads the clock and counts its system calls there{}",
            self.pv_offer,
            if self.pv_offer >= VER_CONS {
                ", and moves the console's strings through it"
            } else {
                ""
            }
        ));
        self.pv_offer
    }

    /// At a real exit, and before the engine looks at the clock without one: the guest's reads
    /// in memory become exits, one step each (the reads' own exits, as when each was trapped).
    pub(crate) fn pv_fold(&mut self) {
        if self.m.pv == 0 {
            return;
        }
        let r = self.pv_get(READS);
        if r == 0 {
            return;
        }
        self.pv_set(READS, 0);
        self.m.exits = self.m.exits.wrapping_add(r);
        self.m.vtime = self.m.vtime.wrapping_add(self.step.wrapping_mul(r));
        self.m.n_cntpct = self.m.n_cntpct.wrapping_add(r);
        self.pv_stats.reads += r;
    }

    /// A real exit starts the system calls' count: 0, or 1 at the system-call clock's event,
    /// whose call counts in the next stretch.
    pub(crate) fn pv_exit(&mut self, event: bool) {
        if self.m.pv == 0 {
            return;
        }
        self.pv_set(SYS, event as u64);
        self.pv_seen = (0, event as u64);
    }

    /// The room before the vCPU runs (`line_up`: an interrupt is pending at the loop's top).
    pub(crate) fn pv_room(&mut self, line_up: bool) -> u64 {
        if !self.pv_serves() || line_up || self.m.stepping != 0 {
            return 0;
        }
        let x = self.m.exits;
        let mut until = self.max_exits;
        if let Some(p) = self.pct.next_at() {
            until = until.min(p);
        }
        let v = self.m.vtime;
        let mut next = self.next_event();
        if let Some(w) = self.vio.hung_for(v) {
            let d = v.saturating_add(self.vio.hang_limit().saturating_sub(w));
            if next == 0 || d < next {
                next = d;
            }
        }
        room(x, v, self.step, until, next)
    }

    /// Before the vCPU runs after a real exit or a jump of the clock: `now`, `room`, `step` and
    /// `sys_k` into the page.
    pub(crate) fn pv_write(&mut self, line_up: bool) {
        if self.m.pv == 0 {
            return;
        }
        let room = self.pv_room(line_up);
        let k = match &self.sc {
            Some(sc) if self.pv_serves() => sc.k,
            _ => u64::MAX,
        };
        let (now, step) = (self.m.vtime, self.step);
        self.pv_set(NOW, now);
        self.pv_set(ROOM, room);
        self.pv_set(STEP, step);
        self.pv_set(SYS_K, k);
    }

    /// At a kick: whether the guest read the clock or made a system call in memory since the
    /// last kick or exit. Then it is not stuck, and its next exit is at most `room` reads or
    /// `sys_k` calls away: the spin observer does not look (the KVM engine's `pv_moved`).
    pub(crate) fn pv_moved(&mut self) -> bool {
        if !self.pv_serves() {
            return false;
        }
        let now = (self.pv_get(READS), self.pv_get(SYS));
        let moved = now != self.pv_seen;
        self.pv_seen = now;
        moved
    }

    /// The console's string (HVC [`HVC_CONS_OUT`]): the first `n` bytes of `cons`.
    pub(crate) fn pv_cons_out(&mut self, n: u64) -> u64 {
        if self.m.pv == 0 || self.m.pv_ver < VER_CONS {
            return u64::MAX;
        }
        let n = (n as usize).min(CONS_LEN);
        let o = (self.m.pv - RAM_BASE) as usize + CONS;
        let bytes = self.ram.bytes()[o..o + n].to_vec();
        for c in bytes {
            self.con_put(c);
        }
        self.pv_stats.outs += 1;
        self.pv_stats.out_bytes += n as u64;
        0
    }

    /// The typed input (HVC [`HVC_CONS_IN`]): up to [`RX_LEN`] bytes of the receive queue into
    /// `rx`, in order; their count.
    pub(crate) fn pv_cons_in(&mut self) -> u64 {
        if self.m.pv == 0 || self.m.pv_ver < VER_CONS {
            return u64::MAX;
        }
        let o = (self.m.pv - RAM_BASE) as usize + RX;
        let mut n = 0;
        while n < RX_LEN {
            let Some(c) = self.rx_pop() else { break };
            self.ram.bytes_mut()[o + n] = c;
            n += 1;
        }
        self.wp_host(o, n);
        self.pv_stats.ins += 1;
        self.pv_stats.in_bytes += n as u64;
        n as u64
    }

    /// The page's counts for `HYDO_HVM_PHASES`'s line, when a page is registered.
    pub fn pv_stats_now(&self) -> Option<[u64; 6]> {
        let p = &self.pv_stats;
        (self.m.pv != 0).then_some([p.reads, p.events, p.outs, p.out_bytes, p.ins, p.in_bytes])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_ends_before_the_next_event_and_the_next_stop() {
        // nothing near: the largest room
        assert_eq!(room(100, 6400, 64, u64::MAX, 0), ROOM_MAX);
        // a deadline 10 steps away: reads 1..9 stay in memory, the 10th is trapped
        assert_eq!(room(100, 6400, 64, u64::MAX, 6400 + 640), 9);
        // one tick past 9 steps: the 10th read still comes before it
        assert_eq!(room(100, 6400, 64, u64::MAX, 6400 + 577), 9);
        assert_eq!(room(100, 6400, 64, u64::MAX, 6400 + 576), 8);
        // a stop at the exit 105: reads 1..4, the 5th read is the exit 105
        assert_eq!(room(100, 6400, 64, 105, 0), 4);
        // the next exit itself must be seen, or the event is due: no room
        assert_eq!(room(100, 6400, 64, 101, 0), 0);
        assert_eq!(room(100, 6400, 64, 100, 0), 0);
        assert_eq!(room(100, 6400, 64, u64::MAX, 6400), 0);
        assert_eq!(room(100, 6400, 64, u64::MAX, 6000), 0);
        // the smaller of both
        assert_eq!(room(100, 6400, 64, 200, 6400 + 64 * 50), 49);
        assert_eq!(room(100, 6400, 64, 120, 6400 + 64 * 50), 19);
    }

    /// The reads of the page give what the trapped reads give, and the exits too: a model of
    /// both, read for read.
    #[test]
    fn the_reads_in_memory_give_the_values_of_trapped_reads() {
        let step = 64;
        // every read an exit: the clock and the count after each
        let (mut x1, mut v1) = (1000u64, 64_000u64);
        let mut trapped = Vec::new();
        for _ in 0..300 {
            x1 += 1;
            v1 += step;
            trapped.push((x1, v1));
        }
        // the page: rooms of at most 37 reads, a fold at each trapped read
        let (mut x2, mut v2) = (1000u64, 64_000u64);
        let mut reads = 0u64;
        let mut rm = room(x2, v2, step, x2 + 38, 0);
        let mut paged = Vec::new();
        for _ in 0..300 {
            let n = reads + 1;
            if n <= rm {
                reads = n;
                paged.push((x2 + n, v2 + n * step));
            } else {
                // a real exit: fold, then the exit itself
                x2 += reads;
                v2 += reads * step;
                reads = 0;
                x2 += 1;
                v2 += step;
                paged.push((x2, v2));
                rm = room(x2, v2, step, x2 + 38, 0);
            }
        }
        assert_eq!(trapped, paged);
    }
}
