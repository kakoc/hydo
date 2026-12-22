//! Every guest thread's stack at a stop, read without a change of the run (Milestone 383,
//! docs/design/inspect-stacks.md).
//!
//! An engine writes the stop's state to a file (`DUMP`: every vCPU's registers and the guest's
//! RAM). This module reads it on the host:
//!
//! - [`linux`]: the guest kernel's task list, through the symbols of the pinned kernel (its
//!   `System.map`) and the layouts of its own BTF, which the kernel keeps in its image;
//! - [`mem`]: guest memory through each process's page tables (x86_64 and arm64);
//! - [`user`]: each thread's user stack (Go's table of frame sizes, the call frame information,
//!   frame pointers), named with [`program`]'s symbols, lines and Go table;
//! - [`golang`]: a Go program's goroutines, from its runtime's structures;
//! - the locks: a thread in the futex system call waits on the address it passed, a goroutine
//!   parked on a semaphore on its `sudog`'s; each lock is named by the program's symbols, and
//!   another thread or goroutine whose stack keeps its address is its likely holder, so a cycle
//!   of waits shows.

pub mod btf;
pub mod files;
pub mod golang;
pub mod linux;
pub mod mem;
pub mod program;
pub mod resources;
pub mod user;

use hydo_results::{
    InspectStacks, StackCycle, StackFrame, StackGoroutine, StackHolder, StackLock, StackSyscall,
    StackThread, StackVcpu,
};
use mem::{Arch, Dump, Paged, Space};
use program::Program;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// What a read needs besides the dump.
pub struct Inputs<'a> {
    /// The guest kernel's `System.map`.
    pub kernel_map: &'a str,
    /// The guest kernel's structure layouts as raw BTF, for a kernel that keeps none in its
    /// image (the KVM engine's kernels: `<kernel>.btf`, made by hv/kvm/linux/kernel-symbols.nix).
    /// None: the kernel's own BTF, read from guest memory between `__start_BTF` and `__stop_BTF`.
    pub kernel_btf: Option<&'a [u8]>,
    /// The host's copy of a guest program, by its path in the guest.
    pub find_program: &'a dyn Fn(&str) -> Option<String>,
    /// Only this process.
    pub pid: Option<u64>,
    /// Kernel threads too.
    pub kernel_threads: bool,
    /// The most frames of one stack.
    pub max_frames: usize,
}

/// The system call numbers hydo names: x86_64's, or arm64's (the generic table).
fn syscall_name(arch: Arch, nr: u64) -> &'static str {
    if arch != Arch::X86_64 {
        return match nr {
            22 => "epoll_pwait",
            56 => "openat",
            63 => "read",
            64 => "write",
            72 => "pselect6",
            73 => "ppoll",
            98 => "futex",
            101 => "nanosleep",
            113 => "clock_gettime",
            115 => "clock_nanosleep",
            202 => "accept",
            207 => "recvfrom",
            242 => "accept4",
            260 => "wait4",
            441 => "epoll_pwait2",
            449 => "futex_waitv",
            _ => "",
        };
    }
    match nr {
        0 => "read",
        1 => "write",
        7 => "poll",
        23 => "select",
        35 => "nanosleep",
        43 => "accept",
        45 => "recvfrom",
        61 => "wait4",
        202 => "futex",
        232 => "epoll_wait",
        228 => "clock_gettime",
        230 => "clock_nanosleep",
        270 => "pselect6",
        271 => "ppoll",
        281 => "epoll_pwait",
        288 => "accept4",
        441 => "epoll_pwait2",
        449 => "futex_waitv",
        _ => "",
    }
}

fn hex(v: u64) -> String {
    format!("{v:#x}")
}

/// One waiter or holder candidate: a thread or a goroutine of a process, with its stack.
struct Actor {
    who: String,
    pid: u64,
    /// (pid, lock address) it waits on.
    waits: Option<u64>,
    /// The stack's words are read from `sp` up to `top`.
    sp: u64,
    top: u64,
    frames: Vec<(u64, String)>,
    /// Each frame's function, as link addresses `[lo, hi)`, and its words.
    funcs: Vec<(u64, u64, String)>,
    root: u64,
}

/// The functions of a stack's frames, innermost first.
fn funcs_of(prog: Option<&Program>, bias: u64, fr: &[user::UFrame]) -> Vec<(u64, u64, String)> {
    let Some(p) = prog else { return Vec::new() };
    fr.iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let pc = f.pc.wrapping_sub(bias).wrapping_sub(u64::from(i > 0));
            let (lo, hi) = p.range(pc)?;
            Some((lo, hi, describe(prog, bias, f.pc)))
        })
        .collect()
}

/// The guest kernel of a dump, opened: its address space, symbols, layouts and `init_task`.
pub struct Kernel<'d> {
    pub arch: Arch,
    pub k: linux::KSpace<'d>,
    pub syms: std::sync::Arc<linux::KSyms>,
    pub btf: std::sync::Arc<btf::Btf>,
    pub l: linux::Layout,
    pub init_task: u64,
}

/// Milestone 511 (tentative number): a guest kernel's `System.map` and its layouts file
/// (`<kernel>.btf`), parsed once for many stops: the Mac engine reads an account at each run's
/// verdict, and parsing them took most of a reading.
pub struct Parsed {
    pub syms: std::sync::Arc<linux::KSyms>,
    /// None: the kernel keeps its BTF in its image, read from each stop's RAM.
    pub btf: Option<std::sync::Arc<btf::Btf>>,
}

impl Parsed {
    pub fn new(kernel_map: &str, kernel_btf: Option<&[u8]>) -> Result<Parsed, String> {
        Ok(Parsed {
            syms: std::sync::Arc::new(linux::KSyms::parse(kernel_map)),
            btf: match kernel_btf {
                Some(b) => Some(std::sync::Arc::new(btf::Btf::parse(b)?)),
                None => None,
            },
        })
    }
}

/// The layouts a kernel's opening takes: a layouts file's bytes (None: the BTF in the kernel's
/// image), or layouts parsed before ([`Parsed`]).
enum BtfIn<'b> {
    Raw(Option<&'b [u8]>),
    Parsed(std::sync::Arc<btf::Btf>),
}

/// Open the guest kernel of `d` with its `System.map` and, for a kernel that keeps no BTF in its
/// image, its layouts as raw BTF; checked against the guest (`init_task`'s name and list).
pub fn kernel<'d>(
    d: &'d Dump<'_>,
    kernel_map: &str,
    kernel_btf: Option<&[u8]>,
) -> Result<Kernel<'d>, String> {
    kernel_with(
        d,
        std::sync::Arc::new(linux::KSyms::parse(kernel_map)),
        BtfIn::Raw(kernel_btf),
    )
}

/// [`kernel`] with its files parsed before.
pub fn kernel_parsed<'d>(d: &'d Dump<'_>, p: &Parsed) -> Result<Kernel<'d>, String> {
    let btf = match &p.btf {
        Some(b) => BtfIn::Parsed(b.clone()),
        None => BtfIn::Raw(None),
    };
    kernel_with(d, p.syms.clone(), btf)
}

fn kernel_with<'d>(
    d: &'d Dump<'_>,
    syms: std::sync::Arc<linux::KSyms>,
    kernel_btf: BtfIn<'_>,
) -> Result<Kernel<'d>, String> {
    let arch = match d.arch.as_str() {
        "x86_64" => Arch::X86_64,
        // the Mac engine: the kernel's translation is TCR_EL1's
        "arm64" => Arch::arm64_of_tcr(d.vcpus.first().map_or(0, |c| c.get("tcr_el1"))),
        a => {
            return Err(format!(
                "the stacks of an {a:?} guest are not built (docs/design/inspect-stacks.md)"
            ))
        }
    };
    let sym = |n: &str| {
        syms.get(n)
            .ok_or_else(|| format!("the kernel's System.map has no {n}"))
    };
    let mut k = linux::KSpace {
        m: d,
        arch,
        phys_base: 0,
        page_offset: 0,
        pgd: 0,
    };
    match arch {
        Arch::X86_64 => {
            // the kernel image's place: with nokaslr phys_base is 0; read it to be sure
            k.page_offset = 0xffff_8880_0000_0000;
            if let Some(v) = syms.get("phys_base").and_then(|a| k.u64(a)) {
                k.phys_base = v;
            }
            if let Some(v) = syms.get("page_offset_base").and_then(|a| k.u64(a)) {
                k.page_offset = v;
            }
            k.pgd = k
                .gpa(sym("init_top_pgt")?)
                .ok_or("the kernel's page table is not in guest RAM")?;
        }
        Arch::Arm64 { va_bits } => {
            // every task shares the kernel's tables (TTBR1_EL1, `swapper_pg_dir`); then the
            // linear map's start in RAM (`memstart_addr`) lets RAM be read without them
            k.pgd = d.vcpus.first().map_or(0, |c| c.get("ttbr1_el1"));
            if k.pgd == 0 {
                return Err("the dump has no TTBR1_EL1 of a vCPU".into());
            }
            if let Some(v) = syms.get("memstart_addr").and_then(|a| k.u64(a)) {
                k.phys_base = v;
                k.page_offset = linux::arm64_page_offset(va_bits);
            }
        }
    }
    let init_task = sym("init_task")?;
    let btf_bytes = match kernel_btf {
        BtfIn::Parsed(_) => Vec::new(),
        BtfIn::Raw(Some(b)) => b.to_vec(),
        BtfIn::Raw(None) => {
            let (Some(a), Some(b)) = (syms.get("__start_BTF"), syms.get("__stop_BTF")) else {
                return Err(
                    "the guest kernel keeps no BTF in its image (its System.map has no \
                     __start_BTF), and no layouts file was given: keep <kernel>.btf beside the \
                     kernel (hv/kvm/linux/kernel-symbols.nix, or SYMBOLS=1 of the Mac kernels' \
                     hv/hvm/explore scripts) or name it with --kernel-btf"
                        .into(),
                );
            };
            k.bytes(a, (b - a) as usize)
                .ok_or("the kernel's BTF is not in guest RAM")?
        }
    };
    let btf = match kernel_btf {
        BtfIn::Parsed(b) => b,
        BtfIn::Raw(_) => std::sync::Arc::new(btf::Btf::parse(&btf_bytes)?),
    };
    let l = linux::Layout::read(&btf, arch)?;
    let swapper = k.cstr(init_task + l.comm, 16).unwrap_or_default();
    if !swapper.starts_with("swapper") {
        return Err(format!(
            "the System.map does not fit the guest's kernel (init_task's name reads {swapper:?})"
        ));
    }
    // the layouts fit the kernel: init_task's list of tasks is a list (its next task's previous
    // task is init_task), which a layouts file of another kernel would not give
    if !linux::list_fits(&k, init_task + l.tasks) {
        return Err(
            "the kernel's layouts do not fit the guest's kernel (init_task.tasks is no list): \
             the BTF is another kernel's"
                .into(),
        );
    }
    Ok(Kernel {
        arch,
        k,
        syms,
        btf,
        l,
        init_task,
    })
}

/// Read the stacks of the stop in `dump`.
pub fn read(dump: &Path, inp: &Inputs) -> Result<InspectStacks, String> {
    let d = Dump::open(dump)?;
    let Kernel {
        arch,
        k,
        syms,
        btf,
        l,
        init_task,
    } = kernel(&d, inp.kernel_map, inp.kernel_btf)?;
    let kernel = syms
        .get("linux_banner")
        .and_then(|a| k.cstr(a, 200))
        .and_then(|b| b.split_whitespace().nth(2).map(str::to_string));
    let x86 = arch == Arch::X86_64;
    let orc = if x86 {
        linux::Orc::read(&k, &syms)
    } else {
        None
    };
    // the task each vCPU runs: per CPU (`__per_cpu_offset[i]` + `pcpu_hot`, arm64's
    // `__entry_task`), or in a kernel without SMP (the KVM engine's one-vCPU kernels) the one
    // `pcpu_hot` at its own address
    let mut running: HashMap<u64, usize> = HashMap::new();
    if let Some(cur) = syms
        .get("pcpu_hot")
        .or_else(|| syms.get("current_task"))
        .or_else(|| syms.get("__entry_task"))
    {
        let off = l.pcpu_current.unwrap_or(0);
        match syms.get("__per_cpu_offset") {
            Some(pco) => {
                for i in 0..d.vcpus.len() {
                    if let Some(t) = k.u64(pco + i as u64 * 8).and_then(|b| k.u64(b + cur + off)) {
                        running.insert(t, i);
                    }
                }
            }
            None if d.vcpus.len() == 1 => {
                if let Some(t) = k.u64(cur + off) {
                    running.insert(t, 0);
                }
            }
            None => {}
        }
    }
    let mut out = InspectStacks {
        engine: d.engine.clone(),
        arch: if x86 { "x86_64" } else { "arm64" }.into(),
        kernel,
        ..InspectStacks::default()
    };
    if x86 && orc.is_none() {
        out.notes.push(
            "the kernel has no ORC tables: its stacks are kernel addresses found on the stack"
                .into(),
        );
    }
    let mut programs: HashMap<String, Option<Program>> = HashMap::new();
    let mut exe: HashMap<u64, Option<String>> = HashMap::new();
    let mut actors: Vec<Actor> = Vec::new();
    // (pid, addr) -> kind
    let mut lock_kind: BTreeMap<(u64, u64), &'static str> = BTreeMap::new();
    let tasks = linux::tasks(&k, &l, init_task);
    let mut go_done: Vec<u64> = Vec::new();
    let mut bias_of_pid: HashMap<u64, u64> = HashMap::new();
    let mut services: HashMap<u64, Option<String>> = HashMap::new();
    for t in tasks {
        if (t.kthread || t.mm == 0) && !inp.kernel_threads {
            continue;
        }
        if inp.pid.is_some_and(|p| p != t.pid) {
            continue;
        }
        let path = exe
            .entry(t.mm)
            .or_insert_with(|| (t.mm != 0).then(|| linux::exe_path(&k, &l, t.mm)).flatten())
            .clone();
        let mut th = StackThread {
            pid: t.pid,
            tid: t.tid,
            comm: t.comm.clone(),
            program: path.clone(),
            state: linux::state_name(t.state).into(),
            ..StackThread::default()
        };
        let vcpu = running.get(&t.addr).copied();
        th.vcpu = vcpu.map(|v| v as u64);
        // Milestone 466: a running task that no vCPU runs waits on a run queue for a CPU (a
        // layouts file without `on_rq` leaves the queue unread)
        th.runnable = vcpu.is_none() && t.state == 0 && t.on_rq.is_none_or(|q| q != 0);
        let top = t.stack + linux::THREAD_SIZE;
        let regs_at = top - l.regs.size;
        let in_user = vcpu.is_some_and(|v| user_mode(arch, &d.vcpus[v]));
        // the kernel stack
        let kf = match (vcpu, &orc) {
            (Some(_), _) if in_user => Vec::new(),
            // arm64: the frame records, from the vCPU or from where `cpu_switch_to` left it
            (Some(v), _) if !x86 => {
                let c = &d.vcpus[v];
                linux::unwind_records(&k, &syms, c.get("pc"), c.get("x29"), "regs")
            }
            (None, _) if !x86 => linux::unwind_records(&k, &syms, t.ctx_pc, t.ctx_fp, "fp"),
            (Some(v), Some(o)) => {
                let c = &d.vcpus[v];
                o.unwind(&k, &l.regs, c.get("rip"), c.get("rsp"), c.get("rbp"), true)
            }
            (None, Some(o)) => {
                let fr = t.thread_sp;
                match (k.u64(fr + l.frame_ret), k.u64(fr + l.frame_bp)) {
                    (Some(ip), Some(bp)) => o.unwind(&k, &l.regs, ip, fr + l.frame_size, bp, false),
                    _ => Vec::new(),
                }
            }
            (_, None) => linux::scan(&k, &syms, t.thread_sp, top),
        };
        th.kernel = kf
            .iter()
            .map(|f| StackFrame {
                pc: hex(f.pc),
                function: syms.name(f.pc),
                how: f.how.into(),
                ..StackFrame::default()
            })
            .collect();
        if t.mm == 0 {
            out.threads.push(th);
            continue;
        }
        // the user registers: the vCPU's when the thread runs in user mode, else those the
        // kernel saved at the top of its stack
        let ureg = |n: &str| l.regs.get(&k, regs_at, n).unwrap_or(0);
        let (pc, sp, fp, lr) = match (in_user, x86) {
            (true, true) => {
                let c = &d.vcpus[vcpu.unwrap_or(0)];
                (c.get("rip"), c.get("rsp"), c.get("rbp"), 0)
            }
            // in EL0 the stack pointer is SP_EL0
            (true, false) => {
                let c = &d.vcpus[vcpu.unwrap_or(0)];
                (c.get("pc"), c.get("sp_el0"), c.get("x29"), c.get("x30"))
            }
            (false, true) => (ureg("ip"), ureg("sp"), ureg("bp"), 0),
            (false, false) => (ureg("pc"), ureg("sp"), ureg("x29"), ureg("x30")),
        };
        // the system call: its number and its first six arguments (arm64 keeps the first in
        // `orig_x0`, as `x0` takes the result)
        let mut futex_addr = 0;
        if !in_user {
            let (nr, args, futex) = if x86 {
                (
                    ureg("orig_ax"),
                    ["di", "si", "dx", "r10", "r8", "r9"].map(ureg),
                    202,
                )
            } else {
                let no = l
                    .regs
                    .off
                    .iter()
                    .find(|x| x.0 == "syscallno")
                    .and_then(|x| k.u32(regs_at + x.1))
                    .map_or(u64::MAX, |v| v as i32 as i64 as u64);
                (no, ["orig_x0", "x1", "x2", "x3", "x4", "x5"].map(ureg), 98)
            };
            if (nr as i64) >= 0 && nr < 1024 && t.state != 0 {
                th.syscall = Some(StackSyscall {
                    nr,
                    name: syscall_name(arch, nr).into(),
                    args: args.iter().map(|&a| hex(a)).collect(),
                });
                // FUTEX_WAIT, FUTEX_LOCK_PI, FUTEX_WAIT_BITSET, FUTEX_WAIT_REQUEUE_PI
                if nr == futex && matches!(args[1] & 0x7f, 0 | 6 | 9 | 11) {
                    th.waits_on = Some(hex(args[0]));
                    futex_addr = args[0];
                }
            }
        }
        let Some(pgd) = k.u64(t.mm + l.mm_pgd).and_then(|v| k.gpa(v)) else {
            th.notes.push("its page tables could not be read".into());
            out.threads.push(th);
            continue;
        };
        let space = Paged {
            m: &d,
            arch,
            root: pgd,
        };
        // the hydo service the process belongs to: `HYDO_SVC` of its environment
        th.service = services
            .entry(t.mm)
            .or_insert_with(|| service_of(&k, &btf, &space, t.mm))
            .clone();
        let prog: Option<&Program> = path.as_ref().and_then(|p| {
            programs
                .entry(p.clone())
                .or_insert_with(|| (inp.find_program)(p).and_then(|h| Program::load(&h).ok()))
                .as_ref()
        });
        let bias = prog.map(|p| bias_of(&k, &btf, t.mm, p)).unwrap_or(0);
        bias_of_pid.insert(t.pid, bias);
        let go_prog = prog.is_some_and(|p| p.go.is_some());
        if prog.is_none() {
            th.notes.push(match &path {
                Some(p) => format!("hydo has no copy of {p}: its frames are not named"),
                None => "its program is not known".into(),
            });
        }
        let uf = user::unwind(
            &space,
            prog,
            bias,
            arch,
            user::URegs { pc, sp, fp, lr },
            inp.max_frames,
        );
        th.user = uf
            .iter()
            .map(|f| frame(prog, bias, f.pc, f.how, false))
            .collect();
        // a Go program's threads park on the runtime's own futexes (an idle thread's note); its
        // locks are the goroutines'
        let waits = th
            .waits_on
            .as_ref()
            .map(|_| futex_addr)
            .filter(|_| !go_prog);
        if let Some(a) = waits {
            lock_kind.insert((t.pid, a), "futex");
        } else if go_prog && th.waits_on.take().is_some() {
            th.notes
                .push("the Go runtime's own wait of an idle thread: see the goroutines".into());
        }
        // the stack's words up to the outermost frame found (a stack above it can be another
        // thread's)
        let outer = uf.iter().map(|f| f.sp).max().unwrap_or(sp);
        actors.push(Actor {
            who: format!("tid {} ({})", t.tid, t.comm),
            pid: t.pid,
            waits,
            sp,
            top: if uf.len() > 1 {
                outer + 4096
            } else {
                sp + 65536
            },
            frames: uf
                .iter()
                .map(|f| (f.sp, describe(prog, bias, f.pc)))
                .collect(),
            funcs: funcs_of(prog, bias, &uf),
            root: pgd,
        });
        // the goroutines of a Go program, once per process
        if let Some(p) = prog.filter(|p| p.go.is_some()) {
            if !go_done.contains(&t.pid) {
                go_done.push(t.pid);
                match golang::Layout::read(p) {
                    None => out.notes.push(format!(
                        "pid {}: {} has no debug information, so its goroutines are not read",
                        t.pid,
                        path.clone().unwrap_or_default()
                    )),
                    Some(gl) => {
                        for g in golang::goroutines(&space, p, &gl, bias) {
                            let mut sg = StackGoroutine {
                                pid: t.pid,
                                goid: g.goid,
                                status: golang::status_name(g.status).into(),
                                wait: g.wait.clone(),
                                ..StackGoroutine::default()
                            };
                            let lock = match (&g.wait, g.sema) {
                                (Some(w), Some(e)) if golang::is_lock_wait(w) => {
                                    Some(e - sema_off(w))
                                }
                                _ => None,
                            };
                            if let Some(a) = lock {
                                sg.waits_on = Some(hex(a));
                                lock_kind.insert((t.pid, a), "go-mutex");
                            }
                            let gf = if g.status & !0x1000 == 2 {
                                Vec::new() // running: its thread's stack shows it
                            } else {
                                user::unwind(
                                    &space,
                                    Some(p),
                                    bias,
                                    arch,
                                    user::URegs {
                                        pc: g.pc,
                                        sp: g.sp,
                                        fp: g.bp,
                                        lr: g.lr,
                                    },
                                    inp.max_frames,
                                )
                            };
                            sg.frames = gf
                                .iter()
                                .map(|f| frame(Some(p), bias, f.pc, f.how, true))
                                .collect();
                            actors.push(Actor {
                                who: format!("goroutine {} (pid {})", g.goid, t.pid),
                                pid: t.pid,
                                waits: lock,
                                sp: g.sp,
                                top: g.stack_hi.max(g.sp),
                                frames: gf
                                    .iter()
                                    .map(|f| (f.sp, describe(Some(p), bias, f.pc)))
                                    .collect(),
                                funcs: funcs_of(Some(p), bias, &gf),
                                root: pgd,
                            });
                            out.goroutines.push(sg);
                        }
                    }
                }
            }
        }
        out.threads.push(th);
    }
    out.vcpus = vcpus_of(&d, &k, &l, &syms, &running, &out.threads);
    // the locks: their names, waiters and likely holders
    for (&(pid, addr), &kind) in &lock_kind {
        let prog = out
            .threads
            .iter()
            .find(|t| t.pid == pid)
            .and_then(|t| t.program.as_ref())
            .and_then(|p| programs.get(p))
            .and_then(Option::as_ref);
        let bias = bias_of_pid.get(&pid).copied().unwrap_or(0);
        let name = prog
            .and_then(|p| p.object(addr.wrapping_sub(bias)))
            .map(|(n, o)| if o == 0 { n } else { format!("{n}+{o:#x}") });
        let waiters: Vec<String> = actors
            .iter()
            .filter(|a| a.pid == pid && a.waits == Some(addr))
            .map(|a| a.who.clone())
            .collect();
        // the global variable the lock is in (link addresses)
        let obj = prog.and_then(|p| p.object_range(addr.wrapping_sub(bias)));
        let mut holders = Vec::new();
        // the functions the waiters are in: a function that a waiter runs too is no sign of a
        // holder (threads that wait in one function on a condition variable of an array, such
        // as Redis's background threads, all refer to the array)
        let waiting_in: Vec<(u64, u64)> = actors
            .iter()
            .filter(|a| a.pid == pid && a.waits == Some(addr))
            .flat_map(|a| a.funcs.iter().map(|(lo, hi, _)| (*lo, *hi)))
            .collect();
        // a waiter on another lock of the same variable (another element of an array of
        // condition variables) is no holder of this one: its stack keeps the variable's address
        // for its own wait
        let in_obj = |w: u64| obj.is_some_and(|(lo, hi)| (lo..hi).contains(&w.wrapping_sub(bias)));
        for a in actors
            .iter()
            .filter(|a| a.pid == pid && a.waits != Some(addr))
            .filter(|a| !a.waits.is_some_and(in_obj))
        {
            // a frame whose function refers to the lock's variable: it likely took the lock and
            // has not returned (the innermost such frame)
            if let (Some(p), Some((lo, hi))) = (prog, obj) {
                if let Some((_, _, f)) = a.funcs.iter().find(|(fl, fh, _)| {
                    !waiting_in.contains(&(*fl, *fh)) && p.refers(*fl, *fh, lo, hi)
                }) {
                    holders.push(StackHolder {
                        who: a.who.clone(),
                        frame: Some(f.clone()),
                        why: format!(
                            "its frame {f} refers to {} and has not returned",
                            name.clone().unwrap_or_else(|| hex(addr))
                        ),
                    });
                    continue;
                }
            }
            let space = Paged {
                m: &d,
                arch,
                root: a.root,
            };
            let base = obj.map(|(lo, _)| lo + bias).filter(|&b| b != addr);
            let slot = find_word(&space, a.sp, a.top, addr)
                .or_else(|| base.and_then(|b| find_word(&space, a.sp, a.top, b)));
            if let Some(slot) = slot {
                // the frame whose part of the stack holds the slot
                let fr = a
                    .frames
                    .iter()
                    .rev()
                    .find(|(sp, _)| *sp <= slot)
                    .map(|(_, f)| f.clone());
                holders.push(StackHolder {
                    who: a.who.clone(),
                    frame: fr,
                    why: format!("its stack keeps the lock's address (at {slot:#x})"),
                });
            }
        }
        out.locks.push(StackLock {
            addr: hex(addr),
            pid,
            kind: kind.into(),
            name,
            waiters,
            holders,
        });
    }
    out.cycles = cycles(&out.locks);
    Ok(out)
}

/// Whether a vCPU runs in user mode: x86_64's `cs` at ring 3, arm64's `cpsr` at EL0.
/// Milestone 466: what each vCPU of the dump runs: its task (read from the task itself, so an
/// idle task and a kernel thread that the reading leaves out are named too) and the innermost
/// named function, the program's from the thread's stack in user mode.
fn vcpus_of(
    d: &Dump<'_>,
    k: &linux::KSpace,
    l: &linux::Layout,
    syms: &linux::KSyms,
    running: &HashMap<u64, usize>,
    threads: &[StackThread],
) -> Vec<StackVcpu> {
    let mut by_vcpu: Vec<(usize, u64)> = running.iter().map(|(t, v)| (*v, *t)).collect();
    by_vcpu.sort_unstable();
    let x86 = k.arch == Arch::X86_64;
    let mut out = Vec::new();
    for (i, c) in d.vcpus.iter().enumerate() {
        let pc = c.get(if x86 { "rip" } else { "pc" });
        let task = by_vcpu.iter().find(|(v, _)| *v == i).map(|x| x.1);
        let (pid, tid, comm) = task
            .map(|t| {
                (
                    k.u32(t + l.tgid).unwrap_or(0) as u64,
                    k.u32(t + l.pid).unwrap_or(0) as u64,
                    k.cstr(t + l.comm, 16).unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        let user = user_mode(k.arch, c);
        let mode = if user {
            "user"
        } else if task.is_some() && tid == 0 {
            "idle"
        } else {
            "kernel"
        };
        let function = if user {
            threads
                .iter()
                .find(|t| t.tid == tid && t.vcpu == Some(i as u64))
                .and_then(|t| t.user.iter().find_map(|f| f.function.clone()))
        } else {
            syms.name(pc)
        };
        out.push(StackVcpu {
            vcpu: i as u64,
            pid,
            tid,
            comm,
            mode: mode.into(),
            pc: hex(pc),
            function,
        });
    }
    out
}

fn user_mode(arch: Arch, c: &mem::Vcpu) -> bool {
    match arch {
        Arch::X86_64 => c.get("cs") & 3 == 3,
        Arch::Arm64 { .. } => c.get("cpsr") & 0xf == 0,
    }
}

/// How far a wait's semaphore is from the lock's start (`sudog.elem` is the semaphore).
fn sema_off(reason: &str) -> u64 {
    match reason {
        "sync.RWMutex.Lock" => 8,
        "sync.RWMutex.RLock" => 12,
        _ => 4,
    }
}

/// A program counter as a frame.
fn frame(prog: Option<&Program>, bias: u64, pc: u64, how: &str, _go: bool) -> StackFrame {
    let p = prog
        .map(|p| p.place(pc.wrapping_sub(bias).wrapping_sub(u64::from(how != "regs"))))
        .unwrap_or_default();
    StackFrame {
        pc: hex(pc),
        function: p.function,
        file: p.file,
        line: p.line,
        how: how.into(),
    }
}

/// `function (file:line)` of a program counter.
fn describe(prog: Option<&Program>, bias: u64, pc: u64) -> String {
    let f = frame(prog, bias, pc, "", false);
    let name = f.function.unwrap_or_else(|| hex(pc));
    match (f.file, f.line) {
        (Some(file), Some(line)) => {
            let short = file.rsplit('/').next().unwrap_or(&file).to_string();
            format!("{name} ({short}:{line})")
        }
        _ => name,
    }
}

/// The load bias of a position-independent program: `mm->start_code`, where the kernel put its
/// first executable segment, less that segment's link address; 0 for a program at a fixed
/// address.
fn bias_of(k: &dyn Space, btf: &btf::Btf, mm: u64, p: &Program) -> u64 {
    if !p.pie {
        return 0;
    }
    let Some(o) = btf.off("mm_struct", "start_code") else {
        return 0;
    };
    match k.u64(mm + o) {
        Some(start) => start.wrapping_sub(p.first_vaddr),
        None => 0,
    }
}

/// The value of `HYDO_SVC` in a process's environment (`mm->env_start` to `env_end`, read
/// through its page tables): the service hydo started it for.
pub(crate) fn service_of(k: &dyn Space, btf: &btf::Btf, s: &dyn Space, mm: u64) -> Option<String> {
    let a = k.u64(mm + btf.off("mm_struct", "env_start")?)?;
    let b = k.u64(mm + btf.off("mm_struct", "env_end")?)?;
    if b <= a || b - a > 256 * 1024 {
        return None;
    }
    let env = s.bytes(a, (b - a) as usize)?;
    env.split(|&c| c == 0)
        .find_map(|v| v.strip_prefix(b"HYDO_SVC="))
        .map(|v| String::from_utf8_lossy(v).into_owned())
}

/// The first slot in `[from, to)` that holds `word`.
fn find_word(s: &dyn Space, from: u64, to: u64, word: u64) -> Option<u64> {
    let mut a = from & !7;
    while a < to {
        let page_end = (a | 0xfff) + 1;
        let n = ((page_end.min(to) - a) / 8) as usize;
        let b = s.bytes(a, n * 8)?;
        for (i, c) in b.chunks_exact(8).enumerate() {
            if u64::from_le_bytes(c.try_into().ok()?) == word {
                return Some(a + i as u64 * 8);
            }
        }
        a = page_end;
    }
    None
}

/// The cycles of waits: a waiter's lock is held by another waiter, and so on, back to it.
pub fn cycles(locks: &[StackLock]) -> Vec<StackCycle> {
    // who -> (its lock, that lock's holders)
    let mut edges: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for l in locks {
        let label = match &l.name {
            Some(n) => format!("{n} ({})", l.addr),
            None => l.addr.clone(),
        };
        for w in &l.waiters {
            edges.insert(
                w.clone(),
                (
                    label.clone(),
                    l.holders.iter().map(|h| h.who.clone()).collect(),
                ),
            );
        }
    }
    let mut out: Vec<StackCycle> = Vec::new();
    let mut seen_sets: Vec<Vec<String>> = Vec::new();
    for start in edges.keys() {
        let mut path = vec![start.clone()];
        let mut cur = start.clone();
        for _ in 0..16 {
            let Some((_, hs)) = edges.get(&cur) else {
                break;
            };
            let Some(next) = hs.iter().find(|h| edges.contains_key(*h)) else {
                break;
            };
            if next == start {
                let mut set = path.clone();
                set.sort();
                if !seen_sets.contains(&set) {
                    seen_sets.push(set);
                    let n = path.len();
                    let waits = (0..n)
                        .map(|i| {
                            format!(
                                "{} waits on {}, held by {}",
                                path[i],
                                edges[&path[i]].0,
                                path[(i + 1) % n]
                            )
                        })
                        .collect();
                    out.push(StackCycle { waits });
                }
                break;
            }
            if path.contains(next) {
                break;
            }
            path.push(next.clone());
            cur = next.clone();
        }
    }
    out
}

/// The image's root tree on the host: `<name>-root` beside `<name>-disk.img` or, on the Mac
/// engine, beside `<name>.cpio.gz` (hydo build keeps it).
pub fn root_of(image: &Path) -> Option<PathBuf> {
    let name = image.file_name()?.to_string_lossy().into_owned();
    let stem = name
        .strip_suffix("-disk.img")
        .or_else(|| name.strip_suffix(".cpio.gz"))?;
    let r = image.with_file_name(format!("{stem}-root"));
    r.is_dir().then_some(r)
}

/// The host's copy of the guest program at `guest`: a `--program GUEST=HOST` pair, the image's
/// root tree at that path, the same Nix store path on the host (Milestone 466), or a file of that
/// name in the tree (an image service's own root).
pub fn find_program(
    root: Option<&Path>,
    pairs: &[(String, String)],
    guest: &str,
) -> Option<String> {
    for (g, h) in pairs {
        let base = Path::new(guest)
            .file_name()
            .map(|b| b.to_string_lossy().into_owned());
        // the path itself, its last name, or its end: an image service's program is in the
        // service's own root (`/oci/<svc>/usr/bin/x` for `/usr/bin/x`)
        if g == guest
            || Some(g.as_str()) == base.as_deref()
            || (g.starts_with('/') && guest.ends_with(g.as_str()))
        {
            return Some(h.clone());
        }
    }
    // Milestone 466: a program in the Nix store has the same bytes at the same path on a host
    // with that path (the path names its bytes' build), when the image keeps no tree beside it
    if guest.starts_with("/nix/store/")
        && root.is_none_or(|r| !r.join(&guest[1..]).is_file())
        && Path::new(guest).is_file()
    {
        return Some(guest.to_string());
    }
    let root = root?;
    let direct = root.join(guest.trim_start_matches('/'));
    if direct.is_file() {
        return Some(direct.display().to_string());
    }
    let base = Path::new(guest).file_name()?.to_os_string();
    let mut stack = vec![root.to_path_buf()];
    let mut n = 0;
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            n += 1;
            if n > 200_000 {
                return None;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                stack.push(e.path());
            } else if ft.is_file() && e.file_name() == base {
                return Some(e.path().display().to_string());
            }
        }
    }
    None
}

/// Milestone 466: one sentence of what each vCPU ran and which threads waited for one, for the
/// diagnosis of a run that the engine ended. A thread in kernel mode names its system call (the
/// kernel's frame of `__x64_sys_<name>` or `__arm64_sys_<name>`) and its innermost named frame
/// of the program.
pub fn vcpu_summary(s: &InspectStacks) -> Option<String> {
    if s.vcpus.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = s
        .vcpus
        .iter()
        .map(|v| {
            if v.mode == "idle" {
                return format!("vCPU {} was idle", v.vcpu);
            }
            let at = v.function.clone().unwrap_or_else(|| v.pc.clone());
            let mut p = format!(
                "vCPU {} ran {} (pid {}, tid {}) in {} mode in {at}",
                v.vcpu, v.comm, v.pid, v.tid, v.mode
            );
            let th = s
                .threads
                .iter()
                .find(|t| t.tid == v.tid && t.vcpu == Some(v.vcpu));
            if let (Some(t), "kernel") = (th, v.mode.as_str()) {
                if let Some(c) = t
                    .kernel
                    .iter()
                    .find_map(|f| syscall_of_frame(f.function.as_deref()?))
                {
                    p.push_str(&format!(", in the system call {c}"));
                }
                if let Some(f) = t.user.iter().find_map(|f| f.function.clone()) {
                    p.push_str(&format!(", called from {f}"));
                }
            }
            p
        })
        .collect();
    let waiting: Vec<String> = s
        .threads
        .iter()
        .filter(|t| t.runnable)
        .map(|t| {
            let at = t
                .user
                .iter()
                .find_map(|f| f.function.clone())
                .map(|f| format!(" in {f}"))
                .unwrap_or_default();
            format!("{} (tid {}){at}", t.comm, t.tid)
        })
        .collect();
    if !waiting.is_empty() {
        parts.push(format!(
            "runnable and waiting for a vCPU: {}",
            waiting.join(", ")
        ));
    }
    Some(parts.join("; "))
}

/// The system call a kernel frame's function serves (`__x64_sys_times+0x9` -> `times`).
fn syscall_of_frame(f: &str) -> Option<String> {
    let name = f.split('+').next()?;
    let call = ["__x64_sys_", "__arm64_sys_", "__se_sys_", "__do_sys_"]
        .iter()
        .find_map(|p| name.strip_prefix(p))?;
    (!call.is_empty()).then(|| call.to_string())
}

/// The stacks as lines for people (`--text`).
pub fn text(s: &InspectStacks) -> String {
    let mut o = String::new();
    let fr = |f: &StackFrame| {
        let name = f.function.clone().unwrap_or_else(|| "?".into());
        match (&f.file, f.line) {
            (Some(file), Some(line)) => format!("      {name}  {file}:{line}  [{}]\n", f.how),
            _ => format!("      {name}  {}  [{}]\n", f.pc, f.how),
        }
    };
    o.push_str(&format!(
        "{} threads, {} goroutines, {} locks waited on ({} {} guest{})\n",
        s.threads.len(),
        s.goroutines.len(),
        s.locks.len(),
        s.engine,
        s.arch,
        s.kernel
            .as_ref()
            .map(|k| format!(", Linux {k}"))
            .unwrap_or_default()
    ));
    // Milestone 466: what each vCPU runs, and the threads that wait for one
    for v in &s.vcpus {
        let who = if v.mode == "idle" {
            "idle".to_string()
        } else {
            format!(
                "pid {} tid {} ({}) in {} mode",
                v.pid, v.tid, v.comm, v.mode
            )
        };
        o.push_str(&format!(
            "vCPU {}: {who} at {}\n",
            v.vcpu,
            v.function.clone().unwrap_or_else(|| v.pc.clone())
        ));
    }
    let waiting: Vec<String> = s
        .threads
        .iter()
        .filter(|t| t.runnable)
        .map(|t| format!("tid {} ({})", t.tid, t.comm))
        .collect();
    if !waiting.is_empty() {
        o.push_str(&format!(
            "runnable, waiting for a vCPU: {}\n",
            waiting.join(", ")
        ));
    }
    for c in &s.cycles {
        o.push_str("\nA cycle of waits (a deadlock):\n");
        for w in &c.waits {
            o.push_str(&format!("  {w}\n"));
        }
    }
    for l in &s.locks {
        o.push_str(&format!(
            "\nlock {} ({}, pid {}): waited on by {}\n",
            l.name.clone().unwrap_or_else(|| l.addr.clone()),
            l.kind,
            l.pid,
            l.waiters.join(", ")
        ));
        for h in &l.holders {
            o.push_str(&format!(
                "  likely held by {}{}: {}\n",
                h.who,
                h.frame
                    .as_ref()
                    .map(|f| format!(" in {f}"))
                    .unwrap_or_default(),
                h.why
            ));
        }
    }
    for t in &s.threads {
        o.push_str(&format!(
            "\npid {} tid {} ({}){} {}{}{}{}\n",
            t.pid,
            t.tid,
            t.comm,
            t.service
                .as_ref()
                .map(|s| format!(" of {s}"))
                .unwrap_or_default(),
            t.state,
            match (t.vcpu, t.runnable) {
                (Some(v), _) => format!(" on vCPU {v}"),
                (None, true) => ", waiting for a vCPU".into(),
                _ => String::new(),
            },
            t.syscall
                .as_ref()
                .map(|c| format!(
                    " in {}({})",
                    if c.name.is_empty() {
                        c.nr.to_string()
                    } else {
                        c.name.clone()
                    },
                    c.args
                        .iter()
                        .take(3)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
                .unwrap_or_default(),
            t.waits_on
                .as_ref()
                .map(|w| format!(", waits on {w}"))
                .unwrap_or_default()
        ));
        if let Some(p) = &t.program {
            o.push_str(&format!("    program {p}\n"));
        }
        if !t.kernel.is_empty() {
            o.push_str("    kernel:\n");
            for f in &t.kernel {
                o.push_str(&fr(f));
            }
        }
        if !t.user.is_empty() {
            o.push_str("    user:\n");
            for f in &t.user {
                o.push_str(&fr(f));
            }
        }
        for n in &t.notes {
            o.push_str(&format!("    ({n})\n"));
        }
    }
    for g in &s.goroutines {
        o.push_str(&format!(
            "\ngoroutine {} (pid {}) {}{}{}\n",
            g.goid,
            g.pid,
            g.status,
            g.wait
                .as_ref()
                .map(|w| format!(" [{w}]"))
                .unwrap_or_default(),
            g.waits_on
                .as_ref()
                .map(|w| format!(", waits on {w}"))
                .unwrap_or_default()
        ));
        for f in &g.frames {
            o.push_str(&fr(f));
        }
    }
    for n in &s.notes {
        o.push_str(&format!("\n({n})\n"));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock(addr: &str, name: &str, w: &str, h: &str) -> StackLock {
        StackLock {
            addr: addr.into(),
            pid: 1,
            kind: "futex".into(),
            name: Some(name.into()),
            waiters: vec![w.into()],
            holders: vec![StackHolder {
                who: h.into(),
                frame: None,
                why: String::new(),
            }],
        }
    }

    /// The layouts of a small kernel for [`read`]'s tests; `tasks` is `task_struct.tasks`.
    fn kernel_btf(tasks: u32) -> Vec<u8> {
        btf::tests::structs(&[
            (
                "task_struct",
                0x200,
                &[
                    ("tasks", tasks, "long"),
                    ("pid", 0x20, "long"),
                    ("tgid", 0x24, "long"),
                    ("comm", 0x30, "long"),
                    ("__state", 0x40, "long"),
                    ("flags", 0x44, "long"),
                    ("stack", 0x48, "long"),
                    ("mm", 0x50, "long"),
                    ("signal", 0x58, "long"),
                    ("thread_node", 0x60, "long"),
                    ("on_rq", 0x70, "long"),
                    ("thread", 0x100, "thread_struct"),
                ],
            ),
            ("thread_struct", 8, &[("sp", 0, "long")]),
            ("signal_struct", 0x40, &[("thread_head", 0x10, "long")]),
            (
                "mm_struct",
                0x40,
                &[("pgd", 0, "long"), ("exe_file", 8, "long")],
            ),
            ("file", 0x40, &[("f_path", 0x10, "path")]),
            ("path", 16, &[("dentry", 8, "long")]),
            (
                "dentry",
                0x80,
                &[("d_parent", 0x18, "long"), ("d_name", 0x20, "qstr")],
            ),
            ("qstr", 16, &[("name", 8, "long")]),
            ("pcpu_hot", 64, &[("current_task", 0, "long")]),
        ])
    }

    /// A dump of one vCPU of a kernel without SMP (no `__per_cpu_offset`): `init_task` and one
    /// kernel thread, `kthreadd`, which the vCPU runs; and its `System.map`.
    fn up_kernel(dir: &Path) -> (std::path::PathBuf, String) {
        const KM: u64 = 0xffff_ffff_8000_0000;
        let (it, kt, sig, hot, pgt) = (0x2000u64, 0x3000u64, 0x4000u64, 0x5000u64, 0x6000u64);
        let mut ram = vec![0u8; 0x10000];
        let put = |m: &mut Vec<u8>, a: u64, v: u64| {
            m[a as usize..a as usize + 8].copy_from_slice(&v.to_le_bytes())
        };
        // init_task <-> kthreadd on the list of tasks
        put(&mut ram, it + 0x10, KM + kt + 0x10);
        put(&mut ram, it + 0x18, KM + kt + 0x10);
        put(&mut ram, kt + 0x10, KM + it + 0x10);
        put(&mut ram, kt + 0x18, KM + it + 0x10);
        ram[(it + 0x30) as usize..(it + 0x39) as usize].copy_from_slice(b"swapper/0");
        ram[(kt + 0x30) as usize..(kt + 0x38) as usize].copy_from_slice(b"kthreadd");
        put(&mut ram, kt + 0x20, 2 | (2 << 32)); // pid, tgid
        put(&mut ram, kt + 0x40, 1 | (0x0020_0000 << 32)); // sleeping, PF_KTHREAD
        put(&mut ram, kt + 0x48, KM + 0x8000);
        put(&mut ram, kt + 0x58, KM + sig);
        // the thread group: one thread
        put(&mut ram, sig + 0x10, KM + kt + 0x60);
        put(&mut ram, sig + 0x18, KM + kt + 0x60);
        put(&mut ram, kt + 0x60, KM + sig + 0x10);
        put(&mut ram, kt + 0x68, KM + sig + 0x10);
        put(&mut ram, kt + 0x100, KM + 0x9000);
        put(&mut ram, hot, KM + kt);
        let dump = dir.join("up.dump");
        let head = format!(
            "HYDODUMP 1\n{{\"arch\":\"x86_64\",\"engine\":\"kvm\",\"vcpus\":[{{\"rip\":{},\"rsp\":{},\"cs\":16}}],\"ram\":[{{\"gpa\":0,\"len\":{},\"off\":4096}}]}}\n",
            KM + 0x1000,
            KM + 0x9100,
            ram.len()
        );
        let mut f = head.into_bytes();
        f.resize(4096, 0);
        f.extend_from_slice(&ram);
        std::fs::write(&dump, f).unwrap();
        let map = format!(
            "{:016x} D init_task\n{:016x} D pcpu_hot\n{:016x} D init_top_pgt\n",
            KM + it,
            KM + hot,
            KM + pgt
        );
        (dump, map)
    }

    #[test]
    fn a_kernel_without_btf_and_smp_is_read_with_a_layouts_file() {
        let d = std::env::temp_dir().join(format!("hydo-stacks-up-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let (dump, map) = up_kernel(&d);
        fn go(dump: &Path, map: &str, b: Option<&[u8]>) -> Result<InspectStacks, String> {
            let none = |_: &str| None;
            read(
                dump,
                &Inputs {
                    kernel_map: map,
                    kernel_btf: b,
                    find_program: &none,
                    pid: None,
                    kernel_threads: true,
                    max_frames: 64,
                },
            )
        }
        let r = go(&dump, &map, Some(&kernel_btf(0x10))).unwrap();
        assert_eq!(r.engine, "kvm");
        assert_eq!(r.threads.len(), 1);
        let t = &r.threads[0];
        assert_eq!((t.pid, t.tid, t.comm.as_str()), (2, 2, "kthreadd"));
        assert_eq!(t.state, "sleeping");
        // the one vCPU runs it: the kernel without SMP has its pcpu_hot at its own address
        assert_eq!(t.vcpu, Some(0));
        // the kernel keeps no BTF, and none was given
        let e = go(&dump, &map, None).unwrap_err();
        assert!(e.contains("--kernel-btf"), "{e}");
        // the layouts of another kernel
        let e = go(&dump, &map, Some(&kernel_btf(0x18))).unwrap_err();
        assert!(e.contains("do not fit"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 466: a dump of two vCPUs of a kernel with SMP (`__per_cpu_offset`). vCPU 0
    /// runs the kernel thread `kthreadd` in `worker_fn`, vCPU 1 its idle task in
    /// `default_idle`; `kworker` is running and on a run queue, `kswapd` is running but on none.
    fn smp_kernel(dir: &Path) -> (std::path::PathBuf, String) {
        const KM: u64 = 0xffff_ffff_8000_0000;
        let it = 0x2000u64;
        let (hot, pgt, pco) = (0x5000u64, 0x6000u64, 0x5800u64);
        // (task, signal, stack, name, pid, on_rq)
        let tasks = [
            (0x3000u64, 0x4000u64, 0x8000u64, "kthreadd", 2u64, 1u64),
            (0x3200, 0x4100, 0xc000, "kworker", 3, 1),
            (0x3400, 0x4200, 0x10000, "kswapd", 4, 0),
        ];
        let mut ram = vec![0u8; 0x20000];
        let put = |m: &mut Vec<u8>, a: u64, v: u64| {
            m[a as usize..a as usize + 8].copy_from_slice(&v.to_le_bytes())
        };
        ram[(it + 0x30) as usize..(it + 0x39) as usize].copy_from_slice(b"swapper/0");
        // the list of tasks: init_task, then each task, and back
        let ring: Vec<u64> = std::iter::once(it)
            .chain(tasks.iter().map(|t| t.0))
            .collect();
        for (i, &t) in ring.iter().enumerate() {
            let next = ring[(i + 1) % ring.len()];
            let prev = ring[(i + ring.len() - 1) % ring.len()];
            put(&mut ram, t + 0x10, KM + next + 0x10);
            put(&mut ram, t + 0x18, KM + prev + 0x10);
        }
        for &(t, sig, stack, name, pid, on_rq) in &tasks {
            ram[(t + 0x30) as usize..(t + 0x30) as usize + name.len()]
                .copy_from_slice(name.as_bytes());
            put(&mut ram, t + 0x20, pid | (pid << 32));
            let state = u64::from(name == "kthreadd"); // sleeping; the others are running
            put(&mut ram, t + 0x40, state | (0x0020_0000 << 32));
            put(&mut ram, t + 0x48, KM + stack);
            put(&mut ram, t + 0x58, KM + sig);
            put(&mut ram, t + 0x70, on_rq);
            put(&mut ram, sig + 0x10, KM + t + 0x60);
            put(&mut ram, sig + 0x18, KM + t + 0x60);
            put(&mut ram, t + 0x60, KM + sig + 0x10);
            put(&mut ram, t + 0x68, KM + sig + 0x10);
            put(&mut ram, t + 0x100, KM + stack + 0x3000);
        }
        // the per-CPU areas: vCPU 0 runs kthreadd, vCPU 1 its idle task
        put(&mut ram, pco, 0x100);
        put(&mut ram, pco + 8, 0x200);
        put(&mut ram, hot + 0x100, KM + tasks[0].0);
        put(&mut ram, hot + 0x200, KM + it);
        let dump = dir.join("smp.dump");
        let head = format!(
            "HYDODUMP 1\n{{\"arch\":\"x86_64\",\"engine\":\"kvm\",\"vcpus\":[{{\"rip\":{},\"rsp\":{},\"cs\":16}},{{\"rip\":{},\"rsp\":{},\"cs\":16}}],\"ram\":[{{\"gpa\":0,\"len\":{},\"off\":4096}}]}}\n",
            KM + 0x1008,
            KM + 0xb000,
            KM + 0x1100,
            KM + 0x1f000,
            ram.len()
        );
        let mut f = head.into_bytes();
        f.resize(4096, 0);
        f.extend_from_slice(&ram);
        std::fs::write(&dump, f).unwrap();
        let map = format!(
            "{:016x} T worker_fn\n{:016x} T default_idle\n{:016x} D init_task\n{:016x} D pcpu_hot\n{:016x} D __per_cpu_offset\n{:016x} D init_top_pgt\n",
            KM + 0x1000,
            KM + 0x1100,
            KM + it,
            KM + hot,
            KM + pco,
            KM + pgt
        );
        (dump, map)
    }

    /// Milestone 466: each vCPU's task, an idle one's too, and the threads that wait on a run
    /// queue for a vCPU.
    #[test]
    fn each_vcpus_task_and_the_runnable_threads_are_named() {
        let d = std::env::temp_dir().join(format!("hydo-stacks-smp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let (dump, map) = smp_kernel(&d);
        let none = |_: &str| None;
        let btf = kernel_btf(0x10);
        let r = read(
            &dump,
            &Inputs {
                kernel_map: &map,
                kernel_btf: Some(&btf),
                find_program: &none,
                pid: None,
                kernel_threads: true,
                max_frames: 64,
            },
        )
        .unwrap();
        let v: Vec<(u64, u64, &str, &str, Option<&str>)> = r
            .vcpus
            .iter()
            .map(|v| {
                (
                    v.vcpu,
                    v.tid,
                    v.comm.as_str(),
                    v.mode.as_str(),
                    v.function.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            v,
            [
                (0, 2, "kthreadd", "kernel", Some("worker_fn+0x8")),
                (1, 0, "swapper/0", "idle", Some("default_idle+0x0")),
            ]
        );
        let th = |c: &str| r.threads.iter().find(|t| t.comm == c).unwrap();
        assert_eq!(th("kthreadd").vcpu, Some(0));
        assert!(!th("kthreadd").runnable, "it runs");
        assert!(
            th("kworker").runnable,
            "running, on a run queue, on no vCPU"
        );
        assert!(!th("kswapd").runnable, "on no run queue");
        let t = text(&r);
        assert!(t.contains("vCPU 1: idle at default_idle+0x0"), "{t}");
        assert!(
            t.contains("runnable, waiting for a vCPU: tid 3 (kworker)"),
            "{t}"
        );
        assert!(
            t.contains("pid 3 tid 3 (kworker) running, waiting for a vCPU"),
            "{t}"
        );
        assert_eq!(
            vcpu_summary(&r).unwrap(),
            "vCPU 0 ran kthreadd (pid 2, tid 2) in kernel mode in worker_fn+0x8; vCPU 1 was \
             idle; runnable and waiting for a vCPU: kworker (tid 3)"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_system_call_is_named_by_its_kernel_frame() {
        assert_eq!(
            syscall_of_frame("__x64_sys_times+0x9").as_deref(),
            Some("times")
        );
        assert_eq!(
            syscall_of_frame("__arm64_sys_times+0x1c").as_deref(),
            Some("times")
        );
        assert_eq!(syscall_of_frame("do_idle+0x10"), None);
    }

    #[test]
    fn a_cycle_of_two_waits_is_found_once() {
        let ls = vec![
            lock("0x10", "A", "tid 2 (watchdog)", "tid 1 (worker)"),
            lock("0x20", "B", "tid 1 (worker)", "tid 2 (watchdog)"),
        ];
        let c = cycles(&ls);
        assert_eq!(c.len(), 1);
        assert_eq!(
            c[0].waits,
            vec![
                "tid 1 (worker) waits on B (0x20), held by tid 2 (watchdog)",
                "tid 2 (watchdog) waits on A (0x10), held by tid 1 (worker)"
            ]
        );
        // a wait without a cycle
        assert!(cycles(&ls[..1]).is_empty());
    }
}
