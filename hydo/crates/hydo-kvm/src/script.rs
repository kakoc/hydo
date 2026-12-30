//! A scripted vCPU for the tests: a tiny guest program of port I/O, MMIO, MSR, HLT and interrupt
//! operations, interpreted with KVM's exit contract ([`crate::cpu`]), so the engine's run loop,
//! devices, interrupt rule, snapshots, fingerprints and lock-step protocol run on any machine.
//! Its instruction pointer is `rip - ENTRY` (the boot recipe's entry), its accumulator is `rax`,
//! and an interrupt pushes the return point into `r15` (handlers do not nest: IF is cleared).
//!
//! With several vCPUs ([`Hypervisor::fresh_n`]) vCPU 0 runs the program and vCPU i the i-th
//! program of [`Script::aps`]. An AP starts where the engine's STARTUP puts it: its instruction 0
//! is at the real-mode CS base (`vector << 12`) with RIP 0.

use crate::abi::kvm_regs;
use crate::cpu::{Cpu, CpuState, Exit, Hypervisor, Reply};
use std::collections::HashMap;
use std::sync::Arc;

/// The boot recipe's entry (`boot::regs().rip`): the program's instruction 0.
pub const ENTRY: u64 = 0x100200;

/// One operation of a scripted guest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// OUT of an immediate (size 1, 2 or 4)
    Out(u16, u8, u32),
    /// OUT of the accumulator's low dword
    OutAcc(u16),
    /// IN into the accumulator
    In(u16, u8),
    /// `rep insl` of two dwords into the accumulator (the hydo clock)
    InPair(u16),
    /// a string of bytes written to the UART one OUT at a time
    Print(Vec<u8>),
    Hlt,
    Sti,
    Cli,
    /// return from an interrupt handler: back to the interrupted instruction, IF set
    Iret,
    Jmp(usize),
    /// jump when the accumulator is below the value
    JmpIfBelow(u64, usize),
    /// add to the counter register (rbx)
    Inc,
    /// jump when the counter is below the value
    JmpIfCountBelow(u64, usize),
    /// add one to r12, which nothing reads (Milestone 514, tentative number): a loop that changes
    /// its state in every pass, which the spin observer cannot prove
    Bump,
    RdMsr(u32),
    WrMsr(u32, u64),
    MmioRead(u64, u8),
    MmioWrite(u64, u8, u64),
    /// a triple fault
    Shutdown,
    /// a read of the clock as the guest kernel of the epoch 12 makes it (Milestone 564,
    /// tentative number): from the clock page at this guest-physical address when the engine
    /// filled it and its room allows, else `rep insl` of the clock port ([`crate::vmm`], "The
    /// clock page")
    PvClock(u64),
    /// a system call's count in the clock page at this address: the system-call clock's event
    /// (an OUT) at its k-th; nothing without the page
    PvSyscall(u64),
    /// the accumulator in 16 hexadecimal digits and a newline, written to the UART one OUT at a
    /// time (interrupts must be off: the text is not kept across one)
    PrintAcc,
    /// a string written to the console as the guest kernel of the epoch 12 writes it when the
    /// engine offers the console's strings (Milestone 569, tentative number): copied to the
    /// console area of the clock page at this address, then one OUT of its length to
    /// [`crate::layout::PORT_CONS`] ([`crate::vmm`], "The console's strings")
    PvPrint(u64, Vec<u8>),
    /// the accumulator's count of typed bytes in the receive area of the clock page at this
    /// address (an IN of [`crate::layout::PORT_CONS`] before it) written back to the console as
    /// one string; nothing when the count is 0
    PvEchoRx(u64),
}

/// A program and its interrupt handlers (vector -> instruction).
#[derive(Clone, Debug, Default)]
pub struct Program {
    pub ops: Vec<Op>,
    pub handlers: HashMap<u8, usize>,
}

/// The scripted machine maker: every fresh VM runs the same programs.
pub struct Script {
    pub program: Arc<Program>,
    /// the programs of vCPUs 1, 2, ... (a machine with more vCPUs than programs runs the last
    /// one on the rest)
    pub aps: Vec<Arc<Program>>,
    /// The vCPUs change their state in a load, as a host's KVM can (Milestone 227): DR6 reads
    /// back one more than the value loaded, so the state read back after a load is not the state
    /// loaded. The guest programs never read DR6, and the fingerprint hashes it. Off: a load
    /// keeps every part, as before.
    pub load_quirk: bool,
    /// A host's DR6 (Milestone 252): Some(v) starts every vCPU with DR6 `v` and has it say that
    /// DR6's host bits come from the host ([`Cpu::host_dr6_bits`]), as KVM's vCPU does. None:
    /// DR6 0 and no host bits, as before.
    pub host_dr6: Option<u64>,
    /// A host CPU's FPU form (Milestone 457, tentative number): its MXCSR_MASK
    /// ([`crate::portable::MASK_AMD`] or [`crate::portable::MASK_INTEL`]). Some: every fresh VM's
    /// RAM gets an FXSAVE image as that CPU writes it at [`HOST_FXSAVE_AT`] and the mask alone at
    /// [`HOST_MASK_AT`], as the guest kernel's saved FPU state and `mxcsr_feature_mask` hold it;
    /// on Intel the vCPUs' FIP is set and their null DS keeps Intel's hidden parts. None: as
    /// before.
    pub host_fpu: Option<u32>,
    /// A v3 host's XSAVE form (Milestone 460, tentative number): the XSTATE_BV its core writes
    /// for the guest's state, which says whether it tracks x87 and SSE as initial. Some, with
    /// [`Script::host_fpu`]: every vCPU is a v3 vCPU (XCR0 7) whose XSAVE image has that header,
    /// and every fresh VM's RAM gets an XSAVE image with it at [`HOST_XSAVE_AT`]. None: as before.
    pub host_xinuse: Option<u8>,
    /// A stale FXSAVE image (Milestone 538, tentative number): true, with [`Script::host_fpu`],
    /// writes at [`HOST_STALE_AT`] what is left of an FXSAVE image after a later write covered its
    /// MXCSR and MXCSR_MASK: the x87 control word `0x037f`, on Intel its FIP, and a pointer in
    /// bytes 24 to 31. False: as before.
    pub host_stale: bool,
    /// The guest kernel's system-call entry (Milestone 498, tentative number): Some(v) starts
    /// every vCPU with `LSTAR` at `v` among its KVM-owned MSRs, as a booted kernel has it, so
    /// the system-call clock ([`crate::syscalls`]) arms its breakpoint there. None: no MSRs, as
    /// before.
    pub lstar: Option<u64>,
    /// Trap-flag single steps (Milestone 514, tentative number): true makes
    /// [`Cpu::can_single_step`] say yes, and [`Cpu::single_step`] stops after every operation,
    /// so the loop clock's search for a loop's address runs. False: no single steps, as before.
    pub steps: bool,
}

/// Where [`Script::host_xinuse`] writes its XSAVE image: its legacy area at the end of one page
/// and its header at the start of the next.
pub const HOST_XSAVE_AT: usize = 0x30_1000 - 512;

/// Where [`Script::host_fpu`] writes its FXSAVE image (16-byte aligned).
pub const HOST_FXSAVE_AT: usize = 0x10_0000;
/// Where [`Script::host_stale`] writes its stale FXSAVE image (16-byte aligned).
pub const HOST_STALE_AT: usize = 0x28_0000;
/// Where [`Script::host_fpu`] writes the mask alone.
pub const HOST_MASK_AT: usize = 0x20_0000;
/// The FIP an Intel host's FXSAVE stores ([`Script::host_fpu`]; AMD stores 0).
pub const HOST_INTEL_FIP: u64 = 0x61_7fb2;

impl Script {
    /// One vCPU running `program`.
    pub fn new(program: Program) -> Script {
        Script {
            program: Arc::new(program),
            aps: Vec::new(),
            load_quirk: false,
            host_dr6: None,
            host_fpu: None,
            host_xinuse: None,
            host_stale: false,
            lstar: None,
            steps: false,
        }
    }
}

/// The guest's RAM as the scripted vCPU reads and writes it (the clock page).
#[derive(Clone, Copy)]
struct GuestRam(*mut u8, usize);

// SAFETY: the engine's RAM outlives its vCPUs, and only the vCPU's thread runs it
unsafe impl Send for GuestRam {}

impl GuestRam {
    fn get(&self, at: u64) -> Option<u64> {
        let a = at as usize;
        if self.0.is_null() || a + 8 > self.1 {
            return None;
        }
        let mut b = [0u8; 8];
        // SAFETY: inside the RAM of `self.1` bytes, checked above
        unsafe { std::ptr::copy_nonoverlapping(self.0.add(a), b.as_mut_ptr(), 8) };
        Some(u64::from_le_bytes(b))
    }
    fn put_bytes(&self, at: u64, b: &[u8]) {
        let a = at as usize;
        if self.0.is_null() || a + b.len() > self.1 {
            return;
        }
        // SAFETY: inside the RAM of `self.1` bytes, checked above
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), self.0.add(a), b.len()) };
    }
    fn put(&self, at: u64, v: u64) {
        let a = at as usize;
        if self.0.is_null() || a + 8 > self.1 {
            return;
        }
        // SAFETY: inside the RAM of `self.1` bytes, checked above
        unsafe { std::ptr::copy_nonoverlapping(v.to_le_bytes().as_ptr(), self.0.add(a), 8) };
    }
}

#[allow(clippy::too_many_arguments)]
fn cpu_of(
    p: Arc<Program>,
    ram: GuestRam,
    quirk: bool,
    host_dr6: Option<u64>,
    host_fpu: Option<u32>,
    host_xinuse: Option<u8>,
    lstar: Option<u64>,
    steps: bool,
) -> Box<dyn Cpu> {
    let mut s = CpuState::default();
    if let Some(v) = lstar {
        s.msrs = vec![(crate::msr::IA32_LSTAR, v)];
    }
    if let Some(bv) = host_xinuse {
        s.xcr0 = 7;
        s.xsave = vec![0u32; 1024];
        s.xsave[crate::cpu::XSTATE_BV_WORD] = bv as u32;
    }
    if let Some(v) = host_dr6 {
        s.debugregs.dr6 = v;
    }
    if let Some(mask) = host_fpu {
        s.sregs.ds.unusable = 1;
        if mask == crate::portable::MASK_INTEL {
            s.fpu.last_ip = HOST_INTEL_FIP;
            s.sregs.ds.limit = 0xffff_ffff;
            s.sregs.ds.db = 1;
            s.sregs.ds.g = 1;
        }
    }
    Box::new(ScriptCpu {
        p,
        ram,
        quirk,
        host_dr6: host_dr6.is_some(),
        s,
        pending: None,
        window: false,
        print_at: 0,
        acc_text: Vec::new(),
        wait: Wait::None,
        stepping: None,
        ready: false,
        ifl: false,
        ct_bps: Vec::new(),
        ct_skip: None,
        steps,
        tf: false,
    })
}

impl Script {
    /// [`Script::host_fpu`]: the host CPU's FXSAVE image and mask in RAM.
    ///
    /// # Safety
    /// `ram` must be valid for writes of `len` bytes.
    unsafe fn write_host_fpu(&self, ram: *mut u8, len: usize) {
        let Some(mask) = self.host_fpu else {
            return;
        };
        if ram.is_null() || len < HOST_MASK_AT + 4 {
            return;
        }
        // SAFETY: the caller's RAM, `len` bytes, checked above
        let r = unsafe { std::slice::from_raw_parts_mut(ram, len) };
        let img = &mut r[HOST_FXSAVE_AT..HOST_FXSAVE_AT + 512];
        img.fill(0);
        img[0..2].copy_from_slice(&0x037fu16.to_le_bytes());
        if mask == crate::portable::MASK_INTEL {
            img[8..16].copy_from_slice(&HOST_INTEL_FIP.to_le_bytes());
        }
        img[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
        img[28..32].copy_from_slice(&mask.to_le_bytes());
        r[HOST_MASK_AT..HOST_MASK_AT + 4].copy_from_slice(&mask.to_le_bytes());
        if self.host_stale && len >= HOST_STALE_AT + 32 {
            let st = &mut r[HOST_STALE_AT..HOST_STALE_AT + 32];
            st.fill(0);
            st[0..2].copy_from_slice(&0x037fu16.to_le_bytes());
            if mask == crate::portable::MASK_INTEL {
                st[8..12].copy_from_slice(&(HOST_INTEL_FIP as u32).to_le_bytes());
            }
            st[24..32].copy_from_slice(&0x7f47_5198_3e4cu64.to_le_bytes());
        }
        if let Some(bv) = self.host_xinuse {
            if len >= HOST_XSAVE_AT + 832 {
                let legacy: [u8; 512] = r[HOST_FXSAVE_AT..HOST_FXSAVE_AT + 512].try_into().unwrap();
                let x = &mut r[HOST_XSAVE_AT..HOST_XSAVE_AT + 832];
                x.fill(0);
                x[..512].copy_from_slice(&legacy);
                x[crate::portable::HEADER] = bv;
            }
        }
    }
}

impl Hypervisor for Script {
    unsafe fn fresh_n(
        &mut self,
        ram: *mut u8,
        len: usize,
        n: usize,
    ) -> Result<Vec<Box<dyn Cpu>>, String> {
        // SAFETY: the caller's RAM of `len` bytes
        unsafe { self.write_host_fpu(ram, len) };
        let mut v = vec![cpu_of(
            self.program.clone(),
            GuestRam(ram, len),
            self.load_quirk,
            self.host_dr6,
            self.host_fpu,
            self.host_xinuse,
            self.lstar,
            self.steps,
        )];
        for i in 1..n {
            let p = self.aps.get(i - 1).or(self.aps.last());
            let Some(p) = p else {
                return Err(format!("hydo-kvm: the script has no program for vCPU {i}"));
            };
            v.push(cpu_of(
                p.clone(),
                GuestRam(ram, len),
                self.load_quirk,
                self.host_dr6,
                self.host_fpu,
                self.host_xinuse,
                self.lstar,
                self.steps,
            ));
        }
        Ok(v)
    }
    unsafe fn fresh(&mut self, ram: *mut u8, len: usize) -> Result<Box<dyn Cpu>, String> {
        // SAFETY: the caller's RAM of `len` bytes
        unsafe { self.write_host_fpu(ram, len) };
        Ok(cpu_of(
            self.program.clone(),
            GuestRam(ram, len),
            self.load_quirk,
            self.host_dr6,
            self.host_fpu,
            self.host_xinuse,
            self.lstar,
            self.steps,
        ))
    }
    fn describe(&self) -> String {
        "hydo-kvm: a scripted vCPU".into()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Wait {
    None,
    /// an IN waiting for its answer (bytes, then completion)
    In(Option<Vec<u8>>),
    /// an exit that only needs completion (OUT, MMIO write, WRMSR)
    Done,
    /// an RDMSR or MMIO read waiting for its value
    Value(Option<u64>),
}

pub struct ScriptCpu {
    p: Arc<Program>,
    /// guest RAM (the clock page's operations)
    ram: GuestRam,
    /// [`Script::load_quirk`]
    quirk: bool,
    /// [`Script::host_dr6`] is set
    host_dr6: bool,
    s: CpuState,
    pending: Option<u8>,
    window: bool,
    /// the next byte of a Print operation
    print_at: usize,
    /// the text of a PrintAcc operation
    acc_text: Vec<u8>,
    wait: Wait,
    /// the addresses a step runs to ([`Cpu::step_to`]): at least one operation, then the first
    /// arrival at one of them
    stepping: Option<Vec<u64>>,
    /// what `kvm_run` says since the last exit (`ready_for_interrupt_injection`, `if_flag`): set
    /// only when a run or a completion returns, as KVM does, so a fresh vCPU says 0 until its
    /// first run, whatever state was loaded into it
    ready: bool,
    ifl: bool,
    /// the function contracts' breakpoints ([`Cpu::set_contract_bps`]), and the one a resume
    /// lets run once
    ct_bps: Vec<u64>,
    ct_skip: Option<u64>,
    /// [`Script::steps`], and whether the steps are on
    steps: bool,
    tf: bool,
}

impl ScriptCpu {
    /// Whether an interrupt injected now is taken before the next instruction.
    fn can_take(&self) -> bool {
        self.if_on() && self.pending.is_none() && self.wait == Wait::None
    }

    /// KVM's `post_kvm_run_save`: the flags of the state the vCPU returned in.
    fn post_run(&mut self) {
        self.ready = self.can_take();
        self.ifl = self.if_on();
    }

    /// Run until an exit (the body of [`Cpu::run`]).
    fn exec(&mut self) -> Exit {
        self.finish();
        if let Some(v) = self.pending.take() {
            // the injected interrupt is taken before the next instruction; one taken between
            // two bytes of a Print keeps that Print's place in r13 (a forced preemption point
            // can make the timer due there)
            self.s.regs.r15 = self.s.regs.rip;
            self.s.regs.r13 = self.print_at as u64;
            self.print_at = 0;
            self.set_if(false);
            match self.p.handlers.get(&v) {
                Some(h) => self.set_pc(*h),
                None => return Exit::Fail(format!("no handler for vector {v:#x}")),
            }
        }
        for done in 0..100_000 {
            if self.tf && done > 0 {
                return Exit::Debug;
            }
            if let Some(at) = &self.stepping {
                if done > 0 && at.contains(&self.s.regs.rip) {
                    return Exit::Debug;
                }
            }
            if self.window && self.if_on() {
                self.window = false;
                return Exit::IrqWindow;
            }
            // a function contract's breakpoint, as KVM's debug registers stop there (not while
            // the observer steps); the resume lets its instruction run once
            if self.stepping.is_none() && self.ct_bps.contains(&self.s.regs.rip) {
                if self.ct_skip.take() != Some(self.s.regs.rip) {
                    return Exit::Contract(self.s.regs.rip);
                }
            } else {
                self.ct_skip = None;
            }
            let pc = self.pc();
            let Some(op) = self.p.ops.get(pc).cloned() else {
                return Exit::Fail(format!("the program ran off its end at {pc}"));
            };
            match op {
                Op::Out(port, size, v) => {
                    self.wait = Wait::Done;
                    return Exit::Io {
                        port,
                        size,
                        out: true,
                        count: 1,
                        data: v.to_le_bytes()[..size as usize].to_vec(),
                    };
                }
                Op::OutAcc(port) => {
                    self.wait = Wait::Done;
                    return Exit::Io {
                        port,
                        size: 4,
                        out: true,
                        count: 1,
                        data: (self.s.regs.rax as u32).to_le_bytes().to_vec(),
                    };
                }
                Op::In(port, size) => {
                    self.wait = Wait::In(None);
                    return Exit::Io {
                        port,
                        size,
                        out: false,
                        count: 1,
                        data: Vec::new(),
                    };
                }
                Op::InPair(port) => {
                    self.wait = Wait::In(None);
                    return Exit::Io {
                        port,
                        size: 4,
                        out: false,
                        count: 2,
                        data: Vec::new(),
                    };
                }
                Op::Print(s) => {
                    self.wait = Wait::Done;
                    return Exit::Io {
                        port: crate::uart::BASE,
                        size: 1,
                        out: true,
                        count: 1,
                        data: vec![s[self.print_at]],
                    };
                }
                Op::Hlt => {
                    self.set_pc(pc + 1);
                    return Exit::Hlt;
                }
                Op::Sti => {
                    self.set_if(true);
                    self.set_pc(pc + 1);
                }
                Op::Cli => {
                    self.set_if(false);
                    self.set_pc(pc + 1);
                }
                Op::Iret => {
                    self.s.regs.rip = self.s.regs.r15;
                    self.print_at = self.s.regs.r13 as usize;
                    self.s.regs.r13 = 0;
                    self.set_if(true);
                }
                Op::Jmp(t) => self.set_pc(t),
                Op::JmpIfBelow(v, t) => {
                    if self.s.regs.rax < v {
                        self.set_pc(t)
                    } else {
                        self.set_pc(pc + 1)
                    }
                }
                Op::Inc => {
                    self.s.regs.rbx += 1;
                    self.set_pc(pc + 1);
                }
                Op::Bump => {
                    self.s.regs.r12 = self.s.regs.r12.wrapping_add(1);
                    self.set_pc(pc + 1);
                }
                Op::JmpIfCountBelow(v, t) => {
                    if self.s.regs.rbx < v {
                        self.set_pc(t)
                    } else {
                        self.set_pc(pc + 1)
                    }
                }
                Op::RdMsr(index) => {
                    self.wait = Wait::Value(None);
                    return Exit::RdMsr { index };
                }
                Op::WrMsr(index, value) => {
                    self.wait = Wait::Done;
                    return Exit::WrMsr { index, value };
                }
                Op::MmioRead(addr, len) => {
                    self.wait = Wait::Value(None);
                    return Exit::Mmio {
                        addr,
                        len,
                        write: false,
                        data: [0; 8],
                    };
                }
                Op::MmioWrite(addr, len, v) => {
                    self.wait = Wait::Done;
                    return Exit::Mmio {
                        addr,
                        len,
                        write: true,
                        data: v.to_le_bytes(),
                    };
                }
                Op::Shutdown => return Exit::Shutdown,
                Op::PvClock(at) => {
                    use crate::layout::{PV_NOW, PV_READS, PV_ROOM, PV_STEP, PV_SYS};
                    let r = self.ram;
                    let step = r.get(at + PV_STEP).unwrap_or(0);
                    let n = r.get(at + PV_READS).unwrap_or(0) + 1;
                    if step != 0 && n <= r.get(at + PV_ROOM).unwrap_or(0) {
                        r.put(at + PV_READS, n);
                        r.put(at + PV_SYS, 0);
                        self.s.regs.rax = r.get(at + PV_NOW).unwrap_or(0) + n * step;
                        self.set_pc(pc + 1);
                        continue;
                    }
                    self.wait = Wait::In(None);
                    return Exit::Io {
                        port: crate::layout::PORT_CLOCK,
                        size: 4,
                        out: false,
                        count: 2,
                        data: Vec::new(),
                    };
                }
                Op::PrintAcc => {
                    if self.print_at == 0 {
                        self.acc_text = format!("{:016x}\n", self.s.regs.rax).into_bytes();
                    }
                    self.wait = Wait::Done;
                    return Exit::Io {
                        port: crate::uart::BASE,
                        size: 1,
                        out: true,
                        count: 1,
                        data: vec![self.acc_text[self.print_at]],
                    };
                }
                Op::PvPrint(at, s) => {
                    self.ram.put_bytes(at + crate::layout::PV_CONS, &s);
                    self.wait = Wait::Done;
                    return Exit::Io {
                        port: crate::layout::PORT_CONS,
                        size: 4,
                        out: true,
                        count: 1,
                        data: (s.len() as u32).to_le_bytes().to_vec(),
                    };
                }
                Op::PvEchoRx(at) => {
                    use crate::layout::{PV_CONS, PV_RX, PV_RX_LEN};
                    let n = self.s.regs.rax.min(PV_RX_LEN);
                    if n == 0 {
                        self.set_pc(pc + 1);
                        continue;
                    }
                    for i in 0..n {
                        let b = self.ram.get(at + PV_RX + i).unwrap_or(0) as u8;
                        self.ram.put_bytes(at + PV_CONS + i, &[b]);
                    }
                    self.wait = Wait::Done;
                    return Exit::Io {
                        port: crate::layout::PORT_CONS,
                        size: 4,
                        out: true,
                        count: 1,
                        data: (n as u32).to_le_bytes().to_vec(),
                    };
                }
                Op::PvSyscall(at) => {
                    use crate::layout::{PV_STEP, PV_SYS, PV_SYS_K};
                    let r = self.ram;
                    if r.get(at + PV_STEP).unwrap_or(0) != 0 {
                        let n = r.get(at + PV_SYS).unwrap_or(0) + 1;
                        r.put(at + PV_SYS, n);
                        if n >= r.get(at + PV_SYS_K).unwrap_or(u64::MAX) {
                            self.wait = Wait::Done;
                            return Exit::Io {
                                port: crate::layout::PORT_SYSCLOCK,
                                size: 4,
                                out: true,
                                count: 1,
                                data: 0u32.to_le_bytes().to_vec(),
                            };
                        }
                    }
                    self.set_pc(pc + 1);
                }
            }
        }
        // the watchdog's kick of a program that loops without an exit
        Exit::Kick
    }

    /// Where instruction 0 is: the boot recipe's entry, or for an AP started in real mode its
    /// CS base.
    fn origin(&self) -> u64 {
        match self.s.sregs.cs.base {
            0 => ENTRY,
            b => b,
        }
    }
    fn pc(&self) -> usize {
        self.s
            .regs
            .rip
            .wrapping_add(self.s.sregs.cs.base)
            .wrapping_sub(self.origin()) as usize
    }
    fn set_pc(&mut self, pc: usize) {
        self.s.regs.rip = (self.origin() + pc as u64).wrapping_sub(self.s.sregs.cs.base);
    }
    fn if_on(&self) -> bool {
        self.s.regs.rflags & (1 << 9) != 0
    }
    fn set_if(&mut self, on: bool) {
        if on {
            self.s.regs.rflags |= 1 << 9;
        } else {
            self.s.regs.rflags &= !(1 << 9);
        }
    }
    /// Finish the instruction an exit stopped at.
    fn finish(&mut self) {
        let pc = self.pc();
        match std::mem::replace(&mut self.wait, Wait::None) {
            Wait::None => return,
            Wait::In(b) => {
                let b = b.unwrap_or_default();
                let mut v = [0u8; 8];
                let n = b.len().min(8);
                v[..n].copy_from_slice(&b[..n]);
                self.s.regs.rax = u64::from_le_bytes(v);
            }
            Wait::Value(v) => self.s.regs.rax = v.unwrap_or(0),
            Wait::Done => {}
        }
        if let Some(Op::Print(s)) = self.p.ops.get(pc) {
            self.print_at += 1;
            if self.print_at < s.len() {
                return;
            }
        }
        if let Some(Op::PrintAcc) = self.p.ops.get(pc) {
            self.print_at += 1;
            if self.print_at < self.acc_text.len() {
                return;
            }
        }
        self.print_at = 0;
        self.set_pc(pc + 1);
    }
}

impl Cpu for ScriptCpu {
    fn run(&mut self) -> Exit {
        let e = self.exec();
        self.post_run();
        e
    }

    fn reply(&mut self, r: Reply) {
        self.wait = match (std::mem::replace(&mut self.wait, Wait::None), r) {
            (Wait::In(_), Reply::Io(b)) => Wait::In(Some(b)),
            (Wait::Value(_), Reply::Mmio(d)) => Wait::Value(Some(u64::from_le_bytes(d))),
            (Wait::Value(_), Reply::Msr { value, fault }) => {
                Wait::Value(Some(if fault { u64::MAX } else { value }))
            }
            // a WRMSR's answer: whether it faulted (KVM's `msr.error`); a scripted write goes on
            (Wait::Done, Reply::Msr { .. }) => Wait::Done,
            (w, r) => panic!("a reply {r:?} while waiting for {w:?}"),
        };
    }

    fn complete(&mut self) -> Option<Exit> {
        self.finish();
        self.post_run();
        None
    }

    fn interruptible(&self) -> bool {
        self.ready
    }

    fn if_flag(&self) -> bool {
        self.ifl
    }

    fn inject(&mut self, vector: u8) {
        assert!(self.can_take(), "an injection the vCPU cannot take");
        self.pending = Some(vector);
    }

    fn request_window(&mut self, on: bool) {
        self.window = on;
    }

    fn run_flags(&self) -> [u8; 3] {
        [self.ready as u8, self.ifl as u8, self.window as u8]
    }

    fn set_run_flags(&mut self, f: [u8; 3]) {
        self.ready = f[0] != 0;
        self.ifl = f[1] != 0;
        self.window = f[2] != 0;
    }
    fn save(&self) -> CpuState {
        let mut s = self.s.clone();
        if let Some(v) = self.pending {
            s.events.interrupt.injected = 1;
            s.events.interrupt.nr = v;
        }
        s.regs.r14 = self.print_at as u64;
        s
    }

    fn load(&mut self, s: &CpuState) {
        self.s = s.clone();
        self.pending = (s.events.interrupt.injected != 0).then_some(s.events.interrupt.nr);
        self.s.events.interrupt.injected = 0;
        self.print_at = s.regs.r14 as usize;
        self.wait = Wait::None;
        if self.quirk {
            self.s.debugregs.dr6 = s.debugregs.dr6.wrapping_add(1);
        }
    }

    fn host_dr6_bits(&self) -> u64 {
        if self.host_dr6 {
            crate::cpu::DR6_HOST_BITS
        } else {
            0
        }
    }

    fn rip(&self) -> u64 {
        self.s.regs.rip
    }

    fn regs(&self) -> kvm_regs {
        self.s.regs
    }

    fn cr3(&self) -> u64 {
        0
    }

    fn step_to(&mut self, step: Option<&crate::spin::Step>) {
        self.tf = false;
        self.stepping = step.map(|s| s.addrs().to_vec());
    }

    fn can_single_step(&self) -> bool {
        self.steps
    }

    fn single_step(&mut self, on: bool) {
        self.tf = on && self.steps;
        self.stepping = None;
    }

    fn set_contract_bps(&mut self, addrs: &[u64]) {
        self.ct_bps = addrs.to_vec();
    }

    fn contract_resume(&mut self, pc: u64) {
        self.ct_skip = Some(pc);
    }

    /// The scripted counterparts of [`crate::spin::decode`]: jumps, compares and register
    /// arithmetic, with their data flow (the counter `Inc` feeds only itself; a jump on the
    /// accumulator or on the counter is a conditional branch on that register).
    fn next_step(&self, _ram: &[u8], _cr3: u64) -> Option<(crate::spin::Step, crate::spin::Flow)> {
        use crate::spin::Flow;
        // rax is register 0 and rbx register 3 in the flow's numbering
        let flow = match self.p.ops.get(self.pc())? {
            Op::Jmp(_) => Flow::default(),
            Op::JmpIfBelow(..) => Flow {
                reads: 1,
                control: true,
                ..Flow::default()
            },
            Op::JmpIfCountBelow(..) => Flow {
                reads: 1 << 3,
                control: true,
                ..Flow::default()
            },
            Op::Inc => Flow {
                reads: 1 << 3,
                writes: 1 << 3,
                ..Flow::default()
            },
            _ => return None,
        };
        // where the operation can end: the next operation, and a jump's target
        // (an AP's instructions are at its CS base: Milestone 464 observes APs too)
        let pc = self.pc();
        let at = |p: usize| (self.origin() + p as u64).wrapping_sub(self.s.sregs.cs.base);
        let step = match self.p.ops[pc] {
            Op::Jmp(t) => crate::spin::Step {
                at: [at(t), 0],
                n: 1,
            },
            Op::JmpIfBelow(_, t) | Op::JmpIfCountBelow(_, t) if t != pc + 1 => crate::spin::Step {
                at: [at(pc + 1), at(t)],
                n: 2,
            },
            _ => crate::spin::Step {
                at: [at(pc + 1), 0],
                n: 1,
            },
        };
        Some((step, flow))
    }

    fn kicker(&self) -> Box<dyn Fn() + Send + Sync> {
        Box::new(|| {})
    }
}

/// A synthetic bzImage the boot recipe accepts (the scripted vCPU never reads it).
pub fn bzimage() -> Vec<u8> {
    let mut b = vec![0u8; 0x4000];
    b[0x1f1] = 4;
    b[0x1fe] = 0x55;
    b[0x1ff] = 0xaa;
    b[0x202..0x206].copy_from_slice(b"HdrS");
    b[0x206..0x208].copy_from_slice(&0x020fu16.to_le_bytes());
    b[0x236..0x238].copy_from_slice(&1u16.to_le_bytes());
    b
}

/// The general registers a scripted program starts with (for tests that compare states).
pub fn start_regs() -> kvm_regs {
    crate::boot::regs()
}
