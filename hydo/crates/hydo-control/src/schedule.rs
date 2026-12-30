//! `ScheduleController`: today's schedule language and the core project model driven through
//! hydo-agent's commands (docs/design/guest-control.md, step B1).
//!
//! It does what `hydo/onboard/hydo-init.sh` does, in the same order, with the shell's blocking
//! steps turned into commands and the answers awaited: one function per init function, under the
//! same name, written with `crate::flow` so that the code reads like the shell. The background
//! jobs of the shell (`periodic_loop`, `pause_timer`) are threads of the flow; their order against
//! the main sequence depends on guest timing, as it does in the shell.
//!
//! A run is a set of conversations, as the serve protocol is today (S0, S1, `run`, `oracle`):
//! - [`ScheduleController::boot`]: a fresh boot up to S1 (the shell's `provision` command):
//!   the run directory, `lo`, the assertion declarations, snapshot S0, the start clock, the data
//!   disk, the services with their readiness checks, provisioning, `sync`, snapshot S1;
//! - [`ScheduleController::run`]: from S1, the schedule's guest part (the shell's `run`
//!   command): the knobs, the step sequence with its kills, timed kills and pauses, the power cut
//!   or the heal, restart and retry, the disk faults switched off, the final invariants and the
//!   verdict;
//! - [`ScheduleController::recovery`]: the recovery boot from S0 after a power cut (the shell's
//!   `oracle` command): the acknowledged and failed ids, the data disk, the services that
//!   recover, the final invariants;
//! - [`ScheduleController::solo`]: the shell's solo mode (no host interaction there): provision,
//!   every step, the retry, the final invariants.
//!
//! The report lines (assertion declarations and records, `HYDO-SETUP-COMPLETE`, the acknowledged
//! and failed ids, the verdict) are the shell's console lines byte for byte; the notes are its
//! `hydo-ob:` log lines without the uptime it printed. The places where the shell's behaviour is
//! ambiguous, and what the controller does there, are listed in the crate's HANDOFF.md
//! ("Decisions where the shell is ambiguous"); each is also marked `AMBIGUOUS:` below.
//!
//! The features of the init extensions are seams ([`crate::seams`]), marked `SEAM(<name>)` below.
//! The driven ones are child modules in `src/features/` (they use this module's helpers):
//! liveness, clock, buggify and the recovery inputs (M122).

use crate::busybox;
use crate::control::{Controller, Ending, EngineAction, Out, Seen, StopInfo};
use crate::flow::{Facts, Flow, Fx, Memo, Step};
use crate::plan::{Plan, PlanService};
use crate::seams::Unsupported;
use hydo_agent_proto::msg::{
    ClockSet, Command, Event, Mkdir, Mount, MountFlag, Probe, ProbeEnd, Read, Reply, Run, Sig,
    Signal, Spawn, Syncfs, Write,
};
use hydo_schedule::{GuestToken, Pause, Schedule, Target, ThreadSel};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

// The feature controllers of M123 (seams history, error-logs, composer).
pub mod composer;
pub mod errlog;
pub mod history;
mod text;
// The feature controllers of wave 3 (docs/design/guest-control.md step B2), each a module of its
// own, called from its seam below.
#[path = "features/buggify.rs"]
mod buggify;
#[path = "features/clock.rs"]
mod clock;
#[path = "features/liveness.rs"]
mod liveness;
#[path = "features/recovery.rs"]
mod recovery;
pub use recovery::RecoveryInputs;
mod fakes;
mod freeze;
mod netfault;
mod netns;
// restart policies (M134)
mod restart;
// reactions, the schedule token A= (M139)
#[path = "features/react.rs"]
mod react;
// Milestone 263: a reboot that the guest asks for (guest.reboot)
#[path = "features/reboot.rs"]
pub mod reboot;
// the storage faults of one service, G= and L= (docs/design/storage-faults.md)
mod storage;
// Milestone 313: G=...:bad|rot, the sectors under a file (docs/design/block-faults.md)
mod sectors;
// Milestone 195: targets beyond one service (lists, group selectors, the primary's probe)
mod targets;
// work counters of a run, HYDO_COST (an experiment, docs/design/cost-tracking.md)
mod cost;
// perf: in the manifest (Milestone 237): the workload measured per step
pub mod perf;
// Milestone 254: the screenshots of `browser:` copied out of the guest after the verdict
pub mod screens;
// Milestone 298: each service's stored state (`services[].compare`) after the verdict, for
// `hydo compare-versions`
pub mod dump;
// Milestone 226: a timed pause of threads of the workload (P=workload/<name>[#<k>]@...)
mod threads;
// Milestone 238: upgrades, U=<target>@<at>[/<gap>][+<back>]:<version>
pub mod upgrade;
// Milestone 401: graceful stops (K=...:term, term-<svc>) and changes of a cluster's members (J=)
mod members;
mod term;
// Milestone 415: the faults of the run, for its checks (guest.faults_file)
mod faultlog;
// Milestone 528 (tentative number): the run folder's files that a power cut carries
pub mod carry;

/// What the host knows about the guest at a snapshot, carried into the conversations that resume
/// from it (the design: host state at a snapshot is the schedule, the seeds and the events so far).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestState {
    /// Services running at the snapshot: handle -> the id of the spawn that started the process.
    pub running: BTreeMap<String, u64>,
    /// Services started at least once in this boot (their log files exist).
    pub started: BTreeSet<String>,
    /// What the init exported after its start-up environment (HYDO_SVC and HYDO_LOG of the last
    /// service it started).
    pub env: BTreeMap<String, String>,
}

/// Which conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conversation {
    Boot,
    Run,
    Recovery {
        acked: Vec<String>,
        failed: Vec<String>,
    },
    Solo,
    /// Milestone 263: the boot after a reboot the guest asked for, which goes on with the run.
    Reboot(crate::control::RebootInputs),
}

impl Conversation {
    pub fn name(&self) -> &'static str {
        match self {
            Conversation::Boot => "boot",
            Conversation::Run => "run",
            Conversation::Recovery { .. } => "recovery",
            Conversation::Solo => "solo",
            Conversation::Reboot(_) => "reboot",
        }
    }
}

/// The pause token, resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PauseCfg {
    Steps {
        target: Target,
        at: i64,
        up: i64,
    },
    Timer {
        target: Target,
        at: i64,
        off: u64,
        dur: u64,
        /// Threads of the workload (Milestone 226); None: the target's processes.
        thread: Option<ThreadSel>,
    },
}

/// The schedule's guest part, as explore_run reads it (the last token of a letter wins, as the
/// shell's `case` assignments do; knobs are applied in token order).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RunCfg {
    guest_text: String,
    /// The tokens explore_run's token loop hands to set_knob (every letter its `case` does not
    /// assign itself), typed, in token order.
    knobs: Vec<GuestToken>,
    /// K=: (target, at, up, graceful); a target is a service, a list or a group selector
    /// (M195); a graceful stop is `K=...:term` (Milestone 401).
    k: Option<(Target, i64, i64, bool)>,
    /// J= (Milestone 401): (target, at, the step of the add or None).
    j: Option<(Target, i64, Option<i64>)>,
    c: Option<i64>,
    p: Option<PauseCfg>,
    x: Option<(Target, i64, u64)>,
    /// T=: (at, delta seconds).
    t: Option<(i64, i64)>,
    /// T=<at>:@<point>: the point the clock is set to (then `t`'s delta is 0); None for a step
    /// by a fixed amount.
    tto: Option<hydo_schedule::ClockPoint>,
    /// T=<svc>@<at>:<change> (Milestone 372): the changes of single services' own clocks, in
    /// token order (each applies; they do not replace each other or the guest's T=).
    ts: Vec<(String, i64, hydo_schedule::ServiceClockChange)>,
    /// N= and O= (NET-FAULTS reads their typed fields).
    n: Option<netfault::NetTok>,
    o: Option<netfault::NetTok>,
    /// A= (M139): the reactions, in token order.
    a: Vec<hydo_schedule::React>,
    /// G=: (target, at, down, what) (docs/design/storage-faults.md; a list or a group's selector
    /// since Milestone 245).
    z: Option<(Target, i64, Option<i64>, hydo_schedule::Corruption)>,
    /// L=: (svc, at, up, strict) (strict: Milestone 245).
    l: Option<(String, i64, i64, bool)>,
    /// `N=<svc>@<at>~<off>:<dur>` (Milestone 393): a timed cut of one service's link, as
    /// (svc, at, off ms, dur ms).
    lc: Option<(String, i64, u64, u64)>,
    /// U= (Milestone 238): the upgrades, in token order (schedule/upgrade.rs).
    u: Vec<hydo_schedule::Upgrade>,
    /// I= (Milestone 258): the walk of `browser.explore`, as its value's text.
    walk: Option<String>,
    /// The walk records (`rec`): a recording replay, which repeats the actions of the plan's
    /// `walk_script` (Milestone 270).
    walk_rec: bool,
    /// The host token `cf=`: the engine may turn the workload's end into a power cut.
    cf: bool,
    /// The schedule has no fault: no disk fault, no `cf=`, and only knobs and `Q=` in its guest
    /// part (timing tokens are no faults). A service that stops in such a run stopped on its own
    /// (open item 86).
    no_faults: bool,
    /// Milestone 313: `hang=<k>` without a release, the request of the data disk that never
    /// completes. A workload that times out in such a run ends it with `VIOLATION [disk.hang]`.
    hang: Option<u64>,
}

#[derive(Debug)]
struct Ctx {
    plan: Plan,
    conv: Conversation,
    run: RunCfg,
    mount_flags: Vec<MountFlag>,
    mount_data: Option<String>,
    /// What the recovery conversation was given besides the ids.
    carried: recovery::Carried,
    /// Milestone 263: the reboots of the run before this conversation's boot.
    reboots: u32,
}

#[derive(Clone, Debug)]
struct Svc {
    spawn: u64,
    killed: bool,
    /// Milestone 305: how many kills of this service by kill-now relays the console had shown
    /// when this process started; one more means that a relay killed it.
    kn: usize,
    /// Milestone 526 (tentative number): the environment of its commands when the controller
    /// started it ([`launch_svc`]), for a readiness check of the same process later
    /// ([`defer_failed`]); None for a process of the boot's snapshot.
    env: Option<Vec<String>>,
}

/// The host state the threads share (the shell's files in $H and its variables).
#[derive(Clone, Debug)]
struct Host {
    ctx: Arc<Ctx>,
    services: BTreeMap<String, Svc>,
    started: BTreeSet<String>,
    env: BTreeMap<String, String>,
    /// $H/violated: the key of the first invariant that failed.
    violated: Option<String>,
    /// $H/error: the last "could not be evaluated" verdict.
    error: Option<String>,
    /// Milestone 407: the ERROR of a fault aimed at a group's primary while the group had none
    /// ([`targets::primary`]). The run goes on without the fault, and this is its verdict when the
    /// checks hold.
    no_primary: Option<String>,
    /// $H/asserted.<inv>.<ok>
    asserted: BTreeSet<(String, bool)>,
    /// $H/inv.<inv>.out: the output of the invariant's latest evaluation.
    last_out: BTreeMap<String, String>,
    /// The periodic checkers' threads.
    periodic: Vec<u64>,
    snaps: BTreeMap<String, GuestState>,
    // SEAM(Composer), SEAM(ErrorLogs), SEAM(History): their files in $H
    compose: composer::State,
    errlog: errlog::State,
    hist: history::State,
    /// The liveness extension's files.
    live: liveness::Live,
    /// What a power cut hands to the recovery conversation.
    cut: Option<RecoveryInputs>,
    /// The fake outside world's state (SEAM(Fakes): schedule/fakes.rs).
    pf: fakes::Pf,
    /// The shell's marker files of the feature controllers ($H/fc.decl, ...).
    marks: BTreeSet<String>,
    /// FREEZE: the id of the armed `freeze` command (the shell's $fc_pid: the helper runs).
    fc_armed: Option<u64>,
    /// The services a `start_svc` is starting now: one start of a service at a time (a restart
    /// policy's supervisor against the main sequence, M134).
    starting: BTreeSet<String>,
    /// The restart policies' supervisors (schedule/restart.rs).
    restart: restart::State,
    /// The reactions (M139, features/react.rs).
    react: react::State,
    /// `after: commands` (Milestone 225): the `eventually` commands' results, by invariant
    /// index, when they ran before the eventually checks that count from them.
    early: BTreeMap<usize, (u32, String)>,
    /// Milestone 238: the version each switched service runs now (a service not in it runs its
    /// own `version:`), and the version it ran before its last upgrade (for a rollback).
    versions: BTreeMap<String, String>,
    prev: BTreeMap<String, String>,
    /// Milestone 328: what runs now (a final check, an eventually check's monitor, the
    /// workload's steps), by key, for the verdict of a run that the engine ends by itself.
    doing: BTreeMap<String, Doing>,
    /// Milestone 340: the workload's step ranges and the composition's rounds started so far
    /// ([`Controller::ranges_started`]). Only counted: nothing the controller sends reads it.
    pub(crate) ranges: u64,
    /// Milestone 415: the lines of `$HYDO_FAULTS` so far (schedule/faultlog.rs; empty without
    /// `guest.faults_file`), which a power cut carries into the recovery boot.
    faults: Vec<String>,
    /// Milestone 518 (tentative number): the services inside a timed fault window now: paused
    /// by `P=<svc>@<at>~<off>:<dur>` ([`Gone::TimedPause`]) or with their links cut by
    /// `N=<svc>@<at>~<off>:<dur>` ([`Gone::TimedCut`]), set and cleared by the timers. Only the
    /// readiness check of a restart reads it ([`blockers`]).
    timed: BTreeMap<String, Gone>,
    /// Milestone 526 (tentative number): the restarts whose readiness checks wait now, as
    /// (service, step, what they wait for), so that a power cut that ends the boot first can say
    /// that they were not judged ([`note_unjudged_at_cut`]).
    waits: Vec<(String, i64, String)>,
    /// Milestone 526: the services that the heal's restart pass left down (`restart_may_fail`):
    /// a process that runs but never got ready counts as down for a restart that needs it.
    not_back: BTreeSet<String>,
    /// Milestone 529 (tentative number): the fault windows that the main sequence holds itself,
    /// as it published them after their last change ([`publish`]): the services that a
    /// `P=<svc>@<at>+<n>` keeps paused, and the network faults. None before the steps and in a
    /// boot without them. A restart policy's restart and a restart's readiness check read them
    /// ([`gone_in`], [`slow_in`]); nothing is sent to the guest for them.
    win: Option<(Vec<String>, netfault::Net)>,
    /// Milestone 529: the services whose restart's readiness check failed while a delay fault
    /// was in force on a path they need, with the words that the verdict adds
    /// ([`restart_failed`]).
    slowed: BTreeMap<String, String>,
}

/// The failed tries after which an eventually check that the exit budget cut short counts as
/// failing ([`budget_verdict`]).
const KEPT_FAILING: u32 = 3;

/// Something the controller waits for now (Milestone 328, [`budget_verdict`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Doing {
    /// In words: "the check `x`", "the workload's steps 0 to 29".
    what: String,
    /// An eventually check's monitor: the check's id, its anchor and its deadline in seconds.
    live: Option<(String, String, i64)>,
    /// The monitor's tries that failed so far.
    tries: u32,
    /// The last failed try: its status, its output and the hundredths of a second since the
    /// anchor when it ended.
    last: Option<(u32, String, i64)>,
}

/// Milestone 328: the verdict of a run whose engine ended it with `verdict` because the phase
/// used up its exit budget, from what was running then; None when nothing the controller knows
/// of was running, or for any other verdict. An eventually check whose tries all failed until
/// then gives its violation, as its deadline would have: a user's check started one client per
/// accepted query at every try while the queries stayed stuck, and the run ended `ERROR check:
/// exit budget exhausted`, which named neither the check nor the stuck queries (open item 112).
/// Anything else keeps the engine's words and names what ran. A check that failed fewer than
/// [`KEPT_FAILING`] tries is only named: it had little time to hold.
///
/// Milestone 484 (tentative number): the services whose readiness check had not passed yet
/// (`starting`) are named too: a user's boot ended `ERROR boot: exit budget exhausted`, which
/// named no service. A phase in which no timer interrupt reached the guest
/// ([`hydo_engine::budget::STUCK_WORDS`], likely a hydo bug) keeps its error: an eventually
/// check that failed meanwhile is not the system's violation.
///
/// Milestone 491 (tentative number): the hvx engine's `TIMEOUT <phase>` with the words of its
/// class ([`hydo_engine::budget::BUSY_WORDS`], [`hydo_engine::budget::STUCK_WORDS`]), which its
/// module's record of the guest's last exits gives, names the same: what ran and the services
/// not ready yet. Its limit is host time, and an eventually check that failed meanwhile is only
/// named, as hvx's `TIMEOUT` always was.
fn budget_verdict(
    verdict: &str,
    doing: &BTreeMap<String, Doing>,
    starting: &BTreeSet<String>,
) -> Option<String> {
    let host_time = verdict.starts_with("TIMEOUT ")
        && (verdict.contains(hydo_engine::budget::BUSY_WORDS)
            || verdict.contains(hydo_engine::budget::STUCK_WORDS));
    if !verdict.contains("exit budget exhausted") && !host_time {
        return None;
    }
    let stuck = verdict.contains(hydo_engine::budget::STUCK_WORDS);
    let failing = doing
        .values()
        .filter(|_| !stuck && !host_time)
        .find(|d| d.live.is_some() && d.tries >= KEPT_FAILING && d.last.is_some());
    if let Some(d) = failing {
        let (id, after, within) = d.live.clone().unwrap_or_default();
        let (rc, out, el) = d.last.clone().unwrap_or_default();
        return Some(format!(
            "HYDO-ORACLE: VIOLATION [{id}] not satisfied {}s after {after}, deadline {within}s: \
             the engine's exit budget for the phase ran out after {} failed tries of the check \
             (last check rc={rc}: {})",
            liveness::cs(el),
            d.tries,
            inv_detail(&out)
        ));
    }
    if doing.is_empty() && starting.is_empty() {
        return None;
    }
    let what: Vec<String> = doing
        .values()
        .map(|d| match d.tries {
            0 => d.what.clone(),
            1 => format!("{} (1 try had failed)", d.what),
            n => format!("{} ({n} tries had failed)", d.what),
        })
        .collect();
    let ran = (!what.is_empty()).then(|| format!(" while {} ran", what.join(" and ")));
    let svcs: Vec<String> = starting.iter().map(|s| format!("`{s}`")).collect();
    let not_ready = match svcs.len() {
        0 => String::new(),
        1 => format!(" while the service {} was not ready yet", svcs[0]),
        _ => format!(
            " while the services {} were not ready yet",
            svcs.join(" and ")
        ),
    };
    Some(format!(
        "{verdict}{}{} (the engine's limit of {} for one phase of a run; hydo guide checks, \
         \"The exit budget\")",
        ran.unwrap_or_default(),
        if ran_and(&what, &svcs) {
            not_ready.replacen(" while", " and", 1)
        } else {
            not_ready
        },
        if host_time { "host time" } else { "VM exits" }
    ))
}

/// Whether [`budget_verdict`] names both what ran and the services not ready yet.
fn ran_and(what: &[String], svcs: &[String]) -> bool {
    !what.is_empty() && !svcs.is_empty()
}

/// One thread of the controller.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Main,
    /// periodic_loop for the invariant with this index, with the init's exports when
    /// start_periodic forked it (the shell's subshell keeps them; a later start_svc or export
    /// does not reach it).
    Every(usize, BTreeMap<String, String>),
    /// P=...~: the services it pauses (one, or several since M195).
    PauseTimer {
        svcs: Vec<String>,
        /// the step it was armed before (Milestone 415: for `$HYDO_FAULTS`)
        at: i64,
        off: u64,
        dur: u64,
    },
    /// P=workload/<thread>@...~ (Milestone 226): the threads of the workload it pauses.
    ThreadPauseTimer {
        sel: ThreadSel,
        off: u64,
        dur: u64,
    },
    /// `N=<svc>@<at>~<off>:<dur>` (Milestone 393): the timed cut of one service's link.
    LinkCutTimer {
        svc: String,
        at: i64,
        off: u64,
        dur: u64,
    },
    /// The stack's kill_timer (X=), see `explore_run`.
    KillTimer {
        svcs: Vec<String>,
        at: i64,
        off: u64,
    },
    /// SEAM(Composer): the composer's daemon and one thread per launched command.
    Compose(composer::Job),
    /// live_monitor for an eventually invariant.
    Live(liveness::Monitor),
    /// FREEZE: hydo_fc's console lines, from the armed freeze's events.
    FreezeWatch {
        id: u64,
        /// the freeze's duration in ms, as hydo_fc's atol reads it
        dur: i64,
    },
    /// The supervisor of a service with a restart policy (M134).
    Restart(String),
    /// A reaction (A=, M139): the index of its token.
    React(usize),
    /// An upgrade's grace period after SIGTERM (U=, Milestone 238): the service and the spawn
    /// of the process it stopped.
    UpgradeGrace {
        svc: String,
        spawn: u64,
    },
    /// A graceful stop's grace period after SIGTERM (`K=...:term`, `term-<svc>`, Milestone 401).
    TermGrace {
        svc: String,
        spawn: u64,
    },
    /// Milestone 392: the switches of `U=<target>@<at>~<off>` due before step `step`, each
    /// (offset in ms, service, version or None for a rollback), made while the step runs.
    UpgradeTimer {
        step: i64,
        switches: Vec<(u64, String, Option<String>)>,
    },
    /// Milestone 261: the power cut of a `cf=` schedule, at the first stop after its disk lost
    /// power (`disk_cut`); every other thread is cancelled then.
    DiskCut,
}

fn label(p: &Part) -> String {
    match p {
        Part::Main => "main".into(),
        Part::Every(i, _) => format!("every:i{i}"),
        Part::PauseTimer { .. } | Part::ThreadPauseTimer { .. } => "pause-timer".into(),
        Part::KillTimer { .. } => "kill-timer".into(),
        Part::LinkCutTimer { .. } => "link-cut-timer".into(),
        Part::Compose(j) => composer::label(j),
        Part::Live(m) => liveness::label(m),
        Part::FreezeWatch { .. } => "freeze".into(),
        Part::Restart(s) => restart::label(s),
        Part::React(i) => format!("react:a{i}"),
        Part::UpgradeGrace { svc, .. } => upgrade::label(svc),
        Part::TermGrace { svc, .. } => term::label(svc),
        Part::UpgradeTimer { .. } => "upgrade-timer".into(),
        Part::DiskCut => "cut".into(),
    }
}

type F<'a> = Fx<'a, Host, Part>;

/// The controller.
#[derive(Clone, Debug)]
pub struct ScheduleController {
    flow: Flow<Host, Part>,
    facts: Facts,
    conv: Conversation,
    waiting_hello: bool,
    started: bool,
    /// A fresh boot (no runner sync to wait for).
    fresh: bool,
    /// The guest's assertion records are facts (a run with reactions, M139).
    watch: bool,
    /// Milestone 261: the stop at which a `cf=` schedule's disk lost power ([`Seen::DiskDark`]).
    dark_stop: Option<u64>,
    /// The guest's reboot requests are facts (guest.reboot, Milestone 263).
    reboot_watch: bool,
}

/// Milestone 261: how many stops after a `cf=` schedule's disk lost power the power cut's reads
/// may take. A whole run of the device examples takes about 32,000 stops; the cut's reads take a
/// few hundred. More means that the agent itself waits on the dark disk (its own mount of an
/// `L=` or read of a `G=` was under way at the flush), so nothing in the guest can answer.
pub const DARK_STOPS: u64 = 200_000;

/// Milestone 261: the verdict when the agent itself waits on a disk that lost power at `cf=`.
pub const DARK_AGENT_VERDICT: &str = "HYDO-ORACLE: ERROR the disk lost power at its flush of cf= \
    while the agent itself waited on it (an L= or G= under way), so the ids for the recovery boot \
    cannot be read";

/// What the guest kernel prints when it cannot unpack its initramfs (init/initramfs.c).
pub const INITRAMFS_FAILED: &str = "Initramfs unpacking failed:";

/// Milestone 328: the verdict of a boot whose kernel could not unpack the image's initramfs, from
/// the console line that says so, or None for any other line. On the Mac engine an image's root
/// is its initramfs, unpacked into guest RAM. A user's image with 10 services unpacked to
/// 1,885 MiB in a 4,096 MiB guest; the kernel left files out (`write error`), and the run ended
/// later as `ERROR service network setup failed`, which named the wrong cause.
pub fn initramfs_verdict(line: &str, fit: Option<&crate::plan::RootFit>) -> Option<String> {
    let at = line.find(INITRAMFS_FAILED)?;
    let said = line[at..].trim();
    if !said.contains("write error") {
        return Some(format!(
            "HYDO-ORACLE: ERROR the guest kernel could not unpack the image's root ({said}); \
             build the image again"
        ));
    }
    // the engines keep 255 bytes of the verdict an END gives
    let sizes = match fit {
        Some(f) => format!(
            ": about {} MiB unpacked beside {} MiB compressed, and guest.ram_mib is {}",
            f.unpacked_mib, f.compressed_mib, f.ram_mib
        ),
        None => String::new(),
    };
    Some(format!(
        "HYDO-ORACLE: ERROR the root does not fit in guest RAM ({said}){sizes}. Raise \
         guest.ram_mib or shrink the roots (root.share_images)"
    ))
}

/// The fault assertions explore_run declares, in its order (type, id, message).
pub const FAULT_DECLS: [(&str, &str, &str); 6] = [
    (
        "reachable",
        "fault.paused",
        "a service was paused (SIGSTOP)",
    ),
    (
        "sometimes",
        "fault.pause_mid_request",
        "a pause began while a client request was in flight",
    ),
    (
        "reachable",
        "fault.clock_back",
        "the realtime clock was stepped backwards",
    ),
    (
        "reachable",
        "fault.clock_fwd",
        "the realtime clock was stepped forwards",
    ),
    (
        "reachable",
        "fault.oneway_req",
        "a one-way network fault hit the req direction",
    ),
    (
        "reachable",
        "fault.oneway_resp",
        "a one-way network fault hit the resp direction",
    ),
];

/// The declaration of the timed kill's assertion (only for a schedule with X=).
pub const KILL_TIMER_DECL: (&str, &str, &str) = (
    "reachable",
    "fault.killed_timer",
    "a service was killed by a timer while the workload ran",
);

impl ScheduleController {
    fn new(
        plan: Plan,
        conv: Conversation,
        run: RunCfg,
        at: Option<&GuestState>,
    ) -> Result<ScheduleController, Unsupported> {
        let (mount_flags, mount_data) = mount_opts(&plan.data_opts)?;
        let fresh = at.is_none();
        let watch = !run.a.is_empty();
        let reboot_watch = plan.reboot;
        let at = at.cloned().unwrap_or_default();
        let ctx = Arc::new(Ctx {
            plan,
            conv: conv.clone(),
            run,
            mount_flags,
            mount_data,
            carried: recovery::Carried::default(),
            reboots: 0,
        });
        let host = Host {
            ctx,
            services: at
                .running
                .iter()
                .map(|(h, id)| {
                    (
                        h.clone(),
                        Svc {
                            spawn: *id,
                            killed: false,
                            kn: 0,
                            env: None,
                        },
                    )
                })
                .collect(),
            started: at.started,
            env: at.env,
            violated: None,
            error: None,
            no_primary: None,
            asserted: BTreeSet::new(),
            last_out: BTreeMap::new(),
            periodic: Vec::new(),
            snaps: BTreeMap::new(),
            compose: Default::default(),
            errlog: Default::default(),
            hist: Default::default(),
            live: liveness::Live::default(),
            cut: None,
            pf: fakes::Pf::default(),
            marks: BTreeSet::new(),
            fc_armed: None,
            starting: BTreeSet::new(),
            restart: Default::default(),
            react: Default::default(),
            early: BTreeMap::new(),
            versions: BTreeMap::new(),
            prev: BTreeMap::new(),
            doing: BTreeMap::new(),
            ranges: 0,
            faults: Vec::new(),
            timed: BTreeMap::new(),
            waits: Vec::new(),
            not_back: BTreeSet::new(),
            win: None,
            slowed: BTreeMap::new(),
        };
        Ok(ScheduleController {
            flow: Flow::new(host, Part::Main),
            facts: Facts::default(),
            conv,
            waiting_hello: fresh,
            started: false,
            fresh,
            watch,
            dark_stop: None,
            reboot_watch,
        })
    }

    /// Milestone 263: the boot after a reboot the guest asked for, from the snapshot S0 whose
    /// guest state is `s0`, given what the reboot carried; it goes on with the schedule's run.
    pub fn rebooted(
        plan: Plan,
        schedule: &Schedule,
        inputs: &crate::control::RebootInputs,
        s0: &GuestState,
    ) -> Result<ScheduleController, Unsupported> {
        let cfg = run_cfg(&plan, schedule)?;
        let mut c = Self::new(plan, Conversation::Reboot(inputs.clone()), cfg, Some(s0))?;
        Arc::get_mut(&mut c.flow.shared.ctx)
            .expect("a new controller")
            .reboots = inputs.n;
        Ok(c)
    }

    /// Milestone 263: a recovery boot again, after a reboot that the guest asked for in a
    /// recovery boot (its inputs: the recovery's own ids and outcomes, the clock at the shutdown).
    pub fn recovery_rebooted(
        plan: Plan,
        inputs: &crate::control::RebootInputs,
        s0: &GuestState,
    ) -> Result<ScheduleController, Unsupported> {
        let mut c = Self::recovery_from(
            plan,
            &RecoveryInputs {
                acked: inputs.rec_acked.clone(),
                failed: inputs.rec_failed.clone(),
                clock: inputs.clock,
                outcomes: inputs.rec_outcomes.clone(),
                ..RecoveryInputs::default()
            },
            s0,
        )?;
        Arc::get_mut(&mut c.flow.shared.ctx)
            .expect("a new controller")
            .reboots = inputs.n;
        Ok(c)
    }

    /// A fresh boot up to S1 (it waits for the agent's hello).
    pub fn boot(plan: Plan) -> Result<ScheduleController, Unsupported> {
        Self::new(plan, Conversation::Boot, RunCfg::default(), None)
    }

    /// The shell's solo mode on a fresh boot.
    pub fn solo(plan: Plan) -> Result<ScheduleController, Unsupported> {
        Self::new(plan, Conversation::Solo, RunCfg::default(), None)
    }

    /// The schedule's guest part, from the snapshot S1 whose guest state is `s1`. Host tokens
    /// are the engine's and are not read here.
    pub fn run(
        plan: Plan,
        schedule: &Schedule,
        s1: &GuestState,
    ) -> Result<ScheduleController, Unsupported> {
        crate::names::check(&plan, schedule).map_err(Unsupported::other)?;
        Self::run_unchecked(plan, schedule, s1)
    }

    /// [`ScheduleController::run`] without the check of what the schedule names
    /// ([`crate::names`]): a token for a service, link, fake or knob the image lacks is ignored
    /// with a log line, as before that check. Only the identity corpora use it, so that their
    /// recorded transcripts keep covering those paths; every product path refuses such a
    /// schedule.
    #[doc(hidden)]
    pub fn run_unchecked(
        plan: Plan,
        schedule: &Schedule,
        s1: &GuestState,
    ) -> Result<ScheduleController, Unsupported> {
        let cfg = run_cfg(&plan, schedule)?;
        Self::new(plan, Conversation::Run, cfg, Some(s1))
    }

    /// The recovery boot after a power cut, from the snapshot S0 whose guest state is `s0`,
    /// given only the ids (nothing carried: with guest.clock_after_cut the clock starts from
    /// guest.clock_start, as for a missing `clock=` token).
    pub fn recovery(
        plan: Plan,
        acked: Vec<String>,
        failed: Vec<String>,
        s0: &GuestState,
    ) -> Result<ScheduleController, Unsupported> {
        Self::recovery_from(
            plan,
            &RecoveryInputs {
                acked,
                failed,
                ..RecoveryInputs::default()
            },
            s0,
        )
    }

    /// The recovery boot after a power cut, given what the run handed over
    /// ([`ScheduleController::recovery_inputs`]), from the snapshot S0 whose guest state is `s0`.
    pub fn recovery_from(
        plan: Plan,
        inputs: &RecoveryInputs,
        s0: &GuestState,
    ) -> Result<ScheduleController, Unsupported> {
        let mut c = Self::new(
            plan,
            Conversation::Recovery {
                acked: inputs.acked.clone(),
                failed: inputs.failed.clone(),
            },
            RunCfg::default(),
            Some(s0),
        )?;
        // SEAM(RecoveryInputs): the values carried across the cut
        Arc::get_mut(&mut c.flow.shared.ctx)
            .expect("a new controller")
            .carried = recovery::Carried {
            clock: inputs.clock,
            outcomes: inputs.outcomes.clone(),
            faults: inputs.faults.clone(),
            cut: inputs.cut.clone(),
            files: inputs.files.clone(),
        };
        // Milestone 238: the services a switch moved start on the version they ran at the cut
        c.flow.shared.versions = inputs.versions.iter().cloned().collect();
        Ok(c.with_world(&inputs.world))
    }

    /// After a run that ended with a power cut: what the recovery conversation is given.
    pub fn recovery_inputs(&self) -> Option<&RecoveryInputs> {
        self.flow.shared.cut.as_ref()
    }

    /// The fake outside world the first boot carried across the power cut
    /// ([`Ending::PowerCut`]'s `world`), for a recovery conversation of a plan with `fakes:` or
    /// `proxies:` (it starts the world from them). Without it the recovery's world starts from
    /// the records among the acknowledged and failed ids only, as the shell's would from an
    /// oracle line without them.
    pub fn with_world(mut self, world: &[String]) -> ScheduleController {
        self.flow.shared.pf.carried = world.to_vec();
        self
    }

    pub fn conversation(&self) -> &Conversation {
        &self.conv
    }

    /// The guest state at each snapshot this conversation took (S0, S1).
    pub fn snapshots(&self) -> &BTreeMap<String, GuestState> {
        &self.flow.shared.snaps
    }

    /// Whether the conversation has ended.
    pub fn ended(&self) -> bool {
        self.flow.ended()
    }
}

/// The letter of a single-fault token (K=, P=, X=, G=, L=, and since M195 C=) the schedule has
/// more than once (M141). A second one used to replace the first without a word: a schedule
/// meant to kill three nodes of a cluster killed one. (Several N= and O= are merged or refused
/// by [`targets::merge_net`]; a second T= still replaces the first, as the identity corpus
/// records.)
fn repeated_fault(s: &Schedule) -> Option<char> {
    let mut seen = Vec::new();
    for t in &s.guest {
        if matches!(
            t,
            GuestToken::Kill { .. }
                | GuestToken::Member { .. }
                | GuestToken::Pause(_)
                | GuestToken::TimedKill { .. }
                | GuestToken::Corrupt { .. }
                | GuestToken::PowerLoss { .. }
                | GuestToken::Cut(_)
        ) {
            if seen.contains(&t.letter()) {
                return Some(t.letter());
            }
            seen.push(t.letter());
        }
    }
    None
}

/// Reads the guest part of a schedule for `plan`, refusing the tokens that are seams.
/// Whether a schedule injects no fault (RunCfg::no_faults).
fn no_faults(s: &Schedule) -> bool {
    use hydo_schedule::{Disk, HostToken};
    let disk_ok = !matches!(
        s.host_token("disk"),
        Some(HostToken::Disk(Disk::IoErr(_) | Disk::Lying(_)))
    );
    disk_ok
        && s.host_token("cf").is_none()
        // Milestone 313: a block fault is a fault (a service that stops after the disk failed
        // a request it waited on is not a stop "in a run without faults")
        && s.block_faults().is_empty()
        && s.guest.iter().all(|t| {
            matches!(
                t,
                GuestToken::Knob { .. } | GuestToken::Concurrency { .. } | GuestToken::Walk(_)
            )
        })
}

fn run_cfg(plan: &Plan, s: &Schedule) -> Result<RunCfg, Unsupported> {
    let mut c = RunCfg {
        guest_text: s.guest_text(),
        cf: matches!(s.host_token("cf"), Some(hydo_schedule::HostToken::Cf(_))),
        no_faults: no_faults(s),
        hang: match s.host_token("hang") {
            Some(hydo_schedule::HostToken::Hang { k, ms: None }) => Some(*k),
            _ => None,
        },
        ..RunCfg::default()
    };
    // (a token naming what the image does not have is refused before, by ScheduleController::run
    // with names.rs; here it is ignored with a log line, for the identity corpora)
    let _ = plan;
    if let Some(l) = repeated_fault(s) {
        let how = match l {
            'C' => "a run has one power cut".to_string(),
            'K' | 'P' | 'X' | 'G' | 'J' => format!(
                "several services at once: a list ({l}=a,b@...), a group's selector \
                 ({l}=<group>.majority@...), or reactions"
            ),
            _ => "one service per token".to_string(),
        };
        return Err(Unsupported::other(format!(
            "{l}= appears more than once in the schedule; one {l}= token per schedule ({how})"
        )));
    }
    let (mut ns, mut os) = (Vec::new(), Vec::new());
    for t in &s.guest {
        match t {
            GuestToken::Kill {
                target,
                at,
                down,
                term,
            } => {
                c.k = Some((target.clone(), *at as i64, (*at + *down) as i64, *term));
            }
            GuestToken::Member { target, at, back } => {
                c.j = Some((target.clone(), *at as i64, back.map(|b| (*at + b) as i64)));
            }
            GuestToken::Pause(Pause::Steps { target, at, steps }) => {
                c.p = Some(PauseCfg::Steps {
                    target: target.clone(),
                    at: *at as i64,
                    up: (*at + *steps) as i64,
                });
            }
            GuestToken::Pause(Pause::Timer {
                target,
                at,
                off_ms,
                dur_ms,
                thread,
            }) => {
                c.p = Some(PauseCfg::Timer {
                    target: target.clone(),
                    at: *at as i64,
                    off: *off_ms,
                    dur: *dur_ms,
                    thread: thread.clone(),
                });
            }
            GuestToken::Cut(at) => c.c = Some(*at as i64),
            GuestToken::LinkCut {
                svc,
                at,
                off_ms,
                dur_ms,
            } => c.lc = Some((svc.clone(), *at as i64, *off_ms, *dur_ms)),
            GuestToken::TimedKill { target, at, off_ms } => {
                c.x = Some((target.clone(), *at as i64, *off_ms));
            }
            // SEAM(NetFaults): netfault.rs
            GuestToken::Net {
                target,
                from,
                to,
                netem,
            } => ns.push(netfault::NetTok {
                target: target.clone(),
                more: Vec::new(),
                from: *from,
                to: *to,
                dir: None,
                netem: netem.clone(),
            }),
            GuestToken::OneWay {
                target,
                from,
                to,
                dir,
                netem,
            } => os.push(netfault::NetTok {
                target: target.clone(),
                more: Vec::new(),
                from: *from,
                to: *to,
                dir: Some(*dir),
                netem: netem.clone(),
            }),
            // SEAM(Freeze): freeze.rs reads F= as a knob below; with network: bridge the
            // trigger binds its queue in the frozen service's namespace (the freeze command's
            // netns, M131), so no F= is refused any more.
            // SEAM(Clock): T=, driven by features/clock.rs
            GuestToken::Clock { at, delta } => {
                c.t = Some((*at as i64, *delta));
                c.tto = None;
            }
            GuestToken::ClockTo { at, to } => {
                c.t = Some((*at as i64, 0));
                c.tto = Some(*to);
            }
            GuestToken::ServiceClock { svc, at, change } => {
                c.ts.push((svc.clone(), *at as i64, *change));
            }
            // M139: reactions (features/react.rs)
            GuestToken::React(r) => c.a.push(r.clone()),
            // the storage faults of one service (schedule/storage.rs)
            GuestToken::Corrupt {
                target,
                at,
                down,
                how,
            } => {
                c.z = Some((
                    target.clone(),
                    *at as i64,
                    down.map(|d| (*at + d) as i64),
                    how.clone(),
                ))
            }
            GuestToken::PowerLoss {
                svc,
                at,
                down,
                strict,
            } => c.l = Some((svc.clone(), *at as i64, (*at + *down) as i64, *strict)),
            // Milestone 238: upgrades (schedule/upgrade.rs); several U= are allowed
            GuestToken::Upgrade(u) => c.u.push(u.clone()),
            // Milestone 258: the walk; the last I= wins, as for every letter
            GuestToken::Walk(w) => {
                c.walk = Some(w.to_string());
                c.walk_rec = w.rec;
            }
            // Every other letter is a knob to the shell (`?=*) set_knob`): B= (set_knob's BUGGIFY
            // branch with `buggify: true`, else an unknown knob), and H=, W=, Q= (core plans have
            // no fakes or composer; Q= is the stack's) are knobs the manifest does not have, so
            // they are ignored. F= is a knob too: with `faults: [freeze]` set_knob reads it
            // (hydo-init-freeze.sh), else ignored.
            _ => c.knobs.push(t.clone()),
        }
    }
    // M195: several N= (or O=) are one fault when they share the window and the netem arguments
    c.n = targets::merge_net('N', ns)?;
    c.o = targets::merge_net('O', os)?;
    Ok(c)
}

/// busybox mount's `-o`: flags (set or cleared in order) and the file system's own options.
fn mount_opts(opts: &str) -> Result<(Vec<MountFlag>, Option<String>), Unsupported> {
    let mut flags: Vec<MountFlag> = Vec::new();
    let mut data: Vec<&str> = Vec::new();
    let set = |flags: &mut Vec<MountFlag>, f: MountFlag, on: bool| {
        flags.retain(|x| *x != f);
        if on {
            flags.push(f);
        }
    };
    for o in opts.split(',').filter(|o| !o.is_empty()) {
        match o {
            "ro" => set(&mut flags, MountFlag::Ro, true),
            "rw" => set(&mut flags, MountFlag::Ro, false),
            "nosuid" => set(&mut flags, MountFlag::Nosuid, true),
            "suid" => set(&mut flags, MountFlag::Nosuid, false),
            "nodev" => set(&mut flags, MountFlag::Nodev, true),
            "dev" => set(&mut flags, MountFlag::Nodev, false),
            "noexec" => set(&mut flags, MountFlag::Noexec, true),
            "exec" => set(&mut flags, MountFlag::Noexec, false),
            "noatime" => set(&mut flags, MountFlag::Noatime, true),
            "atime" => set(&mut flags, MountFlag::Noatime, false),
            "relatime" => set(&mut flags, MountFlag::Relatime, true),
            "norelatime" => set(&mut flags, MountFlag::Relatime, false),
            "sync" => set(&mut flags, MountFlag::Sync, true),
            "async" => set(&mut flags, MountFlag::Sync, false),
            "remount" => set(&mut flags, MountFlag::Remount, true),
            "bind" => set(&mut flags, MountFlag::Bind, true),
            "defaults" => {}
            "dirsync" | "mand" | "nomand" | "diratime" | "nodiratime" | "strictatime"
            | "nostrictatime" | "lazytime" | "nolazytime" | "silent" | "loud" | "move"
            | "rbind" | "shared" | "slave" | "private" | "unbindable" | "rshared" | "rslave"
            | "rprivate" | "runbindable" | "loop" => {
                return Err(Unsupported::other(format!(
                "data.mount: the option {o} has no agent mount flag (hydo-agent-proto MountFlag)"
            )))
            }
            other => data.push(other),
        }
    }
    let data = (!data.is_empty()).then(|| data.join(","));
    Ok((flags, data))
}

// ------------------------------------------------------------------ Controller

impl Controller for ScheduleController {
    fn name(&self) -> &str {
        "schedule"
    }

    fn engine_ended(&self, verdict: &str) -> Option<String> {
        budget_verdict(verdict, &self.flow.shared.doing, &self.flow.shared.starting)
    }

    fn ranges_started(&self) -> u64 {
        self.flow.shared.ranges
    }

    fn ops_ended(&self) -> u64 {
        self.flow.shared.compose.ops_ended()
    }

    fn service_logs(&self) -> Vec<(String, String)> {
        let plan = &self.flow.shared.ctx.plan;
        plan.services
            .iter()
            .map(|s| (plan.layout.log_of(&s.name), s.name.clone()))
            .collect()
    }

    /// Milestone 467: [`Controller::step`] at a stop that brings nothing returns at once while
    /// the controller waits for the agent's hello or after it started, unless a `cf=`
    /// schedule's disk went dark (then it counts the stops since).
    fn quiet(&self) -> bool {
        !self.flow.ended() && self.dark_stop.is_none() && (self.waiting_hello || self.started)
    }

    fn step(&mut self, stop: &StopInfo, seen: &[Seen], out: &mut Out) {
        if self.flow.ended() {
            return;
        }
        if self
            .dark_stop
            .is_some_and(|n| stop.n.saturating_sub(n) >= DARK_STOPS)
        {
            out.report("main", DARK_AGENT_VERDICT.to_string());
            out.end(Ending::Verdict(DARK_AGENT_VERDICT.to_string()));
            self.flow.end_now();
            return;
        }
        let mut new = false;
        for s in seen {
            match s {
                // Milestone 328: a root that the kernel could not unpack ends the boot at once,
                // with the cause (files are missing, so what fails later names another one)
                Seen::Console(line) if line.contains(INITRAMFS_FAILED) => {
                    let fit = self.flow.shared.ctx.plan.root_fit;
                    if let Some(v) = initramfs_verdict(line, fit.as_ref()) {
                        out.report("main", v.clone());
                        out.end(Ending::Verdict(v));
                        self.flow.end_now();
                        return;
                    }
                }
                Seen::Hello(_) => {
                    if self.waiting_hello {
                        self.waiting_hello = false;
                        new = true;
                    }
                }
                Seen::Reply { id, body } => {
                    self.facts.replies.insert(*id, Ok(body.clone()));
                    new = true;
                }
                Seen::Refused { id, error } => {
                    self.facts.replies.insert(*id, Err(error.clone()));
                    new = true;
                }
                Seen::Event(Event::Exit(e)) => {
                    self.facts.exits.insert(e.id, e.clone());
                    new = true;
                }
                Seen::Event(Event::Done(d)) => {
                    self.facts.dones.insert(d.id, d.clone());
                    new = true;
                }
                Seen::Event(Event::Probe(p)) => {
                    self.facts.probes.insert(p.id, p.clone());
                    new = true;
                }
                // line, froze, resumed, dropped, warn: used by the seams (tail, freeze)
                Seen::Event(e) => {
                    self.facts.events.push(e.clone());
                    new = true;
                }
                // M139: a run with reactions keeps the guest's assertion records; Milestone
                // 263: a plan with guest.reboot keeps the guest's reboot requests
                Seen::Console(line) if self.watch || self.reboot_watch => {
                    if self.watch {
                        if let Some(r) = react::record_of(line) {
                            self.facts.asserts.push(r);
                            new = true;
                        }
                        // Milestone 305: a kill-now reaction's relay
                        if let Some(r) = line.strip_prefix(react::KILLNOW_PREFIX) {
                            self.facts.killnow.push(r.to_string());
                            new = true;
                        }
                    }
                    if self.reboot_watch {
                        if let Some(r) = reboot::request_of(line) {
                            self.facts.reboots.push(r);
                            new = true;
                        }
                    }
                }
                Seen::UnknownEvent(_) | Seen::Console(_) => {}
                // Milestone 261: a cf= schedule's disk lost power. Before, the run went on to
                // the workload's end, where the engine cut the power; but every process that
                // touched the dark disk (the workload's client, a check, the agent's own mount
                // of an L= or read of a G=) waited forever, and such a run ended at the
                // engine's wall limit (TIMEOUT workload). The power cut is now, whatever the
                // threads wait for.
                Seen::DiskDark => {
                    let ctx = self.flow.shared.ctx.clone();
                    if matches!(ctx.conv, Conversation::Run) && ctx.run.cf {
                        self.flow.preempt(Part::DiskCut);
                        self.dark_stop = Some(stop.n);
                        new = true;
                    }
                }
                Seen::Broken(why) => {
                    let line = format!("HYDO-ORACLE: ERROR agent protocol: {why}");
                    out.report("main", line.clone());
                    out.end(Ending::Verdict(line));
                    self.flow.end_now();
                    return;
                }
            }
        }
        if self.waiting_hello || (self.started && !new) {
            return;
        }
        if !self.started && !self.fresh && out.next_id() > 1 {
            // a resumed conversation began with the runner's sync (the id before ours)
            self.flow.expect_answer(out.next_id() - 1);
        }
        self.started = true;
        self.flow.pump(&self.facts, out, label_of, body);
    }
}

fn label_of(p: &Part) -> String {
    label(p)
}

/// One thread's function.
fn body(fx: &mut F<'_>, part: &Part) -> Step<()> {
    let ctx = fx.shared.ctx.clone();
    match part {
        Part::Main => match &ctx.conv {
            Conversation::Boot => main_boot(fx, &ctx),
            Conversation::Run => explore_run(fx, &ctx),
            Conversation::Recovery { acked, failed } => main_recovery(fx, &ctx, acked, failed),
            Conversation::Reboot(r) => main_reboot(fx, &ctx, r),
            Conversation::Solo => main_solo(fx, &ctx),
        },
        Part::Every(i, exports) => periodic_loop(fx, &ctx, *i, exports),
        Part::PauseTimer { svcs, at, off, dur } => pause_timer(fx, &ctx, svcs, *at, *off, *dur),
        Part::ThreadPauseTimer { sel, off, dur } => {
            threads::pause_threads(fx, &ctx, sel, *off, *dur)
        }
        Part::KillTimer { svcs, at, off } => kill_timer(fx, &ctx, svcs, *at, *off),
        Part::LinkCutTimer { svc, at, off, dur } => {
            storage::link_cut_timer(fx, &ctx, svc, *at, *off, *dur)
        }
        Part::Compose(j) => composer::job(fx, &ctx, j),
        Part::Live(m) => liveness::live_monitor(fx, &ctx, m),
        Part::FreezeWatch { id, dur } => freeze::watch(fx, *id, *dur),
        Part::Restart(s) => restart::watch(fx, &ctx, s),
        Part::React(i) => react::watch(fx, &ctx, *i),
        Part::UpgradeGrace { svc, spawn } => upgrade::grace(fx, &ctx, svc, *spawn),
        Part::TermGrace { svc, spawn } => term::grace(fx, &ctx, svc, *spawn),
        Part::UpgradeTimer { step, switches } => upgrade::timer(fx, &ctx, *step, switches),
        Part::DiskCut => disk_cut(fx, &ctx),
    }
}

// ------------------------------------------------------------------ commands

fn bb(ctx: &Ctx) -> String {
    ctx.plan.layout.busybox.clone()
}

/// `$BB sh -c "<text>"`.
fn sh(ctx: &Ctx, text: String) -> Vec<String> {
    vec![bb(ctx), "sh".into(), "-c".into(), text]
}

/// RUN(cmd): `$BB sh -c ". /etc/hydo/prelude.sh; <cmd>"`.
fn run_argv(ctx: &Ctx, cmd: &str) -> Vec<String> {
    sh(ctx, format!(". {}; {cmd}", ctx.plan.layout.prelude))
}

/// The workload's call: `$BB timeout <T> $BB sh -c ". prelude; <cmd>"`.
fn timeout_argv(ctx: &Ctx, cmd: &str) -> Vec<String> {
    let mut a = vec![
        bb(ctx),
        "timeout".into(),
        ctx.plan.workload_timeout.to_string(),
    ];
    a.extend(run_argv(ctx, cmd));
    a
}

/// The init's environment (AMBIGUOUS: the kernel also passes unknown command-line words such as
/// hydo_phase=serve to init; they are not reproduced): what the kernel gives init, what the init
/// exports, what it exported later (HYDO_SVC, HYDO_LOG), and the command's own variables. Sorted.
fn env(fx: &F<'_>, ctx: &Ctx, extra: &[(&str, String)]) -> Vec<String> {
    env_with(ctx, &fx.shared.env, extra)
}

/// [`env`] with the init's later exports as `exports` (a background job's: those of its fork).
fn env_with(
    ctx: &Ctx,
    exports: &BTreeMap<String, String>,
    extra: &[(&str, String)],
) -> Vec<String> {
    let l = &ctx.plan.layout;
    let mut m: BTreeMap<String, String> = BTreeMap::new();
    m.insert("HOME".into(), "/".into());
    m.insert("TERM".into(), "linux".into());
    m.insert("HYDO_STEPS".into(), ctx.plan.steps.to_string());
    m.insert("HYDO_ACKED".into(), l.acked());
    m.insert("HYDO_OUTCOMES".into(), l.outcomes());
    m.insert("HYDO_FAILED".into(), l.failed());
    // Milestone 348: `guest.path` gives a program that a command starts the guest's programs by
    // name (open item 170); the manifest's `env:` and the init's exports may set it otherwise
    if ctx.plan.path == Some(true) {
        m.insert("PATH".into(), hydo_image::COMMAND_PATH.into());
    }
    // Milestone 415: `guest.faults_file` gives every command the run's faults so far
    if faultlog::on(ctx) {
        m.insert("HYDO_FAULTS".into(), faultlog::file(ctx));
    }
    for (k, v) in exports {
        m.insert(k.clone(), v.clone());
    }
    for (k, v) in extra {
        m.insert(k.to_string(), v.clone());
    }
    m.into_iter().map(|(k, v)| format!("{k}={v}")).collect()
}

fn run_cmd(argv: Vec<String>, env: Vec<String>, capture: Option<u32>) -> Command {
    Command::Run(Run {
        argv,
        env: Some(env),
        cwd: None,
        uid: None,
        gid: None,
        netns: None,
        kill_after_ms: None,
        capture,
    })
}

fn spawn_cmd(h: &str, argv: Vec<String>, env: Vec<String>, out: &str, append: bool) -> Command {
    Command::Spawn(Spawn {
        h: h.into(),
        argv,
        env: Some(env),
        cwd: None,
        uid: None,
        gid: None,
        netns: None,
        stdout: Some(out.into()),
        stderr: Some(out.into()),
        append: append.then_some(true),
        kill_after_ms: None,
    })
}

fn signal_cmd(h: &str, sig: Sig) -> Command {
    Command::Signal(Signal {
        h: h.into(),
        sig,
        tree: true,
        wait_stopped: None,
    })
}

fn write_cmd(path: &str, data: &str, append: bool) -> Command {
    Command::Write(Write {
        path: path.into(),
        data: data.into(),
        append: append.then_some(true),
        mode: None,
    })
}

/// The longest file chunk read or written by one command (the agent's limit for `read`, and a
/// host line must stay under 4,000 bytes with its JSON around it).
pub const CHUNK: usize = 3000;

/// Send a command whose answer the shell ignores; the agent carries out commands in order, so the
/// next command still comes after it.
fn post(fx: &mut F<'_>, cmd: Command) -> Step<()> {
    fx.send(cmd)?;
    Ok(())
}

/// Send and wait for the reply.
fn call(fx: &mut F<'_>, cmd: Command) -> Step<Result<Reply, String>> {
    let id = fx.send(cmd)?;
    Ok(fx.reply(id)?.map_err(|e| e.msg))
}

/// What a `run` gave: its exit status, the signal that ended it, and the output kept.
struct Ran {
    status: u32,
    out: String,
    /// The signal that ended the process (`Done.sig`), for busybox ash's line after it
    /// ([`busybox::with_signal_line`]) where the shell redirects the command's output.
    sig: Option<u32>,
}

/// Run a command to its end (the shell's synchronous command). A refused command counts as
/// exit status 127 (the shell's "not found"), with the refusal as its output.
fn run(fx: &mut F<'_>, argv: Vec<String>, env: Vec<String>, capture: Option<u32>) -> Step<Ran> {
    run_in(fx, argv, env, capture, None)
}

/// `run` inside a network namespace (the shell's `$BB nsenter -n<ns> <cmd>`).
fn run_in(
    fx: &mut F<'_>,
    argv: Vec<String>,
    env: Vec<String>,
    capture: Option<u32>,
    netns: Option<String>,
) -> Step<Ran> {
    let mut cmd = run_cmd(argv, env, capture);
    if let Command::Run(r) = &mut cmd {
        r.netns = netns;
    }
    let id = fx.send(cmd)?;
    match fx.reply(id)? {
        Err(e) => Ok(Ran {
            status: 127,
            out: e.msg,
            sig: None,
        }),
        Ok(_) => {
            let d = fx.done(id)?;
            Ok(Ran {
                status: d.status,
                out: d.out,
                sig: d.sig,
            })
        }
    }
}

/// Start a process with its output in a file and wait for its exit (a shell command with `>`
/// or `>>`); its exit status (127 when the agent refused it).
fn spawn_wait(
    fx: &mut F<'_>,
    h: &str,
    argv: Vec<String>,
    env: Vec<String>,
    out: &str,
    append: bool,
) -> Step<u32> {
    spawn_wait_in(fx, h, argv, env, out, append, None)
}

/// `spawn_wait` inside a network namespace.
fn spawn_wait_in(
    fx: &mut F<'_>,
    h: &str,
    argv: Vec<String>,
    env: Vec<String>,
    out: &str,
    append: bool,
    netns: Option<String>,
) -> Step<u32> {
    Ok(spawn_wait_sig(fx, h, argv, env, out, append, netns)?.0)
}

/// `spawn_wait_in` with the signal that ended the process (None for an exit or a refusal).
fn spawn_wait_sig(
    fx: &mut F<'_>,
    h: &str,
    argv: Vec<String>,
    env: Vec<String>,
    out: &str,
    append: bool,
    netns: Option<String>,
) -> Step<(u32, Option<u32>)> {
    let id = fx.send(netns::put(spawn_cmd(h, argv, env, out, append), &netns))?;
    match fx.reply(id)? {
        Err(_) => Ok((127, None)),
        Ok(_) => {
            let e = fx.exit(id)?;
            Ok((e.status, e.sig))
        }
    }
}

/// A whole file (chunked reads; a missing or unreadable file reads as empty, as the shell's
/// `< file` with its error on stderr does).
fn read_all(fx: &mut F<'_>, path: &str) -> Step<String> {
    let mut text = String::new();
    loop {
        let r = call(
            fx,
            Command::Read(Read {
                path: path.into(),
                offset: (!text.is_empty()).then_some(text.len() as u64),
                max: CHUNK as u32,
                hex: None,
            }),
        )?;
        match r {
            Ok(Reply::Read(r)) => {
                let done = r.eof || r.data.is_empty();
                text.push_str(&r.data);
                if done {
                    return Ok(text);
                }
            }
            _ => return Ok(text),
        }
    }
}

/// Text cut into pieces of at most CHUNK bytes, each ending at a line end when it can.
fn chunks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.split_inclusive('\n') {
        if !cur.is_empty() && cur.len() + line.len() > CHUNK {
            out.push(std::mem::take(&mut cur));
        }
        cur.push_str(line);
        while cur.len() > CHUNK {
            let mut i = CHUNK;
            while !cur.is_char_boundary(i) {
                i -= 1;
            }
            let rest = cur.split_off(i);
            out.push(std::mem::replace(&mut cur, rest));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn log(fx: &mut F<'_>, line: impl AsRef<str>) {
    fx.note(format!("hydo-ob: {}", line.as_ref()))
}

/// Whether the service's current process is running, as far as the host knows: it was spawned
/// (the reply may not be there yet), the agent did not refuse the spawn, and no exit was seen.
fn running(h: &Host, f: &Facts, svc: &str) -> bool {
    match h.services.get(svc) {
        None => false,
        Some(s) => {
            !matches!(f.replies.get(&s.spawn), Some(Err(_))) && !f.exits.contains_key(&s.spawn)
        }
    }
}

fn guest_state(h: &Host, f: &Facts) -> GuestState {
    GuestState {
        running: h
            .services
            .iter()
            .filter(|(n, _)| running(h, f, n))
            .map(|(n, s)| (n.clone(), s.spawn))
            .collect(),
        started: h.started.clone(),
        env: h.env.clone(),
    }
}

fn snap(fx: &mut F<'_>, name: &str) -> Step<()> {
    fx.settle()?;
    fx.effect(|h, f| {
        let g = guest_state(h, f);
        h.snaps.insert(name.to_string(), g);
        Memo::Unit
    });
    fx.snapshot(name);
    Ok(())
}

// ------------------------------------------------------------------ text, as the shell writes it

/// jesc: `tr -d '\000-\037' | sed 's/\\/\\\\/g; s/"/\\"/g'`.
pub fn jesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{0}'..='\u{1f}' => {}
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            c => o.push(c),
        }
    }
    o
}

/// The lines grep sees.
fn lines(s: &str) -> Vec<&str> {
    let mut v: Vec<&str> = s.split('\n').collect();
    if s.ends_with('\n') || s.is_empty() {
        v.pop();
    }
    v
}

/// inv_detail: the invariant's own HYDO-ORACLE line (prefix and OK/VIOLATION stripped), or its
/// last line that is not blank and not an assertion record. Only a line that starts with
/// `HYDO-ORACLE:` (after spaces) is the check's own verdict line: a line that merely mentions the
/// tag (hydo-check's usage text describes `--oracle` as `end with a "HYDO-ORACLE: OK|..." line`)
/// is ordinary output.
pub fn inv_detail(out: &str) -> String {
    let ls = lines(out);
    if let Some(l) = ls
        .iter()
        .rev()
        .find(|l| l.trim_start_matches(' ').starts_with("HYDO-ORACLE:"))
    {
        let i = l.rfind("HYDO-ORACLE:").unwrap_or(0);
        let mut d = l[i + "HYDO-ORACLE:".len()..].trim_start_matches(' ');
        if let Some(r) = d.strip_prefix("OK") {
            d = r.trim_start_matches(' ');
        }
        if let Some(r) = d.strip_prefix("VIOLATION") {
            d = r.trim_start_matches(' ');
        }
        if !d.is_empty() {
            return d.to_string();
        }
    }
    ls.iter()
        .rev()
        .find(|l| !l.chars().all(|c| c == ' ') && !l.starts_with("HYDO-ASSERT"))
        .map(|l| l.to_string())
        .unwrap_or_default()
}

/// failed_ids' awk and `sort -n`: the ids whose last outcome is `failed`, one per line.
pub fn failed_of(outcomes: &str) -> String {
    let mut o: BTreeMap<String, String> = BTreeMap::new();
    for l in lines(outcomes) {
        let f: Vec<&str> = l.split([' ', '\t']).filter(|x| !x.is_empty()).collect();
        o.insert(
            f.first().copied().unwrap_or("").to_string(),
            f.get(1).copied().unwrap_or("").to_string(),
        );
    }
    let mut ids: Vec<String> = o
        .into_iter()
        .filter(|(_, v)| v == "failed")
        .map(|(k, _)| k)
        .collect();
    ids.sort_by(|a, b| {
        num_key(a)
            .partial_cmp(&num_key(b))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.as_bytes().cmp(b.as_bytes()))
    });
    ids.iter().map(|i| format!("{i}\n")).collect()
}

/// sort -n's key: the number at the start of the line (blanks skipped), 0 when there is none.
fn num_key(s: &str) -> f64 {
    let t = s.trim_start_matches([' ', '\t']);
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && b[i] == b'-' {
        i += 1;
    }
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    t[..i].parse().unwrap_or(0.0)
}

/// `date -u +%Y-%m-%dT%H:%M:%SZ` of an epoch.
pub fn utc(sec: i64) -> String {
    let days = sec.div_euclid(86400);
    let s = sec.rem_euclid(86400);
    // civil_from_days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// `$BB sleep` of ms as the shell's awk prints it (`%.6f` or `%.3f` of ms/1000).
pub fn secs(ms: u64, places: u32) -> String {
    match places {
        6 => format!("{}.{:06}", ms / 1000, (ms % 1000) * 1000),
        _ => format!("{}.{:03}", ms / 1000, ms % 1000),
    }
}

fn decl(t: &str, id: &str, msg: &str) -> String {
    format!("HYDO-ASSERT-DECL {{\"t\":\"{t}\",\"id\":\"{id}\",\"msg\":\"{msg}\"}}")
}

/// xassert: `HYDO-ASSERT {"t":..,"id":..,"ok":..,"msg":..}` (not escaped, as the shell).
fn xassert(fx: &mut F<'_>, t: &str, id: &str, msg: &str) {
    fx.report(format!(
        "HYDO-ASSERT {{\"t\":\"{t}\",\"id\":\"{id}\",\"ok\":true,\"msg\":\"{msg}\"}}"
    ));
}

// ------------------------------------------------------------------ the init's functions

/// die_oracle: stop the checkers, the verdict line, the end.
fn die_oracle<T>(fx: &mut F<'_>, line: String) -> Step<T> {
    let ctx = fx.shared.ctx.clone();
    errlog::report(fx, &ctx)?; // SEAM(ErrorLogs): the records before the verdict
                               // SEAM(Freeze): stop_periodic's wrapper first stops the freeze helper (fc_kill)
    freeze::kill(fx)?;
    stop_periodic(fx);
    fx.report(line.clone());
    violation_logs(fx, &ctx, &line)?;
    fx.settle()?;
    fx.end(Ending::Verdict(line))
}

/// Milestone 428 (`guest.violation_logs`, from the fingerprint epoch 8): after a verdict that is
/// not OK, the end of each service's log ([`crate::outputs::KEEP`] bytes), which the runner
/// keeps in the run's directory (`logs/<service>.log`), so the crash behind a violation can be
/// read without a replay. The reads come after the verdict and the counters; a run that passes,
/// or a plan without the key, sends nothing more. From the fingerprint epoch 12 (Milestone 558,
/// tentative number, [`Plan::log_head`]) a longer log's start is read too
/// ([`crate::outputs::KEEP_HEAD`] bytes), and a command prints the lines between its start and its
/// end that name an error ([`crate::outputs::errors_script`]).
fn violation_logs(fx: &mut F<'_>, ctx: &Ctx, verdict: &str) -> Step<()> {
    let ok = verdict
        .trim_start_matches("HYDO-ORACLE: ")
        .starts_with("OK");
    if ok || ctx.plan.violation_logs != Some(true) {
        return Ok(());
    }
    for s in &ctx.plan.services {
        let path = ctx.plan.layout.log_of(&s.name);
        let size = text::read_tail(fx, &path, crate::outputs::KEEP as u64)?;
        // Milestone 558 (tentative number): from the epoch 12 the start of a longer log too, and
        // the lines between its start and its end that name an error
        let (keep, head) = (
            crate::outputs::KEEP as u64,
            crate::outputs::KEEP_HEAD as u64,
        );
        if !ctx.plan.log_head || size <= keep {
            continue;
        }
        let head = head.min(size - keep);
        text::read_range(fx, &path, 0, head)?;
        if size > keep + head {
            let e = env(fx, ctx, &[(crate::outputs::ERRORS_ENV, path.clone())]);
            run(
                fx,
                sh(
                    ctx,
                    crate::outputs::errors_script(&bb(ctx), &path, head, size - keep),
                ),
                e,
                Some(crate::outputs::ERRORS_KEEP as u32),
            )?;
        }
    }
    Ok(())
}

/// The start of every boot: `mkdir -p $H`, the empty acked/outcomes/failed files, `lo` up, the
/// cgroup2 mount (`guest.cgroup2`), the phase line, declare_all. (The agent mounted /dev, /proc,
/// /sys, /tmp and ran hvx_seedrng.) S0 is taken after it, so a recovery boot and a reboot, which
/// start from S0, have it too.
fn boot_prelude(fx: &mut F<'_>, ctx: &Ctx, phase: &str) -> Step<()> {
    let l = &ctx.plan.layout;
    post(
        fx,
        Command::Mkdir(Mkdir {
            path: l.dir.clone(),
            mode: None,
        }),
    )?;
    for f in [l.acked(), l.outcomes(), l.failed()] {
        post(fx, write_cmd(&f, "", false))?;
    }
    let e = env(fx, ctx, &[]);
    run(
        fx,
        vec![
            bb(ctx),
            "ifconfig".into(),
            "lo".into(),
            "127.0.0.1".into(),
            "netmask".into(),
            "255.0.0.0".into(),
            "up".into(),
        ],
        e.clone(),
        None,
    )?;
    run(
        fx,
        vec![
            bb(ctx),
            "ip".into(),
            "link".into(),
            "set".into(),
            "lo".into(),
            "up".into(),
        ],
        e,
        None,
    )?;
    cgroup2(fx, ctx)?;
    let names: Vec<&str> = ctx.plan.services.iter().map(|s| s.name.as_str()).collect();
    log(
        fx,
        format!(
            "phase={phase} services=[{}] steps={}",
            names.join(" "),
            ctx.plan.steps
        ),
    );
    // SEAM(NetNamespaces): hydo-init-netns.sh sets the service network up where /sbin/init
    // reaches it, after the init's functions and before main (declare_all, S0)
    netns::setup(fx, ctx)?;
    declare_all(fx, ctx);
    Ok(())
}

/// Milestone 283: the cgroup2 file system on `/sys/fs/cgroup`, as a container runtime gives a
/// program, when the plan says so (`guest.cgroup2`, on for images built at the fingerprint epoch 4
/// and later). Linux writes a process's `0::/` line into `/proc/self/cgroup` only once cgroup2 is
/// mounted, and Seastar and Dragonfly exit at start when the file is empty. A pause of threads
/// (`P=workload/<thread>`, schedule/threads.rs) finds the mount and does not mount again. A guest
/// kernel without cgroup2 refuses the mount: the run goes on without it, with a line that says so.
fn cgroup2(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    if ctx.plan.cgroup2 != Some(true) {
        return Ok(());
    }
    let r = call(
        fx,
        Command::Mount(Mount {
            src: "cgroup2".into(),
            dst: CGROUP2_DIR.into(),
            fstype: "cgroup2".into(),
            flags: None,
            data: None,
        }),
    )?;
    match r {
        Ok(_) => log(fx, format!("mounted cgroup2 on {CGROUP2_DIR}")),
        Err(e) => log(fx, format!("cgroup2 not mounted on {CGROUP2_DIR}: {e}")),
    }
    Ok(())
}

/// Where [`cgroup2`] mounts the cgroup2 file system, the place every container runtime uses.
pub(crate) const CGROUP2_DIR: &str = "/sys/fs/cgroup";

fn declare_all(fx: &mut F<'_>, ctx: &Ctx) {
    for i in &ctx.plan.invariants {
        fx.report(decl(&i.kind, &i.id, &jesc(&i.msg)));
    }
}

/// `$BB date -s @$HYDO_CLOCK_START`, with its log line in serve mode.
fn clock_start(fx: &mut F<'_>, ctx: &Ctx, with_log: bool) -> Step<()> {
    let r = call(
        fx,
        Command::ClockSet(ClockSet {
            sec: Some(ctx.plan.clock_start),
            step: None,
        }),
    )?;
    if let (true, Ok(Reply::ClockSet(c))) = (with_log, r) {
        log(fx, format!("realtime clock set to {}", utc(c.sec)));
    }
    Ok(())
}

/// Milestone 409: the client partition (`client.partition: true`) read-only on /hydo, where the
/// image's root has only the mount point. A partition that does not mount ends the run with the
/// agent's words: the workload's files are not there.
fn mount_client(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    let l = &ctx.plan.layout;
    if l.client_dev.is_empty() {
        return Ok(());
    }
    let r = call(
        fx,
        Command::Mount(Mount {
            src: l.client_dev.clone(),
            dst: CLIENT_DIR.into(),
            fstype: "ext4".into(),
            flags: Some(vec![MountFlag::Ro, MountFlag::Noatime]),
            data: None,
        }),
    )?;
    match r {
        Ok(_) => {
            log(
                fx,
                format!("mounted {} on {CLIENT_DIR} (read-only)", l.client_dev),
            );
            Ok(())
        }
        Err(e) => die_oracle(
            fx,
            format!(
                "HYDO-ORACLE: ERROR mount client ({} on {CLIENT_DIR}: {})",
                l.client_dev, e
            ),
        ),
    }
}

/// Where [`mount_client`] mounts the client partition.
pub(crate) const CLIENT_DIR: &str = "/hydo";

fn mount_data(fx: &mut F<'_>, ctx: &Ctx, verdict: &str) -> Step<()> {
    mount_client(fx, ctx)?;
    let l = &ctx.plan.layout;
    // `MERR=$($BB mount ... 2>&1) || die_oracle "$1 ($MERR)"`: busybox's own words for the
    // errno of the agent's refusal (crate::busybox, M131), so a shell image and an agent image
    // give one verdict for one failure; EACCES/EROFS are tried again read-only, as busybox does
    let mut flags = ctx.mount_flags.clone();
    let mut merr: Vec<String> = Vec::new();
    loop {
        let id = fx.send(Command::Mount(Mount {
            src: l.data_dev.clone(),
            dst: l.data_dir.clone(),
            fstype: l.data_fstype.clone(),
            flags: (!flags.is_empty()).then(|| flags.clone()),
            data: ctx.mount_data.clone(),
        }))?;
        let e = match fx.reply(id)? {
            Ok(_) => break,
            Err(e) => e,
        };
        let Some(n) = e.errno else {
            // not a failed mount(2) (a refusal of the line itself): the agent's words
            return die_oracle(fx, format!("{verdict} ({})", e.msg));
        };
        if busybox::retries_read_only(n, flags.contains(&MountFlag::Ro)) {
            merr.push(busybox::write_protected(&l.data_dev));
            flags.push(MountFlag::Ro);
            continue;
        }
        merr.push(busybox::mount_error(
            &l.data_dev,
            &l.data_dir,
            n,
            l.strerror,
        ));
        return die_oracle(fx, format!("{verdict} ({})", merr.join("\n")));
    }
    for d in &ctx.plan.data_dirs {
        post(
            fx,
            Command::Mkdir(Mkdir {
                path: format!("{}/{d}", l.data_dir),
                mode: None,
            }),
        )?;
    }
    log(
        fx,
        format!(
            "mounted {} on {} ({})",
            l.data_dev, l.data_dir, ctx.plan.data_opts
        ),
    );
    storage::mount_all(fx, ctx, verdict)?; // the services' own file systems (none: nothing sent)
    errlog::after_mount(fx, ctx) // SEAM(ErrorLogs): the data-disk files' line counts
}

/// start_svc: the old log appended to .log.old, setup, the service, its readiness. Ok(false) when
/// it did not come up. One start of a service runs at a time (M134: a restart policy's
/// supervisor and the main sequence may both start one); a plan without a restart policy has only
/// the main sequence's starts, which never wait here.
fn start_svc(fx: &mut F<'_>, ctx: &Ctx, s: &str) -> Step<bool> {
    start_svc_with(fx, ctx, s, Policy::Off)
}

/// Whether a start of a service follows its restart policy during its readiness check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Policy {
    /// No: a process that ends during the check is a failed start (a restart policy's own
    /// restarts, and the upgrades' starts).
    Off,
    /// The policy restarts the process in place, within the check's time limit
    /// ([`await_ready_starting`]): [`start_all`]'s starts (M204) and, since Milestone 413, the
    /// heal's restart pass ([`restart_dead`]).
    InPlace,
    /// Milestone 413: a restart before a step after a fault (`K=`, `L=`, `G=`). A process that
    /// ends during the check and that the policy restarts is left to the service's supervisor
    /// ([`after_fault`]), so the steps go on, as other containers do while Docker restarts one.
    AfterFault,
}

/// `start_svc` with the restart policy in force as `policy` says.
fn start_svc_with(fx: &mut F<'_>, ctx: &Ctx, s: &str, policy: Policy) -> Step<bool> {
    fx.until(|h, _| !h.starting.contains(s))?;
    fx.effect(|h, _| {
        h.starting.insert(s.to_string());
        Memo::Unit
    });
    let up = match launch_svc(fx, ctx, s)? {
        Some(e) if policy == Policy::InPlace => await_ready_starting(fx, ctx, s, e)?,
        Some(e) if policy == Policy::AfterFault => after_fault(fx, ctx, s, e)?,
        Some(e) => await_ready(fx, ctx, s, e)?,
        None => false,
    };
    fx.effect(|h, _| {
        h.starting.remove(s);
        Memo::Unit
    });
    Ok(up)
}

/// `start_svc` without its readiness check (`start_after: started` of the next service): the
/// service counts as starting until [`await_launched`] has seen its readiness check end.
fn launch_tracked(fx: &mut F<'_>, ctx: &Ctx, s: &str) -> Step<Option<Vec<String>>> {
    fx.until(|h, _| !h.starting.contains(s))?;
    fx.effect(|h, _| {
        h.starting.insert(s.to_string());
        Memo::Unit
    });
    let e = launch_svc(fx, ctx, s)?;
    if e.is_none() {
        fx.effect(|h, _| {
            h.starting.remove(s);
            Memo::Unit
        });
    }
    Ok(e)
}

/// The readiness checks of the services [`launch_tracked`] started, in their start order; the
/// first that does not pass ends the run with `verdict (<service>)`.
fn await_launched(
    fx: &mut F<'_>,
    ctx: &Ctx,
    verdict: &str,
    pending: &mut Vec<(String, Vec<String>)>,
) -> Step<()> {
    for (s, e) in std::mem::take(pending) {
        let up = await_ready_starting(fx, ctx, &s, e)?;
        fx.effect(|h, _| {
            h.starting.remove(&s);
            Memo::Unit
        });
        if !up {
            return die_oracle(fx, format!("{verdict} ({s})"));
        }
    }
    Ok(())
}

/// Milestone 374: whether the services that one fault killed come back together: two or more of
/// them, all members of one group with `restart: together`. Without that key a group's members
/// come back one by one, each after the one before is ready, as before.
fn restart_together(ctx: &Ctx, svcs: &[String]) -> bool {
    svcs.len() > 1
        && ctx
            .plan
            .groups
            .iter()
            .any(|g| g.together && svcs.iter().all(|s| g.services.contains(s)))
}

/// Milestone 420: a member of a group without `restart: together` that did not come back alone
/// while other members of its group are down too. Kafka's three KRaft nodes, killed together,
/// came back one by one: `n1` waited for a quorum of the others, which were not started yet, and
/// the run ended `ERROR n1 restart failed`. Now the members that are down (`failed` first, then the
/// others in the group's order) start again together, as `restart: together` would have started
/// them from the beginning; `failed` is stopped first when it still runs. None (nothing done) when
/// no other member of its groups is down: the restart failed as before. A run whose restarts came
/// back one by one never gets here, so its commands stay the same.
fn group_retry(
    fx: &mut F<'_>,
    ctx: &Ctx,
    failed: &str,
    when: &str,
) -> Step<Option<Vec<(String, bool)>>> {
    let mut found: Option<(String, Vec<String>)> = None;
    for g in ctx
        .plan
        .groups
        .iter()
        .filter(|g| !g.together && g.services.iter().any(|s| s == failed))
    {
        let mut others = Vec::new();
        for m in g.services.iter().filter(|m| *m != failed) {
            let down = fx.effect_bool(|h, f| !h.starting.contains(m) && !running(h, f, m));
            if down {
                others.push(m.clone());
            }
        }
        if !others.is_empty() {
            found = Some((g.name.clone(), others));
            break;
        }
    }
    let Some((group, others)) = found else {
        return Ok(None);
    };
    log(
        fx,
        format!(
            "{failed} did not come back alone while {} of its group {group} {} down; starting them \
             together (the group's key `restart: together` does so at once)",
            others.join(" "),
            if others.len() == 1 { "is" } else { "are" }
        ),
    );
    if fx.effect_bool(|h, f| running(h, f, failed)) {
        svc_sig(fx, failed, Sig::Kill)?;
        fx.until(|h, f| !running(h, f, failed))?;
    }
    let mut all = vec![failed.to_string()];
    all.extend(others);
    Ok(Some(start_together(fx, ctx, &all, when)?))
}

/// [`restart_together`]'s restart: every service's setup and process first, then each one's
/// readiness check in the same order, so that a member whose readiness needs a quorum sees its
/// peers started. Each service with whether it came up, in `svcs`' order.
fn start_together(
    fx: &mut F<'_>,
    ctx: &Ctx,
    svcs: &[String],
    when: &str,
) -> Step<Vec<(String, bool)>> {
    log(
        fx,
        format!(
            "restarting {} together {when} (restart: together)",
            svcs.join(" ")
        ),
    );
    let mut launched: Vec<(String, Option<Vec<String>>)> = Vec::new();
    for s in svcs {
        let e = launch_tracked(fx, ctx, s)?;
        launched.push((s.clone(), e));
    }
    let mut out = Vec::new();
    for (s, e) in launched {
        let up = match e {
            Some(e) => {
                let up = await_ready(fx, ctx, &s, e)?;
                fx.effect(|h, _| {
                    h.starting.remove(&s);
                    Memo::Unit
                });
                up
            }
            None => false,
        };
        out.push((s, up));
    }
    Ok(out)
}

/// Milestone 513 (tentative number): the services that `s` needs before its readiness check can
/// pass, in the start order: its `depends_on:`, and the services those need in turn. In a
/// manifest where no service has the key, the services before it in the start order count, as
/// the boot starts it after them; where some service has it, a service without it needs none.
/// Milestone 526 (tentative number): in a manifest without the key, only the services before it
/// that its commands and environment name ([`crate::plan::PlanService::uses`]), when it names
/// any; else every service before it, as before. A service it uses without naming it is still
/// covered: a check that fails while such a service is in a fault window is not judged until
/// the window ends ([`explains`]).
fn needs(plan: &Plan, s: &str) -> Vec<String> {
    let declared = plan.services.iter().any(|x| x.depends_on.is_some());
    let direct = |n: &str| -> Vec<String> {
        match plan.service(n).and_then(|sv| sv.depends_on.clone()) {
            Some(d) => d,
            None if declared => Vec::new(),
            None => {
                let before: Vec<&PlanService> =
                    plan.services.iter().take_while(|x| x.name != n).collect();
                let uses = plan.service(n).map(|sv| sv.uses.as_slice()).unwrap_or(&[]);
                let named: Vec<String> = before
                    .iter()
                    .filter(|x| uses.contains(&x.name))
                    .map(|x| x.name.clone())
                    .collect();
                if named.is_empty() {
                    before.iter().map(|x| x.name.clone()).collect()
                } else {
                    named
                }
            }
        }
    };
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut todo = direct(s);
    while let Some(n) = todo.pop() {
        if n != s && seen.insert(n.clone()) {
            todo.extend(direct(&n));
        }
    }
    plan.services
        .iter()
        .filter(|x| seen.contains(&x.name))
        .map(|x| x.name.clone())
        .collect()
}

/// Milestone 518 (tentative number): why a service that a restarted service needs cannot answer
/// now, a fault window that hydo imposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gone {
    /// `P=<svc>@<at>+<n>` keeps it stopped (Milestone 513).
    Paused,
    /// Its process does not run: a fault killed it (`K=`, `G=` and `L=` until their restart,
    /// `X=` and a reaction's kill until the heal) and it has not started again, or it ended.
    Down,
    /// An `N=` or `O=` fault that drops or corrupts packets is in force on the path between
    /// the two services ([`netfault::Net::cuts`]).
    CutOff,
    /// A timed pause (`P=<svc>@<at>~<off>:<dur>`) that has not ended yet.
    TimedPause,
    /// A timed cut of its links or of the restarted service's (`N=<svc>@<at>~<off>:<dur>`).
    TimedCut,
    /// Milestone 526 (tentative number): an `N=` or `O=` fault that drops or corrupts packets on
    /// the restarted service's own port. Its clients cannot reach it, and a readiness check that
    /// asks the port goes through the fault too ([`Net::cuts_own`]).
    OwnCut,
}

impl Gone {
    /// A window that ends before a later step or at the heal; a timed one ends while the
    /// restart waits in place ([`end_wait`]).
    fn at_a_step(self) -> bool {
        !matches!(self, Gone::TimedPause | Gone::TimedCut)
    }
}

/// Milestone 526 (tentative number): the services whose fault windows could explain a failed
/// readiness check of `s`: those it needs ([`needs`]) in a manifest with `depends_on:`, and in a
/// manifest without the key every other service, because hydo cannot see what a service uses
/// besides the services its texts name.
fn may_need(plan: &Plan, s: &str) -> Vec<String> {
    if plan.services.iter().any(|x| x.depends_on.is_some()) {
        needs(plan, s)
    } else {
        plan.services
            .iter()
            .filter(|x| x.name != s)
            .map(|x| x.name.clone())
            .collect()
    }
}

/// The fault windows that the main sequence holds itself (explore_run's state).
struct Windows<'a> {
    /// The services a `P=<target>@<at>+<n>` keeps paused now (empty when none is).
    paused: &'a [String],
    net: &'a netfault::Net,
}

/// Milestone 518 (tentative number): the services that `s` needs ([`needs`]) that are inside a
/// fault window now, each with its window, in the start order. The services of `fresh` (a group
/// with `restart: together` that the same `K=` starts now) do not count as down. Nothing is
/// sent to the guest: the windows come from the schedule's own state.
fn blockers(
    fx: &mut F<'_>,
    ctx: &Ctx,
    s: &str,
    win: &Windows,
    fresh: &[String],
) -> Step<Vec<(String, Gone)>> {
    blockers_of(fx, s, needs(&ctx.plan, s), win, fresh)
}

/// [`blockers`] of the services `need`.
fn blockers_of(
    fx: &mut F<'_>,
    s: &str,
    need: Vec<String>,
    win: &Windows,
    fresh: &[String],
) -> Step<Vec<(String, Gone)>> {
    if need.is_empty() {
        return Ok(Vec::new());
    }
    // one letter per needed service from the host state: d down, p a timed pause, c a timed cut
    // of its links or of s's, - none
    let (of, me, fresh) = (need.clone(), s.to_string(), fresh.to_vec());
    let host = fx.effect_text(move |h, f| {
        let own_cut = h.timed.get(&me) == Some(&Gone::TimedCut);
        of.iter()
            .map(|n| {
                if fresh.contains(n) {
                    '-'
                } else if h.not_back.contains(n)
                    || h.services
                        .get(n)
                        .is_some_and(|v| v.killed || !running(h, f, n))
                {
                    'd'
                } else {
                    match h.timed.get(n) {
                        Some(Gone::TimedPause) => 'p',
                        Some(Gone::TimedCut) => 'c',
                        _ if own_cut => 'c',
                        _ => '-',
                    }
                }
            })
            .collect()
    });
    Ok(need
        .into_iter()
        .zip(host.chars())
        .filter_map(|(n, c)| {
            let g = if win.paused.contains(&n) {
                Gone::Paused
            } else if c == 'd' {
                Gone::Down
            } else if win.net.cuts(s, &n) {
                Gone::CutOff
            } else if c == 'p' {
                Gone::TimedPause
            } else if c == 'c' {
                Gone::TimedCut
            } else {
                return None;
            };
            Some((n, g))
        })
        .collect())
}

/// Milestone 526 (tentative number): the fault windows that could explain a failed readiness
/// check of a restart of `s`: those of the services it may need ([`may_need`]), and a network
/// fault that drops or corrupts packets on its own port ([`Gone::OwnCut`]) or a timed cut of its
/// own links. Such a failure is not judged until the windows end ([`defer_failed`]).
fn explains(
    fx: &mut F<'_>,
    ctx: &Ctx,
    s: &str,
    win: &Windows,
    fresh: &[String],
) -> Step<Vec<(String, Gone)>> {
    let mut on = blockers_of(fx, s, may_need(&ctx.plan, s), win, fresh)?;
    if win.net.cuts_own(s) {
        on.push((s.to_string(), Gone::OwnCut));
    } else {
        let me = s.to_string();
        if fx.effect_bool(move |h, _| h.timed.get(&me) == Some(&Gone::TimedCut)) {
            on.push((s.to_string(), Gone::TimedCut));
        }
    }
    Ok(on)
}

/// Milestone 529 (tentative number): the main sequence's fault windows go to the host state
/// ([`Host::win`]) after each change: the services that `P=<svc>@<at>+<n>` keeps paused now, and
/// the network faults. A restart policy's restart, which its supervisor makes outside the main
/// sequence, and a restart's readiness check read them there. Nothing is sent to the guest.
fn publish(fx: &mut F<'_>, paused: &[String], net: &netfault::Net) {
    let w = (paused.to_vec(), net.clone());
    fx.effect(move |h, _| {
        h.win = Some(w);
        Memo::Unit
    });
}

/// Milestone 529: [`blockers_of`] from the published windows ([`Host::win`]): the services of
/// `need` that are inside a fault window now, each with its window.
fn gone_in(h: &Host, f: &Facts, s: &str, need: &[String]) -> Vec<(String, Gone)> {
    let (paused, net): (&[String], Option<&netfault::Net>) = match &h.win {
        Some((p, n)) => (p.as_slice(), Some(n)),
        None => (&[], None),
    };
    let own_cut = h.timed.get(s) == Some(&Gone::TimedCut);
    need.iter()
        .filter_map(|n| {
            let down = h.not_back.contains(n)
                || h.services
                    .get(n)
                    .is_some_and(|v| v.killed || !running(h, f, n));
            let g = if paused.contains(n) {
                Gone::Paused
            } else if down {
                Gone::Down
            } else if net.is_some_and(|x| x.cuts(s, n)) {
                Gone::CutOff
            } else {
                match h.timed.get(n) {
                    Some(Gone::TimedPause) => Gone::TimedPause,
                    Some(Gone::TimedCut) => Gone::TimedCut,
                    _ if own_cut => Gone::TimedCut,
                    _ => return None,
                }
            };
            Some((n.clone(), g))
        })
        .collect()
}

/// Milestone 529: [`explains`] from the published windows: the windows of the services that `s`
/// may need, and a fault that drops packets on its own port or a timed cut of its own links.
fn explains_in(h: &Host, f: &Facts, s: &str) -> Vec<(String, Gone)> {
    let mut on = gone_in(h, f, s, &may_need(&h.ctx.plan, s));
    if h.win.as_ref().is_some_and(|(_, n)| n.cuts_own(s)) {
        on.push((s.to_string(), Gone::OwnCut));
    } else if h.timed.get(s) == Some(&Gone::TimedCut) {
        on.push((s.to_string(), Gone::TimedCut));
    }
    on
}

/// `on` as one line per window (`<service>\t<kind>`), to pass through an effect's memo.
fn gone_text(on: &[(String, Gone)]) -> String {
    on.iter()
        .map(|(n, g)| format!("{n}\t{}\n", *g as u8))
        .collect()
}

/// [`gone_text`]'s windows again.
fn gone_of(t: &str) -> Vec<(String, Gone)> {
    const ALL: [Gone; 6] = [
        Gone::Paused,
        Gone::Down,
        Gone::CutOff,
        Gone::TimedPause,
        Gone::TimedCut,
        Gone::OwnCut,
    ];
    t.lines()
        .filter_map(|l| {
            let (n, k) = l.split_once('\t')?;
            let k: u8 = k.parse().ok()?;
            ALL.iter()
                .find(|g| **g as u8 == k)
                .map(|g| (n.to_string(), *g))
        })
        .collect()
}

/// Milestone 529 (tentative number): the time that a restart's readiness check gets at first
/// while a fault window that ends at a later step could explain its failure: a pause, a network
/// fault that drops packets between the service and one it may need, or on its own port. A
/// check that passes then is a pass. One that does not is not judged until the windows end
/// (Milestone 526's deferral), so it no longer uses its whole `ready_timeout` first. A service
/// that is down does not count here: the same `K=` or a restart policy may start it again
/// within the step.
pub const EARLY_CHECK_S: u64 = 10;

/// Milestone 529: Some(the first check's limit in ms, [`EARLY_CHECK_S`]) when such a window
/// is in force now for a restart of `s`.
fn early_ms(fx: &mut F<'_>, s: &str) -> Option<u64> {
    let me = s.to_string();
    fx.effect_bool(move |h, f| {
        explains_in(h, f, &me)
            .iter()
            .any(|(_, g)| matches!(g, Gone::Paused | Gone::CutOff | Gone::OwnCut))
    })
    .then_some(EARLY_CHECK_S * 1000)
}

/// Milestone 529 (tentative number): the round trips that a restart's readiness check is given
/// more time for while a delay fault slows a path that the service needs ([`slow_more`]). A
/// Django task processor restarted under delays of PostgreSQL's responses got ready after 64 s
/// at 200 ms, 160 s at 500 ms and 334 s at 1047 ms (1 s without): about 320 round trips.
pub const DELAY_ROUND_TRIPS: u64 = 500;
/// Milestone 529: the most time in seconds that [`DELAY_ROUND_TRIPS`] add.
pub const DELAY_MORE_MAX_S: u64 = 600;

/// Milestone 529: the seconds more that a readiness check gets under a delay of `ms`:
/// [`DELAY_ROUND_TRIPS`] times the delay, rounded up, at most [`DELAY_MORE_MAX_S`].
pub fn delay_more_s(ms: u64) -> u64 {
    (ms * DELAY_ROUND_TRIPS)
        .div_ceil(1000)
        .min(DELAY_MORE_MAX_S)
}

/// Milestone 529: the largest delay in ms that a network fault in force now ([`Host::win`])
/// adds on a path that `s` needs: to a service it may need, or to its own port; with the words
/// that name the path (`the network between app and postgres`). None without a delay.
fn slow_in(h: &Host, s: &str) -> Option<(u64, String)> {
    let (_, net) = h.win.as_ref()?;
    let mut best = (net.delay_own(s), Vec::new());
    if best.0 > 0 {
        best.1.push(s.to_string());
    }
    for n in may_need(&h.ctx.plan, s) {
        let d = net.delay(s, &n);
        if d > best.0 {
            best = (d, vec![n]);
        } else if d > 0 && d == best.0 {
            best.1.push(n);
        }
    }
    if best.0 == 0 {
        return None;
    }
    let others: Vec<&String> = best.1.iter().filter(|n| *n != s).collect();
    let mut parts = Vec::new();
    if !others.is_empty() {
        let names: Vec<&str> = others.iter().map(|n| n.as_str()).collect();
        parts.push(format!("the network between {s} and {}", names.join(" ")));
    }
    if best.1.iter().any(|n| n == s) {
        parts.push(format!("the network to {s}"));
    }
    Some((best.0, parts.join(" and ")))
}

/// Milestone 529 (tentative number): a restart's readiness check that did not pass (`r`) while a
/// delay fault slows a path that the service needs ([`slow_in`]). Campaign T: with
/// PostgreSQL's responses delayed by 1047 ms, a task processor whose start makes many round
/// trips to its database was not ready within its 180 s, and the run ended `ERROR <svc>
/// restart failed`, a verdict about hydo's own fault. Now a check that ended at its limit goes
/// on for [`delay_more_s`] seconds more on the same process. A check that still does not pass
/// is a failed restart, and its verdict says which delay was in force ([`restart_failed`]).
fn slow_more(fx: &mut F<'_>, ctx: &Ctx, s: &str, e: Vec<String>, r: Probed) -> Step<Probed> {
    let me = s.to_string();
    let slow = fx.effect_text(move |h, _| {
        slow_in(h, &me)
            .map(|(d, w)| format!("{d}\t{w}"))
            .unwrap_or_default()
    });
    let Some((d, path)) = slow.split_once('\t') else {
        return Ok(r);
    };
    let d: u64 = d.parse().unwrap_or(0);
    let mut r = r;
    if r == Probed::NotReady {
        let more = delay_more_s(d);
        log(
            fx,
            format!(
                "{s}: not ready while {path} was delayed by {d} ms; its readiness check goes on \
                 for {more}s more (a delay fault: {DELAY_ROUND_TRIPS} round trips of {d} ms, at \
                 most {DELAY_MORE_MAX_S}s)"
            ),
        );
        r = probe_once(fx, ctx, s, e, more * 1000, false)?.0;
        if r == Probed::NotReady {
            log(fx, format!("{s} NOT ready after {more}s more"));
        }
    }
    if r != Probed::Up {
        let (me, w) = (s.to_string(), format!("while {path} was delayed by {d} ms"));
        fx.effect(move |h, _| {
            h.slowed.insert(me, w);
            Memo::Unit
        });
    }
    Ok(r)
}

/// Milestone 529: a restart's readiness check within `deadline_ms`: at first only
/// [`early_ms`] while a window could explain a failure, else [`probe_ready`] and, when it does
/// not pass under a delay fault, [`slow_more`]. Without such a window and delay it sends what
/// [`probe_ready`] sends.
fn restart_check(
    fx: &mut F<'_>,
    ctx: &Ctx,
    s: &str,
    e: Vec<String>,
    deadline_ms: u64,
) -> Step<Probed> {
    let me = s.to_string();
    fx.effect(move |h, _| {
        h.slowed.remove(&me);
        Memo::Unit
    });
    if let Some(ms) = early_ms(fx, s) {
        let ms = ms.min(deadline_ms);
        let (r, _, _) = probe_once(fx, ctx, s, e, ms, false)?;
        if r == Probed::NotReady {
            log(
                fx,
                format!(
                    "{s} NOT ready after {}s, while a fault of the schedule could explain it",
                    ms / 1000
                ),
            );
        }
        return Ok(r);
    }
    let (r, _) = probe_ready(fx, ctx, s, e.clone(), deadline_ms)?;
    if r == Probed::Up {
        return Ok(r);
    }
    slow_more(fx, ctx, s, e, r)
}

/// Milestone 529: the verdict of a restart of `svc` that failed: `HYDO-ORACLE: ERROR <svc>
/// restart failed`, with a storage fault's reason (`why`) and the delay fault that was in force
/// on its path ([`slow_more`]) in parentheses.
fn restart_failed(fx: &mut F<'_>, svc: &str, why: Option<&str>) -> String {
    let me = svc.to_string();
    let slow = fx.effect_text(move |h, _| h.slowed.get(&me).cloned().unwrap_or_default());
    let parts: Vec<&str> = why
        .into_iter()
        .chain((!slow.is_empty()).then_some(slow.as_str()))
        .collect();
    if parts.is_empty() {
        format!("HYDO-ORACLE: ERROR {svc} restart failed")
    } else {
        format!(
            "HYDO-ORACLE: ERROR {svc} restart failed ({})",
            parts.join("; ")
        )
    }
}

/// The names of `on` whose window is one of `kinds`.
fn names_of(on: &[(String, Gone)], kinds: &[Gone]) -> Vec<String> {
    on.iter()
        .filter(|(_, g)| kinds.contains(g))
        .map(|(n, _)| n.clone())
        .collect()
}

/// What a waiting restart of `s` waits for, in words: `redis is no longer paused` (Milestone
/// 513's words), `postgres runs again`, `the network between worker and postgres is whole again`.
fn until_text(s: &str, on: &[(String, Gone)]) -> String {
    let mut parts = Vec::new();
    let n = names_of(on, &[Gone::Paused, Gone::TimedPause]);
    if !n.is_empty() {
        let v = if n.len() == 1 { "is" } else { "are" };
        parts.push(format!("{} {v} no longer paused", n.join(" ")));
    }
    let n = names_of(on, &[Gone::Down]);
    if !n.is_empty() {
        let v = if n.len() == 1 { "runs" } else { "run" };
        parts.push(format!("{} {v} again", n.join(" ")));
    }
    let n: Vec<String> = names_of(on, &[Gone::CutOff, Gone::TimedCut])
        .into_iter()
        .filter(|n| n != s)
        .collect();
    if !n.is_empty() {
        parts.push(format!(
            "the network between {s} and {} is whole again",
            n.join(" ")
        ));
    }
    // Milestone 526: its own port or links
    if on
        .iter()
        .any(|(n, g)| n == s && matches!(g, Gone::OwnCut | Gone::TimedCut))
    {
        parts.push(format!("the network to {s} is whole again"));
    }
    parts.join(" and ")
}

/// `the pause of redis` while every window of `on` is a pause (Milestone 513's words), else `the
/// faults of postgres`.
fn after_text(on: &[(String, Gone)]) -> String {
    let names: Vec<&str> = on.iter().map(|(n, _)| n.as_str()).collect();
    if on.iter().all(|(_, g)| *g == Gone::Paused) {
        format!("the pause of {}", names.join(" "))
    } else {
        format!("the faults of {}", names.join(" "))
    }
}

/// `redis was paused` (Milestone 513's words), else `postgres was unavailable`; `the network to
/// app was cut off` for a fault on its own port (Milestone 526).
fn while_text(on: &[(String, Gone)]) -> String {
    let names: Vec<&str> = on.iter().map(|(n, _)| n.as_str()).collect();
    if let [(n, Gone::OwnCut)] = on {
        format!("the network to {n} was cut off")
    } else if on.iter().all(|(_, g)| *g == Gone::Paused) {
        format!("{} was paused", names.join(" "))
    } else {
        let v = if names.len() == 1 { "was" } else { "were" };
        format!("{} {v} unavailable", names.join(" "))
    }
}

/// Milestone 513, widened in Milestone 518 (tentative numbers): a restart before a step (`K=`,
/// `L=`, `G=`) while a service it needs is inside a fault window ([`Gone`]). Its process starts at
/// the restart's step, as always, and its readiness check waits until no service it needs is in
/// a window ([`end_waits`]). A service with a `setup:` command starts whole when the windows end:
/// a setup often waits for the services it needs (a migration, a wait-for script), and one that
/// waits at the restart's step would hold back the steps that end the windows. Before, the check
/// ran at once, so a service that cannot be ready while its database is stopped, down or cut off
/// failed its check, and the run ended in `ERROR <svc> restart failed`, a verdict about hydo's
/// own schedule.
struct Waiting {
    svc: String,
    /// The started process's spawn and the environment of its commands; None when its setup
    /// failed, its spawn was refused, or its start waits ([`Waiting::later`]).
    spawn: Option<(u64, Vec<String>)>,
    /// The service has a `setup:` command, so nothing of it started at its step.
    later: bool,
    /// The restart's step.
    at: i64,
    /// A storage fault's reason, for its verdict; None for `K=`.
    why: Option<String>,
    /// The services it needed when it restarted, with their windows (for the log).
    gone: Vec<(String, Gone)>,
    /// The other members of a group with `restart: together` that restarted with it: the
    /// group waits whole.
    with: Vec<String>,
    mark: faultlog::Mark,
    /// Milestone 526 (tentative number): its readiness check ran and failed while a fault
    /// window could explain the failure ([`defer_failed`]); it waits for the windows of
    /// [`explains`], not only for those of the services it needs.
    wide: bool,
}

/// Milestone 526 (tentative number): `w` waits now ([`Host::waits`]).
fn hold(fx: &mut F<'_>, w: &Waiting) {
    let (s, at, until) = (w.svc.clone(), w.at, until_text(&w.svc, &w.gone));
    fx.effect(move |h, _| {
        h.waits.retain(|(n, _, _)| *n != s);
        h.waits.push((s, at, until));
        Memo::Unit
    });
}

/// `s` no longer waits.
fn release(fx: &mut F<'_>, s: &str) {
    let s = s.to_string();
    fx.effect(move |h, _| {
        h.waits.retain(|(n, _, _)| *n != s);
        Memo::Unit
    });
}

/// Milestone 526 (tentative number): the note of a restart that no check judged, which the
/// explorer turns into a warning of the run (`hydo_explore::results::unjudged_restarts`): why
/// (`down`: a service it needs stayed down after the heal; `power-cut`: the power cut came
/// while it waited), the services, and whether the recovery boot starts it.
fn note_unjudged(fx: &mut F<'_>, ctx: &Ctx, s: &str, at: i64, why: &str, what: &str) {
    let recovery = ctx.plan.service(s).is_some_and(|x| x.recovery);
    let v = serde_json::json!({
        "service": s,
        "at": at,
        "why": why,
        "what": what,
        "recovery": recovery,
    });
    fx.note(format!("{UNJUDGED_PREFIX} {v}"));
}

/// The prefix of [`note_unjudged`]'s console line.
pub const UNJUDGED_PREFIX: &str = "HYDO-RESTART-UNJUDGED";

/// Milestone 526 (tentative number): a power cut ends the boot while restarts wait for their
/// readiness checks. The recovery boot starts every service again with its readiness check
/// (`recovery: false` aside), which judges the service; the first boot's restart itself is not
/// judged, and the note says so.
fn note_unjudged_at_cut(fx: &mut F<'_>, ctx: &Ctx) {
    let waits = fx.effect_text(|h, _| {
        h.waits
            .iter()
            .map(|(s, at, until)| format!("{s}\t{at}\t{until}\n"))
            .collect()
    });
    for l in waits.lines() {
        let mut it = l.splitn(3, '\t');
        let (Some(s), Some(at), Some(until)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let at: i64 = at.parse().unwrap_or(0);
        let next = if ctx.plan.service(s).is_some_and(|x| x.recovery) {
            format!("the recovery boot starts {s} again with its readiness check")
        } else {
            format!("the recovery boot does not start {s} (recovery: false)")
        };
        log(
            fx,
            format!(
                "{s}: its restart before step {at} is not judged: the power cut came while its \
                 readiness check waited until {until}; {next}"
            ),
        );
        note_unjudged(fx, ctx, s, at, "power-cut", until);
    }
}

/// [`Waiting`]'s start: the service's setup and process, without its readiness check; nothing
/// for a service with a `setup:` command.
#[allow(clippy::too_many_arguments)]
fn restart_waiting(
    fx: &mut F<'_>,
    ctx: &Ctx,
    s: &str,
    at: i64,
    why: Option<&str>,
    gone: Vec<(String, Gone)>,
    with: Vec<String>,
) -> Step<Waiting> {
    let mark = faultlog::mark(fx)?;
    let until = until_text(s, &gone);
    let version = upgrade::current(fx, ctx, s);
    let later = ctx
        .plan
        .service(s)
        .is_some_and(|sv| !sv.commands(version.as_deref().unwrap_or("")).1.is_empty());
    let mut w = Waiting {
        svc: s.to_string(),
        spawn: None,
        later,
        at,
        why: why.map(str::to_string),
        gone,
        with,
        mark,
        wide: false,
    };
    hold(fx, &w);
    if later {
        log(
            fx,
            format!(
                "the restart of {s} before step {at} waits until {until} (services it needs); \
                 its setup, its process and its readiness check start then"
            ),
        );
        return Ok(w);
    }
    log(
        fx,
        format!(
            "restarting {s} before step {at}; its readiness check waits until {until} (services \
             it needs)"
        ),
    );
    fx.until(|h, _| !h.starting.contains(s))?;
    fx.effect(|h, _| {
        h.starting.insert(s.to_string());
        Memo::Unit
    });
    w.spawn = match launch_svc(fx, ctx, s)? {
        Some(e) => match fx.effect(|h, _| Memo::Id(h.services[s].spawn)) {
            Memo::Id(id) => Some((id, e)),
            m => unreachable!("memo out of step: {m:?}"),
        },
        None => None,
    };
    fx.effect(|h, _| {
        h.starting.remove(s);
        Memo::Unit
    });
    Ok(w)
}

/// The readiness check of a [`Waiting`] restart, once no service it needs is in a fault window:
/// true when the service came up. A process that ended while it waited (or a setup that failed
/// then, or a start that waited) is started now, with its readiness check; a process that
/// another fault, the service's restart policy or the heal's restart pass replaced meanwhile is
/// no longer this restart's, and the heal's restart pass looks at the service as at any other.
fn await_waiting(fx: &mut F<'_>, ctx: &Ctx, w: &Waiting, when: &str) -> Step<bool> {
    let s = w.svc.as_str();
    let after = after_text(&w.gone);
    let during = while_text(&w.gone);
    fx.until(|h, _| !h.starting.contains(s))?;
    if let Some((id, e)) = &w.spawn {
        let id = *id;
        let same = fx.effect_bool(|h, _| {
            h.services
                .get(s)
                .is_some_and(|x| x.spawn == id && !x.killed)
        });
        if !same {
            log(
                fx,
                format!("{s} was killed or started again while {during}; its restart has no readiness check {when}"),
            );
            return Ok(true);
        }
        if fx.effect_bool(|h, f| running(h, f, s)) {
            log(
                fx,
                format!("{s}: the readiness check of its restart {when}, after {after}"),
            );
            fx.effect(|h, _| {
                h.starting.insert(s.to_string());
                Memo::Unit
            });
            let up = after_fault(fx, ctx, s, e.clone())?;
            fx.effect(|h, _| {
                h.starting.remove(s);
                Memo::Unit
            });
            return Ok(up);
        }
        log(
            fx,
            format!("{s} exited while {during}; starting it again {when}"),
        );
    } else if fx.effect_bool(|h, f| running(h, f, s)) {
        // Milestone 518: the heal's restart pass started it already
        log(
            fx,
            format!("{s} runs again already {when}; its restart has no readiness check"),
        );
        return Ok(true);
    } else if w.later {
        log(fx, format!("restarting {s} {when}, after {after}"));
    } else {
        log(
            fx,
            format!("{s} did not start while {during}; starting it again {when}"),
        );
    }
    start_svc_with(fx, ctx, s, Policy::AfterFault)
}

/// The windows that a [`Waiting`] restart still waits for: its own service's, and those of the
/// group that restarted with it.
fn wait_blockers(
    fx: &mut F<'_>,
    ctx: &Ctx,
    w: &Waiting,
    win: &Windows,
) -> Step<Vec<(String, Gone)>> {
    let mut group = w.with.clone();
    group.push(w.svc.clone());
    let mut out: Vec<(String, Gone)> = Vec::new();
    for s in std::iter::once(&w.svc).chain(w.with.iter()) {
        let on = if w.wide {
            explains(fx, ctx, s, win, &group)?
        } else {
            blockers(fx, ctx, s, win, &group)?
        };
        for b in on {
            if !out.iter().any(|(n, _)| *n == b.0) {
                out.push(b);
            }
        }
    }
    Ok(out)
}

/// One [`Waiting`] restart at a point where fault windows may have ended: Some(it) while a
/// service it needs is still in a window that ends at a later step or at the heal; else it waits
/// in place for the end of a timed window, and its readiness check runs. A check that fails then
/// is a failed restart, as at the restart's step: a group's members that are down come back
/// together first (Milestone 420), and a restart at the last step of a service with
/// `restart_may_fail` is left to the heal (M136). Milestone 526: a check that fails while another
/// window could explain the failure waits again ([`defer_failed`]). `last`: after the heal's
/// restart pass, when a service still down (`restart_may_fail`) leaves the restart unjudged,
/// which a note says ([`note_unjudged`]).
fn end_wait(
    fx: &mut F<'_>,
    ctx: &Ctx,
    w: Waiting,
    when: &str,
    win: &Windows,
    last: bool,
) -> Step<Option<Waiting>> {
    let on = wait_blockers(fx, ctx, &w, win)?;
    if on.iter().any(|(_, g)| g.at_a_step()) {
        if !last {
            return Ok(Some(w));
        }
        let down = names_of(&on, &[Gone::Down]).join(" ");
        log(
            fx,
            format!(
                "{}: its restart before step {} is not judged: {down} stayed down after the faults",
                w.svc, w.at,
            ),
        );
        note_unjudged(fx, ctx, &w.svc, w.at, "down", &down);
        release(fx, &w.svc);
        return Ok(None);
    }
    if !on.is_empty() {
        // a timed pause or link cut: the timer ends it within the step that it began in or soon
        // after, so the check waits for it here
        let (s, timed) = (w.svc.clone(), on.clone());
        log(
            fx,
            format!(
                "{s}: its readiness check waits until {} (a timed fault)",
                until_text(&s, &timed)
            ),
        );
        fx.until(move |h, _| {
            timed.iter().all(|(n, g)| match g {
                Gone::TimedPause => h.timed.get(n) != Some(&Gone::TimedPause),
                _ => {
                    h.timed.get(n) != Some(&Gone::TimedCut)
                        && h.timed.get(&s) != Some(&Gone::TimedCut)
                }
            })
        })?;
    }
    let steps = ctx.plan.steps;
    let mut up = await_waiting(fx, ctx, &w, when)?;
    if !up && w.why.is_none() {
        if let Some(st) = group_retry(fx, ctx, &w.svc, when)? {
            up = st.iter().any(|(s, u)| *s == w.svc && *u);
        }
    }
    if up {
        release(fx, &w.svc);
        faultlog::record(fx, w.mark, "restart", &w.svc, &faultlog::step(w.at))?;
        return Ok(None);
    }
    // Milestone 526: a window that began meanwhile could explain the failure
    if !last {
        if let Some(again) = defer_failed(fx, ctx, &w.svc, w.at, w.why.as_deref(), win, w.mark)? {
            return Ok(Some(again));
        }
    }
    release(fx, &w.svc);
    let after_faults =
        w.at == steps && ctx.plan.service(&w.svc).is_some_and(|s| s.restart_may_fail);
    if !after_faults {
        let line = restart_failed(fx, &w.svc, w.why.as_deref());
        return die_oracle(fx, line);
    }
    log(
        fx,
        format!(
            "{} restart failed after the last step (restart_may_fail): left to the heal",
            w.svc
        ),
    );
    Ok(None)
}

/// Milestone 526 (tentative number): a restart of `s` before step `at` whose readiness check
/// failed. When a fault window of the schedule could explain the failure ([`explains`]: a
/// service it may need is paused, down or cut off, or a network fault drops packets on its own
/// port), the failure is not judged yet: Some(a [`Waiting`] restart) whose check runs again once
/// the windows end, on the same process while it runs, else on a new one. None when no window
/// explains it: the restart failed, as before. Before, such a run ended in `ERROR <svc> restart
/// failed`, a verdict about hydo's own faults: a check that asks the service's port through
/// hydo's loss on that port, or a server that needs a peer hydo kept down while nothing in the
/// manifest named the peer.
#[allow(clippy::too_many_arguments)]
fn defer_failed(
    fx: &mut F<'_>,
    ctx: &Ctx,
    s: &str,
    at: i64,
    why: Option<&str>,
    win: &Windows,
    mark: faultlog::Mark,
) -> Step<Option<Waiting>> {
    let on: Vec<(String, Gone)> = explains(fx, ctx, s, win, &[])?
        .into_iter()
        .filter(|(_, g)| g.at_a_step())
        .collect();
    if on.is_empty() {
        return Ok(None);
    }
    fx.until(|h, _| !h.starting.contains(s))?;
    // the same process, while it runs and the controller knows its commands' environment
    let me = s.to_string();
    let spawn = match fx.effect(move |h, f| match h.services.get(&me) {
        Some(x) if !x.killed && running(h, f, &me) => match &x.env {
            Some(e) => Memo::Text(serde_json::json!([x.spawn, e]).to_string()),
            None => Memo::Unit,
        },
        _ => Memo::Unit,
    }) {
        Memo::Text(t) => serde_json::from_str::<(u64, Vec<String>)>(&t).ok(),
        _ => None,
    };
    log(
        fx,
        format!(
            "{s}: the readiness check of its restart before step {at} failed while {}; it is not \
             judged until {} (a fault of the schedule could explain the failure)",
            while_text(&on),
            until_text(s, &on)
        ),
    );
    let w = Waiting {
        svc: s.to_string(),
        spawn,
        later: false,
        at,
        why: why.map(str::to_string),
        gone: on,
        with: Vec::new(),
        mark,
        wide: true,
    };
    hold(fx, &w);
    Ok(Some(w))
}

/// The [`Waiting`] restarts at a point where fault windows may have ended, in their order
/// ([`end_wait`]); the ones that still wait stay.
fn end_waits(
    fx: &mut F<'_>,
    ctx: &Ctx,
    waits: &mut Vec<Waiting>,
    when: &str,
    win: &Windows,
    last: bool,
) -> Step<()> {
    let mut keep = Vec::new();
    for w in std::mem::take(waits) {
        if let Some(w) = end_wait(fx, ctx, w, when, win, last)? {
            keep.push(w);
        }
    }
    *waits = keep;
    Ok(())
}

/// A service's setup and its process (the first half of `start_svc`): Some(the environment of
/// its commands) when the process was started, None when setup failed or the spawn was refused.
fn launch_svc(fx: &mut F<'_>, ctx: &Ctx, s: &str) -> Step<Option<Vec<String>>> {
    let l = &ctx.plan.layout;
    let sv = ctx.plan.service(s).expect("a service of the plan");
    let log_file = l.log_of(s);
    // SEAM(NetNamespaces): with network: bridge, setup, the command and the readiness check run
    // in the service's namespace (hydo-init-netns.sh's start_svc puts nsenter into $BB)
    let ns = netns::of(ctx, s);
    // Milestone 238: the commands of the version the service runs now (its own without versions:)
    let version = upgrade::current(fx, ctx, s);
    let (cmd, setup, _) = sv.commands(version.as_deref().unwrap_or(""));
    let again = fx.effect_bool(|h, _| !h.started.insert(s.to_string()));
    if again {
        // `[ -f $L ] && cat $L >> $H/$s.log.old && : > $L` (the spawn below truncates $L)
        let e = env(fx, ctx, &[]);
        run_in(
            fx,
            sh(ctx, format!("{} cat {log_file} >> {log_file}.old", bb(ctx))),
            e,
            None,
            ns.clone(),
        )?;
    }
    let lf = log_file.clone();
    fx.effect(|h, _| {
        h.env.insert("HYDO_SVC".into(), s.to_string());
        h.env.insert("HYDO_LOG".into(), lf);
        Memo::Unit
    });
    // Milestone 238: the commands of a service with versions: see the version they run (its
    // setup, its process and its readiness check; nothing else, and nothing without versions:)
    let vars: Vec<(&str, String)> = version.map(|v| ("HYDO_VERSION", v)).into_iter().collect();
    if !setup.is_empty() {
        let e = env(fx, ctx, &vars);
        let st = spawn_wait_in(
            fx,
            &format!("setup:{s}"),
            netns::in_uts(ctx, s, run_argv(ctx, setup)),
            e,
            &format!("{}/{s}.setup.log", l.dir),
            true,
            ns.clone(),
        )?;
        if st != 0 {
            // AMBIGUOUS: the shell also prints the last 8 lines of the setup log here.
            log(fx, format!("{s} setup FAILED"));
            return Ok(None);
        }
    }
    // AMBIGUOUS: the shell starts the new process at once; the agent refuses a handle whose
    // process has not exited, so the controller waits for the exit of a killed service first.
    fx.until(|h, f| !running(h, f, s))?;
    let e = env(fx, ctx, &vars);
    // Milestone 428: `ulimits:` sets the process's limits before its `exec` ("" without the key)
    let mut argv = sh(ctx, format!(". {}; {}exec {}", l.prelude, sv.ulimits, cmd));
    // Milestone 372: `clock: own` starts the service under hydo-clock, which gives its processes
    // the guest's wall clock plus the offset in their clock file (features/clock.rs)
    if sv.own_clock {
        argv.splice(0..0, clock::own_clock_argv(ctx, s));
    }
    // Milestone 488 (tentative number): in its own UTS namespace, with its own host name
    let argv = netns::in_uts(ctx, s, argv);
    let id = fx.send(netns::put(
        spawn_cmd(s, argv, e.clone(), &log_file, false),
        &ns,
    ))?;
    fx.effect(|h, f| {
        h.services.insert(
            s.to_string(),
            Svc {
                spawn: id,
                killed: false,
                kn: react::kills_of(f, s),
                env: Some(e.clone()),
            },
        );
        Memo::Unit
    });
    if fx.reply(id)?.is_err() {
        log(fx, format!("{s} DIED"));
        return Ok(None);
    }
    Ok(Some(e))
}

/// A started service's readiness check (the second half of `start_svc`), with the environment
/// [`launch_svc`] gave its commands.
fn await_ready(fx: &mut F<'_>, ctx: &Ctx, s: &str, e: Vec<String>) -> Step<bool> {
    let sv = ctx.plan.service(s).expect("a service of the plan");
    let deadline = (sv.timeout.max(0) as u64) * 1000;
    Ok(probe_ready(fx, ctx, s, e, deadline)?.0 == Probed::Up)
}

/// How a readiness check ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probed {
    Up,
    /// The service's process ended during the check.
    Died,
    /// The check did not pass in time (or could not start).
    NotReady,
}

/// A service's readiness check as [`start_all`] makes it (M204): its restart policy
/// (`services[].restart`) is in force from the service's start, as under Docker Compose. When the
/// process ends during the check and the policy restarts it (Docker's decision, as the workload's
/// supervisor makes it: `always` and `unless-stopped` after every exit, `on-failure` after a
/// status that is not 0, at most `<max>` times), it is started again after Docker's delay (100 ms,
/// doubled after each restart up to 60 s) and checked again. The restarts share the check's time
/// limit: each try of a check counts one second and each delay its milliseconds. A service
/// without a policy, or one that does not end during its check, gets [`await_ready`]'s commands,
/// command for command.
fn await_ready_starting(fx: &mut F<'_>, ctx: &Ctx, s: &str, e: Vec<String>) -> Step<bool> {
    let sv = ctx.plan.service(s).expect("a service of the plan");
    let pol = sv.restart;
    if !pol.restarts() {
        return await_ready(fx, ctx, s, e);
    }
    let name = pol.name();
    let budget = (sv.timeout.max(0) as u64) * 1000;
    let (mut used, mut delay, mut count, mut e) = (0u64, 0u64, 0u64, e);
    loop {
        let (r, tries) = probe_ready(fx, ctx, s, e.clone(), budget.saturating_sub(used))?;
        if r != Probed::Died {
            return Ok(r == Probed::Up);
        }
        used += tries.max(1) * 1000;
        let status = exit_status(fx, s)?;
        let again = policy_restarts(pol, status, count);
        if !again {
            log(
                fx,
                format!("{s} exited (status {status}) while it started; not restarted (restart: {name})"),
            );
            return Ok(false);
        }
        delay = if delay == 0 {
            restart::FIRST_MS
        } else {
            (delay * 2).min(restart::MAX_MS)
        };
        used += delay;
        if used >= budget {
            log(
                fx,
                format!("{s} exited (status {status}) while it started; no time left of its {}s readiness limit for a restart (restart: {name})", sv.timeout),
            );
            return Ok(false);
        }
        log(
            fx,
            format!(
                "{s} exited (status {status}) while it started; restarting it in {delay} ms (restart: {name})"
            ),
        );
        let env = self::env(fx, ctx, &[]);
        run(fx, vec![bb(ctx), "sleep".into(), secs(delay, 3)], env, None)?;
        count += 1;
        log(
            fx,
            format!("restarting {s} (restart: {name}, restart {count} while it started)"),
        );
        match launch_svc(fx, ctx, s)? {
            Some(n) => e = n,
            None => return Ok(false),
        }
    }
}

/// The exit status of the service's current process, once it has ended (127: its start was
/// refused, the shell's "not found").
fn exit_status(fx: &mut F<'_>, s: &str) -> Step<u32> {
    fx.until(|h, f| {
        h.services.get(s).is_some_and(|v| {
            f.exits.contains_key(&v.spawn) || matches!(f.replies.get(&v.spawn), Some(Err(_)))
        })
    })?;
    Ok(
        match fx.effect(|h, f| {
            let id = h.services[s].spawn;
            Memo::Text(
                f.exits
                    .get(&id)
                    .map(|x| x.status)
                    .unwrap_or(127)
                    .to_string(),
            )
        }) {
            Memo::Text(t) => t.parse::<u32>().unwrap_or(127),
            m => unreachable!("memo out of step: {m:?}"),
        },
    )
}

/// Docker's decision (moby `restartmanager`): whether `pol` starts a process again that ended
/// with `status`, after `count` restarts.
fn policy_restarts(pol: hydo_manifest::Restart, status: u32, count: u64) -> bool {
    match pol {
        hydo_manifest::Restart::No => false,
        hydo_manifest::Restart::Always | hydo_manifest::Restart::UnlessStopped => true,
        hydo_manifest::Restart::OnFailure { max } => status != 0 && (max == 0 || count < max),
    }
}

/// Milestone 413: the readiness check of a restart before a step after a fault (`K=`, `L=`,
/// `G=`; [`Policy::AfterFault`]). The n8n onboarding: a power loss of n8n while PostgreSQL was
/// killed, n8n started again before PostgreSQL's restart, found no database and exited, and the
/// run ended `ERROR n8n restart failed`; under Docker, `restart: always` starts n8n again until
/// the database answers. Now a process that ends during this check and that its policy restarts
/// (Docker's decision, [`policy_restarts`]) is left to the service's supervisor
/// (`schedule/restart.rs`), which starts it again after Docker's delays while the steps go on,
/// and the restart counts as made. The fault's later restarts (PostgreSQL's) are then reached. A
/// service without a policy, a check that ends otherwise, or a policy that does not restart the
/// process, ends as before (a failed restart). Without a running supervisor (none in a reboot's
/// boot, or after a power cut) the policy restarts it in place, as at the boot.
///
/// Milestone 529 (tentative number): the check is [`restart_check`]: short at first while a
/// fault window could explain a failure, and longer under a delay fault on a path it needs.
fn after_fault(fx: &mut F<'_>, ctx: &Ctx, s: &str, e: Vec<String>) -> Step<bool> {
    let sv = ctx.plan.service(s).expect("a service of the plan");
    let pol = sv.restart;
    let deadline = (sv.timeout.max(0) as u64) * 1000;
    if !pol.restarts() {
        return Ok(restart_check(fx, ctx, s, e, deadline)? == Probed::Up);
    }
    if !restart::watching(fx) {
        return await_ready_starting(fx, ctx, s, e);
    }
    let r = restart_check(fx, ctx, s, e, deadline)?;
    if r != Probed::Died {
        return Ok(r == Probed::Up);
    }
    let status = exit_status(fx, s)?;
    let name = pol.name();
    if !policy_restarts(pol, status, 0) {
        log(
            fx,
            format!(
                "{s} exited (status {status}) while it restarted; not restarted (restart: {name})"
            ),
        );
        return Ok(false);
    }
    log(
        fx,
        format!("{s} exited (status {status}) while it restarted; its restart policy starts it again (restart: {name})"),
    );
    Ok(true)
}

/// One readiness check of a started service within `deadline_ms`: how it ended, and its tries.
/// The variable that marks a readiness check (Milestone 431, `guest.ready_as_user`): the
/// check's service, whose `hydo-oci` helper then runs the check's commands as its user.
const PROBE_VAR: &str = "HYDO_PROBE";

fn probe_ready(
    fx: &mut F<'_>,
    ctx: &Ctx,
    s: &str,
    e: Vec<String>,
    deadline_ms: u64,
) -> Step<(Probed, u64)> {
    let sv = ctx.plan.service(s).expect("a service of the plan");
    if sv.ready_more <= 0 {
        let (r, tries, _) = probe_once(fx, ctx, s, e, deadline_ms, true)?;
        return Ok((r, tries));
    }
    // Milestone 437 (tentative number), `ready_while_output:`: a first start whose migrations
    // outlive the limit still writes its output, so the check goes on a minute at a time while
    // the output grows (Twenty's server needed 194 polls of the Compose healthcheck's 160)
    let mut size = output_size(fx, ctx, s)?;
    let (mut r, mut tries, mut deadline) = probe_once(fx, ctx, s, e.clone(), deadline_ms, false)?;
    let mut more = 0i64;
    while deadline && more < sv.ready_more {
        let now = output_size(fx, ctx, s)?;
        if now <= size {
            break;
        }
        let step = 60.min(sv.ready_more - more);
        log(
            fx,
            format!(
                "{s} not ready after {}s, but its output grew from {size} to {now} bytes: its readiness check goes on for {step}s more (ready_while_output: {})",
                sv.timeout + more,
                sv.ready_more
            ),
        );
        size = now;
        more += step;
        let (r2, t2, d2) = probe_once(fx, ctx, s, e.clone(), step as u64 * 1000, false)?;
        r = r2;
        tries += t2;
        deadline = d2;
    }
    if r == Probed::NotReady {
        log(fx, format!("{s} NOT ready after {}s", sv.timeout + more));
    }
    Ok((r, tries))
}

/// The size of a service's output file in bytes (0 when it cannot be read).
fn output_size(fx: &mut F<'_>, ctx: &Ctx, s: &str) -> Step<u64> {
    let argv = vec![
        bb(ctx),
        "stat".into(),
        "-c".into(),
        "%s".into(),
        ctx.plan.layout.log_of(s),
    ];
    let env = self::env(fx, ctx, &[]);
    let r = run(fx, argv, env, Some(64))?;
    Ok(if r.status == 0 {
        r.out.trim().parse().unwrap_or(0)
    } else {
        0
    })
}

/// One readiness probe within `deadline_ms`: how it ended, its tries, and whether it ended at
/// its deadline. `say` logs a check that did not pass.
fn probe_once(
    fx: &mut F<'_>,
    ctx: &Ctx,
    s: &str,
    e: Vec<String>,
    deadline_ms: u64,
    say: bool,
) -> Step<(Probed, u64, bool)> {
    let sv = ctx.plan.service(s).expect("a service of the plan");
    let ns = netns::of(ctx, s);
    let version = upgrade::current(fx, ctx, s);
    let (_, _, ready) = sv.commands(version.as_deref().unwrap_or(""));
    // Milestone 431 (`guest.ready_as_user`): the service's hydo-oci helper runs the check's
    // commands in its root as the service's user, as Docker runs a healthcheck
    let marked;
    let ready = if ctx.plan.ready_as_user == Some(true) {
        marked = format!("export {PROBE_VAR}={s}; {ready}");
        marked.as_str()
    } else {
        ready
    };
    // the readiness loop: `ready` once a second, at most `timeout` times, while the service
    // lives (AMBIGUOUS: the shell starts poll k one second after poll k-1 ENDED; the agent at k
    // seconds after the start, or when poll k-1 ended if later)
    let pid = fx.send(Command::Probe(Probe {
        argv: netns::in_uts(ctx, s, run_argv(ctx, ready)),
        env: Some(e),
        cwd: None,
        uid: None,
        gid: None,
        netns: ns,
        every_ms: 1000,
        deadline_ms,
        alive: Some(s.to_string()),
    }))?;
    if fx.reply(pid)?.is_err() {
        if say {
            log(fx, format!("{s} NOT ready after {}s", sv.timeout));
        }
        return Ok((Probed::NotReady, 0, false));
    }
    // Milestone 263: in a reboot's or a recovery's boot, a reboot the guest asks for ends the
    // wait (start_all then takes the reboot, reboot::instead_of_failed_start)
    if ctx.plan.reboot
        && matches!(
            ctx.conv,
            Conversation::Reboot(_) | Conversation::Recovery { .. }
        )
    {
        fx.until(|_, f| f.probes.contains_key(&pid) || !f.reboots.is_empty())?;
        if !fx.effect_bool(|_, f| f.probes.contains_key(&pid)) {
            log(
                fx,
                format!("{s}: a reboot the guest asked for ended its readiness check"),
            );
            return Ok((Probed::NotReady, 0, false));
        }
    }
    let p = fx.probe_done(pid)?;
    let tries = p.tries;
    match p.why {
        ProbeEnd::Ok => {
            // AMBIGUOUS: the shell also prints its uptime here; the host has no such clock.
            log(
                fx,
                format!("{s} ready after {} polls", p.tries.saturating_sub(1)),
            );
            Ok((Probed::Up, tries, false))
        }
        ProbeEnd::Died => {
            log(fx, format!("{s} DIED"));
            Ok((Probed::Died, tries, false))
        }
        ProbeEnd::Deadline => {
            if say {
                log(fx, format!("{s} NOT ready after {}s", sv.timeout));
            }
            Ok((Probed::NotReady, tries, true))
        }
    }
}

fn start_all(fx: &mut F<'_>, ctx: &Ctx, verdict: &str, recovery: bool) -> Step<()> {
    fakes::start_all(fx, ctx)?; // SEAM(Fakes): the world starts before the services
                                // SEAM(Liveness): the recovery boot reaches both anchors before its services start
    liveness::before_start_all(fx, ctx, recovery)?;
    // In the start order, each service waits until every service before it is ready, unless it
    // says `start_after: started`. A run of services joined that way (the one before each such
    // service, and each of them) is started first and their readiness checks run afterwards in
    // the start order: before the next service that waits for readiness, and at the latest
    // before this function returns, so every service is ready before provisioning or the
    // workload. Without `start_after: started` every service is started and checked in turn,
    // command for command as before Milestone 202.
    let list: Vec<&PlanService> = ctx
        .plan
        .services
        .iter()
        .filter(|s| !recovery || s.recovery)
        .collect();
    let mut pending: Vec<(String, Vec<String>)> = Vec::new();
    for (i, s) in list.iter().enumerate() {
        if !s.start_after_started {
            await_launched(fx, ctx, verdict, &mut pending)?;
        }
        if !pending.is_empty() || list.get(i + 1).is_some_and(|n| n.start_after_started) {
            // Milestone 556 (tentative number): from the fingerprint epoch 12 each service of the
            // run starts a moment after the one before it, as Docker starts containers in turn
            if ctx.plan.start_settle && !pending.is_empty() {
                let env = self::env(fx, ctx, &[]);
                run(
                    fx,
                    vec![
                        bb(ctx),
                        "sleep".into(),
                        secs(hydo_image::START_SETTLE_MS, 3),
                    ],
                    env,
                    None,
                )?;
            }
            match launch_tracked(fx, ctx, &s.name)? {
                Some(e) => pending.push((s.name.clone(), e)),
                None => {
                    return reboot::instead_of_failed_start(
                        fx,
                        ctx,
                        format!("{verdict} ({})", s.name),
                    )
                }
            }
        } else if !start_svc_with(fx, ctx, &s.name, Policy::InPlace)? {
            return reboot::instead_of_failed_start(fx, ctx, format!("{verdict} ({})", s.name));
        }
    }
    await_launched(fx, ctx, verdict, &mut pending)
}

/// The heal's restart pass: every dead service is started again; one that does not come back
/// ends the run with `verdict (<service>)`, unless it has `restart_may_fail: true` (M136) and
/// `may_fail` allows it: then it stays down, a line says so, and its name is returned.
fn restart_dead(fx: &mut F<'_>, ctx: &Ctx, verdict: &str, may_fail: bool) -> Step<Vec<String>> {
    fakes::restart_dead(fx, ctx)?; // SEAM(Fakes): the protocol faults healed, once
    freeze::heal(fx, ctx)?; // SEAM(Freeze): fc_heal, after the fakes heal (only its first call acts)
                            // AMBIGUOUS: the shell's `kill -0` may still see a process it just killed (a zombie not yet
                            // reaped). The controller first waits until every service it killed has reported its exit,
                            // so a killed service always counts as down here.
    fx.until(|h, f| {
        h.services.values().filter(|s| s.killed).all(|s| {
            f.exits.contains_key(&s.spawn) || matches!(f.replies.get(&s.spawn), Some(Err(_)))
        })
    })?;
    let mut down = Vec::new();
    // Milestone 374: the members of a group with `restart: together` that are down here start
    // together, before the other services are looked at; without the key nothing changes
    let mut ups: Vec<(String, bool)> = Vec::new();
    for g in ctx.plan.groups.iter().filter(|g| g.together) {
        let mut gdown = Vec::new();
        for m in &g.services {
            if ups.iter().any(|(s, _)| s == m) {
                continue;
            }
            fx.until(|h, _| !h.starting.contains(m))?;
            if !fx.effect_bool(|h, f| running(h, f, m)) {
                gdown.push(m.clone());
            }
        }
        if gdown.len() > 1 {
            let m = faultlog::mark(fx)?;
            let started = start_together(fx, ctx, &gdown, "after the faults")?;
            for (svc, _) in started.iter().filter(|(_, up)| *up) {
                faultlog::record(fx, m, "restart", svc, &faultlog::place("at the end"))?;
            }
            ups.extend(started);
        }
    }
    for s in &ctx.plan.services {
        let started = ups.iter().find(|(n, _)| *n == s.name).map(|(_, up)| *up);
        let up = match started {
            Some(up) => up,
            None => {
                // a restart policy's restart in progress ends first (M134; never waits without
                // a policy)
                fx.until(|h, _| !h.starting.contains(&s.name))?;
                let alive = fx.effect_bool(|h, f| running(h, f, &s.name));
                if alive {
                    continue;
                }
                log(fx, format!("{} is down; restarting it", s.name));
                // Milestone 413: with the restart policy in force, as at the boot
                let m = faultlog::mark(fx)?;
                let mut up = start_svc_with(fx, ctx, &s.name, Policy::InPlace)?;
                // Milestone 420: a group's member that waits for its peers, which are down too
                if !up {
                    if let Some(st) = group_retry(fx, ctx, &s.name, "after the faults")? {
                        up = st.iter().any(|(n, u)| *n == s.name && *u);
                        ups.extend(st);
                    }
                }
                if up {
                    let at = faultlog::place("at the end");
                    faultlog::record(fx, m, "restart", &s.name, &at)?;
                }
                up
            }
        };
        if !up {
            if ctx.run.no_faults {
                // open item 86: nothing stopped it, so it stopped on its own; the checks still
                // run, and the verdict names it (stopped_without_faults)
                log(
                    fx,
                    format!(
                        "{} stopped in a run without faults and did not come back: no workload retry",
                        s.name
                    ),
                );
                down.push(s.name.clone());
                continue;
            }
            if may_fail && s.restart_may_fail {
                log(
                    fx,
                    format!(
                        "{} did not come back after the faults (restart_may_fail): no workload retry; a power cut's recovery boot gives the verdict, else ERROR",
                        s.name
                    ),
                );
                down.push(s.name.clone());
                continue;
            }
            return die_oracle(fx, format!("{verdict} ({})", s.name));
        }
    }
    Ok(down)
}

/// Send a signal to a service's whole tree; the answer is ignored (`kill ... 2>/dev/null`).
fn svc_sig(fx: &mut F<'_>, s: &str, sig: Sig) -> Step<()> {
    post(fx, signal_cmd(s, sig))?;
    if sig == Sig::Kill {
        fx.effect(|h, _| {
            if let Some(v) = h.services.get_mut(s) {
                v.killed = true;
            }
            Memo::Unit
        });
    }
    Ok(())
}

/// How much of a failing check's output [`check_output`] keeps: its last lines, each cut to
/// [`CHECK_OUT_LINE`] bytes, at most [`CHECK_OUT_BYTES`] in all (Milestone 225).
pub const CHECK_OUT_LINES: usize = 20;
pub const CHECK_OUT_LINE: usize = 300;
pub const CHECK_OUT_BYTES: usize = 2000;
/// The note that carries a failing check's output (Milestone 225).
pub const CHECK_OUT_PREFIX: &str = "HYDO-CHECK-OUT";

/// A failing check's output beyond its last line, bounded: one `HYDO-CHECK-OUT {"id":...,
/// "lines":[...],"omitted":n}` note, the first time the check `id` fails in this conversation
/// (Milestone 225). The verdict and the HYDO-ASSERT record keep only the last line; the note
/// gives `result.json` (`findings[].details.output`) and `hydo report` the lines before it.
/// A note is for people: no control transcript's hash and no fingerprint covers it, so a run
/// stays the run it was. Nothing is written for an output of one line, or of none.
fn check_output(fx: &mut F<'_>, id: &str, out: &str) {
    if let Some(n) = check_output_note(id, out) {
        let mark = format!("check-out.{id}");
        if fx.effect_bool(|h, _| h.marks.insert(mark)) {
            fx.note(n);
        }
    }
}

/// The note of [`check_output`] (None for an output of fewer than two lines).
pub fn check_output_note(id: &str, out: &str) -> Option<String> {
    let ls: Vec<&str> = lines(out)
        .into_iter()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("HYDO-ASSERT"))
        .collect();
    if ls.len() < 2 {
        return None;
    }
    let (kept, omitted) = bounded_tail(&ls);
    let v = serde_json::json!({"id": id, "lines": kept, "omitted": omitted});
    Some(format!("{CHECK_OUT_PREFIX} {v}"))
}

/// The note that carries a failing workload command's output (Milestone 348).
pub const CMD_OUT_PREFIX: &str = "HYDO-CMD-OUT";

/// A composed workload command that ended with an exit status other than 0 and 100: the last
/// lines of its output, bounded as a failing check's are, in one `HYDO-CMD-OUT {"id":...,
/// "entry":...,"rc":...,"lines":[...],"omitted":n}` note, the first time the command `id` fails
/// in this conversation (Milestone 348). The output stays in the guest's
/// `/tmp/hydo/compose/log.<entry>`, so before the note a run's directory showed no word of why a
/// command failed (open items 157 and 170). A violation (exit 100) gets [`check_output`]'s note of
/// its finding `compose.<id>.no_violation` instead. No transcript's hash and no fingerprint
/// covers a note.
fn cmd_output(fx: &mut F<'_>, id: &str, entry: i64, rc: u32, out: &str) {
    if let Some(n) = cmd_output_note(id, entry, rc, out) {
        let mark = format!("cmd-out.{id}");
        if fx.effect_bool(|h, _| h.marks.insert(mark)) {
            fx.note(n);
        }
    }
}

/// The note of [`cmd_output`] (None for an output without a line).
pub fn cmd_output_note(id: &str, entry: i64, rc: u32, out: &str) -> Option<String> {
    let ls: Vec<&str> = lines(out)
        .into_iter()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("HYDO-ASSERT"))
        .collect();
    if ls.is_empty() {
        return None;
    }
    let (kept, omitted) = bounded_tail(&ls);
    let v =
        serde_json::json!({"id": id, "entry": entry, "rc": rc, "lines": kept, "omitted": omitted});
    Some(format!("{CMD_OUT_PREFIX} {v}"))
}

/// The last lines of `ls` that [`check_output_note`] keeps, and how many it leaves out.
fn bounded_tail(ls: &[&str]) -> (Vec<String>, usize) {
    let mut kept: Vec<String> = Vec::new();
    let mut bytes = 0;
    for l in ls.iter().rev().take(CHECK_OUT_LINES) {
        let l = cut_line(l, CHECK_OUT_LINE);
        if bytes + l.len() > CHECK_OUT_BYTES {
            break;
        }
        bytes += l.len();
        kept.push(l);
    }
    kept.reverse();
    let omitted = ls.len() - kept.len();
    (kept, omitted)
}

/// At most `n` bytes of `s`, on a character boundary, with `...` when cut.
fn cut_line(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut i = n.saturating_sub(3);
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    format!("{}...", &s[..i])
}

/// assert_once: one HYDO-ASSERT record per (invariant, outcome).
fn assert_once(fx: &mut F<'_>, ctx: &Ctx, i: usize, ok: bool, details: &str) {
    let inv = &ctx.plan.invariants[i];
    let key = inv.key.clone();
    if fx.effect_bool(|h, _| h.asserted.insert((key, ok))) {
        // SEAM(ErrorLogs): held back while final_verdict's output goes after the error records
        errlog::assert_line(fx, format!(
            "HYDO-ASSERT {{\"t\":\"{}\",\"id\":\"{}\",\"ok\":{ok},\"msg\":\"{}\",\"details\":{{\"out\":\"{}\"}}}}",
            inv.kind,
            inv.id,
            jesc(&inv.msg),
            jesc(details)
        ));
    }
}

/// eval_inv: 0 holds, 1 violated, 2 could not be evaluated; also its output.
fn eval_inv(fx: &mut F<'_>, ctx: &Ctx, i: usize) -> Step<(u32, String)> {
    let exports = fx.shared.env.clone();
    let key = format!("inv:{i:04}");
    let what = format!("the check `{}`", ctx.plan.invariants[i].id);
    doing(fx, &key, what);
    let r = eval_inv_with(fx, ctx, i, &exports);
    if r.is_ok() {
        done_doing(fx, &key);
    }
    r
}

/// Milestone 328: `key` runs now ([`budget_verdict`]).
fn doing(fx: &mut F<'_>, key: &str, what: String) {
    fx.effect(|h, _| {
        h.doing.insert(
            key.to_string(),
            Doing {
                what,
                ..Doing::default()
            },
        );
        Memo::Unit
    });
}

/// Milestone 328: `key` ended.
fn done_doing(fx: &mut F<'_>, key: &str) {
    fx.effect(|h, _| {
        h.doing.remove(key);
        Memo::Unit
    });
}

/// eval_inv with the exports of the shell process that runs it (a periodic checker's are those
/// of its fork).
fn eval_inv_with(
    fx: &mut F<'_>,
    ctx: &Ctx,
    i: usize,
    exports: &BTreeMap<String, String>,
) -> Step<(u32, String)> {
    let inv = &ctx.plan.invariants[i];
    let e = env_with(ctx, exports, &[]);
    // `RUN cmd > $H/inv.$i.out 2>&1`; the output is kept host-side (AMBIGUOUS: an output longer
    // than 3,000 bytes is cut to its first 3,000 here; the shell's file keeps all of it)
    // SEAM(Composer): compose.sh verdict | end IDX | check IDX
    let r = match composer::eval(fx, ctx, &inv.cmd, exports)? {
        Some(r) => r,
        None => {
            // busybox ash's line after the check, when a signal ended it, goes into the same file
            // (the shell redirected its own error output there before it forked: busybox.rs)
            let r = run(fx, run_argv(ctx, &inv.cmd), e, Some(CHUNK as u32))?;
            Ran {
                out: busybox::with_signal_line(r.out, r.sig),
                ..r
            }
        }
    };
    let key = inv.key.clone();
    let out = r.out.clone();
    fx.effect(|h, _| {
        h.last_out.insert(key, out);
        Memo::Unit
    });
    let d = inv_detail(&r.out);
    match r.status {
        0 => {
            assert_once(fx, ctx, i, true, &d);
            Ok((0, r.out))
        }
        2 => Ok((2, r.out)),
        _ => {
            assert_once(fx, ctx, i, false, &d);
            check_output(fx, &inv.id, &r.out);
            let key = inv.key.clone();
            fx.effect(|h, _| {
                if h.violated.is_none() {
                    h.violated = Some(key);
                }
                Memo::Unit
            });
            Ok((1, r.out))
        }
    }
}

/// `after: commands` (Milestone 225): the `eventually` commands as invariants, in manifest
/// order, before the eventually checks anchored at `commands` start; final_verdict then keeps
/// their results instead of running them again.
fn early_commands(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    for (i, inv) in ctx.plan.invariants.iter().enumerate() {
        if !inv.final_ || !composer::is_eventually_cmd(ctx, &inv.cmd) {
            continue;
        }
        let r = eval_inv(fx, ctx, i)?;
        fx.effect(|h, _| {
            h.early.insert(i, r);
            Memo::Unit
        });
    }
    Ok(())
}

/// periodic_loop: every `every` seconds of guest time while the workload runs, with the
/// environment of the moment start_periodic forked it (`exports`).
fn periodic_loop(
    fx: &mut F<'_>,
    ctx: &Ctx,
    i: usize,
    exports: &BTreeMap<String, String>,
) -> Step<()> {
    let every = ctx.plan.invariants[i].every.clone();
    loop {
        let e = env_with(ctx, exports, &[]);
        run(fx, vec![bb(ctx), "sleep".into(), every.clone()], e, None)?;
        eval_inv_with(fx, ctx, i, exports)?;
    }
}

fn start_periodic(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    let mut ts = Vec::new();
    // `periodic_loop $i &`: the subshell keeps the environment of this moment (a later K=
    // restart's start_svc, or freeze's export of XTABLES_LOCKFILE, does not reach it)
    let exports = fx.shared.env.clone();
    for (i, inv) in ctx.plan.invariants.iter().enumerate() {
        if inv.every.is_empty() {
            continue;
        }
        ts.push(fx.start(Part::Every(i, exports.clone()))? as u64);
    }
    fx.effect(|h, _| {
        h.periodic.extend(ts);
        Memo::Unit
    });
    // SEAM(Liveness): the `start` anchor (hydo-init-history.sh wraps liveness's start_periodic)
    liveness::after_start_periodic(fx, ctx)?;
    history::declare(fx, ctx); // SEAM(History): the HYDO-CHECK lines
    Ok(())
}

/// stop_periodic: the checkers stop (an evaluation the host has already seen still counts).
fn stop_periodic(fx: &mut F<'_>) {
    let ts = fx.effect_text(|h, _| {
        h.periodic
            .iter()
            .map(|t| t.to_string())
            .collect::<Vec<_>>()
            .join(",")
    });
    for t in ts.split(',').filter(|t| !t.is_empty()) {
        fx.cancel(t.parse().expect("a thread number"));
    }
}

/// final_verdict: every `final` invariant in manifest order, then one HYDO-ORACLE line.
fn final_verdict(fx: &mut F<'_>, ctx: &Ctx) -> Step<String> {
    fakes::final_verdict(fx, ctx)?; // SEAM(Fakes): what the outside world saw
    let mut nheld = 0;
    let mut first = String::new();
    for (i, inv) in ctx.plan.invariants.iter().enumerate() {
        if !inv.final_ {
            continue;
        }
        // an eventually command that ran before the checks anchored at `commands` keeps its result
        let (rc, out) = match fx.shared.early.get(&i).cloned() {
            Some(r) => r,
            None => eval_inv(fx, ctx, i)?,
        };
        match rc {
            0 => {
                nheld += 1;
                if first.is_empty() {
                    first = format!("{}: {}", inv.id, inv_detail(&out));
                }
            }
            2 => {
                let line = format!(
                    "HYDO-ORACLE: ERROR invariant {} could not be evaluated: {}",
                    inv.id,
                    inv_detail(&out)
                );
                fx.effect(|h, _| {
                    if h.violated.is_none() {
                        h.error = Some(line);
                    }
                    Memo::Unit
                });
            }
            _ => {}
        }
    }
    Ok(fx.effect_text(|h, _| {
        if let Some(v) = &h.violated {
            let id = h
                .ctx
                .plan
                .invariants
                .iter()
                .find(|x| x.key == *v)
                .map(|x| x.id.clone())
                .unwrap_or_default();
            let out = h.last_out.get(v).cloned().unwrap_or_default();
            format!("HYDO-ORACLE: VIOLATION [{id}] {}", inv_detail(&out))
        } else if let Some(e) = &h.error {
            e.clone()
        } else if let Some(e) = &h.no_primary {
            e.clone()
        } else {
            format!("HYDO-ORACLE: OK invariants={nheld} held ({first})")
        }
    }))
}

/// finish: the final invariants, the verdict, the end of the conversation.
fn finish(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    // SEAM(History): the final: read-backs (history's finish wraps liveness's)
    history::finals(fx, ctx)?;
    // SEAM(Liveness): every eventually invariant is resolved first
    liveness::before_finish(fx, ctx)?;
    let v = errlog::final_verdict(fx, ctx)?; // SEAM(ErrorLogs): wraps final_verdict
    fx.report(v.clone());
    // perf: (Milestone 237): the workload's own numbers ($HYDO_PERF), once the verdict is decided
    perf::report(fx, ctx)?;
    // HYDO_COST: the counters once the verdict is decided, so the probe changes no verdict and
    // nothing before it (the workload's fingerprint stays the run's without the probe)
    cost::probe(fx, ctx, "final", false)?;
    // compare: (Milestone 298): each service's stored state, after the verdict and the counters
    dump::collect(fx, ctx)?;
    // Milestone 428: the ends of the services' logs after a verdict that is not OK
    violation_logs(fx, ctx, &v)?;
    // browser.explore.film: full (Milestone 399): in the recovery boot of a failed run, the app's
    // pages after the restart, as frames, before they are copied
    if matches!(ctx.conv, Conversation::Recovery { .. }) {
        screens::show(fx, ctx, &v)?;
    }
    // browser: (Milestone 254): the pages' screenshots, last, so that their reads change
    // neither the verdict nor the counters
    screens::collect(fx, ctx, screens::At::Verdict(&v))?;
    fx.settle()?;
    fx.end(Ending::Verdict(v))
}

/// step_range: workload steps [a, b), one call bounded by workload.timeout.
fn step_range(fx: &mut F<'_>, ctx: &Ctx, a: i64, b: i64) -> Step<()> {
    // Milestone 340: a range starts here (an effect of the host state only, recorded once)
    fx.effect(|h, _| {
        h.ranges += 1;
        Memo::Unit
    });
    // SEAM(ErrorLogs): el_mark <first step>, once around the fakes' split
    errlog::mark(fx, ctx, &a.to_string())?;
    // SEAM(Fakes): split at the H= windows' boundaries, switching the rules there; each piece
    // goes through the wrappers spliced before hydo-init-fakes.sh (freeze's)
    if let Some(r) = fakes::step_range(fx, ctx, a, b, step_range_fc) {
        return r;
    }
    step_range_fc(fx, ctx, a, b)
}

/// hydo-init-freeze.sh's step_range around hydo-init.sh's own.
fn step_range_fc(fx: &mut F<'_>, ctx: &Ctx, a: i64, b: i64) -> Step<()> {
    if ctx.plan.freeze {
        // SEAM(Freeze): the declaration, the arming
        return freeze::step_range(fx, ctx, a, b);
    }
    step_range_core(fx, ctx, a, b)
}

/// hydo-init.sh's own step_range.
fn step_range_core(fx: &mut F<'_>, ctx: &Ctx, a: i64, b: i64) -> Step<()> {
    if a < b {
        step_range_run(fx, ctx, a, b)?;
    }
    // SEAM(Liveness): the `heal` anchor after the last step (also for an empty range)
    liveness::after_step_range(fx, ctx, b)
}

fn step_range_run(fx: &mut F<'_>, ctx: &Ctx, a: i64, b: i64) -> Step<()> {
    // Milestone 328: what a run that the engine ends here names
    let what = if b - a == 1 {
        format!("the workload's step {a}")
    } else {
        format!("the workload's steps {a} to {}", b - 1)
    };
    doing(fx, "workload", what);
    let r = step_range_run_in(fx, ctx, a, b);
    if r.is_ok() {
        done_doing(fx, "workload");
    }
    r
}

fn step_range_run_in(fx: &mut F<'_>, ctx: &Ctx, a: i64, b: i64) -> Step<()> {
    // a plan of only checks or regressions keeps the manifest's workload (until 2026-11-08 the
    // composer's empty rounds ran instead, and every check passed)
    let st = if ctx.plan.composed() {
        // SEAM(Composer): compose.sh step FROM TO; Milestone 422: its wait also ends at a
        // reaction's power cut
        match composer::step(fx, ctx, a, b)? {
            Some(st) => st,
            None => return Ok(()),
        }
    } else if ctx.plan.reboot {
        // Milestone 263: one call per step; a reboot the guest asks for ends the boot
        return reboot::steps(fx, ctx, a, b);
    } else if !ctx.run.a.is_empty() {
        // M139: the wait also ends at a reaction's power cut
        match react::workload(fx, ctx, a, b)? {
            Some(st) => st,
            None => return Ok(()),
        }
    } else if let Some(p) = &ctx.plan.perf {
        perf::steps(fx, ctx, p, a, b)? // perf: (Milestone 237): one marked call per step
    } else {
        let extra = workload_extra(fx, ctx, a, b)?;
        let e = env(fx, ctx, &extra);
        spawn_wait(
            fx,
            "workload",
            timeout_argv(ctx, &ctx.plan.workload_run),
            e,
            &format!("{}/workload.log", ctx.plan.layout.dir),
            true,
        )?
    };
    if st == 143 {
        log(
            fx,
            format!(
                "workload steps {a}..{} TIMED OUT after {}s (killed)",
                b - 1,
                ctx.plan.workload_timeout
            ),
        );
    }
    log(fx, format!("workload steps {a}..{} rc={st}", b - 1));
    // Milestone 313 (docs/design/block-faults.md): with a disk request that never completes, a
    // workload that times out waited on the disk. A process in such a wait does not end on
    // SIGKILL, and a check that reads the same data would wait too, so the run ends here.
    if st == 143 {
        if let Some(k) = ctx.run.hang {
            return die_oracle(
                fx,
                format!(
                    "HYDO-ORACLE: VIOLATION [disk.hang] workload steps {a}..{} did not end within \
                     their timeout of {}s, and the data disk never answers its request {k} \
                     (hang={k}): the system waited on the disk without a deadline of its own",
                    b - 1,
                    ctx.plan.workload_timeout
                ),
            );
        }
    }
    Ok(())
}

/// Milestone 270: a recording replay's script, written once before the walk's first step range.
/// The walker of a schedule with `rec` repeats these actions instead of choosing them again. A
/// run without `rec`, or without a script from the host, sends nothing more than before.
/// The environment of a workload call over steps `a..b`: `HYDO_FROM` and `HYDO_TO`, and for a
/// walk the schedule's walk and guest part, after the script of a recording replay is in place.
/// Milestone 390: a run with a reaction (`A=`) gave its call the first two only, so its walk
/// walked seed 0 and printed none of the walk's records that the reaction waits for.
fn workload_extra(fx: &mut F<'_>, ctx: &Ctx, a: i64, b: i64) -> Step<Vec<(&'static str, String)>> {
    let mut extra = vec![("HYDO_FROM", a.to_string()), ("HYDO_TO", b.to_string())];
    if ctx.plan.walk {
        walk_script(fx, ctx)?;
        // Milestone 258: the walker reads the walk and writes repro.spec.ts from the schedule
        extra.push(("HYDO_WALK", ctx.run.walk.clone().unwrap_or_default()));
        extra.push(("HYDO_GUEST", ctx.run.guest_text.clone()));
    }
    Ok(extra)
}

fn walk_script(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    let Some(text) = ctx.plan.walk_script.as_deref().filter(|_| ctx.run.walk_rec) else {
        return Ok(());
    };
    if !fx.effect_bool(|h, _| h.marks.insert("walk.script".into())) {
        return Ok(());
    }
    let file = hydo_manifest::browser::WALK_SCRIPT;
    let parts = walk_script_chunks(text);
    post(fx, write_cmd(file, &parts[0], false))?;
    for p in &parts[1..] {
        post(fx, write_cmd(file, p, true))?;
    }
    Ok(())
}

/// A script's lines in parts of at most [`WALK_CHUNK`] bytes, whole lines when they fit (at
/// least one part, empty for an empty script). Its JSON doubles some characters in the command's
/// own JSON, so the parts are smaller than [`CHUNK`].
fn walk_script_chunks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.split_inclusive('\n') {
        if !cur.is_empty() && cur.len() + line.len() > WALK_CHUNK {
            out.push(std::mem::take(&mut cur));
        }
        cur.push_str(line);
        while cur.len() > WALK_CHUNK {
            let mut i = WALK_CHUNK;
            while !cur.is_char_boundary(i) {
                i -= 1;
            }
            let rest = cur.split_off(i);
            out.push(std::mem::replace(&mut cur, rest));
        }
    }
    if !cur.is_empty() || out.is_empty() {
        out.push(cur);
    }
    out
}

/// The most bytes of a recording replay's script in one write command.
const WALK_CHUNK: usize = 1200;

fn retry_workload(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    errlog::mark(fx, ctx, "end")?; // SEAM(ErrorLogs): el_mark end
    if ctx.plan.workload_retry.is_empty() {
        return Ok(());
    }
    if ctx.plan.reboot {
        return reboot::retry(fx, ctx); // Milestone 263
    }
    let e = env(fx, ctx, &[]);
    let st = spawn_wait(
        fx,
        "retry",
        timeout_argv(ctx, &ctx.plan.workload_retry),
        e,
        &format!("{}/workload.log", ctx.plan.layout.dir),
        true,
    )?;
    log(fx, format!("workload retry rc={st}"));
    Ok(())
}

/// failed_ids: the ids whose last outcome is `failed`, written to $HYDO_FAILED; its text.
fn failed_ids(fx: &mut F<'_>, ctx: &Ctx) -> Step<String> {
    failed_ids_outcomes(fx, ctx).map(|(f, _)| f)
}

/// The last outcome of every id of an outcomes file, as `<id> <outcome>` lines in the order of
/// [`failed_of`] (`sort -n`); the outcome is the second word of the id's last line ("" when the
/// line has one word).
pub fn last_outcomes(outcomes: &str) -> Vec<String> {
    let mut o: BTreeMap<String, String> = BTreeMap::new();
    for l in lines(outcomes) {
        let f: Vec<&str> = l.split([' ', '\t']).filter(|x| !x.is_empty()).collect();
        if let Some(id) = f.first() {
            o.insert(id.to_string(), f.get(1).copied().unwrap_or("").to_string());
        }
    }
    let mut v: Vec<(String, String)> = o.into_iter().collect();
    v.sort_by(|(a, _), (b, _)| {
        num_key(a)
            .partial_cmp(&num_key(b))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.as_bytes().cmp(b.as_bytes()))
    });
    v.into_iter()
        .map(|(id, o)| {
            if o.is_empty() {
                id
            } else {
                format!("{id} {o}")
            }
        })
        .collect()
}

/// The report line that carries the last outcomes across a power cut
/// (`guest.outcomes_after_cut: true`): `hydo-explore-outcomes: <id>=<outcome> ...`.
pub const OUTCOMES_PREFIX: &str = "hydo-explore-outcomes:";

/// The words of the outcomes report line: `<id>=<outcome>` (`<id>` alone without an outcome).
fn outcomes_words(o: &[String]) -> String {
    o.iter()
        .map(|l| l.replacen(' ', "=", 1))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `<id> <outcome>` lines of the outcomes report line's words.
pub fn outcomes_of_words(words: &[String]) -> Vec<String> {
    words
        .iter()
        .map(|w| match w.rsplit_once('=') {
            Some((id, o)) => format!("{id} {o}"),
            None => w.clone(),
        })
        .collect()
}

/// Milestone 521: the report line that carries the acknowledged lines across a power cut as the
/// workload wrote them, as one JSON array of strings, when a line holds more than one word
/// (`post 1 0`). The `hydo-explore-acked:` line before it has the words, as before. A run whose
/// lines are all single words writes no such line, so its transcript stays as it was.
pub const ACKED_LINES_PREFIX: &str = "hydo-explore-acked-lines:";

/// Milestone 521: the ids of an id file (`$HYDO_ACKED`) as a power cut carries them into the
/// recovery boot: one per line, as written, without the white space at the line's ends, and no
/// empty line. A file of one word per line gives the words of [`str::split_whitespace`], so the
/// recovery boot of such a run gets the bytes it got before. A line of several words stays one
/// line; before, each of its words became a line of its own, and a check that reads whole lines
/// found none of them.
pub fn id_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// The acknowledged-ids report lines of a power cut or of the workload's end: the words of the
/// acked file, the clock's token and the fake world's records, as before, and, only when a line
/// of the acked file holds several words, the lines of the file and the records
/// ([`ACKED_LINES_PREFIX`]), from which the runner builds the cut that the engine makes.
fn report_acked(fx: &mut F<'_>, acked: &str, token: &str, world: &str) {
    fx.report(format!(
        "hydo-explore-acked: {}",
        format!("{acked}{token}{world}").replace('\n', " ")
    ));
    if id_lines(acked)
        .iter()
        .any(|l| l.contains(char::is_whitespace))
    {
        fx.report(format!(
            "{ACKED_LINES_PREFIX} {}",
            serde_json::to_string(&id_lines(&format!("{acked}{world}"))).unwrap_or_default()
        ));
    }
}

/// [`failed_ids`], and the last outcomes when the plan carries them across a power cut
/// (`guest.outcomes_after_cut`; empty otherwise).
fn failed_ids_outcomes(fx: &mut F<'_>, ctx: &Ctx) -> Step<(String, Vec<String>)> {
    let l = &ctx.plan.layout;
    let outcomes = read_all(fx, &l.outcomes())?;
    let failed = failed_of(&outcomes);
    let last = if ctx.plan.outcomes_after_cut == Some(true) {
        last_outcomes(&outcomes)
    } else {
        Vec::new()
    };
    // `... | sort -n > $HYDO_FAILED`
    let parts = chunks(&failed);
    post(
        fx,
        write_cmd(
            &l.failed(),
            parts.first().map(String::as_str).unwrap_or(""),
            false,
        ),
    )?;
    for p in parts.iter().skip(1) {
        post(fx, write_cmd(&l.failed(), p, true))?;
    }
    Ok((failed, last))
}

/// provision: the provisioning command, sync, the setup marker.
fn provision(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    if !ctx.plan.provision.is_empty() {
        // SEAM(Composer): `( own ) && compose.sh first`
        let st = match composer::provision(fx, ctx)? {
            Some(st) => st,
            None => {
                let e = env(fx, ctx, &[]);
                spawn_wait(
                    fx,
                    "provision",
                    run_argv(ctx, &ctx.plan.provision),
                    e,
                    &format!("{}/provision.log", ctx.plan.layout.dir),
                    false,
                )?
            }
        };
        if st != 0 {
            // AMBIGUOUS: the shell also prints the last 8 lines of provision.log here.
            return die_oracle(fx, "HYDO-ORACLE: ERROR provision failed".into());
        }
    }
    let _ = call(fx, Command::Syncfs(Syncfs {}))?;
    log(fx, "provisioning synced");
    fx.report("HYDO-SETUP-COMPLETE");
    Ok(())
}

/// set_knob: a manifest knob's `set` command with HYDO_VALUE, unless the value is the default.
/// `i` is the token's index in `RunCfg::knobs` (the composer remembers which W= it set).
fn set_knob(fx: &mut F<'_>, ctx: &Ctx, i: usize, t: &GuestToken) -> Step<()> {
    match t {
        GuestToken::Compose(w) if ctx.plan.composed() => {
            return composer::set_knob(fx, ctx, i, w); // SEAM(Composer): compose.sh setw
        }
        GuestToken::Protocol(h) => {
            if fakes::set_knob(fx, ctx, h)? {
                return Ok(()); // SEAM(Fakes): H= is pf_add
            }
        }
        // SEAM(Buggify): hydo-init-buggify.sh's set_knob
        GuestToken::Buggify(_) if ctx.plan.buggify => {
            return buggify::set_buggify(fx, &token_value(t));
        }
        GuestToken::Freeze(f) if ctx.plan.freeze => {
            // SEAM(Freeze): hydo-init-freeze.sh's set_knob reads F=
            return freeze::parse_knob(fx, f);
        }
        _ => {}
    }
    // a manifest knob (or a letter the image has no extension for): set_knob's `$1` and `$2`
    let letter = t.letter().to_string();
    let letter = letter.as_str();
    let value = token_value(t);
    let value = value.as_str();
    let k = ctx.plan.knob(letter).filter(|k| !k.default.is_empty());
    let Some(k) = k else {
        log(fx, format!("knob {letter} not in the manifest, ignored"));
        return Ok(());
    };
    if value == k.default {
        return Ok(());
    }
    let e = env(fx, ctx, &[("HYDO_VALUE", value.to_string())]);
    let r = run(fx, run_argv(ctx, &k.set), e, None)?;
    if r.status != 0 {
        return die_oracle(
            fx,
            format!("HYDO-ORACLE: ERROR knob {letter}={value} failed"),
        );
    }
    log(fx, format!("knob {letter}={value} ({})", k.name));
    Ok(())
}

/// A guest token's value as the guest's shell saw it (set_knob's `$2`, the text after `L=`),
/// printed from the typed token: canonical, because every schedule the controller is given went
/// through `Schedule::parse`. It is only printed (log lines, `HYDO_VALUE`, a verdict), never
/// taken apart again.
fn token_value(t: &GuestToken) -> String {
    match t {
        GuestToken::Knob { value, .. } => value.clone(),
        // `L=` is two bytes: the letter is one ASCII upper-case letter
        _ => t.to_string().split_off(2),
    }
}

/// `pgrep -f "$HYDO_WORKLOAD_PGREP"`: whether a client request is in flight.
fn in_flight(fx: &mut F<'_>, ctx: &Ctx, e: Vec<String>) -> Step<bool> {
    if ctx.plan.composed() {
        // SEAM(Composer): `compose.sh run1` processes, i.e. composed commands running
        return Ok(composer::in_flight(fx));
    }
    let argv = vec![
        bb(ctx),
        "pgrep".into(),
        "-f".into(),
        ctx.plan.workload_pgrep.clone(),
    ];
    Ok(run(fx, argv, e, None)?.status == 0)
}

/// pause_timer: after off ms, stop the service (asserting whether a request was in flight),
/// for dur ms.
fn pause_timer(
    fx: &mut F<'_>,
    ctx: &Ctx,
    svcs: &[String],
    at: i64,
    off: u64,
    dur: u64,
) -> Step<()> {
    let place = vec![("step", at.to_string()), ("timer_ms", off.to_string())];
    let e = env(fx, ctx, &[]);
    run(
        fx,
        vec![bb(ctx), "sleep".into(), secs(off, 6)],
        e.clone(),
        None,
    )?;
    // a pause of the workload's own tree (Milestone 216) is no pause of a service
    // under a client's request: the check, a guest command, would only delay the stop
    let wp = svcs.iter().any(|s| s == crate::names::WORKLOAD);
    let mid = !wp && in_flight(fx, ctx, e.clone())?;
    for svc in svcs {
        let m = faultlog::mark(fx)?;
        svc_sig(fx, svc, Sig::Stop)?;
        log(fx, format!("PAUSED {svc} (timer, mid_request={mid})"));
        faultlog::record(fx, m, "pause", svc, &place)?;
    }
    // Milestone 518: a restart's readiness check waits until the timer resumes them
    let held = svcs.to_vec();
    fx.effect(move |h, _| {
        for s in held {
            h.timed.insert(s, Gone::TimedPause);
        }
        Memo::Unit
    });
    xassert(
        fx,
        "reachable",
        "fault.paused",
        "a service was paused (SIGSTOP)",
    );
    if mid {
        xassert(
            fx,
            "sometimes",
            "fault.pause_mid_request",
            "a pause began while a client request was in flight",
        );
    }
    run(fx, vec![bb(ctx), "sleep".into(), secs(dur, 3)], e, None)?;
    for svc in svcs {
        let m = faultlog::mark(fx)?;
        svc_sig(fx, svc, Sig::Cont)?;
        log(fx, format!("RESUMED {svc} (timer)"));
        faultlog::record(fx, m, "resume", svc, &place)?;
    }
    let held = svcs.to_vec();
    fx.effect(move |h, _| {
        for s in &held {
            h.timed.remove(s);
        }
        Memo::Unit
    });
    Ok(())
}

/// The stack's kill_timer (hydo/explore/stack-explore.sh, deleted in M146: `git show ed706db:hydo/explore/stack-explore.sh`) for X=: after off ms, kill the
/// service's tree (asserting whether a request was in flight). hydo-init.sh has no X= (it reads
/// it as an unknown knob and the explorer never draws it for a manifest); the controller gives
/// it the stack's meaning, and the service is restarted by restart_dead at the end.
fn kill_timer(fx: &mut F<'_>, ctx: &Ctx, svcs: &[String], at: i64, off: u64) -> Step<()> {
    let place = vec![("step", at.to_string()), ("timer_ms", off.to_string())];
    let e = env(fx, ctx, &[]);
    run(
        fx,
        vec![bb(ctx), "sleep".into(), secs(off, 3)],
        e.clone(),
        None,
    )?;
    let mid = in_flight(fx, ctx, e)?;
    for svc in svcs {
        if ctx.plan.service(svc).is_some_and(|s| s.restart.restarts()) {
            // a restart policy's start in progress ends first (M134); without a policy the timer
            // may still kill the main sequence's K= restart, as the shell's timer does
            fx.until(|h, _| !h.starting.contains(svc.as_str()))?;
        }
        let m = faultlog::mark(fx)?;
        svc_sig(fx, svc, Sig::Kill)?;
        log(fx, format!("KILLED {svc} (timer, mid_request={mid})"));
        faultlog::record(fx, m, "kill", svc, &place)?;
    }
    xassert(fx, KILL_TIMER_DECL.0, KILL_TIMER_DECL.1, KILL_TIMER_DECL.2);
    Ok(())
}

// ------------------------------------------------------------------ the conversations

fn main_boot(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    boot_prelude(fx, ctx, "serve")?;
    snap(fx, "S0")?;
    faultlog::start(fx, ctx)?; // Milestone 415: an empty $HYDO_FAULTS (guest.faults_file)
    log(fx, "command: provision");
    clock_start(fx, ctx, true)?;
    mount_data(fx, ctx, "HYDO-ORACLE: ERROR mount data")?;
    start_all(fx, ctx, "HYDO-ORACLE: ERROR service start", false)?;
    provision(fx, ctx)?;
    snap(fx, "S1")?;
    fx.end(Ending::AtSnapshot("S1".into()))
}

fn main_solo(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    boot_prelude(fx, ctx, "solo")?;
    clock_start(fx, ctx, false)?;
    faultlog::start(fx, ctx)?; // Milestone 415: an empty $HYDO_FAULTS (guest.faults_file)
    mount_data(fx, ctx, "HYDO-ORACLE: ERROR mount data")?;
    start_all(fx, ctx, "HYDO-ORACLE: ERROR service start", false)?;
    provision(fx, ctx)?;
    start_periodic(fx, ctx)?;
    restart::start(fx, ctx)?; // restart policies (M134)
    step_range(fx, ctx, 0, ctx.plan.steps)?;
    retry_workload(fx, ctx)?;
    stop_periodic(fx);
    failed_ids(fx, ctx)?;
    finish(fx, ctx)
}

fn main_recovery(fx: &mut F<'_>, ctx: &Ctx, acked: &[String], failed: &[String]) -> Step<()> {
    let l = &ctx.plan.layout;
    // AMBIGUOUS: the shell logs the oracle command line the engine typed; the engine's exact
    // text is not the controller's business, so the ids are logged in this form.
    let mut cmd = String::from("oracle");
    let mut words = fakes::recovery_words(fx, ctx, acked);
    // SEAM(Clock): the shell's oracle command carries the first boot's clock after the ids and
    // before the carried world's records (the order of the shell's acked file)
    if let Some(t) = clock::oracle_token(ctx) {
        words.insert(acked.len().min(words.len()), t);
    }
    for id in &words {
        cmd.push(' ');
        cmd.push_str(id);
    }
    if !failed.is_empty() {
        cmd.push_str(" failed");
        for id in failed {
            cmd.push(' ');
            cmd.push_str(id);
        }
    }
    log(fx, format!("command: {cmd}"));
    clock_start(fx, ctx, true)?;
    // SEAM(RecoveryInputs): the ids as files, as the oracle command's loop writes them
    // (`echo $id >> $dst`); the carried values are fields of RecoveryInputs, not ids, so no
    // `clock=` line is written (the net effect of hydo-init-clock.sh's `sed -i '/^clock=/d'`).
    for (file, ids) in [(l.acked(), acked), (l.failed(), failed)] {
        // SEAM(Fakes): the world records stay out of the id files (fakes::start_all carries them)
        let text: String = fakes::ids_of(ctx, ids)
            .iter()
            .map(|i| format!("{i}\n"))
            .collect();
        for c in chunks(&text) {
            post(fx, write_cmd(&file, &c, true))?;
        }
    }
    // guest.outcomes_after_cut: the first boot's last outcomes (nothing is written without
    // the key, so such a plan's recovery boot is the same as before it)
    let text: String = ctx
        .carried
        .outcomes
        .iter()
        .map(|o| format!("{o}\n"))
        .collect();
    for c in chunks(&text) {
        post(fx, write_cmd(&l.outcomes(), &c, true))?;
    }
    // Milestone 528 (tentative number): the run folder's files that the cut carried (none
    // without names in the plan, so such a recovery boot is the same as before it)
    carry::in_recovery(fx, ctx)?;
    // SEAM(Clock): hydo-init-clock.sh's mount_data: the clock continues from the first boot's
    clock::recovery_clock(fx, ctx)?;
    // Milestone 415: the first boot's fault records, then the cut's, once the clock is set
    faultlog::start(fx, ctx)?;
    faultlog::cut_done(fx, ctx)?;
    mount_data(fx, ctx, "HYDO-ORACLE: VIOLATION data disk unmountable")?;
    fx.note("hydo-stack: recovering from log");
    start_all(
        fx,
        ctx,
        "HYDO-ORACLE: VIOLATION service cannot recover (committed data unrecoverable)",
        true,
    )?;
    restart::start(fx, ctx)?; // restart policies (M134): once every recovering service is up
    reboot::before_checks(fx, ctx)?; // Milestone 263: a reboot the guest asked for goes first
    cost::probe(fx, ctx, "up", true)?; // HYDO_COST=full: the recovery boot up to its checks
    finish(fx, ctx)
}

/// Milestone 263: the boot after a reboot the guest asked for, then the rest of the run.
fn main_reboot(fx: &mut F<'_>, ctx: &Ctx, r: &crate::control::RebootInputs) -> Step<()> {
    reboot::boot(fx, ctx, r)?;
    explore_run(fx, ctx)
}

/// explore_run: the schedule's guest part from S1.
fn explore_run(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    let plan = &ctx.plan;
    let cfg = &ctx.run;
    let l = &plan.layout;
    let steps = plan.steps;
    log(fx, format!("command: {}", cfg.guest_text));
    for (i, t) in cfg.knobs.iter().enumerate() {
        set_knob(fx, ctx, i, t)?;
    }
    for (t, id, msg) in FAULT_DECLS {
        fx.report(decl(t, id, msg));
    }
    if cfg.x.is_some() {
        let (t, id, msg) = KILL_TIMER_DECL;
        fx.report(decl(t, id, msg));
    }
    if cfg.z.is_some() {
        let (t, id, msg) = storage::CORRUPT_DECL;
        fx.report(decl(t, id, msg));
    }
    // Milestone 355: a reaction's power loss of one service reports the same record
    let react_loss = cfg
        .a
        .iter()
        .any(|r| matches!(r.action, hydo_schedule::ReactAction::PowerLoss(_)));
    if cfg.l.is_some() || react_loss {
        let (t, id, msg) = storage::POWER_LOSS_DECL;
        fx.report(decl(t, id, msg));
    }
    if !cfg.u.is_empty() {
        let (t, id, msg) = upgrade::UPGRADE_DECL;
        fx.report(decl(t, id, msg));
    }
    // Milestone 401: a graceful stop (K=...:term, or a reaction's term-<svc>), and J=
    let react_term = cfg
        .a
        .iter()
        .any(|r| matches!(r.action, hydo_schedule::ReactAction::Term(_)));
    if cfg.k.as_ref().is_some_and(|k| k.3) || react_term {
        let (t, id, msg) = term::TERM_DECL;
        fx.report(decl(t, id, msg));
    }
    if cfg.j.is_some() {
        let (t, id, msg) = members::MEMBER_DECL;
        fx.report(decl(t, id, msg));
    }
    // M139: the reactions (A=), armed before their step
    let reactions = react::armed(fx, ctx);
    if !cfg.a.is_empty() {
        let (t, id, msg) = react::REACT_DECL;
        fx.report(decl(t, id, msg));
    }
    // a token naming a service the manifest does not have is ignored
    let known = |s: &str| plan.service(s).is_some();
    // K=: the target, its services once resolved (a selector at its step), and those still down
    let (mut ktarget, mut kat, mut kup) = (None::<Target>, -1i64, -1i64);
    let mut kdown: Vec<String> = Vec::new();
    let kterm = cfg.k.as_ref().is_some_and(|k| k.3);
    if let Some((t, at, up, _)) = &cfg.k {
        (kat, kup) = (*at, *up);
        match targets::read(fx, ctx, 'K', t) {
            Some(t) => ktarget = Some(t),
            None => (kat, kup) = (-1, -1),
        }
    }
    // Milestone 401: J= (jtarget, jat, jback), and the members it removed
    let (mut jtarget, mut jat, mut jback) = (None::<Target>, -1i64, -1i64);
    let mut jsvcs: Vec<String> = Vec::new();
    if let Some((t, at, back)) = &cfg.j {
        (jat, jback) = (*at, back.unwrap_or(-1));
        match members::read(fx, ctx, t) {
            Some(t) => jtarget = Some(t),
            None => (jat, jback) = (-1, -1),
        }
    }
    // SEAM(NetFaults): N= is read here (nsvc, nfrom, nto), with its "N: no service" line.
    let mut net = netfault::Net::default();
    net.read_n(fx, ctx, cfg.n.as_ref());
    let cat = cfg.c.unwrap_or(-1);
    let (mut ptarget, mut pat, mut pup, mut ptime) = (None::<Target>, -1i64, -1i64, None);
    let mut psvcs: Vec<String> = Vec::new();
    let mut pthread: Option<ThreadSel> = None;
    let pt = match &cfg.p {
        Some(PauseCfg::Steps { target, at, up }) => {
            (pat, pup) = (*at, *up);
            Some(target)
        }
        Some(PauseCfg::Timer {
            target,
            at,
            off,
            dur,
            thread,
        }) => {
            pat = *at;
            ptime = Some((*off, *dur));
            pthread = thread.clone();
            Some(target)
        }
        None => None,
    };
    if let Some(t) = pt {
        // the timed form may name the workload's own tree (Milestone 216)
        let read = if ptime.is_some() {
            targets::read_timed_pause(fx, ctx, t)
        } else {
            targets::read(fx, ctx, 'P', t)
        };
        match read {
            Some(t) => ptarget = Some(t),
            None => (pat, pup) = (-1, -1),
        }
    }
    // SEAM(Clock): T= (tat, tdelta). SEAM(NetFaults): O= (osvc, ofrom, oto, odir).
    let (mut tat, tdelta) = cfg.t.unwrap_or((-1, 0));
    net.read_o(fx, ctx, cfg.o.as_ref());
    let (mut xtarget, mut xat, mut xoff) = (None::<Target>, -1i64, 0u64);
    if let Some((t, at, off)) = &cfg.x {
        (xat, xoff) = (*at, *off);
        match targets::read(fx, ctx, 'X', t) {
            Some(t) => xtarget = Some(t),
            None => xat = -1,
        }
    }
    // the storage faults (schedule/storage.rs): G= (ztarget, zat, zup) and L= (lsvc, lat, lup);
    // G='s target is read as K='s (Milestone 245: a list or a group's selector; a plain service
    // logs "G: no service <s>, ignored" as before)
    let (mut ztarget, mut zat, mut zup) = (None::<Target>, -1i64, -1i64);
    if let Some((t, at, up, _)) = &cfg.z {
        (zat, zup) = (*at, up.unwrap_or(-1));
        match targets::read(fx, ctx, 'G', t) {
            Some(t) => ztarget = Some(t),
            None => (zat, zup) = (-1, -1),
        }
    }
    let (mut lsvc, mut lat, mut lup, mut lstrict) = (String::new(), -1i64, -1i64, false);
    if let Some((s, at, up, strict)) = &cfg.l {
        lsvc = s.clone();
        (lat, lup, lstrict) = (*at, *up, *strict);
        if !known(s) {
            log(fx, format!("L: no service {s}, ignored"));
            (lat, lup, lstrict) = (-1, -1, false);
        }
    }
    // Milestone 263: after a reboot the run goes on at step `from`; a reboot ended every fault
    // that began before it, and a reaction that had not acted watches from `from` on
    let cont = match &ctx.conv {
        Conversation::Reboot(r) => Some(r.clone()),
        _ => None,
    };
    let from = match &cont {
        Some(r) if r.stage == crate::control::RebootStage::End => steps,
        Some(r) => r.next.clamp(0, steps),
        None => 0,
    };
    let mut reactions = reactions;
    if let Some(r) = &cont {
        let mut ended: Vec<String> = Vec::new();
        let mut end_fault = |at: &mut i64, up: &mut i64, what: &str| {
            if *at >= 0 && *at < from {
                ended.push(what.to_string());
                (*at, *up) = (-1, -1);
            }
        };
        let mut none = -1i64;
        end_fault(&mut kat, &mut kup, "K=");
        end_fault(&mut jat, &mut jback, "J=");
        end_fault(&mut pat, &mut pup, "P=");
        end_fault(&mut xat, &mut none, "X=");
        end_fault(&mut zat, &mut zup, "G=");
        end_fault(&mut lat, &mut lup, "L=");
        let mut tup = -1i64;
        let mut t = tat;
        end_fault(&mut t, &mut tup, "T=");
        tat = t;
        if lat < 0 {
            lstrict = false;
        }
        ended.extend(net.drop_before(from).into_iter().map(str::to_string));
        reactions.retain(|(i, _)| !r.fired.contains(i));
        for (_, re) in reactions.iter_mut() {
            if (re.at as i64) < from {
                re.at = from as u64;
            }
        }
        if !ended.is_empty() {
            log(
                fx,
                format!(
                    "the reboot before step {from} ended these faults: {}",
                    ended.join(" ")
                ),
            );
        }
    }
    let mut pts: Vec<i64> = [from, kat, kup, cat, pat, pup, tat, xat, steps]
        .into_iter()
        .chain([zat, zup, lat, lup])
        .chain([jat, jback])
        .chain(net.points())
        .chain(reactions.iter().map(|(_, r)| r.at as i64))
        .chain(cfg.u.iter().flat_map(|u| upgrade::steps(ctx, u)))
        .chain(cfg.ts.iter().map(|(_, at, _)| *at))
        // Milestone 393: a link cut's timer is armed before its step
        .chain(cfg.lc.iter().map(|(_, at, ..)| *at))
        .filter(|p| *p >= from && *p <= steps)
        .collect();
    pts.sort();
    pts.dedup();
    // test.first_records (Milestone 225): the records the first commands wrote in
    // provisioning stay (the snapshot S1 holds them); otherwise the run's files start empty
    let keep = plan.compose.as_ref().is_some_and(|c| c.first_records);
    for f in [l.acked(), l.outcomes(), format!("{}/workload.log", l.dir)] {
        // Milestone 263: after a reboot the run's files are the ones it carried (reboot::boot)
        if cont.is_some() || (keep && f != format!("{}/workload.log", l.dir)) {
            continue;
        }
        post(fx, write_cmd(&f, "", false))?;
    }
    // Milestone 415: $HYDO_FAULTS starts empty (a reboot's new boot too: open item 216)
    faultlog::start(fx, ctx)?;
    cost::probe(fx, ctx, "start", true)?; // HYDO_COST=full: before the workload
    start_periodic(fx, ctx)?;
    restart::start(fx, ctx)?; // restart policies (M134): from the workload's start

    // Milestone 245: a strict power loss keeps Linux from writing anything back on its own from
    // here on, so that the service's disk holds only what it synced (storage::strict_start)
    let lstrict = if lstrict && (0..=steps).contains(&lat) {
        storage::strict_start(fx, ctx, &lsvc)?
    } else {
        None
    };
    let (mut cut, mut paused) = (false, false);
    // G=: the services it killed and has not started again; L=: whether its service is down,
    // and whether a strict power loss cut its links
    let mut zdown: Vec<String> = Vec::new();
    let (mut ldown, mut lcut) = (false, false);
    let (mut ptimer, mut xtimer): (Option<usize>, Option<usize>) = (None, None);
    // Milestone 393: the timed cut of one service's link (N=<svc>@<at>~<off>:<dur>)
    let mut lctimer: Option<usize> = None;
    let lc = cfg.lc.clone().filter(|(svc, ..)| {
        let ok = known(svc);
        if !ok {
            log(fx, format!("N: no service {svc}, ignored"));
        }
        ok
    });
    let mut prev: Option<i64> = None;
    // M139: the reactions' threads, and whether a reaction's power cut ended the steps
    let mut rthreads: Vec<(usize, usize)> = Vec::new();
    let mut rcut = false;
    // Milestone 238: the upgrades' switches, resolved at each token's first step
    let mut upgrades: upgrade::Pending = Vec::new();
    // Milestone 392: the threads of the switches made while a step runs (U=...@<at>~<off>)
    let mut utimers: Vec<usize> = Vec::new();
    // Milestone 372: each own clock's offset (ms) and drift (ppm) so far in this boot
    let mut own_clocks: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    // Milestone 513: the restarts whose readiness checks wait for the end of the pause
    let mut waiting: Vec<Waiting> = Vec::new();
    // Milestone 529 (tentative number): the windows go to the host state after each change
    publish(fx, if paused { &psvcs } else { &[] }, &net);
    for &p in &pts {
        if let Some(a) = prev {
            if a < p {
                step_range(fx, ctx, a, p)?;
            }
        }
        // Milestone 392: a switch made while the step ran ends before the next step's faults
        for t in std::mem::take(&mut utimers) {
            fx.join(t)?;
        }
        if !cfg.a.is_empty() && react::cut_due(fx) {
            cut = true;
            rcut = true;
            break;
        }
        if p == cat {
            cut = true;
            break;
        }
        // SEAM(NetFaults): `p == nto && netup`: net_off, "network healed before step p".
        net.heal_n_at(fx, ctx, p)?;
        publish(fx, if paused { &psvcs } else { &[] }, &net);
        if p == kup {
            let mut down = std::mem::take(&mut kdown);
            let pnow: &[String] = if paused { &psvcs } else { &[] };
            // Milestone 513 and 518 (tentative numbers): a group with `restart: together` waits
            // whole when one of its members needs a service inside a fault window; each member's
            // process starts now (or, with a setup: command, when the windows end)
            if restart_together(ctx, &down) {
                let win = Windows {
                    paused: pnow,
                    net: &net,
                };
                let mut ons = Vec::new();
                for s in &down {
                    ons.push(blockers(fx, ctx, s, &win, &down)?);
                }
                if ons.iter().any(|o| !o.is_empty()) {
                    let mut all: Vec<(String, Gone)> = Vec::new();
                    for b in ons.iter().flatten() {
                        if !all.iter().any(|(n, _)| *n == b.0) {
                            all.push(b.clone());
                        }
                    }
                    for (s, on) in down.iter().zip(ons) {
                        let on = if on.is_empty() { all.clone() } else { on };
                        let with: Vec<String> = down.iter().filter(|x| *x != s).cloned().collect();
                        waiting.push(restart_waiting(fx, ctx, s, p, None, on, with)?);
                    }
                    down.clear();
                }
            }
            // Milestone 374: a group with `restart: together` starts its killed members at once
            let together = restart_together(ctx, &down);
            let kmark = faultlog::mark(fx)?;
            let mut ups = if together {
                start_together(fx, ctx, &down, &format!("before step {p}"))?
            } else {
                Vec::new()
            };
            for ksvc in down {
                // started already: together (M374), or by a group's retry below (M420)
                let started = ups.iter().position(|(s, _)| *s == ksvc);
                if started.is_none() {
                    // Milestone 518: a service that needs a service inside a fault window at its
                    // turn (paused, down, or cut off from it) waits; the services of this K=
                    // before it have started again already
                    let win = Windows {
                        paused: pnow,
                        net: &net,
                    };
                    let on = blockers(fx, ctx, &ksvc, &win, &[])?;
                    if !on.is_empty() {
                        waiting.push(restart_waiting(fx, ctx, &ksvc, p, None, on, Vec::new())?);
                        continue;
                    }
                }
                let m = if together { kmark } else { faultlog::mark(fx)? };
                let mut up = if let Some(i) = started {
                    ups.remove(i).1
                } else {
                    log(fx, format!("restarting {ksvc} before step {p}"));
                    start_svc_with(fx, ctx, &ksvc, Policy::AfterFault)?
                };
                // Milestone 420: a group's member that waits for its peers, which the same
                // fault killed, comes back with them
                if !up && !together {
                    let when = format!("before step {p}");
                    if let Some(mut st) = group_retry(fx, ctx, &ksvc, &when)? {
                        let i = st.iter().position(|(s, _)| *s == ksvc).expect("started");
                        up = st.remove(i).1;
                        ups.extend(st);
                    }
                }
                if up {
                    faultlog::record(fx, m, "restart", &ksvc, &faultlog::step(p))?;
                }
                if !up {
                    // M136: a K= restart that falls after the workload's last step is a restart
                    // after the faults; with restart_may_fail the service stays down and the
                    // heal's restart pass decides (restart_dead), as for any service down then
                    let after_faults =
                        p == steps && ctx.plan.service(&ksvc).is_some_and(|s| s.restart_may_fail);
                    if !after_faults {
                        // Milestone 526 (tentative number): a fault window that could explain the
                        // failure leaves it unjudged until the window ends
                        let win = Windows {
                            paused: pnow,
                            net: &net,
                        };
                        if let Some(w) = defer_failed(fx, ctx, &ksvc, p, None, &win, m)? {
                            waiting.push(w);
                            continue;
                        }
                        let line = restart_failed(fx, &ksvc, None);
                        return die_oracle(fx, line);
                    }
                    log(
                        fx,
                        format!("{ksvc} restart failed after the last step (restart_may_fail): left to the heal"),
                    );
                }
            }
        }
        // Milestone 238: the upgrades due before this step, after the restarts of K=
        if !cfg.u.is_empty() {
            upgrade::resolve_at(fx, ctx, p, &mut upgrades)?;
            upgrade::apply_at(fx, ctx, p, &mut upgrades)?;
            let timed = upgrade::timed_at(p, &upgrades);
            if !timed.is_empty() {
                utimers.push(fx.start(Part::UpgradeTimer {
                    step: p,
                    switches: timed,
                })?);
            }
        }
        if p == xat {
            if let Some(t) = &xtarget {
                // the stack's order: the kill timer is armed after the restart, before the kill
                let svcs = targets::resolve(fx, ctx, 'X', t)?;
                // Milestone 407: a group without a primary gives no service, and no timer
                if !svcs.is_empty() {
                    let names = svcs.join(",");
                    xtimer = Some(fx.start(Part::KillTimer {
                        svcs,
                        at: p,
                        off: xoff,
                    })?);
                    log(
                        fx,
                        format!("kill timer for {names} armed before step {p} (after {xoff}ms)"),
                    );
                }
            }
        }
        if p == kat {
            if let Some(t) = &ktarget {
                for ksvc in targets::resolve(fx, ctx, 'K', t)? {
                    // a restart policy's start in progress ends first (M134; never waits
                    // without a policy)
                    fx.until(|h, _| !h.starting.contains(&ksvc))?;
                    if kterm {
                        // Milestone 401: a graceful stop (SIGTERM, SIGKILL after the grace)
                        term::stop(fx, ctx, &ksvc, &format!("before step {p}"))?;
                    } else {
                        let m = faultlog::mark(fx)?;
                        svc_sig(fx, &ksvc, Sig::Kill)?;
                        log(fx, format!("KILLED {ksvc} before step {p}"));
                        faultlog::record(fx, m, "kill", &ksvc, &faultlog::step(p))?;
                    }
                    kdown.push(ksvc);
                }
            }
        }
        // the storage faults (schedule/storage.rs): restarts first, as K=; L='s service, then
        // G='s in its target's order
        let mut due: Vec<(String, &str)> = Vec::new();
        if p == lup && ldown {
            ldown = false;
            due.push((lsvc.clone(), "after its power loss"));
        }
        if p == zup {
            for s in std::mem::take(&mut zdown) {
                due.push((s, "its files were corrupted"));
            }
        }
        for (svc, why) in &due {
            let svc = svc.as_str();
            // a strict power loss: the service's machine is back, its links first
            if lcut && svc == lsvc && *why == "after its power loss" {
                storage::links_up(fx, ctx, svc, &format!("before step {p}"))?;
                lcut = false;
            }
            // another fault on the same service (K=, or the other storage token) may have
            // started it again already; its restart then stays the only one
            fx.until(|h, _| !h.starting.contains(svc))?;
            if fx.effect_bool(|h, f| running(h, f, svc)) {
                log(
                    fx,
                    format!("{svc} is running before step {p}; not restarted again"),
                );
                continue;
            }
            // Milestone 513 and 518: its readiness check waits until no service it needs is
            // inside a fault window
            let win = Windows {
                paused: if paused { &psvcs } else { &[] },
                net: &net,
            };
            let on = blockers(fx, ctx, svc, &win, &[])?;
            if !on.is_empty() {
                kdown.retain(|k| k != svc);
                waiting.push(restart_waiting(fx, ctx, svc, p, Some(why), on, Vec::new())?);
                continue;
            }
            log(fx, format!("restarting {svc} before step {p}"));
            // K= on the same service would wait for this process to end before its restart
            kdown.retain(|k| k != svc);
            let m = faultlog::mark(fx)?;
            let up = start_svc_with(fx, ctx, svc, Policy::AfterFault)?;
            if up {
                faultlog::record(fx, m, "restart", svc, &faultlog::step(p))?;
            }
            if !up {
                let after_faults =
                    p == steps && ctx.plan.service(svc).is_some_and(|s| s.restart_may_fail);
                if !after_faults {
                    // Milestone 526 (tentative number): as for K=
                    let win = Windows {
                        paused: if paused { &psvcs } else { &[] },
                        net: &net,
                    };
                    if let Some(w) = defer_failed(fx, ctx, svc, p, Some(why), &win, m)? {
                        waiting.push(w);
                        continue;
                    }
                    let line = restart_failed(fx, svc, Some(why));
                    return die_oracle(fx, line);
                }
                log(
                        fx,
                        format!("{svc} restart failed after the last step (restart_may_fail): left to the heal"),
                    );
            }
        }
        if p == lat {
            fx.until(|h, _| !h.starting.contains(&lsvc))?;
            (ldown, lcut) =
                storage::power_loss(fx, ctx, &lsvc, &format!("before step {p}"), lstrict)?;
        }
        if let (true, Some(t)) = (p == zat, &ztarget) {
            let how = cfg.z.as_ref().map(|z| z.3.clone()).expect("G= read");
            // Milestone 245: every service of the target is killed first (with +down), then each
            // gets its own corruption; one service takes exactly the path it took before
            let zsvcs = targets::resolve(fx, ctx, 'G', t)?;
            for zsvc in &zsvcs {
                fx.until(|h, _| !h.starting.contains(zsvc))?;
                if zup >= 0 {
                    let m = faultlog::mark(fx)?;
                    svc_sig(fx, zsvc, Sig::Kill)?;
                    fx.until(|h, f| !running(h, f, zsvc))?;
                    faultlog::record(fx, m, "kill", zsvc, &faultlog::step(p))?;
                    zdown.push(zsvc.clone());
                    log(
                        fx,
                        format!("KILLED {zsvc} before step {p} (to corrupt its files)"),
                    );
                }
            }
            for (k, zsvc) in zsvcs.iter().enumerate() {
                storage::corrupt(fx, ctx, zsvc, &how.nth(k as u64), p)?;
            }
        }
        // Milestone 401: J=, after this step's kills, restarts, power loss and corruption: an
        // operator removes a member that has just failed
        if p == jback && !jsvcs.is_empty() {
            if let Some(t) = &jtarget {
                let back = std::mem::take(&mut jsvcs);
                members::change(fx, ctx, t, &back, true, &format!("before step {p}"))?;
            }
        }
        if p == jat {
            if let Some(t) = &jtarget {
                jsvcs = targets::resolve(fx, ctx, 'J', t)?;
                let removed = jsvcs.clone();
                members::change(fx, ctx, t, &removed, false, &format!("before step {p}"))?;
            }
        }
        // SEAM(NetFaults): `p == nfrom`: net_on; `p == oto && oneup`: heal; `p == ofrom`: one-way on.
        net.at(fx, ctx, p)?;
        publish(fx, if paused { &psvcs } else { &[] }, &net);
        if p == pup && paused {
            for psvc in &psvcs {
                let m = faultlog::mark(fx)?;
                svc_sig(fx, psvc, Sig::Cont)?;
                log(fx, format!("RESUMED {psvc} before step {p}"));
                faultlog::record(fx, m, "resume", psvc, &faultlog::step(p))?;
            }
            paused = false;
            publish(fx, &[], &net);
            // Milestone 513: the restarts that waited for the end of the pause
            let win = Windows {
                paused: &[],
                net: &net,
            };
            end_waits(
                fx,
                ctx,
                &mut waiting,
                &format!("before step {p}"),
                &win,
                false,
            )?;
        }
        if let (true, Some(t)) = (p == pat, &ptarget) {
            psvcs = targets::resolve(fx, ctx, 'P', t)?;
            if psvcs.is_empty() && pthread.is_none() {
                // Milestone 407: a group without a primary: nothing is paused
            } else if let (Some((off, dur)), Some(sel)) = (ptime, &pthread) {
                // Milestone 226: threads of the workload, frozen in a threaded cgroup; the
                // timer thaws them itself, so no SIGCONT follows
                psvcs.clear();
                ptimer = Some(fx.start(Part::ThreadPauseTimer {
                    sel: sel.clone(),
                    off,
                    dur,
                })?);
                log(
                    fx,
                    format!(
                        "pause timer for workload/{sel} armed before step {p} (after {off}ms, \
                         for {dur}ms)"
                    ),
                );
            } else if let Some((off, dur)) = ptime {
                let names = psvcs.join(",");
                ptimer = Some(fx.start(Part::PauseTimer {
                    svcs: psvcs.clone(),
                    at: p,
                    off,
                    dur,
                })?);
                log(
                    fx,
                    format!(
                        "pause timer for {names} armed before step {p} (after {off}ms, for {dur}ms)"
                    ),
                );
            } else {
                for psvc in &psvcs {
                    let m = faultlog::mark(fx)?;
                    svc_sig(fx, psvc, Sig::Stop)?;
                    log(fx, format!("PAUSED {psvc} before step {p}"));
                    faultlog::record(fx, m, "pause", psvc, &faultlog::step(p))?;
                }
                paused = true;
                publish(fx, &psvcs, &net);
                xassert(
                    fx,
                    "reachable",
                    "fault.paused",
                    "a service was paused (SIGSTOP)",
                );
            }
        }
        // Milestone 393: the link cut's timer, armed before its step
        if let Some((svc, at, off, dur)) = &lc {
            if *at == p {
                lctimer = Some(fx.start(Part::LinkCutTimer {
                    svc: svc.clone(),
                    at: p,
                    off: *off,
                    dur: *dur,
                })?);
                log(
                    fx,
                    format!(
                        "link cut timer for {svc} armed before step {p} (after {off}ms, for \
                         {dur}ms)"
                    ),
                );
            }
        }
        // SEAM(Clock): `p == tat`: the clock step, its 5 s check, fault.clock_back/fwd.
        if p == tat {
            match &cfg.tto {
                Some(to) => clock::clock_to(fx, p, to)?,
                None => clock::clock_jump(fx, p, tdelta)?,
            }
        }
        // Milestone 372: T=<svc>@<at>:<change>, after the guest's own step, in token order
        for (svc, at, change) in &cfg.ts {
            if *at == p {
                let st = own_clocks.entry(svc.clone()).or_insert((0, 0));
                clock::service_clock(fx, ctx, p, svc, st, change)?;
            }
        }
        // M139: a reaction is armed before its step, after that step's faults
        for (i, r) in &reactions {
            if r.at as i64 == p {
                // Milestone 305: a kill-now reaction's relay watches the console before the step
                react::arm_now(fx, ctx, *i)?;
                react::armed_at(fx, *i);
                rthreads.push((*i, fx.start(Part::React(*i))?));
            }
        }
        // Milestone 518 (tentative number): the restarts whose windows ended before this step
        // (a restart of the service they need, a network heal), after this step's own faults
        if !waiting.is_empty() {
            let win = Windows {
                paused: if paused { &psvcs } else { &[] },
                net: &net,
            };
            end_waits(
                fx,
                ctx,
                &mut waiting,
                &format!("before step {p}"),
                &win,
                false,
            )?;
        }
        prev = Some(p);
    }
    if !cfg.a.is_empty() {
        // M139: reactions are live during the steps only. A power cut stops them all; else the
        // ones that saw no event are cancelled and the others finish before the heal (a
        // reaction's power cut whose delay ends now takes the cut's path).
        for &(i, t) in &rthreads {
            if !cut && react::fired(fx, i) {
                fx.join(t)?;
            } else {
                fx.cancel(t);
                if !cut {
                    react::disarm(fx, ctx, i)?;
                }
            }
        }
        if !cut && react::cut_due(fx) {
            cut = true;
            rcut = true;
        }
        // Milestone 355: a reaction that never acted says so (a note: no hash covers it)
        react::note_unfired(fx, &reactions, cut);
    }
    if cut {
        // Milestone 407: the recovery boot does not carry a fault that hit no primary, so the
        // run ends with its ERROR at the cut, as it did before at the fault
        no_primary_at_cut(fx)?;
        if rcut {
            // a power cut at an instant of the workload: its client and every service frozen
            // at once, before the ids are read
            svc_sig(fx, "workload", Sig::Stop)?;
            if plan.composed() {
                // Milestone 422: the composition's daemon and its running commands too
                composer::freeze_at_cut(fx)?;
            }
            for s in &plan.services {
                svc_sig(fx, &s.name, Sig::Stop)?;
            }
        }
        restart::stop(fx); // no service is started after the cut (M134)
        if let Some(t) = ptimer {
            fx.cancel(t); // no SIGCONT may follow the freeze
        }
        if let Some(t) = xtimer {
            fx.cancel(t);
        }
        for t in std::mem::take(&mut utimers) {
            fx.cancel(t); // no service is started after the cut
        }
        if let Some(t) = lctimer {
            fx.cancel(t); // the recovery boot sets every link up again
        }
        // SEAM(Freeze): stop_periodic's wrapper: the helper must not continue the service
        freeze::kill(fx)?;
        stop_periodic(fx);
        let (failed, outcomes) = failed_ids_outcomes(fx, ctx)?;
        // SEAM(Clock): hydo-init-clock.sh's failed_ids appends clock=<epoch> to the acked file
        let at_cut = clock::at_cut(fx, ctx)?;
        // SEAM(Fakes): the world frozen, dumped (fakes wraps the clock's failed_ids, so its
        // records come after clock= in the shell's acked file)
        let world = fakes::failed_ids_at_cut(fx, ctx)?;
        // SEAM(ErrorLogs): the error logs wrap the fakes' failed_ids (services stopped, records)
        errlog::at_cut(fx, ctx)?;
        let acked = read_all(fx, &l.acked())?;
        report_acked(fx, &acked, &clock::acked_token(at_cut), &world);
        let acked = acked + &world;
        fx.report(format!(
            "hydo-explore-failed: {}",
            failed.replace('\n', " ")
        ));
        // guest.outcomes_after_cut: the last outcomes, for the recovery boot
        if ctx.plan.outcomes_after_cut == Some(true) {
            fx.report(format!("{OUTCOMES_PREFIX} {}", outcomes_words(&outcomes)));
        }
        // Milestone 238: the switched services' versions, for the recovery boot
        let versions = if cfg.u.is_empty() {
            String::new()
        } else {
            let v = upgrade::carried(fx, ctx);
            fx.report(format!("{} {v}", upgrade::VERSIONS_PREFIX));
            v
        };
        // Milestone 415: the cut's first half (its place and the clocks before it), for the
        // recovery boot's $HYDO_FAULTS (nothing without guest.faults_file)
        let cut_half = if !faultlog::on(ctx) {
            None
        } else if rcut {
            let tok = react::cut_token(ctx, fx);
            let place = vec![("reaction", tok.trim_start_matches("A=").to_string())];
            faultlog::cut(fx, &place)?
        } else {
            faultlog::cut(fx, &faultlog::step(cat))?
        };
        // Milestone 528 (tentative number): the run folder's files that the test names (nothing
        // without names in the plan)
        let files = carry::at_cut(fx, ctx)?;
        // SEAM(RecoveryInputs): what the recovery conversation is given
        let ending = fakes::power_cut(ctx, &acked, &failed, outcomes);
        let Ending::PowerCut {
            acked: a,
            failed: f,
            world: w,
            outcomes: o,
        } = &ending
        else {
            unreachable!("fakes::power_cut gives a power cut")
        };
        let inputs = RecoveryInputs {
            acked: a.clone(),
            failed: f.clone(),
            clock: at_cut.flatten(),
            world: w.clone(),
            outcomes: o.clone(),
            versions: recovery::versions_of_words(&versions),
            faults: Vec::new(),
            cut: cut_half,
            files,
        };
        fx.effect(|h, _| {
            let mut inputs = inputs;
            inputs.faults = h.faults.clone();
            h.cut = Some(inputs);
            Memo::Unit
        });
        // NO sync: it would flush the volatile write cache and close the window under test.
        if rcut {
            let tok = react::cut_token(ctx, fx);
            log(
                fx,
                format!("POWER CUT at the reaction {tok} (the workload and all services frozen)"),
            );
        } else {
            for s in &plan.services {
                svc_sig(fx, &s.name, Sig::Stop)?;
            }
            log(
                fx,
                format!("POWER CUT before step {cat} (all services frozen)"),
            );
        }
        // Milestone 526 (tentative number): the restarts that still waited are not judged
        note_unjudged_at_cut(fx, ctx);
        cost::probe(fx, ctx, "end", true)?; // HYDO_COST=full: services frozen, before the cut
                                            // Milestone 334: a walk's filmstrip leaves the guest before the cut, which loses its /tmp
        screens::collect(fx, ctx, screens::At::Cut)?;
        fx.report("hydo-explore-workload-done cut");
        fx.settle()?;
        return fx.end(ending);
    }
    // no cut: faults are transient -- heal, bring everything back, let the workload retry
    // SEAM(NetFaults): `netup`/`oneup`: net_off, "healed at the end".
    net.heal_at_end(fx, ctx)?;
    // Milestone 245: a strict power loss whose service was still down at the end gets its links
    // back before the heal starts it again
    if lcut {
        storage::links_up(fx, ctx, &lsvc, "at the end")?;
    }
    if let Some(t) = ptimer {
        fx.join(t)?;
        for psvc in &psvcs {
            svc_sig(fx, psvc, Sig::Cont)?;
        }
    }
    if paused {
        for psvc in &psvcs {
            let m = faultlog::mark(fx)?;
            svc_sig(fx, psvc, Sig::Cont)?;
            log(fx, format!("RESUMED {psvc} at the end"));
            faultlog::record(fx, m, "resume", psvc, &faultlog::place("at the end"))?;
        }
    }
    publish(fx, &[], &net);
    // Milestone 513: the restarts that waited for a pause that lasted to the end (and, Milestone
    // 518, for a network fault healed at the end)
    let win = Windows {
        paused: &[],
        net: &net,
    };
    end_waits(fx, ctx, &mut waiting, "at the end", &win, false)?;
    if let Some(t) = xtimer {
        fx.join(t)?;
    }
    for t in std::mem::take(&mut utimers) {
        fx.join(t)?;
    }
    // Milestone 393: a link cut heals itself; its timer ends before the heal's restarts
    if let Some(t) = lctimer {
        fx.join(t)?;
    }
    const NO_RESTART: &str = "HYDO-ORACLE: ERROR restart after the faults";
    let down = restart_dead(fx, ctx, NO_RESTART, true)?;
    // Milestone 526 (tentative number): a service that did not come back counts as down for
    // the restarts that wait for it, also while its process runs without getting ready
    let left = down.clone();
    fx.effect(move |h, _| {
        h.not_back.extend(left);
        Memo::Unit
    });
    // Milestone 518 (tentative number): the restarts that waited for a service that stayed down
    // until the heal (a reaction's or X='s kill), which the heal's restart pass started again
    if !waiting.is_empty() {
        let win = Windows {
            paused: &[],
            net: &net,
        };
        end_waits(
            fx,
            ctx,
            &mut waiting,
            "after the heal's restarts",
            &win,
            true,
        )?;
    }
    // Milestone 529 (tentative number): the faults are over; a restart policy's restart is no
    // longer held
    fx.effect(|h, _| {
        h.win = None;
        Memo::Unit
    });
    // M136: a service with restart_may_fail that stayed down gets no retry pass (its un-ACKed
    // requests stay un-ACKed); the run ends as usual, so a cf= cut reaches its recovery boot
    // Milestone 263: a reboot during the retry goes on after it
    let retried = cont
        .as_ref()
        .is_some_and(|r| r.stage == crate::control::RebootStage::End);
    if down.is_empty() && !retried {
        retry_workload(fx, ctx)?;
    }
    freeze::kill(fx)?;
    stop_periodic(fx);
    let (failed, outcomes) = failed_ids_outcomes(fx, ctx)?;
    // SEAM(Clock): with cf=, the engine turns the workload's end into a power cut, so with
    // guest.clock_after_cut the first boot's clock is read here and carried as at a C= cut
    // (Milestone 202; before it, such a recovery boot's clock started at guest.clock_start)
    let at_end = if ctx.run.cf {
        clock::at_cut(fx, ctx)?
    } else {
        None
    };
    let acked = read_all(fx, &l.acked())?;
    report_acked(fx, &acked, &clock::acked_token(at_end), "");
    fx.report(format!(
        "hydo-explore-failed: {}",
        failed.replace('\n', " ")
    ));
    // guest.outcomes_after_cut: a cf= power cut at the workload's end hands these over
    if ctx.plan.outcomes_after_cut == Some(true) {
        fx.report(format!("{OUTCOMES_PREFIX} {}", outcomes_words(&outcomes)));
    }
    // Milestone 238: so does the line of the switched services' versions
    if ctx.run.cf && !cfg.u.is_empty() {
        let v = upgrade::carried(fx, ctx);
        fx.report(format!("{} {v}", upgrade::VERSIONS_PREFIX));
    }
    // Milestone 528 (tentative number): and so do the run folder's files that the test names
    if ctx.run.cf {
        carry::at_cut(fx, ctx)?;
    }
    cost::probe(fx, ctx, "end", true)?; // HYDO_COST=full: after the workload
    fx.report("hydo-explore-workload-done");
    // explore_read: "go" -- the host switches the disk faults off
    fx.engine(EngineAction::DiskFaultsOff);
    log(fx, "command: go");
    // no cf= cut answered the workload's end (the engine would have moved to the recovery VM):
    // a service that stayed down is the ERROR it is without restart_may_fail
    if let Some(s) = down.first() {
        if ctx.run.no_faults {
            return stopped_without_faults(fx, ctx, s);
        }
        return die_oracle(fx, format!("{NO_RESTART} ({s})"));
    }
    let down = restart_dead(
        fx,
        ctx,
        "HYDO-ORACLE: VIOLATION service cannot recover after the faults",
        false,
    )?;
    if let Some(s) = down.first() {
        return stopped_without_faults(fx, ctx, s); // only a run without faults gets here
    }
    finish(fx, ctx)
}

/// Milestone 407: a power cut after a fault that hit no primary ends the run with that ERROR,
/// because the recovery boot, which gives the run's verdict, does not know of it.
fn no_primary_at_cut(fx: &mut F<'_>) -> Step<()> {
    let e = fx.effect_text(|h, _| h.no_primary.clone().unwrap_or_default());
    if e.is_empty() {
        return Ok(());
    }
    die_oracle(fx, e)
}

/// Milestone 261: the power cut of a `cf=` schedule, as soon as its disk lost power (the k-th
/// flush came; [`Seen::DiskDark`]): the workload's client and every service frozen at once, the
/// ids, the outcomes and the clock read (from the layout's directory, which is not on the
/// disk), the reports the recovery boot reads, and the workload's end, which the engine turns
/// into the power cut (`DISKOFF` answers `cut=1`). As a reaction's power cut and `C=` do, and
/// what the end of [`explore_run`] did for `cf=` when the run got there.
fn disk_cut(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    let l = &ctx.plan.layout;
    no_primary_at_cut(fx)?;
    log(
        fx,
        "the disk lost power at its flush of cf=: the power cut is now",
    );
    svc_sig(fx, "workload", Sig::Stop)?;
    for s in &ctx.plan.services {
        svc_sig(fx, &s.name, Sig::Stop)?;
    }
    restart::stop(fx); // no service is started after the cut (M134)
    freeze::kill(fx)?;
    stop_periodic(fx);
    let (failed, outcomes) = failed_ids_outcomes(fx, ctx)?;
    // SEAM(Clock): the first boot's clock at the cut (guest.clock_after_cut)
    let at_cut = clock::at_cut(fx, ctx)?;
    // SEAM(Fakes): the world frozen and dumped, carried in the acknowledged line
    let world = fakes::failed_ids_at_cut(fx, ctx)?;
    errlog::at_cut(fx, ctx)?;
    let acked = read_all(fx, &l.acked())?;
    report_acked(fx, &acked, &clock::acked_token(at_cut), &world);
    fx.report(format!(
        "hydo-explore-failed: {}",
        failed.replace('\n', " ")
    ));
    if ctx.plan.outcomes_after_cut == Some(true) {
        fx.report(format!("{OUTCOMES_PREFIX} {}", outcomes_words(&outcomes)));
    }
    if !ctx.run.u.is_empty() {
        let v = upgrade::carried(fx, ctx);
        fx.report(format!("{} {v}", upgrade::VERSIONS_PREFIX));
    }
    // Milestone 528 (tentative number): the run folder's files that the test names
    carry::at_cut(fx, ctx)?;
    log(
        fx,
        "POWER CUT at the disk flush of cf= (the workload and all services frozen)",
    );
    note_unjudged_at_cut(fx, ctx); // Milestone 526 (tentative number)
    cost::probe(fx, ctx, "end", true)?; // HYDO_COST=full: services frozen, before the cut
                                        // Milestone 334: a walk's filmstrip leaves the guest before the cut (/tmp is not on the disk)
    screens::collect(fx, ctx, screens::At::Cut)?;
    fx.report("hydo-explore-workload-done");
    fx.engine(EngineAction::DiskFaultsOff);
    log(fx, "command: go");
    Ok(())
}

/// The end of a run without faults in which service `svc` stopped and did not start again
/// (open item 86): the final checks still run, as in [`finish`], and their outcomes are in the
/// assertion records and the log; the verdict names the service. Before, the run ended at once
/// with `ERROR restart after the faults (svc)`, a name for faults the run never had, and no
/// check ran.
fn stopped_without_faults(fx: &mut F<'_>, ctx: &Ctx, svc: &str) -> Step<()> {
    history::finals(fx, ctx)?;
    liveness::before_finish(fx, ctx)?;
    let checks = errlog::final_verdict(fx, ctx)?;
    log(fx, format!("the checks with {svc} stopped: {checks}"));
    let v = format!("{STOPPED_WITHOUT_FAULTS} ({svc})");
    fx.report(v.clone());
    cost::probe(fx, ctx, "final", false)?;
    violation_logs(fx, ctx, &v)?;
    screens::collect(fx, ctx, screens::At::Verdict(&v))?;
    fx.settle()?;
    fx.end(Ending::Verdict(v))
}

/// The verdict of a service that stopped on its own in a run without faults (open item 86),
/// followed by ` (<service>)`.
pub const STOPPED_WITHOUT_FAULTS: &str =
    "HYDO-ORACLE: VIOLATION service stopped in a run without faults";

#[cfg(test)]
mod tests {
    use super::*;

    /// Milestone 513 (tentative number): what a restart's readiness check waits for while a
    /// service is paused: `depends_on:` and the services those need. A service without the key
    /// needs none when another service has it, and every service before it in the start order
    /// when no service has it.
    #[test]
    fn a_restart_needs_its_dependencies_and_theirs() {
        let plan_of = |services: &str| {
            let text = format!(
                "name: p\nservices:\n{services}workload:\n  steps: 2\n  run: echo x\n\
                 invariants:\n  - id: i\n    cmd: /bin/true\n"
            );
            crate::agent::plan_of_embedded(&text, None).unwrap()
        };
        let plan = plan_of(
            "  - name: cache\n    cmd: c\n    ready: r\n\
             \x20 - name: db\n    cmd: d\n    ready: r\n    depends_on: []\n\
             \x20 - name: app\n    cmd: a\n    ready: r\n    depends_on: [db]\n\
             \x20 - name: worker\n    cmd: w\n    ready: r\n    depends_on: [app]\n\
             \x20 - name: side\n    cmd: s\n    ready: r\n",
        );
        let none = Vec::<String>::new();
        assert_eq!(needs(&plan, "cache"), none);
        assert_eq!(needs(&plan, "db"), none, "depends_on: [] needs nothing");
        assert_eq!(needs(&plan, "app"), ["db"]);
        assert_eq!(needs(&plan, "worker"), ["db", "app"]);
        assert_eq!(
            needs(&plan, "side"),
            none,
            "others have the key, side does not"
        );
        // no service has the key: the start order
        let plan = plan_of(
            "  - name: db\n    cmd: d\n    ready: r\n\
             \x20 - name: app\n    cmd: a\n    ready: r\n\
             \x20 - name: side\n    cmd: s\n    ready: r\n",
        );
        assert_eq!(needs(&plan, "db"), none);
        assert_eq!(needs(&plan, "side"), ["db", "app"]);
    }

    /// Milestone 526 (tentative number): without `depends_on:` in the manifest, a restart needs
    /// the services before it that its commands and environment name, or every service before it
    /// when it names none; a failed check counts every other service.
    #[test]
    fn without_depends_on_a_restart_needs_what_it_names() {
        let text = "name: p\nservices:\n\
                    \x20 - name: db\n    cmd: d\n    ready: r\n    port: 5432\n\
                    \x20 - name: cache\n    cmd: c\n    ready: r\n    port: 6379\n\
                    \x20 - name: app\n    cmd: app --db postgres://u@db:5432/x\n    ready: r\n\
                    \x20 - name: worker\n    cmd: w\n    ready: r\n    env: {REDIS_URL: \"redis://127.0.0.1:6379/0\"}\n\
                    \x20 - name: peer\n    cmd: p --join app\n    ready: r\n\
                    \x20 - name: side\n    cmd: s\n    ready: r\n\
                    workload:\n  steps: 2\n  run: echo x\n\
                    invariants:\n  - id: i\n    cmd: /bin/true\n";
        let plan = crate::agent::plan_of_embedded(text, None).unwrap();
        assert_eq!(plan.service("app").unwrap().uses, ["db"]);
        assert_eq!(plan.service("worker").unwrap().uses, ["cache"]);
        assert_eq!(plan.service("peer").unwrap().uses, ["app"]);
        assert_eq!(needs(&plan, "app"), ["db"]);
        // the cache names nothing, so it needs every service before it, and so does the worker
        assert_eq!(needs(&plan, "worker"), ["db", "cache"]);
        assert_eq!(
            needs(&plan, "peer"),
            ["db", "app"],
            "app, and what app needs"
        );
        assert_eq!(
            needs(&plan, "side"),
            ["db", "cache", "app", "worker", "peer"]
        );
        assert_eq!(
            may_need(&plan, "db"),
            ["cache", "app", "worker", "peer", "side"]
        );
    }

    /// Milestone 518 (tentative number): the words of what a waiting restart waits for. A pause
    /// alone keeps Milestone 513's words.
    #[test]
    fn a_waiting_restart_names_its_windows() {
        let on = |v: &[(&str, Gone)]| -> Vec<(String, Gone)> {
            v.iter().map(|(n, g)| (n.to_string(), *g)).collect()
        };
        let p = on(&[("redis", Gone::Paused)]);
        assert_eq!(until_text("app", &p), "redis is no longer paused");
        assert_eq!(after_text(&p), "the pause of redis");
        assert_eq!(while_text(&p), "redis was paused");
        let m = on(&[
            ("db", Gone::Down),
            ("cache", Gone::Paused),
            ("queue", Gone::CutOff),
            ("auth", Gone::TimedCut),
        ]);
        assert_eq!(
            until_text("app", &m),
            "cache is no longer paused and db runs again and the network between app and queue \
             auth is whole again"
        );
        assert_eq!(after_text(&m), "the faults of db cache queue auth");
        assert_eq!(while_text(&m), "db cache queue auth were unavailable");
        assert!(Gone::Down.at_a_step() && Gone::CutOff.at_a_step());
        assert!(!Gone::TimedPause.at_a_step() && !Gone::TimedCut.at_a_step());
    }

    /// Milestone 328: the kernel's line that it could not unpack the initramfs ends the boot at
    /// once with its own ERROR, which names the sizes and what to change.
    #[test]
    fn a_root_that_did_not_unpack_ends_the_boot_with_its_sizes() {
        let text = "name: p\nservices:\n  - name: s\n    cmd: /bin/s\n    ready: /bin/true\n\
                    workload:\n  steps: 2\n  run: echo x\ninvariants:\n  - id: i\n    cmd: /bin/true\n";
        let mut plan = crate::agent::plan_of_embedded(text, None).unwrap();
        plan.root_fit = Some(crate::plan::RootFit {
            unpacked_mib: 1885,
            compressed_mib: 700,
            ram_mib: 4096,
        });
        let mut c = ScheduleController::boot(plan).unwrap();
        let stop = StopInfo {
            n: 45,
            at: 1000,
            why: crate::control::Why::Cadence,
            seen: 0,
        };
        let mut out = Out::new(1);
        c.step(
            &stop,
            &[Seen::Console(
                "[    1.204816] Initramfs unpacking failed: write error".into(),
            )],
            &mut out,
        );
        let v = match out.into_actions().pop() {
            Some(crate::control::Action::End(Ending::Verdict(v))) => v,
            a => panic!("{a:?}"),
        };
        assert_eq!(
            v,
            "HYDO-ORACLE: ERROR the root does not fit in guest RAM (Initramfs unpacking failed: \
             write error): about 1885 MiB unpacked beside 700 MiB compressed, and guest.ram_mib \
             is 4096. Raise guest.ram_mib or shrink the roots (root.share_images)"
        );
        // the engines keep 255 bytes of the verdict an END gives (a Mac run cut it there)
        assert!(v.len() < 245, "{}", v.len());
        assert!(c.ended());
        // another reason names it, and other lines change nothing
        let v = initramfs_verdict(
            "Initramfs unpacking failed: junk within compressed archive",
            None,
        )
        .unwrap();
        assert!(v.contains("could not unpack the image's root (Initramfs unpacking failed: junk"));
        assert_eq!(
            initramfs_verdict("Freeing initrd memory: 1024K", None),
            None
        );
    }

    /// Milestone 328: the verdict of a run that used up the engine's exit budget.
    #[test]
    fn a_used_up_exit_budget_names_what_ran() {
        let v = "ERROR check: exit budget exhausted";
        let mut d = BTreeMap::new();
        let none = BTreeSet::new();
        assert_eq!(budget_verdict(v, &d, &none), None);
        d.insert(
            "inv:0002".to_string(),
            Doing {
                what: "the check `final_rows`".into(),
                ..Doing::default()
            },
        );
        d.insert(
            "workload".to_string(),
            Doing {
                what: "the workload's steps 0 to 29".into(),
                ..Doing::default()
            },
        );
        assert_eq!(
            budget_verdict(v, &d, &none).unwrap(),
            "ERROR check: exit budget exhausted while the check `final_rows` and the workload's \
             steps 0 to 29 ran (the engine's limit of VM exits for one phase of a run; hydo guide \
             checks, \"The exit budget\")"
        );
        // other verdicts stay the engine's
        assert_eq!(
            budget_verdict(
                "ERROR check: SPIN (guest loops without exits; run invalid)",
                &d,
                &none
            ),
            None
        );
        // an eventually check whose tries failed: its violation
        d.insert(
            "live:0003".to_string(),
            Doing {
                what: "the eventually check `queries.settle`".into(),
                live: Some(("queries.settle".into(), "heal".into(), 480)),
                tries: 37,
                last: Some((1, "q17 running\n4 queries still running\n".into(), 37012)),
            },
        );
        assert_eq!(
            budget_verdict(v, &d, &none).unwrap(),
            "HYDO-ORACLE: VIOLATION [queries.settle] not satisfied 370.12s after heal, deadline \
             480s: the engine's exit budget for the phase ran out after 37 failed tries of the \
             check (last check rc=1: 4 queries still running)"
        );
        // after fewer than 3 failed tries it names the check only
        d.get_mut("live:0003").unwrap().tries = 2;
        assert!(budget_verdict(v, &d, &none).unwrap().contains(
            "while the check `final_rows` and the eventually check `queries.settle` (2 tries had \
             failed) and the workload's"
        ));
        // Milestone 484 (tentative number): a guest that no timer interrupt reached keeps the
        // error, and an eventually check that failed meanwhile is only named
        d.get_mut("live:0003").unwrap().tries = 37;
        let stuck = format!(
            "ERROR check: exit budget exhausted {}",
            hydo_engine::budget::STUCK_WORDS
        );
        let w = budget_verdict(&stuck, &d, &none).unwrap();
        assert!(
            w.starts_with(&stuck) && w.contains("`queries.settle` (37 tries had failed)"),
            "{w}"
        );
    }

    /// Milestone 491 (tentative number): hvx's `TIMEOUT <phase>` with the words of its class
    /// names what ran and the services not ready yet; an eventually check that failed meanwhile
    /// is only named; a plain `TIMEOUT` (a module without the record) stays as it is.
    #[test]
    fn a_timeout_with_its_class_names_the_services_not_ready() {
        let mut st = BTreeSet::new();
        st.insert("db".to_string());
        let mut d = BTreeMap::new();
        assert_eq!(budget_verdict("TIMEOUT boot", &d, &st), None);
        assert_eq!(
            budget_verdict("TIMEOUT boot (the guest was busy)", &d, &st).unwrap(),
            "TIMEOUT boot (the guest was busy) while the service `db` was not ready yet (the \
             engine's limit of host time for one phase of a run; hydo guide checks, \"The exit \
             budget\")"
        );
        d.insert(
            "live:0003".to_string(),
            Doing {
                what: "the eventually check `settle`".into(),
                live: Some(("settle".into(), "heal".into(), 480)),
                tries: 37,
                last: Some((1, "not yet".into(), 37012)),
            },
        );
        let v = format!("TIMEOUT check {}", hydo_engine::budget::STUCK_WORDS);
        let w = budget_verdict(&v, &d, &BTreeSet::new()).unwrap();
        assert!(
            w.starts_with(&v) && w.contains("`settle` (37 tries had failed) ran"),
            "{w}"
        );
        let w = budget_verdict("TIMEOUT check (the guest was busy)", &d, &BTreeSet::new()).unwrap();
        assert!(
            w.starts_with("TIMEOUT check (the guest was busy) while"),
            "{w}"
        );
    }

    /// Milestone 484 (tentative number): the services whose readiness check had not passed
    /// when the boot used up its exit budget.
    #[test]
    fn a_used_up_exit_budget_names_the_services_not_ready() {
        let v = "ERROR boot: exit budget exhausted (the guest was busy)";
        let d = BTreeMap::new();
        let mut st = BTreeSet::new();
        st.insert("mysql".to_string());
        assert_eq!(
            budget_verdict(v, &d, &st).unwrap(),
            "ERROR boot: exit budget exhausted (the guest was busy) while the service `mysql` \
             was not ready yet (the engine's limit of VM exits for one phase of a run; hydo guide \
             checks, \"The exit budget\")"
        );
        st.insert("kafka".to_string());
        let mut d = BTreeMap::new();
        d.insert(
            "workload".to_string(),
            Doing {
                what: "the workload's steps 0 to 1".into(),
                ..Doing::default()
            },
        );
        assert_eq!(
            budget_verdict("ERROR workload: exit budget exhausted", &d, &st).unwrap(),
            "ERROR workload: exit budget exhausted while the workload's steps 0 to 1 ran and the \
             services `kafka` and `mysql` were not ready yet (the engine's limit of VM exits for \
             one phase of a run; hydo guide checks, \"The exit budget\")"
        );
    }

    /// Milestone 328: the unpacked size from a gzip trailer, and none for an image that is no
    /// gzip file.
    #[test]
    fn the_root_size_comes_from_the_gzip_trailer() {
        let d = std::env::temp_dir().join(format!("hydo-rootfit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let gz = d.join("x-arm64.cpio.gz");
        let mut b = vec![0u8; 2 << 20];
        b.extend_from_slice(&(1885u32 << 20).to_le_bytes());
        std::fs::write(&gz, &b).unwrap();
        let f = crate::plan::RootFit::of_image(&gz, 4096).unwrap();
        assert_eq!(
            (f.unpacked_mib, f.compressed_mib, f.ram_mib),
            (1885, 2, 4096)
        );
        let disk = d.join("x-disk.img");
        std::fs::write(&disk, &b).unwrap();
        assert_eq!(crate::plan::RootFit::of_image(&disk, 4096), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn shell_text_helpers() {
        assert_eq!(utc(1767225600), "2026-01-01T00:00:00Z");
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(951782400), "2000-02-29T00:00:00Z");
        assert_eq!(secs(250, 6), "0.250000");
        assert_eq!(secs(1500, 3), "1.500");
        assert_eq!(secs(12, 3), "0.012");
        assert_eq!(jesc("a\"b\\c\nd\te"), "a\\\"b\\\\cde");
        assert_eq!(inv_detail("x\nHYDO-ORACLE: OK 3 keys\n"), "3 keys");
        assert_eq!(
            inv_detail("HYDO-ORACLE: VIOLATION  lost 2\nmore\n"),
            "lost 2"
        );
        assert_eq!(inv_detail("HYDO-ORACLE: OK\n"), "HYDO-ORACLE: OK");
        // hydo-check's usage text mentions the tag inside a line: its last line is the detail
        assert_eq!(
            inv_detail(
                "  --oracle  end with a \"HYDO-ORACLE: OK|VIOLATION|ERROR <explanation>\" line\nequal could not be evaluated: usage\n"
            ),
            "equal could not be evaluated: usage"
        );
        assert_eq!(inv_detail("x\n  HYDO-ORACLE: VIOLATION lost 1\n"), "lost 1");
        assert_eq!(inv_detail("a\nHYDO-ASSERT {}\n  \n"), "a");
        assert_eq!(inv_detail(""), "");
        assert_eq!(
            failed_of("3 failed\n1 ok\n10 failed\n2 failed\n2 ok\n"),
            "3\n10\n"
        );
        assert_eq!(failed_of(""), "");
        assert_eq!(
            mount_opts("rw,data=journal").unwrap(),
            (vec![], Some("data=journal".into()))
        );
        assert_eq!(
            mount_opts("ro,noatime").unwrap(),
            (vec![MountFlag::Ro, MountFlag::Noatime], None)
        );
        assert!(mount_opts("rw,dirsync").is_err());
        let t = "1\n2\n".repeat(2000);
        let c = chunks(&t);
        assert!(c.iter().all(|x| x.len() <= CHUNK && x.ends_with('\n')));
        assert_eq!(c.concat(), t);
    }

    #[test]
    fn a_fault_token_twice_is_refused() {
        let rep = |t: &str| repeated_fault(&Schedule::parse(t).unwrap());
        assert_eq!(rep("disk=none | run K=n1@3+4 K=n2@3+4 K=n3@3+4"), Some('K'));
        assert_eq!(rep("disk=none | run P=a@2+1 K=b@3+1 P=c@4+1"), Some('P'));
        assert_eq!(
            rep("disk=none | run K=a@2+1 P=a@3+1 C=12 N=a@1-3:loss,5%"),
            None
        );
        assert_eq!(
            rep("disk=none | run A=x:kill-n1 A=x:kill-n2 A=x:kill-n3"),
            None
        );
    }
}
