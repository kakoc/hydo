//! The engine: `hv/hvx/hvx_explore.c` (deleted in M137; `git show d9202e7:hv/hvx/hvx_explore.c`)
//! and the parts of `hvx_stack_verify.c` it used, in Rust, function by function, driving
//! `/dev/hvx` from this process. Comments name the C functions and variables they port. The same requests give the same
//! output lines (RESULT, READY, the lock-step lines) and the same consoles; the differences are
//! inside: snapshots stay in memory as their non-zero pages, a fresh VM is filled with the non-zero
//! pages of what it needs only, fingerprints skip zero pages exactly, and old VMs are torn down on
//! a helper thread while the next run starts.
//!
//! Every image is an agent image (Milestone 136): the engine boots it under lock-step control
//! from its first instruction (`--control boot serve|one`), the host takes S0 and S1, and every
//! run is a controlled run from the host's S1 (CTL, RESUME). The shell-init images' paths (the
//! plain `one`/`serve` modes that booted to the init's markers and typed a schedule's guest part,
//! RUN, `--control one`, BRANCH and the recovery boot's `oracle` line) were deleted in
//! Milestone 145; `git show c04ade3:hydo/crates/hydo-hvx/src/engine.rs` has them.

use crate::abi::*;
use crate::boot;
use crate::cstr::{find, strtoull, strtoull0, Scan};
use crate::ctl::{self, Book, Send, SendState};
use crate::fnv::{fnv, fnv_sched_state, fnv_snapshot, fnv_zskip, fnv_zskip_present, BASIS};
use crate::hc::{hc_count_just_read, hc_pad};
use crate::pages::Pages;
use crate::port::{Cmd, Port, Req};
use crate::sched::Sched;
use crate::vm::{Mapped, Vm, UBUF_CAP};
use hydo_engine_proto::{
    retype_text, Answer, DiskOff, EngineMsg, Event, HostCmd, Phase, Ready, Request, RunResult,
    SendAnswer, Sent, Stop, StopWhy,
};
use hydo_schedule::Schedule;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

const EXP_MEM_MIB: u64 = 1024;
const EXP_MEM_MIN_MIB: u64 = 256;
const EXP_MEM_MAX_MIB: u64 = boot::RAM_MAX >> 20; // 8192 since M179 (3072 before)
const BOOT_TSC_STEP: u64 = 0x10000;
/// Milestone 323: the virtual TSC's step with the guest's TSC clock ([`GuestClock::Tsc`]), 1 us
/// of the 1.6 GHz TSC. In the exit-count mode the module moves the TSC by one step at each RDTSC
/// and at each counted exit while a timer is armed, so a clock read costs the guest two steps of
/// its time: 2 us instead of 82 us with [`BOOT_TSC_STEP`].
const FINE_TSC_STEP: u64 = 1600;
/// Milestone 263: the reboots one run may take (docs/design/devices.md).
const REBOOT_MAX: u32 = 64;

/// The engine's options (the variables hvx_explore and hvx_stack_verify.c read, and hydo-hvx's
/// own), read once by the program's `main` or by hydo-engine for an in-process engine; since M144
/// they are `hydo_config::hvx::Options` (the inventory is `hydo_config::registry`).
pub use hydo_config::hvx::Options;

/// The inputs every VM is built from (`struct env`).
struct Env {
    mem_size: u64,
    image: Mapped,
    initrd: Mapped,
    base: Mapped,
    disk_len: u64,
    p2_off: u64,
    p2_len: u64,
    cmdbase: String,
    /// The base image's non-zero 4 KiB blocks as merged (offset, length) runs.
    base_runs: Vec<(usize, usize)>,
    /// The virtual TSC's step of a fresh VM: [`BOOT_TSC_STEP`], or [`FINE_TSC_STEP`] with the
    /// guest's TSC clock (Milestone 323).
    tsc_step: u64,
    /// Milestone 470 (tentative number): the VM has the CMOS clock (`--cmos-clock on`,
    /// HVX_VM_CMOS_CLOCK; an image of the fingerprint epoch 9).
    cmos_clock: bool,
    /// Milestone 470: the fingerprint hashes guest RAM by its tree of page hashes on several
    /// threads ([`crate::ramtree`], `--ram-hash tree`; an image of the fingerprint epoch 9), not by
    /// one FNV-1a chain.
    ram_tree: bool,
    /// Milestone 476 (tentative number): a tick of the branch clock lands at the guest's next
    /// retired exit after its target (`--tick-landing exit`, HVX_VM_EXIT_TICK; an image of the
    /// fingerprint epoch 9).
    exit_tick: bool,
    /// Milestone 527 (tentative number): the image file, open for the module's base file
    /// (HVX_SET_DISK_BASE), and whether a disk above 4 GiB reads from it (`--disk-base on`, the
    /// fingerprint epoch 10; `HYDO_HVX_DISK_BASE` decides for any disk).
    image_file: Option<std::fs::File>,
    disk_base: bool,
    /// The pages the base file gives a booted VM (every non-zero page of the image) and a fresh
    /// one (the same without the data partition, which the restore writes), as the module's
    /// bitmaps; None when the data partition does not start and end on a page, so a page would
    /// be part base and part zero.
    base_bits: Option<(Vec<u64>, Vec<u64>)>,
}

/// `struct boot`: one VM and its reconstructed console.
struct Boot {
    vm: Option<Vm>,
    ubuf: Vec<u8>,
    drained: usize,
    p2_off: usize,
    p2_len: usize,
    /// M138: the host-call records the guest committed (the agent's lines, when it uses the
    /// port), in order, as `ubuf` holds the console.
    pbuf: Vec<u8>,
    /// M138: the agent sends its lines through the port (its hello came that way), so the
    /// host's lines go there too.
    hc_active: bool,
    /// M261: how many staged bytes the guest had not read right after the engine's last put on
    /// the port (`hc_pad`'s `staged`); a Cell, because the sends are typed through `&Boot`.
    hc_staged: std::cell::Cell<u32>,
    /// M138, HYDO_HVX_REUSE: what the VM's RAM and disk were last restored to (None: not
    /// reusable, as a booted VM or one whose restore failed).
    tgt: Option<Tgt>,
    /// M138: the VM comes from the reuse pool; the next restore resets it in place first.
    reused: bool,
    /// The guest's console filled what the module keeps (`HVX_CONSOLE_SZ`), and engine.log
    /// said so (once per VM).
    console_full: bool,
    /// Milestone 264: the agent's lines filled [`PBUF_CAP`], and engine.log said so (once).
    pbuf_full: bool,
}

/// Milestone 264: the most bytes of the agent's lines (`pbuf`) a boot keeps. It was the
/// console's 1 MiB (`UBUF_CAP`) until Milestone 264. A boot that stays below 1 MiB keeps every
/// byte and fingerprint as before; one that went over lost the agent's later replies and waited
/// for them until the wall limit. The copy of a walk's recordings out of the guest went over it
/// (each byte crosses as hex): `TIMEOUT check` after about 386 reads.
pub const PBUF_CAP: usize = 16 << 20;

/// Milestone 348: what [`Engine::run_until_any`] returns when the agent's lines filled
/// [`PBUF_CAP`]. The host then waits for a reply that is lost, so the run ends at once with an
/// ERROR that says why, instead of at its wall limit with `TIMEOUT` (open item 171).
const LINES_FULL: i32 = -9;

/// The verdict of a phase (`workload`, `check`, `recovery`) that [`Engine::run_until_any`]
/// ended with `r` < 0 (but -3, the host's own end).
fn phase_end(r: i32, phase: &str) -> String {
    match r {
        -2 => format!("TIMEOUT {phase}"),
        LINES_FULL => format!(
            "ERROR agent lines full {phase}: the agent wrote more than {} MiB of lines in this \
             boot, which the hvx engine does not keep; the error-log scan of large service logs \
             (errors:) is the usual cause: lower the services' log level, or set errors: false",
            PBUF_CAP >> 20
        ),
        _ => format!("ERROR vm {phase}"),
    }
}

/// The module's default vCPU turn in guest branches (hvx.c `HVX_SCHED_QUANTUM`).
const SCHED_QUANTUM: u64 = 1 << 20;

/// Milestone 461 (tentative number): the verdict of a phase that ran out of its host time
/// (`wall_secs`, `HVX_EXPLORE_WALL_SECS`, `--run-limit`) on several vCPUs whose turns `q` are
/// shorter than the VM's own `default_q`. Each turn's end makes the host switch the vCPUs, so a
/// short turn makes a run that much slower; the verdict is an ERROR that names the turn, not a
/// `TIMEOUT` of the system (which the explorer shrinks). None for every other run: its phase
/// keeps `TIMEOUT <phase>`.
fn short_turn_end(
    phase: &str,
    wall_secs: f64,
    vcpus: u32,
    q: u64,
    default_q: u64,
) -> Option<String> {
    if vcpus < 2 || q == 0 || q >= default_q {
        return None;
    }
    Some(format!(
        "ERROR host time {phase}: the {phase} did not end in {wall_secs:.0} s of host time; its \
         vCPU turns of q={q} guest branches on {vcpus} vCPUs are {} times shorter than the \
         default of {default_q}, and every turn's end costs the host a switch of vCPUs. Give a \
         longer q=, or more host time with --run-limit SECS",
        default_q / q
    ))
}

/// M138: the snapshot a reusable VM was restored to: its RAM pages and its data partition's,
/// so that the next in-place restore knows which pages may differ beside the dirty ones.
struct Tgt {
    ram_id: u64,
    ram_idx: Vec<u32>,
    /// Some(snapshot id) when the data partition is the snapshot's own, None for a carried one.
    rw_id: Option<u64>,
    rw_idx: Vec<u32>,
}

impl Boot {
    fn none() -> Boot {
        Boot {
            vm: None,
            ubuf: Vec::new(),
            drained: 0,
            p2_off: 0,
            p2_len: 0,
            pbuf: Vec::new(),
            hc_active: false,
            hc_staged: std::cell::Cell::new(0),
            tgt: None,
            reused: false,
            console_full: false,
            pbuf_full: false,
        }
    }
    fn vm(&self) -> &Vm {
        self.vm.as_ref().expect("a VM")
    }
    fn ulen(&self) -> usize {
        self.ubuf.len()
    }
    fn p2(&self) -> &[u8] {
        &self.vm().disk()[self.p2_off..self.p2_off + self.p2_len]
    }
    /// M451: for a sparse disk, whether each 4 KiB page of the data partition holds memory
    /// (HVX_GET_DISK_MAP); a page without reads as zero and is left unread. None: read every
    /// page (a full disk, a partition that does not start on a page, or a failed request).
    fn p2_present(&self) -> Option<Vec<bool>> {
        let vm = self.vm();
        if !vm.sparse || !self.p2_off.is_multiple_of(4096) {
            return None;
        }
        let (bits, _) = vm.disk_map().ok()?;
        let first = self.p2_off / 4096;
        Some(
            (0..self.p2_len.div_ceil(4096))
                .map(|i| {
                    let q = first + i;
                    bits.get(q / 64).is_none_or(|w| w >> (q % 64) & 1 == 1)
                })
                .collect(),
        )
    }
    /// The data partition's saved pages ([`Pages::store`], without reading a sparse disk's
    /// pages that hold no memory).
    fn p2_store(&self) -> Pages {
        Pages::store_present(self.p2(), self.p2_present().as_deref())
    }
    fn p2_mut(&mut self) -> &mut [u8] {
        let (o, l) = (self.p2_off, self.p2_len);
        &mut self.vm.as_mut().expect("a VM").disk_mut()[o..o + l]
    }
}

/// Other vCPUs and the scheduler (`struct smpstate`).
struct Smp {
    v: Vec<hvx_snapshot>,
    sch: Box<hvx_sched>,
}

/// `struct snap`.
struct Snap {
    s: Box<hvx_snapshot>,
    smp: Option<Smp>,
    ram: Pages,
    rw: Pages,
    con: Vec<u8>,
    unsync: Vec<u8>,
    unsync_n: u32,
    /// M138: the host-call records so far, whether the agent uses the port, and the port's
    /// buffers (the partial record and the staged bytes the guest has not read).
    pcon: Vec<u8>,
    hc_active: bool,
    hc: Option<(hvx_hc_state, Vec<u8>)>,
    /// M261: the Boot's `hc_staged`, so that a restored run pads as the fresh one does.
    hc_staged: u32,
    /// Milestone 470 (tentative number): the CMOS clock's index and bytes (a VM with it).
    cmos: Option<hvx_cmos>,
    /// M138: a number of its own, so a reused VM knows whether its RAM already holds this
    /// snapshot's pages outside the ones the last run wrote.
    id: u64,
}

/// `struct ctl_snap`.
struct CtlSnap {
    name: String,
    sn: Snap,
    sc: Sched,
    from: usize,
    tjinfo: String,
    k: Book,
}

/// The C engine's `C` (lock-step state of the current run).
struct Ctl {
    on: bool,
    start: u8,
    capped: bool,
    /// M205: the last run call was ended early only for the host-call port (several vCPUs);
    /// `hc_quiet` counts such calls since the last stop.
    hc_capped: bool,
    hc_quiet: u32,
    /// Milestone 467: the host said `QUIET` at the last reported stop, so until the next
    /// reported stop a stop with nothing to report is not reported (see [`Core::ctl_stop`]).
    quiet: bool,
    boot_s1: bool,
    wdone: u8,
    cut: bool,
    /// Milestone 261: a `cf=` schedule's disk lost power at its k-th flush (HVX_GET_FLUSHCUT
    /// `off`); every later stop of the workload says so (`Stop::dark`).
    dark: bool,
    /// Milestone 263: a REBOOT was answered at this stop; the run call goes on in a new VM.
    reboot: bool,
    /// The reboots of this run, and the FNV-1a chain of the ended boots' fingerprints.
    reboots: u32,
    rchain: Option<u64>,
    tag: String,
    phase: &'static str,
    at: u64,
    k: Book,
    endv: String,
    sc: Box<Sched>,
    from: usize,
    tjinfo: String,
}

impl Ctl {
    fn zero() -> Ctl {
        Ctl {
            on: false,
            start: 0,
            capped: false,
            hc_capped: false,
            hc_quiet: 0,
            quiet: false,
            boot_s1: false,
            wdone: 0,
            cut: false,
            dark: false,
            reboot: false,
            reboots: 0,
            rchain: None,
            tag: String::new(),
            phase: "",
            at: 0,
            k: Book::default(),
            endv: String::new(),
            sc: Box::new(Sched::empty()),
            from: 0,
            tjinfo: String::new(),
        }
    }
}

const PH_NAMES: [&str; 21] = [
    "fresh",
    "r_snap",
    "r_ram",
    "r_disk",
    "r_con",
    "setup",
    "workload",
    "wfp",
    "savecon",
    "check",
    "ffp",
    "durable",
    "rec_teardown",
    "rec_fresh",
    "rec_restore",
    "recovery",
    "rfp",
    "teardown",
    "run_ioctl",
    "drain",
    "dirtyscan",
];
#[derive(Clone, Copy)]
enum Ph {
    // 2..=4 (r_ram, r_disk, r_con) were the shell images' restore phases (M145); since Milestone
    // 516 (tentative number) `fresh` is the wait for a run's VM and `r_snap` its restore from S1
    Fresh = 0,
    RSnap = 1,
    Setup = 5,
    Work,
    Wfp,
    SaveCon,
    Check,
    Ffp,
    Durable,
    RTear,
    RFresh,
    RRestore,
    Recov,
    Rfp,
    Tear,
    RunIoctl,
    Drain,
    Dirty,
}

/// How a VM is set up: a real boot, or a fresh VM a snapshot is restored into.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Setup {
    Boot,
    Fresh,
}

/// Where the engine's lines go and where the host's come from.
pub struct Io {
    /// stdout: the protocol (each line flushed).
    pub out: Box<dyn Write + std::marker::Send>,
    /// stdin: requests, and the host's lines in a controlled run.
    pub input: Box<dyn BufRead + std::marker::Send>,
    /// stderr: diagnostics.
    pub diag: Box<dyn Write + std::marker::Send>,
}

/// The engine.log line when a VM's console filled the module's buffer. The module keeps the
/// first [`HVX_CONSOLE_SZ`] bytes and counts no more, so a full buffer is the only sign that the
/// guest wrote past it (Milestone 368: before, the engine looked for a count above the size,
/// which the module never gives, and no run warned). `hydo run` looks for
/// [`CONSOLE_FULL_MARK`] in engine.log; the console's note file ([`CONSOLE_CUT_SUFFIX`]) carries
/// the same words into the run's console.
pub fn console_full_note(kept: usize) -> String {
    format!(
        "{CONSOLE_FULL_MARK}: the guest's console reached the {kept} bytes that the hvx module \
         keeps of a VM's (the first {HVX_CONSOLE_SZ}, HVX_CONSOLE_SZ in hvx_abi.h), so later \
         lines, HYDO-HIST and HYDO-ASSERT records included, are not in this run's console"
    )
}

/// The start of [`console_full_note`].
pub const CONSOLE_FULL_MARK: &str = "hvx: console full";

/// Milestone 368: the file beside a saved console (`<tag><suffix>.log`) whose VM filled the
/// module's console buffer, `<tag><suffix>.console-cut`, with [`console_full_note`]. The host
/// adds it to the run's console as a `HYDO-CONSOLE-CUT` note; nothing hashes it.
pub const CONSOLE_CUT_SUFFIX: &str = ".console-cut";

/// Truncate to at most `cap - 1` bytes (a C buffer of `cap` bytes), on a char boundary.
fn ccap(s: &mut String, cap: usize) {
    if s.len() >= cap {
        let mut n = cap - 1;
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        s.truncate(n);
    }
}

fn now() -> f64 {
    thread_local!(static T0: Instant = Instant::now());
    T0.with(|t| t.elapsed().as_secs_f64())
}

pub struct Core {
    o: Options,
    e: std::sync::Arc<Env>,
    outdir: PathBuf,
    /// The host: typed requests and commands in, typed reports out ([`crate::port`]).
    port: Box<dyn Port>,
    /// stderr: diagnostics.
    diag: Box<dyn Write + std::marker::Send>,
    budget: u64,
    c: Ctl,
    snaps: Vec<Option<Box<CtlSnap>>>,
    /// The engine runs one schedule from a fresh boot (`--control boot one`): the host's SNAP S1
    /// in the boot starts the workload.
    ctl_one: bool,
    q_old_quantum: u64,
    q_old_seed: u64,
    q_turns0: u64,
    pp_old_period: u64,
    pp_old_tsc: u64,
    ss_br0: [u64; HVX_SCHED_MAX_VCPUS],
    ss_turns0: [u64; HVX_SCHED_MAX_VCPUS],
    vs_br0: [u64; HVX_SCHED_MAX_VCPUS],
    vs_t0: [u64; HVX_SCHED_MAX_VCPUS],
    con: Box<hvx_console>,
    pmu_noted: bool,
    /// Milestone 494: the device's line was printed.
    device_noted: bool,
    /// Milestone 420: the first line since the last RESULT that says the host had no memory
    oom: Option<String>,
    reaper: Option<std::sync::mpsc::SyncSender<Vm>>,
    reaper_join: Option<std::thread::JoinHandle<()>>,
    prep: Option<std::thread::JoinHandle<(Option<Vm>, Vec<String>)>>,
    prep_on: bool,
    /// Milestone 516 (tentative number), `HYDO_HVX_PREPARE_LOCK`: the pool's shared lock, held
    /// while this worker's VM made ahead waits for its run.
    prep_lock: Option<std::fs::File>,
    /// The worker used the pool's VM made ahead, so it leaves the next one to another worker.
    prep_pass: bool,
    /// Milestone 527 (tentative number): a VM of this engine read its disk from the image file
    /// (HVX_SET_DISK_BASE), so a VM holds memory for its RAM and the pages the guest touched,
    /// about its data partition, not for the whole disk.
    based: bool,
    /// Milestone 527: the first base-file VM's memory was printed.
    based_noted: bool,
    boot_line: Option<String>,
    ph: [f64; 21],
    ph_t0: f64,
    ph_calls: u64,
    ph_extra: String,
    /// Coverage tracing (`crate::pt`), when on.
    pt: Option<PtOn>,
    /// HVX_SIM_DRAIN_DROP has dropped its one read.
    sim_dropped: bool,
    /// M138, HYDO_HVX_REUSE: VMs kept for the next runs, with what they hold.
    spare: Vec<(Vm, Tgt)>,
    /// M138: reuse is on (asked for, one vCPU, no tracing, a page-aligned data partition).
    reuse_on: bool,
    /// M138: the non-zero pages of a fresh VM's RAM (the module's own default tables), which a
    /// fresh VM keeps under a restore's pages.
    fresh_tpl: Option<Pages>,
    /// Milestone 467: where a controlled boot's host time goes (`HVX_EXPLORE_PHASES`).
    bp: Option<BootProf>,
    /// Milestone 491 (tentative number): the module's record of the guest's last exits in the
    /// current phase, for the account of a phase that runs out of its host time.
    ew: crate::exitwin::Track,
    /// Milestone 537 (tentative number): the guest kernel, and its `System.map` (and `.btf`, when
    /// there is one) beside it as parsed at the first `RESOURCES`, read once per engine.
    kernel: PathBuf,
    kernel_syms: Option<Result<hydo_contracts::stacks::Parsed, String>>,
}

/// Milestone 467 (`HVX_EXPLORE_PHASES`): a controlled boot's host time, part by part. Only read
/// and printed: nothing of it reaches the guest or the host's answers.
#[derive(Default)]
struct BootProf {
    /// The VM's making (RAM, the disk's mapping, the kernel's loading).
    setup: f64,
    /// Waiting at stops for the host's next command (the host's work and the link).
    host: f64,
    /// Taking snapshots.
    snap: f64,
    stops: u64,
    /// Stops not reported to the host (`QUIET`).
    quiet: u64,
    /// The module's counters after the VM was made.
    c0: PhCtr,
    /// Milestone 537 (tentative number): the recovery boot after a power cut is profiled too;
    /// its lines are `RECSTOP` and `RECLINE`, and its times count from `t0` (the boot's from the
    /// engine's start, `ph_t0`, when 0).
    rec: bool,
    t0: f64,
}

/// `struct ph_ctr`: the counters PHASES reports.
#[derive(Clone, Copy, Default)]
struct PhCtr {
    exits: u64,
    branches: u64,
    ticks: u64,
    vtsc: u64,
    cyc: u64,
    entries: u64,
    steps: u64,
    calls: u64,
    stepcyc: u64,
    freecyc: u64,
    stephw: u64,
    rdtsc: u64,
    dreq: u64,
    /// Milestone 476 (tentative number): the landings' counters (HVX_GET_FTSTAT, HVX_GET_PMU).
    land: LandCtr,
}

/// Milestone 476 (tentative number): how the ticks of the branch clock were landed, for the
/// PHASES line: overflow exits and their skid, landings begun and the branches left at their
/// first steps, steps in branch-free stretches, hops, overshoots, and ticks at retired exits.
#[derive(Clone, Copy, Default)]
struct LandCtr {
    ovf: u64,
    skid_sum: u64,
    skid_max: u64,
    skid_hist: [u64; 10],
    landings: u64,
    land_rem: u64,
    flat: u64,
    hops: u64,
    over: u64,
    exit_ticks: u64,
    late_sum: u64,
}

/// MSR_SMI_COUNT (0x34) of CPU 0 through /dev/cpu/0/msr (root and the msr module), else 0.
fn smi_count() -> u64 {
    use std::os::unix::fs::FileExt;
    let mut v = [0u8; 8];
    match std::fs::File::open("/dev/cpu/0/msr") {
        Ok(f) if f.read_exact_at(&mut v, 0x34).is_ok() => u64::from_le_bytes(v),
        _ => 0,
    }
}

/// `ph_rss_kb`: a field of /proc/self/status in kB (-1 when missing).
fn rss_kb(key: &str) -> i64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix(key)
                    .map(|v| crate::cstr::strtol(v.as_bytes()).0)
            })
        })
        .unwrap_or(-1)
}

/// Coverage tracing as set up from the environment (hvx_explore.c's g_pt* globals).
struct PtOn {
    lo: [u64; 2],
    hi: [u64; 2],
    mib: u64,
    elf: Option<crate::pt::Elf>,
    ptmulti: Option<String>,
    save: bool,
    cov: PathBuf,
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(h) = self.prep.take() {
            let _ = h.join();
        }
        self.reaper = None;
        if let Some(j) = self.reaper_join.take() {
            let _ = j.join();
        }
    }
}

macro_rules! diag {
    ($self:ident, $($a:tt)*) => {{
        let line = format!($($a)*);
        // Milestone 420: the host's lack of memory, for the verdict of the run it ends
        if $self.oom.is_none() && hydo_engine_proto::host_out_of_memory(&line) {
            $self.oom = Some(line.clone());
        }
        let _ = writeln!($self.diag, "{line}");
        let _ = $self.diag.flush();
    }};
}

impl Core {
    fn emit(&mut self, m: EngineMsg) {
        self.port.emit(m);
    }

    /// A RESULT from its parts (`extras`: empty, or ` <key>=<value>...`). Parts that do not make
    /// a RESULT the host can read (a cut extras text) go out as the line itself, as before.
    fn result(&mut self, tag: &str, fp: &str, wfp: &str, secs: &str, extras: &str, verdict: &str) {
        // Milestone 420: a run that the harness could not carry out because the host had no
        // memory for a VM (`HVX_SET_DISK: Out of memory (os error 12)`) says so: the verdict is
        // the host's, not the system's (`hydo_engine::is_host_error`)
        let oom = self.oom.take();
        let host;
        let verdict = match oom {
            Some(why) if verdict.starts_with("ERROR harness") => {
                host = hydo_engine_proto::host_oom_verdict(&why, verdict);
                host.as_str()
            }
            _ => verdict,
        };
        let m = match RunResult::new(tag, fp, wfp, secs, extras, verdict) {
            Some(r) => EngineMsg::Result(Box::new(r)),
            None => EngineMsg::Other(format!(
                "RESULT {tag} fp={fp} wfp={wfp} secs={secs}{extras} verdict={verdict}"
            )),
        };
        self.emit(m);
    }

    /// `RESULT <tag> fp=0 wfp=0 secs=0 verdict=<verdict>`: a run that did not happen.
    fn no_run(&mut self, tag: &str, verdict: &str) {
        self.result(tag, "0", "0", "0", "", verdict);
    }

    fn pt(&self) -> f64 {
        if self.o.phases {
            now()
        } else {
            0.0
        }
    }
    fn padd(&mut self, i: Ph, t: f64) {
        if self.o.phases {
            self.ph[i as usize] += now() - t;
        }
    }
    fn ph_reset(&mut self) {
        self.ph = [0.0; 21];
        self.ph_calls = 0;
        self.ph_extra.clear();
        self.ph_t0 = now();
    }
    fn ph_print(&mut self, tag: &str) {
        if !self.o.phases {
            return;
        }
        let mut l = format!(
            "PHASES {tag} t0={:.3} total={:.3}",
            self.ph_t0,
            now() - self.ph_t0
        );
        for (i, n) in PH_NAMES.iter().enumerate() {
            l.push_str(&format!(" {n}={:.3}", self.ph[i]));
        }
        l.push_str(&format!(
            " runcalls={}{} engine=rust",
            self.ph_calls, self.ph_extra
        ));
        diag!(self, "{l}");
    }

    // ---- VMs ----

    /// `boot_setup`: a VM made here (see [`create_vm`]).
    /// `hc`: offer the host-call port to the guest (M138: `hydo.hc=1` on the command line when
    /// the VM has the port).
    fn boot_setup(
        &mut self,
        mode: Setup,
        cmdline: &str,
        fault_classes: u32,
        hc: bool,
    ) -> Option<Boot> {
        let mut m = Vec::new();
        let vm = create_vm(
            &self.e,
            &self.o,
            mode,
            cmdline,
            fault_classes,
            &self.boot_line,
            &mut m,
            hc,
        );
        self.print_msgs(m);
        Some(self.boot_of(vm?))
    }

    fn print_msgs(&mut self, m: Vec<String>) {
        for l in m {
            if l == PMU_NOTE {
                if self.pmu_noted {
                    continue;
                }
                self.pmu_noted = true;
            }
            if l.starts_with(crate::device::NOTE_PREFIX) {
                if self.device_noted {
                    continue;
                }
                self.device_noted = true;
            }
            diag!(self, "{l}");
        }
    }

    fn boot_of(&self, vm: Vm) -> Boot {
        let mut b = Boot::none();
        b.ubuf.reserve(UBUF_CAP);
        b.p2_off = self.e.p2_off as usize;
        b.p2_len = self.e.p2_len as usize;
        b.vm = Some(vm);
        b
    }

    /// The host memory one VM may hold, in MiB: its RAM and its disk, or (Milestone 527,
    /// tentative number) with a base file its RAM and its data partition, which is what the
    /// guest writes; the root it reads takes pages only as it reads them.
    fn vm_need_mib(&self) -> u64 {
        let disk = if self.based {
            self.e.p2_len
        } else {
            self.e.disk_len
        };
        (self.e.mem_size + disk) >> 20
    }

    fn teardown(&mut self, b: &mut Boot) {
        if let Some(v) = b.vm.as_ref().filter(|v| v.based) {
            // Milestone 527 (tentative number): what the first VM's disk held, once per engine
            if !self.based_noted {
                self.based_noted = true;
                if let Ok((_, held)) = v.disk_map() {
                    diag!(
                        self,
                        "hydo-hvx: the disk of the first VM held {} MiB of memory; the image file gave the rest of its {} MiB",
                        (held * 4096) >> 20,
                        self.e.disk_len >> 20
                    );
                }
            }
            self.based = true;
        }
        b.ubuf = Vec::new();
        b.pbuf = Vec::new();
        b.pbuf_full = false;
        // M138: a VM whose RAM and disk are known apart from its dirty pages goes to the pool
        // (and only while the machine has room for one more VM of this size: an idle VM holds
        // its memory; which VM a run gets never changes its result)
        let need = self.vm_need_mib();
        let keep = self.reuse_on
            && self.spare.len() < SPARE_MAX
            && b.tgt.is_some()
            && b.vm.as_ref().is_some_and(|v| v.dl)
            && mem_available_mib().is_none_or(|av| av >= need + 1024);
        if keep {
            if let (Some(vm), Some(t)) = (b.vm.take(), b.tgt.take()) {
                self.spare.push((vm, t));
            }
            return;
        }
        if let Some(vm) = b.vm.take() {
            match &self.reaper {
                Some(tx) => {
                    if let Err(e) = tx.send(vm) {
                        drop(e.0);
                    }
                }
                None => drop(vm),
            }
        }
    }

    /// `vm_fresh`: a VM ready for a restore. With HYDO_HVX_PREPARE on (the default in serve
    /// mode), the VM was made on a helper thread while the previous run ran (a fresh VM is the
    /// same whenever it is made), and the next one is started at once.
    fn vm_fresh(&mut self) -> Option<Boot> {
        let got = self.prep.take().and_then(|h| h.join().ok());
        if self.prep_lock.take().is_some() {
            // Milestone 516 (tentative number): the pool's one VM ahead is used; another worker
            // makes the next one
            self.prep_pass = true;
        }
        if self.o.phases {
            // Milestone 516 (tentative number): whether the VM was made ahead
            let w = if got.is_some() { "ahead" } else { "made" };
            self.ph_extra.push_str(&format!(" vm={w}"));
        }
        let (vm, m) = match got {
            Some(x) => x,
            None => {
                let mut m = Vec::new();
                let vm = create_vm(
                    &self.e,
                    &self.o,
                    Setup::Fresh,
                    "console=ttyS0",
                    0,
                    &self.boot_line,
                    &mut m,
                    false,
                );
                (vm, m)
            }
        };
        self.print_msgs(m);
        self.based |= vm.as_ref().is_some_and(|v| v.based);
        self.start_prep();
        let b = self.boot_of(vm?);
        if self.o.check_zero {
            let vm = b.vm();
            if !crate::fnv::is_zero(vm.mem()) || !crate::fnv::is_zero(b.p2()) {
                diag!(
                    self,
                    "hydo-hvx: a fresh VM's RAM or data partition is not zero"
                );
                return None;
            }
        }
        Some(b)
    }

    /// M138: a VM for a restore of snapshot `id`: from the pool when reuse is on (one that holds
    /// that snapshot already, else any once the pool is full), else a fresh one.
    fn vm_for(&mut self, id: u64) -> Option<Boot> {
        if self.reuse_on {
            let pick = self.spare.iter().position(|(_, t)| t.ram_id == id).or(
                if self.spare.len() >= SPARE_MAX {
                    Some(0)
                } else {
                    None
                },
            );
            if let Some(i) = pick {
                let (vm, t) = self.spare.remove(i);
                let mut b = self.boot_of(vm);
                b.tgt = Some(t);
                b.reused = true;
                return Some(b);
            }
        }
        let b = self.vm_fresh()?;
        if self.reuse_on && !b.vm().dl {
            // Milestone 525 (tentative number): a CPU without EPT dirty flags makes its VMs
            // without the log, and such a VM is never kept: make the next VMs ahead again
            self.reuse_on = false;
            self.prep_on = self.o.prepare;
            self.start_prep();
        }
        if self.reuse_on && self.fresh_tpl.is_none() {
            self.fresh_tpl = Some(Pages::store(b.vm().mem()));
        }
        Some(b)
    }

    /// M138: bring a used VM back to the state HVX_CREATE_VM gave it, apart from RAM and the disk
    /// (HVX_RESET_VM), after reading and clearing its dirty log: (RAM bitmap, disk bitmap).
    fn reuse_reset(&mut self, b: &Boot) -> Result<(Vec<u64>, Vec<u64>), ()> {
        let vm = b.vm();
        let mut ram = vec![0u64; (vm.mem().len() / 4096).div_ceil(64)];
        let mut disk = vec![0u64; (vm.disk().len().div_ceil(4096)).div_ceil(64)];
        if let Err(e) = vm.get_dirty(&mut ram, &mut disk, true) {
            diag!(self, "HVX_GET_DIRTY: {e}");
            return Err(());
        }
        if let Err(e) = vm.reset() {
            diag!(self, "HVX_RESET_VM: {e}");
            return Err(());
        }
        // what create_vm sets on a fresh VM (the snapshot then sets all of it again)
        let mut tsc = hvx_tsc {
            tsc: 0,
            step: self.e.tsc_step,
            aux: 0,
            count: 0,
            mode: HVX_TSC_COUNTER,
        };
        let mut sregs = boot::fill_sregs();
        let mut regs = hvx_regs {
            rip: boot::KERNEL_LOAD_ADDR + boot::KERNEL_ENTRY_OFF,
            rsi: boot::BOOT_PARAMS_ADDR,
            rsp: boot::STACK_TOP,
            rflags: 0x2,
            ..Default::default()
        };
        if vm.io(HVX_SET_TSC, &mut tsc).is_err()
            || vm.io(HVX_SET_SREGS, &mut sregs).is_err()
            || vm.io(HVX_SET_REGS, &mut regs).is_err()
        {
            diag!(self, "hydo-hvx: setting up a reset VM failed");
            return Err(());
        }
        Ok((ram, disk))
    }

    /// Start making the next fresh VM on a helper thread (when on, and when the machine has
    /// memory for two more VMs of this size).
    fn start_prep(&mut self) {
        if !self.prep_on || self.prep.is_some() {
            return;
        }
        let need = self.vm_need_mib();
        if mem_available_mib().is_some_and(|av| av < 2 * need + 1024) {
            return;
        }
        if let Some(path) = &self.o.prepare_lock {
            if std::mem::take(&mut self.prep_pass) {
                return;
            }
            match try_lock(path) {
                Some(f) => self.prep_lock = Some(f),
                None => return,
            }
        }
        let (e, o, bl) = (self.e.clone(), self.o.clone(), self.boot_line.clone());
        self.prep = std::thread::Builder::new()
            .name("hvx-prepare".into())
            .spawn(move || {
                let mut m = Vec::new();
                let vm = create_vm(&e, &o, Setup::Fresh, "console=ttyS0", 0, &bl, &mut m, false);
                if let Some(v) = &vm {
                    v.populate(e.p2_off as usize, e.p2_len as usize);
                }
                (vm, m)
            })
            .ok();
    }

    // ---- diagnostics (HVX_EXPLORE_RETLOG, the PHASES counters, DIRTY, ZSKIP) ----

    /// HVX_EXPLORE_RETLOG: where a run call returned.
    fn retlog(&mut self, b: &Boot, reason: u32) {
        let mut pm = hvx_pmu::default();
        let mut ts = hvx_tsc::default();
        let _ = b.vm().io(HVX_GET_PMU, &mut pm);
        let _ = b.vm().io(HVX_GET_TSC, &mut ts);
        let smi = smi_count();
        diag!(
            self,
            "RET reason={reason} ulen={} total={} ticks={} over={} land={:016x} steps={} hops={} tsc={} rdtsc={} smi={smi}",
            b.ulen(),
            pm.total,
            pm.ticks,
            pm.overshoots,
            pm.land_hash,
            pm.steps,
            pm.hops,
            ts.tsc,
            ts.count
        );
    }

    /// `ph_read`: the guest counters PHASES reports (exits, PMU branches and ticks, virtual TSC,
    /// and the module's HVX_GET_FTSTAT times, in microseconds).
    fn ph_read(&self, b: &Boot) -> PhCtr {
        let mut c = PhCtr::default();
        let vm = b.vm();
        let mut s = hvx_snapshot::zeroed_box();
        if vm.io(HVX_GET_SNAPSHOT, &mut *s).is_ok() {
            c.exits = s.icount;
            c.vtsc = s.tsc;
            c.rdtsc = s.rdtsc_count;
            c.dreq = s.fault_req_seq;
        }
        let mut pm = hvx_pmu::default();
        if vm.io(HVX_GET_PMU, &mut pm).is_ok() {
            c.branches = pm.total;
            c.ticks = pm.ticks;
            c.land.hops = pm.hops;
            c.land.over = pm.overshoots;
        }
        let mut f = hvx_ftstat::zeroed_box();
        if vm.io(HVX_GET_FTSTAT, &mut *f).is_ok() {
            for v in f.v.iter().take((f.n_vcpus as usize).min(8)) {
                c.cyc = c.cyc.wrapping_add(v.total_cyc);
                c.entries = c
                    .entries
                    .wrapping_add(v.free_entries.wrapping_add(v.step_entries));
                c.steps = c.steps.wrapping_add(v.step_entries);
                c.calls = c.calls.wrapping_add(v.calls);
                c.stepcyc = c.stepcyc.wrapping_add(v.step_cyc);
                c.freecyc = c.freecyc.wrapping_add(v.free_cyc);
                c.stephw = c.stephw.wrapping_add(v.step_hw_cyc);
                let l = &mut c.land;
                l.ovf = l.ovf.wrapping_add(v.ovf);
                l.skid_sum = l.skid_sum.wrapping_add(v.skid_sum);
                l.skid_max = l.skid_max.max(v.skid_max);
                for (h, x) in l.skid_hist.iter_mut().zip(v.skid_hist) {
                    *h = h.wrapping_add(x);
                }
                l.landings = l.landings.wrapping_add(v.landings);
                l.land_rem = l.land_rem.wrapping_add(v.land_rem);
                l.flat = l.flat.wrapping_add(v.flat_steps);
                l.exit_ticks = l.exit_ticks.wrapping_add(v.exit_ticks);
                l.late_sum = l.late_sum.wrapping_add(v.late_sum);
            }
            if f.tsc_khz != 0 {
                let us = |x: u64| x.wrapping_mul(1000) / f.tsc_khz;
                c.cyc = us(c.cyc);
                c.stepcyc = us(c.stepcyc);
                c.freecyc = us(c.freecyc);
                c.stephw = us(c.stephw);
            }
        }
        c
    }

    /// `ph_delta`: the counters' change between `a` and `z` as PHASES key=value pairs.
    fn ph_delta(&mut self, pre: &str, a: &PhCtr, z: &PhCtr) {
        let d = |x: u64, y: u64| y.wrapping_sub(x);
        let s = format!(
            " {pre}_exits={} {pre}_branches={} {pre}_ticks={} {pre}_vtsc={} {pre}_vmx_s={:.3} {pre}_entries={} {pre}_steps={} {pre}_runcalls={} {pre}_step_s={:.3} {pre}_step_hw_s={:.3} {pre}_free_s={:.3} {pre}_rdtsc={} {pre}_diskreq={}",
            d(a.exits, z.exits),
            d(a.branches, z.branches),
            d(a.ticks, z.ticks),
            d(a.vtsc, z.vtsc),
            d(a.cyc, z.cyc) as f64 / 1e6,
            d(a.entries, z.entries),
            d(a.steps, z.steps),
            d(a.calls, z.calls),
            d(a.stepcyc, z.stepcyc) as f64 / 1e6,
            d(a.stephw, z.stephw) as f64 / 1e6,
            d(a.freecyc, z.freecyc) as f64 / 1e6,
            d(a.rdtsc, z.rdtsc),
            d(a.dreq, z.dreq)
        );
        self.ph_extra.push_str(&s);
        // Milestone 476 (tentative number): the landings (the skid's maximum is the VM's so far)
        let (la, lz) = (&a.land, &z.land);
        let hist: Vec<String> = la
            .skid_hist
            .iter()
            .zip(lz.skid_hist)
            .map(|(x, y)| d(*x, y).to_string())
            .collect();
        let s = format!(
            " {pre}_ovf={} {pre}_skid_sum={} {pre}_skid_max={} {pre}_skid_hist={} {pre}_landings={} {pre}_land_rem={} {pre}_flat_steps={} {pre}_hops={} {pre}_over={} {pre}_exit_ticks={} {pre}_late_sum={}",
            d(la.ovf, lz.ovf),
            d(la.skid_sum, lz.skid_sum),
            lz.skid_max,
            hist.join(","),
            d(la.landings, lz.landings),
            d(la.land_rem, lz.land_rem),
            d(la.flat, lz.flat),
            d(la.hops, lz.hops),
            d(la.over, lz.over),
            d(la.exit_ticks, lz.exit_ticks),
            d(la.late_sum, lz.late_sum)
        );
        self.ph_extra.push_str(&s);
    }

    /// `ph_diff` (HVX_EXPLORE_DIRTY): blocks of `cur` that differ from the saved `sv`.
    fn ph_diff(&mut self, pre: &str, sv: &Pages, cur: &[u8]) {
        let t = now();
        let (n, diff, nz, curnz) = sv.diff(cur);
        self.ph_extra.push_str(&format!(
            " {pre}_pages={n} {pre}_dirty={diff} {pre}_nonzero_before={nz} {pre}_nonzero_after={curnz}"
        ));
        self.ph[Ph::Dirty as usize] += now() - t;
    }

    /// `ph_zskip` (HVX_EXPLORE_ZSKIP): hash guest RAM with and without the zero-page shortcut.
    fn ph_zskip(&mut self, b: &Boot) {
        if !self.o.zskip {
            return;
        }
        let t1 = now();
        let h1 = fnv(BASIS, b.vm().mem());
        let t2 = now();
        let h2 = fnv_zskip(BASIS, b.vm().mem());
        let t3 = now();
        self.ph_extra.push_str(&format!(
            " zskip_same={} fnv_ram_s={:.3} fnv_zskip_ram_s={:.3}",
            (h1 == h2) as i32,
            t2 - t1,
            t3 - t2
        ));
        self.ph[Ph::Dirty as usize] += t3 - t1;
    }

    /// The S0 snapshot a recovery restores (the host's).
    fn s0_ref(&self) -> Option<&Snap> {
        let i = self.ctl_find("S0")?;
        self.snaps[i].as_ref().map(|c| &c.sn)
    }

    // ---- coverage tracing (crate::pt) ----

    /// `pt_arm`: trace this (workload) VM from here on.
    fn pt_arm(&mut self, b: &Boot) {
        let Some(p) = &self.pt else { return };
        let mut pc = hvx_pt_config {
            buf_mib: p.mib,
            flags: HVX_PT_USER | HVX_PT_NORETCOMP,
            lo: p.lo,
            hi: p.hi,
            ..Default::default()
        };
        if let Err(e) = b.vm().io(HVX_SET_PT, &mut pc) {
            diag!(self, "HVX_SET_PT: {e}");
        }
    }

    /// `pt_collect`: read this VM's trace and decode it into `<cov>/<tag>.edges` and
    /// `<tag>.stats` (or hand it to the external decoder).
    fn pt_collect(&mut self, b: &Boot, tag: &str) {
        let Some(p) = &self.pt else { return };
        let stats = p.cov.join(format!("{tag}.stats"));
        let mut ps = hvx_pt_status::default();
        if let Err(e) = b.vm().io(HVX_GET_PT, &mut ps) {
            diag!(self, "HVX_GET_PT: {e}");
            return;
        }
        if ps.saved != 0 {
            // HVX_SET_PT failed (ENOMEM on a busy host): this VM has no trace of its own and the
            // module returned the last freed one, which may be another process's: never decode it
            let _ = std::fs::write(&stats, "no_trace=1\n");
            return;
        }
        let mut buf = vec![0u8; ps.bytes as usize];
        if ps.bytes != 0 {
            let mut rq = hvx_pt_read {
                offset: 0,
                len: ps.bytes,
                addr: buf.as_mut_ptr() as u64,
            };
            if let Err(e) = b.vm().io(HVX_READ_PT, &mut rq) {
                diag!(self, "HVX_READ_PT: {e}");
                return;
            }
        }
        let truncated = (ps.bytes != 0 && ps.bytes >= ps.buf_bytes) as i32;
        let raw = p.cov.join(format!("{tag}.pt"));
        if let Some(dec) = p.ptmulti.clone() {
            // whole-system: save the trace and run "<decoder> <trace> <dir> <name>=<elf> ..."
            let _ = std::fs::write(&raw, &buf);
            let dir = p.cov.join(tag);
            let _ = std::fs::create_dir(&dir);
            let (bin, rest) = match dec.find(' ') {
                Some(i) => (&dec[..i], &dec[i..]),
                None => (dec.as_str(), ""),
            };
            let cmd = format!(
                "{bin} {} {}{rest} > {}/ptmulti.log 2>&1",
                raw.display(),
                dir.display(),
                dir.display()
            );
            let t0 = now();
            let rc = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(&cmd)
                .status()
                .map(|s| {
                    use std::os::unix::process::ExitStatusExt;
                    s.into_raw()
                })
                .unwrap_or(-1);
            let _ = std::fs::write(
                &stats,
                format!(
                    "trace_bytes={} truncated={truncated} ptmulti_rc={rc} decode_secs={:.2}\n",
                    ps.bytes,
                    now() - t0
                ),
            );
            if !p.save {
                let _ = std::fs::remove_file(&raw);
            }
            return;
        }
        if p.save {
            let _ = std::fs::write(&raw, &buf);
        }
        let t0 = now();
        let edges = p.cov.join(format!("{tag}.edges"));
        let (n, errs) = match &p.elf {
            Some(elf) => crate::pt::decode(&buf, elf, &edges, &mut self.diag),
            // ranges without a decoder program: hvx_explore decoded them against the ELF regions
            // it had, which were none
            None => crate::pt::decode(
                &buf,
                &crate::pt::Elf {
                    regions: Vec::new(),
                    lo: 0,
                    hi: 0,
                },
                &edges,
                &mut self.diag,
            ),
        };
        let _ = std::fs::write(
            &stats,
            format!(
                "trace_bytes={} truncated={truncated} edges={n} decode_errors={errs} decode_secs={:.2}\n",
                ps.bytes,
                now() - t0
            ),
        );
    }

    // ---- the console ----

    fn console_fetch(&mut self, b: &Boot) -> Result<(), ()> {
        let mut tries = 0u32;
        loop {
            let mut got = b.vm().get_console(&mut self.con);
            if got.is_ok() && !self.sim_dropped {
                if let Some(m) = &self.o.sim_drain_drop {
                    let n = (self.con.len as usize).min(HVX_CONSOLE_SZ);
                    if find(&self.con.buf[..n], m.as_bytes()).is_some() {
                        self.sim_dropped = true;
                        got = Err(std::io::Error::from_raw_os_error(libc::ENOMEM));
                        diag!(self, "hvx_stack_verify: HVX_SIM_DRAIN_DROP: dropped the read that first shows \"{m}\"");
                    }
                }
            }
            match got {
                Ok(()) => return Ok(()),
                Err(e) => {
                    if self.o.drain_no_retry {
                        return Err(());
                    }
                    if tries == 0 || tries.is_multiple_of(1000) {
                        diag!(
                            self,
                            "hvx_stack_verify: HVX_GET_CONSOLE failed ({e}), retrying"
                        );
                    }
                    if tries >= 10000 {
                        diag!(
                            self,
                            "hvx_stack_verify: HVX_GET_CONSOLE still failing after {tries} tries"
                        );
                        return Err(());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            tries += 1;
        }
    }

    /// `console_drain`. Err: the console cannot be read (the C engine exits with status 3).
    fn console_drain(&mut self, b: &mut Boot) -> Result<(), ()> {
        if self.console_fetch(b).is_err() {
            if self.o.drain_no_retry {
                return Ok(());
            }
            diag!(
                self,
                "hvx_stack_verify: cannot read the guest console; giving up"
            );
            return Err(());
        }
        if self.con.len as usize >= HVX_CONSOLE_SZ && !b.console_full {
            // the module keeps the first HVX_CONSOLE_SZ bytes of a VM's console and counts no
            // more (hvx.c stops at the size): a full buffer says that later lines (history and
            // assertion records too) are lost, once
            b.console_full = true;
            diag!(self, "{}", console_full_note(HVX_CONSOLE_SZ));
        }
        let modlen = (self.con.len as usize).min(HVX_CONSOLE_SZ);
        if modlen <= b.drained {
            return Ok(());
        }
        let mut add = modlen - b.drained;
        if b.ulen() + add > UBUF_CAP {
            add = UBUF_CAP - b.ulen();
        }
        b.ubuf
            .extend_from_slice(&self.con.buf[b.drained..b.drained + add]);
        b.drained = modlen;
        Ok(())
    }

    fn console_rebase(&mut self, b: &mut Boot) -> Result<(), ()> {
        if self.console_fetch(b).is_err() {
            if self.o.drain_no_retry {
                return Ok(());
            }
            diag!(
                self,
                "hvx_stack_verify: cannot read the guest console; giving up"
            );
            return Err(());
        }
        b.drained = (self.con.len as usize).min(HVX_CONSOLE_SZ);
        b.console_full = false;
        Ok(())
    }

    /// M138: take the committed host-call records into `pbuf`; the first one makes the port
    /// the agent's channel. Err: the port cannot be read.
    fn hc_drain(&mut self, b: &mut Boot) -> Result<(), ()> {
        if !b.vm().hc {
            return Ok(());
        }
        let n0 = b.pbuf.len();
        let mut add = Vec::new();
        if let Err(e) = b.vm().hc_get(&mut add) {
            diag!(self, "HVX_HC_GET: {e}");
            return Err(());
        }
        if b.pbuf.len() + add.len() > PBUF_CAP {
            add.truncate(PBUF_CAP.saturating_sub(b.pbuf.len()));
            if !b.pbuf_full {
                b.pbuf_full = true;
                diag!(
                    self,
                    "hvx: agent lines full: the agent wrote more than {PBUF_CAP} bytes of lines \
                     through the host-call port in this boot; later lines are lost, and the run \
                     ends with an ERROR"
                );
            }
        }
        b.pbuf.extend_from_slice(&add);
        if b.pbuf.len() > n0 {
            b.hc_active = true;
        }
        Ok(())
    }

    fn save_console(&self, b: &Boot, from: usize, tag: &str, suffix: &str) {
        let path = self.outdir.join(format!("{tag}{suffix}.log"));
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            if b.ulen() > from {
                let _ = f.write_all(&b.ubuf[from..]);
            }
        }
        if b.console_full {
            // Milestone 368: the host's note that this console was cut (no hash covers it)
            let _ = std::fs::write(
                self.outdir
                    .join(format!("{tag}{suffix}{CONSOLE_CUT_SUFFIX}")),
                console_full_note(HVX_CONSOLE_SZ),
            );
        }
    }

    // ---- fingerprints ----

    fn get_snap(&mut self, b: &Boot) -> Option<Box<hvx_snapshot>> {
        let mut s = hvx_snapshot::zeroed_box();
        match b.vm().get_snapshot(&mut s) {
            Ok(()) => Some(s),
            Err(e) => {
                diag!(self, "HVX_GET_SNAPSHOT: {e}");
                None
            }
        }
    }

    fn fnv_smp(&mut self, mut h: u64, b: &Boot) -> u64 {
        let vm = b.vm();
        h = fnv(h, b"hvx-smp-v1");
        let mut s = hvx_snapshot::zeroed_box();
        for i in 1..self.o.vcpus {
            *s = hvx_snapshot::zeroed();
            if vm.set_vcpu(i).is_err() || vm.get_snapshot(&mut s).is_err() {
                let _ = vm.set_vcpu(0);
                return 0;
            }
            h = fnv_snapshot(h, &s);
        }
        let mut c = hvx_sched::zeroed_box();
        if vm.set_vcpu(0).is_err() || vm.io(HVX_GET_SCHED, &mut *c).is_err() {
            return 0;
        }
        fnv_sched_state(h, &c, self.o.vcpus as usize)
    }

    /// `fingerprint`: console + snapshot (+ other vCPUs) + all RAM + the data partition.
    fn fingerprint(&mut self, b: &Boot) -> u64 {
        let Some(s) = self.get_snap(b) else {
            return 0;
        };
        // Milestone 476 (tentative number): with the ticks at the guest's exits, the module lands
        // the remaining ticks with a closer margin; a tick it could not land exactly (an
        // overflow skid above the margin) makes the run one that may not repeat: say so
        if self.e.exit_tick {
            let mut pm = hvx_pmu::default();
            if b.vm().io(HVX_GET_PMU, &mut pm).is_ok() && pm.overshoots != 0 {
                diag!(
                    self,
                    "hydo-hvx: {} ticks of the branch clock overshot their landing; this run may not repeat",
                    pm.overshoots
                );
            }
        }
        let mut h = fnv(BASIS, b"hvx-stack-state-v2");
        h = fnv(h, &(b.ulen() as u64).to_le_bytes());
        h = fnv(h, &b.ubuf);
        h = fnv_snapshot(h, &s);
        if self.o.vcpus > 1 {
            h = self.fnv_smp(h, b);
        }
        h = fnv(h, &self.e.mem_size.to_le_bytes());
        h = if self.e.ram_tree {
            // Milestone 470 (an image of the fingerprint epoch 9): the tree of page hashes on
            // several threads, the Mac and KVM engines' scheme since the epoch 4
            crate::ramtree::hash_bytes_zskip(h, b.vm().mem(), crate::ramtree::threads())
        } else {
            fnv_zskip(h, b.vm().mem())
        };
        h = fnv(h, &(b.p2_len as u64).to_le_bytes());
        h = fnv_zskip_present(h, b.p2(), b.p2_present().as_deref());
        // M138: an agent on the host-call port: its records and the port's buffers too (a VM
        // whose agent never used the port has the fingerprint it always had)
        if b.hc_active {
            h = fnv(h, b"hvx-hostcall-v1");
            h = fnv(h, &(b.pbuf.len() as u64).to_le_bytes());
            h = fnv(h, &b.pbuf);
            if let Ok((st, bytes)) = b.vm().hc_state() {
                h = fnv(h, &st.out_len.to_le_bytes());
                h = fnv(h, &st.out_done.to_le_bytes());
                h = fnv(h, &st.in_len.to_le_bytes());
                h = fnv(h, &st.flags.to_le_bytes());
                h = fnv(h, &bytes);
            }
        }
        // Milestone 470: the CMOS clock's index and bytes (a VM without the clock: nothing, as
        // before)
        if b.vm().cmos {
            if let Ok(c) = b.vm().cmos_state() {
                h = fnv(h, b"hvx-cmos-v1");
                h = fnv(h, &c.index.to_le_bytes());
                h = fnv(h, &c.ram);
            }
        }
        h
    }

    fn dump_state(&mut self, b: &Boot, tag: &str, phase: &str) {
        let Some(dir) = self.o.dump.clone() else {
            return;
        };
        if b.vm.is_none() {
            return;
        }
        let Some(s) = self.get_snap(b) else {
            return;
        };
        diag!(
            self,
            "SUBFP {tag} {phase} ulen={} con={:016x} snap={:016x} ram={:016x} disk={:016x}",
            b.ulen(),
            fnv(BASIS, &b.ubuf),
            fnv_snapshot(BASIS, &s),
            fnv_zskip(BASIS, b.vm().mem()),
            fnv_zskip(BASIS, b.p2())
        );
        if !self.o.dump_hashonly {
            let w = |ext: &str, d: &[u8]| {
                let _ = std::fs::write(Path::new(&dir).join(format!("{tag}.{phase}.{ext}")), d);
            };
            w("con", &b.ubuf);
            w("snap", s.as_bytes());
            w("ram", b.vm().mem());
            w("disk", b.p2());
        }
    }

    // ---- snapshots ----

    fn snap_take(&mut self, b: &Boot) -> Option<Snap> {
        let s = self.get_snap(b)?;
        let smp = if self.o.vcpus > 1 {
            let vm = b.vm();
            let mut v = Vec::new();
            for i in 1..self.o.vcpus {
                let mut x = hvx_snapshot::zeroed_box();
                if vm.set_vcpu(i).is_err() || vm.get_snapshot(&mut x).is_err() {
                    diag!(self, "HVX_GET_SNAPSHOT (vCPU): failed");
                    let _ = vm.set_vcpu(0);
                    return None;
                }
                v.push(*x);
            }
            let mut sch = hvx_sched::zeroed_box();
            if vm.set_vcpu(0).is_err() || vm.io(HVX_GET_SCHED, &mut *sch).is_err() {
                diag!(self, "HVX_GET_SCHED: failed");
                return None;
            }
            Some(Smp { v, sch })
        } else {
            None
        };
        let ram = Pages::store(b.vm().mem());
        let rw = b.p2_store();
        let mut unsync = vec![0u8; unsync_bytes(HVX_UNSYNC_MAX) as usize];
        let mut io = hvx_unsync_io {
            addr: unsync.as_mut_ptr() as u64,
            len: unsync.len() as u64,
            n: 0,
            pad: 0,
        };
        if let Err(e) = b.vm().io(HVX_GET_UNSYNC, &mut io) {
            diag!(self, "HVX_GET_UNSYNC: {e}");
            return None;
        }
        unsync.truncate(unsync_bytes(io.n as u64) as usize);
        let hc = if b.vm().hc {
            match b.vm().hc_state() {
                Ok(x) => Some(x),
                Err(e) => {
                    diag!(self, "HVX_HC_GET_STATE: {e}");
                    return None;
                }
            }
        } else {
            None
        };
        let cmos = if b.vm().cmos {
            match b.vm().cmos_state() {
                Ok(c) => Some(c),
                Err(e) => {
                    diag!(self, "HVX_GET_CMOS: {e}");
                    return None;
                }
            }
        } else {
            None
        };
        Some(Snap {
            s,
            smp,
            ram,
            rw,
            con: b.ubuf.clone(),
            unsync,
            unsync_n: io.n,
            pcon: b.pbuf.clone(),
            hc_active: b.hc_active,
            hc,
            hc_staged: b.hc_staged.get(),
            cmos,
            id: next_snap_id(),
        })
    }

    /// `snap_restore` into a fresh VM; `rw` replaces the snapshot's data partition. A VM from the
    /// reuse pool (M138) is reset in place first and gets only the pages that may differ.
    fn snap_restore(&mut self, b: &mut Boot, sn: &Snap, rw: Option<&Pages>) -> Result<(), ()> {
        let prev = b.tgt.take();
        let dirty = if std::mem::take(&mut b.reused) {
            Some(self.reuse_reset(b)?)
        } else {
            None
        };
        if let Err(e) = b.vm().set_snapshot(&sn.s) {
            diag!(self, "HVX_SET_SNAPSHOT: {e}");
            return Err(());
        }
        if let Some(smp) = &sn.smp {
            let vm = b.vm();
            for (k, v) in smp.v.iter().enumerate() {
                if vm.set_vcpu(k as u32 + 1).is_err() || vm.set_snapshot(v).is_err() {
                    let _ = vm.set_vcpu(0);
                    diag!(self, "HVX_SET_SNAPSHOT (vCPU): failed");
                    return Err(());
                }
            }
            let mut sch = *smp.sch;
            if vm.set_vcpu(0).is_err() || vm.io(HVX_SET_SCHED, &mut sch).is_err() {
                diag!(self, "HVX_SET_SCHED: failed");
                return Err(());
            }
        } else if self.o.vcpus > 1 {
            diag!(self, "smp_set: no scheduler state");
            return Err(());
        }
        let rwp = rw.unwrap_or(&sn.rw);
        let rw_id = if rw.is_none() { Some(sn.id) } else { None };
        let mut reuse_n = (0u64, 0u64);
        match (&dirty, &prev) {
            (Some((dram, _)), Some(pv)) => {
                let tpl = self.fresh_tpl.as_ref();
                let mem = b.vm.as_mut().expect("a VM").mem_mut();
                reuse_n.0 = restore_ram(mem, sn, tpl, pv, dram);
            }
            _ => sn
                .ram
                .load_into_zero(b.vm.as_mut().expect("a VM").mem_mut()),
        }
        match (&dirty, &prev) {
            (Some((_, ddisk)), Some(pv)) => {
                let e = self.e.clone();
                let (p2o, p2l) = (b.p2_off, b.p2_len);
                let disk = b.vm.as_mut().expect("a VM").disk_mut();
                reuse_n.1 = restore_disk(disk, e.base.bytes(), p2o, p2l, rwp, rw_id, pv, ddisk);
            }
            _ => rwp.load_into_zero(b.p2_mut()),
        }
        if dirty.is_some() {
            if self.o.phases {
                self.ph_extra.push_str(&format!(
                    " reuse_ram={} reuse_disk={}",
                    reuse_n.0, reuse_n.1
                ));
            }
            if self.o.check_reset {
                let tpl = self.fresh_tpl.as_ref();
                if let Some(m) = check_restored(b.vm(), sn, tpl, self.e.base.bytes(), b.p2_off, rwp)
                {
                    diag!(self, "hydo-hvx: HYDO_HVX_CHECK_RESET: {m}");
                    return Err(());
                }
            }
        }
        b.ubuf.clear();
        b.ubuf.extend_from_slice(&sn.con);
        self.console_rebase(b)?;
        b.pbuf.clear();
        b.pbuf.extend_from_slice(&sn.pcon);
        b.pbuf_full = false;
        b.hc_active = sn.hc_active;
        b.hc_staged.set(sn.hc_staged);
        if b.vm().hc {
            let (st, bytes) = match &sn.hc {
                Some((st, bytes)) => (*st, bytes.as_slice()),
                None => (hvx_hc_state::default(), &[][..]),
            };
            if let Err(e) = b.vm().hc_set_state(&st, bytes) {
                diag!(self, "HVX_HC_SET_STATE: {e}");
                return Err(());
            }
        }
        // Milestone 470: the CMOS clock's index and bytes (a snapshot of a VM without the clock
        // has none: the VM keeps the start values its make or reset gave)
        if let (true, Some(c)) = (b.vm().cmos, &sn.cmos) {
            if let Err(e) = b.vm().cmos_set_state(c) {
                diag!(self, "HVX_SET_CMOS: {e}");
                return Err(());
            }
        }
        let mut io = hvx_unsync_io {
            addr: sn.unsync.as_ptr() as u64,
            len: unsync_bytes(sn.unsync_n as u64),
            n: sn.unsync_n,
            pad: 0,
        };
        if self.o.no_unsync {
            io.n = 0;
            io.len = 0;
        }
        if let Err(e) = b.vm().io(HVX_SET_UNSYNC, &mut io) {
            diag!(self, "HVX_SET_UNSYNC: {e}");
            return Err(());
        }
        if self.reuse_on && b.vm().dl {
            b.tgt = Some(Tgt {
                ram_id: sn.id,
                ram_idx: sn.ram.idx().to_vec(),
                rw_id,
                rw_idx: rwp.idx().to_vec(),
            });
        }
        Ok(())
    }

    fn fresh_restore(&mut self, sn: &Snap) -> Option<Boot> {
        let t = self.pt();
        let mut b = self.vm_for(sn.id)?;
        self.padd(Ph::Fresh, t);
        let t = self.pt();
        if self.snap_restore(&mut b, sn, None).is_err() {
            self.teardown(&mut b);
            return None;
        }
        self.padd(Ph::RSnap, t);
        Some(b)
    }

    // ---- input and the disk fault ----

    fn put_bytes(&mut self, b: &Boot, p: &[u8]) -> Result<(), ()> {
        for c in p.chunks(HVX_INPUT_MAX) {
            let mut inp = hvx_input {
                len: c.len() as u32,
                buf: [0; HVX_INPUT_MAX],
            };
            inp.buf[..c.len()].copy_from_slice(c);
            if let Err(e) = b.vm().io(HVX_PUT_INPUT, &mut inp) {
                diag!(self, "HVX_PUT_INPUT: {e}");
                return Err(());
            }
        }
        Ok(())
    }

    fn set_fault(&mut self, b: &Boot, seed: u64, classes: u32, prob: u32) -> Result<(), ()> {
        let mut f = hvx_fault {
            seed,
            classes,
            probability: prob,
            ..Default::default()
        };
        if let Err(e) = b.vm().io(HVX_SET_FAULT, &mut f) {
            diag!(self, "HVX_SET_FAULT: {e}");
            return Err(());
        }
        Ok(())
    }

    // ---- lock-step control ----

    fn ctl_icount(&mut self, b: &Boot) -> u64 {
        let mut s = hvx_snapshot::zeroed_box();
        if b.vm().get_snapshot(&mut s).is_ok() {
            s.icount
        } else {
            0
        }
    }

    fn ctl_begin(&mut self, tag: &str) {
        self.c = Ctl::zero();
        let mut t = tag.to_string();
        ccap(&mut t, 64);
        self.c.tag = t;
        self.c.on = true;
        self.c.start = 1;
        self.c.phase = "workload";
    }

    fn ctl_type(&mut self, b: &Boot, i: usize, print: bool) {
        let retype = self.c.k.s[i].state == SendState::Retype;
        let buf = self.c.k.s[i].buf.clone();
        if b.hc_active {
            // M138: the bytes go to the port, and one byte on the serial input wakes the agent;
            // a retype after a restore only rings again (the snapshot kept the staged bytes)
            if !retype {
                // M261: never a line cut by the agent's last 4-byte read (`hc_pad`)
                let pad = self.hc_pad_now(b);
                let mut put = vec![b'\n'; pad];
                put.extend_from_slice(&buf);
                match b.vm().hc_put(&put) {
                    Ok(()) => b
                        .hc_staged
                        .set(b.hc_staged.get().wrapping_add(put.len() as u32)),
                    Err(e) => diag!(self, "HVX_HC_PUT: {e}"),
                }
            }
            let _ = self.put_bytes(b, &[HC_DOORBELL]);
        } else {
            let _ = self.put_bytes(b, &buf);
        }
        let at = self.c.at;
        let s = &mut self.c.k.s[i];
        s.state = SendState::Typed;
        if !retype {
            s.sent = at;
            let len = s.buf.len() as u32;
            let k = &mut self.c.k;
            k.ntyped += 1;
            k.inh = fnv(if k.inh != 0 { k.inh } else { BASIS }, &at.to_le_bytes());
            k.inh = fnv(k.inh, &len.to_le_bytes());
            k.inh = fnv(k.inh, &buf);
        }
        if print {
            let m = EngineMsg::Sent {
                tag: self.c.tag.clone(),
                sent: Sent {
                    id: self.c.k.s[i].id,
                    at,
                    retype,
                },
            };
            self.emit(m);
        }
    }

    /// M261: `hc_pad` for a put at this stop: the unread staged bytes (HVX_HC_GET_STATE) and,
    /// when the guest has read none of them since the last put, whether a vCPU has just read
    /// their count. Leaves `b.hc_staged` at the unread bytes; the put adds its own.
    fn hc_pad_now(&mut self, b: &Boot) -> usize {
        let unread = match b.vm().hc_state() {
            Ok((st, _)) => st.in_len,
            Err(e) => {
                diag!(self, "HVX_HC_GET_STATE: {e}");
                b.hc_staged.set(0);
                return 0;
            }
        };
        let staged = b.hc_staged.replace(unread);
        let count_read = unread == staged && hc_pad(unread, staged, true) > 0 && {
            let vm = b.vm();
            let mut seen = false;
            for i in 0..self.o.vcpus.max(1) {
                let mut r = hvx_regs::default();
                if (self.o.vcpus > 1 && vm.set_vcpu(i).is_err())
                    || vm.io(HVX_GET_REGS, &mut r).is_err()
                {
                    break;
                }
                if hc_count_just_read(&r, unread) {
                    seen = true;
                    break;
                }
            }
            if self.o.vcpus > 1 {
                let _ = vm.set_vcpu(0);
            }
            seen
        };
        hc_pad(unread, staged, count_read)
    }

    fn ctl_deliver(&mut self, b: &Boot, print: bool) -> usize {
        let mut n = 0;
        self.c.k.settle();
        for i in self.c.k.lo..self.c.k.s.len() {
            if self.c.k.s[i].state == SendState::Retype {
                self.ctl_type(b, i, print);
                n += 1;
            }
        }
        loop {
            let mut best: Option<usize> = None;
            let lo = self.c.k.lo;
            for (i, s) in self.c.k.open().iter().enumerate() {
                let i = lo + i;
                if s.state != SendState::Pending || s.at > self.c.at {
                    continue;
                }
                match best {
                    None => best = Some(i),
                    Some(j) => {
                        let bs = &self.c.k.s[j];
                        if s.at < bs.at || (s.at == bs.at && s.id < bs.id) {
                            best = Some(i);
                        }
                    }
                }
            }
            match best {
                None => return n,
                Some(i) => {
                    self.ctl_type(b, i, print);
                    n += 1;
                }
            }
        }
    }

    fn ctl_due(&self) -> bool {
        self.c.k.open().iter().any(|s| {
            s.state == SendState::Retype || (s.state == SendState::Pending && s.at <= self.c.at)
        })
    }

    fn ctl_cap(&self) -> u64 {
        let mut cap = 0u64;
        for s in self.c.k.open() {
            if s.state != SendState::Pending || s.at <= self.c.at {
                continue;
            }
            let c = ((s.at - self.c.at) / 2048).max(1);
            if cap == 0 || c < cap {
                cap = c;
            }
        }
        cap
    }

    fn ctl_drop_pending(&mut self) {
        for i in 0..self.c.k.s.len() {
            let st = self.c.k.s[i].state;
            if st == SendState::Pending || st == SendState::Retype {
                self.c.k.s[i].state = SendState::Acked;
                let m = EngineMsg::Drop {
                    tag: self.c.tag.clone(),
                    id: self.c.k.s[i].id,
                };
                self.emit(m);
            }
        }
    }

    fn ctl_find(&self, name: &str) -> Option<usize> {
        self.snaps
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.name == name))
    }

    /// SNAP: the snapshot `name` at this stop (`retype`: take it with unacknowledged sends, which
    /// a RESUME types again).
    fn ctl_snap_cmd(&mut self, b: &Boot, name: &str, retype: bool) {
        let refuse = |me: &mut Core, why: String| me.emit(EngineMsg::Answer(Answer::Refused(why)));
        // the text engine read the name as a word of at most 63 bytes
        if name.is_empty() || name.len() > 63 || name.contains(|c: char| c.is_ascii_whitespace()) {
            return refuse(self, "snap bad request".into());
        }
        let name = name.to_string();
        let phase = self.c.phase;
        if phase != "workload" && phase != "boot" {
            return refuse(
                self,
                format!("snap {name} only in the workload or boot phase"),
            );
        }
        let s = &self.c.sc;
        if phase != "boot" && (s.tj_on || s.xt_on || s.pp != 0 || s.pptsc != 0 || s.q_on || s.cf_on)
        {
            return refuse(self, format!("snap {name} not for tj/xt/pp/q/cf schedules"));
        }
        if self.c.wdone != 0 {
            return refuse(self, format!("snap {name} after DISKOFF/CUT"));
        }
        let ids: Vec<u64> = self
            .c
            .k
            .s
            .iter()
            .filter(|s| s.state == SendState::Typed)
            .map(|s| s.id)
            .collect();
        if !ids.is_empty() && !retype {
            return refuse(self, format!("snap {name} unacked={}", retype_text(&ids)));
        }
        let slot = match self.ctl_find(&name) {
            Some(i) => {
                self.snaps[i] = None;
                i
            }
            None => match self.snaps.iter().position(|s| s.is_none()) {
                Some(i) => i,
                None => {
                    return refuse(
                        self,
                        format!("snap {name} no free slot ({} names)", ctl::MAX_SNAPS),
                    );
                }
            },
        };
        let Some(sn) = self.snap_take(b) else {
            return refuse(self, format!("snap {name} snapshot failed"));
        };
        let mut k = self.c.k.clone();
        for s in &mut k.s {
            if s.state == SendState::Typed {
                s.state = SendState::Retype;
            }
        }
        k.lo = 0;
        let mut tjinfo = self.c.tjinfo.clone();
        ccap(&mut tjinfo, 160);
        self.snaps[slot] = Some(Box::new(CtlSnap {
            name: name.clone(),
            sn,
            sc: *self.c.sc,
            from: self.c.from,
            tjinfo,
            k,
        }));
        let at = self.c.at;
        self.emit(EngineMsg::Answer(Answer::Snap {
            name: name.clone(),
            at,
            retype: ids,
        }));
        if self.ctl_one && self.c.phase == "boot" && name == "S1" {
            self.c.boot_s1 = true;
        }
    }

    /// `HYDO_WORK_RECORD` (Milestone 237): one line of `<tag>.work.jsonl` for this stop, with the
    /// guest's retired conditional branches (the PMU branch clock's counter; 0 without that
    /// clock), its virtual TSC, the instruction clock (`at`) and the emulated RDTSCs.
    /// `hydo run` joins it with the control transcript by the stop's number (`perf:` in the
    /// manifest). The counters are only read, so the run is the same with and without it.
    fn work_record(&mut self, b: &Boot, why: &str) {
        if !self.o.work_record {
            return;
        }
        let c = self.ph_read(b);
        let line = format!(
            "{{\"at\":{},\"br\":{},\"n\":{},\"phase\":\"{}\",\"rdtsc\":{},\"tsc\":{},\"why\":\"{}\"}}\n",
            self.c.at, c.branches, self.c.k.nstop, self.c.phase, c.rdtsc, c.vtsc, why
        );
        let path = self.outdir.join(format!("{}.work.jsonl", self.c.tag));
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = f.write_all(line.as_bytes());
        }
    }

    /// Milestone 261: whether a `cf=` schedule's disk has lost power (its k-th flush came), read
    /// from the module at each stop of the workload until it has. A run without `cf=` reads
    /// nothing, so its stops are the stops they were.
    fn ctl_dark(&mut self, b: &Boot) -> bool {
        if self.c.phase != "workload" {
            return false;
        }
        if !self.c.dark && self.c.sc.cf_on && self.c.sc.cf != 0 {
            let mut fc = hvx_flushcut::default();
            if b.vm().io(HVX_GET_FLUSHCUT, &mut fc).is_ok() && fc.off != 0 {
                self.c.dark = true;
            }
        }
        self.c.dark
    }

    /// Milestone 467 (`HVX_EXPLORE_PHASES`): count a boot's stop, and at a stop that reports
    /// lines print where the boot stands: host seconds since the boot began, the instruction
    /// clock, the guest's virtual TSC, the run calls' and the host's seconds so far, and the
    /// first line (`BOOTSTOP`); then each other line (`BOOTLINE`).
    fn boot_prof_stop(&mut self, b: &Boot, evs: &[Event]) {
        let Some(bp) = self.bp.as_mut() else {
            return;
        };
        bp.stops += 1;
        if evs.is_empty() {
            return;
        }
        let (stops, host, snap) = (bp.stops, bp.host, bp.snap);
        let (kind, t0) = if bp.rec {
            ("REC", bp.t0)
        } else {
            ("BOOT", self.ph_t0)
        };
        let c = self.ph_read(b);
        let mut first = String::from_utf8_lossy(&evs[0].text).into_owned();
        ccap(&mut first, 121);
        diag!(
            self,
            "{kind}STOP t={:.3} at={} n={} vtsc={} run_ioctl={:.3} drain={:.3} host={:.3} snap={:.3} runcalls={} stops={} lines={} first={:?}",
            now() - t0,
            self.c.at,
            self.c.k.nstop.wrapping_add(1),
            c.vtsc,
            self.ph[Ph::RunIoctl as usize],
            self.ph[Ph::Drain as usize],
            host,
            snap,
            self.ph_calls,
            stops,
            evs.len(),
            first
        );
        for e in &evs[1..] {
            let mut l = String::from_utf8_lossy(&e.text).into_owned();
            ccap(&mut l, 121);
            diag!(self, "{kind}LINE {l:?}");
        }
    }

    /// Milestone 537 (tentative number): the guest kernel's `System.map` and `.btf` beside it
    /// (`<kernel>.System.map`, as the host's account reads them), parsed once per engine; the
    /// BTF in the kernel's image is kept after the first account
    /// ([`hydo_contracts::stacks::resources::read_keeping`]).
    fn kernel_syms(&mut self) -> &mut Result<hydo_contracts::stacks::Parsed, String> {
        let k = self.kernel.clone();
        self.kernel_syms.get_or_insert_with(|| {
            let beside = |ext: &str| {
                let mut p = k.as_os_str().to_owned();
                p.push(ext);
                PathBuf::from(p)
            };
            let map = beside(".System.map");
            let text = std::fs::read_to_string(&map).map_err(|e| {
                format!(
                    "the guest kernel's symbols are not beside it ({}: {e})",
                    map.display()
                )
            })?;
            let btf = std::fs::read(beside(".btf")).ok();
            hydo_contracts::stacks::Parsed::new(&text, btf.as_deref())
        })
    }

    /// Milestone 537 (tentative number), `HVX_EXPLORE_PHASES`: a profiled boot's mark (`BOOTEND`,
    /// `RECDUMP` ...) with the host seconds since the boot began.
    fn prof_mark(&mut self, what: &str, n: f64) {
        let Some(bp) = self.bp.as_ref() else {
            return;
        };
        let (kind, t0) = if bp.rec {
            ("REC", bp.t0)
        } else {
            ("BOOT", self.ph_t0)
        };
        diag!(self, "{kind}{what} t={:.3} n={n}", now() - t0);
    }

    /// `ctl_stop`: report, then serve the host's commands until CONT (false) or END or a closed
    /// link (true).
    ///
    /// Milestone 467: after `QUIET`, a stop that the cadence or a host call made, at which
    /// the guest wrote no complete line, no send was typed and the disk's power did not go, is
    /// not reported: it keeps its number (and its work record), and the run goes on without the
    /// host. The host promised that it would only continue there, so the run calls, the stops
    /// that are reported, their numbers, times and lines, and the guest are the same as with
    /// `CONT`. The first reported stop ends the promise; the host gives it again at each stop.
    fn ctl_stop(&mut self, b: &Boot, why: &str) -> bool {
        let mut p = self.c.k.evfrom;
        let mut evs = Vec::new();
        let first = p;
        for q in first..b.ulen() {
            if b.ubuf[q] != b'\n' {
                continue;
            }
            let mut e = q;
            if e > p && b.ubuf[e - 1] == b'\r' {
                e -= 1;
            }
            self.c.k.nev += 1;
            evs.push(Event {
                at: self.c.at,
                n: self.c.k.nev,
                text: b.ubuf[p..e].to_vec(),
            });
            p = q + 1;
        }
        // M138: the host-call records (one agent line each), after the console's lines
        let mut p2 = self.c.k.pevfrom;
        for q in self.c.k.pevfrom..b.pbuf.len() {
            if b.pbuf[q] != b'\n' {
                continue;
            }
            let mut e = q;
            if e > p2 && b.pbuf[e - 1] == b'\r' {
                e -= 1;
            }
            self.c.k.nev += 1;
            evs.push(Event {
                at: self.c.at,
                n: self.c.k.nev,
                text: b.pbuf[p2..e].to_vec(),
            });
            p2 = q + 1;
        }
        let quiet = self.c.quiet && evs.is_empty() && (why == "cadence" || why == "hostcall");
        if self.bp.is_some() {
            self.boot_prof_stop(b, &evs);
        }
        for event in evs {
            let tag = self.c.tag.clone();
            self.emit(EngineMsg::Event { tag, event });
        }
        self.c.k.evfrom = p;
        self.c.k.pevfrom = p2;
        let typed = self.ctl_deliver(b, true);
        self.c.k.nstop = self.c.k.nstop.wrapping_add(1);
        self.work_record(b, why);
        let dark = self.ctl_dark(b);
        if quiet && typed == 0 && !dark {
            if let Some(bp) = self.bp.as_mut() {
                bp.quiet += 1;
            }
            return false;
        }
        self.c.quiet = false;
        let stop = match (Phase::parse(self.c.phase), StopWhy::parse(why)) {
            (Some(phase), Some(why)) => EngineMsg::Stop {
                tag: self.c.tag.clone(),
                stop: Stop {
                    at: self.c.at,
                    n: self.c.k.nstop,
                    phase,
                    why,
                    dark,
                },
            },
            _ => EngineMsg::Other(format!(
                "STOP {} at={} n={} phase={} why={}",
                self.c.tag, self.c.at, self.c.k.nstop, self.c.phase, why
            )),
        };
        self.emit(stop);
        let refuse = |me: &mut Core, why: String| me.emit(EngineMsg::Answer(Answer::Refused(why)));
        loop {
            let tw = if self.bp.is_some() { now() } else { 0.0 };
            let c = self.port.command();
            if let Some(bp) = self.bp.as_mut() {
                bp.host += now() - tw;
            }
            let c = match c {
                Cmd::Closed => {
                    self.c.endv = "ERROR control channel closed".into();
                    return true;
                }
                Cmd::Bad(why) => {
                    refuse(self, why);
                    continue;
                }
                Cmd::Host(c) => c,
            };
            match c {
                HostCmd::Cont => return false,
                HostCmd::Quiet => {
                    self.c.quiet = true;
                    let at = self.c.at;
                    self.emit(EngineMsg::Answer(Answer::Quiet { at }));
                }
                HostCmd::End(v) => {
                    self.prof_mark("END", 0.0);
                    let mut v = v.unwrap_or_default();
                    ccap(&mut v, 256);
                    self.c.endv = v;
                    return true;
                }
                HostCmd::Send { at, bytes: buf } => {
                    let len = buf.len();
                    if len == 0 || len > ctl::SEND_MAX {
                        refuse(
                            self,
                            format!("send length {len} not in [1, {}]", ctl::SEND_MAX),
                        );
                        continue;
                    }
                    if self.c.k.s.len() >= ctl::MAX_SENDS {
                        refuse(self, hydo_engine_proto::too_many_sends(ctl::MAX_SENDS));
                        continue;
                    }
                    self.c.k.next_id += 1;
                    let id = self.c.k.next_id;
                    self.c.k.s.push(Send {
                        id,
                        at,
                        sent: 0,
                        state: SendState::Pending,
                        buf,
                    });
                    let a = if at <= self.c.at {
                        let i = self.c.k.s.len() - 1;
                        self.ctl_type(b, i, false);
                        SendAnswer::Typed { id, at: self.c.at }
                    } else {
                        SendAnswer::Queued { id, at }
                    };
                    self.emit(EngineMsg::Answer(Answer::Send(a)));
                }
                // the sends are in id order
                HostCmd::Ack(id) => match self.c.k.s.binary_search_by_key(&id, |s| s.id) {
                    Err(_) => refuse(self, format!("ack {id} unknown")),
                    Ok(i) => {
                        if self.c.k.s[i].state == SendState::Pending {
                            refuse(self, format!("ack {id} not typed yet"));
                        } else {
                            self.c.k.s[i].state = SendState::Acked;
                            // an acknowledged send is never typed again: its bytes can go
                            self.c.k.s[i].buf = Vec::new();
                            self.emit(EngineMsg::Answer(Answer::Ack(id)));
                        }
                    }
                },
                HostCmd::Snap { name, retype } => {
                    let t = if self.bp.is_some() { now() } else { 0.0 };
                    self.ctl_snap_cmd(b, &name, retype);
                    if let Some(bp) = self.bp.as_mut() {
                        bp.snap += now() - t;
                    }
                }
                // the state search's timing switch (docs/design/state-search.md) is built on
                // KVM only; hydo_engine::refusal refuses br= schedules for hvx before any VM
                HostCmd::Time(_) => refuse(self, "time not on hvx".into()),
                // Milestone 313: the block faults are the Mac and KVM engines'
                HostCmd::Disk(_) => refuse(self, "disk not on hvx".into()),
                // Milestone 511 (tentative number): the Mac engine's account read in the engine;
                // the host takes a DUMP here
                // Milestone 537 (tentative number): hvx reads the account itself too, instead
                // of a DUMP of guest RAM to a file that the host reads and deletes
                HostCmd::Resources(path) => {
                    let vcpus = self.o.vcpus;
                    let r = match self.kernel_syms() {
                        Ok(k) => crate::dump::resources(b.vm(), vcpus, k, &path),
                        Err(e) => Err(e.clone()),
                    };
                    match r {
                        Ok(bytes) => {
                            self.prof_mark("RESOURCES", bytes as f64);
                            let at = self.c.at;
                            self.emit(EngineMsg::Answer(Answer::Resources { at, bytes }));
                        }
                        Err(e) => refuse(self, format!("resources {e}")),
                    }
                }
                // Milestone 383 (docs/design/inspect-stacks.md): the stop's state for `hydo
                // inspect stacks`; it only reads the VM
                HostCmd::Dump(path) => match crate::dump::write(b.vm(), self.o.vcpus, &path) {
                    Ok(bytes) => {
                        self.prof_mark("DUMP", bytes as f64);
                        let at = self.c.at;
                        self.emit(EngineMsg::Answer(Answer::Dump { at, bytes }));
                    }
                    Err(e) => refuse(self, format!("dump {e}")),
                },
                HostCmd::Reboot => {
                    let sc = &self.c.sc;
                    let no = if self.c.phase != "workload" && self.c.phase != "recovery" {
                        Some("only in the workload and recovery phases".to_string())
                    } else if self.c.phase == "workload" && self.c.wdone != 0 {
                        Some("after DISKOFF/CUT".to_string())
                    } else if self.ctl_find("S0").is_none() {
                        Some("without a snapshot S0".to_string())
                    } else if self.c.reboots >= REBOOT_MAX {
                        Some(format!("more than {REBOOT_MAX} times in a run"))
                    } else if sc.cf_on
                        || sc.tj_on
                        || sc.xt_on
                        || sc.q_on
                        || sc.pp != 0
                        || sc.pptsc != 0
                    {
                        Some(
                            "with cf=, tick jitter, extra ticks, pp= or q= (not built on hvx)"
                                .into(),
                        )
                    } else {
                        None
                    };
                    if let Some(no) = no {
                        refuse(self, format!("reboot {no}"));
                        continue;
                    }
                    self.c.reboot = true;
                    let at = self.c.at;
                    self.emit(EngineMsg::Answer(Answer::Reboot { at }));
                    return false;
                }
                HostCmd::DiskOff | HostCmd::Cut => {
                    let cut = c == HostCmd::Cut;
                    let no = if self.c.phase != "workload" {
                        Some("only in the workload phase")
                    } else if self.c.wdone != 0 {
                        Some("after DISKOFF/CUT")
                    } else if cut && self.c.sc.cut {
                        Some("for a cf= schedule (its DISKOFF is the cut)")
                    } else if cut && self.ctl_find("S0").is_none() {
                        Some("without a snapshot S0")
                    } else {
                        None
                    };
                    if let Some(no) = no {
                        refuse(
                            self,
                            format!("{} {no}", if cut { "cut" } else { "diskoff" }),
                        );
                        continue;
                    }
                    self.c.wdone = 1;
                    self.c.cut = cut;
                    let at = self.c.at;
                    if cut {
                        self.emit(EngineMsg::Answer(Answer::Cut { at }));
                        return false;
                    }
                    let cut = self.c.sc.cut;
                    self.emit(EngineMsg::Answer(Answer::DiskOff(DiskOff { at, cut })));
                }
            }
        }
    }

    // ---- running ----

    /// One run call; Err on an ioctl error. Returns the exit reason (STEP reported as THROTTLE).
    fn run_call(&mut self, b: &Boot) -> Result<u32, ()> {
        let vm = b.vm();
        if self.c.on {
            let mut cap = self.ctl_cap();
            self.c.capped = cap != 0 && (self.budget == 0 || cap < self.budget);
            // M205: with several vCPUs the port's records are taken only when a run call returns
            // (run_until_any), so the call is ended often enough that the 64 KiB buffer cannot
            // fill in between (each 4-byte OUT is one exit). Such a return is a stop only when it
            // brought records, or at every HC_SMP_QUIET-th one: the cadence of the module's own
            // returns without the cap. No run with several vCPUs and the port gave a result before
            // M205, so this moves no recorded value.
            self.c.hc_capped = hc_smp_cap(self.o.vcpus, vm.hc, self.c.capped, cap, self.budget);
            if self.c.hc_capped {
                cap = HC_SMP_CAP;
                self.c.capped = true;
            }
            let mut c = hvx_run_ctl {
                max_insns: if self.c.capped { cap } else { self.budget },
                ..Default::default()
            };
            loop {
                match vm.io_once(HVX_RUNC, &mut c) {
                    Ok(()) => break,
                    Err(e) if e.raw_os_error() == Some(libc::EINTR) => continue,
                    Err(e) => {
                        diag!(self, "hvx_explore: HVX_RUNC: {e}");
                        return Err(());
                    }
                }
            }
            self.c.at = c.icount;
            return Ok(if c.reason == HVX_EXIT_STEP {
                HVX_EXIT_THROTTLE
            } else {
                c.reason
            });
        }
        if self.budget != 0 {
            let mut c = hvx_run_ctl {
                max_insns: self.budget,
                ..Default::default()
            };
            loop {
                match vm.io_once(HVX_RUNC, &mut c) {
                    Ok(()) => break,
                    Err(e) if e.raw_os_error() == Some(libc::EINTR) => continue,
                    Err(e) => {
                        diag!(self, "hvx_explore: HVX_RUNC: {e}");
                        return Err(());
                    }
                }
            }
            return Ok(if c.reason == HVX_EXIT_STEP {
                HVX_EXIT_THROTTLE
            } else {
                c.reason
            });
        }
        let mut ex = hvx_exit::default();
        loop {
            match vm.io_once(HVX_RUN, &mut ex) {
                Ok(()) => return Ok(ex.reason),
                Err(e) if e.raw_os_error() == Some(libc::EINTR) => continue,
                Err(e) => {
                    diag!(self, "hvx_explore: HVX_RUN: {e}");
                    return Err(());
                }
            }
        }
    }

    /// Milestone 491 (tentative number): [`phase_end`], with the words of the class of the
    /// phase's last exits when it ran out of its host time and the module recorded them
    /// (`TIMEOUT <phase> (the guest was busy)`, or `(no timer interrupt reached the guest:
    /// likely a hydo bug)`).
    fn timeout_words(&self, r: i32, phase: &str) -> String {
        let v = phase_end(r, phase);
        match (r, self.ew.class) {
            (-2, Some(c)) => format!("{v} {}", c.verdict_words()),
            _ => v,
        }
    }

    /// Milestone 491 (tentative number): the module's counters of `b`'s exit window, when its VM
    /// keeps them (HVX_VM_EXIT_WINDOW).
    fn ew_read(b: &Boot) -> Option<hvx_exitwin> {
        let vm = b.vm.as_ref()?;
        if !vm.ew {
            return None;
        }
        vm.exit_window(0, None).ok()
    }

    /// Milestone 491 (tentative number): the phase ran out of its host time. What the guest did
    /// in its last tenth goes to the diagnostics, as the Mac and KVM engines' summary of a used-up
    /// exit budget does (a line in words and a data line, `hydo_engine_proto::budget`), before
    /// the stop where the host reads the guest; its class goes into the verdict. Only reads.
    fn ew_end(&mut self, b: &Boot) {
        if !self.ew.on() {
            return;
        }
        let Some(vm) = b.vm.as_ref() else {
            return;
        };
        let mut ents = Vec::with_capacity(HVX_EXITWIN_N);
        let Ok(end) = vm.exit_window(self.ew.since(), Some(&mut ents)) else {
            return;
        };
        let Some(sum) = self.ew.summary(self.c.phase, &end, &ents) else {
            return;
        };
        diag!(self, "{}", sum.line(hydo_engine_proto::budget::HVX));
        diag!(self, "{}", sum.data_line(hydo_engine_proto::budget::HVX));
        self.ew.class = Some(sum.class());
    }

    /// [`phase_end`] of this run: a phase that ran out of host time with turns shorter than the
    /// VM's default ends with [`short_turn_end`]'s ERROR (Milestone 461, tentative number).
    fn phase_verdict(&self, r: i32, phase: &str) -> String {
        let sc = &*self.c.sc;
        if r == -2 && sc.q_on {
            let default_q = if self.q_old_quantum != 0 {
                self.q_old_quantum
            } else {
                SCHED_QUANTUM
            };
            if let Some(v) = short_turn_end(phase, self.o.wall_secs, self.o.vcpus, sc.q, default_q)
            {
                return v;
            }
        }
        self.timeout_words(r, phase)
    }

    /// `run_until_any` (the C engine's, without the shell images' console markers): -1 VM error,
    /// -2 wall limit, -3 the host ended the run, -4 the host took S1 in a `--control boot one`
    /// boot, -7 the host said DISKOFF or CUT, [`LINES_FULL`] the agent's lines filled
    /// [`PBUF_CAP`].
    fn run_until_any(&mut self, b: &mut Boot) -> i32 {
        loop {
            let r = self.run_until_boot(b);
            if r != -8 {
                return r;
            }
            if self.ctl_reboot(b).is_err() {
                return -1;
            }
        }
    }

    /// Milestone 263 (docs/design/devices.md): the guest shut down cleanly and the host asked for
    /// a reboot. The ended boot's fingerprint goes into the run's chain, its console is saved as
    /// `<tag>.boot<n>.log`, and the run goes on in a new VM restored from S0 with the disk's
    /// flushed bytes and the schedule's disk fault policy, in the workload phase.
    fn ctl_reboot(&mut self, b: &mut Boot) -> Result<(), ()> {
        self.c.reboots += 1;
        let n = self.c.reboots;
        let fp = self.fingerprint(b);
        self.c.rchain = Some(fnv(self.c.rchain.unwrap_or(BASIS), &fp.to_le_bytes()));
        let tag = self.c.tag.clone();
        self.save_console(b, self.c.from, &tag, &format!(".boot{n}"));
        diag!(self, "REBOOT {tag} boot={n} fp={fp:016x} at={}", self.c.at);
        let durable = b.p2_store();
        self.teardown(b);
        let Some((s0, slot)) = self.take_s0() else {
            return Err(());
        };
        let Some(mut ob) = self.vm_for(s0.id) else {
            self.put_s0(s0, slot);
            return Err(());
        };
        let ok = self.snap_restore(&mut ob, &s0, Some(&durable)).is_ok();
        self.put_s0(s0, slot);
        if !ok {
            self.teardown(&mut ob);
            return Err(());
        }
        drop(durable);
        *b = ob;
        let sc = *self.c.sc;
        if self.c.phase == "recovery" {
            self.set_fault(b, 0, 0, 0)?;
        } else {
            self.set_fault(b, sc.dseed, sc.classes, sc.prob)?;
        }
        let from = b.ulen();
        self.c.from = from;
        self.ctl_drop_pending();
        self.c.start = 1;
        self.c.k.evfrom = from;
        self.c.k.pevfrom = b.pbuf.len();
        Ok(())
    }

    /// One VM's part of [`Engine::run_until_any`]: -8 when the host asked for a reboot.
    fn run_until_boot(&mut self, b: &mut Boot) -> i32 {
        let t0 = now();
        // Milestone 491 (tentative number): the record of the guest's last exits, at the start
        self.ew.begin(Self::ew_read(b));
        if self.c.on && self.c.start != 0 {
            let why = if self.c.start == 2 { "resume" } else { "start" };
            if self.c.start == 2 {
                self.c.k.nstop = self.c.k.nstop.wrapping_sub(1);
            }
            self.c.start = 0;
            self.c.at = self.ctl_icount(b);
            if self.ctl_stop(b, why) {
                return -3;
            }
            if self.c.boot_s1 {
                return -4;
            }
            if std::mem::take(&mut self.c.reboot) {
                return -8;
            }
            if self.c.wdone == 1 {
                self.c.wdone = 2;
                return -7;
            }
        }
        loop {
            let pht = self.pt();
            self.ph_calls += 1;
            let reason = match self.run_call(b) {
                Ok(r) => r,
                Err(()) => return -1,
            };
            self.padd(Ph::RunIoctl, pht);
            let pht = self.pt();
            if self.console_drain(b).is_err() {
                return -1;
            }
            // M138: a host-call record ended the run call: take it, stop, and go on
            let mut hostcall = reason == HVX_EXIT_HOSTCALL;
            if hostcall && self.hc_drain(b).is_err() {
                return -1;
            }
            // M205: with several vCPUs the module's in-kernel scheduler does not end the run
            // call at a record (it keeps the vCPUs' turns exact), so the records wait in the
            // port's buffer until the call returns at a turn or budget boundary, a point that is
            // a pure function of the guest's execution. Take them at every return, as the
            // console is taken, and stop as for a record. Before M205 they were taken only at a
            // HOSTCALL return, which never comes with several vCPUs: the agent's first line never
            // reached the host and the run waited until its wall limit.
            if !hostcall && self.o.vcpus > 1 && b.vm().hc && reason == HVX_EXIT_THROTTLE {
                let n0 = b.pbuf.len();
                if self.hc_drain(b).is_err() {
                    return -1;
                }
                hostcall = b.pbuf.len() > n0;
            }
            let reason = if reason == HVX_EXIT_HOSTCALL {
                HVX_EXIT_THROTTLE
            } else {
                reason
            };
            self.padd(Ph::Drain, pht);
            if self.o.retlog {
                self.retlog(b, reason);
            }
            // M205: a return that only the port's cap made is a cadence stop at every
            // HC_SMP_QUIET-th one (the module's own return without the cap)
            let hc_cadence = self.c.on
                && self.c.hc_capped
                && reason == HVX_EXIT_THROTTLE
                && !hostcall
                && !self.ctl_due()
                && {
                    self.c.hc_quiet += 1;
                    self.c.hc_quiet >= HC_SMP_QUIET
                };
            if self.c.on
                && (hostcall
                    || hc_cadence
                    || !self.c.capped
                    || reason != HVX_EXIT_THROTTLE
                    || self.ctl_due())
            {
                self.c.hc_quiet = 0;
                let why = if hostcall {
                    "hostcall"
                } else if reason != HVX_EXIT_THROTTLE {
                    "exit"
                } else if self.ctl_due() {
                    "send"
                } else {
                    "cadence"
                };
                if self.ctl_stop(b, why) {
                    return -3;
                }
                if self.c.boot_s1 {
                    return -4;
                }
                if std::mem::take(&mut self.c.reboot) {
                    return -8;
                }
                if self.c.wdone == 1 {
                    self.c.wdone = 2;
                    return -7;
                }
            }
            if reason != HVX_EXIT_THROTTLE {
                diag!(
                    self,
                    "hvx_explore: guest stopped: reason={reason} ({})",
                    boot::exit_reason_name(reason)
                );
                return -1;
            }
            // Milestone 348: a reply the host waits for is lost; nothing more can happen
            if b.pbuf_full {
                return LINES_FULL;
            }
            let elapsed = now() - t0;
            // Milestone 491 (tentative number): the last tenth of the phase's host time starts
            if self.ew.wants_window(elapsed, self.o.wall_secs) {
                if let Some(w) = Self::ew_read(b) {
                    self.ew.window(w);
                }
            }
            if elapsed > self.o.wall_secs {
                // Milestone 491: what the guest did in the last tenth, before the stop below
                self.ew_end(b);
                // Milestone 466: the host-time limit ends the run at a stop of its own, as a
                // guest that stopped does (`exit`), so that the host reads the guest's state
                // there (every thread's stack). The stop only reads the guest.
                if self.c.on && self.ctl_stop(b, "exit") {
                    return -3;
                }
                return -2;
            }
        }
    }

    // ---- verdicts ----

    /// `last_verdict`: the last `HYDO-ORACLE:` line after `from` (at most 255 bytes).
    fn last_verdict(b: &Boot, from: usize) -> String {
        let u = &b.ubuf;
        let mut at: Option<usize> = None;
        let mut i = from;
        while i + 12 <= u.len() {
            if &u[i..i + 12] == b"HYDO-ORACLE:" {
                at = Some(i);
            }
            i += 1;
        }
        let Some(at) = at else {
            return "ERROR no verdict".into();
        };
        let mut v = Vec::new();
        let mut i = 0;
        while at + i < u.len() && u[at + i] != b'\n' && u[at + i] != b'\r' && i + 1 < 256 {
            v.push(u[at + i]);
            i += 1;
        }
        String::from_utf8_lossy(&v).into_owned()
    }

    fn result_line(&mut self, tag: &str, fp: u64, wfp: u64, t0: f64, tjinfo: &str, verdict: &str) {
        let secs = format!("{:.1}", now() - t0);
        self.result(
            tag,
            &format!("{fp:016x}"),
            &format!("{wfp:016x}"),
            &secs,
            tjinfo,
            verdict,
        );
    }

    /// `sched_fail`: the RESULT of a schedule that failed before its workload; consumes b.
    fn sched_fail(
        &mut self,
        b: &mut Boot,
        tag: &str,
        from: usize,
        t0: f64,
        tjinfo: &str,
        verdict: &str,
    ) {
        if b.vm.is_some() {
            self.save_console(b, from, tag, "");
        }
        let fp = fnv(0, &0u64.to_le_bytes());
        self.result_line(tag, fp, 0, t0, tjinfo, verdict);
        self.teardown(b);
    }

    fn schedstat(&mut self, b: &Boot, tag: &str, start: bool) {
        if self.o.vcpus < 2 {
            return;
        }
        let mut c = hvx_sched::zeroed_box();
        if b.vm().io(HVX_GET_SCHED, &mut *c).is_err() {
            return;
        }
        let n = (self.o.vcpus as usize).min(HVX_SCHED_MAX_VCPUS);
        if start {
            for i in 0..n {
                self.ss_br0[i] = c.v[i].branches;
                self.ss_turns0[i] = c.v[i].turns;
            }
            return;
        }
        let mut l = format!("SCHEDSTAT {tag}");
        for i in 0..n {
            l.push_str(&format!(
                " v{i}_br={} v{i}_turns={}",
                c.v[i].branches.wrapping_sub(self.ss_br0[i]),
                c.v[i].turns.wrapping_sub(self.ss_turns0[i])
            ));
        }
        diag!(self, "{l}");
    }

    fn vcpustat(&mut self, b: &Boot, tag: Option<&str>) {
        let mut c = hvx_sched::zeroed_box();
        if b.vm().io(HVX_GET_SCHED, &mut *c).is_err() {
            diag!(self, "HVX_GET_SCHED (vcpustat): failed");
            return;
        }
        let n = self.o.vcpus as usize;
        match tag {
            None => {
                for i in 0..n {
                    self.vs_br0[i] = c.v[i].branches;
                    self.vs_t0[i] = c.v[i].turns;
                }
            }
            Some(t) => {
                let mut l = format!("VCPUSTAT {t}");
                for i in 0..n {
                    l.push_str(&format!(
                        " v{i} br={} t={}",
                        c.v[i].branches.wrapping_sub(self.vs_br0[i]),
                        c.v[i].turns.wrapping_sub(self.vs_t0[i])
                    ));
                }
                diag!(self, "{l}");
            }
        }
    }

    fn vcpustat_on(&self) -> bool {
        self.o.vcpus > 1 && self.o.vcpustat
    }

    /// The S0 a power cut's recovery restores: the host's, lent out of its slot.
    /// Milestone 525 (tentative number): the bytes that the kept snapshots hold in this
    /// process: their RAM's and data partition's non-zero pages and their consoles.
    fn held_bytes(&self) -> u64 {
        self.snaps
            .iter()
            .flatten()
            .map(|cs| {
                let sn = &cs.sn;
                ((sn.ram.nonzero_blocks() + sn.rw.nonzero_blocks()) * crate::pages::BLOCK
                    + sn.con.len()
                    + sn.pcon.len()
                    + sn.unsync.len()) as u64
            })
            .sum()
    }

    fn take_s0(&mut self) -> Option<(Box<Snap>, usize)> {
        let i = self.ctl_find("S0")?;
        let mut cs = self.snaps[i].take()?;
        let sn = std::mem::replace(&mut cs.sn, empty_snap());
        self.snaps[i] = Some(cs);
        Some((Box::new(sn), i))
    }

    fn put_s0(&mut self, s: Box<Snap>, i: usize) {
        if let Some(cs) = self.snaps[i].as_mut() {
            cs.sn = *s;
        }
    }

    /// `finish_sched`: the workload to its end, then the check or the recovery; the RESULT.
    fn finish_sched(
        &mut self,
        mut b: Boot,
        tag: &str,
        sc: &Sched,
        mut from: usize,
        t0: f64,
        tjinfo_in: &str,
    ) {
        let verdict: String;
        let mut tjinfo = tjinfo_in.to_string();
        ccap(&mut tjinfo, 160);
        let (mut wfp, mut ffp) = (0u64, 0u64);
        *self.c.sc = *sc;
        self.c.from = from;
        self.c.tjinfo = tjinfo_in.to_string();
        let phc0 = self.ph_calls;
        let pc0 = if self.o.phases {
            self.ph_read(&b)
        } else {
            PhCtr::default()
        };
        let pht = self.pt();
        let mut r = self.run_until_any(&mut b);
        self.padd(Ph::Work, pht);
        if r == -7 {
            r = 0;
        }
        // where the C function jumps: Out (save the console if there is a VM), OutSave, Done
        #[derive(PartialEq)]
        enum End {
            Out,
            OutSave,
            Done,
        }
        let end: End = 'body: {
            if r < 0 && r != -3 {
                verdict = self.phase_verdict(r, "workload");
                break 'body End::Out;
            }
            if self.o.phases {
                let pc1 = self.ph_read(&b);
                self.ph_delta("w", &pc0, &pc1);
                self.ph_extra.push_str(&format!(
                    " w_runcalls_user={} rss_kb={} rss_shmem_kb={} con_bytes={}",
                    self.ph_calls - phc0,
                    rss_kb("VmRSS:"),
                    rss_kb("RssShmem:"),
                    b.ulen() - from
                ));
                self.ph_zskip(&b);
            }
            // Milestone 263: after reboots the console of the last boot starts at its own start
            if self.c.reboots > 0 {
                from = self.c.from;
            }
            let pht = self.pt();
            wfp = self.fingerprint(&b);
            // Milestone 263: the ended boots' fingerprints come first (no change without one)
            if let Some(ch) = self.c.rchain.take() {
                wfp = fnv(ch, &wfp.to_le_bytes());
            }
            self.padd(Ph::Wfp, pht);
            self.schedstat(&b, tag, false);
            self.dump_state(&b, tag, "workload");
            if sc.cf_on {
                let mut fc = hvx_flushcut::default();
                let _ = b.vm().io(HVX_GET_FLUSHCUT, &mut fc);
                diag!(
                    self,
                    "FLUSHCUT {tag} target={} flushes={} off={} hung={}",
                    fc.target,
                    fc.count,
                    fc.off,
                    fc.hung
                );
            }
            if sc.tj_on {
                let mut got = hvx_tjitter::default();
                let _ = b.vm().io(HVX_GET_TJITTER, &mut got);
                tjinfo.push_str(&format!("-{} tjn={}", got.last_tick, got.applied));
                ccap(&mut tjinfo, 160);
                let mut off = hvx_tjitter::default();
                if let Err(e) = b.vm().io(HVX_SET_TJITTER, &mut off) {
                    diag!(self, "HVX_SET_TJITTER: {e}");
                }
            }
            if sc.xt_on {
                let mut got = hvx_xtick::default();
                let _ = b.vm().io(HVX_GET_XTICK, &mut got);
                tjinfo.push_str(&format!(" xtn={}", got.applied));
                ccap(&mut tjinfo, 160);
                let mut off = hvx_xtick::default();
                if let Err(e) = b.vm().io(HVX_SET_XTICK, &mut off) {
                    diag!(self, "HVX_SET_XTICK: {e}");
                }
            }
            if self.vcpustat_on() {
                self.vcpustat(&b, Some(tag));
            }
            if sc.q_on {
                let mut c = hvx_sched::zeroed_box();
                if b.vm().io(HVX_GET_SCHED, &mut *c).is_ok() {
                    tjinfo.push_str(&format!(" qn={}", c.turns.wrapping_sub(self.q_turns0)));
                    ccap(&mut tjinfo, 160);
                    if sc.tc_on {
                        let mut t = hvx_turnctl::default();
                        if sc.tc.burst_len != 0 && b.vm().io(HVX_GET_TURNCTL, &mut t).is_ok() {
                            tjinfo.push_str(&format!(" qbn={}", t.burst_turns));
                            ccap(&mut tjinfo, 160);
                        }
                        let mut t = hvx_turnctl::default();
                        if let Some(m) = &self.o.turn_margin {
                            t.margin = strtoull0(m.as_bytes());
                        }
                        if let Err(e) = b.vm().io(HVX_SET_TURNCTL, &mut t) {
                            diag!(self, "HVX_SET_TURNCTL (restore): {e}");
                        }
                    }
                    c.quantum = self.q_old_quantum;
                    c.seed = self.q_old_seed;
                    if let Err(e) = b.vm().io(HVX_SET_SCHED, &mut *c) {
                        diag!(self, "HVX_SET_SCHED (restore turns): {e}");
                    }
                } else {
                    diag!(self, "HVX_GET_SCHED: failed");
                }
            }
            if sc.pp != 0 || sc.pptsc != 0 {
                let mut pm = hvx_pmu {
                    period: self.pp_old_period,
                    tick_tsc: self.pp_old_tsc,
                    ..Default::default()
                };
                let _ = b.vm().io(HVX_SET_PMU, &mut pm);
            }
            if r == -3 {
                verdict = if !self.c.endv.is_empty() {
                    self.c.endv.clone()
                } else {
                    Self::last_verdict(&b, from)
                };
                ffp = wfp;
                break 'body End::Out;
            }
            let pht = self.pt();
            self.save_console(&b, from, tag, "");
            self.padd(Ph::SaveCon, pht);
            if !sc.cut && !self.c.cut {
                let f2 = b.ulen();
                if self.set_fault(&b, 0, 0, 0).is_err() {
                    verdict = "ERROR harness go".into();
                    break 'body End::Out;
                }
                let pc1 = if self.o.phases {
                    self.ph_read(&b)
                } else {
                    PhCtr::default()
                };
                let pht = self.pt();
                self.c.phase = "check";
                self.c.start = 1;
                let r = self.run_until_any(&mut b);
                self.padd(Ph::Check, pht);
                if r < 0 && r != -3 {
                    verdict = self.phase_verdict(r, "check");
                    break 'body End::OutSave;
                }
                if self.o.phases {
                    let pc2 = self.ph_read(&b);
                    self.ph_delta("c", &pc1, &pc2);
                }
                let pht = self.pt();
                ffp = self.fingerprint(&b);
                self.padd(Ph::Ffp, pht);
                self.dump_state(&b, tag, "check");
                verdict = if r == -3 && !self.c.endv.is_empty() {
                    self.c.endv.clone()
                } else {
                    Self::last_verdict(&b, f2)
                };
                self.save_console(&b, f2, tag, "");
                self.pt_collect(&b, tag);
                break 'body End::Done;
            }
            // the power cut: only the flushed disk survives; recover in a fresh VM from S0
            if self.ctl_find("S0").is_none() {
                verdict = "ERROR harness no snapshot S0".into();
                break 'body End::Out;
            }
            let pht = self.pt();
            let durable = b.p2_store();
            self.padd(Ph::Durable, pht);
            if let Some(p) = &self.o.durable_out {
                let _ = std::fs::write(p, b.p2());
            }
            self.pt_collect(&b, tag);
            let pht = self.pt();
            self.teardown(&mut b);
            self.padd(Ph::RTear, pht);
            let pht = self.pt();
            let Some((s0, slot)) = self.take_s0() else {
                verdict = "ERROR harness recovery vm".into();
                break 'body End::Out;
            };
            let Some(mut ob) = self.vm_for(s0.id) else {
                self.put_s0(s0, slot);
                verdict = "ERROR harness recovery vm".into();
                break 'body End::Out;
            };
            self.padd(Ph::RFresh, pht);
            let pht = self.pt();
            let ok = self.snap_restore(&mut ob, &s0, Some(&durable)).is_ok();
            self.put_s0(s0, slot);
            if !ok {
                // the C engine leaves the half-restored VM aside (b is the torn-down one)
                verdict = "ERROR harness recovery vm".into();
                self.teardown(&mut ob);
                break 'body End::Out;
            }
            self.padd(Ph::RRestore, pht);
            drop(durable);
            b = ob;
            from = b.ulen();
            if self.set_fault(&b, 0, 0, 0).is_err() {
                verdict = "ERROR harness oracle cmd".into();
                break 'body End::Out;
            }
            let pc1 = if self.o.phases {
                self.ph_read(&b)
            } else {
                PhCtr::default()
            };
            let pht = self.pt();
            if self.o.phases {
                // Milestone 537 (tentative number): where the recovery boot's host time goes
                self.bp = Some(BootProf {
                    c0: pc1,
                    rec: true,
                    t0: pht,
                    ..Default::default()
                });
            }
            if self.c.on {
                self.ctl_drop_pending();
                self.c.phase = "recovery";
                self.c.start = 1;
                self.c.k.evfrom = from;
                // M138: the recovery VM's host-call records start at the end of S0's
                self.c.k.pevfrom = b.pbuf.len();
            }
            self.c.from = from;
            let r = self.run_until_any(&mut b);
            from = self.c.from; // Milestone 263: the last boot's console after reboots
            self.padd(Ph::Recov, pht);
            if let Some(bp) = self.bp.take() {
                diag!(
                    self,
                    "PHASES {tag} recboot total={:.3} host={:.3} stops={} quiet={}",
                    now() - bp.t0,
                    bp.host,
                    bp.stops,
                    bp.quiet
                );
            }
            if r < 0 && r != -3 {
                verdict = self.phase_verdict(r, "recovery");
                break 'body End::OutSave;
            }
            if self.o.phases {
                let pc2 = self.ph_read(&b);
                self.ph_delta("rc", &pc1, &pc2);
                if self.o.dirty {
                    let ram = self.s0_ref().map(|s| s.ram.clone());
                    if let Some(r) = ram {
                        self.ph_diff("rc_ram", &r, b.vm().mem());
                    }
                }
            }
            let pht = self.pt();
            ffp = self.fingerprint(&b);
            // Milestone 263: the recovery's ended boots first
            if let Some(ch) = self.c.rchain.take() {
                ffp = fnv(ch, &ffp.to_le_bytes());
            }
            self.padd(Ph::Rfp, pht);
            self.dump_state(&b, tag, "recovery");
            verdict = if r == -3 && !self.c.endv.is_empty() {
                self.c.endv.clone()
            } else {
                Self::last_verdict(&b, from)
            };
            self.save_console(&b, from, tag, ".recovery");
            End::Done
        };
        match end {
            End::OutSave => self.save_console(&b, from, tag, ""),
            End::Out => {
                if b.vm.is_some() {
                    self.save_console(&b, from, tag, "");
                }
            }
            End::Done => {}
        }
        if self.c.on {
            tjinfo.push_str(&format!(
                " stops={} typed={} inh={:016x}",
                self.c.k.nstop, self.c.k.ntyped, self.c.k.inh
            ));
            ccap(&mut tjinfo, 160);
        }
        let mut fpb = Vec::with_capacity(8);
        fpb.extend_from_slice(&ffp.to_le_bytes());
        let fp = fnv(wfp, &fpb);
        self.result_line(tag, fp, wfp, t0, &tjinfo, &verdict);
        if self.c.on {
            self.c.k = Book::default();
            self.c.on = false;
        }
        let pht = self.pt();
        self.teardown(&mut b);
        self.padd(Ph::Tear, pht);
        if self.o.phases {
            self.ph_extra.push_str(&format!(
                " cut={} secs={:.3}",
                if sc.cut { 1 } else { 0 },
                now() - t0
            ));
            self.ph_print(tag);
        }
    }

    /// `run_sched`: arm the schedule's host part (the guest part is the host controller's), then
    /// finish it.
    fn run_sched(&mut self, mut b: Boot, tag: &str, sc: &Sched) {
        let from = b.ulen();
        let t0 = now();
        let mut tjinfo = String::new();
        self.budget = sc.rb;
        let fail: Option<&str> = 'setup: {
            if sc.q_on && self.o.vcpus < 2 {
                break 'setup Some(
                    "ERROR harness q=/qs=/qb=/qm= need several vCPUs (--vcpus N > 1)",
                );
            }
            if self.set_fault(&b, sc.dseed, sc.classes, sc.prob).is_err() {
                break 'setup Some("ERROR harness set_fault");
            }
            if sc.cf_on {
                let mut fc = hvx_flushcut {
                    on: 1,
                    target: sc.cf,
                    lo: self.e.p2_off,
                    hi: self.e.p2_off + self.e.p2_len,
                    ..Default::default()
                };
                if b.vm().io(HVX_SET_FLUSHCUT, &mut fc).is_err() {
                    break 'setup Some("ERROR harness cf= (HVX_SET_FLUSHCUT)");
                }
            }
            if sc.pp != 0 || sc.pptsc != 0 {
                let mut pm = hvx_pmu::default();
                if b.vm().io(HVX_GET_PMU, &mut pm).is_err() || pm.period == 0 {
                    break 'setup Some("ERROR harness pp= (needs the PMU clock)");
                }
                self.pp_old_period = pm.period;
                self.pp_old_tsc = pm.tick_tsc;
                let mut pm = hvx_pmu {
                    period: sc.pp,
                    tick_tsc: sc.pptsc,
                    ..Default::default()
                };
                if b.vm().io(HVX_SET_PMU, &mut pm).is_err() {
                    break 'setup Some("ERROR harness pp= value");
                }
            }
            if sc.xt_on {
                let mut xt = sc.xt;
                if let Err(e) = b.vm().io(HVX_SET_XTICK, &mut xt) {
                    diag!(self, "HVX_SET_XTICK: {e}");
                    break 'setup Some("ERROR harness extra ticks (needs the PMU clock)");
                }
            }
            if sc.tj_on {
                let mut tj = sc.tj;
                let mut pm = hvx_pmu::default();
                let bad = match b.vm().io(HVX_SET_TJITTER, &mut tj) {
                    Err(e) => {
                        diag!(self, "HVX_SET_TJITTER: {e}");
                        true
                    }
                    Ok(()) => b.vm().io(HVX_GET_PMU, &mut pm).is_err() || pm.period == 0,
                };
                if bad {
                    // the period rule is refused before the run (Sched::refusal); what is left
                    // here is a VM without the PMU clock
                    break 'setup Some("ERROR harness tick jitter (needs the PMU clock)");
                }
                tjinfo = format!(" tjk={}", pm.next / pm.period);
            }
            if sc.q_on {
                let mut c = hvx_sched::zeroed_box();
                if b.vm().io(HVX_GET_SCHED, &mut *c).is_err() {
                    break 'setup Some("ERROR harness q= (HVX_GET_SCHED)");
                }
                self.q_old_quantum = c.quantum;
                self.q_old_seed = c.seed;
                self.q_turns0 = c.turns;
                if sc.q != 0 {
                    c.quantum = sc.q;
                }
                c.seed = sc.qs;
                if b.vm().io(HVX_SET_SCHED, &mut *c).is_err() {
                    break 'setup Some("ERROR harness q= value (HVX_SET_SCHED)");
                }
                let mut tc = sc.tc;
                if tc.margin == 0 {
                    if let Some(m) = &self.o.turn_margin {
                        tc.margin = strtoull0(m.as_bytes());
                    }
                }
                if sc.tc_on && b.vm().io(HVX_SET_TURNCTL, &mut tc).is_err() {
                    break 'setup Some(
                        "ERROR harness qb=/qm= (HVX_SET_TURNCTL; needs a module with it)",
                    );
                }
            }
            self.schedstat(&b, tag, true);
            if self.vcpustat_on() {
                self.vcpustat(&b, None);
            }
            self.pt_arm(&b);
            None
        };
        if let Some(v) = fail {
            self.sched_fail(&mut b, tag, from, t0, &tjinfo, v);
            if self.c.on {
                self.c.k = Book::default();
                self.c.on = false;
            }
            self.budget = 0;
            return;
        }
        self.padd(Ph::Setup, t0);
        self.finish_sched(b, tag, sc, from, t0, &tjinfo);
        self.budget = 0;
    }

    /// `ctl_resume`: a controlled run continued from a SNAP, in a fresh VM.
    fn ctl_resume(&mut self, tag: &str, name: &str) {
        let t0 = now();
        let Some(i) = self.ctl_find(name) else {
            self.no_run(tag, &format!("ERROR no snapshot {name}"));
            return;
        };
        let cs = self.snaps[i].take().expect("snapshot");
        let b = self.fresh_restore(&cs.sn);
        let (sc, from, tjinfo, k) = (cs.sc, cs.from, cs.tjinfo.clone(), cs.k.clone());
        self.snaps[i] = Some(cs);
        let Some(b) = b else {
            self.no_run(tag, "ERROR harness restore");
            return;
        };
        self.ctl_begin(tag);
        self.c.k = k;
        self.c.start = 2;
        self.budget = sc.rb;
        self.finish_sched(b, tag, &sc, from, t0, &tjinfo);
        self.budget = 0;
    }

    fn agent_guest_ok(sc: &Sched) -> bool {
        sc.guest_len == 0 || sc.guest() == b"run"
    }

    /// `agent_boot`: an agent image under lock-step control from its first instruction.
    fn agent_boot(&mut self, sc: &Sched, tag: &str) -> (i32, Boot) {
        let mut cmd = format!("{} quiet loglevel=1", self.e.cmdbase);
        ccap(&mut cmd, 1200);
        let hc = self.o.hostcall;
        if self.o.phases {
            self.ph_reset();
        }
        let t = self.pt();
        let Some(mut b) = self.boot_setup(Setup::Boot, &cmd, HVX_FAULT_DROP_UNFLUSHED, hc) else {
            return (-5, Boot::none());
        };
        if self.o.phases {
            self.bp = Some(BootProf {
                setup: now() - t,
                c0: self.ph_read(&b),
                ..Default::default()
            });
        }
        self.ctl_begin(tag);
        self.c.phase = "boot";
        *self.c.sc = *sc;
        self.c.from = 0;
        self.c.tjinfo = String::new();
        self.budget = sc.rb;
        let r = self.run_until_any(&mut b);
        self.budget = 0;
        (r, b)
    }

    /// Milestone 467 (`HVX_EXPLORE_PHASES`): the boot's `PHASES <tag> boot` line, once.
    fn boot_prof_print(&mut self, b: &Boot, tag: &str) {
        let Some(bp) = self.bp.take() else {
            return;
        };
        if b.vm.is_some() {
            let z = self.ph_read(b);
            self.ph_delta("boot", &bp.c0, &z);
        }
        let rest = std::mem::take(&mut self.ph_extra);
        diag!(
            self,
            "PHASES {tag} boot pre={:.3} total={:.3} setup={:.3} run_ioctl={:.3} drain={:.3} host={:.3} snap={:.3} runcalls={} stops={} quiet={}{rest} engine=rust",
            self.ph_t0,
            now() - self.ph_t0,
            bp.setup,
            self.ph[Ph::RunIoctl as usize],
            self.ph[Ph::Drain as usize],
            bp.host,
            bp.snap,
            self.ph_calls,
            bp.stops,
            bp.quiet
        );
    }

    fn agent_boot_result(&mut self, b: &mut Boot, tag: &str, r: i32, t0: f64) {
        self.boot_prof_print(b, tag);
        let (mut wfp, mut ffp) = (0, 0);
        let verdict = if r == -3 {
            wfp = self.fingerprint(b);
            ffp = wfp;
            if !self.c.endv.is_empty() {
                self.c.endv.clone()
            } else {
                Self::last_verdict(b, 0)
            }
        } else if r == -2 || r == LINES_FULL {
            self.timeout_words(r, "boot")
        } else if r == -5 {
            "ERROR harness boot vm".into()
        } else {
            "ERROR vm boot".into()
        };
        if r != -5 {
            self.save_console(b, 0, tag, "");
        }
        let fp = fnv(wfp, &ffp.to_le_bytes());
        let secs = format!("{:.1}", now() - t0);
        let extras = format!(
            " stops={} typed={} inh={:016x}",
            self.c.k.nstop, self.c.k.ntyped, self.c.k.inh
        );
        self.result(
            tag,
            &format!("{fp:016x}"),
            &format!("{wfp:016x}"),
            &secs,
            &extras,
            &verdict,
        );
        self.c.k = Book::default();
        self.c.on = false;
    }

    /// The serve loop: READY was sent; requests until QUIT or the end of the link.
    fn serve_loop(&mut self) {
        loop {
            let r = match self.port.request() {
                Req::End => break,
                Req::BadRun => {
                    self.no_run("?", "ERROR bad request");
                    continue;
                }
                Req::Request(r) => r,
            };
            let (tag, sc) = match r {
                Request::Quit => break,
                Request::Resume { tag, snapshot } => {
                    if self.o.phases {
                        self.ph_reset();
                    }
                    self.ctl_resume(&tag, &snapshot);
                    continue;
                }
                Request::Ctl { tag, schedule } => (tag, Sched::from_schedule(&schedule)),
            };
            self.ctl_begin(&tag);
            {
                let cs = self.ctl_find("S1");
                let why = if cs.is_none() {
                    Some("no snapshot S1 (the boot took none)".to_string())
                } else if !Self::agent_guest_ok(&sc) {
                    Some("an agent image's schedule has the guest part \"run\" only".to_string())
                } else {
                    // what the module would refuse, before a VM is restored (M208)
                    sc.refusal().map(|r| format!("refused: {r}"))
                };
                if let Some(why) = why {
                    self.no_run(&tag, &format!("ERROR {why}"));
                    self.c.k = Book::default();
                    self.c.on = false;
                    continue;
                }
                if self.o.phases {
                    self.ph_reset();
                }
                let i = cs.expect("S1");
                let snap = self.snaps[i].take().expect("S1");
                let b = self.fresh_restore(&snap.sn);
                let k = snap.k.clone();
                self.snaps[i] = Some(snap);
                let Some(b) = b else {
                    self.no_run(&tag, "ERROR harness restore");
                    self.c.k = Book::default();
                    self.c.on = false;
                    continue;
                };
                self.c.k = k;
                self.c.start = 2;
                self.run_sched(b, &tag, &sc);
            }
        }
    }
}

/// M138: at most this many VMs wait in the reuse pool. Milestone 525 (tentative number): one,
/// down from two. A power-cut run's recovery then resets the workload's VM from S0 in place, and
/// the next run resets it back to S1, rewriting the pages of both snapshots. With one worker
/// exploring the four-service stack (seeds 1-10, 40 runs), that cost 1.0 s of restores against
/// 0.3 s with two VMs and one VM made in line (0.9 s), while two VMs hold a whole VM more of the
/// host's memory for each worker.
const SPARE_MAX: usize = 1;

/// Set bit `i` of a page bitmap.
fn bit_set(m: &mut [u64], i: usize) {
    if let Some(w) = m.get_mut(i / 64) {
        *w |= 1 << (i % 64);
    }
}

/// The set bits of a page bitmap, below `n`.
fn bits(m: &[u64], n: usize) -> impl Iterator<Item = usize> + '_ {
    m.iter().enumerate().flat_map(move |(k, &w)| {
        (0..64)
            .filter(move |b| w & (1 << b) != 0)
            .map(move |b| k * 64 + b)
            .filter(move |&i| i < n)
    })
}

/// M138: an in-place restore of RAM: every page the last run wrote (`dirty`), and, when the
/// VM held another snapshot, every page either snapshot has, rewritten as a fresh VM restored
/// from `sn` holds it. Returns the pages written.
fn restore_ram(mem: &mut [u8], sn: &Snap, tpl: Option<&Pages>, pv: &Tgt, dirty: &[u64]) -> u64 {
    let n = mem.len().div_ceil(4096);
    let mut set = dirty.to_vec();
    if pv.ram_id != sn.id {
        for &i in pv.ram_idx.iter().chain(sn.ram.idx()) {
            bit_set(&mut set, i as usize);
        }
    }
    let mut k = 0;
    for i in bits(&set, n) {
        sn.ram.put_block(tpl, i as u32, mem);
        k += 1;
    }
    k
}

/// M138: an in-place restore of the disk: every page the device wrote, and, when the data
/// partition was another one, every page either has, as a fresh VM holds it: the base image
/// outside the data partition, `rw` (else zeros) inside it. Returns the pages written.
#[allow(clippy::too_many_arguments)]
fn restore_disk(
    disk: &mut [u8],
    base: &[u8],
    p2_off: usize,
    p2_len: usize,
    rw: &Pages,
    rw_id: Option<u64>,
    pv: &Tgt,
    dirty: &[u64],
) -> u64 {
    let n = disk.len().div_ceil(4096);
    let p2b = p2_off / 4096;
    let mut set = dirty.to_vec();
    if rw_id.is_none() || pv.rw_id != rw_id {
        for &i in pv.rw_idx.iter().chain(rw.idx()) {
            bit_set(&mut set, p2b + i as usize);
        }
    }
    let mut k = 0;
    for q in bits(&set, n) {
        let at = q * 4096;
        if at >= p2_off && at < p2_off + p2_len {
            rw.put_block(None, (q - p2b) as u32, &mut disk[p2_off..p2_off + p2_len]);
        } else {
            let end = (at + 4096).min(disk.len());
            let d = &mut disk[at..end];
            let have = base.len().saturating_sub(at).min(d.len());
            d[..have].copy_from_slice(&base[at..at + have]);
            d[have..].fill(0);
        }
        k += 1;
    }
    k
}

/// M138, HYDO_HVX_CHECK_RESET: compare every page of a VM restored in place with what a fresh VM
/// restored from `sn` (and `rw`) holds; the first difference, if any.
fn check_restored(
    vm: &Vm,
    sn: &Snap,
    tpl: Option<&Pages>,
    base: &[u8],
    p2_off: usize,
    rw: &Pages,
) -> Option<String> {
    let mem = vm.mem();
    let mut want = vec![0u8; 4096];
    for i in 0..mem.len().div_ceil(4096) {
        let at = i * 4096;
        let got = &mem[at..(at + 4096).min(mem.len())];
        let w = &mut want[..got.len()];
        match sn
            .ram
            .block(i as u32)
            .or_else(|| tpl.and_then(|t| t.block(i as u32)))
        {
            Some(src) => w.copy_from_slice(src),
            None => w.fill(0),
        }
        if got != w {
            return Some(format!("RAM page {i} differs from a fresh VM's"));
        }
    }
    let disk = vm.disk();
    let p2_end = p2_off + rw.len();
    for q in 0..disk.len().div_ceil(4096) {
        let at = q * 4096;
        let got = &disk[at..(at + 4096).min(disk.len())];
        let w = &mut want[..got.len()];
        if at >= p2_off && at < p2_end {
            match rw.block(((at - p2_off) / 4096) as u32) {
                Some(src) => w.copy_from_slice(src),
                None => w.fill(0),
            }
        } else {
            let have = base.len().saturating_sub(at).min(w.len());
            w[..have].copy_from_slice(&base[at..at + have]);
            w[have..].fill(0);
        }
        if got != w {
            return Some(format!("disk page {q} differs from a fresh VM's"));
        }
    }
    None
}

/// M138: the kernel command line's offer of the host-call port to the agent.
pub const HC_TOKEN: &str = "hydo.hc=1";
/// M138: the byte typed on the serial input to wake an agent that reads its lines from the port.
const HC_DOORBELL: u8 = 0x07;

/// M205: the most exits one run call may retire with several vCPUs and the host-call port: at
/// most 32 KiB of records (one 4-byte OUT per exit), half the module's buffer (HVX_HC_SZ).
const HC_SMP_CAP: u64 = 8192;
/// M205: whether a run call with several vCPUs and the host-call port is ended at HC_SMP_CAP
/// exits: when the port is there, no earlier stop is due (`capped` with a smaller `cap`) and the
/// run budget (`budget`, 0 = none) is not smaller.
fn hc_smp_cap(vcpus: u32, hc: bool, capped: bool, cap: u64, budget: u64) -> bool {
    vcpus > 1 && hc && (!capped || cap > HC_SMP_CAP) && (budget == 0 || HC_SMP_CAP < budget)
}
/// M205: HC_SMP_CAP * HC_SMP_QUIET is the module's own most exits per run call
/// (HVX_MAX_INKERNEL_EXITS, 2^16), so quiet guests stop as often as without the cap.
const HC_SMP_QUIET: u32 = 8;

const PMU_NOTE: &str = "hvx_stack_verify: no usable PMU on this host; using the exit-count clock";

/// `boot_setup`'s VM: the base disk attached; `Setup::Boot` also loads the kernel (a real
/// boot), `Setup::Fresh` leaves RAM and the data partition zero for a restore (the C engine
/// loads a kernel there too, which the restore overwrites; `boot_line` is the line it prints
/// for it). Messages go to `m` (printed by the caller, so a VM can be made on another thread).
#[allow(clippy::too_many_arguments)]
fn create_vm(
    e: &Env,
    o: &Options,
    mode: Setup,
    cmdline: &str,
    fault_classes: u32,
    boot_line: &Option<String>,
    m: &mut Vec<String>,
    hc_token: bool,
) -> Option<Vm> {
    macro_rules! say {
        ($($a:tt)*) => { m.push(format!($($a)*)) };
    }
    let (p2_off, p2_len) = (e.p2_off as usize, e.p2_len as usize);
    let mut vm = match Vm::open(&o.dev) {
        Ok(v) => v,
        Err(e) => {
            say!("open {}: {e}", o.dev);
            return None;
        }
    };
    // Milestone 494 (tentative number): the device this VM's descriptor is, and its module, for
    // the run's record (printed once per engine, see print_msgs)
    say!(
        "{}",
        crate::device::identify(std::path::Path::new("/sys"), &o.dev, vm.rdev()).note()
    );
    let vcpus = o.vcpus;
    let mut cfg = hvx_config {
        mem_size: e.mem_size,
        n_vcpus: 0,
        flags: HVX_VM_X86_64_V2 | HVX_VM_IDLE_HEARTBEAT,
    };
    if o.pause_exit {
        cfg.flags |= HVX_VM_PAUSE_EXIT;
    }
    if o.pmu_clock {
        cfg.flags |= HVX_VM_PMU_CLOCK;
    }
    if o.cpu_v3 {
        cfg.flags |= HVX_VM_X86_64_V3;
    }
    if o.cpu_cache {
        // M203: a module that does not know the flag ignores it, and its guest would see no
        // cache leaves without a word: ask it first
        match vm.caps() {
            Ok(Some(f)) if f & HVX_VM_CPU_CACHE != 0 => cfg.flags |= HVX_VM_CPU_CACHE,
            Ok(_) => {
                say!(
                    "HVX_CREATE_VM: the image asks for the CPU cache leaves (guest.cpu_cache), \
                     which this hvx.ko ({}) does not give (it is older than Milestone 203); \
                     load a module built from this hydo (hydo module install), or remove \
                     guest.cpu_cache from the manifest and rebuild the image",
                    o.dev
                );
                return None;
            }
            Err(e) => {
                say!("HVX_GET_CAPS: {e}");
                return None;
            }
        }
    }
    if o.clock_jitter {
        // Milestone 454: a module that does not know the flag ignores it, and the guest's FIPS
        // entropy sources would stop as before without a word: ask it first
        match vm.caps() {
            Ok(Some(f)) if f & HVX_VM_TSC_JITTER != 0 => cfg.flags |= HVX_VM_TSC_JITTER,
            Ok(_) => {
                say!(
                    "HVX_CREATE_VM: the image asks for seeded clock reads (guest.clock_jitter), \
                     which this hvx.ko ({}) does not give (it is older than Milestone 454); \
                     load a module built from this hydo (hydo module install), or remove \
                     guest.clock_jitter from the manifest and rebuild the image",
                    o.dev
                );
                return None;
            }
            Err(e) => {
                say!("HVX_GET_CAPS: {e}");
                return None;
            }
        }
    }
    if e.cmos_clock {
        // Milestone 470: a module that does not know the flag ignores it, and its guest would
        // wait for the CMOS clock as before, with other fingerprints: ask it first
        match vm.caps() {
            Ok(Some(f)) if f & HVX_VM_CMOS_CLOCK != 0 => cfg.flags |= HVX_VM_CMOS_CLOCK,
            Ok(_) => {
                say!(
                    "HVX_CREATE_VM: the image was built at the fingerprint epoch 9, whose guest \
                     has the CMOS clock, which this hvx.ko ({}) does not give (it is older than \
                     Milestone 470); load a module built from this hydo (hydo module install)",
                    o.dev
                );
                return None;
            }
            Err(e) => {
                say!("HVX_GET_CAPS: {e}");
                return None;
            }
        }
    }
    if e.exit_tick {
        // Milestone 476: a module that does not know the flag ignores it, and its ticks would
        // land where they landed before, with other fingerprints: ask it first
        match vm.caps() {
            Ok(Some(f)) if f & HVX_VM_EXIT_TICK != 0 => cfg.flags |= HVX_VM_EXIT_TICK,
            Ok(_) => {
                say!(
                    "HVX_CREATE_VM: the image was built at the fingerprint epoch 9, whose ticks \
                     land at the guest's exits, which this hvx.ko ({}) does not do (it is older \
                     than Milestone 476); load a module built from this hydo (hydo module install)",
                    o.dev
                );
                return None;
            }
            Err(e) => {
                say!("HVX_GET_CAPS: {e}");
                return None;
            }
        }
    }
    // Milestone 491 (tentative number): the record of the guest's last exits, for the account of
    // a phase that runs out of its time. It only records, so a module without it just gives no
    // account (HYDO_HVX_EXIT_WINDOW=0 turns it off)
    if o.exit_window && matches!(vm.caps(), Ok(Some(f)) if f & HVX_VM_EXIT_WINDOW != 0) {
        cfg.flags |= HVX_VM_EXIT_WINDOW;
    }
    if o.pt_trace_vm {
        cfg.flags |= HVX_VM_PT_TRACE;
    }
    if o.hostcall {
        cfg.flags |= HVX_VM_HOSTCALL;
    }
    if o.reuse && vcpus == 1 && !o.pt_trace_vm {
        cfg.flags |= HVX_VM_DIRTY_LOG;
    }
    if vcpus > 1 {
        cfg.n_vcpus = vcpus;
        cfg.flags |= HVX_VM_SMP_SCHED;
        if !o.park {
            cfg.flags |= HVX_VM_SMP_BOOT;
        }
        if cfg.flags & HVX_VM_PMU_CLOCK == 0 {
            say!("hvx_stack_verify: {vcpus} vCPUs need the PMU clock (HVX_PMU_CLOCK=0 given)");
            return None;
        }
    }
    // M138: a CPU without EPT dirty flags refuses the log (ENODEV): the VM is then made
    // without it (and is never reused); every other error is the plain path's below
    let mut made = false;
    if cfg.flags & HVX_VM_DIRTY_LOG != 0 {
        match vm.create(&cfg) {
            Ok(()) => made = true,
            Err(_) => cfg.flags &= !HVX_VM_DIRTY_LOG,
        }
    }
    let first = if made { Ok(()) } else { vm.create(&cfg) };
    if let Err(e) = first {
        if vcpus > 1 && e.raw_os_error() == Some(libc::ENODEV) {
            say!("hvx_stack_verify: {vcpus} vCPUs need the PMU clock; this host has no usable PMU");
            return None;
        }
        if e.raw_os_error() == Some(libc::EINVAL) && cfg.mem_size > boot::RAM_LOW_MAX {
            // M179: a module older than the split takes at most 3 GiB
            say!(
                "HVX_CREATE_VM: {e}: this hvx.ko takes at most {} MiB of guest RAM (asked for {} MiB); \
                 a guest above {} MiB needs a module with the split RAM (Milestone 179)",
                boot::RAM_LOW_MAX >> 20,
                cfg.mem_size >> 20,
                boot::RAM_LOW_MAX >> 20
            );
            return None;
        }
        if e.raw_os_error() != Some(libc::ENODEV) || cfg.flags & HVX_VM_PMU_CLOCK == 0 {
            say!("HVX_CREATE_VM: {e}");
            return None;
        }
        say!("{PMU_NOTE}");
        cfg.flags &= !HVX_VM_PMU_CLOCK;
        if let Err(e) = vm.create(&cfg) {
            say!("HVX_CREATE_VM: {e}");
            return None;
        }
    }
    // M138: the main module ignores flags it does not know; its HC and dirty ioctls fail
    if cfg.flags & HVX_VM_HOSTCALL != 0 {
        vm.hc = vm.hc_get(&mut Vec::new()).is_ok();
    }
    if cfg.flags & HVX_VM_DIRTY_LOG != 0 {
        vm.dl = vm.get_dirty(&mut [], &mut [], false).is_ok();
    }
    vm.cmos = cfg.flags & HVX_VM_CMOS_CLOCK != 0;
    vm.ew = cfg.flags & HVX_VM_EXIT_WINDOW != 0;
    if let Err(e) = vm.map_ram(e.mem_size as usize) {
        say!("mmap RAM: {e}");
        return None;
    }
    // Milestone 323: the fine step only with the PMU branch clock. On the exit-count clock alone
    // the step is all that moves the TSC, and a guest whose only exits are its own timer's
    // would wait 64 times longer for each tick.
    let step = if cfg.flags & HVX_VM_PMU_CLOCK != 0 {
        e.tsc_step
    } else {
        BOOT_TSC_STEP
    };
    let mut tsc = hvx_tsc {
        tsc: 0,
        step,
        aux: 0,
        count: 0,
        mode: HVX_TSC_COUNTER,
    };
    if let Err(e) = vm.io(HVX_SET_TSC, &mut tsc) {
        say!("HVX_SET_TSC: {e}");
        return None;
    }
    let mut dk = hvx_disk {
        len: e.disk_len,
        data: 0,
        flags: HVX_DISK_NO_IDMAP,
    };
    // M451: a disk above 4 GiB needs a sparse disk, which HVX_GET_CAPS names; HYDO_HVX_SPARSE
    // asks for one at any size (a module without it then gives the full disk it always gave)
    let big = e.disk_len > HVX_DISK_MAX;
    // Milestone 527 (tentative number): a base file under the sparse disk, for a disk above 4 GiB
    // with `--disk-base on` (the epoch 10) or for any disk with HYDO_HVX_DISK_BASE=1
    let want_base = e.image_file.is_some()
        && e.base_bits.is_some()
        && o.disk_base.unwrap_or(e.disk_base && big);
    let mut base_ok = false;
    if big || o.sparse || want_base {
        match vm.caps_all() {
            Ok(Some(c))
                if c.disk_flags as u64 & HVX_DISK_SPARSE != 0
                    && e.disk_len <= (c.disk_max_mib as u64) << 20 =>
            {
                dk.flags |= HVX_DISK_SPARSE;
                base_ok = want_base && c.disk_flags as u64 & HVX_DISK_BASE != 0;
            }
            Ok(c) if big => {
                let max = c
                    .map_or(0, |c| c.disk_max_mib as u64)
                    .max(HVX_DISK_MAX >> 20);
                say!(
                    "HVX_SET_DISK: the image's disk is {} MiB, more than the {max} MiB that this \
                     hvx.ko ({}) maps; a disk above {} MiB needs a module with the sparse disks \
                     of Milestone 451 (hydo module install)",
                    e.disk_len.div_ceil(1 << 20),
                    o.dev,
                    HVX_DISK_MAX >> 20
                );
                return None;
            }
            Ok(_) => {}
            Err(e) => {
                say!("HVX_GET_CAPS: {e}");
                return None;
            }
        }
    }
    if let Err(e) = vm.io(HVX_SET_DISK, &mut dk) {
        say!("HVX_SET_DISK: {e}");
        return None;
    }
    vm.sparse = dk.flags & HVX_DISK_SPARSE != 0;
    if let Err(e) = vm.map_disk(e.disk_len as usize) {
        say!("mmap disk window: {e}");
        return None;
    }
    // Milestone 527 (tentative number): the module reads the image's non-zero pages from the
    // file as the guest touches them; the same pages as the copy below
    let based = match (base_ok, &e.image_file, &e.base_bits) {
        (true, Some(f), Some((boot, fresh))) => {
            let bits = if mode == Setup::Boot { boot } else { fresh };
            match vm.set_disk_base(f, bits) {
                Ok(()) => {
                    vm.based = true;
                    true
                }
                Err(err) => {
                    say!("HVX_SET_DISK_BASE: {err}; the disk's bytes are copied instead");
                    false
                }
            }
        }
        _ => false,
    };
    // the image's non-zero blocks (the page array is zero); a fresh VM leaves the data
    // partition zero, the restore writes it (Milestone 467: a boot's VM on several threads,
    // crate::par; a fresh VM is mostly made on a helper thread while a run runs, so on one)
    if !based {
        let base = e.base.bytes();
        let (lo, hi) = (p2_off, p2_off + p2_len);
        let mut runs = Vec::with_capacity(e.base_runs.len() + 1);
        for &(o, n) in &e.base_runs {
            let (s, t) = (o, o + n);
            if mode == Setup::Boot || t <= lo || s >= hi {
                runs.push((s, n));
                continue;
            }
            if s < lo {
                runs.push((s, lo - s));
            }
            if t > hi {
                runs.push((hi, t - hi));
            }
        }
        if mode == Setup::Boot {
            crate::par::copy_runs(vm.disk_mut(), base, &runs);
        } else {
            crate::par::copy_runs_on(vm.disk_mut(), base, &runs, 1);
        }
    }
    if fault_classes != 0 {
        let mut f = hvx_fault {
            classes: fault_classes,
            ..Default::default()
        };
        if let Err(e) = vm.io(HVX_SET_FAULT, &mut f) {
            say!("HVX_SET_FAULT: {e}");
            return None;
        }
    }
    let ncpus = if vcpus > 1 && !o.park { vcpus } else { 1 };
    if mode == Setup::Boot {
        let mut w = Vec::new();
        boot::build_page_tables_and_gdt(vm.mem_mut(), &mut w);
        let image = e.image.bytes();
        let initrd = e.initrd.bytes();
        let hc_cmd;
        let cmdline = if hc_token && vm.hc {
            hc_cmd = format!("{cmdline} {HC_TOKEN}");
            hc_cmd.as_str()
        } else {
            cmdline
        };
        match boot::load_bzimage_n(vm.mem_mut(), image, initrd, cmdline, ncpus, &mut w) {
            Ok(l) => say!("{l}"),
            Err(m) => {
                say!("{m}");
                return None;
            }
        }
    } else {
        // the C engine loads a kernel into every fresh VM too (overwritten by the restore);
        // here RAM stays zero and only its line is printed, for the same log
        if let Some(l) = boot_line {
            say!("{l}");
        }
    }
    let mut sregs = boot::fill_sregs();
    if let Err(e) = vm.io(HVX_SET_SREGS, &mut sregs) {
        say!("HVX_SET_SREGS: {e}");
        return None;
    }
    let mut regs = hvx_regs {
        rip: boot::KERNEL_LOAD_ADDR + boot::KERNEL_ENTRY_OFF,
        rsi: boot::BOOT_PARAMS_ADDR,
        rsp: boot::STACK_TOP,
        rflags: 0x2,
        ..Default::default()
    };
    if let Err(e) = vm.io(HVX_SET_REGS, &mut regs) {
        say!("HVX_SET_REGS: {e}");
        return None;
    }
    if vcpus > 1 && o.park && park_aps(o, &vm, m).is_err() {
        return None;
    }
    if vcpus > 1 && !o.park {
        let mut c = hvx_sched::zeroed_box();
        if vm.set_vcpu(0).is_err() || vm.io(HVX_GET_SCHED, &mut *c).is_err() {
            say!("HVX_GET_SCHED: failed");
            return None;
        }
        c.pause_k = match &o.pause_k {
            Some(p) => strtoull0(p.as_bytes()) as u32,
            None => 4,
        };
        if let Err(e) = vm.io(HVX_SET_SCHED, &mut *c) {
            say!("HVX_SET_SCHED: {e}");
            return None;
        }
    }
    if vcpus > 1 && !o.quantum_after && turn_knobs(o, &vm, m).is_err() {
        return None;
    }
    Some(vm)
}

fn park_aps(o: &Options, vm: &Vm, m: &mut Vec<String>) -> Result<(), ()> {
    macro_rules! say {
        ($($a:tt)*) => { m.push(format!($($a)*)) };
    }
    for i in 1..o.vcpus {
        let mut r = hvx_regs {
            rflags: 0x2,
            ..Default::default()
        };
        if vm.set_vcpu(i).is_err() || vm.io(HVX_SET_REGS, &mut r).is_err() {
            say!("park: HVX_SET_REGS: failed");
            return Err(());
        }
    }
    let mut c = hvx_sched::zeroed_box();
    if vm.set_vcpu(0).is_err() || vm.io(HVX_GET_SCHED, &mut *c).is_err() {
        say!("park: HVX_GET_SCHED: failed");
        return Err(());
    }
    for i in 1..o.vcpus as usize {
        c.v[i].halted = 1;
        c.v[i].halt_len = 1;
    }
    if vm.io(HVX_SET_SCHED, &mut *c).is_err() {
        say!("park: HVX_SET_SCHED: failed");
        return Err(());
    }
    Ok(())
}

/// `turn_knobs` (hvx_stack_verify.c): HVX_QUANTUM / HVX_TURN_MARGIN / HVX_BURST at boot setup.
fn turn_knobs(o: &Options, vm: &Vm, m: &mut Vec<String>) -> Result<(), ()> {
    macro_rules! say {
        ($($a:tt)*) => { m.push(format!($($a)*)) };
    }
    let (q, m, bu) = (o.quantum.clone(), o.turn_margin.clone(), o.burst.clone());
    if o.vcpus < 2 || (q.is_none() && m.is_none() && bu.is_none()) {
        return Ok(());
    }
    if o.ftstat {
        let _ = vm.reset_ftstat();
    }
    if let Some(q) = &q {
        let mut c = hvx_sched::zeroed_box();
        if vm.io(HVX_GET_SCHED, &mut *c).is_err() {
            say!("HVX_GET_SCHED (HVX_QUANTUM): failed");
            return Err(());
        }
        c.quantum = strtoull0(q.as_bytes());
        if vm.io(HVX_SET_SCHED, &mut *c).is_err() {
            say!("HVX_SET_SCHED (HVX_QUANTUM): failed");
            return Err(());
        }
    }
    if m.is_some() || bu.is_some() {
        let mut t = hvx_turnctl::default();
        if let Some(m) = &m {
            t.margin = strtoull0(m.as_bytes());
        }
        if let Some(bu) = &bu {
            let mut s = Scan::new(bu.as_bytes());
            let bl = s.ull();
            s.lit(":");
            let bq = s.ull();
            s.lit(":");
            let pm = s.uint();
            s.lit(":");
            let sd = s.hex();
            if s.n < 3 {
                say!("bad HVX_BURST");
                return Err(());
            }
            t.burst_len = bl.unwrap_or(0);
            t.burst_q = bq.unwrap_or(0);
            t.burst_permille = pm.unwrap_or(0);
            t.burst_seed = sd.unwrap_or(1);
        }
        if vm.io(HVX_SET_TURNCTL, &mut t).is_err() {
            say!("HVX_SET_TURNCTL: failed");
            return Err(());
        }
    }
    let f = |k: &str, v: &Option<String>| match v {
        Some(v) => format!(" {k}={v}"),
        None => String::new(),
    };
    say!(
        "hvx_stack_verify: turn knobs applied:{}{}{}",
        f("quantum", &q),
        f("margin", &m),
        f("burst", &bu)
    );
    Ok(())
}

fn empty_snap() -> Snap {
    Snap {
        s: hvx_snapshot::zeroed_box(),
        smp: None,
        ram: Pages::default(),
        rw: Pages::default(),
        con: Vec::new(),
        unsync: Vec::new(),
        unsync_n: 0,
        pcon: Vec::new(),
        hc_active: false,
        hc: None,
        hc_staged: 0,
        cmos: None,
        id: next_snap_id(),
    }
}

/// M138: a new snapshot number.
fn next_snap_id() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// `MemAvailable` in MiB.
/// hvx_explore.c's coverage set-up in main: HVX_EXPLORE_PT_RANGES (with HVX_EXPLORE_PTMULTI) or
/// HVX_EXPLORE_PT_ELF; the VMs are then created with HVX_VM_PT_TRACE and `<outdir>/../cov` holds
/// the edge and stats files. Err: a bad range or an unreadable program (exit status 1).
fn pt_setup(o: &mut Options, outdir: &Path, diag: &mut dyn Write) -> Result<Option<PtOn>, ()> {
    if o.pt_ranges.is_none() && o.pt_elf.is_none() {
        return Ok(None);
    }
    let mib = o
        .pt_mib
        .as_deref()
        .map(|m| strtoull0(m.as_bytes()))
        .unwrap_or(256);
    let cov = outdir.join("..").join("cov");
    let mut p = PtOn {
        lo: [0; 2],
        hi: [0; 2],
        mib,
        elf: None,
        ptmulti: None,
        save: o.pt_save,
        cov: cov.clone(),
    };
    if let Some(r) = &o.pt_ranges {
        let Some(v) = crate::pt::parse_ranges(r) else {
            let _ = writeln!(diag, "hvx_explore: bad HVX_EXPLORE_PT_RANGES");
            return Err(());
        };
        for (i, (lo, hi)) in v.iter().enumerate() {
            p.lo[i] = *lo;
            p.hi[i] = *hi;
        }
        p.ptmulti = o.ptmulti.clone();
        let _ = std::fs::create_dir(&cov);
        let _ = writeln!(
            diag,
            "hvx_explore: whole-system coverage on: {} range(s), {} MiB buffer, decoder {}",
            v.len(),
            mib,
            p.ptmulti
                .as_deref()
                .unwrap_or("(none: edges via ptedges.h)")
        );
    } else if let Some(e) = &o.pt_elf {
        let elf = std::fs::read(e).ok().and_then(|b| crate::pt::load_elf(&b));
        let Some(elf) = elf else {
            let _ = writeln!(diag, "hvx_explore: cannot load {e}");
            return Err(());
        };
        p.lo[0] = elf.lo;
        p.hi[0] = elf.hi;
        let _ = std::fs::create_dir(&cov);
        let _ = writeln!(
            diag,
            "hvx_explore: coverage on: text [{:#x}, {:#x}), {} MiB buffer",
            elf.lo, elf.hi, mib
        );
        if !crate::pt::DECODER {
            let _ = writeln!(
                diag,
                "hydo-hvx: built without the cargo feature pt (libipt): traces are taken, not decoded"
            );
        }
        p.elf = Some(elf);
    }
    o.pt_trace_vm = true;
    Ok(Some(p))
}

/// Milestone 516 (tentative number): the exclusive lock on `path` (made when missing), when no
/// other process holds it now.
fn try_lock(path: &str) -> Option<std::fs::File> {
    use std::os::fd::AsRawFd;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()?;
    // SAFETY: flock on a descriptor this function owns
    let r = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    (r == 0).then_some(f)
}

fn mem_available_mib() -> Option<u64> {
    let t = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = t
        .lines()
        .find(|l| l.starts_with("MemAvailable:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some(kb / 1024)
}

/// Milestone 527 (tentative number): the module's bitmaps of the pages a base file gives
/// (HVX_SET_DISK_BASE): for a booted VM every page that `runs` (the image's non-zero 4 KiB
/// blocks) touches, and for a fresh VM the same without the data partition `[p2_off, p2_off +
/// p2_len)`, which a fresh VM holds as zeros until the restore writes it. These are the bytes
/// `create_vm` copies. None when the data partition starts or ends inside a page that is not
/// the image's last, because such a page would be part file and part zero.
fn base_bitmaps(
    runs: &[(usize, usize)],
    disk_len: u64,
    p2_off: u64,
    p2_len: u64,
) -> Option<(Vec<u64>, Vec<u64>)> {
    let end = p2_off + p2_len;
    if !p2_off.is_multiple_of(4096) || (!end.is_multiple_of(4096) && end != disk_len) {
        return None;
    }
    let n = disk_len.div_ceil(4096) as usize;
    let mut boot = vec![0u64; n.div_ceil(64)];
    for &(o, l) in runs {
        if l == 0 {
            continue;
        }
        for pg in o / 4096..=(o + l - 1) / 4096 {
            boot[pg / 64] |= 1 << (pg % 64);
        }
    }
    let mut fresh = boot.clone();
    if p2_len > 0 {
        for pg in (p2_off / 4096) as usize..=((end - 1) / 4096) as usize {
            fresh[pg / 64] &= !(1 << (pg % 64));
        }
    }
    Some((boot, fresh))
}

/// The non-zero 4 KiB blocks of `p` as merged (offset, length) runs.
fn nonzero_runs(p: &[u8]) -> Vec<(usize, usize)> {
    // Milestone 467: a large image is read on several threads, each its own part; runs that
    // meet at a part's end are joined, so the runs are one thread's
    let n = crate::par::threads(p.len());
    let part = p.len().div_ceil(n.max(1)).next_multiple_of(4096).max(4096);
    let parts: Vec<Vec<(usize, usize)>> = std::thread::scope(|s| {
        let hs: Vec<_> = p
            .chunks(part)
            .enumerate()
            .map(|(k, c)| s.spawn(move || nonzero_runs_at(c, k * part)))
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("a scan thread"))
            .collect()
    });
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (o, l) in parts.into_iter().flatten() {
        match runs.last_mut() {
            Some((s, n)) if *s + *n == o => *n += l,
            _ => runs.push((o, l)),
        }
    }
    runs
}

/// The non-zero 4 KiB blocks of `p`, which starts at byte `base` of the image, as merged runs.
fn nonzero_runs_at(p: &[u8], base: usize) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, blk) in p.chunks(4096).enumerate() {
        if crate::fnv::is_zero(blk) {
            continue;
        }
        let o = base + i * 4096;
        match runs.last_mut() {
            Some((s, n)) if *s + *n == o => *n += blk.len(),
            _ => runs.push((o, blk.len())),
        }
    }
    runs
}

fn ram_mib_parse(v: &str, what: &str, diag: &mut dyn Write) -> Option<u64> {
    let ok = !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit());
    let n = strtoull(v.as_bytes(), 10).0;
    if !ok || !(EXP_MEM_MIN_MIB..=EXP_MEM_MAX_MIB).contains(&n) {
        let _ = writeln!(
            diag,
            "hvx_explore: {what}={v}: guest RAM must be a whole number of MiB in [{EXP_MEM_MIN_MIB}, {EXP_MEM_MAX_MIB}]"
        );
        return None;
    }
    Some(n)
}

fn vcpus_parse(v: &str, what: &str, diag: &mut dyn Write) -> Option<u32> {
    let ok = !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit());
    let n = strtoull(v.as_bytes(), 10).0;
    if !ok || n < 1 || n > HVX_SCHED_MAX_VCPUS as u64 {
        let _ = writeln!(
            diag,
            "hvx_explore: {what}={v}: the vCPU count must be a whole number in [1, {HVX_SCHED_MAX_VCPUS}]"
        );
        return None;
    }
    Some(n as u32)
}

/// How the engine runs (the program's `--control boot one|serve`, [`main_with`], or hydo-engine's
/// in-process engine, [`run`]): an agent image under lock-step control from its first
/// instruction (M121).
pub enum Mode {
    /// One schedule from a fresh boot: the host's SNAP S1 in the boot starts its workload; then
    /// exit.
    One(Schedule),
    /// Boot under the host's control (this boot schedule's `rb=` as cadence; None: an empty
    /// one) until the host ends the boot, then serve CTL/RESUME requests.
    Serve { boot: Option<Schedule> },
}

/// What [`run`] boots and how.
pub struct Start {
    pub mode: Mode,
    pub kernel: PathBuf,
    pub initrd: PathBuf,
    pub image: PathBuf,
    pub outdir: PathBuf,
    /// `--ram-mib` (None: `HVX_EXPLORE_RAM_MIB`, else 1024).
    pub ram_mib: Option<u64>,
    /// `--vcpus` (None: `HVX_EXPLORE_VCPUS`, else 1).
    pub vcpus: Option<u32>,
    /// `--cpu v3`.
    pub cpu_v3: bool,
    /// `--cpu-cache on` (M203: `guest.cpu_cache`, the CPUID cache leaves).
    pub cpu_cache: bool,
    /// `--exact-tick jiffies|tsc` (Milestones 319 and 323: `guest.exact_tick`): how the guest
    /// kernel keeps time.
    pub clock: GuestClock,
    /// `--clock-jitter on` (Milestone 454: `guest.clock_jitter`, `HVX_VM_TSC_JITTER`): each TSC
    /// read first moves the clock by a seeded amount.
    pub clock_jitter: bool,
    /// `--cmos-clock on` (Milestone 470, tentative number; an image of the fingerprint epoch 9,
    /// `hydo_image::EpochDefaults::hvx_cmos_clock`): the VM has the CMOS clock
    /// (HVX_VM_CMOS_CLOCK), so the guest kernel reads the time at once instead of waiting a second
    /// of guest time, twice per boot, for an update that never ends.
    pub cmos_clock: bool,
    /// `--ram-hash tree` (Milestone 470; an image of the fingerprint epoch 9,
    /// `hydo_image::EpochDefaults::hvx_ram_tree`): the fingerprints hash guest RAM by its tree of
    /// page hashes on several threads ([`crate::ramtree`]); `chain`, the default, by one FNV-1a
    /// chain, as before.
    pub ram_tree: bool,
    /// `--tick-landing exit` (Milestone 476, tentative number; an image of the fingerprint epoch 9,
    /// `hydo_image::EpochDefaults::hvx_exit_tick`): a tick of the branch clock lands at the guest's
    /// next retired exit after its target, or `HVX_PMU_LATE` branches after it
    /// (HVX_VM_EXIT_TICK), so a tick that finds such an exit needs no single steps; `exact`, the
    /// default, lands every tick at its target branch, as before.
    pub exit_tick: bool,
    /// `--disk-base on` (Milestone 527, tentative number; an image of the fingerprint epoch 10,
    /// `hydo_image::EpochDefaults::hvx_disk_base`): a disk above 4 GiB reads the image file as
    /// the guest touches it (HVX_SET_DISK_BASE) instead of holding a copy of every non-zero page
    /// in each VM. The guest sees the same bytes at the same instruction. `HYDO_HVX_DISK_BASE`
    /// overrides it for any disk.
    pub disk_base: bool,
}

/// How the guest kernel keeps time (`--exact-tick`, from the image's `/etc/hydo/exact-tick`;
/// MANIFEST.md, "The guest's timer tick on hvx").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuestClock {
    /// Nothing on the command line (`off`): the clocksource watchdog finds the virtual TSC
    /// unstable at boot, and the kernel keeps time with refined-jiffies, which counts a tick as
    /// 999,848 ns while its periodic tick is set 1,000,000 ns apart. Images built before the
    /// fingerprint epoch 5 boot so.
    #[default]
    Kernel,
    /// `clocksource=jiffies` (`jiffies`, or `on`; Milestone 319): each tick counts exactly 1 ms.
    /// A busy guest's clock still runs at about 0.44 of the virtual TSC, and it reads in steps of
    /// 1 ms.
    Jiffies,
    /// `tsc=reliable` and a TSC step of [`FINE_TSC_STEP`] (`tsc`; Milestone 323, the default of
    /// an image built at the fingerprint epoch 5): the watchdog is off, and the guest's clocks
    /// are the virtual TSC itself, read in steps of 2 us.
    Tsc,
}

impl GuestClock {
    /// The word of `--exact-tick` and of `/etc/hydo/exact-tick`.
    pub fn parse(w: &str) -> Option<GuestClock> {
        match w {
            "off" => Some(GuestClock::Kernel),
            "on" | "jiffies" => Some(GuestClock::Jiffies),
            "tsc" => Some(GuestClock::Tsc),
            _ => None,
        }
    }
    /// The words this clock adds to the guest kernel's command line.
    pub fn cmdline(self) -> &'static str {
        match self {
            GuestClock::Kernel => "",
            GuestClock::Jiffies => " clocksource=jiffies",
            GuestClock::Tsc => " tsc=reliable",
        }
    }
    /// The virtual TSC's step of a fresh VM (with the PMU branch clock).
    pub fn tsc_step(self) -> u64 {
        match self {
            GuestClock::Tsc => FINE_TSC_STEP,
            _ => BOOT_TSC_STEP,
        }
    }
}

/// The program's command line (`[--ram-mib N] [--vcpus N] [--cpu v2|v3] [--cpu-cache on|off]
/// [--exact-tick off|jiffies|tsc] --control boot serve|one <bzImage> <initramfs> <disk.img> <outdir>
/// ["<schedule>"]`, read as hvx_explore read it), then [`run`] over the text port (requests and commands on `io.input`, reports on
/// `io.out`). The plain `one`/`serve` modes and `--control one` (the shell-init images') are
/// refused since M145.
pub fn main_with(args: &[String], o: Options, mut io: Io) -> i32 {
    let mut a: Vec<String> = args.to_vec();
    let (mut control_one, mut control_boot) = (false, false);
    let (mut ram_mib, mut vcpus, mut cpu_v3, mut cpu_cache) = (None, None, false, false);
    let mut clock = GuestClock::Kernel;
    let mut clock_jitter = false;
    let (mut cmos_clock, mut ram_tree, mut exit_tick) = (false, false, false);
    let mut disk_base = false;
    while a.len() > 2
        && matches!(
            a[1].as_str(),
            "--ram-mib"
                | "--vcpus"
                | "--cpu"
                | "--cpu-cache"
                | "--exact-tick"
                | "--clock-jitter"
                | "--cmos-clock"
                | "--ram-hash"
                | "--tick-landing"
                | "--disk-base"
                | "--control"
        )
    {
        if a[1] == "--control" && a[2] == "boot" {
            control_boot = true;
            a.drain(1..3);
            continue;
        }
        if a[1] == "--control" {
            control_one = true;
            a.remove(1);
            continue;
        }
        match a[1].as_str() {
            "--ram-mib" => match ram_mib_parse(&a[2], "--ram-mib", &mut io.diag) {
                Some(n) => ram_mib = Some(n),
                None => return 2,
            },
            "--cpu" => {
                if a[2] == "v3" {
                    cpu_v3 = true;
                } else if a[2] != "v2" {
                    let _ = writeln!(io.diag, "hvx_explore: --cpu {}: expected v2 or v3", a[2]);
                    return 2;
                }
            }
            "--cpu-cache" => match a[2].as_str() {
                "on" => cpu_cache = true,
                "off" => cpu_cache = false,
                v => {
                    let _ = writeln!(io.diag, "hydo-hvx: --cpu-cache {v}: expected on or off");
                    return 2;
                }
            },
            "--clock-jitter" => match a[2].as_str() {
                "on" => clock_jitter = true,
                "off" => clock_jitter = false,
                v => {
                    let _ = writeln!(io.diag, "hydo-hvx: --clock-jitter {v}: expected on or off");
                    return 2;
                }
            },
            "--cmos-clock" => match a[2].as_str() {
                "on" => cmos_clock = true,
                "off" => cmos_clock = false,
                v => {
                    let _ = writeln!(io.diag, "hydo-hvx: --cmos-clock {v}: expected on or off");
                    return 2;
                }
            },
            "--ram-hash" => match a[2].as_str() {
                "tree" => ram_tree = true,
                "chain" => ram_tree = false,
                v => {
                    let _ = writeln!(io.diag, "hydo-hvx: --ram-hash {v}: expected tree or chain");
                    return 2;
                }
            },
            "--disk-base" => match a[2].as_str() {
                "on" => disk_base = true,
                "off" => disk_base = false,
                v => {
                    let _ = writeln!(io.diag, "hydo-hvx: --disk-base {v}: expected on or off");
                    return 2;
                }
            },
            "--tick-landing" => match a[2].as_str() {
                "exit" => exit_tick = true,
                "exact" => exit_tick = false,
                v => {
                    let _ = writeln!(
                        io.diag,
                        "hydo-hvx: --tick-landing {v}: expected exit or exact"
                    );
                    return 2;
                }
            },
            "--exact-tick" => match GuestClock::parse(&a[2]) {
                Some(c) => clock = c,
                None => {
                    let _ = writeln!(
                        io.diag,
                        "hydo-hvx: --exact-tick {}: expected off, jiffies (or on) or tsc",
                        a[2]
                    );
                    return 2;
                }
            },
            _ => match vcpus_parse(&a[2], "--vcpus", &mut io.diag) {
                Some(n) => vcpus = Some(n),
                None => return 2,
            },
        }
        a.drain(1..3);
    }
    if a.len() < 6 {
        let _ = writeln!(io.diag, "usage: {} [--ram-mib N] [--vcpus N] [--cpu v2|v3] [--cpu-cache on|off] [--exact-tick off|jiffies|tsc] [--clock-jitter on|off] [--cmos-clock on|off] [--ram-hash tree|chain] [--tick-landing exit|exact] [--disk-base on|off] --control boot serve|one <bzImage> <initramfs> <disk.img> <outdir> [\"<schedule>\"]", a.first().map(String::as_str).unwrap_or("hydo-hvx"));
        return 2;
    }
    if !control_boot || control_one {
        let _ = writeln!(
            io.diag,
            "hydo-hvx: plain one/serve and --control one were the shell-init images' modes, deleted in Milestone 145; use --control boot serve|one (an agent image)"
        );
        return 2;
    }
    // the schedule is read by hydo-schedule (M142), as every schedule the engine runs
    let parse = |s: Option<&String>| s.and_then(|t| Schedule::parse(t).ok());
    let mode = match a[1].as_str() {
        "one" => match parse(a.get(6)) {
            Some(s) => Mode::One(s),
            None => {
                let _ = writeln!(io.diag, "hvx_explore: bad schedule");
                return 2;
            }
        },
        "serve" if a.get(6).is_some_and(|t| t != "|") => match parse(a.get(6)) {
            Some(s) => Mode::Serve { boot: Some(s) },
            None => {
                let _ = writeln!(io.diag, "hvx_explore: bad boot schedule");
                return 2;
            }
        },
        "serve" => Mode::Serve { boot: None },
        m => {
            let _ = writeln!(io.diag, "hvx_explore: unknown mode {m}");
            return 2;
        }
    };
    let start = Start {
        mode,
        kernel: PathBuf::from(&a[2]),
        initrd: PathBuf::from(&a[3]),
        image: PathBuf::from(&a[4]),
        outdir: PathBuf::from(&a[5]),
        ram_mib,
        vcpus,
        cpu_v3,
        cpu_cache,
        clock,
        clock_jitter,
        cmos_clock,
        ram_tree,
        exit_tick,
        disk_base,
    };
    let port = Box::new(crate::text::TextPort::new(io.input, io.out));
    run(start, o, port, io.diag)
}

/// The engine: boot as `start` says and serve the host over `port` (diagnostics to `diag`).
/// The exit status as the program's.
pub fn run(
    start: Start,
    mut o: Options,
    port: Box<dyn Port>,
    mut diag: Box<dyn Write + std::marker::Send>,
) -> i32 {
    let t_start = now();
    let mut ram_mib = EXP_MEM_MIB;
    if let Some(v) = o.ram_mib_env.clone() {
        match ram_mib_parse(&v, hydo_config::registry::HVX_EXPLORE_RAM_MIB, &mut diag) {
            Some(n) => ram_mib = n,
            None => return 2,
        }
    }
    if let Some(v) = o.vcpus_env.clone() {
        match vcpus_parse(&v, hydo_config::registry::HVX_EXPLORE_VCPUS, &mut diag) {
            Some(n) => o.vcpus = n,
            None => return 2,
        }
    }
    if let Some(n) = start.ram_mib {
        ram_mib = n;
    }
    if let Some(n) = start.vcpus {
        o.vcpus = n;
    }
    if start.cpu_v3 {
        o.cpu_v3 = true;
    }
    if o.cpu_v3 {
        let _ = writeln!(diag, "hvx_explore: guest CPU x86-64-v3 (AVX/AVX2)");
    }
    if start.cpu_cache {
        o.cpu_cache = true;
    }
    if start.clock_jitter {
        o.clock_jitter = true;
        let _ = writeln!(
            diag,
            "hydo-hvx: each read of the guest's TSC moves it by a seeded amount (HVX_VM_TSC_JITTER)"
        );
    }
    if o.cpu_cache {
        let _ = writeln!(
            diag,
            "hydo-hvx: the guest's CPUID describes its caches (HVX_VM_CPU_CACHE)"
        );
    }
    if start.cmos_clock {
        let _ = writeln!(
            diag,
            "hydo-hvx: the guest has the CMOS clock (HVX_VM_CMOS_CLOCK, the fingerprint epoch 9)"
        );
    }
    if start.ram_tree {
        let _ = writeln!(
            diag,
            "hydo-hvx: the fingerprints hash guest RAM by its tree of page hashes (the fingerprint epoch 9)"
        );
    }
    if start.exit_tick {
        let _ = writeln!(
            diag,
            "hydo-hvx: a tick lands at the guest's next exit after its branch (HVX_VM_EXIT_TICK, the fingerprint epoch 9)"
        );
    }
    let outdir = start.outdir.clone();
    let _ = std::fs::create_dir(&outdir);
    let pt = match pt_setup(&mut o, &outdir, &mut diag) {
        Ok(p) => p,
        Err(()) => return 1,
    };
    if ram_mib != EXP_MEM_MIB {
        let _ = writeln!(diag, "hvx_explore: guest RAM {ram_mib} MiB");
    }
    if o.vcpus > 1 {
        let _ = writeln!(
            diag,
            "hvx_explore: {} vCPUs in in-kernel turns (HVX_VM_SMP_SCHED){}",
            o.vcpus,
            if o.park {
                "; vCPUs 1.. parked (halted, IF=0) until the guest can start them"
            } else {
                ""
            }
        );
    }
    let map = |p: &Path, diag: &mut dyn Write| match Mapped::open(p) {
        Ok(m) => Some(m),
        Err(e) => {
            let _ = writeln!(diag, "{}: {e}", p.display());
            None
        }
    };
    let (Some(image), Some(initrd), Some(base)) = (
        map(&start.kernel, &mut diag),
        map(&start.initrd, &mut diag),
        map(&start.image, &mut diag),
    ) else {
        return 1;
    };
    let (_p1_off, _p1_len, p2_off, p2_len) = match boot::mbr_partitions(base.bytes()) {
        Ok(p) => p,
        Err(m) => {
            let _ = writeln!(diag, "{m}");
            return 1;
        }
    };
    let mut cmdbase = boot::ROOTFS_CMDLINE.to_string();
    // Milestones 319 and 323 (`guest.exact_tick`): the TSC fails the kernel's clocksource watchdog
    // at boot, so without a word the guest keeps time with refined-jiffies, which counts a tick
    // as 999,848 ns, while the periodic tick on the one-shot TSC-deadline timer sets each next
    // tick 1,000,000 ns after the one before. The tick is then programmed 152 ns later per tick
    // that passed: 18 ms late after 2 minutes of uptime. An idle guest does not notice (a HLT
    // jumps to the deadline), but a busy one needs that much virtual time per tick, and its
    // clock nearly stops. `clocksource=jiffies` counts a tick as 1,000,000 ns, the tick's own
    // period (M319). `tsc=reliable` turns the watchdog off, so the clocks are the virtual TSC,
    // and the fine step makes a read cost 2 us of it instead of 82 us (M323).
    cmdbase.push_str(start.clock.cmdline());
    if let Some(x) = &o.cmdline_extra {
        cmdbase = format!("{cmdbase} {x}");
        ccap(&mut cmdbase, 1024);
    }
    let base_runs = nonzero_runs(base.bytes());
    let disk_len = base.bytes().len() as u64;
    // Milestone 527 (tentative number): the module reads the image file itself when the disk
    // has a base file; the bitmaps say which pages the file gives
    let image_file = std::fs::File::open(&start.image).ok();
    let base_bits = base_bitmaps(&base_runs, disk_len, p2_off, p2_len);
    let disk_base = o.disk_base.unwrap_or(start.disk_base);
    if o.disk_base == Some(true) || (disk_base && disk_len > HVX_DISK_MAX) {
        let _ = writeln!(
            diag,
            "hydo-hvx: the disk reads the image file as the guest touches it (HVX_SET_DISK_BASE{})",
            if o.disk_base.is_some() {
                ", HYDO_HVX_DISK_BASE"
            } else {
                ", the fingerprint epoch 10"
            }
        );
    }
    let (reaper, reaper_join) = if o.reaper {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vm>(0);
        let j = std::thread::Builder::new()
            .name("hvx-reaper".into())
            .spawn(move || {
                for vm in rx {
                    drop(vm);
                }
            })
            .ok();
        (j.as_ref().map(|_| tx), j)
    } else {
        (None, None)
    };
    let boot_line = {
        let ncpus = if o.vcpus > 1 && !o.park { o.vcpus } else { 1 };
        let mut scratch = vec![0u8; (ram_mib << 20) as usize];
        let mut w = Vec::new();
        boot::load_bzimage_n(
            &mut scratch,
            image.bytes(),
            initrd.bytes(),
            "console=ttyS0",
            ncpus,
            &mut w,
        )
        .ok()
    };
    let mut core = Core {
        e: std::sync::Arc::new(Env {
            mem_size: ram_mib << 20,
            image,
            initrd,
            base,
            disk_len,
            p2_off,
            p2_len,
            cmdbase,
            base_runs,
            tsc_step: start.clock.tsc_step(),
            cmos_clock: start.cmos_clock,
            ram_tree: start.ram_tree,
            exit_tick: start.exit_tick,
            image_file,
            disk_base,
            base_bits,
        }),
        outdir,
        port,
        diag,
        budget: 0,
        c: Ctl::zero(),
        snaps: (0..ctl::MAX_SNAPS).map(|_| None).collect(),
        ctl_one: false,
        q_old_quantum: 0,
        q_old_seed: 0,
        q_turns0: 0,
        pp_old_period: 0,
        pp_old_tsc: 0,
        ss_br0: [0; HVX_SCHED_MAX_VCPUS],
        ss_turns0: [0; HVX_SCHED_MAX_VCPUS],
        vs_br0: [0; HVX_SCHED_MAX_VCPUS],
        vs_t0: [0; HVX_SCHED_MAX_VCPUS],
        con: hvx_console::zeroed_box(),
        pmu_noted: false,
        device_noted: false,
        oom: None,
        reaper,
        reaper_join,
        boot_line,
        prep: None,
        prep_on: false,
        prep_lock: None,
        prep_pass: false,
        based: false,
        based_noted: false,
        ph: [0.0; 21],
        ph_t0: 0.0,
        ph_calls: 0,
        ph_extra: String::new(),
        pt,
        sim_dropped: false,
        spare: Vec::new(),
        reuse_on: false,
        fresh_tpl: None,
        bp: None,
        ew: crate::exitwin::Track::default(),
        kernel: start.kernel.clone(),
        kernel_syms: None,
        o,
    };
    if let Mode::One(schedule) = &start.mode {
        let sc = Sched::from_schedule(schedule);
        if !Core::agent_guest_ok(&sc) {
            diag!(
                core,
                "hvx_explore: an agent image's schedule has the guest part \"run\" only"
            );
            return 2;
        }
        if let Some(r) = sc.refusal() {
            core.no_run("one", &format!("ERROR refused: {r}"));
            return 0;
        }
        core.ctl_one = true;
        let (r, mut b) = core.agent_boot(&sc, "one");
        if r != -4 {
            core.agent_boot_result(&mut b, "one", r, t_start);
            core.teardown(&mut b);
            return 0;
        }
        core.c.boot_s1 = false;
        core.c.phase = "workload";
        core.boot_prof_print(&b, "one");
        if core.o.phases {
            core.ph_reset();
        }
        core.run_sched(b, "one", &sc);
        return 0;
    }
    let bsc = match &start.mode {
        Mode::Serve { boot: Some(s) } => Sched::from_schedule(s),
        _ => Sched::empty(),
    };
    let (r, mut b) = core.agent_boot(&bsc, "boot");
    core.agent_boot_result(&mut b, "boot", r, t_start);
    let reuse = core.o.reuse
        && core.o.vcpus == 1
        && core.pt.is_none()
        && !core.o.pt_trace_vm
        && core.e.p2_off.is_multiple_of(4096)
        && core.e.p2_len.is_multiple_of(4096);
    if reuse {
        // Milestone 525 (tentative number): a worker that resets its VM in place holds one VM at
        // a time, also at its start: the boot's VM goes before the first run's is made. When
        // every worker of a pool held its boot's VM and made its first run's VM ahead, five
        // workers of the four-service stack took the bare-metal machine from 30,605 MiB
        // available to 7,176 MiB before their first runs.
        drop(b.vm.take());
    }
    core.teardown(&mut b);
    // Milestone 525 (tentative number): the memory this engine holds beside its VMs, so that a
    // pool sizes its other workers by what this one really holds
    let held = core.held_bytes() >> 20;
    if core.o.phases {
        // what the process holds in anonymous memory then, beside the count of its snapshots
        let anon = rss_kb("RssAnon:") >> 10;
        diag!(core, "PHASES held held_mib={held} rss_anon_mib={anon}");
    }
    core.emit(EngineMsg::Ready(Ready::holding(now() - t_start, held)));
    // the pool of kept VMs replaces the VMs made ahead
    core.reuse_on = reuse;
    core.prep_on = core.o.prepare && !reuse;
    core.start_prep();
    core.serve_loop();
    0
}

/// `main` of the engine program over the process's own streams, with the options its `main`
/// read from the environment.
pub fn main_stdio(args: &[String], o: Options) -> i32 {
    let io = Io {
        out: Box::new(std::io::LineWriter::new(std::io::stdout())),
        input: Box::new(std::io::BufReader::new(std::io::stdin())),
        diag: Box::new(std::io::stderr()),
    };
    main_with(args, o, io)
}

#[cfg(test)]
mod tests {
    /// Milestone 516 (tentative number): one process at a time holds the pool's lock for a VM made
    /// ahead; a second open of the file (another worker's engine) does not get it until the first
    /// lets it go.
    #[test]
    fn one_worker_holds_the_lock_for_a_vm_made_ahead() {
        let p = std::env::temp_dir().join(format!("hydo-hvx-ahead-{}.lock", std::process::id()));
        let p = p.to_str().unwrap().to_string();
        let a = super::try_lock(&p).expect("the first lock");
        assert!(super::try_lock(&p).is_none());
        drop(a);
        assert!(super::try_lock(&p).is_some());
        let _ = std::fs::remove_file(&p);
    }

    /// Milestone 323: the words of `/etc/hydo/exact-tick` and `--exact-tick`, and what each
    /// clock puts on the command line and into the TSC. M319's `jiffies` (and its program word
    /// `on`) keep their meaning, and an image without the file boots exactly as before.
    #[test]
    fn each_guest_clock_has_its_words_and_its_step() {
        use super::{GuestClock, BOOT_TSC_STEP, FINE_TSC_STEP};
        assert_eq!(GuestClock::parse("tsc"), Some(GuestClock::Tsc));
        assert_eq!(GuestClock::parse("jiffies"), Some(GuestClock::Jiffies));
        assert_eq!(GuestClock::parse("on"), Some(GuestClock::Jiffies));
        assert_eq!(GuestClock::parse("off"), Some(GuestClock::Kernel));
        assert_eq!(GuestClock::parse("TSC"), None);
        assert_eq!(GuestClock::default(), GuestClock::Kernel);
        assert_eq!(GuestClock::Kernel.cmdline(), "");
        assert_eq!(GuestClock::Jiffies.cmdline(), " clocksource=jiffies");
        assert_eq!(GuestClock::Tsc.cmdline(), " tsc=reliable");
        assert_eq!(GuestClock::Kernel.tsc_step(), BOOT_TSC_STEP);
        assert_eq!(GuestClock::Jiffies.tsc_step(), BOOT_TSC_STEP);
        // 1 us of the 1.6 GHz TSC; a read then costs two steps, 2 us
        assert_eq!(GuestClock::Tsc.tsc_step(), FINE_TSC_STEP);
        assert_eq!(FINE_TSC_STEP, 1_600);
        assert_eq!(BOOT_TSC_STEP, 0x10000);
    }

    /// Milestone 461 (tentative number): a phase out of host time with short turns on several
    /// vCPUs names the turn; at the default turn, or on one vCPU, it stays `TIMEOUT <phase>`.
    #[test]
    fn a_short_turn_out_of_host_time_is_named() {
        use super::short_turn_end;
        let v = short_turn_end("workload", 900.0, 4, 1024, 1 << 20).unwrap();
        assert!(v.starts_with("ERROR host time workload: "), "{v}");
        assert!(hydo_engine_proto::is_host_time(&v), "{v}");
        assert!(
            v.contains("q=1024 guest branches on 4 vCPUs are 1024 times shorter"),
            "{v}"
        );
        assert!(v.contains("--run-limit"), "{v}");
        assert_eq!(short_turn_end("check", 900.0, 1, 1024, 1 << 20), None);
        assert_eq!(short_turn_end("check", 900.0, 2, 1 << 20, 1 << 20), None);
        assert_eq!(short_turn_end("check", 900.0, 2, 0, 1 << 20), None);
    }

    /// Milestone 348: a boot whose agent lines filled the buffer ends with an ERROR that says
    /// so; the wall limit and a VM's error keep their verdicts.
    #[test]
    fn a_full_line_buffer_ends_the_phase_with_its_own_error() {
        use super::{phase_end, LINES_FULL};
        assert_eq!(phase_end(-2, "workload"), "TIMEOUT workload");
        assert_eq!(phase_end(-1, "check"), "ERROR vm check");
        let v = phase_end(LINES_FULL, "check");
        assert!(v.starts_with("ERROR agent lines full check: "), "{v}");
        assert!(v.contains("16 MiB") && v.contains("errors: false"), "{v}");
    }

    /// Milestone 470 (tentative number): `--cmos-clock on|off` and `--ram-hash tree|chain`, and
    /// Milestone 476's `--tick-landing exit|exact` (an image of the fingerprint epoch 9:
    /// hydo-engine passes `on`, `tree` and `exit`); another word stops the program before any VM
    /// with a message that names the option.
    #[test]
    fn the_epoch_9_options_take_their_words_only() {
        use std::io::Write;
        use std::sync::{Arc, Mutex};
        #[derive(Clone, Default)]
        struct Buf(Arc<Mutex<Vec<u8>>>);
        impl Write for Buf {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        for (opt, bad, want) in [
            (
                "--cmos-clock",
                "yes",
                "--cmos-clock yes: expected on or off",
            ),
            (
                "--ram-hash",
                "fnv",
                "--ram-hash fnv: expected tree or chain",
            ),
            (
                "--tick-landing",
                "late",
                "--tick-landing late: expected exit or exact",
            ),
        ] {
            let d = Buf::default();
            let io = super::Io {
                out: Box::new(std::io::sink()),
                input: Box::new(std::io::Cursor::new(Vec::new())),
                diag: Box::new(d.clone()),
            };
            let args: Vec<String> = ["hydo-hvx", opt, bad, "--control", "boot", "serve"]
                .iter()
                .map(|s| s.to_string())
                .chain(["k", "i", "d", "o"].iter().map(|s| s.to_string()))
                .collect();
            let o = super::Options::from_env(&hydo_config::Env::default());
            assert_eq!(super::main_with(&args, o, io), 2);
            let m = String::from_utf8(d.0.lock().unwrap().clone()).unwrap();
            assert!(m.contains(want), "{m}");
        }
    }

    /// `hydo run` finds the note by its mark, and the note names the module's limit.
    #[test]
    fn an_images_runs_on_threads_are_one_threads() {
        // Milestone 467: a large image is read on several threads
        let len = crate::par::PAR_MIN * 2 + 3 * 4096 + 5;
        let mut p = vec![0u8; len];
        let part = len.div_ceil(crate::par::PAR_MAX).next_multiple_of(4096);
        for at in [
            0,
            4095,
            4096 * 7,
            part - 1,
            part,
            part + 4096,
            len / 2,
            len - 1,
        ] {
            p[at] = 1;
        }
        for b in p[part - 3 * 4096..part + 2 * 4096].iter_mut() {
            *b = 2;
        }
        assert_eq!(super::nonzero_runs(&p), super::nonzero_runs_at(&p, 0));
        assert_eq!(super::nonzero_runs(&[]), Vec::new());
    }

    #[test]
    fn console_full_note_starts_with_its_mark() {
        let n = super::console_full_note(65536);
        assert!(n.starts_with(super::CONSOLE_FULL_MARK));
        assert_eq!(super::CONSOLE_FULL_MARK, "hvx: console full");
        assert!(n.contains("reached the 65536 bytes"));
        assert!(n.contains("first 65536"));
        assert_eq!(super::CONSOLE_CUT_SUFFIX, ".console-cut");
    }

    /// M205: with several vCPUs and the host-call port, a run call ends at HC_SMP_CAP exits
    /// (so the port's buffer cannot fill between two reads), and only there; one vCPU, a VM
    /// without the port, an earlier stop or a smaller run budget keep the call as before.
    #[test]
    fn several_vcpus_with_the_port_end_their_calls_often_enough() {
        use super::{hc_smp_cap, HC_SMP_CAP, HC_SMP_QUIET};
        // at most half the port's buffer between two reads, one 4-byte OUT per exit
        assert!(HC_SMP_CAP as usize * 4 <= crate::abi::HVX_HC_SZ / 2);
        // quiet guests stop at the module's own cadence (HVX_MAX_INKERNEL_EXITS)
        assert_eq!(HC_SMP_CAP * HC_SMP_QUIET as u64, 1 << 16);
        assert!(hc_smp_cap(2, true, false, 0, 0));
        assert!(hc_smp_cap(8, true, true, HC_SMP_CAP + 1, 0));
        assert!(hc_smp_cap(2, true, false, 0, HC_SMP_CAP + 1));
        // one vCPU: a record ends the call itself (M138); no port: nothing to read
        assert!(!hc_smp_cap(1, true, false, 0, 0));
        assert!(!hc_smp_cap(2, false, false, 0, 0));
        // an earlier send, or a smaller run budget, ends the call first
        assert!(!hc_smp_cap(2, true, true, 100, 0));
        assert!(!hc_smp_cap(2, true, false, 0, 16));
    }
}
