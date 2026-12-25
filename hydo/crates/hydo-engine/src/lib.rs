#![doc = include_str!("../README.md")]
//!
//! ## Notes for hydo's developers
//!
//! One interface to hydo's run engines.
//!
//! Two layers. A [`ControlledEngine`] boots an agent image (every image `hydo build` makes since
//! Milestone 136) under lock-step control from its first instruction and runs a schedule's host
//! part from a snapshot the host took, stopping at every numbered stop for the host's commands
//! ([`lockstep`]); the host controller (`hydo-control`'s `AgentEngine`) drives it and is the
//! [`Engine`] every caller uses (the explorer, `hydo run`/`repro`, hydo-bench): it boots an image,
//! takes the two snapshot points, runs one schedule at a time and answers with a verdict and
//! fingerprints. The shell-init images' plain path (an engine that booted to the init's markers
//! by itself and typed a schedule's guest part, `RUN`, and its timing branches, `BRANCH`) was
//! deleted in Milestone 145; such an image is refused by [`image::control`].
//!
//! Three controlled engines exist today, all driven with the same typed calls
//! (`hydo-engine-proto`; [`link::Link`] carries them as values to an engine thread of this
//! process, or as the protocol's lines to an engine program):
//!
//! - [`hvx::Hvx`]: the Rust engine `hydo-hvx` (`hydo/crates/hydo-hvx`) on x86_64 Linux with the
//!   hvx kernel module (`/dev/hvx`): on a thread of this process when it can open the device,
//!   otherwise as the program `hydo-hvx` under the shared-lock wrapper (`hvx-run`, with sudo).
//!   It replaced the C `hv/hvx/hvx_explore` (M132; deleted in M137).
//! - [`hvm::Hvm`]: the Rust engine `hydo-hvm` on an Apple Silicon Mac (Hypervisor.framework), a
//!   program, or in this process with `HYDO_HVM=inproc`. It replaced the C `hvmx` (M143; deleted
//!   in M147).
//! - [`kvm::Kvm`]: the Rust engine `hydo-kvm` on x86_64 Linux with stock KVM (`/dev/kvm`, no
//!   kernel module): the Mac engine's exit-count clock and protocol with x86_64 devices
//!   (docs/design/kvm-engine.md); in this process by default, or the program `hydo-kvm`.
//!
//! All speak the same protocol (see [`protocol`]): `--control boot serve` stops from the first
//! instruction until the host has taken S0 and S1 and ended the boot, prints `READY
//! boot_secs=<s>`, then answers each `CTL`/`RESUME` with a controlled run ending in one `RESULT`
//! line; `--control boot one` runs a single schedule from a fresh boot the same way.
//!
//! The snapshot points ([`SnapshotPoint`]) are the same for every image: S0 (root mounted,
//! nothing started: the start of every recovery boot) and S1 (services up and provisioned: the
//! start of every schedule); the host takes them where its controller decides. The recovery boot after a power cut (a guest `C=` token or a host
//! `cf=` token) is part of one run: the engine carries the flushed data disk into a VM restored
//! from S0, and the run's result is that boot's verdict ([`RunResult::recovery`] tells).
//!
//! # The in-process engine (M132; the default since M137)
//!
//! [`hvx::Hvx`] runs the Rust engine (`hydo/crates/hydo-hvx`, the port of the deleted
//! `hvx_explore.c`) on a thread of this process, driving `/dev/hvx` through its ioctls, whenever
//! this process can open the device (`HYDO_ENGINE=inproc|process` forces a choice); see
//! [`inproc`]. It keeps S0 and S1 in memory as their non-zero pages, fills each fresh VM with the
//! non-zero pages it needs only, makes the next fresh VM on a helper thread while a run runs,
//! tears old VMs down on another, and hashes with the exact zero-page shortcut; every line,
//! console and fingerprint is the C engine's. The same engine is also the program `hydo-hvx`
//! (the C engine's command line; [`hvx::program`] finds it, `HYDO_HVX_EXPLORE` names another). Copy-on-write forks of a VM
//! and a VM kept between runs need module support (see docs/HISTORY.md, Milestone 132).
//!
//! # Where the time of a run goes, and how the trait leaves room for it (docs/PERF-RUN-COST.md)
//!
//! A stack run of about 20 s is 41% guest, 22% fingerprint hashing, 21% snapshot files on disk and
//! 15% VM create/fill/teardown; Python is negligible. The trait keeps each of those inside the
//! engine, so a faster implementation changes no caller:
//!
//! - **The worker owns its base snapshot.** [`Engine::start`] returns a [`Worker`] that holds S0
//!   and S1 for its whole life; where they live is the engine's choice, asked for with
//!   [`BootSpec::snapshots`]: [`SnapshotStore::Files`] or [`SnapshotStore::Memory`]. Since the
//!   Rust hvx engine (M137) every hvx engine keeps them in memory whatever is asked, and hvm keeps
//!   its files; the field no longer changes anything but the explorer's printed pool line.
//!   Callers never see snapshot files.
//! - **Reset to a snapshot is a worker operation.** `Worker::reset` puts the worker's VM back at
//!   S0 or S1. The process engines do it inside every RUN (the default method says so); an
//!   in-process engine may do it by copying back only the pages and disk blocks the last run
//!   dirtied (0.4% to 11% of RAM, under 1.5% of the data disk), and may share the read-only root
//!   between VMs instead of copying it.
//! - **Fingerprinting is engine-side.** A run's `fp`/`wfp` come back in [`RunResult`]; callers
//!   only compare them. [`Engine::fingerprint_scheme`] names the function; a faster exact
//!   implementation (for example one that skips all-zero pages while computing the same value)
//!   lives in the engine and keeps the name, so every recorded baseline still compares.
//! - **The pool size comes from the machine.** [`Engine::max_workers`] answers how many workers
//!   this machine can run for a spec: min(hardware threads, (free memory less what the workers
//!   share) / memory per worker, [`Engine::worker_memory`]), not a fixed number.

pub mod children;
pub mod ext4_files;
pub mod hvm;
pub mod hvm_inproc;
pub mod hvx;
pub mod image;
pub mod inproc;
pub mod kvm;
pub mod link;
pub mod lockstep;
mod process;
pub mod protocol;

use hydo_schedule::Schedule;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// `HYDO_CHAN_SPIN_US` for this process (Milestone 472, tentative number): the program's `main`
/// sets it from `hydo_config::run::Control::chan_spin_us`.
pub use hydo_hvx::port::set_chan_spin;
pub use link::{ChanLink, Link, TextLink};
pub use lockstep::{DiskOff, Driver, Lockstep, LockstepStart};
pub use process::{ControlledBoot, ControlledRun};
pub use protocol::{EngineMsg, HostMsg, Ready, Request, RunResult};

/// Which engine a spec is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    /// The Rust hvx engine (`hydo-hvx`; x86_64 Linux, VT-x, the hvx kernel module).
    Hvx,
    /// The Rust Mac engine `hydo-hvm` (Apple Silicon, Hypervisor.framework).
    Hvm,
    /// The KVM engine `hydo-kvm` (x86_64 Linux with `/dev/kvm`, no kernel module; chosen with
    /// `--backend kvm` or `HYDO_BACKEND=kvm`, never the native default).
    Kvm,
}

impl EngineKind {
    /// The engine of the platform this binary was built for: hvm on macOS, hvx elsewhere.
    pub fn native() -> EngineKind {
        if cfg!(target_os = "macos") {
            EngineKind::Hvm
        } else {
            EngineKind::Hvx
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            EngineKind::Hvx => "hvx",
            EngineKind::Hvm => "hvm",
            EngineKind::Kvm => "kvm",
        }
    }
}

/// The guest CPU level (hydo.yaml `guest.cpu`): x86-64-v2 (the default) or v3 (AVX/AVX2; hvx and KVM).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CpuLevel {
    #[default]
    V2,
    V3,
}

impl CpuLevel {
    pub fn parse(s: &str) -> Option<CpuLevel> {
        match s {
            "v2" => Some(CpuLevel::V2),
            "v3" => Some(CpuLevel::V3),
            _ => None,
        }
    }
}

/// The two snapshot points every hydo image defines (the init prints the marker when it gets there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotPoint {
    /// Root mounted, data disk not mounted, nothing started: every recovery boot starts here.
    S0,
    /// Services up and provisioned, synced and idle: every schedule starts here.
    S1,
}

impl SnapshotPoint {
    /// The snapshot name the host gives the point in an agent image's controlled boot (M121:
    /// there is no marker; the host says `SNAP S0` and `SNAP S1` at stops it chooses).
    pub fn name(self) -> &'static str {
        match self {
            SnapshotPoint::S0 => "S0",
            SnapshotPoint::S1 => "S1",
        }
    }
}

/// What to boot. The defaults are what both engines assume when an option is not passed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootSpec {
    /// hvx: the image's disk (`*-disk.img`, root + data partitions); hvm: the arm64 initramfs
    /// (`*-arm64.cpio.gz`), whose data disk `<same name>-disk.img` is attached when it exists.
    pub image: PathBuf,
    /// Guest RAM in MiB (hydo.yaml `guest.ram_mib`; 256..8192 on every engine; default 1024).
    pub ram_mib: u32,
    /// vCPUs (hvx only; default 1).
    pub vcpus: u32,
    /// Guest CPU level (hvx and KVM).
    pub cpu: CpuLevel,
    /// hydo.yaml `guest.cpu_cache` (M203): the guest's CPUID describes a fixed cache hierarchy
    /// (hvx and KVM; false: the cache leaves are zero). The caller resolves an absent key by the
    /// image's epoch (`image::cpu_cache_of`, M204).
    pub cpu_cache: bool,
    /// The fingerprint epoch the image was built at (its record; `image::image_epoch`). The KVM
    /// engine runs an image of epoch 1 as it did at epoch 1 (`--image-epoch 1`, M204), and the
    /// Mac and KVM engines hash the disk of an image before epoch 4 byte by byte (M290).
    pub epoch: u64,
    /// The guest kernel: hvx's bzImage, or hvm's arm64 `Image` (an image built for the second
    /// kernel records it; the caller resolves that with `hvm::kernel_for`).
    pub kernel: PathBuf,
    /// hvx only: the switch_root initramfs booted with the bzImage.
    pub initrd: Option<PathBuf>,
    /// Where the engine writes the consoles (`<tag>.log`, `<tag>.recovery.log`).
    pub outdir: PathBuf,
    /// Where a worker keeps its S0/S1 snapshots (no effect on any result).
    pub snapshots: SnapshotStore,
}

/// Where a worker keeps its base snapshots. The choice never changes a result or a fingerprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SnapshotStore {
    /// Snapshot files (the deleted C engine's `HVX_SNAP_DIR`; hvm: `HVM_SNAP_DIR`).
    #[default]
    Files,
    /// In memory (the deleted C engine's `HVX_SNAP_MALLOC=1`). hydo-hvx always keeps its
    /// snapshots in memory, so for hvx the two choices are the same since M137.
    Memory,
}

impl BootSpec {
    /// What the image's fingerprint epoch decides for the hvx engine (Milestone 470, tentative
    /// number): (the CMOS clock, the RAM's tree hash), both from the epoch 9
    /// ([`hydo_image::EpochDefaults::hvx_cmos_clock`], [`hydo_image::EpochDefaults::hvx_ram_tree`]).
    pub fn hvx_epoch_options(&self) -> (bool, bool) {
        let d = hydo_image::defaults(self.epoch, "x86_64");
        (d.hvx_cmos_clock, d.hvx_ram_tree)
    }

    /// Milestone 476 (tentative number): an image of the fingerprint epoch 9 or later has its
    /// ticks landed at the guest's exits on hvx ([`hydo_image::EpochDefaults::hvx_exit_tick`]).
    pub fn hvx_exit_tick(&self) -> bool {
        hydo_image::defaults(self.epoch, "x86_64").hvx_exit_tick
    }

    /// Milestone 527 (tentative number): an image of the fingerprint epoch 10 or later has a disk
    /// above 4 GiB read from its file as the guest touches it on hvx
    /// ([`hydo_image::EpochDefaults::hvx_disk_base`]).
    pub fn hvx_disk_base(&self) -> bool {
        hydo_image::defaults(self.epoch, "x86_64").hvx_disk_base
    }

    /// The engine options in front of the mode, as explore.py passes them: `--ram-mib N` only for a
    /// size other than 1024, `--vcpus N` only above 1 (hvx, KVM), `--cpu v3` only for v3 (hvx, KVM),
    /// `--cpu-cache on` only with `guest.cpu_cache` (hvx, KVM), and on hvx `--cmos-clock on`,
    /// `--ram-hash tree` and `--tick-landing exit` only for an image of the fingerprint epoch 9 or
    /// later.
    pub fn engine_args(&self, kind: EngineKind) -> Vec<String> {
        let mut a = Vec::new();
        if self.ram_mib != 1024 {
            a.push("--ram-mib".to_string());
            a.push(self.ram_mib.to_string());
        }
        if matches!(kind, EngineKind::Hvx | EngineKind::Kvm) && self.vcpus > 1 {
            a.push("--vcpus".to_string());
            a.push(self.vcpus.to_string());
        }
        if self.cpu == CpuLevel::V3 && matches!(kind, EngineKind::Hvx | EngineKind::Kvm) {
            a.push("--cpu".to_string());
            a.push("v3".to_string());
        }
        if self.cpu_cache && matches!(kind, EngineKind::Hvx | EngineKind::Kvm) {
            a.push("--cpu-cache".to_string());
            a.push("on".to_string());
        }
        // Milestones 319 and 323: how the image's guest keeps time (`guest.exact_tick`), hvx only
        if let (EngineKind::Hvx, Some(w)) = (kind, crate::image::guest_clock(&self.image)) {
            a.push("--exact-tick".to_string());
            a.push(w.to_string());
        }
        // Milestone 454: seeded reads of the guest's clock (`guest.clock_jitter`); the KVM engine
        // takes it as HYDO_CLOCK_JITTER
        if kind == EngineKind::Hvx && crate::image::clock_jitter(&self.image) {
            a.push("--clock-jitter".to_string());
            a.push("on".to_string());
        }
        // Milestone 470 (tentative number): an image of the fingerprint epoch 9 or later boots on
        // hvx with the CMOS clock and has its RAM hashed by the tree; the words only then, so an
        // engine program older than the milestone runs every older image as before
        if kind == EngineKind::Hvx {
            let (cmos, tree) = self.hvx_epoch_options();
            if cmos {
                a.push("--cmos-clock".to_string());
                a.push("on".to_string());
            }
            if tree {
                a.push("--ram-hash".to_string());
                a.push("tree".to_string());
            }
            // Milestone 476 (tentative number): the ticks at the guest's exits, from the epoch 9
            if self.hvx_exit_tick() {
                a.push("--tick-landing".to_string());
                a.push("exit".to_string());
            }
            // Milestone 527 (tentative number): a disk above 4 GiB read from the image file as
            // the guest touches it, from the epoch 10
            if self.hvx_disk_base() {
                a.push("--disk-base".to_string());
                a.push("on".to_string());
            }
        }
        // an image of an older fingerprint epoch runs as at its epoch (the KVM engine since M204;
        // since Milestone 290 both engines, whose fingerprints hash the disks by a tree from
        // epoch 4 on): the in-process engines take the epoch as a value
        if self.epoch < hydo_image::EPOCH && matches!(kind, EngineKind::Hvm | EngineKind::Kvm) {
            a.push("--image-epoch".to_string());
            a.push(self.epoch.to_string());
        }
        a
    }
}

/// The output of a fresh-boot run (`one`).
#[derive(Clone, Debug)]
pub struct OneRun {
    /// The parsed RESULT line, or None when the engine printed none (a crash or a refused schedule).
    pub result: Option<RunResult>,
    /// Everything the engine printed, stdout and stderr interleaved as they were written.
    pub output: String,
    /// The engine's exit status (None when it was killed by a signal).
    pub exit_code: Option<i32>,
    /// Wall-clock time of the whole process, boot included.
    pub wall: Duration,
}

/// Why an engine could not be used (not a failed run: a run's failure is its verdict).
#[derive(Debug)]
pub enum EngineError {
    /// The engine program is missing or not executable.
    NotBuilt(PathBuf),
    /// Starting or talking to the engine process failed.
    Io(std::io::Error),
    /// The engine did not reach READY (its first output line is given).
    NotReady(String),
    /// The engine answered something that is not its protocol.
    Protocol(String),
    /// The engine cannot do this (for example a schedule token one engine does not have).
    Unsupported(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::NotBuilt(p) => write!(f, "{} is not built", p.display()),
            EngineError::Io(e) => write!(f, "{e}"),
            EngineError::NotReady(l) => write!(f, "the engine did not start: {l:?}"),
            EngineError::Protocol(l) => write!(f, "unexpected engine output: {l:?}"),
            EngineError::Unsupported(w) => write!(f, "{w}"),
        }
    }
}

impl std::error::Error for EngineError {}

/// What the links say when the engine has ended (`EngineError::Protocol`).
pub const ENGINE_EXITED: &str = "the engine exited";

impl EngineError {
    /// Milestone 449: whether the engine has ended (its output closed, or a write to it found no
    /// reader), also when a layer above the link put the error into its own words, as the host
    /// controller does (`unexpected engine output: "the engine exited"`). The explorer then
    /// starts a new engine. Before, such an error counted as the run's verdict, the dead engine
    /// stayed, and the next schedule's run met it: campaign O's stopped Mac engine ended two
    /// runs, and in 0.12.0 the write to it ended the exploration.
    pub fn engine_gone(&self) -> bool {
        let gone = |t: &str| {
            t == ENGINE_EXITED
                || t.contains(&format!("{ENGINE_EXITED:?}"))
                || t.contains("Broken pipe")
                || t.contains("(os error 32)")
        };
        match self {
            EngineError::Protocol(l) => gone(l),
            EngineError::Io(e) => e.kind() == std::io::ErrorKind::BrokenPipe,
            _ => false,
        }
    }
}

impl From<std::io::Error> for EngineError {
    fn from(e: std::io::Error) -> Self {
        EngineError::Io(e)
    }
}

/// What every caller runs schedules with: boot an image to its snapshot points, run one schedule
/// from a fresh boot or from S1 in a [`Worker`], and answer with a verdict and fingerprints. The
/// implementation is the host controller over a [`ControlledEngine`] (`hydo-control`'s
/// `AgentEngine`); tests implement it with scripted results.
pub trait Engine {
    fn kind(&self) -> EngineKind;

    /// One schedule from a fresh boot, with no snapshot restore before the workload. Its
    /// fingerprint must equal the one a [`Worker`] gives for the same schedule.
    fn one(&self, spec: &BootSpec, schedule: &Schedule) -> Result<OneRun, EngineError>;

    /// Create a worker: boot the image, take S0 and S1, and return when the engine is READY.
    /// `stderr_log`: where the engine's diagnostics go (explore.py: `worker-<n>.err`).
    fn start(
        &self,
        spec: &BootSpec,
        stderr_log: &std::path::Path,
    ) -> Result<Box<dyn Worker>, EngineError>;

    /// The shell line that reproduces one schedule by hand (report.md's repro line).
    fn repro_line(&self, spec: &BootSpec, schedule: &Schedule) -> String;

    /// The name of the function behind `fp`/`wfp`. Two engines (or two implementations of one)
    /// with the same name give the same value for the same run, whatever they skip internally
    /// (an exact hash may skip all-zero pages). hvx and hvm both hash with 64-bit FNV-1a.
    fn fingerprint_scheme(&self) -> &'static str {
        "fnv1a64-v1"
    }

    /// What `spec`'s workers need of this machine's memory ([`WorkerMemory`]; the default: twice
    /// the guest RAM plus 256 MiB per worker, nothing shared).
    fn worker_memory(&self, spec: &BootSpec) -> WorkerMemory {
        WorkerMemory::copies(spec.ram_mib as u64)
    }

    /// How many workers this machine can run at once for `spec`: min(hardware threads, the
    /// workers whose [`Engine::worker_memory`] fits into the available memory). Callers size
    /// their pool with it instead of a fixed number.
    fn max_workers(&self, spec: &BootSpec) -> usize {
        self.worker_memory(spec).machine_workers()
    }
}

/// A run engine: it boots an agent image (one [`image::control`] accepts) under lock-step control
/// and runs schedules' host parts under it. Implementations: [`hvx::Hvx`] (the Rust engine in this
/// process, [`inproc`], or the program `hydo-hvx`) and [`hvm::Hvm`].
pub trait ControlledEngine {
    fn kind(&self) -> EngineKind;

    /// Boot an agent image under lock-step control from its first instruction (M121): the
    /// returned boot's session reports stops in [`lockstep::Phase::Boot`], the caller takes the
    /// snapshots `S0` and `S1` where it decides (`SNAP S0`, `SNAP S1`; [`SnapshotPoint::name`])
    /// and ends the boot with END; then [`ControlledBoot::ready`] gives the worker, whose
    /// [`ControlledWorker::lockstep`] runs ([`LockstepStart::Run`]) restore the caller's S1 and
    /// type nothing (the guest part is `run`). `boot`'s `rb=` is the boot's cadence (its other
    /// tokens are not used).
    fn start_controlled(
        &self,
        spec: &BootSpec,
        boot: &Schedule,
        stderr_log: &std::path::Path,
    ) -> Result<ControlledBoot, EngineError>;

    /// The fresh-boot counterpart of [`ControlledEngine::start_controlled`] for one schedule: the
    /// boot runs under control as there, and the caller's `SNAP S1` in the boot phase arms
    /// `schedule`'s host part and starts the workload phase at that same stop, so the run equals a
    /// worker's CTL run of `schedule` from that S1 (stop numbers, input hash and fingerprint).
    fn one_controlled(
        &self,
        spec: &BootSpec,
        schedule: &Schedule,
        stderr_log: &std::path::Path,
    ) -> Result<ControlledRun, EngineError>;

    /// The name of the function behind `fp`/`wfp` ([`Engine::fingerprint_scheme`]).
    fn fingerprint_scheme(&self) -> &'static str {
        "fnv1a64-v1"
    }

    /// What `spec`'s workers need of this machine's memory ([`Engine::worker_memory`]).
    fn worker_memory(&self, spec: &BootSpec) -> WorkerMemory {
        WorkerMemory::copies(spec.ram_mib as u64)
    }

    /// How many workers this machine can run at once for `spec` ([`Engine::max_workers`]).
    fn max_workers(&self, spec: &BootSpec) -> usize {
        self.worker_memory(spec).machine_workers()
    }
}

/// What the workers of one pool need of the machine's memory, in MiB: `shared` once for all of
/// them (the Mac engine's RAM bases, which every worker maps, Milestone 335) and `per_worker`
/// for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerMemory {
    pub shared: u64,
    pub per_worker: u64,
}

impl WorkerMemory {
    /// A worker that keeps its own guest RAM and one more copy of it, and 256 MiB of its own.
    pub fn copies(ram_mib: u64) -> WorkerMemory {
        WorkerMemory {
            shared: 0,
            per_worker: ram_mib * 2 + 256,
        }
    }

    /// The memory `n` workers need.
    pub fn total(&self, n: usize) -> u64 {
        self.shared + n as u64 * self.per_worker
    }

    /// The workers that fit into `avail` MiB, at least 1.
    pub fn fit(&self, avail: u64) -> usize {
        (avail.saturating_sub(self.shared) / self.per_worker.max(1)).max(1) as usize
    }

    /// min(hardware threads, the workers that fit into the available memory), at least 1.
    pub fn machine_workers(&self) -> usize {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let by_mem = available_mib().map(|m| self.fit(m)).unwrap_or(threads);
        threads.min(by_mem).max(1)
    }
}

/// min(hardware threads, available memory / `per_worker_mib`), at least 1. A worker needs its
/// guest RAM, a copy of it for an in-memory snapshot, and the engine's own memory (the default
/// estimate in [`Engine::max_workers`]: twice the guest RAM plus 256 MiB).
pub fn machine_workers(per_worker_mib: u64) -> usize {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let by_mem = available_mib()
        .map(|m| (m / per_worker_mib.max(1)) as usize)
        .unwrap_or(threads);
    threads.min(by_mem).max(1)
}

/// Whether one guest of `ram_mib` fits into the memory this machine has available now (Milestone
/// 179: a guest may have up to 8 GiB, and every engine allocates all of it when the VM is made).
/// Err with the sentence to print when it does not; Ok when it fits or the memory is unknown.
pub fn guest_fits(ram_mib: u64) -> Result<(), String> {
    match available_mib() {
        Some(av) if av < ram_mib + 256 => Err(format!(
            "one guest of {ram_mib} MiB (guest.ram_mib) needs about {} MiB of this machine's memory, \
             and it has {av} MiB available now: free memory, or build the image with a smaller \
             guest.ram_mib",
            ram_mib + 256
        )),
        _ => Ok(()),
    }
}

/// The standard output of a short command, through a temporary file instead of a pipe. A pipe's
/// write end that another thread's child inherits (macOS marks a new pipe close-on-exec only
/// after it is made) keeps a read of the pipe waiting until that child ends: an explorer once
/// waited hours in `host_cpu` for the scripted engine it had started. `wait` returns when the
/// command ends, whoever else holds the file. None when it cannot run or fails.
fn stdout_of(mut c: std::process::Command) -> Option<Vec<u8>> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "hydo-cmd-{}-{}.out",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let file = std::fs::File::create(&path).ok()?;
    let st = c
        .stdin(std::process::Stdio::null())
        .stdout(file)
        .stderr(std::process::Stdio::null())
        .status();
    let out = std::fs::read(&path);
    let _ = std::fs::remove_file(&path);
    st.ok().filter(|s| s.success())?;
    out.ok()
}

/// Memory available for new work, in MiB: `MemAvailable` on Linux; on macOS the free,
/// speculative, inactive and purgeable pages (`vm_stat`). `Pages free` leaves out the
/// speculative pages, files read ahead that macOS gives back at once and `top` counts as free
/// (Milestone 316). None when it cannot be read.
pub fn available_mib() -> Option<u64> {
    if let Ok(t) = std::fs::read_to_string("/proc/meminfo") {
        let kb: u64 = t
            .lines()
            .find(|l| l.starts_with("MemAvailable:"))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()?;
        return Some(kb / 1024);
    }
    let out = stdout_of(std::process::Command::new("vm_stat"))?;
    let t = String::from_utf8_lossy(&out);
    let page: u64 = t
        .lines()
        .next()?
        .split("page size of ")
        .nth(1)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let pages = |k: &str| -> u64 {
        t.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split(':').nth(1))
            .and_then(|v| v.trim().trim_end_matches('.').parse().ok())
            .unwrap_or(0)
    };
    Some(
        (pages("Pages free")
            + pages("Pages speculative")
            + pages("Pages inactive")
            + pages("Pages purgeable"))
            * page
            / (1 << 20),
    )
}

/// The host's CPU: its vendor (`GenuineIntel`, `AuthenticAMD`, `Apple`) and model name. KVM
/// fingerprints depend on the vendor (docs/design/kvm-engine.md), so every result records it
/// (docs/design/ci.md section 4.1). Read from `/proc/cpuinfo` on Linux and from
/// `machdep.cpu.brand_string` on macOS; None when it cannot be read.
pub fn host_cpu() -> Option<(String, String)> {
    if let Ok(t) = std::fs::read_to_string("/proc/cpuinfo") {
        return host_cpu_of_cpuinfo(&t);
    }
    let mut c = std::process::Command::new("sysctl");
    c.args(["-n", "machdep.cpu.brand_string"]);
    let out = stdout_of(c)?;
    let model = String::from_utf8_lossy(&out).trim().to_string();
    if model.is_empty() {
        return None;
    }
    // Apple Silicon names itself "Apple M2 Pro"; an Intel Mac names its vendor in the model
    let vendor = if model.starts_with("Apple") {
        "Apple"
    } else if model.contains("Intel") {
        "GenuineIntel"
    } else {
        "unknown"
    };
    Some((vendor.into(), model))
}

/// The vendor and the first model name of a `/proc/cpuinfo` text (x86_64: `vendor_id` and `model
/// name`; arm64 Linux has neither and gives `CPU implementer`).
pub fn host_cpu_of_cpuinfo(text: &str) -> Option<(String, String)> {
    let field = |k: &str| {
        text.lines()
            .find(|l| l.split(':').next().is_some_and(|n| n.trim() == k))
            .and_then(|l| l.split_once(':'))
            .map(|(_, v)| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let vendor = field("vendor_id").or_else(|| {
        field("CPU implementer").map(|i| match i.as_str() {
            "0x41" => "ARM".to_string(),
            "0x61" => "Apple".to_string(),
            _ => format!("implementer {i}"),
        })
    })?;
    let model = field("model name").unwrap_or_default();
    Some((vendor, model))
}

/// A booted image that runs schedules from S1, one at a time, each in a fresh VM ([`Engine::start`]).
pub trait Worker {
    /// How long the boot to S1 took (the READY line).
    fn boot_secs(&self) -> f64;

    /// The memory that the worker's engine holds beside its VMs once it is ready, in MiB (the
    /// READY line's `held_mib=`, Milestone 525, tentative number); None when it does not say.
    fn held_mib(&self) -> Option<u64> {
        None
    }

    /// Run one schedule from S1 (and, after a power cut, its recovery boot from S0). The engine
    /// resets its VM to S1 first and computes the fingerprints itself.
    fn run(&mut self, tag: &str, schedule: &Schedule) -> Result<RunResult, EngineError>;

    /// Tear the worker down (QUIT) and wait for the engine to exit.
    fn close(self: Box<Self>) -> Result<(), EngineError>;

    /// The schedule that the last run ([`Worker::run`], [`Worker::run_search`],
    /// [`Worker::run_prefix`]) ran, when it is not the one given (None: the one given). An agent
    /// image's worker with the loop clock runs a schedule with its boot's loops in `loop=`
    /// (Milestone 524, tentative number), and the explorer reports that schedule, so that `hydo
    /// run` of it counts at the same addresses on any host.
    fn ran_as(&self) -> Option<Schedule> {
        None
    }

    /// The state search's run (docs/design/state-search.md): `schedule` from S1, or with
    /// [`SearchReq::branch_from`] from that snapshot of an earlier run of this worker, taking
    /// snapshots at stops that show rare features. Workers that cannot do it say so.
    fn run_search(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        req: &SearchReq,
    ) -> Result<(RunResult, SearchRun), EngineError> {
        let _ = (tag, schedule, req);
        Err(EngineError::Unsupported(
            "this worker has no state search (docs/design/state-search.md)".into(),
        ))
    }

    /// A shrink candidate's run that may continue from a snapshot of an earlier run of this
    /// worker and take snapshots at its step ranges (Milestone 340,
    /// docs/design/shrink-snapshots.md). Workers that cannot say so.
    fn run_prefix(
        &mut self,
        tag: &str,
        schedule: &Schedule,
        req: &PrefixReq,
    ) -> Result<(RunResult, PrefixRun), EngineError> {
        let _ = (tag, schedule, req);
        Err(EngineError::Unsupported(
            "this worker keeps no snapshots for shrinks (docs/design/shrink-snapshots.md)".into(),
        ))
    }

    /// Milestone 536 (tentative number): a run again of a schedule that a run reported
    /// ([`Worker::ran_as`]), as given: a schedule without `loop=` runs without the loop clock,
    /// although this worker's boot counts at loops that its pool found after that run. Workers
    /// without the loop clock run it as [`Worker::run`] does.
    fn run_exact(&mut self, tag: &str, schedule: &Schedule) -> Result<RunResult, EngineError> {
        self.run(tag, schedule)
    }

    /// The guest clock that [`Worker::run_prefix`] of `schedule` would not run again on this
    /// worker (0: it would run from S1). It runs no VM.
    fn prefix_gain(&mut self, schedule: &Schedule) -> u64 {
        let _ = schedule;
        0
    }
}

/// What a shrink's run asks of its worker (Milestone 340, docs/design/shrink-snapshots.md).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrefixReq {
    /// Continue from the deepest snapshot of this worker that the run's controller reaches with
    /// the commands of the snapshot's own run (and the same host part); false: from S1.
    pub continue_: bool,
    /// Take snapshots at the run's step ranges, for later runs to continue from.
    pub take: bool,
    /// Also run the schedule from S1 without snapshots and compare (`--check-continued`); the
    /// result is the run from S1's.
    pub check: bool,
    /// The snapshots the worker keeps, and the snapshots one run takes at most (0: the
    /// worker's defaults). Each Mac snapshot is a file of the guest RAM's pages that are not
    /// zero, so a large guest keeps fewer.
    pub keep: usize,
    pub per_run: usize,
    /// Milestone 536 (tentative number): the schedule is one that a run reported, and runs as
    /// given ([`Worker::run_exact`]): the run again of a failure.
    pub exact: bool,
}

/// What a shrink's run did with snapshots besides its RESULT (Milestone 340).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrefixRun {
    /// The snapshot it continued from (None: from S1).
    pub from: Option<String>,
    /// The guest clock from S1 to that snapshot, which the run did not run again.
    pub skipped: u64,
    /// The guest clock of the whole run from S1 (the skipped part included).
    pub clock: u64,
    /// The snapshots it took, and the wall seconds the engine took for them.
    pub taken: u64,
    pub snap_secs: f64,
    /// With [`PrefixReq::check`], when the run took or used a snapshot: None when the run
    /// from S1 gave the same result, consoles and transcripts, else what differed.
    pub differs: Option<String>,
    /// Whether the check ran.
    pub checked: bool,
}

/// What the state search asks of one run (docs/design/state-search.md).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchReq {
    /// The snapshot names this run may take, in order (empty: it takes none).
    pub snap_names: Vec<String>,
    /// The number of runs that showed each feature so far.
    pub counts: std::collections::BTreeMap<String, u64>,
    /// A feature is rare when its count is at most this.
    pub rare: u64,
    /// Also take a snapshot at the first stop of each feature new to the run when no feature is
    /// rare (the corpus is empty).
    pub any_new: bool,
    /// Branch: run from this snapshot, which an earlier run of this worker took.
    pub branch_from: Option<String>,
    /// For a target whose console shows no features: snapshots at the first stops this much
    /// guest clock past the run's start (a branch: its snapshot), whatever they show.
    pub spread: Vec<u64>,
}

/// One snapshot a run took.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchSnap {
    pub name: String,
    /// The stop's number and clock value.
    pub stop: u64,
    pub at: u64,
    /// The features this stop showed for the first time in the run.
    pub new: Vec<String>,
}

/// What the state search learns from one run besides its RESULT.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchRun {
    pub snaps: Vec<SearchSnap>,
    /// Every feature the run showed, once each, in the order first seen.
    pub features: Vec<String>,
    /// The guest clock the run advanced (from S1, or from the branch point).
    pub clock: u64,
    /// The clock value of the run's first stop (a branch: its snapshot's).
    pub clock0: u64,
    /// The workload step ranges the controller ran, as (first step, end step, stop of the end).
    pub ranges: Vec<(u64, u64, u64)>,
    /// A branch whose controller did not send the parent's commands up to the snapshot: why.
    /// No VM ran.
    pub invalid: Option<String>,
}

/// A [`ControlledEngine`]'s booted engine ([`ControlledBoot::ready`]): it runs controlled runs
/// from the snapshots the host took, one at a time, each in a fresh VM.
pub trait ControlledWorker {
    /// How long the boot to S1 took (the READY line).
    fn boot_secs(&self) -> f64;

    /// [`Worker::held_mib`]: what the engine holds beside its VMs once it is ready, in MiB.
    fn held_mib(&self) -> Option<u64> {
        None
    }

    /// Start a run under lock-step control (`CTL`/`RESUME`, [`lockstep`]): the returned session
    /// reports every stop and waits for the caller's commands until the run's RESULT.
    /// `log`: also write the transcript (`< ` host lines, `> ` engine lines), request included.
    fn lockstep<'a>(
        &'a mut self,
        start: &LockstepStart,
        log: Option<&'a mut dyn std::io::Write>,
    ) -> Result<Lockstep<'a>, EngineError>;

    /// One schedule from S1 under a host controller (M126; the design's `run_controlled`): the
    /// engine's CTL request, then `driver` answers every stop until the run's RESULT (the power
    /// cut's recovery VM included). `log`: also write the engine transcript.
    fn run_controlled<'a>(
        &'a mut self,
        tag: &str,
        schedule: &Schedule,
        driver: &mut dyn lockstep::Driver,
        log: Option<&'a mut dyn std::io::Write>,
    ) -> Result<RunResult, EngineError> {
        let start = LockstepStart::Run {
            tag: tag.to_string(),
            schedule: schedule.clone(),
        };
        let mut ls = self.lockstep(&start, log)?;
        driver.drive(&mut ls)
    }

    /// The same from a snapshot an earlier controlled run of this worker took (`RESUME`).
    fn resume<'a>(
        &'a mut self,
        tag: &str,
        snapshot: &str,
        driver: &mut dyn lockstep::Driver,
        log: Option<&'a mut dyn std::io::Write>,
    ) -> Result<RunResult, EngineError> {
        let start = LockstepStart::Resume {
            tag: tag.to_string(),
            snapshot: snapshot.to_string(),
        };
        let mut ls = self.lockstep(&start, log)?;
        driver.drive(&mut ls)
    }

    /// Tear the worker down (QUIT) and wait for the engine to exit.
    fn close(self: Box<Self>) -> Result<(), EngineError>;
}

/// What engine `kind` refuses in a schedule's host part, said before any VM boots or is restored
/// (None: it runs it). hvx refuses what its module would refuse when the schedule is armed
/// ([`hydo_hvx::sched::refusal`]: tick jitter of a tick period or more, a `pp=` period of 512
/// branches or less, too many extra ticks); the Mac and KVM engines refuse the host tokens only
/// hvx applies ([`hydo_hvm::machine::host_token_problem`]). A refused schedule tests nothing:
/// `hydo run` stops with the message, and the explorer records the run as refused, never as a
/// failure (Milestone 208). The image is taken to be of this hydo's fingerprint epoch.
pub fn refusal(kind: EngineKind, s: &hydo_schedule::Schedule) -> Option<String> {
    refusal_on(kind, 1, hydo_image::EPOCH, s)
}

/// [`refusal`] on a machine of `vcpus` vCPUs for an image built at the fingerprint epoch
/// `epoch` (its record; `BootSpec::epoch`): the KVM engine with several vCPUs applies the turn
/// tokens `q=` and `qs=` (counted in exits) and not yet tick jitter
/// (docs/design/kvm-vcpus.md), and the Mac and KVM engines run a pause of threads only on an
/// image of epoch 3 or later, whose guest kernel has cgroups (Milestone 234).
pub fn refusal_on(
    kind: EngineKind,
    vcpus: u32,
    epoch: u64,
    s: &hydo_schedule::Schedule,
) -> Option<String> {
    use hydo_schedule::HostToken;
    if kind == EngineKind::Kvm && vcpus > 1 {
        if let Some(t) = s
            .host
            .iter()
            .find(|t| matches!(t, HostToken::Tj(_) | HostToken::Tjx(_)))
        {
            return Some(format!(
                "host token {t} with several vCPUs (tick jitter is one vCPU's for now) (on kvm)"
            ));
        }
        let rest = hydo_schedule::Schedule {
            host: s
                .host
                .iter()
                .filter(|t| !matches!(t, HostToken::Q(_) | HostToken::Qs(_)))
                .cloned()
                .collect(),
            guest: s.guest.clone(),
        };
        return refusal_on(kind, 1, epoch, &rest);
    }
    // Milestone 226: a pause of threads freezes them with the guest kernel's cgroup v2 freezer.
    // hvx boots the x86_64 kernel that has always had them; the Mac and KVM engines boot an image
    // built at epoch 3 or later with a kernel that has them (Milestone 234), and an older image
    // with the kernel it was recorded with, which has none (allnoconfig and a list)
    if kind != EngineKind::Hvx && !hydo_image::defaults(epoch, "").cgroups {
        if let Some(t) = s.guest.iter().find(|t| {
            matches!(
                t,
                hydo_schedule::GuestToken::Pause(hydo_schedule::Pause::Timer {
                    thread: Some(_),
                    ..
                })
            )
        }) {
            return Some(format!(
                "{t}: a pause of threads needs the guest kernel's cgroup v2 freezer, and this \
                 image was built at fingerprint epoch {epoch}, whose guest kernels of the Mac and \
                 KVM engines have no cgroups; rebuild the image with this hydo (hydo build), \
                 pause the whole workload (P=workload@...), or run on hvx (on {})",
                kind.name()
            ));
        }
    }
    // the state search's timing switch (docs/design/state-search.md) is built on KVM and the
    // Mac engine; hvx's timing is the module's
    if kind == EngineKind::Hvx && !s.branch_points().is_empty() {
        return Some(format!(
            "br= (a branch point that changes the timing) is not supported on {}",
            kind.name()
        ));
    }
    match kind {
        EngineKind::Hvx => hydo_hvx::sched::refusal(s),
        EngineKind::Hvm | EngineKind::Kvm => hydo_hvm::machine::host_token_problem(s),
    }
    .map(|r| format!("{r} (on {})", kind.name()))
}

/// The verdict of a run an engine refused before it ran (an explorer worker writes it for a
/// schedule [`refusal`] refuses or one that does not parse; the engines' own refusals read
/// `ERROR refused: ...` on hvx and `UNSUPPORTED on <engine>: ...` on the Mac and KVM).
pub fn is_refused(verdict: &str) -> bool {
    verdict.starts_with("ERROR refused:") || verdict.starts_with("UNSUPPORTED on ")
}

pub use hydo_engine_proto::{
    budget, is_host_error, is_host_time, spin_loop_at, spin_loop_words, spin_loops_at,
    spin_loops_words, HOST_OOM, HOST_TIME, SPIN_COUNTER_WORDS, SPIN_LOOP_WORDS, SPIN_WORDS,
};

/// Milestone 462 (tentative number): the engine setting of `--run-limit SECS`, the host time each
/// phase of a run may take on `kind`: hvx's `HVX_EXPLORE_WALL_SECS` (default 900 s), the KVM
/// engine's `HYDO_KVM_WALL_SECS` and the Mac engine's `HVM_WALL_SECS` (no limit by default).
pub fn run_limit_env(kind: EngineKind, secs: u64) -> (String, String) {
    use hydo_config::registry::{HVM_WALL_SECS, HVX_EXPLORE_WALL_SECS, HYDO_KVM_WALL_SECS};
    let k = match kind {
        EngineKind::Hvx => HVX_EXPLORE_WALL_SECS,
        EngineKind::Kvm => HYDO_KVM_WALL_SECS,
        EngineKind::Hvm => HVM_WALL_SECS,
    };
    (k.to_string(), secs.to_string())
}

/// Milestone 420: whether a run tested nothing of the system: the engine refused its schedule
/// ([`is_refused`]), or the host's lack of memory ended it ([`is_host_error`]). Neither is a
/// failure.
pub fn not_run(verdict: &str) -> bool {
    is_refused(verdict) || is_host_error(verdict) || is_host_time(verdict)
}

/// The engine for this platform under a release root, with the configuration the program read.
pub fn native(root: &std::path::Path, config: hydo_config::Env) -> Box<dyn ControlledEngine> {
    match EngineKind::native() {
        EngineKind::Hvx => Box::new(hvx::Hvx::for_release(root, config)),
        EngineKind::Hvm => Box::new(hvm::Hvm::for_release(root, config)),
        EngineKind::Kvm => Box::new(kvm::Kvm::for_release(root, config)),
    }
}

#[cfg(test)]
mod thread_pause_tests {
    use super::{refusal, refusal_on, EngineKind};

    /// Milestone 226: a pause of threads needs cgroups in the guest kernel. hvx's has them.
    /// Since Milestone 234 the Mac and KVM engines boot an image built at epoch 3 or later with
    /// kernels that have them; an image built before boots the kernels it was recorded with,
    /// which have none, so the pause is refused before any VM with a message to rebuild it.
    /// Every engine runs a pause of the whole workload.
    #[test]
    fn a_pause_of_threads_needs_an_image_of_epoch_3_off_hvx() {
        let t = hydo_schedule::Schedule::parse("disk=none | run P=workload/w#2@0~5:45").unwrap();
        for (k, name) in [(EngineKind::Hvm, "hvm"), (EngineKind::Kvm, "kvm")] {
            for e in [1, 2] {
                let why = refusal_on(k, 1, e, &t).expect("refused");
                assert!(
                    why.contains("cgroup v2 freezer")
                        && why.contains(&format!("epoch {e}"))
                        && why.contains("rebuild the image")
                        && why.ends_with(&format!("(on {name})")),
                    "{why}"
                );
            }
            assert_eq!(refusal_on(k, 1, 3, &t), None);
            assert_eq!(refusal(k, &t), None);
        }
        assert_eq!(refusal_on(EngineKind::Kvm, 2, 3, &t), None);
        assert!(refusal_on(EngineKind::Kvm, 2, 2, &t).is_some());
        for e in [1, 2, 3] {
            assert_eq!(refusal_on(EngineKind::Hvx, 1, e, &t), None);
        }
        let w = hydo_schedule::Schedule::parse("disk=none | run P=workload@0~5:45").unwrap();
        for k in [EngineKind::Hvm, EngineKind::Kvm] {
            assert_eq!(refusal_on(k, 1, 2, &w), None);
        }
    }

    /// Milestone 313: hvx refuses every block fault before any VM; the Mac and KVM engines run
    /// them.
    #[test]
    fn hvx_refuses_the_block_faults() {
        for s in [
            "disk=cut dseed=1 torn=50 | run C=3",
            "disk=none mis=7 | run",
            "disk=none lse=2048+8:rot | run",
            "disk=none hang=12+1000 | run",
            "disk=none | run G=db@3:bad",
            "disk=none | run G=db@3+1:rot,len=512",
        ] {
            let t = hydo_schedule::Schedule::parse(s).unwrap();
            let why = refusal(EngineKind::Hvx, &t).unwrap_or_else(|| panic!("{s}: not refused"));
            assert!(
                why.contains("Mac and KVM engines") && why.ends_with("(on hvx)"),
                "{why}"
            );
            for k in [EngineKind::Hvm, EngineKind::Kvm] {
                assert_eq!(refusal(k, &t), None, "{s}");
            }
        }
        let flip = hydo_schedule::Schedule::parse("disk=none | run G=db@3:flip").unwrap();
        assert_eq!(refusal(EngineKind::Hvx, &flip), None);
    }
}

#[cfg(test)]
mod host_cpu_tests {
    use super::host_cpu_of_cpuinfo;

    #[test]
    fn the_vendor_and_model_come_from_cpuinfo() {
        let amd = "processor\t: 0\nvendor_id\t: AuthenticAMD\ncpu family\t: 25\nmodel name\t: AMD EPYC 9V74 80-Core Processor\n\nprocessor\t: 1\nvendor_id\t: AuthenticAMD\n";
        assert_eq!(
            host_cpu_of_cpuinfo(amd),
            Some((
                "AuthenticAMD".into(),
                "AMD EPYC 9V74 80-Core Processor".into()
            ))
        );
        let arm = "processor\t: 0\nBogoMIPS\t: 48.00\nCPU implementer\t: 0x41\n";
        assert_eq!(host_cpu_of_cpuinfo(arm), Some(("ARM".into(), "".into())));
        assert_eq!(host_cpu_of_cpuinfo("nothing here\n"), None);
    }
}

#[cfg(test)]
mod stdout_tests {
    use super::stdout_of;

    /// The output comes through the file, a failing command gives None, and a child that keeps
    /// running in the background (as an engine another thread started would) does not keep the
    /// read waiting: the old pipe waited for it.
    #[test]
    fn a_command_s_output_comes_through_a_file() {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", "echo one; (sleep 30 &) ; echo two"]);
        let t0 = std::time::Instant::now();
        assert_eq!(stdout_of(c).as_deref(), Some(&b"one\ntwo\n"[..]));
        assert!(t0.elapsed() < std::time::Duration::from_secs(10));
        let mut f = std::process::Command::new("sh");
        f.args(["-c", "echo x; exit 3"]);
        assert_eq!(stdout_of(f), None);
        assert!(super::host_cpu().is_some());
    }
}

#[cfg(test)]
mod worker_memory_tests {
    use super::WorkerMemory;

    #[test]
    fn the_shared_part_counts_once() {
        let copies = WorkerMemory::copies(1024);
        assert_eq!(copies.total(4), 4 * 2304);
        assert_eq!(copies.fit(8 * 1024), 3);
        let shared = crate::hvm::worker_memory(4096, true);
        assert_eq!(shared.total(1) + 3 * shared.per_worker, shared.total(4));
        assert_eq!(shared.fit(shared.total(5)), 5);
        // at least one, whatever the machine has
        assert_eq!(shared.fit(100), 1);
        assert_eq!(
            crate::hvm::worker_memory(4096, false),
            WorkerMemory::copies(4096)
        );
    }
}

#[cfg(test)]
mod engine_gone_tests {
    use super::EngineError;

    /// Milestone 449: an ended engine is known in the links' words and in the host controller's
    /// own words around them (campaign O's stopped Mac engine: `unexpected engine output: "the
    /// engine exited"`), and a write that found no reader; another protocol error is not.
    #[test]
    fn an_ended_engine_is_known_in_any_words() {
        for e in [
            EngineError::Protocol("the engine exited".into()),
            EngineError::Protocol(EngineError::Protocol("the engine exited".into()).to_string()),
            EngineError::Protocol("Broken pipe (os error 32)".into()),
            EngineError::Io(std::io::Error::from(std::io::ErrorKind::BrokenPipe)),
        ] {
            assert!(e.engine_gone(), "{e}");
        }
        for e in [
            EngineError::Protocol("RESULT a fp=1 wfp=2 secs=0 verdict=ERROR x".into()),
            EngineError::Unsupported("the engine exited".into()),
            EngineError::NotReady("the engine exited".into()),
        ] {
            assert!(!e.engine_gone(), "{e}");
        }
    }
}

#[cfg(test)]
mod run_limit_tests {
    use super::{run_limit_env, EngineKind};

    /// Milestone 462 (tentative number): `--run-limit SECS` is each engine's own setting.
    #[test]
    fn each_engine_gets_its_own_setting() {
        assert_eq!(
            run_limit_env(EngineKind::Hvx, 120),
            ("HVX_EXPLORE_WALL_SECS".to_string(), "120".to_string())
        );
        assert_eq!(
            run_limit_env(EngineKind::Kvm, 120),
            ("HYDO_KVM_WALL_SECS".to_string(), "120".to_string())
        );
        assert_eq!(
            run_limit_env(EngineKind::Hvm, 30),
            ("HVM_WALL_SECS".to_string(), "30".to_string())
        );
    }
}

#[cfg(test)]
mod epoch_nine_tests {
    use super::{BootSpec, CpuLevel, EngineKind, SnapshotStore};

    fn spec(epoch: u64) -> BootSpec {
        BootSpec {
            image: "/i/x-disk.img".into(),
            ram_mib: 1024,
            vcpus: 1,
            cpu: CpuLevel::V2,
            cpu_cache: false,
            epoch,
            kernel: "/g/bzImage".into(),
            initrd: Some("/g/initramfs-kafka.cpio.gz".into()),
            outdir: "/o".into(),
            snapshots: SnapshotStore::Memory,
        }
    }

    /// Milestone 470 (tentative number): an image of the fingerprint epoch 9 or later boots on
    /// hvx with the CMOS clock and has its RAM hashed by the tree; an older image passes neither
    /// word, so an engine program older than the milestone runs it as before. The other engines
    /// never get the words.
    #[test]
    fn the_hvx_engine_gets_the_cmos_clock_and_the_ram_tree_from_the_epoch_9() {
        for e in 1..=8 {
            assert_eq!(spec(e).hvx_epoch_options(), (false, false), "epoch {e}");
            let a = spec(e).engine_args(EngineKind::Hvx).join(" ");
            assert!(
                !a.contains("--cmos-clock") && !a.contains("--ram-hash"),
                "{a}"
            );
            assert!(
                !spec(e).hvx_exit_tick() && !a.contains("--tick-landing"),
                "{a}"
            );
        }
        assert_eq!(hydo_image::EPOCH, 11, "the epoch of Milestone 553");
        for e in [9, 10] {
            assert_eq!(spec(e).hvx_epoch_options(), (true, true), "epoch {e}");
            assert!(spec(e).hvx_exit_tick(), "epoch {e}");
            // Milestone 527 (tentative number): the base file from the epoch 10
            let mut want = vec![
                "--cmos-clock",
                "on",
                "--ram-hash",
                "tree",
                "--tick-landing",
                "exit",
            ];
            if e >= 10 {
                want.extend(["--disk-base", "on"]);
            }
            assert_eq!(spec(e).hvx_disk_base(), e >= 10, "epoch {e}");
            assert_eq!(spec(e).engine_args(EngineKind::Hvx), want);
            for k in [EngineKind::Hvm, EngineKind::Kvm] {
                let a = spec(e).engine_args(k).join(" ");
                assert!(
                    !a.contains("--cmos-clock")
                        && !a.contains("--ram-hash")
                        && !a.contains("--tick-landing")
                        && !a.contains("--disk-base"),
                    "{a}"
                );
            }
        }
    }
}
