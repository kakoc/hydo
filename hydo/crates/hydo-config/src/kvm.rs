//! The KVM engine (hydo-kvm, docs/design/kvm-engine.md): which engine runs and where
//! ([`Engine`], read by hydo-engine and the `hydo` command) and the engine's own options
//! ([`Options`]). Numbers are kept as text and read by the engine at the point of use, as the
//! other engines' options are.

use crate::registry::*;
use crate::Env;
use std::path::PathBuf;

/// Where the KVM engine runs (`HYDO_KVM`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    /// On a thread of this process (the default: KVM allows several VMs in one process).
    #[default]
    InProcess,
    /// `process`: the program `hydo-kvm`, one process per worker.
    Program,
}

/// Which x86_64 engine the `hydo` command uses on Linux (`HYDO_BACKEND`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    /// The hvx kernel module (`/dev/hvx`), the default.
    #[default]
    Hvx,
    /// Stock Linux KVM (`/dev/kvm`).
    Kvm,
}

impl Backend {
    pub fn parse(s: &str) -> Option<Backend> {
        match s {
            "hvx" => Some(Backend::Hvx),
            "kvm" => Some(Backend::Kvm),
            _ => None,
        }
    }
}

/// The KVM engine group (hydo-engine, hydo-cli).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Engine {
    /// `HYDO_KVM`: `process`, else in this process.
    pub choice: Choice,
    /// `HYDO_KVM_ENGINE`: the engine program; None (unset or empty): the tree's or release's.
    pub program: Option<PathBuf>,
    /// `HYDO_KVM_KERNEL`: the guest kernel; None: `bzImage-kvm` found by its sha256.
    pub kernel: Option<PathBuf>,
    /// `HYDO_KVM_DEV`: the device (default `/dev/kvm`).
    pub dev: Option<PathBuf>,
    /// `HYDO_BACKEND`: `kvm` makes the `hydo` command use this engine; None: unset (hvx).
    pub backend: Option<String>,
}

/// The device KVM is opened at by default.
pub const DEFAULT_DEV: &str = "/dev/kvm";

impl Engine {
    pub fn from_env(e: &Env) -> Engine {
        Engine {
            choice: match e.text(HYDO_KVM).as_deref() {
                Some("process") => Choice::Program,
                _ => Choice::InProcess,
            },
            program: e.path_nonempty(HYDO_KVM_ENGINE),
            kernel: e.path_nonempty(HYDO_KVM_KERNEL),
            dev: e.path_nonempty(HYDO_KVM_DEV),
            backend: e.nonempty(HYDO_BACKEND),
        }
    }

    /// The device path.
    pub fn dev(&self) -> PathBuf {
        self.dev
            .clone()
            .unwrap_or_else(|| PathBuf::from(DEFAULT_DEV))
    }
}

/// The KVM engine's own options (hydo-kvm).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// `HYDO_KVM_DEV`: the device (default `/dev/kvm`).
    pub dev: Option<String>,
    /// `HYDO_KVM_STEP`: nanoseconds of guest time per VM exit (default 2500).
    pub step: Option<String>,
    /// `HYDO_KVM_RUN_EXITS`: the exit budget per phase (default 50,000,000).
    pub run_exits: Option<String>,
    /// `HYDO_KVM_SPIN_SECS`: host seconds without an exit before a SPIN (default 10).
    pub spin_secs: Option<String>,
    /// `HYDO_KVM_SPIN_MS`: host milliseconds without an exit before the spin observer looks
    /// (default 5).
    pub spin_ms: Option<String>,
    /// `HYDO_KVM_TRACE`: one line per exit into this file.
    pub trace: Option<String>,
    /// `HYDO_KVM_ECHO`, set: the console copied to stdout (the program).
    pub echo: bool,
    /// `HYDO_KVM_DIAG`, set: per-component hashes of a run's end state.
    pub diag: bool,
    /// `HYDO_KVM_DIAG_RAM`: with HYDO_KVM_DIAG, the first this many MiB of guest RAM written next
    /// to each fingerprint (`<tag>.<phase>.ram`).
    pub diag_ram: Option<String>,
    /// `HYDO_KVM_TRACE_UNKNOWN`, set: log MSRs and ports the engine's model does not know.
    pub trace_unknown: bool,
    /// `HYDO_KVM_GAPS`: log exit-free stretches at least this many seconds long.
    pub gaps: Option<String>,
    /// `HYDO_KVM_CRAWL_SECS`: host seconds of computing with a crawling guest clock after which
    /// a run ends as a SPIN (Milestone 452, tentative number; `0`: off).
    pub crawl_secs: Option<String>,
    /// `HYDO_KVM_WALL_SECS`: host seconds each phase of a run may take (`--run-limit SECS`,
    /// Milestone 462, tentative number; unset: 7,200 since Milestone 469, tentative number; `0`:
    /// no limit).
    pub wall_secs: Option<String>,
    /// `HYDO_KVM_SPIN_STATE`: the spin observer's full-state cycles; None (unset): the image's
    /// epoch decides (on from epoch 2, M204), `0` off, any other value on.
    pub spin_state: Option<bool>,
    /// `HYDO_KVM_NO_FP`, set: no fingerprints (they read as 0), to measure what they cost.
    pub no_fp: bool,
    /// `HYDO_KVM_PORTABLE_FP`: portable fingerprints, the same on AMD and Intel hosts (Milestone
    /// 457, tentative number); None (unset): the image's epoch decides (on from epoch 9,
    /// Milestone 474, tentative number), `0` off, any other value on.
    pub portable_fp: Option<bool>,
    /// `HYDO_PREEMPT_RECORD`, set and not `0`: a record per forced preemption point.
    pub preempt_record: bool,
    /// `HYDO_CONTRACTS`: the function contracts' plan (Milestone 255).
    pub contracts: Option<String>,
    /// `HYDO_GUEST_DISKS`: the image's added disks (Milestone 263).
    pub guest_disks: Option<String>,
    /// `HYDO_BRANCH_TICK`: the branch tick's period (Milestone 274).
    pub branch_tick: Option<u64>,
    /// `HYDO_KVM_BRANCH_MARGIN`: where the branch tick's overflow is set (Milestone 274).
    pub branch_margin: Option<String>,
    /// `HYDO_CLOCK_JITTER`, set: seeded clock reads (Milestone 454).
    pub clock_jitter: bool,
    /// `HYDO_WORK_CLOCK`: nanoseconds per user-mode conditional branch (Milestone 454).
    pub work_clock: Option<u64>,
    /// `HYDO_KVM_PHASES`, set and not `0`: a line per boot and run in the engine's log with where
    /// its host time went (Milestone 472, tentative number).
    pub phases: bool,
    /// `HYDO_KVM_SYSCALL_CLOCK`: the system-call clock (Milestone 498, tentative number): `0`
    /// off, a number the system calls per clock event, any other value on with the default;
    /// None (unset): the image's epoch decides.
    pub syscall_clock: Option<String>,
    /// `HYDO_KVM_GUEST_DEBUG`: KVM's guest debugging stays on between the engine's breakpoints
    /// (Milestone 515, tentative number); None (unset): the image's epoch decides (on from epoch
    /// 10), `0` off, any other value on.
    pub guest_debug: Option<bool>,
    /// `HYDO_LOOP_CLOCK`: the loop clock's search (Milestone 517, tentative number): on only
    /// with `search` (Milestone 546, tentative number); any other value, and None (unset), off.
    pub loop_clock: Option<String>,
    /// `HYDO_KVM_LOOP_ROOM`: the loop clock's room for three addresses of one process
    /// (Milestone 557, tentative number); None (unset): the image's epoch decides (on from epoch
    /// 12), `0` off, any other value on.
    pub loop_room: Option<bool>,
    /// `HYDO_KVM_CLOCK_PAGE`: the engine offers the clock page (Milestone 564, tentative
    /// number); None (unset): the image's epoch decides (on from epoch 12), `0` off, any other
    /// value on.
    pub clock_page: Option<bool>,
    /// `HYDO_KVM_CONSOLE_STRINGS`: where the clock page is offered, the engine offers the
    /// console's strings too (Milestone 569, tentative number); None (unset): the image's epoch
    /// decides (on from epoch 12), `0` off, any other value on.
    pub console_strings: Option<bool>,
    /// `HYDO_KVM_WRITTEN_PAGES`: set and not `0`: a restore to the base RAM is mapped from gives
    /// back only the pages written since (Milestone 576, tentative number); unset or `0` (the
    /// default since merge batch 23, which measured no gain): a restore maps guest RAM from the
    /// snapshot's base again.
    pub written_pages: bool,
    /// `HYDO_KVM_CMDLINE_EXTRA`: words appended to the guest kernel's command line (Milestone
    /// 517, tentative number).
    pub cmdline_extra: Option<String>,
}

impl Options {
    pub fn from_env(e: &Env) -> Options {
        let t = |k: &str| e.text(k);
        Options {
            dev: t(HYDO_KVM_DEV),
            step: t(HYDO_KVM_STEP),
            run_exits: t(HYDO_KVM_RUN_EXITS),
            spin_secs: t(HYDO_KVM_SPIN_SECS),
            spin_ms: t(HYDO_KVM_SPIN_MS),
            trace: t(HYDO_KVM_TRACE),
            echo: e.is_set(HYDO_KVM_ECHO),
            diag: e.is_set(HYDO_KVM_DIAG),
            diag_ram: t(HYDO_KVM_DIAG_RAM),
            trace_unknown: e.is_set(HYDO_KVM_TRACE_UNKNOWN),
            gaps: t(HYDO_KVM_GAPS),
            crawl_secs: t(HYDO_KVM_CRAWL_SECS),
            wall_secs: t(HYDO_KVM_WALL_SECS),
            spin_state: e.text(HYDO_KVM_SPIN_STATE).map(|v| v != "0"),
            no_fp: e.is_set(HYDO_KVM_NO_FP),
            portable_fp: e.text(HYDO_KVM_PORTABLE_FP).map(|v| v != "0"),
            preempt_record: e.set_not_0(HYDO_PREEMPT_RECORD),
            contracts: t(HYDO_CONTRACTS).filter(|p| !p.is_empty()),
            guest_disks: t(HYDO_GUEST_DISKS).filter(|p| !p.is_empty()),
            branch_tick: t(HYDO_BRANCH_TICK).and_then(|p| p.trim().parse().ok()),
            branch_margin: t(HYDO_KVM_BRANCH_MARGIN),
            clock_jitter: e.is_set(HYDO_CLOCK_JITTER),
            work_clock: t(HYDO_WORK_CLOCK)
                .and_then(|p| p.trim().parse().ok())
                .filter(|&n| n > 0),
            phases: e.set_not_0(HYDO_KVM_PHASES),
            syscall_clock: t(HYDO_KVM_SYSCALL_CLOCK),
            guest_debug: e.text(HYDO_KVM_GUEST_DEBUG).map(|v| v != "0"),
            loop_clock: t(HYDO_LOOP_CLOCK).filter(|v| !v.is_empty()),
            loop_room: e.text(HYDO_KVM_LOOP_ROOM).map(|v| v != "0"),
            clock_page: e.text(HYDO_KVM_CLOCK_PAGE).map(|v| v != "0"),
            console_strings: e.text(HYDO_KVM_CONSOLE_STRINGS).map(|v| v != "0"),
            written_pages: e.set_not_0(HYDO_KVM_WRITTEN_PAGES),
            cmdline_extra: t(HYDO_KVM_CMDLINE_EXTRA).filter(|v| !v.trim().is_empty()),
        }
    }
}
