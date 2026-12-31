//! The inventory: every `HYDO_*`, `HVX_*` and `HVM_*` name the Rust crates use, with its owner,
//! kind, type, default, readers and documentation. [`VARIABLES`] is the one list; each entry also
//! becomes a constant of the same name (`hydo_config::registry::HVX_DEV == "HVX_DEV"`), which is
//! how code outside this crate names a variable. `INVENTORY.md` next to this crate is this list
//! printed by [`inventory_markdown`]; a test fails when the two differ.
//!
//! Only names of the kinds [`Kind::User`] and [`Kind::Developer`] are read from hydo's own
//! environment, and only by [`crate::Env::process`]. The other kinds are documented here so the
//! list is complete: test switches read by test code, the guest interface (names hydo hands to
//! the guest's commands, or that guest programs read), variables of an image's
//! `/etc/hydo/manifest.sh` that the host reads back, and names hydo sets for a program it starts.

/// Who owns a variable (which typed group of [`crate::Config`] carries it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// [`crate::engine::Engine`]: which hvx engine runs, the device, the module lock, the program.
    Engine,
    /// [`crate::hvx::Options`]: the hvx engine's own switches (hydo-hvx).
    HvxEngine,
    /// [`crate::hvx::Options`]: the hvx engine's diagnostics (hydo-hvx), for developers.
    HvxDiagnostics,
    /// [`crate::run::Paths`]: where images and the shared-lock wrapper are.
    Paths,
    /// [`crate::run::Pool`]: the explorer's worker pool.
    Pool,
    /// [`crate::build::Build`]: inputs of an image build (hydo-build).
    Build,
    /// [`crate::hvm::Engine`] and [`crate::hvm::Options`]: the Mac engine (hydo-engine, hydo-hvm).
    Hvm,
    /// [`crate::kvm::Engine`] and [`crate::kvm::Options`]: the KVM engine (hydo-engine, hydo-kvm).
    Kvm,
    /// [`crate::run::Control`]: the host controller of agent images (hydo-control).
    Control,
    /// [`crate::run::Cli`]: the `hydo` command.
    Cli,
    /// [`crate::tools::Tools`]: helper programs (hydo-nix-fetch, hydo-grpc-gen).
    Tools,
    /// Switches of the workspace's tests and examples (read by test code only).
    Tests,
    /// The guest interface: set for guest commands or read by guest programs.
    Guest,
    /// Shell variables of an image's `/etc/hydo/manifest.sh`.
    Image,
    /// Set by hydo for a program it starts.
    Passed,
}

/// What kind of name it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// User-facing configuration, read from hydo's environment (through [`crate::Env`]).
    User,
    /// Developer-only configuration (diagnostics, a tree's paths, checks), read from hydo's
    /// environment (through [`crate::Env`]).
    Developer,
    /// A test or example switch, read by test code (`tests/`, `examples/`) only.
    Test,
    /// The guest interface: hydo never reads it from its own environment.
    Guest,
    /// A variable of an image's `/etc/hydo/manifest.sh` (not an environment variable).
    Image,
    /// Set by hydo in the environment of a program it starts; hydo does not read it.
    Passed,
}

impl Kind {
    /// Read from hydo's own environment (by [`crate::Env::process`]).
    pub fn is_host_config(self) -> bool {
        matches!(self, Kind::User | Kind::Developer)
    }
}

/// One entry of the inventory.
#[derive(Clone, Copy, Debug)]
pub struct Variable {
    pub name: &'static str,
    pub group: Group,
    pub kind: Kind,
    /// Its type and how a value is read (for example "flag: set and not `0`").
    pub ty: &'static str,
    /// Its default ("" when there is none or it is unset by default).
    pub default: &'static str,
    /// Who reads (or, for [`Kind::Guest`] and [`Kind::Passed`], who sets) it.
    pub readers: &'static str,
    /// What it does.
    pub doc: &'static str,
}

/// A variable removed in M144 or later, with why.
#[derive(Clone, Copy, Debug)]
pub struct Removed {
    pub name: &'static str,
    pub why: &'static str,
}

macro_rules! variables {
    ($( $(#[doc = $doc:literal])* $name:ident: $group:ident, $kind:ident, $ty:literal, $default:literal, $readers:literal; )*) => {
        $(
            $(#[doc = $doc])*
            pub const $name: &str = stringify!($name);
        )*
        /// Every variable, in this file's order.
        pub const VARIABLES: &[Variable] = &[
            $( Variable {
                name: stringify!($name),
                group: Group::$group,
                kind: Kind::$kind,
                ty: $ty,
                default: $default,
                readers: $readers,
                doc: concat!($($doc, "\n",)*),
            }, )*
        ];
    };
}

variables! {
    // ------------------------------------------------------------------ Engine
    /// Where the hvx engine runs: `inproc` on a thread of this process, `process` (or `c`) as
    /// the program `hydo-hvx`; anything else: in this process exactly when this is Linux,
    /// `HYDO_SUDO` is not `1` and this process can read and write the device.
    HYDO_ENGINE: Engine, User, "word: inproc | process | c", "auto", "hydo-engine";
    /// `1`: the engine program runs under sudo even when the user can open the device (the
    /// release's `libexec/hvx-run` reads it too; `hydo doctor` reports it).
    HYDO_SUDO: Engine, User, "flag: exactly `1`", "", "hydo-engine, hydo-cli, libexec/hvx-run";
    /// The hvx device (another name: a side module). An empty value means the default.
    HVX_DEV: Engine, User, "path", "/dev/hvx", "hydo-engine, hydo-hvx, hydo-cli, hydo-build, libexec/hvx-run";
    /// The module lock file every run holds shared (a reload holds it exclusively). An empty
    /// value means the default (in `$SUDO_USER`'s home under sudo).
    HYDO_LOCK: Engine, User, "path", "~/.hvx-module.lock", "hydo-engine, hydo-cli, libexec/hvx-run";
    /// The engine program started when the engine does not run in this process (the name is
    /// the C engine's, deleted in M137).
    HYDO_HVX_EXPLORE: Engine, User, "path", "<root>/target/release/hydo-hvx, else <root>/bin/hydo-hvx", "hydo-engine";
    /// Set and not `0`: a run with forced preemption points (`pct=`) writes
    /// `<tag>.preempt.jsonl` into its directory, one record per point (its exit count, what it
    /// did, and the guest's instruction pointer, mode, page tables, thread pointer and stack
    /// pointer there); `hydo inspect events` and `hydo diff` read it (Milestone 208; the KVM and
    /// Mac engines). Only registers are read: no fingerprint moves.
    HYDO_PREEMPT_RECORD: Engine, User, "flag: set and not `0`", "off", "hydo-kvm, hydo-hvm";
    /// The function contracts' plan (`<image>.contracts.json`, Milestone 241): the engine stops
    /// at each contracted function's entry and return, makes the plan's reads there, and writes
    /// `<tag>.contracts.jsonl`, one record per call. hydo sets it for an image with a plan; the
    /// guest sees nothing, so no fingerprint moves. The Mac engine since Milestone 241, the KVM
    /// engine since Milestone 255.
    HYDO_CONTRACTS: Engine, User, "path", "", "hydo-engine, hydo-hvm, hydo-kvm";
    /// The image's added disks (`guest.disks`, Milestone 263): `<MiB>:<volatile|none>` per disk,
    /// joined by commas, from the image's `/etc/hydo/disks`. hydo sets it for an image with added
    /// disks; without it the engine attaches none.
    HYDO_GUEST_DISKS: Engine, User, "list", "", "hydo-engine, hydo-hvm, hydo-kvm";
    /// The branch tick (`guest.branch_tick`, Milestone 274): its period in the guest's user-mode
    /// conditional branches, from the image's `/etc/hydo/branch-tick`. hydo sets it for an image
    /// with the key; the KVM engine then interrupts a stretch without exits at that count, and the
    /// Mac engine refuses the image. Without it neither engine changes.
    HYDO_BRANCH_TICK: Engine, User, "number", "", "hydo-engine, hydo-kvm";
    /// Seeded clock reads (`guest.clock_jitter`, Milestone 454), from the image's
    /// `/etc/hydo/clock-jitter`. hydo sets it for an image with the key; the KVM engine then moves
    /// its clock by a seeded amount of 0 to 1,023 ns at each read of its clock port, and the Mac
    /// engine moves the guest's counter by 0 to 63 ticks (up to 2.6 us) at each read of it
    /// (Milestone 481, tentative number), so programs that gather entropy from timing (AWS-LC,
    /// also outside FIPS mode, and Go's FIPS mode) see differences that vary. The hvx engine
    /// takes the key as `--clock-jitter on`. Without it no engine changes.
    HYDO_CLOCK_JITTER: Engine, User, "flag: set", "", "hydo-engine, hydo-kvm, hydo-hvm";
    /// The clock that counts the guest's work (`guest.work_clock`, Milestone 454): the
    /// nanoseconds that one of the guest's user-mode conditional branches between two exits adds
    /// to the KVM engine's clock, from the image's `/etc/hydo/work-clock`. hydo sets it for an
    /// image with the key; the KVM engine then counts the branches with a host counter (an Intel
    /// host with one, as the branch tick) and stops before the boot on a host without one.
    /// Without it the clock moves only by its step per exit.
    HYDO_WORK_CLOCK: Engine, User, "number", "", "hydo-engine, hydo-kvm";

    // ------------------------------------------------------------------ HvxEngine
    /// `0` turns the host-call port off (M138; on by default since M140).
    HYDO_HVX_HOSTCALL: HvxEngine, User, "flag: not `0`", "on", "hydo-hvx";
    /// `0` makes a fresh VM for every run. By default a worker keeps its used VM and resets it in
    /// place for the next run (M138; on by default since Milestone 525, tentative number).
    HYDO_HVX_REUSE: HvxEngine, User, "flag: not `0`", "on", "hydo-hvx";
    /// Set and not `0`: give every VM a sparse disk, whose pages take memory when they are
    /// first written (`HVX_DISK_SPARSE`, Milestone 451). A disk above 4 GiB is sparse anyway.
    HYDO_HVX_SPARSE: HvxEngine, Developer, "flag: set and not `0`", "off", "hydo-hvx";
    /// Any value but `0`: every VM's disk reads the image file as the guest touches it, so a VM
    /// costs host memory only for the pages the guest reads or writes (`HVX_SET_DISK_BASE`,
    /// Milestone 527, tentative number). `0`: never. Unset, the image's fingerprint epoch
    /// decides: from the epoch 10, for a disk above 4 GiB. The guest sees the same bytes, so no
    /// fingerprint moves.
    HYDO_HVX_DISK_BASE: HvxEngine, Developer, "flag: `0` off, any other value on", "the image's epoch: on from 10 for a disk above 4 GiB", "hydo-hvx";
    /// Set and not `0`: write `<tag>.work.jsonl` into the run's directory, one record per stop
    /// with the guest's retired conditional branches (the PMU counter), its virtual TSC and the
    /// instruction clock there; `hydo run` sets it for an image with `perf:` (Milestone 237).
    /// Counters are only read: no fingerprint moves.
    HYDO_WORK_RECORD: HvxEngine, User, "flag: set and not `0`", "off", "hydo-hvx, hydo-cli";
    /// Not `0`: after every in-place reset, compare RAM and disk with a fresh VM's.
    HYDO_HVX_CHECK_RESET: HvxEngine, Developer, "flag: set and not `0`", "off", "hydo-hvx";
    /// Not `0`: check that a fresh VM's RAM and disk are zero before a restore.
    HYDO_HVX_CHECK_ZERO: HvxEngine, Developer, "flag: set and not `0`", "off", "hydo-hvx";
    /// `0`: make every fresh VM when it is needed (default: the next one on a helper thread).
    HYDO_HVX_PREPARE: HvxEngine, Developer, "flag: not `0`", "on", "hydo-hvx";
    /// A file that the workers of one pool share (Milestone 516, tentative number): with
    /// `HYDO_HVX_PREPARE` on, a worker makes its next VM ahead only while it holds the lock on
    /// this file, so the pool keeps at most one VM made ahead.
    HYDO_HVX_PREPARE_LOCK: HvxEngine, Developer, "a file path", "unset", "hydo-hvx";
    /// `0`: tear old VMs down in line (default: on a helper thread).
    HYDO_HVX_REAPER: HvxEngine, Developer, "flag: not `0`", "on", "hydo-hvx";
    /// `0` turns off the record of the guest's last exits (`HVX_VM_EXIT_WINDOW`, Milestone 491,
    /// tentative number), from which a phase that ran out of its time gets its account: whether
    /// the guest was busy or no timer interrupt reached it. On when the module has it. It only
    /// records: no fingerprint moves.
    HYDO_HVX_EXIT_WINDOW: HvxEngine, User, "flag: not `0`", "on", "hydo-hvx";
    /// A run's wall-clock budget in seconds (C `atof`; not positive: the default).
    HVX_EXPLORE_WALL_SECS: HvxEngine, Developer, "number (C atof)", "900", "hydo-hvx";
    /// Not `0`: park idle vCPUs (several vCPUs).
    HVX_VCPU_PARK: HvxEngine, Developer, "flag: set and not `0`", "off", "hydo-hvx";
    /// Not `0`: the guest CPU is x86-64-v3 (as `--cpu v3`).
    HVX_CPU_V3: HvxEngine, Developer, "flag: set and not `0`", "off", "hydo-hvx";
    /// Not `0`: the guest's CPUID describes its caches (as `--cpu-cache on`; HVX_VM_CPU_CACHE).
    HVX_CPU_CACHE: HvxEngine, Developer, "flag: set and not `0`", "off", "hydo-hvx";
    /// `0` turns the PMU branch clock off.
    HVX_PMU_CLOCK: HvxEngine, Developer, "flag: not `0`", "on", "hydo-hvx";
    /// `0` turns PAUSE exits off.
    HVX_PAUSE_EXIT: HvxEngine, Developer, "flag: not `0`", "on", "hydo-hvx";
    /// Set: trace the VM with Processor Trace (HVX_VM_PT_TRACE).
    HVX_PT_TRACE_VM: HvxEngine, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// The PAUSE-exit clock step (C strtoull).
    HVX_PAUSE_K: HvxEngine, Developer, "integer (C strtoull)", "the module's", "hydo-hvx";
    /// The vCPU turn-end margin (M85; `--turn-margin` of the explorer and of `hydo run` sets it).
    HVX_TURN_MARGIN: HvxEngine, Developer, "integer (C strtoull)", "the module's", "hydo-hvx, hydo-explore, hydo";
    /// The vCPU turn length in branches (several vCPUs).
    HVX_QUANTUM: HvxEngine, Developer, "integer (C strtoull)", "the schedule's", "hydo-hvx";
    /// Burst turns (M85).
    HVX_BURST: HvxEngine, Developer, "integer (C strtoull)", "off", "hydo-hvx";
    /// Set: apply `HVX_QUANTUM` after the boot only.
    HVX_QUANTUM_AFTER: HvxEngine, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// Extra words on the guest kernel's command line.
    HVX_EXPLORE_CMDLINE_EXTRA: HvxEngine, Developer, "text", "", "hydo-hvx";
    /// Set: keep the disk's volatile write cache out of snapshots (no HVX_GET/SET_UNSYNC).
    HVX_EXPLORE_NO_UNSYNC: HvxEngine, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// The guest RAM in MiB when `--ram-mib` is not given (256-8192).
    HVX_EXPLORE_RAM_MIB: HvxEngine, Developer, "integer", "1024", "hydo-hvx";
    /// The vCPU count when `--vcpus` is not given (`hydo run`, `repro` and `explain` record it
    /// as `--vcpus`, M205).
    HVX_EXPLORE_VCPUS: HvxEngine, Developer, "integer", "1", "hydo-hvx, hydo";

    // ------------------------------------------------------------------ HvxDiagnostics
    /// Not `0`: print the run's phases with their times (also on with `HVX_EXPLORE_DIRTY`).
    HVX_EXPLORE_PHASES: HvxDiagnostics, Developer, "flag: set and not `0`", "off", "hydo-hvx";
    /// Not `0` (with PHASES): count the RAM and disk pages that differ from S1.
    HVX_EXPLORE_DIRTY: HvxDiagnostics, Developer, "flag: set and not `0`", "off", "hydo-hvx";
    /// Set (with PHASES): hash RAM both ways at the workload's end and compare.
    HVX_EXPLORE_ZSKIP: HvxDiagnostics, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// Set: one `RET` line per run call on stderr.
    HVX_EXPLORE_RETLOG: HvxDiagnostics, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// Set: print the fast-turn statistics.
    HVX_FTSTAT: HvxDiagnostics, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// A directory: dump the final state (RAM, disk) there.
    HVX_EXPLORE_DUMP: HvxDiagnostics, Developer, "path", "", "hydo-hvx";
    /// Set (with DUMP): write only the hashes.
    HVX_EXPLORE_DUMP_HASHONLY: HvxDiagnostics, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// A file: write the durable disk after a run there.
    HVX_EXPLORE_DURABLE_OUT: HvxDiagnostics, Developer, "path", "", "hydo-hvx";
    /// Set: keep the boot's console.
    HVX_EXPLORE_BOOTCON: HvxDiagnostics, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// A file: copy the console there.
    HVX_CONSOLE_OUT: HvxDiagnostics, Developer, "path", "", "hydo-hvx";
    /// Set: do not retry a netem drain.
    HVX_DRAIN_NO_RETRY: HvxDiagnostics, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// Set: print per-vCPU statistics.
    HVX_EXPLORE_VCPUSTAT: HvxDiagnostics, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// Coverage: trace this program's text (needs the `pt` build).
    HVX_EXPLORE_PT_ELF: HvxDiagnostics, Developer, "path", "", "hydo-hvx";
    /// Coverage: trace up to two IP ranges instead.
    HVX_EXPLORE_PT_RANGES: HvxDiagnostics, Developer, "text: ranges", "", "hydo-hvx";
    /// Coverage: the external decoder for PT_RANGES traces.
    HVX_EXPLORE_PTMULTI: HvxDiagnostics, Developer, "path", "", "hydo-hvx";
    /// Coverage: the trace buffer in MiB.
    HVX_EXPLORE_PT_MIB: HvxDiagnostics, Developer, "integer", "256", "hydo-hvx";
    /// Set (coverage): keep the raw trace as `<tag>.pt`.
    HVX_EXPLORE_PT_SAVE: HvxDiagnostics, Developer, "flag: set (any value)", "off", "hydo-hvx";
    /// A console marker: fail the first console read that shows it, once (a test of the drain).
    HVX_SIM_DRAIN_DROP: HvxDiagnostics, Developer, "text; empty = unset", "", "hydo-hvx";

    // ------------------------------------------------------------------ Paths
    /// The folder with `hydo/` and `hv/` for the programs `hydo-explore` and `hydo-bench`. An
    /// empty value means the default.
    HYDO_ROOT: Paths, Developer, "path", "the first parent of the program with hydo/ and hv/, else the source tree", "hydo-explore, hydo-bench";
    /// The images, `bzImage` and `initramfs-kafka.cpio.gz` (the `hydo` command sets the
    /// release's `guest/`). An empty value means the default.
    HYDO_BUILD: Paths, User, "path", "~/hydo/build", "hydo-explore, hydo-bench";
    /// The shared-lock wrapper the engine program is started through (the `hydo` command sets
    /// the release's `libexec/hvx-run`). An empty value means the default.
    HYDO_HVX_RUN: Paths, User, "path", "~/bin/hvx-run", "hydo-explore, hydo-bench";

    // ------------------------------------------------------------------ Pool
    /// While this file exists, the explorer starts no new VM (waits, checking every 30 s, at
    /// most 2 hours): a quiet window on a shared machine.
    HYDO_QUIET_FILE: Pool, User, "path", "", "hydo-explore, hydo-bench";
    /// A result cache: a deterministic exploration resumes from the results recorded there.
    HYDO_EXPLORE_CACHE: Pool, User, "path", "", "hydo-explore, hydo-bench";
    /// The seconds a worker waits before it runs a schedule again whose run the host's lack of
    /// memory ended, times the try; after two more tries the schedule counts as not run
    /// (Milestone 420).
    HYDO_HOST_RETRY_S: Pool, User, "integer", "60", "hydo-explore, hydo-bench";
    /// Shrinks from snapshots (Milestone 340): `1` makes shrink candidates continue from
    /// snapshots that earlier runs of their worker took at their step ranges, `0` runs every
    /// one from S1; unset, the engine's default. `hydo explore --shrink-from-snapshots` and
    /// `--shrink-from-s1` decide over it.
    HYDO_SHRINK_SNAPSHOTS: Pool, User, "flag: `0` or `1`", "the engine's", "hydo-explore";
    /// Measurements of shrinks from snapshots (Milestone 340): `<keep>,<per run>`, the snapshots a
    /// worker keeps and the snapshots one run takes at most, instead of the explorer's choice by
    /// the guest's RAM (8 and 4 below 2 GiB, 4 and 2 from 2 GiB on; hvx keeps 2 at most).
    HYDO_SHRINK_SNAPSHOTS_KEEP: Pool, Developer, "text", "", "hydo-explore";
    /// The explorer's tests only (M145): a scripted engine program that answers every schedule as a
    /// pure function of its text, instead of the host controller over a real engine
    /// (`hydo_explore::scripted`). `hydo versions`' tests use it too (M221): it also builds a
    /// stand-in image per version (`<program> build <manifest> <out dir> KEY=VALUE...`).
    HYDO_SCRIPTED_ENGINE: Pool, Developer, "path", "", "hydo-explore, hydo-cli";

    // ------------------------------------------------------------------ Hvm
    /// Which Mac engine runs: `inproc` the Rust engine in this process (one VM per process; the
    /// process needs the hypervisor entitlement); else the program `hydo-hvm`. (`c`, the C hvmx,
    /// was removed with the C engine in M147.)
    HYDO_HVM: Hvm, User, "word: inproc", "the program hydo-hvm", "hydo-engine, hydo-cli";
    /// The Mac engine program (an empty value means the default).
    HYDO_HVM_ENGINE: Hvm, User, "path", "<root>/target/release/hydo-hvm, else <root>/bin/hydo-hvm", "hydo-engine";
    /// The data disk (virtio-blk); hydo-engine sets it for an image with a `-disk.img`.
    HVM_DISK: Hvm, User, "path", "", "hydo-hvm (set by hydo-engine)";
    /// `hydo-hvm hvm` writes the durable disk image here at its end (flushed bytes only).
    HVM_DISK_OUT: Hvm, Developer, "path", "", "hydo-hvm hvm";
    /// `hydo-hvm hvm` writes only the disk's first N bytes to `HVM_DISK_OUT` (hydo-build's helper
    /// VM of an arm64 root on the disk, Milestone 284).
    HVM_DISK_OUT_BYTES: Hvm, Developer, "number", "the whole disk", "hydo-hvm hvm";
    /// Guest RAM in MiB (the engine: 256..8192, default 1024; `hydo-hvm hvm`: default 256);
    /// `--ram-mib` wins.
    HVM_MEM_MB: Hvm, User, "number", "1024 (hydo-hvm hvm: 256)", "hydo-hvm";
    /// Virtual ticks of the 24 MHz counter per VM exit.
    HVM_STEP: Hvm, Developer, "number", "64", "hydo-hvm";
    /// The exit budget of `hydo-hvm hvm`.
    HVM_MAX_EXITS: Hvm, Developer, "number", "200000000", "hydo-hvm hvm";
    /// The engine's exit budget per phase of a run (`hydo guide checks`, "The exit budget").
    HVM_RUN_EXITS: Hvm, Developer, "number", "50000000", "hydo-hvm";
    /// Ticks of the 24 MHz counter that a due timer interrupt waits at exits with interrupts
    /// masked before the engine steps the guest to the unmask (Milestone 459, tentative number).
    /// `off` never steps: Milestone 459's hang again, the test of a used-up exit budget whose
    /// guest gets no timer interrupt (Milestone 484, tentative number). An empty value means
    /// the default.
    HVM_IRQ_STARVED_TICKS: Hvm, Developer, "number, or `off`", "the image's epoch: 96000 (one tick period) from 8 on, 24000000 (one second) before", "hydo-hvm";
    /// Host seconds each phase of a run (the workload, the checks, the recovery) may take; a
    /// phase that takes longer ends the run with `TIMEOUT <phase>`, or with `ERROR host time
    /// <phase>` when a crawling clock made it slow (`--run-limit SECS`, Milestone 462, tentative
    /// number). The default is a backstop for a run that would never end (Milestone 469,
    /// tentative number). 0: no limit.
    HVM_WALL_SECS: Hvm, Developer, "number", "7200", "hydo-hvm";
    /// Set: copy the console to stdout as it is written.
    HVM_ECHO: Hvm, Developer, "flag: set", "", "hydo-hvm";
    /// One line per VM exit into this file (and the interrupted PC at each acknowledge).
    HVM_TRACE: Hvm, Developer, "path", "", "hydo-hvm";
    /// With HVM_TRACE: log the guest u64 at this RAM offset at every exit.
    HVM_TRACE_WATCH: Hvm, Developer, "number", "", "hydo-hvm";
    /// Set: log unknown system-register traps.
    HVM_TRACE_SYSREG: Hvm, Developer, "flag: set", "", "hydo-hvm";
    /// The guest kernel's command line (the engine appends ` quiet loglevel=1`).
    HVM_BOOTARGS: Hvm, Developer, "text", "console=ttyS0 ... random.trust_bootloader=on", "hydo-hvm";
    /// Seconds of exit-free host time after which a spin with no provable loop ends the run.
    HVM_SPIN_SECS: Hvm, Developer, "number", "10", "hydo-hvm";
    /// Milliseconds of exit-free host time before the spin observer looks (a hint only).
    HVM_SPIN_MS: Hvm, Developer, "number", "5", "hydo-hvm";
    /// Host seconds in which the guest computes between VM exits while its clock moves less
    /// than a thousandth as fast, after which the run ends as a SPIN that names the cause
    /// (Milestone 469, tentative number, as `HYDO_KVM_CRAWL_SECS`); the first 30 s of it give one
    /// line in the engine's log. 0: off.
    HVM_CRAWL_SECS: Hvm, Developer, "number", "300", "hydo-hvm";
    /// The Mac engine's system-call clock (Milestone 507, tentative number;
    /// docs/design/exit-free-loops.md): a breakpoint at the guest kernel's vector for exceptions
    /// from user mode counts the system calls, and every `k`-th call of a stretch without a VM
    /// exit is a clock event that moves the guest's clock by `steps` steps, so a thread that
    /// loops through system calls while it waits for another thread (Erlang's auxiliary thread)
    /// gets preempted. `0`: off; `k:steps`; a number: `k` with `steps` = `k`; any other value: on
    /// with 64 and 8. Unset: the image's fingerprint epoch decides (on from 10, with 64 and 8).
    HVM_SYSCALL_CLOCK: Hvm, Developer, "`0` off, `k:steps`, a number, other values on", "the image's epoch", "hydo-hvm";
    /// Set and not `0`: at each result, a `PHASES` line in the Mac engine's log with where the
    /// host time went since the last one: the guest's running before each kind of exit, the
    /// engine's handling of each kind, the system-call clock's stops, the spin observer's looks,
    /// the host's stops, snapshots, restores and fingerprints (Milestone 572, tentative number).
    HYDO_HVM_PHASES: Hvm, Developer, "flag: set and not `0`", "off", "hydo-hvm";
    /// The threads that copy guest RAM into a snapshot's own file and back at a restore, when
    /// snapshots are no RAM bases (`HVM_RAM_SHARE` off, the default on macOS 27 and later); each
    /// thread takes its own run of pages, and the bytes are the same (Milestone 572, tentative
    /// number). `1`: one thread, as before.
    HVM_COPY_THREADS: Hvm, Developer, "number from 1", "half of the cores", "hydo-hvm";
    /// Where the Mac engine's system-call clock stops the guest (Milestone 572, tentative
    /// number): another value than `0` at the guest kernel's call of `el0_svc`, which only system
    /// calls reach; `0` at the kernel's vector for exceptions from user mode, which page faults
    /// reach too. Unset: the image's fingerprint epoch decides (the call from 12). With the loop
    /// clock it is the vector.
    HYDO_HVM_SVC_CALL: Hvm, Developer, "`0` the vector, other values the call", "the image's epoch", "hydo-hvm";
    /// The Mac engine's clock page (Milestone 574, tentative number): the guest kernels of the
    /// epoch 12 read the clock and count their system calls in a page the engine keeps, with the
    /// values of reads that exit. `0`: the engine offers no page, and every read is an exit as
    /// before; another value: it offers one to every kernel that asks. Unset: the image's
    /// fingerprint epoch decides (from 12). Never with the seeded clock reads, the loop clock or
    /// the rewind mode.
    HYDO_HVM_CLOCK_PAGE: Hvm, Developer, "`0` off, other values on", "the image's epoch", "hydo-hvm";
    /// `0`: with the clock page, the console stays on the UART's registers; else the guest's
    /// console strings and typed input go through the page, one exit for each (Milestone 574,
    /// tentative number).
    HYDO_HVM_CONSOLE_STRINGS: Hvm, Developer, "`0` off, other values on", "on with the clock page", "hydo-hvm";
    /// `0`: the Mac engine restores and fingerprints guest RAM page by page, as before. Else it
    /// keeps the list of the pages written since a snapshot was taken or restored (the guest's
    /// first write to a page stops the vCPU once, unseen by the guest), and a restore of that
    /// snapshot rewrites only those pages, a fingerprint hashes only those (Milestone 576,
    /// tentative number). The bytes and every value are the same. Not with RAM bases
    /// (`HVM_RAM_SHARE`) or the function contracts.
    HYDO_HVM_WRITTEN_PAGES: Hvm, Developer, "`0` off, other values on", "on", "hydo-hvm";
    /// Set and not `0`: after each restore and fingerprint from the list of the pages written,
    /// the Mac engine also compares all of guest RAM with the snapshot and hashes every page, and
    /// stops with an error when they differ (Milestone 576, tentative number). A check for tests.
    HYDO_HVM_WRITTEN_CHECK: Hvm, Developer, "flag: set and not `0`", "off", "hydo-hvm";
    /// `0`: no spin observer (the bare watchdog).
    HVM_SPIN_OBSERVE: Hvm, Developer, "flag: not `0`", "on", "hydo-hvm";
    /// The spin observer's log file.
    HVM_SPLOG: Hvm, Developer, "path", "", "hydo-hvm";
    /// `hydo-hvm hvm`: forced preemption points for the whole run (`<hex seed>,<points>,<first>,<last>`).
    HVM_PCT: Hvm, Developer, "text", "", "hydo-hvm hvm";
    /// `hydo-hvm hvm`: tick jitter for the whole run (`<hex seed>,<permille>,<max>[,<lo>,<hi>]`).
    HVM_TJ: Hvm, Developer, "text", "", "hydo-hvm hvm";
    /// Deliver IRQs by emulating the exception entry (`0`: the vCPU's IRQ line).
    HVM_SOFT_IRQ: Hvm, Developer, "number", "1 (hydo-hvm hvm: 0)", "hydo-hvm";
    /// `hydo-hvm hvm`: write `<prefix>.regs` and `<prefix>.ram` at the stop.
    HVM_DUMP: Hvm, Developer, "path", "", "hydo-hvm hvm";
    /// The disk's fault seed (the engine: the flush-aware class at probability 0 when unset).
    HVM_FAULT: Hvm, Developer, "number", "", "hydo-hvm";
    /// The disk's fault classes (`delay,error,drop,reorder,torn,unflushed` or a number).
    HVM_FAULT_CLASSES: Hvm, Developer, "list", "error", "hydo-hvm";
    /// The disk faults' probability in percent.
    HVM_FAULT_PROB: Hvm, Developer, "number", "100", "hydo-hvm";
    /// The longest disk delay in exits.
    HVM_FAULT_MAXDELAY: Hvm, Developer, "number", "8", "hydo-hvm";
    /// Set: attach the virtio-net device.
    HVM_NET: Hvm, Developer, "flag: set", "", "hydo-hvm";
    /// Scripted inbound frames (`[u16 big-endian length][frame]...`).
    HVM_NET_RX: Hvm, Developer, "path", "", "hydo-hvm";
    /// Virtual ticks between two delivered inbound frames.
    HVM_NET_RX_PACE: Hvm, Developer, "number", "4800000", "hydo-hvm";
    /// Captured outbound frames are written here at the end (`hydo-hvm hvm`).
    HVM_NET_TX_OUT: Hvm, Developer, "path", "", "hydo-hvm hvm";
    /// The network fault seed.
    HVM_NET_FAULT: Hvm, Developer, "number", "", "hydo-hvm";
    /// The network fault classes (`drop,corrupt,dup` or a number).
    HVM_NET_FAULT_CLASSES: Hvm, Developer, "list", "drop", "hydo-hvm";
    /// The network faults' probability in percent.
    HVM_NET_FAULT_PROB: Hvm, Developer, "number", "100", "hydo-hvm";
    /// Where the engine makes its snapshot files: the RAM bases, named by their bytes and kept while
    /// an engine holds them (Milestone 335), and with `HVM_RAM_SHARE=0` files it unlinks at once.
    HVM_SNAP_DIR: Hvm, User, "path", "/tmp/hvm-snap", "hydo-hvm";
    /// Set: per-component hashes of a run's end state into `<outdir>/<tag>.diag`.
    HVMX_DIAG: Hvm, Developer, "flag: set", "", "hydo-hvm";
    /// With HVMX_DIAG: raw copies of these 1 MiB chunks of RAM (comma-separated offsets).
    HVMX_DIAG_CHUNKS: Hvm, Developer, "list", "", "hydo-hvm";
    /// Set: read the registers back after every restore and report differences.
    HVMX_CHECK_RESTORE: Hvm, Developer, "flag: set", "", "hydo-hvm";
    /// Set: do not mlock guest RAM.
    HVMX_NO_MLOCK: Hvm, Developer, "flag: set", "", "hydo-hvm";
    /// `0`: each snapshot keeps its own copy of guest RAM, which a restore copies back (before
    /// Milestone 335). Otherwise a snapshot is a RAM base in `HVM_SNAP_DIR` that guest RAM is mapped
    /// from privately (the kernel copies a page at its first write), shared by the engines whose
    /// snapshot has the same bytes, such as the workers of one exploration; guest RAM is not locked.
    /// Unset, it is off on macOS 27 and later, whose kernel panics on that private mapping
    /// (Milestone 395); `1` turns it on there.
    HVM_RAM_SHARE: Hvm, User, "flag: exactly `0` turns it off", "on; off on macOS 27 and later", "hydo-hvm";
    /// `0`: the pages that hold the breakpoints of error paths and functions stay readable while
    /// the guest runs. Otherwise each such page is execute-only, and a read or a write of it puts
    /// its instructions back first (Milestone 394), so that a program that reads its own file
    /// reads its own bytes. Unset, it is off on macOS 27 and later: whether `hv_vm_protect` there
    /// takes part in the kernel's panic of Milestone 395 is not known; `1` turns it on there.
    HVM_BRK_PROTECT: Hvm, User, "flag: exactly `0` turns it off", "on; off on macOS 27 and later", "hydo-hvm";

    // ------------------------------------------------------------------ Kvm
    /// Where the KVM engine runs: `process` as the program `hydo-kvm`; else on a thread of this
    /// process (KVM allows several VMs in one process).
    HYDO_KVM: Kvm, User, "word: process", "in this process", "hydo-engine";
    /// The KVM engine program (an empty value means the default).
    HYDO_KVM_ENGINE: Kvm, Developer, "path", "<root>/target/release/hydo-kvm, else <root>/bin/hydo-kvm", "hydo-engine";
    /// The KVM engine's guest kernel (else the twin of the image's recorded x86_64 kernel,
    /// `bzImage-kvm`, found by sha256 where the image's kernel is looked up).
    HYDO_KVM_KERNEL: Kvm, User, "path", "bzImage-kvm, by sha256", "hydo-engine, hydo-cli";
    /// The KVM device.
    HYDO_KVM_DEV: Kvm, Developer, "path", "/dev/kvm", "hydo-kvm, hydo-cli";
    /// Nanoseconds of the guest's clock per VM exit.
    HYDO_KVM_STEP: Kvm, Developer, "number", "2500", "hydo-kvm";
    /// The engine's exit budget per phase of a run.
    HYDO_KVM_RUN_EXITS: Kvm, Developer, "number", "50000000", "hydo-kvm";
    /// Seconds of host time without a VM exit after which the run ends as a SPIN.
    HYDO_KVM_SPIN_SECS: Kvm, Developer, "number", "10", "hydo-kvm";
    /// Milliseconds of host time without a VM exit before the spin observer looks for a cycle
    /// (a hint only: what it decides does not depend on when it looks).
    HYDO_KVM_SPIN_MS: Kvm, Developer, "number", "5", "hydo-kvm";
    /// One line per VM exit into this file.
    HYDO_KVM_TRACE: Kvm, Developer, "path", "", "hydo-kvm";
    /// Set: copy the console to stdout as it is written (the program).
    HYDO_KVM_ECHO: Kvm, Developer, "flag: set", "", "hydo-kvm";
    /// Set: per-component hashes of a run's end state into `<outdir>/<tag>.diag`.
    HYDO_KVM_DIAG: Kvm, Developer, "flag: set", "", "hydo-kvm";
    /// With HYDO_KVM_DIAG: the first this many MiB of guest RAM are written next to each
    /// fingerprint (`<outdir>/<tag>.<phase>.ram`).
    HYDO_KVM_DIAG_RAM: Kvm, Developer, "number", "0", "hydo-kvm";
    /// Set: log every MSR access and I/O port the engine's model does not know.
    HYDO_KVM_TRACE_UNKNOWN: Kvm, Developer, "flag: set", "", "hydo-kvm";
    /// Log every exit-free stretch at least this many seconds long, with where its host time
    /// went: the guest's free running, the spin observer's looks, the engine thread's CPU time,
    /// page faults and steal, and KVM's counters (Milestone 265).
    HYDO_KVM_GAPS: Kvm, Developer, "number", "off", "hydo-kvm";
    /// Set and not `0`: at the boot's snapshot S1 and at each result, a `PHASES` line in the
    /// engine's log with where the host time went since the last one: the guest's running, the
    /// exits by kind, the spin observer's looks, the host's stops, snapshots, fingerprints, and
    /// KVM's own counters (Milestone 472, tentative number).
    HYDO_KVM_PHASES: Kvm, Developer, "flag: set and not `0`", "", "hydo-kvm";
    /// Host seconds in which the guest computes between VM exits while its clock moves less
    /// than a thousandth as fast, after which the run ends as a SPIN that names the cause
    /// (Milestone 452, tentative number); the first 30 s of it give one line in the engine's
    /// log. 0: off.
    HYDO_KVM_CRAWL_SECS: Kvm, Developer, "number", "300", "hydo-kvm";
    /// Host seconds each phase of a run (the workload, the checks, the recovery) may take; a
    /// phase that takes longer ends the run with `TIMEOUT <phase>`, or with `ERROR host time
    /// <phase>` when short turns or a crawling clock made it slow (`--run-limit SECS`, Milestone
    /// 462, tentative number). The default is a backstop for a run that would never end
    /// (Milestone 469, tentative number). 0: no limit.
    HYDO_KVM_WALL_SECS: Kvm, Developer, "number", "7200", "hydo-kvm";
    /// `0` turns off, and any other value turns on, the spin observer's full-state cycles: it
    /// also proves loops that store to memory and use the vector registers, when the whole
    /// machine state repeats (every store rewrites the bytes that are there), and resolves them
    /// like an exact cycle. Unset: on for images built at fingerprint epoch 2 and later, off for
    /// older images (Milestone 204).
    HYDO_KVM_SPIN_STATE: Kvm, Developer, "flag: exactly `0` turns it off", "on (epoch 2 images)", "hydo-kvm";
    /// The branch tick (Milestone 274): how many branches before its count the engine sets the
    /// counter's overflow; trap-flag steps cover the rest. A run gives the same fingerprint with
    /// any margin above the overflow's skid, which is what changing it checks.
    HYDO_KVM_BRANCH_MARGIN: Kvm, Developer, "number", "256", "hydo-kvm";
    /// Set: the engine computes no fingerprint (`fp=0000000000000000`), which on a large image
    /// is most of the cost of a short conversation (docs/design/agent-environments.md); for
    /// measuring that cost only.
    HYDO_KVM_NO_FP: Kvm, Developer, "flag: set", "", "hydo-kvm";
    /// The system-call clock (Milestone 498, tentative number; docs/design/exit-free-loops.md):
    /// every `k`-th system call of a stretch without a VM exit is a clock event that moves the
    /// guest's clock by `steps` steps, so a thread that loops through system calls while it
    /// waits for another thread (Erlang's auxiliary thread) gets preempted. `0`: off; `k:steps`;
    /// a number: `k` with `steps` = `k`; any other value: on with 64 and 8. Unset: the image's
    /// fingerprint epoch decides (on from 10, with 64 and 8).
    HYDO_KVM_SYSCALL_CLOCK: Kvm, Developer, "`0` off, `k:steps`, a number, other values on", "the image's epoch", "hydo-kvm";
    /// KVM's guest debugging stays on for the whole run, also between the engine's breakpoints
    /// (Milestone 515, tentative number; docs/design/kvm-engine.md, "The guest's debug
    /// registers"), so every access of the guest to a debug register exits to KVM and the
    /// guest's debug registers never share the hardware with the engine's breakpoints. `0`: off,
    /// as before; any other value: on. Unset: the image's fingerprint epoch decides (on from 10).
    HYDO_KVM_GUEST_DEBUG: Kvm, Developer, "flag: `0` off, any other value on", "the image's epoch: on from 10", "hydo-kvm";
    /// The KVM engine's loop clock gives a process that maps more addresses of `loop=` than fit
    /// beside its context-switch breakpoint that register too (Milestone 557, tentative number;
    /// docs/design/exit-free-loops.md, "Room for three loops of one process"). `0`: off, two
    /// addresses at a time, as before; any other value: on. Unset: the image's fingerprint epoch
    /// decides (on from 12).
    HYDO_KVM_LOOP_ROOM: Kvm, Developer, "flag: `0` off, any other value on", "the image's epoch: on from 12", "hydo-kvm";
    /// The KVM engine offers its clock page to a guest kernel that asks for it (Milestone 564,
    /// tentative number; docs/design/kvm-engine.md, "The clock page"): the guest reads the clock
    /// from its memory and counts its system calls there, and the engine counts each read as an
    /// exit. Only the kernels of the epoch 12 ask. `0`: off, every read an exit, as before; any
    /// other value: on. Unset: the image's fingerprint epoch decides (on from 12).
    HYDO_KVM_CLOCK_PAGE: Kvm, Developer, "flag: `0` off, any other value on", "the image's epoch: on from 12", "hydo-kvm";
    /// Where the KVM engine offers its clock page, it offers the console's strings too
    /// (Milestone 569, tentative number; docs/design/kvm-engine.md, "The console's strings"):
    /// the guest's 8250 driver hands each string of the console to the engine through the clock
    /// page, one VM exit for a string instead of one or more for each byte. Only the kernels of
    /// the epoch 12 ask. `0`: off, every byte a write of the 16550's register, as before; any
    /// other value: on. Unset: the image's fingerprint epoch decides (on from 12).
    HYDO_KVM_CONSOLE_STRINGS: Kvm, Developer, "flag: `0` off, any other value on", "the image's epoch: on from 12", "hydo-kvm";
    /// Set and not `0`: a restore of the KVM engine to the base that guest RAM is mapped from gives
    /// back only the pages written since (the page map names them), and every other page stays
    /// mapped (Milestone 576, tentative number). Unset or `0`: a restore maps all of guest RAM from
    /// the snapshot's base again. It is off by default because its measurement found no gain on
    /// KVM and up to 7 % slower explorations of the voting app. The bytes and every value are the
    /// same.
    HYDO_KVM_WRITTEN_PAGES: Kvm, Developer, "flag: set and not `0`", "off", "hydo-kvm";
    /// Words appended to the guest kernel's command line of the KVM engine (Milestone 517,
    /// tentative number), for experiments such as `norandmaps`. Every fingerprint moves with it.
    HYDO_KVM_CMDLINE_EXTRA: Kvm, Developer, "text", "none", "hydo-kvm";
    /// Set and not `0` (Milestone 457, tentative number): the KVM engine's fingerprints are
    /// portable, the same on AMD and on Intel hosts (docs/design/kvm-engine.md, "Fingerprints
    /// across CPU vendors"); `0`: the host's form. Unset, the image's fingerprint epoch decides:
    /// portable from the epoch 9 (Milestone 474, tentative number). `hydo run` and `hydo explore`
    /// record the portable form in the run's engine arguments (`--fp portable`), and `hydo repro`
    /// repeats a run in the form it was recorded in.
    HYDO_KVM_PORTABLE_FP: Kvm, User, "flag: `0` off, any other value on", "the image's epoch: on from 9", "hydo-kvm, hydo-cli, hydo-explore";
    /// `kvm`: the `hydo` command runs x86_64 images on the KVM engine instead of hvx (Linux;
    /// `--backend kvm` does the same for one command).
    HYDO_BACKEND: Kvm, User, "word: hvx | kvm", "hvx", "hydo-cli";

    // ------------------------------------------------------------------ Control
    /// `0`: the host does not run a SPIN of an agent image on hvm or kvm again in the rewind mode
    /// (`hydo-hvm hvm` reads it too: `1` turns the rewind mode on).
    HVM_SPIN_REWIND: Control, User, "flag: exactly `0` turns it off", "on", "hydo-control, hydo-hvm";
    /// `1`: when the Mac or the KVM engine ends a run as a SPIN at a loop of user code and names
    /// its address, the host runs the schedule again with the address in `loop=` (Milestone 514,
    /// tentative number); `0`: it does not. Unset: on for an image of fingerprint epoch 10 or
    /// later. The engines read it too (Milestone 517, tentative number): `search` (since
    /// Milestone 546, tentative number; before, any value but `0` and the epoch) also turns the
    /// loop search on: a SPIN at a loop does not end the run; the engine lets the loop clock
    /// count there and goes on to find the next loop, so one run names every loop. The loops
    /// after the first then depend on the host's timing.
    HYDO_LOOP_CLOCK: Control, User, "flag: `0` off, `1` on, `search` on with the loop search", "the image's epoch", "hydo-control, hydo-kvm, hydo-hvm";
    /// Not `0`: the host controller reads the guest's work counters (`/proc`: disk, network,
    /// CPU, memory per process) after each conversation's verdict and reports them as
    /// `HYDO-COST` lines; `full`: also at the workload's start and end and in a recovery boot
    /// before its checks, which moves the run's timing (an experiment,
    /// docs/design/cost-tracking.md).
    HYDO_COST: Control, Developer, "`0`, `1` or `full`", "off", "hydo-control";
    /// `0`: the host does not read each service's resources and each file system's use from
    /// guest memory at each service's exit and at the verdict (the run's `resources`,
    /// docs/design/resource-account.md). Reading them writes the guest's RAM to a file once per
    /// stop read; no fingerprint depends on it.
    HYDO_RESOURCES: Control, User, "flag: exactly `0` turns it off", "on", "hydo-control";
    /// The leak finder (Milestone 568, tentative number, docs/design/leak-finder.md): the host
    /// reads each service's counts from guest memory after every N commands of the workload and
    /// fails an OK run whose threads, processes, sockets, open files or anonymous memory grew with
    /// the commands after the warm-up. `--leaks[=N]` of `hydo run`, `hydo explore` and `hydo
    /// repro` sets it. A run without a leak keeps its fingerprint.
    HYDO_LEAKS: Control, User, "number N (`on`: 1), or `0`", "off", "hydo-control, hydo-cli";
    /// Microseconds a receive on the channels between an engine in this process and its host
    /// looks for the next value before its thread sleeps; a wake-up in a virtual machine costs
    /// more (Milestone 472, tentative number). `0`: it sleeps at once.
    HYDO_CHAN_SPIN_US: Control, Developer, "number", "200", "hydo-hvx, hydo-engine";
    /// Milestone 467: the host says `QUIET` at a stop where its controller would only
    /// go on at the stops that follow with nothing to report, so the engine (hvx; KVM and the Mac
    /// engine since Milestone 468) goes on there without asking. The run is the same; only the
    /// host's time changes.
    HYDO_QUIET_STOPS: Control, Developer, "flag: exactly `0` turns it off", "on", "hydo-control";

    // ------------------------------------------------------------------ Cli
    /// `linux` or `mac`: run the `hydo` command as the other platform's (the CLI test checks
    /// the other platform's commands that need no engine).
    HYDO_CLI_PLATFORM: Cli, Developer, "word: linux | mac", "this binary's platform", "hydo-cli";
    /// A directory read in place of `/` for the host's kernel-module state (`/proc/modules`,
    /// `/proc/locks`, `/sys/module`, `/dev`, `/etc/udev/rules.d`): the CLI test sets an empty one,
    /// so its recorded answers are those of a host without hvx, KVM or the udev rule.
    HYDO_CLI_HOST_ROOT: Cli, Developer, "path; empty = `/`", "/", "hydo-cli";
    /// A release tree (a folder with `SHA256SUMS`, `bin/` and the guest files) that a `hydo`
    /// built in a source tree uses instead of `~/.hydo/versions/<version>`: for a tree whose
    /// pinned guest files no published release has yet (Milestone 301). `docs/RELEASING.md`,
    /// section 2, builds one. A released or cargo-installed `hydo` ignores it. An empty value
    /// means the default.
    HYDO_RELEASE_DIR: Cli, Developer, "path", "~/.hydo/versions/<version>", "hydo-cli";
    /// The Chrome or Chromium program that `hydo report --video` draws the video's frames with
    /// (Milestone 399). The default looks for Google Chrome and Chromium in their usual places and
    /// on PATH. An empty value means the default.
    HYDO_CHROME: Cli, User, "path", "Google Chrome or Chromium of this machine", "hydo-cli";
    /// The ffmpeg program that `hydo report --video` encodes the frames with (Milestone 399). The
    /// default is `ffmpeg` on PATH. An empty value means the default.
    HYDO_FFMPEG: Cli, User, "path", "ffmpeg on PATH", "hydo-cli";
    /// The release's `hydo-fetch-image`, which the `hydo/fetch-images.sh` that `hydo compose`
    /// writes runs; its default is `hydo-fetch-image` on PATH. When it is set, `hydo onboard`
    /// prints the fetch step as it is, and `--auto` runs the script as it is (Milestone 509,
    /// tentative number). An empty value means the default.
    HYDO_FETCH_IMAGE: Cli, User, "path", "hydo-fetch-image on PATH", "hydo-cli";
    /// Set and not `0`: `hydo run`, and `hydo repro` of a schedule, exit with status 0 whenever
    /// the run finished, whatever its verdict, as before Milestone 506 (`--exit-zero` does the
    /// same for one command). Otherwise the status is the verdict's: 0 OK, 1 VIOLATION, 2 ERROR.
    HYDO_RUN_EXIT_ZERO: Cli, User, "flag: set and not `0`", "", "hydo-cli";
    /// `1`: every command that stops before it could do what was asked exits with status 1, as
    /// hydo 0.14 and older did (Milestone 520). Otherwise such a stop exits with status 2, and
    /// status 1 means only that the command's check failed: the system broke a property, versions
    /// differ, or `hydo explore --fail-on` found a new problem. Other values are the default.
    HYDO_STOP_STATUS: Cli, User, "`1` or `2`; other values = default", "2", "hydo-cli";
    /// The `guest.clock_start` (Unix seconds) that `hydo init` and `hydo compose` write into a
    /// new project. The default is today at 00:00 UTC, so a new project's guest clock does not
    /// start before the software it runs was built; the tests set a fixed value.
    HYDO_INIT_CLOCK_START: Cli, User, "whole number: Unix seconds; empty = default", "today at 00:00 UTC", "hydo-cli, hydo-compose";
    /// The install cache (Milestone 162, docs/design/install-cache.md): `store/` (release
    /// archives and guest kernels by sha256), `versions/<version>/` (releases `hydo setup --get`
    /// installed), `bin/hydo` (the current one). An empty value means the default.
    HYDO_HOME: Cli, User, "path", "~/.hydo", "hydo-cli";
    /// The findings store of `hydo findings record`, `list`, `show` and `history`, and of `hydo
    /// run` and `hydo explore` with `--record-findings` (Milestone 365): a directory in the
    /// format of the history store of `hydo ci record` (`v1/<project>/runs/`, `findings.jsonl`,
    /// `state.json`). `--store` wins. Name it once, for example a checkout of a team's history
    /// branch, so that every run on this machine records into it. An empty value means the
    /// default, the folder `findings` of `HYDO_HOME`.
    HYDO_FINDINGS_STORE: Cli, User, "path", "~/.hydo/findings", "hydo-cli";
    /// Where releases are fetched from: `<value>/v<version>/<file>` (hydo, also `hydo update`,
    /// and since Milestone 332 the onboarding skill's `hydo-skill-<version>.tar.gz` of the same
    /// release for `hydo skill update`). HTTPS only (plain `http://` only to a loopback host). An
    /// empty value means the default.
    HYDO_RELEASE_URL: Cli, User, "URL", "https://github.com/kakoc/hydo/releases/download", "hydo-cli";
    /// Where `hydo update`, `hydo skill update` and `hydo doctor` list the releases to find the
    /// newest hydo release (tags `v<version>`), which also carries the newest onboarding skill:
    /// a GitHub releases API URL answering a JSON list. HTTPS only (plain `http://` only to a
    /// loopback host). An empty value means the default.
    HYDO_RELEASE_API: Cli, User, "URL", "https://api.github.com/repos/kakoc/hydo/releases", "hydo-cli";
    /// Set and not `0`: never use the network (`hydo setup`, the kernel lookup of runs, `hydo skill
    /// update`); what the install cache does not have is refused with its URL (`--offline` does
    /// the same).
    HYDO_OFFLINE: Cli, User, "flag: set and not `0`", "", "hydo-cli";
    /// `0`: `hydo doctor` does not look for a newer hydo release (Milestone 315). Otherwise it
    /// asks the release list at most once a day, with a timeout of 3 s, keeps the answer in
    /// `~/.hydo/update-check.json`, and prints one line with `hydo update` when a newer release
    /// exists. `HYDO_OFFLINE` also turns the look off.
    HYDO_UPDATE_CHECK: Cli, User, "flag: not `0`", "on", "hydo-cli";
    /// Claude Code's own variable: the folder Claude Code reads its settings, skills and
    /// plugins from (Claude Code's default is `~/.claude`). `hydo update` (Milestone 315)
    /// updates the hydo skill and the hydo plugin in this folder, in `~/.claude`, and in every
    /// other `~/.claude*` folder that holds `plugins/` or `settings.json`; it reads nothing else
    /// there.
    CLAUDE_CONFIG_DIR: Cli, User, "path", "~/.claude", "hydo-cli";
    /// A GitHub token (the variable of GitHub's own `gh` command). `hydo update`, `hydo skill
    /// update` and `hydo doctor`'s look for a newer release send it as `Authorization: Bearer`
    /// to `https://api.github.com` only, never to another host or in a redirect, so GitHub's
    /// limit of 60 requests an hour from one address without a login does not apply (Milestone
    /// 322). hydo never prints, logs or writes it. When neither it nor `GITHUB_TOKEN` is set,
    /// hydo asks `gh auth token --hostname github.com` when `gh` is on `PATH`. An empty value
    /// means unset.
    GH_TOKEN: Cli, User, "secret: a GitHub token", "", "hydo-cli";
    /// A GitHub token, used as `GH_TOKEN` when `GH_TOKEN` is not set (GitHub Actions sets it).
    /// An empty value means unset.
    GITHUB_TOKEN: Cli, User, "secret: a GitHub token", "", "hydo-cli";
    /// The origin `http://<loopback host>:<port>` of a fake release list that hydo treats as
    /// GitHub's API for the token of `GH_TOKEN` (Milestone 322): the tests check with it which
    /// requests carry the token. A value that is not plain HTTP to a loopback host is ignored,
    /// so the token cannot go to another machine.
    HYDO_GITHUB_API_STANDIN: Cli, Developer, "URL: http://127.0.0.1:<port>", "", "hydo-cli";
    /// `warn`: a plan whose `hydo_version:` this hydo does not satisfy builds with a warning.
    HYDO_VERSION_CHECK: Build, User, "word: warn", "refuse", "hydo-build (through hydo-manifest)";

    // ------------------------------------------------------------------ Build
    /// The product's `onboard/` directory (MANIFEST.md, ../VERSION).
    HYDO_ONBOARD: Build, Developer, "path", "the release's, else the source tree's", "hydo-build";
    /// The x86_64 busybox (the `hydo` command sets the release's); on arm64, the host busybox
    /// that lists the applets.
    HYDO_BUSYBOX: Build, User, "path; empty = default", "the pinned /nix/store path", "hydo-build";
    /// The arm64 busybox.
    HYDO_BUSYBOX_ARM64: Build, User, "path; empty = default", "the pinned /nix/store path", "hydo-build";
    /// The x86_64 `hvx_seedrng`.
    HYDO_SEEDRNG: Build, User, "path; empty = default", "<build dir>/hvx_seedrng", "hydo-build";
    /// The arm64 `hvx_seedrng` (staged only when set).
    HYDO_SEEDRNG_ARM64: Build, User, "path; empty = unset", "not staged", "hydo-build";
    /// The `mke2fs` that writes the images.
    HYDO_MKE2FS: Build, User, "path; empty = default", "the pinned /nix/store path", "hydo-build";
    /// The `faketime` that runs `mke2fs` (the release's `libexec/faketime` reads it too).
    HYDO_FAKETIME: Build, User, "path; empty = default", "the pinned /nix/store path", "hydo-build, libexec/faketime";
    /// The iproute2 closure for network faults (x86_64).
    HYDO_IPROUTE2: Build, User, "path; empty = default", "the pinned /nix/store path", "hydo-build";
    /// The iptables closure for the freeze (x86_64).
    HYDO_IPTABLES: Build, User, "path; empty = default", "the pinned /nix/store path", "hydo-build";
    /// The guest kernel modules (x86_64).
    HYDO_MODROOT: Build, User, "path; empty = default", "the pinned /nix/store path", "hydo-build";
    /// The x86_64 `hydo_fc` (the freeze helper).
    HYDO_FCBIN: Build, User, "path; empty = default", "<build dir>/hydo_fc", "hydo-build";
    /// The arm64 `hydo_fc`.
    HYDO_FCBIN_ARM64: Build, User, "path; empty = default", "<build dir>/hydo_fc-arm64", "hydo-build";
    /// The x86_64 `hydo-world`.
    HYDO_WORLDBIN: Build, User, "path; empty = default", "<build dir>/hydo-world", "hydo-build";
    /// The arm64 `hydo-world`.
    HYDO_WORLDBIN_ARM64: Build, User, "path; empty = default", "<build dir>/hydo-world-arm64", "hydo-build";
    /// The x86_64 `hydo-world-tls` (hydo-world with the TLS front), staged instead of
    /// `hydo-world` for manifests whose fakes or proxies have `tls:`.
    HYDO_WORLDBIN_TLS: Build, User, "path; empty = default", "<build dir>/hydo-world-tls", "hydo-build";
    /// The arm64 `hydo-world-tls`.
    HYDO_WORLDBIN_TLS_ARM64: Build, User, "path; empty = default", "<build dir>/hydo-world-tls-arm64", "hydo-build";
    /// The x86_64 `hydo-clock` (one service's own wall clock, Milestone 372), staged only for
    /// manifests with a service of `clock: own`.
    HYDO_CLOCKBIN: Build, User, "path; empty = default", "<build dir>/hydo-clock", "hydo-build";
    /// The x86_64 `hydo-clock` built with the feature `words` (Milestone 379), staged instead of
    /// `hydo-clock` for an image of `guest.kernel: containers`, whose KVM kernels have no
    /// `process_vm_readv`.
    HYDO_CLOCKBIN_WORDS: Build, User, "path; empty = default", "<build dir>/hydo-clock-words", "hydo-build";
    /// The x86_64 `hydo-read`.
    HYDO_READ_BIN: Build, User, "path; empty = default", "<build dir>/hydo-read", "hydo-build";
    /// The arm64 `hydo-read`.
    HYDO_READ_BIN_ARM64: Build, User, "path; empty = default", "<build dir>/hydo-read-arm64", "hydo-build";
    /// The x86_64 `hydo-sql` (the ready-made SQL workloads and checks), staged only when a command
    /// calls it.
    HYDO_SQL_BIN: Build, User, "path; empty = default", "<build dir>/hydo-sql", "hydo-build";
    /// The arm64 `hydo-sql`.
    HYDO_SQL_BIN_ARM64: Build, User, "path; empty = default", "<build dir>/hydo-sql-arm64", "hydo-build";
    /// The x86_64 `hydo-drive` (the ready-made client of `hydo onboard --auto`), staged only when a
    /// command calls it.
    HYDO_DRIVE_BIN: Build, User, "path; empty = default", "<build dir>/hydo-drive", "hydo-build";
    /// The arm64 `hydo-drive`.
    HYDO_DRIVE_BIN_ARM64: Build, User, "path; empty = default", "<build dir>/hydo-drive-arm64", "hydo-build";
    /// The x86_64 `hydo-agent` (its sha256 must be the pinned one).
    HYDO_AGENT_BIN: Build, User, "path; empty = default", "<build dir>/hydo-agent", "hydo-build";
    /// The arm64 `hydo-agent`.
    HYDO_AGENT_BIN_ARM64: Build, User, "path; empty = default", "<build dir>/hydo-agent-arm64", "hydo-build";
    /// `1`: stage an agent whose sha256 is not the pinned one (with a warning).
    HYDO_AGENT_UNPINNED: Build, Developer, "flag: exactly `1`", "off", "hydo-build";
    /// A directory holding `nix/store/...` for arm64 store files (the Mac release's `guest/tc`).
    HYDO_ARM64_STORE: Build, User, "path; empty = the host's /nix/store", "", "hydo-build";
    /// The arm64 `tc`; empty: an image without network faults.
    HYDO_TC_ARM64: Build, User, "path (empty is a value)", "the pinned /nix/store path", "hydo-build";
    /// The `debugfs` that sets the image's owners and modes.
    HYDO_DEBUGFS: Build, User, "path; empty = default", "next to mke2fs", "hydo-build";
    /// Set (not empty): keep the build user's file owners in a Linux release build.
    HYDO_KEEP_OWNERS: Build, User, "flag: set and not empty", "off", "hydo-build";
    /// Set (not empty): print the seconds of each step of a build on standard error.
    HYDO_BUILD_TIMES: Build, User, "flag: set and not empty", "off", "hydo-build";
    /// `0`: an x86_64 build keeps no unpacked layers in its folder (`layers/`) for the next build.
    HYDO_LAYER_CACHE: Build, User, "0 or 1", "1", "hydo-build";

    // ------------------------------------------------------------------ Tools
    /// The binary cache `hydo-nix-fetch` reads.
    HYDO_NIX_CACHE: Tools, Developer, "URL", "https://cache.nixos.org", "hydo-nix-fetch";
    /// The default of `hydo-grpc-gen -arch`. An empty value means the default.
    HYDO_GRPC_ARCH: Tools, User, "word: amd64 | arm64 | amd64,arm64", "amd64", "hydo-grpc-gen";
    /// The default of `hydo-grpc-gen -client` (the prebuilt clients).
    HYDO_GRPC_CLIENT: Tools, User, "path", "", "hydo-grpc-gen";
    /// Docker's own variable: the folder of Docker's `config.json`. `hydo compose`, `hydo k8s`
    /// and `hydo-fetch-image` read a private registry's credential from it as Docker does
    /// (Milestone 320): an `auths` entry, or the credential helper that `credHelpers` or
    /// `credsStore` names. They never print or write a secret. An empty value means the default.
    DOCKER_CONFIG: Tools, User, "path", "~/.docker", "hydo-compose, hydo-fetch-image";

    // ------------------------------------------------------------------ Tests
    /// `1`: rewrite a test's recorded answers (goldens) from this run's output.
    HYDO_BLESS: Tests, Test, "flag", "off", "many crates' tests";
    /// `1`: copy the current schema to the released one (only when a release ships).
    HYDO_RELEASE_SCHEMA: Tests, Test, "flag", "off", "hydo-results, hydo-agent-proto tests";
    /// Keep the Compose test's scratch files here.
    HYDO_COMPOSE_KEEP: Tests, Test, "path", "", "hydo-compose tests";
    /// Set and not `0`: keep the tests' scratch folders in the temporary directory, to look at
    /// them after a test (Milestone 271; without it every folder is removed when its test ends,
    /// also when it fails).
    HYDO_KEEP_TMP: Tests, Test, "flag: set and not `0`", "off", "many crates' tests, the SDKs' tests";
    /// Where the KVM ABI probe finds `linux/kvm.h` (the Linux UAPI headers).
    HYDO_KVM_HEADERS: Tests, Test, "path", "/usr/include", "hydo-kvm tests";
    /// Dump the controller tests' transcripts here.
    HYDO_CONTROL_DUMP: Tests, Test, "path", "", "hydo-control tests";
    /// Set: the controller tests' full seed ranges.
    HYDO_CONTROL_FULL: Tests, Test, "flag: set", "off", "hydo-control tests";
    /// Set: the explorer's identity corpus, quick part only.
    HYDO_CORPUS_QUICK: Tests, Test, "flag: set", "off", "hydo-explore tests";
    /// Set: the explorer's identity test in full.
    HYDO_IDENT_FULL: Tests, Test, "flag: set", "off", "hydo-explore tests";
    /// Set: write comments naming the recorder into the corpus goldens.
    HYDO_GOLDEN_FROM: Tests, Test, "flag: set", "off", "hydo-explore tests";
    /// Dump a golden comparison's inputs here.
    HYDO_GOLDEN_DUMP: Tests, Test, "path", "", "hydo-composer, hydo-errors tests";
    /// The saved error-log corpus to compare.
    HYDO_ERRLOG_CORPUS: Tests, Test, "path", "", "hydo-errors tests";
    /// `1`: the scripted engine program (the test binary run as the engine).
    HYDO_FAKE_ENGINE: Tests, Test, "flag", "", "hydo-explore tests";
    /// Another scripted engine program.
    HYDO_FAKE_ENGINE_BIN: Tests, Test, "path", "the test binary", "hydo-explore tests";
    /// Another explorer to run on the scripted engine.
    HYDO_FAKE_EXPLORER: Tests, Test, "command", "hydo-explore", "hydo-explore tests";
    /// `1`: every boot of the scripted engine fails before its snapshot, as on a part of a
    /// sharded exploration that never ran a schedule (M405).
    HYDO_FAKE_NO_BOOT: Tests, Test, "flag", "", "hydo-explore tests";
    /// Not empty: the scripted engine plays the `guard_` scenarios (a reaction's delay whose
    /// cause changes below 20 ms, and storage faults the failure does not need, M368).
    HYDO_FAKE_GUARD: Tests, Test, "flag: not empty", "", "hydo-explore tests";
    /// The scripted engine stops itself (SIGTERM) once, during the run of this tag (Milestone
    /// 449: an engine that a person stops during a run).
    HYDO_FAKE_STOP_AT: Tests, Test, "run tag", "", "hydo-explore tests";
    /// The file that records that the scripted engine stopped itself (`HYDO_FAKE_STOP_AT`), so
    /// that it stops once.
    HYDO_FAKE_STOP_ONCE: Tests, Test, "path", "", "hydo-explore tests";
    /// Not empty: the scripted engine prints history records.
    HYDO_FAKE_HIST: Tests, Test, "flag: not empty", "", "hydo-explore tests";
    /// `1`: the scripted engine answers turn tokens in KVM's unit, VM exits, with the shape of
    /// nats-server's flaky test on 2 vCPUs (M227).
    HYDO_FAKE_KVM_TURNS: Tests, Test, "flag", "", "hydo-explore tests";
    /// The scripted engine: a `restart_` scenario's service does not start again after a kill
    /// (Milestone 339, the shrinks of ERROR runs).
    HYDO_FAKE_RESTART: Tests, Test, "flag: not empty", "", "hydo-explore tests";
    /// `1`: the scripted engine answers the shrinks' runs slowly, so a test can stop the explorer
    /// after its first report (M387).
    HYDO_FAKE_SLOW_SHRINKS: Tests, Test, "flag", "", "hydo-explore tests";
    /// Not empty: the scripted engine prints a steered distance and fails only at distance 0 (M209).
    HYDO_FAKE_STEER: Tests, Test, "flag: not empty", "", "hydo-explore tests";
    /// The history checker's dump directory.
    HYDO_HIST_DUMP: Tests, Test, "path", "", "hydo-history tests";
    /// Set: the history checker's full corpus.
    HYDO_HIST_FULL: Tests, Test, "flag: set", "off", "hydo-history tests";
    /// The deleted C engine's source, to re-record the parser's answers.
    HYDO_HVX_C_SRC: Tests, Test, "path", "", "hydo-hvx tests";
    /// A directory with the deleted C Mac engine's sources, to re-record the layout probe's answers.
    HYDO_HVM_C_SRC: Tests, Test, "path", "", "hydo-hvm tests";
    /// The Python used to re-record the old answers (before M107).
    HYDO_RECORD_PY: Tests, Test, "path", "", "hydo-composer, hydo-errors tests";
    /// Set: re-record the CLI's answers with the old Python CLIs.
    HYDO_RECORD_PYTHON: Tests, Test, "flag: set", "", "hydo-cli tests";
    /// The corpus for re-recording with Python.
    HYDO_RECORD_PY_CORPUS: Tests, Test, "path", "", "hydo-errors tests";
    /// The work directory for re-recording with Python.
    HYDO_RECORD_WORK: Tests, Test, "path", "", "hydo-composer, hydo-errors tests";
    /// Set: print the fakes test's transcripts.
    HYDO_SHOW: Tests, Test, "flag: set", "", "hydo-control tests";
    /// The skills-ref program for the skill check.
    HYDO_SKILLS_REF: Tests, Test, "path", "on PATH", "hydo-agents tests";
    /// The hydo-world program for the cross-check.
    HYDO_WORLD_BIN: Tests, Test, "path", "built", "hydo-world tests";
    /// Set: the Mac lock-step check prints its values instead of comparing them (M145).
    HVM_LOCKSTEP_RECORD: Tests, Test, "flag: set", "", "hydo-engine examples";
    /// The cross-check's first port.
    HYDO_XCHECK_PORT: Tests, Test, "integer", "", "hydo-world tests";
    /// A live etcd for hydo-read's store tests.
    HYDO_TEST_ETCD: Tests, Test, "address", "skipped", "hydo-read tests";
    /// A live Kafka for hydo-read's store tests.
    HYDO_TEST_KAFKA: Tests, Test, "address", "skipped", "hydo-read tests";
    /// A live MySQL for hydo-read's store tests.
    HYDO_TEST_MYSQL: Tests, Test, "address", "skipped", "hydo-read tests";
    /// A live PostgreSQL for hydo-read's store tests.
    HYDO_TEST_POSTGRES: Tests, Test, "address", "skipped", "hydo-read tests";
    /// A live Redis for hydo-read's store tests.
    HYDO_TEST_REDIS: Tests, Test, "address", "skipped", "hydo-read tests";
    /// A port nothing listens on, for hydo-read's store tests.
    HYDO_TEST_DEADPORT: Tests, Test, "address", "skipped", "hydo-read tests";
    /// An unpacked Mac release for the comparison of hydo-build's empty file system with the
    /// helper VM's `mke2fs` (`mac_datafs::`, ignored, Milestone 475), and for the Mac engine's
    /// regressions (`mac_regressions::`, ignored, Milestone 484, tentative number).
    HYDO_TEST_MAC_RELEASE: Tests, Test, "path", "", "hydo-build tests, hydo tests";
    /// A file that every VM of `mac_regressions::` holds with `lockf`, so that other VMs of the
    /// Mac wait (Milestone 484, tentative number).
    HYDO_TEST_MAC_LOCK: Tests, Test, "path", "no lock", "hydo tests";
    /// The sizes in MiB that `mac_datafs::` compares (`64,100-120`).
    HYDO_TEST_MAC_MIBS: Tests, Test, "list", "the test's list, 35 MiB to 6,144 MiB", "hydo-build tests";
    /// The folder for the files of `mac_datafs::` and `mac_regressions::` (its fetched image).
    HYDO_TEST_MAC_WORK: Tests, Test, "path", "the temporary directory", "hydo-build tests, hydo tests";

    // ------------------------------------------------------------------ Guest
    /// The workload's step count (for invariants).
    HYDO_STEPS: Guest, Guest, "integer", "", "set by hydo-control; read by the project's commands";
    /// The acknowledged ids (for invariants and the recovery).
    HYDO_ACKED: Guest, Guest, "list", "", "set by hydo-control; read by commands, hydo-read, hydo-world, hydo-grpc";
    /// The outcomes of the workload's steps.
    HYDO_OUTCOMES: Guest, Guest, "list", "", "set by hydo-control; read by commands, hydo-read, hydo-grpc";
    /// The failed ids.
    HYDO_FAILED: Guest, Guest, "list", "", "set by hydo-control; read by commands, hydo-read";
    /// The service a command is about.
    HYDO_SVC: Guest, Guest, "name", "", "set by hydo-control";
    /// The service whose readiness check runs (`guest.ready_as_user`, Milestone 431): its
    /// `hydo-oci` helper runs the check's commands as the service's user.
    HYDO_PROBE: Guest, Guest, "name", "", "set by hydo-control; read by hydo-oci";
    /// The service's log file.
    HYDO_LOG: Guest, Guest, "path", "", "set by hydo-control";
    /// The SDKs' BUGGIFY file (default the guest's `/tmp/hydo-buggify`). From the fingerprint
    /// epoch 5 an image service's launcher sets it to `/.hydo/tmp/hydo-buggify`, because the
    /// service has a `/tmp` of its own (Milestone 331).
    HYDO_BUGGIFY_FILE: Guest, Guest, "path", "/tmp/hydo-buggify", "set by an image service's launcher; read by the Go, Python and JavaScript SDKs";
    /// Where the shell assertion SDK `hydo_assert.sh` writes its records, or `off`
    /// (Milestone 329).
    HYDO_ASSERT_OUT: Guest, Guest, "path", "/dev/console", "read by hydo_assert.sh";
    /// The first step of a workload range.
    HYDO_FROM: Guest, Guest, "integer", "", "set by hydo-control";
    /// The last step of a workload range.
    HYDO_TO: Guest, Guest, "integer", "", "set by hydo-control";
    /// With `perf:` (Milestone 237): the file a workload call appends its own numbers to, one
    /// `<name> <value> [<unit>]` line each; `hydo run` puts them into `result.json` `perf`.
    HYDO_PERF: Guest, Guest, "path", "", "set by hydo-control with perf:; read by the workload";
    /// With `guest.faults_file: true` (Milestone 415): the file with one line for every fault
    /// made so far in the run and every end of one (kind, target, step, the guest's clocks
    /// before and after), which checks and workload commands read.
    HYDO_FAULTS: Guest, Guest, "path", "", "set by hydo-control with guest.faults_file; read by checks and commands";
    /// With `browser:` (Milestone 253): where the watcher of the Playwright tests writes what the
    /// pages did, and where its checks read it.
    HYDO_WEB_DIR: Guest, Guest, "path", "/tmp/hydo/web", "set by browser:'s service; read by its hook.cjs, reporter.cjs and check.mjs";
    /// With `browser:` (Milestone 253): what the watcher looks for in the pages (JSON: busy and
    /// alert selectors, texts, console, the request prefix, and `screens`, which pages get a
    /// screenshot, since Milestone 254).
    HYDO_WEB_WATCH: Guest, Guest, "JSON", "", "set by browser:'s service; read by its hook.cjs";
    /// With `browser.explore` (Milestone 258): the walker's settings (JSON: the start page, the
    /// actions per step, the setup steps, the controls to avoid, the fakes' routes).
    HYDO_WEB_WALK: Guest, Guest, "JSON", "", "set by browser:'s service; read by its walk.mjs";
    /// With `browser.explore` (Milestone 258): the schedule's `I=` value, the walk.
    HYDO_WALK: Guest, Guest, "text", "", "set by hydo-control; read by browser.explore's workload";
    /// With `browser.explore.film: full` (Milestone 399): the verdict of a failed recovery boot, for
    /// the pass that opens the app's pages after the restart.
    HYDO_VERDICT: Guest, Guest, "text", "", "set by hydo-control; read by browser.explore's show.mjs";
    /// For a membership change (`J=`, Milestone 401): the member that a group's `remove:` or `add:`
    /// command removes or adds.
    HYDO_MEMBER: Guest, Guest, "text", "", "set by hydo-control; read by a group's remove and add commands";
    /// For a membership change (`J=`): that member's address.
    HYDO_MEMBER_ADDR: Guest, Guest, "text", "", "set by hydo-control; read by a group's remove and add commands";
    /// For a membership change (`J=`): the group's name.
    HYDO_GROUP: Guest, Guest, "text", "", "set by hydo-control; read by a group's remove and add commands";
    /// With `browser.explore` (Milestone 258): the schedule's guest part, for repro.spec.ts.
    HYDO_GUEST: Guest, Guest, "text", "", "set by hydo-control; read by browser.explore's workload";
    /// A knob's value.
    HYDO_VALUE: Guest, Guest, "text", "", "set by hydo-control";
    /// A composed command's id.
    HYDO_CMD: Guest, Guest, "id", "", "set by hydo-control (the composer)";
    /// A composed command's entry.
    HYDO_CMD_ID: Guest, Guest, "id", "", "set by hydo-control (the composer)";
    /// A composed command's round.
    HYDO_ROUND: Guest, Guest, "integer", "", "set by hydo-control (the composer)";
    /// A composed command's seed.
    HYDO_SEED: Guest, Guest, "integer", "", "set by hydo-control (the composer); read by hydo-grpc";
    /// A composed check's id.
    HYDO_CHECK: Guest, Guest, "id", "", "set by hydo-control (the composer)";
    /// Milestone 558 (tentative number): the service log whose error lines a command after a
    /// failed verdict prints, so that the runner keeps them with the log.
    HYDO_LOG_ERRORS: Guest, Guest, "path", "", "set by hydo-control (guest.violation_logs)";
    /// The agent's console device (hydo-agent, a guest program with pinned bytes).
    HYDO_AGENT_TTY: Guest, Guest, "path", "", "hydo-agent (guest)";
    /// hydo-world's record log.
    HYDO_WORLD_LOG: Guest, Guest, "path", "", "hydo-world (guest)";
    /// hydo-world's control socket.
    HYDO_WORLD_SOCK: Guest, Guest, "path", "", "hydo-world (guest)";
    /// hydo-grpc: the call records file.
    HYDO_GRPC_CALLS: Guest, Guest, "path", "", "hydo-grpc (guest)";
    /// hydo-grpc: write records to the console.
    HYDO_GRPC_CONSOLE: Guest, Guest, "flag", "", "hydo-grpc (guest)";
    /// hydo-grpc: the console device.
    HYDO_GRPC_CONSOLE_DEV: Guest, Guest, "path", "", "hydo-grpc (guest)";
    /// hydo-grpc: the generated driver's directory.
    HYDO_GRPC_DIR: Guest, Guest, "path", "", "hydo-grpc (guest)";
    /// hydo-grpc: the request stream's seed.
    HYDO_GRPC_SEED: Guest, Guest, "integer", "", "hydo-grpc (guest)";
    /// hydo-grpc: the state file.
    HYDO_GRPC_STATE: Guest, Guest, "path", "", "hydo-grpc (guest)";
    /// hydo-grpc: the server address.
    HYDO_GRPC_TARGET: Guest, Guest, "address", "", "hydo-grpc (guest)";

    // ------------------------------------------------------------------ Image
    /// The image's `tc` (manifest.sh), read back by the controller.
    HYDO_TC: Image, Image, "path", "", "written by hydo-build; read by hydo-control, hydo-engine";
    /// The image's `ip` (manifest.sh).
    HYDO_IP: Image, Image, "path", "", "written by hydo-build; read by hydo-control";
    /// The image's `iptables` (manifest.sh).
    HYDO_IPT: Image, Image, "path", "", "written by hydo-build; read by hydo-control";
    /// The image's history checks (manifest.sh).
    HYDO_CHECKS: Image, Image, "list", "", "written by hydo-build; read by hydo-control";

    // ------------------------------------------------------------------ Passed
    /// The cases file `hydo fuzz` writes for the harness it generates (Milestone 275).
    HYDO_FUZZ_CASES: Passed, Passed, "path", "", "set by hydo fuzz for its generated test harness";
    /// Where the generated harness of `hydo fuzz` appends its answers (Milestone 275).
    HYDO_FUZZ_OUT: Passed, Passed, "path", "", "set by hydo fuzz for its generated test harness";
    /// The folder in which the generated harness of native `hydo fuzz` makes an empty folder for
    /// each call and runs the call there (Milestone 296).
    HYDO_FUZZ_DIRS: Passed, Passed, "path", "", "set by hydo fuzz for its generated test harness";    /// `hydo-bench rebaseline`'s work folder, for its staging script
    /// (`hydo/onboard/rebaseline/stage.sh`, M164).
    HYDO_REBASE_WORK: Passed, Passed, "path", "", "set by hydo-bench rebaseline for hydo/onboard/rebaseline/stage.sh";
    /// The folder of the inputs the staging script makes or fetches once (M164).
    HYDO_REBASE_INPUTS: Passed, Passed, "path", "", "set by hydo-bench rebaseline for hydo/onboard/rebaseline/stage.sh";
    /// The platform being re-baselined: `hvx`, `hvm` or `kvm` (M164).
    HYDO_REBASE_PLATFORM: Passed, Passed, "text", "", "set by hydo-bench rebaseline for hydo/onboard/rebaseline/stage.sh";
    /// The unpacked release whose guest files the staging script's prefix uses (M164).
    HYDO_REBASE_RELEASE: Passed, Passed, "path", "", "set by hydo-bench rebaseline for hydo/onboard/rebaseline/stage.sh";
    /// The version being built, for the `--build` command of `hydo versions` (M221).
    HYDO_VERSION: Passed, Passed, "text", "", "set by hydo versions for its --build command";
    /// The image of a replay, for the scripted engine program of `hydo versions`' tests (M221).
    HYDO_SCRIPTED_IMAGE: Passed, Passed, "path", "", "set by hydo versions for HYDO_SCRIPTED_ENGINE";
    /// The candidate rules of a run (a JSON list of `id` and `cmd`), for the scripted engine
    /// program of `hydo rules check`'s tests (M236).
    HYDO_SCRIPTED_RULES: Passed, Passed, "path", "", "set by hydo rules check for HYDO_SCRIPTED_ENGINE";
}

/// The variables removed in M144 and later.
pub const REMOVED: &[Removed] = &[
    Removed {
        name: "HYDO_SNAP_DIR",
        why: "the snapshot directory of the deleted C engine; hydo-hvx keeps snapshots in memory (M132, M137)",
    },
    Removed {
        name: "HVX_SNAP_DIR",
        why: "passed to the engine program for the deleted C engine; hydo-hvx never read it (the C verify harnesses in hv/hvx read their own)",
    },
    Removed {
        name: "HVX_SNAP_MALLOC",
        why: "passed to the engine program for the deleted C engine; hydo-hvx never read it",
    },
    Removed {
        name: "HYDO_SNAPSHOTS",
        why: "chose between file and memory snapshots of the deleted C engine; it changed only the pool's printed line",
    },
    Removed {
        name: "HYDO_RAM_MIB",
        why: "M145: the guest RAM of the engine check example (engine_check.rs), deleted with the shell images' plain runs",
    },
    Removed {
        name: "HYDO_BENCH_KIND",
        why: "M145: hydo-bench's image kind; it runs the manifest-built agent images only (the stack kind, shell-init images, was deleted)",
    },
    Removed {
        name: "HYDO_M59_SUFFIX",
        why: "M145: the m59 suffix of the deleted stack kind of hydo-bench's images",
    },
    Removed {
        name: "HYDO_CLI",
        why: "told the explorer program it was started by the deleted Python CLIs; `hydo explore` calls the explorer in its own process",
    },
];

/// The variable named `name`.
pub fn find(name: &str) -> Option<&'static Variable> {
    VARIABLES.iter().find(|v| v.name == name)
}

fn doc_line(d: &str) -> String {
    d.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The inventory as Markdown (the text of `INVENTORY.md`).
pub fn inventory_markdown() -> String {
    let mut s = String::new();
    s += "# hydo's environment variables\n\n";
    s += "Generated from `hydo/crates/hydo-config/src/registry.rs` by \
          `hydo_config::registry::inventory_markdown` (M144); `cargo test -p hydo-config` fails \
          when this file differs, and `HYDO_BLESS=1` rewrites it. How to add an option: \
          `hydo/crates/hydo-config/src/lib.rs`.\n\n";
    let count = |k: Kind| VARIABLES.iter().filter(|v| v.kind == k).count();
    s += &format!(
        "{} user-facing and {} developer-only variables are read from hydo's environment, only \
         by `hydo_config::Env::process` at a program's start; {} test switches are read by test \
         code; {} names are the guest interface, {} are variables of an image's manifest.sh and \
         {} are set for programs hydo starts. {} variables were removed (M144, M145). Shell scripts \
         (`hv/`, `hydo/dist/`, build scripts) and the C programs have their own variables, not \
         listed here.\n",
        count(Kind::User),
        count(Kind::Developer),
        count(Kind::Test),
        count(Kind::Guest),
        count(Kind::Image),
        count(Kind::Passed),
        REMOVED.len()
    );
    let groups = [
        (Group::Engine, "Engine (`hydo_config::engine::Engine`)"),
        (
            Group::HvxEngine,
            "The hvx engine (`hydo_config::hvx::Options`)",
        ),
        (
            Group::HvxDiagnostics,
            "The hvx engine's diagnostics (`hydo_config::hvx::Options`)",
        ),
        (Group::Paths, "Paths (`hydo_config::run::Paths`)"),
        (
            Group::Pool,
            "The explorer's pool (`hydo_config::run::Pool`)",
        ),
        (
            Group::Hvm,
            "The Mac engine (`hydo_config::hvm::Engine`, `hydo_config::hvm::Options`)",
        ),
        (
            Group::Kvm,
            "The KVM engine (`hydo_config::kvm::Engine`, `hydo_config::kvm::Options`)",
        ),
        (
            Group::Control,
            "The host controller (`hydo_config::run::Control`)",
        ),
        (Group::Cli, "The `hydo` command (`hydo_config::run::Cli`)"),
        (Group::Build, "Image builds (`hydo_config::build::Build`)"),
        (
            Group::Tools,
            "Helper programs (`hydo_config::tools::Tools`)",
        ),
        (Group::Tests, "Test switches (read by test code only)"),
        (
            Group::Guest,
            "The guest interface (never read from hydo's environment)",
        ),
        (
            Group::Image,
            "Variables of an image's /etc/hydo/manifest.sh (not environment variables)",
        ),
        (Group::Passed, "Set for programs hydo starts"),
    ];
    for (g, title) in groups {
        s += &format!("\n## {title}\n\n");
        s += "| Variable | Kind | Type | Default | Readers | What it does |\n";
        s += "|---|---|---|---|---|---|\n";
        for v in VARIABLES.iter().filter(|v| v.group == g) {
            s += &format!(
                "| `{}` | {} | {} | {} | {} | {} |\n",
                v.name,
                match v.kind {
                    Kind::User => "user",
                    Kind::Developer => "developer",
                    Kind::Test => "test",
                    Kind::Guest => "guest",
                    Kind::Image => "image",
                    Kind::Passed => "passed",
                },
                v.ty.replace('|', "\\|"),
                if v.default.is_empty() {
                    "-".to_string()
                } else {
                    v.default.to_string()
                },
                v.readers,
                doc_line(v.doc).replace('|', "\\|")
            );
        }
    }
    s += "\n## Removed\n\n| Variable | Why |\n|---|---|\n";
    for r in REMOVED {
        s += &format!("| `{}` | {} |\n", r.name, r.why);
    }
    s
}
