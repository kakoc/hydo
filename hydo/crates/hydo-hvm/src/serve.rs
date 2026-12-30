//! hv/hvm/explore/serve.c (`hvmx`) in Rust: the explorer's run engine on the Mac. It boots an
//! agent image (every image `hydo build` makes since M136) under lock-step control from its first
//! instruction, the host taking the snapshots S0 and S1 where it decides; serves `CTL`, `RESUME`
//! and `QUIT`; runs `one` schedule from a fresh boot under the same control; and speaks hvx's
//! lock-step protocol (M119, M121, M126, M130); the protocol's lines are in hydo-engine-proto's
//! crate documentation. Every function here keeps its C name, and every output line its C text.
//! The C engine was deleted in Milestone 147 (`git show 145c456:hv/hvm/explore/serve.c`).
//!
//! The shell-init images' paths (a plain boot to the init's S0/S1 markers, `RUN` with the guest
//! part typed on the console and the init's markers, `--control one` from such an image's S1, and
//! the engine's own SPIN re-run of a RUN) were deleted in Milestone 145.
//!
//! # What is particular to the Mac engine (from serve.c's header)
//!
//! - **The clock is the exit count.** `at=` in every EVENT, SENT, STOP and SEND is `M.exits`,
//!   where hvx has the instruction clock. A queued send is typed at the first stop whose exit
//!   count is at least its `at`, before the guest runs again (exact to the exit). Kicks and the
//!   spin observer's own exits are not exits, so every stop is a pure function of the run.
//! - **The cadence** is the schedule's `rb=<n>` (exits from the phase's start), default 65,536.
//! - **Stops** (`why`): `start` before a phase runs, `resume` after a RESUME restore, `send` at
//!   the exit where a queued send is due, `cadence`, and `exit` when the guest stops (halt, idle,
//!   exit budget, SPIN) before the run's error RESULT.
//! - **SNAP** is refused while a typed send is not acknowledged unless `retype` is given: input
//!   still in the UART's receive queue is in no snapshot (M116), so RESUME types every such send
//!   again right after the restore; queued sends are part of the snapshot. A snapshot keeps the
//!   run's tick jitter (`tj=`) and forced preemption points (`pct=`), and its RESUME restores
//!   them (the state search, docs/design/state-search.md; until then such a SNAP was refused).
//!   At most 64 snapshots; a second SNAP with a name replaces the first.
//! - **TIME** `<tokens>` at a workload stop replaces the timing from that stop on, as on KVM.
//! - **The controlled boot** (M121): an agent image has hydo-agent as `/init` and no S0/S1
//!   markers; the host takes `SNAP S0` and `SNAP S1` in the boot phase, END prints
//!   `RESULT boot ...` and then READY. A CTL restores the host's S1, arms the host part, types
//!   nothing (guest part `run`) and its first stop is `why=resume` with S1's stop number. With
//!   `--control boot one` the host's `SNAP S1` arms the host part and the run goes on in
//!   `phase=workload` from that stop. The kernel command line gets ` quiet loglevel=1`.
//! - **DISKOFF and CUT** (M126): DISKOFF ends the workload (at the host's CONT the workload
//!   fingerprint `wfp` is taken, the disk faults and timing tokens go off, and the run goes on in
//!   `phase=check`); CUT is a power cut (the workload fingerprint is taken, only the flushed disk
//!   bytes survive, and the run goes on in a VM restored from the host's S0 in
//!   `phase=recovery`, queued input DROPped). END in the check or recovery phase fingerprints
//!   there (`fp = fnv(wfp, that)`).
//! - **The data disk** (`HVM_DISK=<NAME>-arm64-disk.img`, the virtio-blk device): `disk=none`,
//!   `ioerr:P`, `cut` and `lying:P` with `dseed=` arm hvx's seeded fault classes (the same seed
//!   gives the same per-request decisions). The disk boots with the flush-aware class armed at
//!   probability 0, so the guest negotiates FLUSH (write-back caching) as hvx's guests do.
//! - **Timing tokens counted in exits:** forced preemption points (`pct=<hex seed> pctn=<points>
//!   [pctk=<exits>, default 20000]`: that many seeded exits among the first `pctk` of the workload
//!   make the timer due at once; the RESULT gains `pctf=` and `pctw=`) and tick jitter (`tj=`,
//!   `tjx=`: timer interrupts delayed by a seeded number of exits; the RESULT gains `tjk=` and
//!   `tjn=`). Host tokens only hvx applies (`pp=`, `xt*`, `q*`, `cf=`, `cfn`) are refused.
//! - **Exit-free spin loops** ([`crate::spin`], hv/hvm/spin/RESEARCH.md): exact-repeat loops are
//!   resolved in every run; counter loops need the rewind mode (a copy-on-write checkpoint at
//!   every exit, several times slower), which the host chooses: a schedule with `spin=rewind` (or
//!   `HVM_SPIN_REWIND=1`) runs its workload, check and recovery phases in it, and a SNAP keeps the
//!   mode for its RESUME. The rewind mode keeps the stops pure (the checkpoint is taken at the
//!   loop top of every exit after the stop hook, and the guest makes no exit between it and the
//!   rewind). A SPIN under control is not re-run here: the host runs the schedule again with
//!   `spin=rewind` (hydo-control, M130). A schedule that completes plainly gives the same
//!   fingerprint with the rewind mode on.
//! - **Guest RAM:** `--ram-mib N` before the mode, else `HVM_MEM_MB`, else 1024 MiB; 256..8192.
//!   Snapshots keep RAM in `HVM_SNAP_DIR` (default `/tmp/hvm-snap`): since Milestone 335 as RAM
//!   bases that guest RAM is mapped from privately and that engines with the same bytes share
//!   (`crate::mem`, docs/design/mac-cow.md); with `HVM_RAM_SHARE=0` in an unlinked file each, which
//!   a restore copies back.
//! - **The image's epoch:** `--image-epoch N` before the mode (none: this hydo's). An image built
//!   before the fingerprint epoch 4 hashes its disks byte by byte; from epoch 4 on by their tree
//!   hash (Milestone 290, [`crate::disk`]).
//!
//! Since M142's typed calls the engine core takes typed values: requests and commands at a stop
//! come through a [`Port`] (`hydo_hvx::port`: hydo-engine's [`ChanPort`](hydo_hvx::port::ChanPort)
//! in process, or [`TextPort`](hydo_hvx::text::TextPort) reading hvmx's request lines in the
//! program), reports go out as [`EngineMsg`] values, and every schedule is a typed
//! [`Schedule`] (hydo-schedule; the C engine's own host-part parser is not ported). [`run`] is the
//! typed entry, [`main_with`] the program's `main` (its argv, and the text at the boundary).

use crate::fnv::{fnv, fnv_u64, mix64, OFFSET};
use crate::layout::*;
use crate::machine::{Mach, Pct, Tjit};
use crate::mem::{Base, Mem};
use crate::virtio::{self, disk_cmd_ranges, BlkCfg, F_DROP, F_ERROR, F_UNFLUSHED};
use crate::vmm::{now_s, VSnap, VmOpts, Vmm, NSR, SR};
use crate::{catch_fatal, fatal, say, Diag};
use hydo_engine_proto::{
    Answer, DiskOff, EngineMsg, Event, HostCmd, Phase, Ready, Request, RunResult, SendAnswer, Sent,
    Stop, StopWhy,
};
use hydo_hvx::cstr;
use hydo_hvx::port::{Cmd, Port, Req};
use hydo_schedule::{Disk, HostToken, Schedule};
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};

const CTL_MAX_SENDS: usize = hydo_engine_proto::MAX_SENDS;
/// Named snapshots a worker keeps (the host's S0 and S1, an inspection's stop and its branches,
/// docs/design/agent-environments.md). A free slot costs nothing; a used one what its state
/// differs from the RAM base and the disk image by.
const CTL_MAX_SNAPS: usize = 64;
/// the UART receive queue
const CTL_SEND_MAX: usize = 4096;
/// Milestone 263: the reboots one run may take (docs/design/devices.md).
const REBOOT_MAX: u32 = 64;
/// the cadence without rb=: hvx's run calls return every 2^16 retired exits
const CTL_RB_DEFAULT: u64 = 65536;
const RAM_MIN_MIB: u64 = 256;
/// 8 GiB since Milestone 179 (4096 before): RAM from 1 GiB to 9 GiB, far below the 36-bit IPA
/// space `hv_vm_create(NULL)` gives (64 GiB).
const RAM_MAX_MIB: u64 = 8192;

/// Where the engine's lines go and where the host's come from.
pub struct Io {
    /// stdout: the protocol (each line flushed)
    pub out: Box<dyn Write + Send>,
    /// stdin: requests, and the host's lines in a controlled run
    pub input: Box<dyn BufRead + Send>,
    /// stderr: diagnostics
    pub diag: Box<dyn Write + Send>,
    /// where HVM_ECHO copies the console (the program: stdout)
    pub echo: Option<Box<dyn Write + Send>>,
}

/// What [`run`] boots and how (hvmx's command line as values): an agent image under lock-step
/// control from its first instruction (`--control boot`, M121).
pub struct Start {
    pub mode: Mode,
    pub kernel: std::path::PathBuf,
    pub initrd: std::path::PathBuf,
    pub outdir: std::path::PathBuf,
    /// `--ram-mib` (None: `HVM_MEM_MB`, else 1024).
    pub ram_mib: Option<u64>,
    /// `--image-epoch`: the fingerprint epoch the image was built at (None: this hydo's). An
    /// image of an epoch before 4 keeps the disks' byte-wise hash in its fingerprints (Milestone
    /// 290, `hydo_image::EpochDefaults::disk_tree`).
    pub image_epoch: Option<u64>,
}

pub enum Mode {
    /// One schedule from a fresh boot (the host's `SNAP S1` in the boot starts its workload),
    /// then exit.
    One(Schedule),
    /// Boot under the host's control with this boot schedule's `rb=` as the cadence (None: an
    /// empty one), then serve requests.
    Serve { boot: Option<Schedule> },
}

/// The engine's options (hvm.c's and serve.c's environment variables, M144's typed group).
pub use hydo_config::hvm::Options as HvmOptions;

/// A run from the workload's start on: what run_rest needs, and what a SNAP keeps (`struct runst`).
#[derive(Clone, Default, Debug)]
struct RunSt {
    tag: String,
    t0: f64,
    from: usize,
    cut: bool,
    rewound: bool,
    pct_n: u32,
    wx0: u64,
    tjinfo: String,
    /// the schedule's disk fault policy, set again in each new boot (Milestone 263)
    dpol: (u64, u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cs {
    Pending,
    Typed,
    Acked,
    Retype,
}

#[derive(Clone, Debug)]
struct CtlSend {
    id: u64,
    at: u64,
    sent: u64,
    state: Cs,
    buf: Vec<u8>,
}

/// What a snapshot carries besides the VM (`struct ctl_book`).
#[derive(Clone, Default, Debug)]
struct Book {
    nstop: u64,
    nev: u64,
    next_id: u64,
    ntyped: u64,
    inh: u64,
    /// the exit count the cadence counts from
    cad0: u64,
    /// console offset up to which lines were reported as EVENTs
    evfrom: usize,
    s: Vec<CtlSend>,
    /// Every send before this index is typed or acknowledged for good, so the scans at each exit
    /// start here (a snapshot's copy marks its typed sends for a retype and starts again at 0).
    lo: usize,
}

/// A snapshot (`struct xsnap`): RAM in an unlinked file, mapped, or (Milestone 335, the
/// default) a RAM base that a restore maps guest RAM from (`crate::mem::Base`).
#[derive(Default)]
struct XSnap {
    v: VSnap,
    m: Mach,
    ram: Option<Mem>,
    /// Which pages of `ram`'s file were ever written ([`snap_store`]); the others are holes.
    held: Vec<bool>,
    base: Option<Base>,
    vio: Option<virtio::Save>,
    con: Vec<u8>,
    /// Milestone 576 (tentative number): this take's root for the list of the pages written
    /// ([`crate::written`]; its own identity when it is a root), and the pages where its bytes may
    /// differ from the root's (sorted)
    root: u64,
    own: Vec<u32>,
}

#[derive(Default)]
struct CtlSnap {
    name: String,
    x: XSnap,
    /// the run's timing at the snapshot (host-side, so not in the VM's snapshot)
    tj: Tjit,
    pct: Pct,
    rs: RunSt,
    k: Book,
    rb: u64,
    used: bool,
    rw: bool,
}

/// The lock-step state (`C`).
struct Ctl {
    on: bool,
    /// 1 = the phase's start stop is due, 2 = a RESUME's
    start: i32,
    ended: i32,
    /// --control boot one: SNAP S1 taken in the boot phase (M121)
    boot_s1: bool,
    /// M126: DISKOFF/CUT given (1), then acted on (2)
    wdone: i32,
    cut: bool,
    /// Milestone 263: a REBOOT was answered at this stop; the reboots of the run so far
    reboot: bool,
    reboots: u32,
    tag: String,
    phase: Phase,
    at: u64,
    rb: u64,
    last_x: u64,
    k: Book,
    endv: String,
    rs: RunSt,
    /// Milestone 468 (tentative number): the host said `QUIET` at the last reported stop, so
    /// until the next reported stop a stop with nothing to report is not reported
    /// ([`Host::ctl_stop`]).
    quiet: bool,
    /// Milestone 484 (tentative number): the class of the last phase that used up its exit
    /// budget, for its verdict's words ([`stop_words`]).
    budget: Option<hydo_engine_proto::budget::Class>,
}

impl Default for Ctl {
    fn default() -> Ctl {
        Ctl {
            on: false,
            start: 0,
            ended: 0,
            boot_s1: false,
            wdone: 0,
            cut: false,
            reboot: false,
            reboots: 0,
            tag: String::new(),
            phase: Phase::Workload,
            at: 0,
            rb: 0,
            last_x: 0,
            k: Book::default(),
            endv: String::new(),
            rs: RunSt::default(),
            quiet: false,
            budget: None,
        }
    }
}

/// Settings read once from the environment.
#[derive(Clone, Debug)]
pub struct Opts {
    pub vm: VmOpts,
    pub ram_mib: u64,
    pub run_exits: u64,
    /// `HVM_WALL_SECS` (`--run-limit SECS`, Milestone 462, tentative number): the host seconds
    /// each phase of a run may take; 0: no limit (the default)
    pub wall_secs: f64,
    pub snap_dir: String,
    pub diag: bool,
    pub diag_chunks: Option<String>,
    pub check_restore: bool,
    pub no_mlock: bool,
    /// HVM_RAM_SHARE (on unless `0`, Milestone 335): snapshots are RAM bases that guest RAM is
    /// mapped from privately, shared with the other engines that have the same bytes
    pub share_ram: bool,
    /// HYDO_PREEMPT_RECORD: write `<tag>.preempt.jsonl`, a record per forced preemption point
    pub preempt_record: bool,
}

/// Everything but the VM (so the run loop's stop hook can borrow it while the VM runs).
struct Host {
    port: Box<dyn Port>,
    diag: Diag,
    outdir: String,
    o: Opts,
    c: Ctl,
    snaps: Vec<CtlSnap>,
    g_ctl_one: bool,
    /// the host's S0 snapshot slot (the recovery VM's start after a CUT)
    g_s0: Option<usize>,
    /// Milestone 468 (tentative number): the lines this engine gave the host, so that a stop
    /// can tell whether it brought anything.
    told: u64,
    spin_hit: bool,
    /// Milestone 462 (tentative number): the guest's clock (counter ticks) where the current phase
    /// or its current boot started, and the guest seconds of its earlier boots
    ph_clock: (u64, f64),
    /// Milestone 511 (tentative number): the guest kernel this engine booted, and its
    /// `System.map` and `.btf` beside it once a `RESOURCES` read them (Err: why there is none).
    kernel: std::path::PathBuf,
    kernel_syms: Option<Result<hydo_contracts::stacks::Parsed, String>>,
}

/// The engine: one VM and the explorer's state around it.
pub struct Engine {
    vm: Vmm,
    h: Host,
}

/// C's `snprintf(buf, cap, ...)`: at most `cap - 1` bytes.
fn ccap(mut b: Vec<u8>, cap: usize) -> Vec<u8> {
    b.truncate(cap - 1);
    b
}
fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

impl Host {
    /// Milestone 511 (tentative number): the guest kernel's `System.map` and `.btf` beside it
    /// (`<kernel>.System.map`, `<kernel>.btf`, where the host's account looks too), read and
    /// parsed once.
    fn kernel_syms(&mut self) -> &Result<hydo_contracts::stacks::Parsed, String> {
        let k = self.kernel.clone();
        self.kernel_syms.get_or_insert_with(|| {
            let beside = |ext: &str| {
                let mut p = k.as_os_str().to_owned();
                p.push(ext);
                std::path::PathBuf::from(p)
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

    fn emit(&mut self, m: EngineMsg) {
        self.told += 1;
        self.port.emit(m);
    }
    fn answer(&mut self, a: Answer) {
        self.told += 1;
        self.port.emit(EngineMsg::Answer(a));
    }
    fn refuse(&mut self, why: String) {
        self.answer(Answer::Refused(why));
    }
    fn say(&self, s: &str) {
        say(&self.diag, s);
    }
    fn result_err(&mut self, tag: &str, v: &str) {
        if let Some(r) = RunResult::new(tag, "0", "0", "0", "", v) {
            self.emit(EngineMsg::Result(Box::new(r)));
        }
    }

    fn snap_find(&self, name: &str) -> Option<usize> {
        self.snaps.iter().position(|s| s.used && s.name == name)
    }

    // ---------------- lock-step control ----------------
    fn ctl_begin(&mut self, tag: &str) {
        self.c = Ctl {
            on: true,
            start: 1,
            tag: lossy(&ccap(tag.as_bytes().to_vec(), 64)),
            phase: Phase::Workload,
            rb: CTL_RB_DEFAULT,
            ..Ctl::default()
        };
    }
    fn ctl_finish(&mut self) {
        self.c.k = Book::default();
        self.c.on = false;
    }
    fn ctl_verdict(&self, vm: &Vmm, r: i32, from: usize) -> String {
        if r == -3 && !self.c.endv.is_empty() {
            self.c.endv.clone()
        } else {
            last_verdict(vm, from)
        }
    }
    fn ctl_type(&mut self, vm: &mut Vmm, i: usize, print: bool) {
        let retype = self.c.k.s[i].state == Cs::Retype;
        let room = vm.rx_room();
        let len = self.c.k.s[i].buf.len() as u32;
        let id = self.c.k.s[i].id;
        if len > room {
            self.say(&format!(
                "hvmx: {}: send {id}: {} of {len} bytes do not fit in the receive queue",
                self.c.tag,
                len - room
            ));
        }
        for j in 0..(len.min(room) as usize) {
            vm.rx_push(self.c.k.s[i].buf[j]);
        }
        self.c.k.s[i].state = Cs::Typed;
        if !retype {
            let at = self.c.at;
            self.c.k.s[i].sent = at;
            self.c.k.ntyped += 1;
            let base = if self.c.k.inh != 0 {
                self.c.k.inh
            } else {
                OFFSET
            };
            let mut h = fnv_u64(at, base);
            h = fnv(&len.to_le_bytes(), h);
            h = fnv(&self.c.k.s[i].buf, h);
            self.c.k.inh = h;
        }
        if print {
            let m = EngineMsg::Sent {
                tag: self.c.tag.clone(),
                sent: Sent {
                    id,
                    at: self.c.at,
                    retype,
                },
            };
            self.emit(m);
        }
    }
    /// Move the book's start past the sends that are settled (typed or acknowledged).
    fn ctl_settle(&mut self) {
        let k = &mut self.c.k;
        while k.lo < k.s.len() && matches!(k.s[k.lo].state, Cs::Typed | Cs::Acked) {
            k.lo += 1;
        }
    }
    /// The next send to type: the pending send due at this stop first in (at, id) order.
    fn ctl_next(&self) -> Option<usize> {
        let mut best: Option<usize> = None;
        for i in self.c.k.lo..self.c.k.s.len() {
            let s = &self.c.k.s[i];
            if s.state != Cs::Pending || s.at > self.c.at {
                continue;
            }
            match best {
                None => best = Some(i),
                Some(b) => {
                    let bs = &self.c.k.s[b];
                    if s.at < bs.at || (s.at == bs.at && s.id < bs.id) {
                        best = Some(i);
                    }
                }
            }
        }
        best
    }
    /// Whether send `i` fits in the receive queue now. A send waits until it fits, so that the
    /// guest reads every byte the host sent (open item 82: the records a recovery boot carries
    /// came as several sends at one stop, and the bytes that did not fit were lost). A send is
    /// never longer than the queue, so it fits once the guest has read what came before it.
    fn ctl_fits(&self, vm: &Vmm, i: usize) -> bool {
        self.c.k.s[i].buf.len() as u32 <= vm.rx_room()
    }
    /// every send due at this stop: retypes first (id order), then (at, id) order, while each
    /// fits in the receive queue
    fn ctl_deliver(&mut self, vm: &mut Vmm) {
        self.ctl_settle();
        for i in self.c.k.lo..self.c.k.s.len() {
            if self.c.k.s[i].state == Cs::Retype {
                self.ctl_type(vm, i, true);
            }
        }
        while let Some(b) = self.ctl_next() {
            if !self.ctl_fits(vm, b) {
                return; // typed at the first exit with room (ctl_due)
            }
            self.ctl_type(vm, b, true);
        }
    }
    fn ctl_due(&mut self, vm: &Vmm) -> bool {
        self.ctl_settle();
        let k = &self.c.k;
        k.s[k.lo..].iter().any(|s| s.state == Cs::Retype)
            || self.ctl_next().is_some_and(|i| self.ctl_fits(vm, i))
    }
    fn ctl_drop_pending(&mut self) {
        for i in 0..self.c.k.s.len() {
            if matches!(self.c.k.s[i].state, Cs::Pending | Cs::Retype) {
                self.c.k.s[i].state = Cs::Acked;
                let m = EngineMsg::Drop {
                    tag: self.c.tag.clone(),
                    id: self.c.k.s[i].id,
                };
                self.emit(m);
            }
        }
    }
    fn ctl_snap_cmd(&mut self, vm: &mut Vmm, name: &str, retype: bool) {
        if self.c.phase != Phase::Workload && self.c.phase != Phase::Boot {
            self.refuse(format!("snap {name} only in the workload or boot phase"));
            return;
        }
        if self.c.wdone != 0 {
            self.refuse(format!("snap {name} after DISKOFF/CUT"));
            return;
        }
        let typed: Vec<u64> = self
            .c
            .k
            .s
            .iter()
            .filter(|s| s.state == Cs::Typed)
            .map(|s| s.id)
            .collect();
        if !typed.is_empty() && !retype {
            let ids = Answer::Snap {
                name: String::new(),
                at: 0,
                retype: typed.clone(),
            }
            .line();
            let ids = ids.rsplit("retype=").next().unwrap_or("").to_string();
            self.refuse(format!("snap {name} unacked={ids}"));
            return;
        }
        let slot = self
            .snap_find(name)
            .or_else(|| self.snaps.iter().position(|s| !s.used));
        let Some(slot) = slot else {
            self.refuse(format!("snap {name} no free slot ({CTL_MAX_SNAPS} names)"));
            return;
        };
        {
            let cs = &mut self.snaps[slot];
            if cs.used {
                // replaced: keep the RAM mapping, drop the rest
                cs.x.con.clear();
                cs.x.vio = None;
                cs.k = Book::default();
            }
        }
        let snap_dir = self.o.snap_dir.clone();
        // the snapshot takes the guest's own instructions at every error path (M306)
        vm.ct_park();
        xsnap_take(
            vm,
            &mut self.snaps[slot].x,
            "ctl",
            &snap_dir,
            self.o.share_ram,
            name == "S0" || name == "S1",
        );
        let mut k = self.c.k.clone();
        for s in &mut k.s {
            if s.state == Cs::Typed {
                s.state = Cs::Retype;
            }
        }
        k.lo = 0;
        let cs = &mut self.snaps[slot];
        cs.k = k;
        cs.rs = self.c.rs.clone();
        cs.rb = self.c.rb;
        cs.used = true;
        cs.rw = vm.sp.rw_on;
        cs.tj = vm.tj;
        cs.pct = vm.pct;
        cs.name = lossy(&ccap(name.as_bytes().to_vec(), 64));
        let at = self.c.at;
        self.answer(Answer::Snap {
            name: name.to_string(),
            at,
            retype: typed,
        });
        if self.g_ctl_one && self.c.phase == Phase::Boot && name == "S1" {
            self.c.boot_s1 = true; // M121: the workload starts here once the host says CONT
        }
    }

    /// TIME: the timing from this stop on (the state search's branch point, as on KVM).
    /// `DISK <host tokens>` (Milestone 313): bad sectors from this stop on, where the host found
    /// a file of a service's storage (`G=...:bad|rot`).
    fn ctl_disk_cmd(&mut self, vm: &mut Vmm, tokens: &str) {
        match disk_cmd_ranges(tokens) {
            Err(e) => self.refuse(format!("disk {e}")),
            Ok(_) if !vm.vio.attached() || vm.vio.blk_idx < 0 => {
                self.refuse("disk without the data disk (HVM_DISK)".into())
            }
            Ok(l) => {
                for (r, rot) in &l {
                    vm.vio.add_bad(r, *rot);
                }
                let at = self.c.at;
                self.answer(Answer::Disk { at });
            }
        }
    }

    fn ctl_time_cmd(&mut self, vm: &mut Vmm, tokens: &str) {
        if self.c.phase != Phase::Workload || self.c.wdone != 0 {
            self.refuse("time only in the workload phase".into());
            return;
        }
        let s = match Schedule::parse(&format!("{tokens} | run")) {
            Ok(s) => s,
            Err(e) => {
                self.refuse(format!("time {e}"));
                return;
            }
        };
        if let Some(bad) = s
            .host
            .iter()
            .find(|t| !hydo_schedule::BRANCH_KEYS.contains(&t.key()))
        {
            self.refuse(format!("time {}= is not a timing token", bad.key()));
            return;
        }
        let mut tj = tick_jitter(&s);
        tj.on = tj_wanted(&tj);
        vm.tj = tj;
        let pct_n = if s.host_token("pct").is_some() {
            num(&s, "pctn").unwrap_or(0) as u32
        } else {
            0
        };
        vm.pct = Pct::default();
        if pct_n != 0 {
            let x = vm.m.exits;
            let k = num(&s, "pctk").unwrap_or(20000);
            vm.pct = Pct::set(num(&s, "pct").unwrap_or(0), pct_n, x, x.wrapping_add(k));
            if vm.pct_log.is_none() && self.o.preempt_record {
                vm.pct_log = Some(Vec::new());
            }
        }
        self.c.rs.pct_n = self.c.rs.pct_n.max(pct_n);
        let at = self.c.at;
        self.answer(Answer::Time { at });
    }

    /// one stop: report, then serve host commands until CONT (false) or END/EOF (true)
    fn ctl_stop(&mut self, vm: &mut Vmm, why: StopWhy) -> bool {
        // HYDO_HVM_PHASES (Milestone 572, tentative number): the stop's own time, without the
        // snapshots and fingerprints of its commands
        let t = vm.ph_now();
        let inner0 = vm.ph_inner();
        let r = self.ctl_stop_inner(vm, why);
        if let (Some(t), Some(ph)) = (t, vm.ph.as_deref()) {
            let inner = vm.ph_inner() - inner0;
            ph.add(
                crate::phases::Part::Stop,
                (t.elapsed().as_secs_f64() - inner).max(0.0),
            );
        }
        r
    }

    fn ctl_stop_inner(&mut self, vm: &mut Vmm, why: StopWhy) -> bool {
        let told = self.told;
        let mut p = self.c.k.evfrom;
        let len = vm.m.console_len as usize;
        let mut q = p;
        while q < len {
            if vm.console[q] == b'\n' {
                let mut e = q;
                if e > p && vm.console[e - 1] == b'\r' {
                    e -= 1;
                }
                self.c.k.nev += 1;
                let m = EngineMsg::Event {
                    tag: self.c.tag.clone(),
                    event: Event {
                        at: self.c.at,
                        n: self.c.k.nev,
                        text: vm.console[p..e].to_vec(),
                    },
                };
                self.emit(m);
                p = q + 1;
            }
            q += 1;
        }
        self.c.k.evfrom = p;
        self.ctl_deliver(vm);
        self.c.k.nstop += 1;
        // Milestone 468 (tentative number): after QUIET, a stop that the cadence or a host call
        // made and that brought no line and typed no send is not reported. It keeps its number,
        // and the run goes on without the host, which would only have continued here.
        if self.c.quiet && self.told == told && matches!(why, StopWhy::Cadence | StopWhy::Hostcall)
        {
            return false;
        }
        self.c.quiet = false;
        let m = EngineMsg::Stop {
            tag: self.c.tag.clone(),
            stop: Stop {
                at: self.c.at,
                n: self.c.k.nstop,
                phase: self.c.phase,
                why,
                dark: false, // cf= runs on hvx only
            },
        };
        self.emit(m);
        loop {
            let cmd = match self.port.command() {
                Cmd::Closed => {
                    self.c.endv = "ERROR control channel closed".into();
                    return true;
                }
                Cmd::Bad(r) => {
                    self.refuse(r);
                    continue;
                }
                Cmd::Host(c) => c,
            };
            match cmd {
                HostCmd::Cont => return false,
                // Milestone 468 (tentative number): the stops that bring nothing, until the next
                // reported stop, go on without the host
                HostCmd::Quiet => {
                    self.c.quiet = true;
                    let at = self.c.at;
                    self.answer(Answer::Quiet { at });
                }
                HostCmd::End(v) => {
                    self.c.endv = lossy(&ccap(v.unwrap_or_default().into_bytes(), 256));
                    return true;
                }
                HostCmd::Send { at, bytes } => {
                    let len = bytes.len();
                    if len == 0 || len > CTL_SEND_MAX {
                        self.refuse(format!("send length {len} not in [1, {CTL_SEND_MAX}]"));
                        continue;
                    }
                    if self.c.k.s.len() >= CTL_MAX_SENDS {
                        self.refuse(hydo_engine_proto::too_many_sends(CTL_MAX_SENDS));
                        continue;
                    }
                    self.c.k.next_id += 1;
                    let id = self.c.k.next_id;
                    self.c.k.s.push(CtlSend {
                        id,
                        at,
                        sent: 0,
                        state: Cs::Pending,
                        buf: bytes,
                    });
                    let i = self.c.k.s.len() - 1;
                    // typed now when it is due, no earlier send waits for room, and it fits
                    if at <= self.c.at && self.ctl_next() == Some(i) && self.ctl_fits(vm, i) {
                        self.ctl_type(vm, i, false);
                        let at = self.c.at;
                        self.answer(Answer::Send(SendAnswer::Typed { id, at }));
                    } else {
                        self.answer(Answer::Send(SendAnswer::Queued { id, at }));
                    }
                }
                HostCmd::Ack(id) => {
                    // the sends are in id order
                    let k = &mut self.c.k;
                    let a = match k.s.binary_search_by_key(&id, |s| s.id) {
                        Err(_) => Answer::Refused(format!("ack {id} unknown")),
                        Ok(i) if k.s[i].state == Cs::Pending => {
                            Answer::Refused(format!("ack {id} not typed yet"))
                        }
                        Ok(i) => {
                            let s = &mut k.s[i];
                            s.state = Cs::Acked;
                            // an acknowledged send is never typed again: its bytes can go
                            s.buf = Vec::new();
                            Answer::Ack(id)
                        }
                    };
                    self.answer(a);
                }
                HostCmd::Snap { name, retype } => self.ctl_snap_cmd(vm, &name, retype),
                HostCmd::Time(tokens) => self.ctl_time_cmd(vm, &tokens),
                HostCmd::Disk(tokens) => self.ctl_disk_cmd(vm, &tokens),
                // docs/design/inspect-stacks.md (Milestone 418): the stop's state for `hydo
                // inspect stacks` and the resource account; it only reads the vCPU and guest RAM
                HostCmd::Dump(path) => match vm.dump(&path) {
                    Ok(bytes) => {
                        let at = self.c.at;
                        self.answer(Answer::Dump { at, bytes });
                    }
                    Err(e) => self.refuse(format!("dump {e}")),
                },
                // Milestone 511 (tentative number): the resource account read here from guest
                // RAM, instead of a DUMP of the RAM to a file that the host reads and deletes
                HostCmd::Resources(path) => {
                    let r = match self.kernel_syms() {
                        Ok(k) => vm.resources(k, &path),
                        Err(e) => Err(e.clone()),
                    };
                    match r {
                        Ok(bytes) => {
                            let at = self.c.at;
                            self.answer(Answer::Resources { at, bytes });
                        }
                        Err(e) => self.refuse(format!("resources {e}")),
                    }
                }
                HostCmd::Reboot => {
                    let no = if !matches!(self.c.phase, Phase::Workload | Phase::Recovery) {
                        Some("only in the workload and recovery phases")
                    } else if self.c.phase == Phase::Workload && self.c.wdone != 0 {
                        Some("after DISKOFF/CUT")
                    } else if self.snap_find("S0").is_none() {
                        Some("without a snapshot S0")
                    } else if self.c.reboots >= REBOOT_MAX {
                        Some("more than 64 times in a run")
                    } else if self.c.rs.pct_n != 0 || vm.tj.on {
                        Some("with tick jitter or pct= (not built)")
                    } else {
                        None
                    };
                    if let Some(no) = no {
                        self.refuse(format!("reboot {no}"));
                        continue;
                    }
                    self.c.reboot = true;
                    let at = self.c.at;
                    self.answer(Answer::Reboot { at });
                    return false;
                }
                HostCmd::DiskOff | HostCmd::Cut => {
                    let cut = matches!(cmd, HostCmd::Cut);
                    let no = if self.c.phase != Phase::Workload {
                        Some("only in the workload phase")
                    } else if self.c.wdone != 0 {
                        Some("after DISKOFF/CUT")
                    } else if cut && self.snap_find("S0").is_none() {
                        Some("without a snapshot S0")
                    } else {
                        None
                    };
                    if let Some(no) = no {
                        self.refuse(format!("{} {no}", if cut { "cut" } else { "diskoff" }));
                        continue;
                    }
                    self.c.wdone = 1;
                    self.c.cut = cut;
                    let at = self.c.at;
                    if cut {
                        self.answer(Answer::Cut { at });
                        return false;
                    }
                    self.answer(Answer::DiskOff(DiskOff { at, cut: false }));
                }
            }
        }
    }

    /// hvm_stop_hook at every loop top of a lock-step phase
    fn ctl_hook(&mut self, vm: &mut Vmm) -> bool {
        let x = vm.m.exits;
        if x == self.c.last_x {
            return false; // a kick or an observer exit: not a new exit
        }
        let prev = self.c.last_x;
        self.c.last_x = x;
        self.c.at = x;
        // Milestone 574 (tentative number): with the clock page an exit can count the guest's
        // reads in memory too, and pass a cadence stop's exit count: the stop comes at the first
        // real exit at or after it. Without a page each exit counts one, and the rule is the
        // multiple's, as before
        let cadence = if vm.m.pv != 0 && x > prev {
            next_cadence(prev, self.c.k.cad0, self.c.rb) <= x
        } else {
            x.wrapping_sub(self.c.k.cad0).is_multiple_of(self.c.rb)
        };
        let why = if self.ctl_due(vm) {
            Some(StopWhy::Send)
        } else if cadence {
            Some(StopWhy::Cadence)
        } else {
            None
        };
        if let Some(w) = why {
            if self.ctl_stop(vm, w) {
                self.c.ended = 1;
                return true;
            }
            if self.c.reboot {
                self.c.ended = 4;
                return true;
            }
        }
        if self.c.boot_s1 {
            self.c.ended = 2;
            return true;
        }
        if self.c.wdone == 1 {
            self.c.wdone = 2;
            self.c.ended = 3;
            return true;
        }
        false
    }
}

/// Milestone 574 (tentative number): the first exit count after `x` where the cadence stops
/// (`ctl_hook`: the exit counts whose distance from `cad0` is a multiple of `rb`). With the clock
/// page the cadence stops at the first real exit at or after it.
fn next_cadence(x: u64, cad0: u64, rb: u64) -> u64 {
    let rb = rb.max(1);
    let d = x.wrapping_sub(cad0) % rb;
    x.saturating_add(rb - d)
}

fn last_verdict(vm: &Vmm, from: usize) -> String {
    let len = vm.m.console_len as usize;
    let c = &vm.console[..len];
    let mut at: Option<usize> = None;
    let mut i = from;
    while i + 12 <= len {
        if &c[i..i + 12] == b"HYDO-ORACLE:" {
            at = Some(i);
        }
        i += 1;
    }
    let Some(at) = at else {
        return "ERROR no verdict".into();
    };
    let mut out = Vec::new();
    let mut i = 0;
    while at + i < len && c[at + i] != b'\n' && c[at + i] != b'\r' && i + 1 < 300 {
        out.push(c[at + i]);
        i += 1;
    }
    lossy(&out)
}

fn stop_name(s: i32) -> &'static str {
    match s {
        STOP_HALT => "guest halted",
        STOP_IDLE => "guest idle with no timer",
        STOP_LIMIT => "exit budget exhausted",
        STOP_SPIN => hydo_engine_proto::SPIN_WORDS,
        STOP_SPIN_COUNTER => hydo_engine_proto::SPIN_COUNTER_WORDS,
        STOP_HUNG => crate::virtio::HUNG_WORDS,
        STOP_HOST_TIME => "the limit of host time",
        STOP_SPIN_LOOP => hydo_engine_proto::SPIN_WORDS, // with its address: [`stop_words`]
        _ => "?",
    }
}

/// Milestone 462 (tentative number): the verdict of a phase that the guest's stop `why` ended,
/// in which the guest's clock moved `guest_secs`. A phase out of its host time (`HVM_WALL_SECS`,
/// `--run-limit SECS`) whose guest clock crawls (`crawl`, the crawl watcher's measure since
/// Milestone 469, tentative number) or moved less than [`hydo_engine_proto::SLOW_CLOCK`] of it
/// ran slow because the engine's clock moves only at VM exits: `ERROR host time <phase>: ...`,
/// which the explorer counts as not run. Any other such phase ends as hvx's does at its default
/// turn, `TIMEOUT <phase>`: the Mac engine runs one vCPU, so no turn made it slow
/// ([`hydo_engine_proto::host_time_end`]).
fn phase_end(
    why: i32,
    phase: &str,
    wall_secs: f64,
    guest_secs: f64,
    crawl: Option<&str>,
    budget: Option<hydo_engine_proto::budget::Class>,
    found: &[u64],
) -> String {
    if why == STOP_HOST_TIME {
        return hydo_engine_proto::host_time_end(phase, wall_secs, guest_secs, crawl);
    }
    format!("ERROR {phase}: {}", stop_words(why, budget, found))
}

/// Milestone 484 (tentative number): [`stop_name`], and for a used-up exit budget the words of
/// its class ([`hydo_engine_proto::budget::Class::verdict_words`]) when the window counted it.
fn stop_words(why: i32, budget: Option<hydo_engine_proto::budget::Class>, found: &[u64]) -> String {
    match (why, budget) {
        (STOP_LIMIT, Some(c)) => format!("{} {}", stop_name(why), c.verdict_words()),
        (STOP_SPIN_LOOP, _) if !found.is_empty() => hydo_engine_proto::spin_loops_words(found),
        _ => stop_name(why).to_string(),
    }
}

/// Milestone 514 (tentative number): the addresses of the start schedule's `loop=`
/// ([`crate::loops`]); a later run's `loop=` changes nothing, because the loop clock counts from
/// the start of the conversation.
pub fn start_loops(mode: &Mode) -> Vec<u64> {
    let s = match mode {
        Mode::One(s) => Some(s),
        Mode::Serve { boot } => boot.as_ref(),
    };
    match s.and_then(|s| s.host_token("loop")) {
        Some(hydo_schedule::HostToken::Loop(l)) => l.clone(),
        _ => Vec::new(),
    }
}

fn tj_wanted(t: &Tjit) -> bool {
    t.n_explicit != 0 || (t.permille != 0 && t.max_delay != 0)
}

/// The host tokens hvx alone applies: the first one's refusal
/// ([`crate::machine::host_token_problem`]).
fn host_token_problem(s: &Schedule) -> Option<String> {
    crate::machine::host_token_problem(s)
}

/// The disk policy of the host part (serve.c parse_disk): (seed, classes, probability).
fn disk_policy(s: &Schedule) -> (u64, u32, u32) {
    let (c, p) = match s.disk() {
        Disk::None => (0, 0),
        Disk::Cut => (F_UNFLUSHED, 100),
        Disk::IoErr(p) => (F_ERROR, p as u32),
        Disk::Lying(p) => (F_DROP, p as u32),
    };
    (s.dseed(), c, p)
}

fn num(s: &Schedule, key: &str) -> Option<u64> {
    match s.host_token(key)? {
        HostToken::Tj(v)
        | HostToken::Tjpm(v)
        | HostToken::Tjmax(v)
        | HostToken::Tjlo(v)
        | HostToken::Tjhi(v)
        | HostToken::Pct(v)
        | HostToken::Pctn(v)
        | HostToken::Pctk(v)
        | HostToken::Rb(v) => Some(*v),
        _ => None,
    }
}

/// The tick jitter of the host part (serve.c parse_tj; left off: run_once turns it on). Its
/// delays are counted in exits (`tjmax=` default 1000).
fn tick_jitter(s: &Schedule) -> Tjit {
    let mut t = Tjit::default();
    if let Some(HostToken::Tjx(l)) = s.host_token("tjx") {
        for (tick, delay) in l.iter().take(TJ_MAX_EXPLICIT) {
            t.ek[t.n_explicit] = *tick;
            t.ed[t.n_explicit] = *delay as u32;
            t.n_explicit += 1;
        }
        return t;
    }
    let Some(seed) = num(s, "tj") else {
        return t;
    };
    t.seed = seed;
    t.permille = num(s, "tjpm").unwrap_or(10) as u32;
    t.max_delay = num(s, "tjmax").unwrap_or(1000) as u32;
    t.lo = num(s, "tjlo").unwrap_or(0);
    t.hi = num(s, "tjhi").unwrap_or(0);
    if t.permille == 0 || t.max_delay == 0 {
        t = Tjit::default();
    }
    t
}

/// `snap = ram` for a snapshot's own copy of guest RAM (`HVM_RAM_SHARE=0`): the same bytes as a
/// plain copy, written only where they differ (Milestone 179). `held[k]` says whether page k of the
/// snapshot's file was ever written; a page that was not is a hole and reads as zeros, so a zero
/// page of RAM over it is left alone and the hole is never read. Reading a hole made the kernel
/// give the file a page of zeros, which cost as much as copying it: every snapshot of a guest of
/// 3 GiB read 3 GiB, whatever the guest used (Milestone 487, tentative number).
fn snap_store(snap: &mut [u8], held: &mut [bool], ram: &[u8]) {
    assert_eq!(snap.len(), ram.len());
    let pages = snap.chunks_mut(PG as usize).zip(ram.chunks(PG as usize));
    for ((d, s), h) in pages.zip(held.iter_mut()) {
        if *h {
            if d != s {
                d.copy_from_slice(s);
            }
        } else if !crate::mem::is_zero(s) {
            d.copy_from_slice(s);
            *h = true;
        }
    }
}

/// `ram = snap`, the restore's half of [`snap_store`]: a page the snapshot holds is copied where it
/// differs, and a page it does not hold (zero) clears a page of RAM that is not zero, without
/// reading the snapshot's hole. Each page written is added to `wrote` (offset, length; adjacent
/// pages joined): the only bytes whose instructions the host must make coherent, because a page
/// the host did not write holds the bytes it held before (Milestone 487, tentative number).
fn snap_load(ram: &mut [u8], snap: &[u8], held: &[bool], wrote: &mut Vec<(usize, usize)>) {
    assert_eq!(snap.len(), ram.len());
    let pg = PG as usize;
    let pages = ram.chunks_mut(pg).zip(snap.chunks(pg));
    for (k, ((d, s), &h)) in pages.zip(held.iter()).enumerate() {
        let changed = if h {
            d != s && {
                d.copy_from_slice(s);
                true
            }
        } else {
            !crate::mem::is_zero(d) && {
                d.fill(0);
                true
            }
        };
        if changed {
            let at = k * pg;
            match wrote.last_mut() {
                Some((a, n)) if *a + *n == at => *n += d.len(),
                _ => wrote.push((at, d.len())),
            }
        }
    }
}

/// [`snap_load`] of the pages `pages` only (16 KiB page numbers, sorted; Milestone 576, tentative
/// number): each page as [`snap_load`] does it. Every other page must hold the snapshot's bytes
/// already ([`crate::written`]), so the bytes after it are [`snap_load`]'s.
fn snap_load_pages(
    ram: &mut [u8],
    snap: &[u8],
    held: &[bool],
    pages: &[u32],
    wrote: &mut Vec<(usize, usize)>,
) {
    assert_eq!(snap.len(), ram.len());
    let pg = PG as usize;
    for &k in pages {
        let k = k as usize;
        let at = k * pg;
        if at >= ram.len() {
            continue;
        }
        let end = (at + pg).min(ram.len());
        let (d, s) = (&mut ram[at..end], &snap[at..end]);
        let changed = if held[k] {
            d != s && {
                d.copy_from_slice(s);
                true
            }
        } else {
            !crate::mem::is_zero(d) && {
                d.fill(0);
                true
            }
        };
        if changed {
            match wrote.last_mut() {
                Some((a, n)) if *a + *n == at => *n += end - at,
                _ => wrote.push((at, end - at)),
            }
        }
    }
}

/// The first page (16 KiB) where `ram` is not what [`snap_load`] makes of `snap` (Milestone 576,
/// tentative number: `HYDO_HVM_WRITTEN_CHECK`).
fn snap_differs(ram: &[u8], snap: &[u8], held: &[bool]) -> Option<usize> {
    let pg = PG as usize;
    ram.chunks(pg)
        .zip(snap.chunks(pg))
        .zip(held.iter())
        .position(|((d, s), &h)| if h { d != s } else { !crate::mem::is_zero(d) })
}

/// [`snap_store`] on `threads` threads, each on its own run of pages (Milestone 572, tentative
/// number): the same bytes and the same pages held as on one thread.
fn snap_store_par(snap: &mut [u8], held: &mut [bool], ram: &[u8], threads: usize) {
    let pg = PG as usize;
    let per = held.len().div_ceil(threads.max(1)).max(1);
    if threads <= 1 || per >= held.len() {
        return snap_store(snap, held, ram);
    }
    std::thread::scope(|sc| {
        for ((d, h), r) in snap
            .chunks_mut(per * pg)
            .zip(held.chunks_mut(per))
            .zip(ram.chunks(per * pg))
        {
            sc.spawn(move || snap_store(d, h, r));
        }
    });
}

/// [`snap_load`] on `threads` threads, each on its own run of pages (Milestone 572, tentative
/// number): the same bytes, and the same list of the pages written, as on one thread. A restore of
/// a guest of 1 GiB took 31 ms on one thread, most of it reading every page of guest RAM.
fn snap_load_par(
    ram: &mut [u8],
    snap: &[u8],
    held: &[bool],
    wrote: &mut Vec<(usize, usize)>,
    threads: usize,
) {
    let pg = PG as usize;
    let per = held.len().div_ceil(threads.max(1)).max(1);
    if threads <= 1 || per >= held.len() {
        return snap_load(ram, snap, held, wrote);
    }
    let parts: Vec<Vec<(usize, usize)>> = std::thread::scope(|sc| {
        let hs: Vec<_> = ram
            .chunks_mut(per * pg)
            .zip(snap.chunks(per * pg))
            .zip(held.chunks(per))
            .map(|((r, s), h)| {
                sc.spawn(move || {
                    let mut w = Vec::new();
                    snap_load(r, s, h, &mut w);
                    w
                })
            })
            .collect();
        hs.into_iter()
            .map(|h| h.join().expect("a restore's copy thread"))
            .collect()
    });
    for (i, part) in parts.into_iter().enumerate() {
        for (a, n) in part {
            let at = a + i * per * pg;
            match wrote.last_mut() {
                Some((x, m)) if *x + *m == at => *m += n,
                _ => wrote.push((at, n)),
            }
        }
    }
}

/// `xsnap_take`
///
/// `named`: the base is named by its RAM tree hash, so that another engine whose snapshot has the
/// same bytes finds it (the host's S0 and S1, which every worker of an exploration takes with the
/// same bytes). Another snapshot (a run's own, mid-run) gets a base of its own without the hash
/// (Milestone 340).
fn xsnap_take(vm: &mut Vmm, s: &mut XSnap, name: &str, snap_dir: &str, share: bool, named: bool) {
    let t = vm.ph_now();
    xsnap_take_inner(vm, s, name, snap_dir, share, named);
    vm.ph_add(crate::phases::Part::Snap, t);
}

fn xsnap_take_inner(
    vm: &mut Vmm,
    s: &mut XSnap,
    name: &str,
    snap_dir: &str,
    share: bool,
    named: bool,
) {
    if share {
        // a new base of the RAM as it is (made before the one it replaces goes, so a base of the
        // same bytes is found and kept)
        let ram = vm.ram.bytes();
        let key = if named {
            crate::ramtree::hash_bytes_zskip(OFFSET, ram, crate::ramtree::threads())
        } else {
            0
        };
        match Base::make(snap_dir, ram, key, named) {
            Ok((b, _)) => {
                // S0 and S1: guest RAM mapped from the new base at once, so that the boot's
                // pages stop being this engine's own. A run's own snapshot leaves guest RAM as it
                // is mapped until the run's end: mapping it again made every page fault in again
                // and the instruction cache made coherent over the whole base, two thirds of such
                // a snapshot's time on a 1 GiB guest (Milestone 340). A base dropped while guest
                // RAM is still mapped from it stays readable through the mapping.
                if named {
                    vm.rebase(&b);
                }
                s.base = Some(b);
            }
            Err(e) => fatal(1, &format!("hvmx: snapshot {name}: {e}")),
        }
    } else if s.ram.is_none() {
        match Mem::file_backed(snap_dir, name, vm.ram_size as usize) {
            Ok(m) => {
                s.held = vec![false; m.len().div_ceil(PG as usize)];
                s.ram = Some(m);
            }
            Err(e) => fatal(1, &format!("{e}")),
        }
    }
    s.v = vm.vtake();
    s.m = vm.m;
    if !share {
        let threads = vm.copy_threads;
        snap_store_par(
            s.ram.as_mut().unwrap().bytes_mut(),
            &mut s.held,
            vm.ram.bytes(),
            threads,
        );
        // Milestone 576 (tentative number): RAM holds this take's bytes. The host's S0 and S1 are
        // roots of the list of the pages written; a run's own snapshot keeps the list's root
        let (root, own) = vm.wp_take(crate::written::next_id(), named);
        s.root = root;
        s.own = own;
    }
    if vm.vio.attached() {
        s.vio = Some(vm.vio.save());
    }
    s.con = vm.console[..vm.m.console_len as usize].to_vec();
}

/// `xsnap_restore`: a fresh VM, not just a fresh vCPU.
fn xsnap_restore(vm: &mut Vmm, s: &XSnap, check: bool) {
    let t = vm.ph_now();
    xsnap_restore_inner(vm, s, check);
    vm.ph_add(crate::phases::Part::Restore, t);
}

fn xsnap_restore_inner(vm: &mut Vmm, s: &XSnap, check: bool) {
    use crate::phases::Part;
    if let Some(b) = &s.base {
        // the run's pages are dropped, and every page reads the base until it is written
        vm.fresh_vm_from(b);
        vm.spin_reset();
    } else {
        let t = vm.ph_now();
        vm.fresh_vm();
        vm.spin_reset();
        vm.ph_add(Part::RestoreVm, t);
        let t = vm.ph_now();
        let mut wrote = Vec::new();
        let threads = vm.copy_threads;
        let snap = s.ram.as_ref().expect("a snapshot").bytes();
        // Milestone 576 (tentative number): when the list of the pages written knows the snapshot's
        // root, only the listed pages and the snapshot's own can differ
        let listed = vm.wp_restore_pages(s.root, &s.own);
        let known = listed.is_some();
        let seen = if let Some(pages) = listed {
            snap_load_pages(vm.ram.bytes_mut(), snap, &s.held, &pages, &mut wrote);
            pages.len()
        } else {
            snap_load_par(vm.ram.bytes_mut(), snap, &s.held, &mut wrote, threads);
            s.held.len()
        };
        if let Some(ph) = vm.ph.as_deref() {
            use crate::phases::Count;
            ph.count(Count::RestoreSeen, seen as u64);
            let n: usize = wrote.iter().map(|w| w.1).sum();
            ph.count(Count::RestoreWrote, n.div_ceil(PG as usize) as u64);
        }
        vm.ph_add(Part::RestoreCopy, t);
        let t = vm.ph_now();
        let p = vm.ram.ptr();
        for (at, n) in wrote {
            crate::hv::icache_invalidate(p.wrapping_add(at), n);
        }
        vm.ph_add(Part::RestoreIcache, t);
        if known && vm.wp.as_deref().is_some_and(|w| w.check) {
            if let Some(k) = snap_differs(vm.ram.bytes(), snap, &s.held) {
                fatal(
                    3,
                    &format!("hvm: HYDO_HVM_WRITTEN_CHECK: page {k} differs from the snapshot after a restore of the pages written"),
                );
            }
        }
        vm.wp_sync(s.root, &s.own, true);
    }
    vm.vput(&s.v);
    vm.m = s.m;
    let n = vm.m.console_len as usize;
    vm.console[..n].copy_from_slice(&s.con[..n]);
    if let Some(v) = &s.vio {
        vm.vio.restore(v);
    }
    vm.rx_head = 0;
    vm.rx_tail = 0;
    if check {
        let r = vm.vtake();
        for i in 0..31 {
            if r.x[i] != s.v.x[i] {
                vm.say(&format!(
                    "hvmx: restore: x{i} {:x} != {:x}",
                    r.x[i], s.v.x[i]
                ));
            }
        }
        if r.pc != s.v.pc || r.cpsr != s.v.cpsr || r.fpcr != s.v.fpcr || r.fpsr != s.v.fpsr {
            vm.say("hvmx: restore: pc/cpsr/fpcr/fpsr differ");
        }
        if r.q != s.v.q {
            vm.say("hvmx: restore: SIMD registers differ");
        }
        for i in 0..NSR {
            if r.ok[i] != s.v.ok[i] || r.sr[i] != s.v.sr[i] {
                vm.say(&format!(
                    "hvmx: restore: sysreg {i} (0x{:x}) ok {}/{} {:x} != {:x}",
                    SR[i], r.ok[i], s.v.ok[i], r.sr[i], s.v.sr[i]
                ));
            }
        }
    }
}

impl Engine {
    /// HVMX_DIAG=1: per-component hashes of the end state into <outdir>/<tag>.diag
    fn diag(&self, tag: &str, phase: &str) {
        if !self.h.o.diag {
            return;
        }
        let vm = &self.vm;
        let path = format!("{}/{tag}.diag", self.h.outdir);
        let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        else {
            return;
        };
        let s = vm.vtake();
        let mut t = String::new();
        use std::fmt::Write as _;
        let cl = vm.m.console_len;
        let _ = writeln!(
            t,
            "{phase} console {:016x} len {cl}",
            fnv(&vm.console[..cl as usize], OFFSET)
        );
        for i in 0..31 {
            let _ = writeln!(t, "{phase} x{i} {:016x}", s.x[i]);
        }
        let _ = writeln!(
            t,
            "{phase} pc {:016x} cpsr {:016x} fpcr {:x} fpsr {:x}",
            s.pc, s.cpsr, s.fpcr, s.fpsr
        );
        for i in 0..32 {
            let _ = writeln!(t, "{phase} q{i} {:016x}", fnv(&s.q[i].0, OFFSET));
        }
        for i in 0..NSR {
            let _ = writeln!(t, "{phase} sr{i} {} {:016x}", s.ok[i], s.sr[i]);
        }
        let _ = writeln!(
            t,
            "{phase} mach {:016x} exits {} vtime {}",
            vm.m.hash_pv(fnv(&vm.m.without_stats().bytes(), OFFSET)),
            vm.m.exits,
            vm.m.vtime
        );
        // the system-call clock's counts (Milestone 507, tentative number)
        if let Some(l) = vm.sc_stats() {
            let _ = writeln!(t, "{phase} {l}");
        }
        let ram = vm.ram.bytes();
        let mut o = 0usize;
        while (o as u64) < vm.ram_size {
            let _ = writeln!(
                t,
                "{phase} ram@{o:08x} {:016x}",
                mix64(&ram[o..o + (1 << 20)], OFFSET)
            );
            o += 1 << 20;
        }
        let _ = f.write_all(t.as_bytes());
        if let Some(ch) = &self.h.o.diag_chunks {
            for c in ch.split(',').filter(|c| !c.is_empty()) {
                let o = cstr::strtoull0(c.as_bytes());
                let p = format!("{}/{tag}.{phase}.{o:x}.bin", self.h.outdir);
                let o = o as usize;
                if o + (1 << 20) <= ram.len() {
                    let _ = std::fs::write(p, &ram[o..o + (1 << 20)]);
                }
            }
        }
    }

    fn save_log(&self, tag: &str, from: usize) {
        let path = format!("{}/{tag}.log", self.h.outdir);
        let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        else {
            return;
        };
        let len = self.vm.m.console_len as usize;
        if len > from {
            let _ = f.write_all(&self.vm.console[from..len]);
        }
    }

    /// run one phase under lock-step: the phase's start (or resume) stop, then stops at due sends
    /// and the cadence; -3 when the host ended the run (END), -4 (--control boot one) at the stop
    /// where the host took S1 and said CONT, -7 at the host's DISKOFF/CUT, -1 when the guest
    /// stopped (the reason in `why`)
    fn run_to(&mut self, why: &mut i32) -> i32 {
        if self.h.c.start != 0 {
            let w = if self.h.c.start == 2 {
                StopWhy::Resume
            } else {
                StopWhy::Start
            };
            if self.h.c.start == 2 {
                self.h.c.k.nstop = self.h.c.k.nstop.wrapping_sub(1); // the snapshot's own stop, again
            } else {
                self.h.c.k.cad0 = self.vm.m.exits;
            }
            self.h.c.start = 0;
            self.h.c.at = self.vm.m.exits;
            if self.h.ctl_stop(&mut self.vm, w) {
                return -3;
            }
            if std::mem::take(&mut self.h.c.reboot) {
                return -8;
            }
            if self.h.c.boot_s1 {
                return -4;
            }
            if self.h.c.wdone == 1 {
                self.h.c.wdone = 2;
                return -7;
            }
        }
        self.h.c.last_x = self.vm.m.exits;
        self.h.c.ended = 0;
        self.vm.max_exits = self.vm.m.exits + self.h.o.run_exits;
        self.vm.bw.begin(self.vm.m.exits, self.vm.max_exits);
        self.h.c.budget = None;
        let h = &mut self.h;
        let s = self.vm.run_until(None, &mut |vm| h.ctl_hook(vm));
        match self.h.c.ended {
            2 => return -4,
            3 => return -7,
            4 => {
                self.h.c.reboot = false;
                return -8;
            }
            0 => {}
            _ => return -3,
        }
        self.h.c.at = self.vm.m.exits;
        // Milestone 484 (tentative number): what the guest did in the phase's last exits, in
        // the engine's log before the stop, where the host reads it with the guest's state
        if s == STOP_LIMIT {
            let sum = self.vm.budget_summary(self.h.c.phase.name());
            self.h.say(&sum.line(hydo_engine_proto::budget::HVM));
            self.h.say(&sum.data_line(hydo_engine_proto::budget::HVM));
            self.h.c.budget = Some(sum.class());
        }
        if self.h.ctl_stop(&mut self.vm, StopWhy::Exit) {
            return -3;
        }
        if std::mem::take(&mut self.h.c.reboot) {
            return -8;
        }
        *why = s;
        -1
    }

    /// The lock-step part of a schedule: its `rb=` taken out (the cadence; 0 = none), and whether
    /// its run is in the rewind mode (`spin=rewind`, or HVM_SPIN_REWIND=1).
    fn ctl_sched(&self, s: &Schedule) -> (Schedule, u64, bool) {
        let rw = self.vm.sp.rw_on || s.host_token("spin").is_some();
        let rb = num(s, "rb").unwrap_or(0);
        let mut t = s.clone();
        t.host.retain(|h| !matches!(h, HostToken::Rb(_)));
        (t, rb, rw)
    }

    /// CTL <tag> <schedule>: restore the host's S1 (snapshot slot `cs`) and continue its book.
    fn ctl_request(&mut self, tag: &str, sched: &Schedule, cs: usize) {
        let base = self.vm.sp.rw_on;
        let (s, rb, rw) = self.ctl_sched(sched);
        let check = self.h.o.check_restore;
        xsnap_restore(&mut self.vm, &self.h.snaps[cs].x, check);
        self.vm.loop_restart();
        self.h.ctl_begin(tag);
        self.h.c.k = self.h.snaps[cs].k.clone();
        self.h.c.start = 2; // the first stop is S1's own again
        if rb != 0 {
            self.h.c.rb = rb;
        }
        self.h.spin_hit = false;
        self.vm.sp.rw_on = rw; // M130: the run's phases in the rewind mode
        self.run_once(tag, &s, rw);
        self.vm.sp.rw_on = base;
        if self.h.c.on {
            self.h.ctl_finish();
        }
    }

    /// the boot under control: -3 at the host's END, -4 (--control boot one) at the stop where
    /// the host took S1 and said CONT, -1 when the guest stopped (`why`)
    fn agent_boot(&mut self, tag: &str, rb: u64, why: &mut i32) -> i32 {
        self.h.ctl_begin(tag);
        self.h.c.phase = Phase::Boot;
        if rb != 0 {
            self.h.c.rb = rb;
        }
        self.h.c.rs = RunSt {
            tag: tag.to_string(),
            t0: now_s(),
            ..RunSt::default()
        };
        self.run_to(why)
    }
    fn agent_boot_result(&mut self, tag: &str, r: i32, why: i32, t0: f64) {
        let mut wfp = 0;
        let verdict = if r == -3 {
            wfp = self.vm.xfp();
            self.h.ctl_verdict(&self.vm, r, 0)
        } else {
            format!(
                "ERROR boot: {}",
                stop_words(why, self.h.c.budget, &self.vm.loops_found)
            )
        };
        let verdict =
            hydo_engine_proto::loop_clock::found_verdict(verdict, "boot", &self.vm.loops_found);
        self.save_log(tag, 0);
        let k = &self.h.c.k;
        let extras = format!(" stops={} typed={} inh={:016x}", k.nstop, k.ntyped, k.inh);
        self.result(tag, fnv_u64(wfp, wfp), wfp, now_s() - t0, &extras, &verdict);
        self.h.ctl_finish();
    }

    /// A RESULT: `fp`, `wfp`, the run's seconds (one decimal), the extras (` key=value...`).
    fn result(&mut self, tag: &str, fp: u64, wfp: u64, secs: f64, extras: &str, verdict: &str) {
        // HYDO_HVM_PHASES (Milestone 572, tentative number): where the host time went since the
        // last result, in the engine's log before the RESULT
        if let Some(l) = self.vm.phases_line(tag) {
            self.h.say(&l);
        }
        let r = RunResult::new(
            tag,
            &format!("{fp:016x}"),
            &format!("{wfp:016x}"),
            &format!("{secs:.1}"),
            extras,
            verdict,
        );
        match r {
            Some(r) => self.h.emit(EngineMsg::Result(Box::new(r))),
            None => self.h.say(&format!(
                "hvmx: {tag}: a RESULT that does not read back: {verdict}"
            )),
        }
    }
    /// RESUME <tag> <snapshot>: continue a controlled run from a SNAP in a fresh VM
    fn ctl_resume(&mut self, tag: &str, name: &str) {
        let Some(i) = self.h.snaps.iter().rposition(|s| s.used && s.name == name) else {
            self.h.result_err(tag, &format!("ERROR no snapshot {name}"));
            return;
        };
        let check = self.h.o.check_restore;
        xsnap_restore(&mut self.vm, &self.h.snaps[i].x, check);
        self.vm.loop_restart();
        // the timing of the run the snapshot was taken in (none for S0, S1 and every snapshot
        // of a run without timing tokens: what a RESUME found before snapshots kept it)
        self.vm.tj = self.h.snaps[i].tj;
        self.vm.pct = self.h.snaps[i].pct;
        self.vm.pct_log = (self.h.snaps[i].rs.pct_n != 0 && self.h.o.preempt_record).then(Vec::new);
        self.h.ctl_begin(tag);
        self.h.c.k = self.h.snaps[i].k.clone();
        self.h.c.start = 2;
        self.h.c.rb = self.h.snaps[i].rb;
        let mut rs = self.h.snaps[i].rs.clone();
        rs.tag = lossy(&ccap(tag.as_bytes().to_vec(), 64));
        rs.t0 = now_s();
        self.h.spin_hit = false;
        let base = self.vm.sp.rw_on;
        self.vm.sp.rw_on = self.h.snaps[i].rw;
        if let Some(ct) = self.vm.ct.as_mut() {
            ct.begin();
        }
        self.run_rest(rs);
        self.vm.sp.rw_on = base;
        if self.h.c.on {
            self.h.ctl_finish();
        }
    }

    /// (the guest part of an agent image's schedule is empty: the guest's faults are the host
    /// controller's; serve_loop and engine_main refuse any other)
    fn unsupported(&self, s: &Schedule) -> Option<&'static str> {
        let att = self.vm.vio.attached();
        if !att && s.host_token("disk").is_some() && s.disk() != Disk::None {
            return Some("disk faults and power cuts need the data disk (HVM_DISK)");
        }
        if (!att || self.vm.vio.blk_idx < 0)
            && s.main_host()
                .iter()
                .any(|t| hydo_schedule::BLOCK_KEYS.contains(&t.key()))
        {
            return Some("block faults (torn=, mis=, lse=, hang=) need the data disk (HVM_DISK)");
        }
        None
    }

    /// One schedule: arm the host part and run it (`run_once`); the host types everything.
    fn run_once(&mut self, tag: &str, s: &Schedule, rewound: bool) {
        let t0 = now_s();
        if let Some(hw) = host_token_problem(s) {
            self.h.result_err(tag, &format!("UNSUPPORTED on hvm: {hw}"));
            return;
        }
        if let Some(u) = self.unsupported(s) {
            self.h.result_err(tag, &format!("UNSUPPORTED on hvm: {u}"));
            return;
        }
        let (dseed, dcl, dpr) = disk_policy(s);
        let tj = tick_jitter(s);
        let pct_seed = num(s, "pct").unwrap_or(0);
        let pct_n = if s.host_token("pct").is_some() {
            num(s, "pctn").unwrap_or(0) as u32
        } else {
            0
        };
        let pct_k = num(s, "pctk").unwrap_or(20000);
        let from = self.vm.m.console_len as usize;
        self.vm.trace_line(&format!("RUN {tag}"));
        self.vm.vio.set_fault(dseed, dcl, dpr);
        // Milestone 313: the block faults (inert without their tokens)
        let (bcfg, lse) = BlkCfg::from_schedule(s);
        self.vm.vio.set_block(bcfg, &lse);
        let mut rs = RunSt {
            tag: lossy(&ccap(tag.as_bytes().to_vec(), 64)),
            t0,
            from,
            rewound,
            pct_n,
            dpol: (dseed, dcl, dpr),
            ..RunSt::default()
        };
        if tj_wanted(&tj) {
            // the jitter covers the workload only, like the disk fault
            self.vm.tj = tj;
            self.vm.tj.on = true;
            rs.tjinfo = format!(" tjk={}", self.vm.m.vtime / TJ_PERIOD);
        }
        rs.wx0 = self.vm.m.exits;
        if pct_n != 0 {
            let x = self.vm.m.exits;
            self.vm.pct = Pct::set(pct_seed, pct_n, x, x.wrapping_add(pct_k));
        }
        self.vm.pct_log = (pct_n != 0 && self.h.o.preempt_record).then(Vec::new);
        if let Some(ct) = self.vm.ct.as_mut() {
            ct.begin();
        }
        self.run_rest(rs);
    }

    /// Milestone 263 (docs/design/devices.md): while the host asks for reboots (`r == -8`), end
    /// the boot (its fingerprint into the chain, its console as `<tag>.boot<n>.log`) and go on
    /// in a new one from S0 with the disks' flushed bytes, in the same phase, with the disk
    /// fault policy `dpol`. The last `run_to` result and the chain of the ended boots.
    fn reboots(
        &mut self,
        mut r: i32,
        why: &mut i32,
        from: &mut usize,
        tag: &str,
        dpol: (u64, u32, u32),
    ) -> (i32, Option<u64>) {
        let mut rchain: Option<u64> = None;
        while r == -8 {
            self.h.c.reboots += 1;
            let n = self.h.c.reboots;
            let fp = self.vm.xfp();
            rchain = Some(fnv_u64(fp, rchain.unwrap_or(OFFSET)));
            self.save_log(&format!("{tag}.boot{n}"), *from);
            let durable = self.vm.vio.disk.clone();
            let extra = self.vm.vio.extra_durable();
            // Milestone 313: the block faults go on in the new boot (not a held request)
            let blk = self.vm.vio.block_carry();
            let Some(s0) = self.h.g_s0 else {
                fatal(3, "hvmx: a reboot without the host's S0 snapshot");
            };
            let moved = self.phase_guest_secs();
            xsnap_restore(&mut self.vm, &self.h.snaps[s0].x, self.h.o.check_restore);
            self.h.ph_clock = (self.vm.m.vtime, moved);
            // the clock went back to the boot's: the crawl watcher measures from here
            self.vm.crawl_restart();
            if let Some(ct) = self.vm.ct.as_mut() {
                ct.cut();
            }
            if let (Some(d), Some(du)) = (&mut self.vm.vio.disk, durable) {
                *d = du;
            }
            self.vm.vio.set_extra_durable(extra);
            self.vm.vio.set_fault(dpol.0, dpol.1, dpol.2);
            self.vm.vio.set_block_carry(blk);
            *from = self.vm.m.console_len as usize;
            self.h.ctl_drop_pending();
            self.h.c.start = 1;
            self.h.c.k.evfrom = *from;
            r = self.run_to(why);
        }
        (r, rchain)
    }

    /// Milestone 462 (tentative number): a phase of the run starts now; with `HVM_WALL_SECS` the
    /// run loop ends it after that much host time.
    fn phase_limit(&mut self) {
        let w = self.h.o.wall_secs;
        self.vm.deadline =
            (w > 0.0).then(|| std::time::Instant::now() + std::time::Duration::from_secs_f64(w));
        self.h.ph_clock = (self.vm.m.vtime, 0.0);
        self.vm.crawl_restart();
    }

    /// The guest seconds of the current phase, its earlier boots' included.
    fn phase_guest_secs(&self) -> f64 {
        let (v0, before) = self.h.ph_clock;
        before + self.vm.m.vtime.saturating_sub(v0) as f64 / CNTFRQ as f64
    }

    /// [`phase_end`] of this run; a phase out of its host time gets a line in the engine's log.
    fn phase_end(&self, why: i32, phase: &str) -> String {
        let guest = self.phase_guest_secs();
        if why == STOP_HOST_TIME {
            self.h.say(&format!(
                "hydo-hvm: the {phase} ran out of its {:.0} s of host time (HVM_WALL_SECS, \
                 --run-limit); the guest's clock moved {guest:.3} s in it, at exit {}",
                self.h.o.wall_secs, self.vm.m.exits
            ));
        }
        phase_end(
            why,
            phase,
            self.h.o.wall_secs,
            guest,
            self.vm.crawl.crawling(),
            self.h.c.budget,
            &self.vm.loops_found,
        )
    }

    /// the rest of a run, from the workload's start: a CTL goes on here, a RESUME starts here
    /// Milestone 524 (tentative number): whether a run in which the loop search found loops ends
    /// at the end of the phase `phase` that just ended, instead of going on to the end of the run.
    /// The run is invalid once the search found a loop, and the host runs the schedule again
    /// from the start with every loop it found; a loop of a later phase makes one more round.
    fn search_ends(&self, phase: &str) -> bool {
        if self.vm.loops_found.is_empty() || !self.vm.loop_search {
            return false;
        }
        self.h.say(&format!(
            "hydo-hvm: the loop search found loops at {} by the end of the {phase} (exit {}); the \
             search run ends here, and the host runs the schedule again with them in loop= \
             (Milestone 524)",
            hydo_engine_proto::loop_clock::hex_list(&self.vm.loops_found),
            self.vm.m.exits
        ));
        true
    }

    fn run_rest(&mut self, rs: RunSt) {
        let tag = rs.tag.clone();
        let mut tjinfo = rs.tjinfo.clone();
        let t0 = rs.t0;
        let (mut wfp, mut ffp) = (0u64, 0u64);
        let wx0 = rs.wx0;
        let pct_n = rs.pct_n;
        let mut cut = rs.cut;
        let rewound = rs.rewound;
        let mut why = 0;
        let mut from = rs.from;
        let dpol = rs.dpol;
        self.h.c.rs = rs; // lock-step: what a SNAP in this run carries
        self.phase_limit();
        let r = self.run_to(&mut why);
        // Milestone 263: each reboot the host asked for ends a boot; the run goes on in a new one
        let (r2, rchain) = self.reboots(r, &mut why, &mut from, &tag, dpol);
        let mut r = r2;
        if r == -7 {
            r = 0;
            cut |= self.h.c.cut; // M126: the host's DISKOFF/CUT is its workload marker
        }
        // a TIME at a stop may have switched forced preemption points on (the state search)
        let pct_n = pct_n.max(self.h.c.rs.pct_n);
        let cap = |s: &mut String| {
            if s.len() > 159 {
                s.truncate(159)
            }
        };
        if pct_n != 0 {
            tjinfo.push_str(&format!(
                " pctf={} pctw={}",
                self.vm.pct.fired,
                self.vm.m.exits.wrapping_sub(wx0)
            ));
            cap(&mut tjinfo);
            self.vm.pct = Pct::default();
            if let Some(log) = self.vm.pct_log.take() {
                crate::machine::write_preempt(&self.h.outdir, &tag, &log);
            }
        }
        if self.vm.tj.on {
            tjinfo.push_str(&format!(
                "-{} tjn={}",
                self.vm.m.vtime / TJ_PERIOD,
                self.vm.tj.applied
            ));
            cap(&mut tjinfo);
            self.vm.tj = Tjit::default();
        }
        let mut log_tag = tag.clone();
        let verdict: String;
        'out: {
            if r < 0 && r != -3 {
                self.h.spin_hit |=
                    why == STOP_SPIN || why == STOP_SPIN_COUNTER || why == STOP_SPIN_LOOP;
                verdict = self.phase_end(why, "workload");
                break 'out;
            }
            // Milestone 524 (tentative number): a search run that found loops in the workload
            // ends with it; the verdict names them (below)
            if r != -3 && self.search_ends("workload") {
                verdict = "ERROR workload: the loop search".into();
                break 'out;
            }
            wfp = self.vm.xfp();
            if let Some(ch) = rchain {
                wfp = fnv_u64(wfp, ch); // Milestone 263: the ended boots first
            }
            self.diag(&tag, "w");
            if r == -3 {
                verdict = self.h.ctl_verdict(&self.vm, r, from);
                ffp = wfp;
                break 'out;
            }
            if !cut {
                // same boot: faults off, heal, check
                self.vm.vio.set_fault(0, 0, 0);
                self.vm.vio.block_off();
                if self.h.c.on {
                    self.h.c.phase = Phase::Check;
                    self.h.c.start = 1;
                }
                self.phase_limit();
                r = self.run_to(&mut why);
                if r < 0 && r != -3 {
                    self.h.spin_hit |=
                        why == STOP_SPIN || why == STOP_SPIN_COUNTER || why == STOP_SPIN_LOOP;
                    verdict = self.phase_end(why, "check");
                    break 'out;
                }
                ffp = self.vm.xfp();
                self.diag(&tag, "f");
                verdict = self.h.ctl_verdict(&self.vm, r, from);
                break 'out;
            }
            // power cut: only the flushed disk bytes survive; recover from the host's S0
            // (Milestone 313: with torn=, the kept sectors of the torn writes first)
            self.vm.vio.tear_at_cut();
            let durable = self.vm.vio.disk.clone();
            let extra = self.vm.vio.extra_durable();
            let mut blk = self.vm.vio.block_carry();
            blk.off();
            self.save_log(&tag, from);
            let check = self.h.o.check_restore;
            let Some(s0) = self.h.g_s0 else {
                fatal(3, "hvmx: a power cut without the host's S0 snapshot");
            };
            xsnap_restore(&mut self.vm, &self.h.snaps[s0].x, check);
            if let Some(ct) = self.vm.ct.as_mut() {
                ct.cut();
            }
            if let (Some(d), Some(du)) = (&mut self.vm.vio.disk, durable) {
                *d = du;
            }
            self.vm.vio.set_extra_durable(extra);
            self.vm.vio.set_fault(0, 0, 0);
            self.vm.vio.set_block_carry(blk);
            from = self.vm.m.console_len as usize;
            if self.h.c.on {
                // a new VM with its own clock: queued input does not carry over
                self.h.ctl_drop_pending();
                self.h.c.phase = Phase::Recovery;
                self.h.c.start = 1;
                self.h.c.k.evfrom = from;
            }
            self.phase_limit();
            r = self.run_to(&mut why);
            // Milestone 263: reboots the guest asks for in the recovery boot
            let (r2, rc) = self.reboots(r, &mut why, &mut from, &tag, (0, 0, 0));
            r = r2;
            if r < 0 && r != -3 {
                self.h.spin_hit |=
                    why == STOP_SPIN || why == STOP_SPIN_COUNTER || why == STOP_SPIN_LOOP;
                verdict = self.phase_end(why, "recovery");
            } else {
                ffp = self.vm.xfp();
                if let Some(ch) = rc {
                    ffp = fnv_u64(ffp, ch);
                }
                self.diag(&tag, "f");
                verdict = self.h.ctl_verdict(&self.vm, r, from);
            }
            log_tag = format!("{tag}.recovery");
        }
        self.vm.deadline = None;
        self.save_log(&log_tag, from);
        // Milestone 313: what the block faults did, beside the logs
        self.vm.vio.write_block_notes(&self.h.outdir, &tag);
        if rewound {
            self.h.say(&format!(
                "hydo-hvm: {tag}: the first run ended at a counter loop (a busy wait with no VM \
                 exits), so this result is from the run again in rewind mode, which ends such \
                 waits deterministically"
            ));
        }
        if self.h.c.on {
            let k = &self.h.c.k;
            tjinfo.push_str(&format!(
                " stops={} typed={} inh={:016x}",
                k.nstop, k.ntyped, k.inh
            ));
            cap(&mut tjinfo);
        }
        if let Some(ct) = self.vm.ct.as_mut() {
            ct.finish(std::path::Path::new(&self.h.outdir), &tag);
        }
        // Milestone 517 (tentative number): a run in which the loop search found a loop is
        // invalid, whatever came after; its verdict names every loop
        let verdict =
            hydo_engine_proto::loop_clock::found_verdict(verdict, "workload", &self.vm.loops_found);
        self.result(
            &tag,
            fnv_u64(ffp, wfp),
            wfp,
            now_s() - t0,
            &tjinfo,
            &verdict,
        );
        if self.h.c.on {
            self.h.ctl_finish();
        }
    }

    /// The serve loop (CTL, RESUME, QUIT); any other request line is a bad request.
    fn serve_loop(&mut self) {
        loop {
            let (tag, sched) = match self.h.port.request() {
                Req::End | Req::Request(Request::Quit) => return,
                Req::Request(Request::Resume { tag, snapshot }) => {
                    self.ctl_resume(&tag, &snapshot);
                    continue;
                }
                Req::Request(Request::Ctl { tag, schedule }) => (tag, schedule),
                Req::BadRun => {
                    self.h.result_err("?", "ERROR bad request");
                    continue;
                }
            };
            let Some(cs) = self.h.snap_find("S1") else {
                self.h
                    .result_err(&tag, "ERROR no snapshot S1 (the boot took none)");
                continue;
            };
            if !sched.guest.is_empty() {
                self.h.result_err(
                    &tag,
                    "ERROR an agent image's schedule has the guest part \"run\" only",
                );
                continue;
            }
            self.ctl_request(&tag, &sched, cs);
        }
    }
}

fn ram_mib_parse(v: &str, what: &str, diag: &Diag) -> Option<u64> {
    let (n, used) = cstr::strtoull(v.as_bytes(), 10);
    if v.is_empty() || used != v.len() || !(RAM_MIN_MIB..=RAM_MAX_MIB).contains(&n) {
        say(
            diag,
            &format!(
                "hvmx: {what}={v}: guest RAM must be a whole number of MiB in [{RAM_MIN_MIB}, {RAM_MAX_MIB}]"
            ),
        );
        return None;
    }
    Some(n)
}

/// The settings from the environment (hvm.c's and serve.c's getenv calls).
pub fn opts_from(o: &HvmOptions, hvmx: bool) -> VmOpts {
    let spin_rewind = o.spin_rewind.clone();
    let mut virt = virtio::Config {
        disk: o.disk.clone(),
        disk_out: o.disk_out.clone(),
        disk_out_bytes: o
            .disk_out_bytes
            .as_deref()
            .and_then(|v| v.trim().parse().ok()),
        fault: o.fault.clone(),
        fault_classes: o.fault_classes.clone(),
        fault_prob: o.fault_prob.clone(),
        fault_maxdelay: o.fault_maxdelay.clone(),
        net: o.net,
        net_rx: o.net_rx.clone(),
        net_rx_pace: o.net_rx_pace.clone(),
        net_tx_out: o.net_tx_out.clone(),
        net_fault: o.net_fault.clone(),
        net_fault_classes: o.net_fault_classes.clone(),
        net_fault_prob: o.net_fault_prob.clone(),
        extra: o
            .guest_disks
            .as_deref()
            .and_then(virtio::ExtraCfg::parse_list)
            .unwrap_or_default(),
        // the engine sets it by the image's epoch; hvm's boot probes keep every byte
        disk_tree: false,
    };
    if hvmx && virt.disk.is_some() && virt.fault.is_none() {
        // negotiate FLUSH: flush-aware class at probability 0
        virt.fault = Some("0".into());
        virt.fault_classes = Some("unflushed".into());
        virt.fault_prob = Some("0".into());
    }
    let soft = o.soft_irq.clone().map(|v| cstr::atoi(v.as_bytes()) != 0);
    VmOpts {
        ram_size: 0,
        step: o
            .step
            .clone()
            .map(|v| cstr::strtoull0(v.as_bytes()))
            .unwrap_or(64),
        echo: o.echo,
        trace: o.trace.clone(),
        trace_watch: o.trace_watch.clone(),
        trace_sysreg: o.trace_sysreg,
        spin_secs: o.spin_secs.clone().map(|v| cstr::atof(&v)).unwrap_or(10.0),
        kick_s: o
            .spin_ms
            .clone()
            .map(|v| cstr::atof(&v) / 1000.0)
            .unwrap_or(0.005),
        spin_observe: o
            .spin_observe
            .clone()
            .map(|v| cstr::atoi(v.as_bytes()) != 0)
            .unwrap_or(true),
        rw_on: spin_rewind.as_deref() == Some("1"),
        splog: o.splog.clone(),
        soft_irq: soft.unwrap_or(hvmx),
        bootargs: o.bootargs.clone().unwrap_or_else(|| BOOTARGS.to_string()),
        virtio: virt,
        // the engine sets it by the image's epoch; hvm's boot probes keep every byte
        ram_tree: false,
        irq_starved_ticks: IRQ_STARVED_TICKS_OLD,
        crawl_secs: o
            .crawl_secs
            .as_deref()
            .map(cstr::atof)
            .unwrap_or(hydo_engine_proto::crawl::DEFAULT_SECS),
        clock_jitter: o.clock_jitter,
        // set by the image's epoch or HVM_SYSCALL_CLOCK in the engine's start (Milestone 507)
        syscall_clock: None,
        loops: Vec::new(),
        loop_clock: (
            hydo_engine_proto::syscall_clock::DEFAULT_K,
            hydo_engine_proto::syscall_clock::DEFAULT_STEPS,
        ),
        loop_search: false,
        loop_switch: None,
        phases: o.phases,
        copy_threads: o
            .copy_threads
            .as_deref()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| n >= 1)
            .unwrap_or_else(crate::ramtree::threads),
        // set by the image's epoch or HYDO_HVM_SVC_CALL in the engine's start (Milestone 572)
        svc_call: None,
        // set by the image's epoch or HYDO_HVM_CLOCK_PAGE in the engine's start (Milestone 574)
        pv_offer: 0,
        // Milestone 576 (tentative number): on unless `0`; the engine's start turns it off with
        // RAM bases and the function contracts
        written: !matches!(o.written_pages.as_deref().map(str::trim), Some("0")),
        written_check: o.written_check,
    }
}

/// hvmx's `main` over the given streams, with the environment from `get`: the command line and
/// the request lines are read here (the text boundary); the exit status.
pub fn main_with(args: &[String], o: &HvmOptions, io: Io) -> i32 {
    let diag: Diag = Arc::new(Mutex::new(io.diag));
    let Io {
        out, input, echo, ..
    } = io;
    let mut a: Vec<String> = args.to_vec();
    let mut ram_mib = None;
    let mut image_epoch = None;
    while a.len() > 2 && (a[1] == "--ram-mib" || a[1] == "--image-epoch") {
        if a[1] == "--ram-mib" {
            match ram_mib_parse(&a[2], "--ram-mib", &diag) {
                Some(n) => ram_mib = Some(n),
                None => return 2,
            }
        } else {
            match a[2].parse::<u64>() {
                Ok(n) if n >= 1 => image_epoch = Some(n),
                _ => {
                    say(
                        &diag,
                        &format!("hvmx: --image-epoch {}: expected a number from 1", a[2]),
                    );
                    return 2;
                }
            }
        }
        a.drain(1..3);
    }
    let control_boot = a.len() > 2 && a[1] == "--control" && a[2] == "boot";
    if control_boot {
        a.drain(1..3);
    } else if a.len() > 1 && matches!(a[1].as_str(), "serve" | "one" | "--control") {
        say(&diag, "hvmx: serve and one without --control boot, and --control one, were the shell-init images' modes and were removed in Milestone 145: every image is an agent image (rebuild an older one with hydo build)");
        return 2;
    }
    let argc = a.len();
    let usage = !control_boot
        || argc < 5
        || (a[1] != "serve" && a[1] != "one")
        || (a[1] == "one" && argc < 6);
    if usage {
        say(&diag, "usage: hvmx [--ram-mib N] [--image-epoch N] --control boot serve|one <Image> <initramfs> <outdir> [\"<schedule>\"]");
        return 2;
    }
    // every schedule is read by hydo-schedule (M142, M143), as on hvx
    let sched = match a.get(5).map(String::as_str) {
        None | Some("|") => Some(Schedule {
            host: Vec::new(),
            guest: Vec::new(),
        }),
        Some(t) => match Schedule::parse(t) {
            Ok(s) => Some(s),
            Err(e) => {
                say(&diag, &format!("hvmx: bad schedule: {e}"));
                return 2;
            }
        },
    };
    let mode = if a[1] == "one" {
        Mode::One(sched.expect("one has a schedule"))
    } else {
        Mode::Serve { boot: sched }
    };
    let start = Start {
        mode,
        kernel: a[2].clone().into(),
        initrd: a[3].clone().into(),
        outdir: a[4].clone().into(),
        ram_mib,
        image_epoch,
    };
    let port = Box::new(hydo_hvx::text::TextPort::new(input, out));
    run_diag(start, o, port, diag, echo)
}

/// `main` of the program over the process's own streams, with the options its `main` read.
pub fn main_stdio(args: &[String], o: &HvmOptions) -> i32 {
    let io = Io {
        out: Box::new(std::io::LineWriter::new(std::io::stdout())),
        input: Box::new(std::io::BufReader::new(std::io::stdin())),
        diag: Box::new(std::io::stderr()),
        echo: Some(Box::new(std::io::stdout())),
    };
    main_with(args, o, io)
}

/// The engine: boot as `start` says and serve the host over `port` (diagnostics to `diag`, the
/// environment from `get`). The exit status as the program's. One VM per process: a second
/// engine in a process that already runs one ends with an error.
pub fn run(
    start: Start,
    o: &HvmOptions,
    port: Box<dyn Port>,
    diag: Box<dyn Write + Send>,
    echo: Option<Box<dyn Write + Send>>,
) -> i32 {
    run_diag(start, o, port, Arc::new(Mutex::new(diag)), echo)
}

fn run_diag(
    start: Start,
    o: &HvmOptions,
    port: Box<dyn Port>,
    diag: Diag,
    echo: Option<Box<dyn Write + Send>>,
) -> i32 {
    let d2 = diag.clone();
    catch_fatal(&d2, move || engine_main(start, o, port, diag, echo))
}

fn engine_main(
    start: Start,
    o: &HvmOptions,
    port: Box<dyn Port>,
    diag: Diag,
    echo: Option<Box<dyn Write + Send>>,
) -> i32 {
    let mut ram_mib = 1024;
    if let Some(v) = o.mem_mb.clone() {
        match ram_mib_parse(&v, "HVM_MEM_MB", &diag) {
            Some(n) => ram_mib = n,
            None => return 2,
        }
    }
    if let Some(n) = start.ram_mib {
        ram_mib = n;
    }
    let read = |p: &std::path::Path| {
        std::fs::read(p).unwrap_or_else(|e| fatal(1, &format!("{}: {e}", p.display())))
    };
    let kernel = read(&start.kernel);
    let initrd = read(&start.initrd);
    let outdir = start.outdir.display().to_string();
    let _ = std::fs::create_dir(&outdir);
    let mut vo = opts_from(o, true);
    // what the image's own fingerprint epoch decides (hydo_image::defaults): the disks' tree hash
    // from epoch 4 on (Milestone 290); an arm64 image's defaults
    let d = hydo_image::defaults(start.image_epoch.unwrap_or(hydo_image::EPOCH), "arm64");
    vo.virtio.disk_tree = d.disk_tree;
    // and RAM's tree hash from epoch 4 on (Milestone 294)
    vo.ram_tree = d.ram_tree;
    // a starved timer interrupt after one tick period from epoch 8 on, else after one second
    // (Milestone 459, tentative number)
    vo.irq_starved_ticks = if d.prompt_timer_irq {
        IRQ_STARVED_TICKS
    } else {
        IRQ_STARVED_TICKS_OLD
    };
    // Milestone 484 (tentative number): a developer's wait, `off` for none (Milestone 459's hang)
    match o.irq_starved_ticks.as_deref().map(str::trim) {
        Some("off") => vo.irq_starved_ticks = u64::MAX,
        Some(v) if !v.is_empty() => vo.irq_starved_ticks = cstr::strtoull0(v.as_bytes()),
        _ => {}
    }
    // Milestone 507 (tentative number): the system-call clock, HVM_SYSCALL_CLOCK when it is set,
    // else the image's epoch (on from epoch 10); off with the function contracts, which use the
    // same breakpoints
    vo.syscall_clock =
        hydo_engine_proto::syscall_clock::choose(o.syscall_clock.as_deref(), d.hvm_syscall_clock);
    if vo.syscall_clock.is_some() && o.contracts.is_some() {
        say(
            &diag,
            "hvm: the system-call clock is off: the function contracts use the breakpoints",
        );
        vo.syscall_clock = None;
    }
    // Milestone 514 (tentative number): the loop clock at the start schedule's `loop=`, from the
    // start of the conversation; off with the function contracts, which use the breakpoints
    vo.loops = start_loops(&start.mode);
    if !vo.loops.is_empty() && o.contracts.is_some() {
        say(
            &diag,
            "hvm: the loop clock (loop=) is off: the function contracts use the breakpoints",
        );
        vo.loops.clear();
    }
    // Milestone 517 (tentative number): the loop search; off with the function contracts. Since
    // Milestone 546 (tentative number) only with HYDO_LOOP_CLOCK=search, because the loops it
    // finds after the first depend on the host's timing. Else a SPIN at a loop ends the run, and
    // the host runs it again with the loop
    vo.loop_search =
        o.contracts.is_none() && hydo_engine_proto::loop_clock::search(o.loop_clock.as_deref());
    if !vo.loops.is_empty() || vo.loop_search {
        vo.loop_switch = hydo_engine_proto::loop_clock::switch_call_symbols(&start.kernel);
    }
    if vo.loop_search {
        say(
            &diag,
            "hvm: the loop search: a SPIN at a loop of user code does not end the run; the loop clock counts there from that point on, and the run goes on to find the next loop (Milestone 517)",
        );
    }
    // Milestone 572 (tentative number): the system-call clock's breakpoint at the kernel's call of
    // el0_svc, where only system calls go: HYDO_HVM_SVC_CALL when it is set, else the image's
    // epoch (from 12). Not with the loop clock, which chooses its addresses at every entry from
    // user mode at the vector
    let svc_on = match o.svc_call.as_deref().map(str::trim) {
        Some("0") => false,
        Some(v) if !v.is_empty() => true,
        _ => d.hvm_svc_call,
    };
    if svc_on && vo.syscall_clock.is_some() && vo.loops.is_empty() && !vo.loop_search {
        vo.svc_call = crate::syscalls::svc_call_symbols(&start.kernel);
        if vo.svc_call.is_none() {
            say(
                &diag,
                "hvm: the system-call clock stays at the kernel's vector: no el0t_64_sync_handler and el0_svc in the kernel's System.map",
            );
        }
    }
    // Milestone 574 (tentative number): the clock page and the console's strings
    // (crate::clockpage): HYDO_HVM_CLOCK_PAGE when it is set, else the image's epoch (from 12);
    // HYDO_HVM_CONSOLE_STRINGS=0 keeps the console on the UART's registers. Offered only where its
    // reads are exact: not with the seeded clock reads (each read moves the clock by its own
    // amount), the loop clock or the loop search (which count at the kernel's vector), or the
    // rewind mode (which replays to a loop from a checkpoint)
    let pv_on = match o.clock_page.as_deref().map(str::trim) {
        Some("0") => false,
        Some(v) if !v.is_empty() => true,
        _ => d.hvm_clock_page,
    };
    let pv_exact = !vo.clock_jitter && vo.loops.is_empty() && !vo.loop_search && !vo.rw_on;
    if pv_on && pv_exact {
        let cons = !matches!(o.console_strings.as_deref().map(str::trim), Some("0"));
        vo.pv_offer = if cons {
            crate::clockpage::VER_CONS
        } else {
            crate::clockpage::VER_PAGE
        };
    } else if pv_on {
        say(
            &diag,
            "hvm: no clock page: the seeded clock reads, the loop clock, the loop search or the rewind mode need every read of the clock to be an exit",
        );
    }
    if !vo.loops.is_empty() && vo.syscall_clock.is_none() {
        // the loop clock chooses its addresses at every entry from user mode too (a process that
        // `exec` replaced spins before any exit): the system-call breakpoint without its events
        vo.syscall_clock = Some((u64::MAX, 1));
    }
    if !vo.loops.is_empty() {
        let at: Vec<String> = vo.loops.iter().map(|a| format!("0x{a:x}")).collect();
        say(
            &diag,
            &format!(
                "hvm: the loop clock: every {}th arrival at {} without an exit moves the clock by {} steps",
                vo.loop_clock.0,
                at.join(" or "),
                vo.loop_clock.1
            ),
        );
    }
    let o_contracts = o.contracts.clone();
    let o_brk_protect = o.brk_protect;
    vo.ram_size = ram_mib << 20;
    if ram_mib != 1024 {
        say(&diag, &format!("hvmx: guest RAM {ram_mib} MiB"));
    }
    if vo.rw_on && !vo.spin_observe {
        say(
            &diag,
            "hvm: HVM_SPIN_REWIND=1 needs the observer (HVM_SPIN_OBSERVE)",
        );
        return 2;
    }
    vo.bootargs = format!("{} quiet loglevel=1", vo.bootargs);
    // Milestone 517 (tentative number): a fixed memory layout of each process, from epoch 10
    if d.norandmaps {
        vo.bootargs = format!("{} norandmaps", vo.bootargs);
    }
    let o = Opts {
        vm: vo.clone(),
        ram_mib,
        run_exits: o
            .run_exits
            .clone()
            .map(|v| cstr::strtoull0(v.as_bytes()))
            .unwrap_or(50_000_000),
        wall_secs: hydo_engine_proto::wall_secs(o.wall_secs.as_deref().map(cstr::atof)),
        snap_dir: o.snap_dir.clone().unwrap_or_else(|| "/tmp/hvm-snap".into()),
        diag: o.diag,
        diag_chunks: o.diag_chunks.clone(),
        check_restore: o.check_restore,
        no_mlock: o.no_mlock,
        share_ram: !o.no_ram_share,
        preempt_record: o.preempt_record,
    };
    if o.share_ram {
        // the bases of engines that ended without removing theirs (a killed worker)
        crate::mem::remove_stale(&o.snap_dir);
    }
    // a locked RAM would be all this engine's own: with RAM bases it is not locked (Milestone 335)
    let lock = !o.no_mlock && !o.share_ram;
    let mut vm = Vmm::new(&vo, &kernel, &initrd, diag.clone(), echo, lock);
    // M241: the function contracts' plan, when the image has one
    if let Some(p) = &o_contracts {
        let plan = hydo_contracts::plan::read_plan(std::path::Path::new(p))
            .unwrap_or_else(|e| fatal(1, &format!("hvmx: contracts: {e}")));
        let mut ct = crate::contracts::Ct::from_plan(&plan)
            .unwrap_or_else(|e| fatal(1, &format!("hvmx: contracts: {e}")));
        // Milestone 394: the breakpoints' pages execute-only (HVM_BRK_PROTECT)
        if let Some(ep) = ct.ep.as_mut() {
            ep.protect_allowed = o_brk_protect;
        }
        vm.ct = Some(Box::new(ct));
    }
    // Milestone 576 (tentative number): the list of the pages written sees neither a restore that
    // maps a RAM base again nor the contracts' breakpoints in RAM
    if o.share_ram || vm.ct.is_some() {
        vm.wp = None;
    }
    drop(kernel);
    drop(initrd);
    let t0 = now_s();
    let mut e = Engine {
        vm,
        h: Host {
            port,
            diag,
            outdir,
            o,
            c: Ctl::default(),
            snaps: (0..CTL_MAX_SNAPS).map(|_| CtlSnap::default()).collect(),
            g_ctl_one: false,
            g_s0: None,
            told: 0,
            spin_hit: false,
            ph_clock: (0, 0.0),
            kernel: start.kernel.clone(),
            kernel_syms: None,
        },
    };
    e.vm.max_exits = 200_000_000;
    // M121: the boot under control; S0 and S1 are the host's SNAPs
    {
        let one = matches!(start.mode, Mode::One(_));
        let tag = if one { "one" } else { "boot" };
        let boot = match start.mode {
            Mode::One(s) => s,
            Mode::Serve { boot } => boot.unwrap_or(Schedule {
                host: Vec::new(),
                guest: Vec::new(),
            }),
        };
        let (s, rb, rw) = e.ctl_sched(&boot);
        if !s.guest.is_empty() {
            e.h.say("hvmx: an agent image's schedule has the guest part \"run\" only");
            return 2;
        }
        e.h.g_ctl_one = one;
        let mut why = 0;
        let r = e.agent_boot(tag, rb, &mut why);
        // Milestone 524 (tentative number): a search run that found loops in the boot ends at S1
        let found = r == -4 && e.search_ends("boot");
        if r != -4 || found {
            e.agent_boot_result(tag, r, why, t0);
        }
        if e.h.g_ctl_one {
            if r == -4 && !found {
                // the workload from the stop where S1 was taken, as a CTL from S1
                e.h.g_s0 = e.h.snap_find("S0");
                e.h.c.boot_s1 = false;
                e.h.c.phase = Phase::Workload;
                e.h.spin_hit = false;
                e.vm.sp.rw_on = rw; // M130: the rewind mode from S1's stop on
                e.run_once(tag, &s, rw);
                if e.h.c.on {
                    e.h.ctl_finish();
                }
            }
            return 0;
        }
        e.h.g_s0 = e.h.snap_find("S0");
        e.h.emit(EngineMsg::Ready(Ready::new(now_s() - t0)));
        e.serve_loop();
        0
    }
}

#[cfg(test)]
mod host_time_tests {
    use super::*;

    /// Milestone 462 (tentative number): a phase out of its host time (`HVM_WALL_SECS`,
    /// `--run-limit`) ends as hvx's does at its default turn; every other stop keeps its ERROR.
    #[test]
    fn a_phase_out_of_host_time_is_a_timeout() {
        assert_eq!(
            phase_end(STOP_HOST_TIME, "workload", 60.0, 30.0, None, None, &[]),
            "TIMEOUT workload"
        );
        assert_eq!(
            phase_end(STOP_HOST_TIME, "check", 60.0, 0.6, None, None, &[]),
            "TIMEOUT check"
        );
        assert_eq!(
            phase_end(STOP_LIMIT, "workload", 60.0, 0.0, None, None, &[]),
            "ERROR workload: exit budget exhausted"
        );
        // Milestone 484 (tentative number): the class of the phase's last exits
        use hydo_engine_proto::budget::Class;
        assert_eq!(
            phase_end(STOP_LIMIT, "boot", 60.0, 0.0, None, Some(Class::Stuck), &[]),
            "ERROR boot: exit budget exhausted (no timer interrupt reached the guest: likely a hydo bug)"
        );
        assert_eq!(
            phase_end(STOP_LIMIT, "check", 60.0, 0.0, None, Some(Class::Busy), &[]),
            "ERROR check: exit budget exhausted (the guest was busy)"
        );
        assert_eq!(
            phase_end(
                STOP_HOST_TIME,
                "check",
                60.0,
                30.0,
                None,
                Some(Class::Busy),
                &[]
            ),
            "TIMEOUT check"
        );
        assert!(!hydo_engine_proto::is_host_time(&phase_end(
            STOP_HOST_TIME,
            "workload",
            60.0,
            30.0,
            None,
            None,
            &[]
        )));
        // a guest clock that moved less than a hundredth of the host time names it
        let v = phase_end(STOP_HOST_TIME, "workload", 60.0, 0.2, None, None, &[]);
        assert!(hydo_engine_proto::is_host_time(&v), "{v}");
        assert!(v.contains("300 times slower than the host's"), "{v}");
        // Milestone 469 (tentative number): a crawl that the watcher measured names it, the
        // address where the guest computed included
        let w = "the guest's clock moved 40.0 ms in 60 s of host time in which the guest computed \
                 between VM exits (the watchdog found it most often at pc 0x4012a0)";
        let v = phase_end(STOP_HOST_TIME, "workload", 60.0, 0.04, Some(w), None, &[]);
        assert!(hydo_engine_proto::is_host_time(&v), "{v}");
        assert!(
            v.contains("at pc 0x4012a0") && v.contains("--run-limit SECS"),
            "{v}"
        );
    }
}

#[cfg(test)]
mod snap_copy_tests {
    use super::*;

    /// Milestone 574 (tentative number): with the clock page, an exit that counts reads in memory
    /// stops when it reaches or passes the next cadence stop, the exit whose distance from the
    /// phase's start is a multiple of the cadence.
    #[test]
    fn the_next_cadence_stop_is_the_next_multiple() {
        assert_eq!(next_cadence(1000, 1000, 65536), 1000 + 65536);
        assert_eq!(next_cadence(1001, 1000, 65536), 1000 + 65536);
        assert_eq!(next_cadence(1000 + 65535, 1000, 65536), 1000 + 65536);
        assert_eq!(next_cadence(1000 + 65536, 1000, 65536), 1000 + 2 * 65536);
        assert_eq!(next_cadence(7, 5, 1), 8);
        // every exit count from cad0 on: the next stop is never skipped
        for x in 1000..1100u64 {
            let n = next_cadence(x, 1000, 7);
            assert!(
                n > x && (n - 1000).is_multiple_of(7) && n - x <= 7,
                "{x} {n}"
            );
        }
    }

    /// Milestone 487 (tentative number): a snapshot's own copy of RAM holds the same bytes as a
    /// plain copy, writes only the pages that are not zero, and a restore gives back the bytes and
    /// names exactly the pages it wrote.
    #[test]
    fn a_snapshot_copy_skips_its_holes_and_a_restore_names_what_it_wrote() {
        let pg = PG as usize;
        let pages = 12;
        let mut ram = vec![0u8; pages * pg];
        ram[pg + 5] = 1; // page 1
        ram[4 * pg..5 * pg].fill(7); // page 4
        ram[5 * pg] = 9; // page 5
        let mut snap = vec![0u8; pages * pg];
        let mut held = vec![false; pages];
        snap_store(&mut snap, &mut held, &ram);
        assert_eq!(snap, ram);
        let at: Vec<usize> = (0..pages).filter(|&k| held[k]).collect();
        assert_eq!(at, [1, 4, 5]);

        // the run writes pages 0, 5 and 6 and clears page 4
        let mut run = ram.clone();
        run[3] = 2;
        run[5 * pg + 1] = 3;
        run[6 * pg..7 * pg].fill(4);
        run[4 * pg..5 * pg].fill(0);
        let mut wrote = Vec::new();
        snap_load(&mut run, &snap, &held, &mut wrote);
        assert_eq!(run, ram);
        assert_eq!(wrote, [(0, pg), (4 * pg, 3 * pg)]);

        // a second snapshot into the same file: page 4 becomes zero and stays held, page 9 is new
        let mut ram2 = ram.clone();
        ram2[4 * pg..5 * pg].fill(0);
        ram2[9 * pg + 100] = 5;
        snap_store(&mut snap, &mut held, &ram2);
        assert_eq!(snap, ram2);
        assert!(held[4] && held[9] && !held[8]);
        let mut wrote = Vec::new();
        let mut back = ram.clone();
        snap_load(&mut back, &snap, &held, &mut wrote);
        assert_eq!(back, ram2);
        assert_eq!(wrote, [(4 * pg, pg), (9 * pg, pg)]);
    }

    /// Milestone 572 (tentative number): the copies on several threads give the same bytes, the
    /// same pages held and the same list of the pages written as on one thread, also where a run
    /// of written pages crosses from one thread's part into the next.
    #[test]
    fn the_copies_on_threads_are_the_copies_on_one() {
        let pg = PG as usize;
        let pages = 23;
        let mut ram = vec![0u8; pages * pg];
        for k in [1, 4, 5, 6, 7, 11, 12, 22] {
            ram[k * pg + k] = k as u8;
        }
        for threads in [1, 2, 3, 4, 8, 64] {
            let (mut snap1, mut held1) = (vec![0u8; pages * pg], vec![false; pages]);
            snap_store(&mut snap1, &mut held1, &ram);
            let (mut snap, mut held) = (vec![0u8; pages * pg], vec![false; pages]);
            snap_store_par(&mut snap, &mut held, &ram, threads);
            assert_eq!((&snap, &held), (&snap1, &held1), "threads {threads}");
            // the run writes pages 0 and 3 to 9 (across the parts) and clears page 22
            let mut run = ram.clone();
            run[0] = 1;
            for k in 3..=9 {
                run[k * pg + 7] = 9;
            }
            run[22 * pg + 22] = 0;
            let (mut one, mut w1) = (run.clone(), Vec::new());
            snap_load(&mut one, &snap1, &held1, &mut w1);
            let (mut par, mut w) = (run.clone(), Vec::new());
            snap_load_par(&mut par, &snap, &held, &mut w, threads);
            assert_eq!(par, ram, "threads {threads}");
            assert_eq!(one, ram);
            assert_eq!(w, w1, "threads {threads}");
            assert_eq!(w1, [(0, pg), (3 * pg, 7 * pg), (22 * pg, pg)]);
        }
    }

    /// Milestone 576 (tentative number): a restore of the pages written gives the bytes and the
    /// list of the pages rewritten of the full restore, also where a listed page was written back
    /// to the snapshot's bytes, and the check finds a page the list missed.
    #[test]
    fn a_restore_of_the_pages_written_is_the_full_restore() {
        let pg = PG as usize;
        let pages = 23;
        let mut ram = vec![0u8; pages * pg];
        for k in [1, 4, 5, 6, 7, 11, 12, 22] {
            ram[k * pg + k] = k as u8;
        }
        let (mut snap, mut held) = (vec![0u8; pages * pg], vec![false; pages]);
        snap_store(&mut snap, &mut held, &ram);
        let mut run = ram.clone();
        run[0] = 1;
        for k in 3..=9 {
            run[k * pg + 7] = 9;
        }
        run[22 * pg + 22] = 0;
        // page 12 written and then given its old bytes back: on the list, rewritten by neither
        let listed: Vec<u32> = vec![0, 3, 4, 5, 6, 7, 8, 9, 12, 22];
        let (mut full, mut w1) = (run.clone(), Vec::new());
        snap_load(&mut full, &snap, &held, &mut w1);
        let (mut part, mut w) = (run.clone(), Vec::new());
        snap_load_pages(&mut part, &snap, &held, &listed, &mut w);
        assert_eq!(part, full);
        assert_eq!(part, ram);
        assert_eq!(w, w1);
        assert_eq!(snap_differs(&part, &snap, &held), None);
        // a write the list missed: the check names its page
        let mut missed = run.clone();
        missed[15 * pg + 3] = 1;
        let mut w = Vec::new();
        snap_load_pages(&mut missed, &snap, &held, &listed, &mut w);
        assert_eq!(snap_differs(&missed, &snap, &held), Some(15));
    }
}
