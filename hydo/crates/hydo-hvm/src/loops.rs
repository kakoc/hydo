//! The loop clock on the Mac engine (Milestone 514, tentative number): a guest thread that loops
//! in user code without a system call and without a VM exit moves the guest's clock, so the
//! guest's timer interrupt comes and its kernel can preempt the thread. The KVM engine's clock
//! (`hydo_kvm::loops`, [`hydo_engine_proto::loop_clock`]) with arm64 breakpoints.
//!
//! # The rule
//!
//! - The schedule's `loop=` names up to [`MAX`] addresses of user code. A hardware breakpoint at
//!   each (the pairs from [`FIRST_SLOT`], matched at EL0) stops the vCPU at every arrival there,
//!   from the start of the conversation. Hypervisor.framework sends the stop to the engine, which
//!   is no exit of the guest.
//! - arm64 has no flag that lets one instruction run past its breakpoint, so the engine steps
//!   over it: the breakpoint off, one software step, the breakpoint on again. An arrival costs
//!   two trips to the engine.
//! - The count starts at 0 at every VM exit. In a stretch without an exit, the `k`-th arrival is a
//!   clock event: an exit that moves the clock by `steps` steps. The vCPU stays before the
//!   instruction then, and the stop when it goes on is the first arrival of the next stretch.
//! - The breakpoints are in the vCPU only while the guest runs, and `MDSCR_EL1.MDE`, which they
//!   need, is left out of every save of the vCPU, as the system-call clock's is.
//!
//! # Where the address comes from
//!
//! Where the engine is about to end a run as a SPIN with the vCPU at EL0, it steps the vCPU for a
//! few thousand instructions and picks one address of the loop with
//! [`hydo_engine_proto::loop_clock::canonical`]. The run ends as a SPIN whose words name it, and
//! the host runs the schedule again with the address in `loop=`.
//!
//! # Where the count must not miss an arrival
//!
//! - The spin observer does not look at a kick at one of the addresses: its own breakpoint would
//!   take the stop.
//! - A loop whose passes arrive at an address is not resolved by the spin observer: the arrivals
//!   move the clock ([`Vmm::lc_counted`]).
//! - The function contracts use the same breakpoint pairs: the engine refuses `loop=` with them.

use crate::hv::{sr, HV_REG_CPSR, HV_REG_PC};
use crate::layout::RAM_BASE;
use crate::vmm::Vmm;

pub use hydo_engine_proto::loop_clock::{
    canonical, enough, is_user, LoopClock as Count, ACTIVE, FIND_STEPS, MAX,
};

/// The first breakpoint pair of the clock (pair 0 is the spin observer's, pair 1 the system-call
/// clock's; the function contracts use 1 to 5 and turn both clocks off).
pub const FIRST_SLOT: u16 = 2;
/// DBGBCR: enabled, every byte of the word, EL0 only (PMC 0b10).
const BCR_EL0: u64 = (0xf << 5) | (0b10 << 1) | 1;
/// DBGBCR: enabled, every byte of the word, EL1 only (PMC 0b01): the context switch's pair.
const BCR_EL1: u64 = (0xf << 5) | (1 << 1) | 1;
/// The pair of the context switch's breakpoint (Milestone 517, tentative number), after the
/// loops' pairs.
pub const HOOK_SLOT: u16 = FIRST_SLOT + ACTIVE as u16;
/// Instructions of `__switch_to` that the engine reads for its call of `cpu_switch_to` at most.
const HOOK_SCAN: usize = 512;
/// MDSCR_EL1.MDE: breakpoints on; .SS: software step.
const MDE: u64 = 1 << 15;
const SS: u64 = 1;
/// PSTATE.SS in CPSR.
const PSTATE_SS: u64 = 1 << 21;

fn bvr(i: usize) -> u16 {
    sr::DBGBVR0_EL1 + 8 * (FIRST_SLOT + i as u16)
}
fn bcr(i: usize) -> u16 {
    sr::DBGBCR0_EL1 + 8 * (FIRST_SLOT + i as u16)
}

/// The Mac engine's loop clock: the count, and the breakpoints' state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopClock {
    pub c: Count,
    /// the breakpoints are in the vCPU (while the guest runs)
    pub armed: bool,
    /// whether the guest's own MDSCR_EL1 had MDE set when the breakpoints went in
    pub guest_mde: bool,
    /// the address whose instruction the vCPU steps over now (its breakpoint is off)
    pub stepping: Option<u64>,
    /// the addresses in the breakpoint pairs now: the first [`ACTIVE`] of `loop=` that the
    /// current page tables (TTBR0_EL1) map ([`Vmm::lc_choose`])
    pub active: Vec<u64>,
    /// Milestone 517 (tentative number): the context switch's call of `cpu_switch_to` in
    /// `__switch_to` (its address, the target, whether it links), once read from guest RAM;
    /// its breakpoint is in while there are more addresses than pairs
    pub hook: Option<(u64, u64, bool)>,
    /// stops at the context switch (statistics)
    pub switches: u64,
}

impl LoopClock {
    pub fn new(at: &[u64], k: u64, steps: u64) -> LoopClock {
        LoopClock {
            c: Count::new(at, k, steps),
            armed: false,
            guest_mde: false,
            stepping: None,
            active: Vec::new(),
            hook: None,
            switches: 0,
        }
    }
}

impl Vmm {
    /// Put the breakpoints into the vCPU before the guest runs; a new stretch counts from 0.
    pub(crate) fn lc_arm(&mut self) {
        if self.lc.is_none() {
            return;
        }
        self.lc_choose();
        let Some(lc) = self.lc.as_ref() else { return };
        let at = lc.active.clone();
        let had = lc.armed;
        let m = self.v().sys(sr::MDSCR_EL1, 0);
        if let Some(lc) = self.lc.as_mut() {
            if !had {
                lc.guest_mde = m & MDE != 0;
            }
            lc.armed = true;
            lc.c.armed = true;
            lc.c.n = 0;
        }
        for i in 0..ACTIVE {
            match at.get(i) {
                Some(a) => {
                    self.v()
                        .set_sys("hv_vcpu_set_sys_reg(loop clock)", bvr(i), *a);
                    self.v()
                        .set_sys("hv_vcpu_set_sys_reg(loop clock)", bcr(i), BCR_EL0);
                }
                None => self
                    .v()
                    .set_sys("hv_vcpu_set_sys_reg(loop clock)", bcr(i), 0),
            }
        }
        // Milestone 517 (tentative number): the context switch, where the addresses do not fit
        match self.lc_hook_wanted() {
            Some(h) => {
                self.v().set_sys(
                    "hv_vcpu_set_sys_reg(loop clock)",
                    sr::DBGBVR0_EL1 + 8 * HOOK_SLOT,
                    h,
                );
                self.v().set_sys(
                    "hv_vcpu_set_sys_reg(loop clock)",
                    sr::DBGBCR0_EL1 + 8 * HOOK_SLOT,
                    BCR_EL1,
                );
            }
            None => self.v().set_sys(
                "hv_vcpu_set_sys_reg(loop clock)",
                sr::DBGBCR0_EL1 + 8 * HOOK_SLOT,
                0,
            ),
        }
        self.v()
            .set_sys("hv_vcpu_set_sys_reg(loop clock)", sr::MDSCR_EL1, m | MDE);
    }

    /// Milestone 517 (tentative number): the address of the context switch's breakpoint while
    /// the loop clock has more addresses than pairs, or None. The call of `cpu_switch_to` is
    /// read from guest RAM once, from the symbols of the kernel's `System.map`.
    fn lc_hook_wanted(&mut self) -> Option<u64> {
        let (sw, target) = self.lc_switch?;
        let lc = self.lc.as_ref()?;
        if lc.c.at.len() <= ACTIVE {
            return None;
        }
        if lc.hook.is_none() {
            let b = self.ram.bytes();
            // a 39-bit or a 48-bit kernel's image (Milestone 519, tentative number)
            let o = crate::layout::kimage_offset(sw)?;
            let insns: Vec<u32> = (0..HOOK_SCAN as u64)
                .map_while(|i| {
                    let o = (o + 4 * i) as usize;
                    b.get(o..o + 4)
                        .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
                })
                .collect();
            let Some((at, link)) = hydo_engine_proto::loop_clock::switch_call(&insns, sw, target)
            else {
                self.lc_switch = None;
                self.say(&format!(
                    "hvm: the loop clock: no call of cpu_switch_to in __switch_to at 0x{sw:x}; \
                     its addresses are chosen at exits and at the kernel's vector only"
                ));
                return None;
            };
            if let Some(lc) = self.lc.as_mut() {
                lc.hook = Some((at, target, link));
            }
            self.say(&format!(
                "hvm: the loop clock: the context switch at 0x{at:x} (the call of cpu_switch_to in __switch_to) chooses each process's addresses"
            ));
        }
        self.lc.as_ref()?.hook.map(|h| h.0)
    }

    /// Milestone 517 (tentative number): a breakpoint stop at `pc` (EC 0x30) at the context
    /// switch's call: the engine does the branch (and the link), so no step is needed, and the
    /// incoming process's addresses go in. True when it was this stop: the guest goes on.
    pub(crate) fn lc_hook_stop(&mut self, pc: u64) -> bool {
        let Some((at, target, link)) = self
            .lc
            .as_ref()
            .filter(|l| l.armed && l.c.at.len() > ACTIVE)
            .and_then(|l| l.hook)
        else {
            return false;
        };
        if pc != at {
            return false;
        }
        if link {
            self.wr(crate::hv::HV_REG_X0 + 30, at + 4);
        }
        self.wr(HV_REG_PC, target);
        if let Some(lc) = self.lc.as_mut() {
            lc.switches += 1;
        }
        self.lc_rearm();
        true
    }

    /// Take the breakpoints out (at every stop of the run loop), so the guest's own state is what
    /// the host's commands, the snapshots and the fingerprints see.
    pub(crate) fn lc_disarm(&mut self) {
        if !self.lc.as_ref().is_some_and(|l| l.armed) {
            return;
        }
        self.lc_settle();
        let (n, guest) = self
            .lc
            .as_ref()
            .map_or((0, false), |l| (ACTIVE, l.guest_mde));
        if let Some(lc) = self.lc.as_mut() {
            lc.armed = false;
        }
        for i in 0..n {
            self.v()
                .set_sys("hv_vcpu_set_sys_reg(loop clock)", bcr(i), 0);
        }
        self.v().set_sys(
            "hv_vcpu_set_sys_reg(loop clock)",
            sr::DBGBCR0_EL1 + 8 * HOOK_SLOT,
            0,
        );
        // back to MDE as it was before the loop clock armed (the system-call clock's or the
        // guest's own)
        let m = self.v().sys(sr::MDSCR_EL1, 0);
        let m = if guest { m | MDE } else { m & !MDE };
        self.v()
            .set_sys("hv_vcpu_set_sys_reg(loop clock)", sr::MDSCR_EL1, m);
    }

    /// The MDE bit the loop clock adds to MDSCR_EL1 while armed (0 when it was set before).
    pub(crate) fn lc_mde(&self) -> u64 {
        match &self.lc {
            Some(l) if l.armed && !l.guest_mde => MDE,
            _ => 0,
        }
    }

    /// Whether `pc` is one of the loop clock's addresses while it is armed (the spin observer
    /// then does not look).
    pub(crate) fn lc_at(&self, pc: u64) -> bool {
        self.lc.as_ref().is_some_and(|l| {
            l.armed && (l.active.contains(&pc) || l.hook.is_some_and(|h| h.0 == pc))
        })
    }

    /// The addresses of `loop=` in the breakpoint pairs: all of them when they fit, else those
    /// that the current page tables map as code of user mode, the first [`ACTIVE`] in their
    /// order: a function of the guest's state, chosen when the breakpoints go in, at every exit
    /// from EL0, at every stop at the kernel's vector for exceptions from EL0 (a system call
    /// or a page fault), and (Milestone 517, tentative number) at the context switch's call, so
    /// each process counts the arrivals at its own loops.
    pub(crate) fn lc_choose(&mut self) {
        let Some(lc) = self.lc.as_ref() else { return };
        if lc.c.at.len() <= ACTIVE {
            // they all fit: every process counts them
            let all = lc.c.at.clone();
            if let Some(lc) = self.lc.as_mut() {
                lc.active = all;
            }
            return;
        }
        // an instruction abort from EL0 at the vector: the page the kernel maps next is the
        // process's code too
        let pending = (self.rd(HV_REG_CPSR) & 0xf != 0
            && self.sc.as_ref().is_some_and(|s| {
                s.vec
                    .is_some_and(|v| v.0 == self.rd(HV_REG_PC) || v.1 == self.rd(HV_REG_PC))
            })
            && (self.v().sys(sr::ESR_EL1, 0) >> 26) & 0x3f == 0x20)
            .then(|| self.v().sys(sr::FAR_EL1, 0) >> 12);
        let want: Vec<u64> =
            lc.c.at
                .iter()
                .copied()
                .filter(|&a| pending == Some(a >> 12) || self.user_code(a))
                .take(ACTIVE)
                .collect();
        if let Some(lc) = self.lc.as_mut() {
            lc.active = want;
        }
    }

    /// Milestone 517 (tentative number): whether the EL0 page tables (TTBR0_EL1, 4 KiB granule)
    /// map `va` as code that EL0 may run: valid at every level, `UXNTable` clear on the tables
    /// and `UXN` clear on the page.
    pub(crate) fn user_code(&self, va: u64) -> bool {
        let v = self.v();
        if va >> 63 != 0 || v.sys(sr::SCTLR_EL1, 0) & 1 == 0 {
            return false;
        }
        let tcr = v.sys(sr::TCR_EL1, 0);
        let bits = 64 - (tcr & 63) as i32;
        if (tcr >> 7) & 1 != 0 || va >> bits != 0 {
            // EPD0: no walks of TTBR0; or the address is past its range
            return false;
        }
        let first = 4 - (bits - 12 + 8) / 9;
        let ram = self.ram.bytes();
        let rd8 = |pa: u64| -> Option<u64> {
            if pa < RAM_BASE || pa + 8 > RAM_BASE + self.ram_size {
                return None;
            }
            let o = (pa - RAM_BASE) as usize;
            Some(u64::from_le_bytes(ram[o..o + 8].try_into().ok()?))
        };
        let mut level = first;
        let mut table = v.sys(sr::TTBR0_EL1, 0) & 0x0000_ffff_ffff_fffe;
        loop {
            let shift = 12 + 9 * (3 - level);
            let m = if level == first {
                (1u64 << (bits - shift)).wrapping_sub(1)
            } else {
                511
            };
            let idx = (va >> shift) & m;
            let Some(d) = rd8((table & 0x0000_ffff_ffff_f000).wrapping_add(idx * 8)) else {
                return false;
            };
            if d & 1 == 0 {
                return false;
            }
            if level == 3 || d & 2 == 0 {
                // a page, or a block: UXN
                return d & (1 << 54) == 0;
            }
            if d & (1 << 60) != 0 {
                // UXNTable
                return false;
            }
            table = d & 0x0000_ffff_ffff_f000;
            level += 1;
        }
    }

    /// At an exit: the addresses again; the pairs change only when they do.
    pub(crate) fn lc_rearm(&mut self) {
        let Some(lc) = self.lc.as_ref() else { return };
        if !lc.armed || lc.stepping.is_some() {
            return;
        }
        let before = lc.active.clone();
        self.lc_choose();
        let now = self
            .lc
            .as_ref()
            .map(|l| l.active.clone())
            .unwrap_or_default();
        if now == before {
            return;
        }
        for i in 0..ACTIVE {
            match now.get(i) {
                Some(a) => {
                    self.v()
                        .set_sys("hv_vcpu_set_sys_reg(loop clock)", bvr(i), *a);
                    self.v()
                        .set_sys("hv_vcpu_set_sys_reg(loop clock)", bcr(i), BCR_EL0);
                }
                None => self
                    .v()
                    .set_sys("hv_vcpu_set_sys_reg(loop clock)", bcr(i), 0),
            }
        }
    }

    /// The arrivals counted so far (None: no loop clock).
    pub(crate) fn lc_counted(&self) -> Option<u64> {
        self.lc.as_ref().map(|l| l.c.counted)
    }

    /// A breakpoint stop at `pc` (EC 0x30): Some(event) when it is the loop clock's. Not an
    /// event: the vCPU steps over the instruction ([`Vmm::lc_step_done`] ends the step). An
    /// event: it stays before the instruction.
    pub(crate) fn lc_stop(&mut self, pc: u64) -> Option<bool> {
        let lc = self
            .lc
            .as_mut()
            .filter(|l| l.armed && l.active.contains(&pc))?;
        if lc.c.hit() {
            lc.c.events += 1;
            // the stop again when the vCPU goes on is the next stretch's first arrival
            lc.c.n = 0;
            return Some(true);
        }
        let i = lc.active.iter().position(|&a| a == pc)?;
        lc.stepping = Some(pc);
        let m = self.v().sys(sr::MDSCR_EL1, 0);
        self.v()
            .set_sys("hv_vcpu_set_sys_reg(loop clock)", bcr(i), 0);
        self.v()
            .set_sys("hv_vcpu_set_sys_reg(loop clock)", sr::MDSCR_EL1, m | SS);
        self.wr(HV_REG_CPSR, self.rd(HV_REG_CPSR) | PSTATE_SS);
        Some(false)
    }

    /// Whether a software step (EC 0x32, 0x33) is the loop clock's step over an instruction; ends
    /// it if so: the breakpoint goes in again.
    pub(crate) fn lc_step_done(&mut self) -> bool {
        if self.lc.as_ref().is_none_or(|l| l.stepping.is_none()) {
            return false;
        }
        self.lc_settle();
        true
    }

    /// The step over an instruction ends (a step's stop, a real exit, a kick or the run's
    /// stop): its breakpoint goes in again, and the step bits go out.
    pub(crate) fn lc_settle(&mut self) {
        let Some(pc) = self.lc.as_mut().and_then(|l| l.stepping.take()) else {
            return;
        };
        if let Some(i) = self
            .lc
            .as_ref()
            .and_then(|l| l.active.iter().position(|&a| a == pc))
        {
            self.v()
                .set_sys("hv_vcpu_set_sys_reg(loop clock)", bcr(i), BCR_EL0);
        }
        if self.m.stepping == 0 {
            let m = self.v().sys(sr::MDSCR_EL1, 0);
            self.v()
                .set_sys("hv_vcpu_set_sys_reg(loop clock)", sr::MDSCR_EL1, m & !SS);
            self.wr(HV_REG_CPSR, self.rd(HV_REG_CPSR) & !PSTATE_SS);
        }
    }

    /// Milestone 517 (tentative number): the loop search's step at a loop `at` that a SPIN found
    /// ([`crate::vmm::VmOpts::loop_search`]). The loop clock gets the address and counts there
    /// from this point on; the SPIN's timer starts again, and the run goes on. False: no search
    /// (off, or the function contracts hold the breakpoints), or the address is in the loop clock
    /// already or there is no room: the SPIN ends the run.
    pub(crate) fn loop_add(&mut self, at: u64) -> bool {
        if !self.loop_search || self.ct.is_some() {
            return false;
        }
        match self.lc.as_mut() {
            Some(lc) => {
                if !lc.c.add(at) {
                    return false;
                }
            }
            None => {
                let (k, st) = self.lc_kst;
                self.lc = Some(LoopClock::new(&[at], k, st));
            }
        }
        self.loops_found.push(at);
        // the pairs again (and the context switch's, when the addresses no longer fit)
        if let Some(lc) = self.lc.as_mut() {
            lc.stepping = None;
        }
        self.lc_arm();
        if self.sc.is_none() {
            // the choice at the kernel's vector too, as when loop= was there from the start: a
            // process that `exec` replaced spins before any exit or context switch
            self.sc = Some(crate::syscalls::SysClock::new(u64::MAX, 1));
            self.sc_by_search = true;
            self.sc_find();
        }
        self.spin_restart();
        true
    }

    /// Milestone 517 (tentative number): a new run from a snapshot (a worker's run from S1, a
    /// RESUME) counts at the conversation's own `loop=` only: the addresses that the loop search
    /// added in an earlier run of the conversation go out. The breakpoints are in the vCPU only
    /// while the guest runs, so nothing else changes.
    pub fn loop_restart(&mut self) {
        self.loops_found.clear();
        if std::mem::take(&mut self.sc_by_search) {
            self.sc = None;
        }
        let start = self.lc_start.clone();
        if self.lc.as_ref().is_none_or(|l| {
            l.c.at == {
                let mut s = start.clone();
                s.sort_unstable();
                s.dedup();
                s
            }
        }) {
            return;
        }
        if start.is_empty() {
            self.lc = None;
        } else {
            let (k, st) = self.lc_kst;
            self.lc = Some(LoopClock::new(&start, k, st));
        }
    }

    /// Where the engine ends a run as a SPIN: the address of the loop of user code that the vCPU
    /// runs ([`canonical`]), or None (the vCPU is at EL1, or makes an exit). The software steps
    /// change the guest; the run ends here, and it is not reported.
    pub(crate) fn loop_find(&mut self) -> Option<u64> {
        use crate::hv;
        const STEPS: usize = FIND_STEPS;
        if self.rd(HV_REG_CPSR) & 0xf != 0 || self.ct.is_some() {
            return None;
        }
        let t0 = std::time::Instant::now();
        let m0 = self.v().sys(sr::MDSCR_EL1, 0);
        self.v().trap_debug_exceptions(true);
        let mut steps: Vec<(u64, u64)> = Vec::with_capacity(4096);
        let mut exited = false;
        while steps.len() < STEPS && t0.elapsed().as_secs_f64() < 10.0 {
            let pc = self.rd(HV_REG_PC);
            if self.rd(HV_REG_CPSR) & 0xf == 0 {
                let sp = self.v().sys(sr::SP_EL0, 0);
                steps.push((pc, sp));
                if steps.len().is_multiple_of(8192) && enough(&steps) {
                    break;
                }
            }
            self.v().set_sys(
                "hv_vcpu_set_sys_reg(loop clock)",
                sr::MDSCR_EL1,
                m0 | SS | (1 << 13),
            );
            self.wr(HV_REG_CPSR, self.rd(HV_REG_CPSR) | PSTATE_SS);
            // Milestone 576 (tentative number): a first write since the sync point is no exit:
            // the step goes on
            let e = loop {
                self.v().run();
                let e = self.v().exit();
                if !self.wp_fault(&e) {
                    break e;
                }
            };
            if e.reason == hv::HV_EXIT_REASON_CANCELED {
                continue;
            }
            let ec = (e.syndrome >> 26) & 0x3f;
            if e.reason == hv::HV_EXIT_REASON_EXCEPTION && (ec == 0x32 || ec == 0x33) {
                continue;
            }
            // a real exit: the stretch ends by itself, so it was no loop that waits
            exited = true;
            break;
        }
        self.v()
            .set_sys("hv_vcpu_set_sys_reg(loop clock)", sr::MDSCR_EL1, m0);
        self.wr(HV_REG_CPSR, self.rd(HV_REG_CPSR) & !PSTATE_SS);
        self.sp.trap_dbg_applied = -1; // the run loop sets the trap again as it needs it
        if exited {
            return None;
        }
        canonical(&steps, &|_| true)
    }
}
