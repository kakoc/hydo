//! The system-call clock on the Mac engine (Milestone 507, tentative number): a guest thread that
//! loops through system calls without a VM exit moves the guest's clock, so the guest's timer
//! interrupt comes and its kernel can preempt the thread. The KVM engine's clock of Milestone 498
//! ([`hydo_engine_proto::syscall_clock`]) with an arm64 breakpoint.
//!
//! # Why
//!
//! The engine's clock moves only at VM exits. `SVC` enters the guest kernel without one, and a
//! call that neither blocks nor reads the counter returns without one too. Erlang's auxiliary
//! thread `erts_aux_1` loops through such calls while the scheduler threads wait for the vCPU,
//! so three RabbitMQ nodes ended as a SPIN on the Mac engine (Milestone 492).
//!
//! # The rule
//!
//! - A hardware breakpoint (the pair [`SLOT`], matched at EL1) at the guest kernel's vector for
//!   synchronous exceptions from EL0 (`VBAR_EL1` + 0x400). Every `SVC`, every page fault and
//!   every other synchronous exception from user mode stops there. Hypervisor.framework sends
//!   the stop to the engine, which is no exit of the guest. The vector's instructions run with
//!   the guest's debug exceptions masked (`PSTATE.D`), but the stop goes to EL2, a higher level,
//!   so it comes anyway.
//! - A stop whose `ESR_EL1` says `SVC` from AArch64 (EC 0x15) is a system call and counts.
//! - The engine goes on over the vector's first instruction by doing it: Linux's EL0 vectors
//!   start with a branch (`b .Lskip_tramp_vectors_cleanup`), so the engine sets the PC to its
//!   target. No single step is needed, and a stop costs one trip to the engine. A kernel whose
//!   vector starts otherwise gets no clock (the engine says so).
//! - The count starts at 0 at every VM exit. In a stretch without an exit, the `k`-th call is a
//!   clock event: an exit that moves the clock by `steps` steps. The vCPU stays at the vector
//!   then, and the stop when it goes on is the first call of the next stretch, as on KVM.
//! - The count is 0 at every exit, where every snapshot and every checkpoint is taken, so it is
//!   in no snapshot and no fingerprint. The breakpoint is in the vCPU only while the guest runs
//!   ([`Vmm::sc_arm`], [`Vmm::sc_disarm`]), and `MDSCR_EL1.MDE`, which it needs, is left out of
//!   every save of the vCPU, as the function contracts' is ([`Vmm::dbg_mde`]).
//!
//! # The call of `el0_svc` (Milestone 572, tentative number, the fingerprint epoch 12)
//!
//! The vector takes every synchronous exception from user mode, and most of the stops there were
//! no system calls: in an exploration of the Redis example 1,022,000 of 1,864,000 were page
//! faults and other exceptions. Each stop is a trip to the engine. From the epoch 12 the
//! breakpoint is at the kernel's call of `el0_svc` in `el0t_64_sync_handler` instead (both from
//! the kernel's `System.map`, the call read from guest RAM), which only a system call reaches.
//! The engine does the call itself (`x30` and the PC), as at the vector's branch, so a stop is
//! still one trip. The count and the events are the same rule; an event leaves the vCPU at the
//! call, a few instructions of the kernel's entry later than at the vector, with interrupts
//! still masked. The loop clock chooses its addresses at every entry from user mode, so with
//! the loop clock (`loop=`, the loop search) the breakpoint stays at the vector.
//! `HYDO_HVM_SVC_CALL=0` keeps the vector at every epoch.
//!
//! # Where the count must not miss a call
//!
//! - The spin observer does not look at a kick that came at the vector: its own breakpoint
//!   would take the stop.
//! - A loop whose passes make a system call is not resolved by the spin observer: its calls move
//!   the clock, and a resolution after as many passes as the kick's host time allowed would
//!   count another number of them ([`Vmm::sc_counted`]).
//! - The function contracts use the same breakpoint pairs: the engine turns the clock off with
//!   them.

use crate::hv::{sr, HV_REG_PC};
use crate::vmm::Vmm;

/// The breakpoint pair of the clock (pair 0 is the spin observer's; the function contracts use
/// 1 to 5 and turn the clock off).
pub const SLOT: u16 = 1;
/// DBGBCR: enabled, every byte of the word, EL1 only (PMC 0b01).
const BCR_EL1: u64 = (0xf << 5) | (1 << 1) | 1;
/// MDSCR_EL1.MDE: breakpoints on.
const MDE: u64 = 1 << 15;
/// ESR's exception class of `SVC` from AArch64.
const EC_SVC64: u64 = 0x15;

fn bvr() -> u16 {
    sr::DBGBVR0_EL1 + 8 * SLOT
}
fn bcr() -> u16 {
    sr::DBGBCR0_EL1 + 8 * SLOT
}

/// The instructions of the kernel's handler that the engine reads for its call of `el0_svc`
/// (Milestone 572, tentative number): the call is in its first 96 in the kernels of 0.16.0.
const SVC_SCAN: usize = 1024;

/// Milestone 572 (tentative number): the guest kernel's `el0t_64_sync_handler` and `el0_svc` from
/// `<kernel>.System.map` beside it, or None.
pub fn svc_call_symbols(kernel: &std::path::Path) -> Option<(u64, u64)> {
    let mut p = kernel.as_os_str().to_owned();
    p.push(".System.map");
    let map = std::fs::read_to_string(std::path::PathBuf::from(p)).ok()?;
    svc_call_in_map(&map)
}

/// [`svc_call_symbols`] of a `System.map`'s text.
pub fn svc_call_in_map(map: &str) -> Option<(u64, u64)> {
    let find = |name: &str| {
        map.lines().find_map(|l| {
            let mut w = l.split_whitespace();
            let (a, t, n) = (w.next()?, w.next()?, w.next()?);
            (n == name && (t == "T" || t == "t"))
                .then(|| u64::from_str_radix(a, 16).ok())
                .flatten()
        })
    };
    Some((find("el0t_64_sync_handler")?, find("el0_svc")?))
}

/// The vector's first instruction, when it is an unconditional branch: its target.
pub fn branch_target(at: u64, insn: u32) -> Option<u64> {
    if insn & 0xfc00_0000 != 0x1400_0000 {
        return None;
    }
    let imm = ((insn & 0x03ff_ffff) << 6) as i32 >> 6; // sign-extended imm26
    Some(at.wrapping_add((imm as i64 * 4) as u64))
}

/// The clock's state. Only the vector outlives an exit; the count is 0 at every exit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SysClock {
    /// system calls per clock event
    pub k: u64,
    /// steps of the clock per event
    pub steps: u64,
    /// the vector for synchronous exceptions from EL0 and its branch's target, once the kernel
    /// has set `VBAR_EL1`
    pub vec: Option<(u64, u64)>,
    /// the kernel's vector does not start with a branch: no clock
    pub off: bool,
    /// Milestone 572 (tentative number): the kernel's `el0t_64_sync_handler` and `el0_svc` (its
    /// `System.map`): the breakpoint goes at the handler's call of `el0_svc` (None: at the vector)
    pub svc: Option<(u64, u64)>,
    /// the breakpoint's instruction is a `BL`: the engine sets `x30` when it does the branch
    pub link: bool,
    /// system calls since the last exit
    pub n: u64,
    /// the breakpoint is in the vCPU (while the guest runs)
    pub armed: bool,
    /// whether the guest's own MDSCR_EL1 had MDE set when the breakpoint went in
    pub guest_mde: bool,
    /// stops at the breakpoint (statistics)
    pub hits: u64,
    /// system calls counted: the spin observer compares it before and after its passes
    pub counted: u64,
    /// clock events (statistics)
    pub events: u64,
}

impl SysClock {
    pub fn new(k: u64, steps: u64) -> SysClock {
        SysClock {
            k: k.max(1),
            steps: steps.max(1),
            vec: None,
            off: false,
            svc: None,
            link: false,
            n: 0,
            armed: false,
            guest_mde: false,
            hits: 0,
            counted: 0,
            events: 0,
        }
    }

    /// A stop at the vector with the syndrome `esr`: whether it is the clock event.
    pub fn hit(&mut self, esr: u64) -> bool {
        self.hits += 1;
        if (esr >> 26) & 0x3f != EC_SVC64 {
            return false;
        }
        self.counted += 1;
        self.n += 1;
        self.n >= self.k
    }
}

impl Vmm {
    /// The kernel's vector, once it has set `VBAR_EL1` (at a loop top of the run loop, so at a
    /// point the guest decides).
    pub(crate) fn sc_find(&mut self) {
        if !self.sc.as_ref().is_some_and(|s| s.vec.is_none() && !s.off) {
            return;
        }
        let vbar = self.v().sys(sr::VBAR_EL1, 0);
        // the kernel image's base of a 39-bit or (from the fingerprint epoch 10, Milestone 519,
        // tentative number) a 48-bit kernel; below both, the kernel has not set its vector yet
        let at = vbar.wrapping_add(0x400);
        let Some(o) = crate::layout::kimage_offset(at) else {
            return;
        };
        let o = o as usize;
        let b = self.ram.bytes();
        let insn = b
            .get(o..o + 4)
            .map(|w| u32::from_le_bytes(w.try_into().unwrap()));
        let target = insn.and_then(|i| branch_target(at, i));
        let (k, st) = self.sc.as_ref().map_or((0, 0), |s| (s.k, s.steps));
        match target {
            Some(t) => {
                // Milestone 572 (tentative number): the handler's call of el0_svc, where only a
                // system call goes
                let call = self.sc.as_ref().and_then(|s| s.svc).and_then(|(h, svc)| {
                    let o = crate::layout::kimage_offset(h)? as usize;
                    let insns: Vec<u32> = (0..SVC_SCAN)
                        .map_while(|i| {
                            b.get(o + 4 * i..o + 4 * i + 4)
                                .map(|w| u32::from_le_bytes(w.try_into().unwrap()))
                        })
                        .collect();
                    hydo_engine_proto::loop_clock::switch_call(&insns, h, svc)
                        .map(|(at, link)| (at, svc, link))
                });
                let want = self.sc.as_ref().is_some_and(|s| s.svc.is_some());
                let line = match call {
                    Some((c, svc, link)) => {
                        if let Some(sc) = self.sc.as_mut() {
                            sc.vec = Some((c, svc));
                            sc.link = link;
                        }
                        format!("the call of el0_svc at 0x{c:x}")
                    }
                    None => {
                        if let Some(sc) = self.sc.as_mut() {
                            sc.vec = Some((at, t));
                            sc.link = false;
                        }
                        if want {
                            format!("vector 0x{at:x}: no call of el0_svc in the kernel's handler")
                        } else {
                            format!("vector 0x{at:x}")
                        }
                    }
                };
                self.say(&format!(
                    "hvm: the system-call clock: every {k}th system call without an exit moves the clock by {st} steps ({line})"
                ));
                self.sc_arm();
            }
            None => {
                if let Some(sc) = self.sc.as_mut() {
                    sc.off = true;
                }
                self.say(&format!(
                    "hvm: the system-call clock is off: the kernel's vector at 0x{at:x} does not start with a branch ({insn:x?})"
                ));
            }
        }
    }

    /// Put the breakpoint into the vCPU before the guest runs; a new stretch counts from 0.
    pub(crate) fn sc_arm(&mut self) {
        let Some((at, _)) = self.sc.as_ref().and_then(|s| s.vec) else {
            return;
        };
        // Milestone 574 (tentative number): the guest counts its system calls in the clock page
        if self.pv_serves() {
            return;
        }
        let m = self.v().sys(sr::MDSCR_EL1, 0);
        let had = self.sc.as_ref().is_some_and(|s| s.armed);
        if let Some(sc) = self.sc.as_mut() {
            if !had {
                // the guest's own bit, unless an earlier arm set it
                sc.guest_mde = m & MDE != 0;
            }
            sc.armed = true;
            sc.n = 0;
        }
        self.v()
            .set_sys("hv_vcpu_set_sys_reg(syscall clock)", bvr(), at);
        self.v()
            .set_sys("hv_vcpu_set_sys_reg(syscall clock)", bcr(), BCR_EL1);
        self.v()
            .set_sys("hv_vcpu_set_sys_reg(syscall clock)", sr::MDSCR_EL1, m | MDE);
    }

    /// Take the breakpoint out (at every stop of the run loop), so the guest's own state is what
    /// the host's commands, the snapshots and the fingerprints see.
    pub(crate) fn sc_disarm(&mut self) {
        if !self.sc.as_ref().is_some_and(|s| s.armed) {
            return;
        }
        let drop = self
            .sc
            .as_ref()
            .map_or(0, |s| if s.guest_mde { 0 } else { MDE });
        let m = self.v().sys(sr::MDSCR_EL1, 0);
        if let Some(sc) = self.sc.as_mut() {
            sc.armed = false;
        }
        self.v()
            .set_sys("hv_vcpu_set_sys_reg(syscall clock)", bcr(), 0);
        // the MDE of the contracts stays when they are armed (they turn the clock off anyway)
        let keep = self.dbg_mde();
        self.v().set_sys(
            "hv_vcpu_set_sys_reg(syscall clock)",
            sr::MDSCR_EL1,
            (m & !drop) | keep,
        );
    }

    /// The MDE bit the clock adds to MDSCR_EL1 while armed (0 when the guest set it itself).
    pub(crate) fn sc_mde(&self) -> u64 {
        match &self.sc {
            Some(s) if s.armed && !s.guest_mde => MDE,
            _ => 0,
        }
    }

    /// Whether the vCPU stands at the clock's breakpoint (the spin observer then does not look).
    pub(crate) fn sc_at(&self, pc: u64) -> bool {
        self.sc
            .as_ref()
            .is_some_and(|s| s.armed && s.vec.is_some_and(|v| v.0 == pc))
    }

    /// The system calls counted so far (None: no clock).
    pub(crate) fn sc_counted(&self) -> Option<u64> {
        self.sc.as_ref().map(|s| s.counted)
    }

    /// A breakpoint stop at `pc` (EC 0x30): Some(event) when it is the clock's. Not an event: the
    /// vCPU goes on past the vector's branch. An event: it stays at the vector.
    pub(crate) fn sc_stop(&mut self, pc: u64) -> Option<bool> {
        let (at, target) = self.sc.as_ref().filter(|s| s.armed)?.vec?;
        if pc != at {
            return None;
        }
        let esr = self.v().sys(sr::ESR_EL1, 0);
        let sc = self.sc.as_mut()?;
        if sc.hit(esr) {
            sc.events += 1;
            // the stop again when the vCPU goes on is the next stretch's first call
            sc.n = 0;
            return Some(true);
        }
        if self.sc.as_ref().is_some_and(|s| s.link) {
            self.wr(crate::hv::HV_REG_X0 + 30, at + 4);
        }
        self.wr(HV_REG_PC, target);
        // the loop clock (Milestone 514, tentative number): a process that `exec` replaced
        // enters the kernel before it spins
        self.lc_rearm();
        Some(false)
    }

    /// The clock's line of a run's statistics.
    pub fn sc_stats(&self) -> Option<String> {
        self.sc.as_ref().map(|s| {
            format!(
                "system calls {} (stops {}, clock events {}, every {}th)",
                s.counted, s.hits, s.events, s.k
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milestone 572 (tentative number): the handler and `el0_svc` from a `System.map`, and the
    /// call between them found among the handler's instructions, as in 0.16.0's
    /// `Image-explore-io-sc` (the call is the handler's 70th instruction).
    #[test]
    fn the_call_of_el0_svc_is_found_from_the_symbols() {
        let map = "ffff800080406e50 t el0_da\n\
                   ffff800080406f90 t el0_svc\n\
                   ffff800080407b38 T el0t_64_sync_handler\n";
        let (h, svc) = svc_call_in_map(map).unwrap();
        assert_eq!((h, svc), (0xffff_8000_8040_7b38, 0xffff_8000_8040_6f90));
        assert_eq!(svc_call_in_map("ffff800080406f90 t el0_svc\n"), None);
        let at = 0xffff_8000_8040_7c4c_u64;
        let imm = ((svc.wrapping_sub(at) as i64 / 4) as u32) & 0x03ff_ffff;
        let mut insns = vec![0xd503_201f_u32; 96]; // nop
        insns[((at - h) / 4) as usize] = 0x9400_0000 | imm; // bl el0_svc
        assert_eq!(
            hydo_engine_proto::loop_clock::switch_call(&insns, h, svc),
            Some((at, true))
        );
    }

    #[test]
    fn the_kth_call_of_a_stretch_is_the_event() {
        let mut s = SysClock::new(3, 3);
        let svc = EC_SVC64 << 26;
        let abort = 0x24 << 26;
        assert!(!s.hit(svc));
        assert!(!s.hit(abort)); // a page fault from user mode is no call
        assert!(!s.hit(svc));
        assert!(s.hit(svc));
        assert_eq!((s.hits, s.counted), (4, 3));
    }

    #[test]
    fn the_vector_s_branch() {
        // Linux 6.6's `b .Lskip_tramp_vectors_cleanup` at vectors + 0x400 (0x14000003: 3 words on)
        let at = 0xffff_ffc0_8001_0c00;
        assert_eq!(branch_target(at, 0x1400_0003), Some(at + 12));
        // a branch back
        assert_eq!(branch_target(at, 0x17ff_ffff), Some(at - 4));
        // `msr tpidrro_el0, x30` (the BHB mitigation's vectors) is no branch
        assert_eq!(branch_target(at, 0xd51b_d07e), None);
        // `bl` is no plain branch
        assert_eq!(branch_target(at, 0x9400_0003), None);
    }
}
