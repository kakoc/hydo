//! The worker pool: engine workers (each boots the guest once and runs every schedule from its
//! snapshot, [`hydo_engine::Worker`]) fed from one queue.
//!
//! What explore.py did, kept: a worker that loses its engine mid-run starts a new one and runs the
//! same schedule again (runs are deterministic, so nothing is lost); `$HYDO_QUIET_FILE` holds back
//! every new VM while the file exists (checked every 30 s, at most 2 hours); `$HYDO_EXPLORE_CACHE`
//! answers first runs (`seed-`, `fctrace-` tags) of the same schedule, image and engine options
//! from an earlier sweep's results and consoles; each run's history checks and error-log analysis
//! are applied as it finishes.
//!
//! What changed (docs/PERF-RUN-COST.md): no batch barriers. Jobs are submitted in batches, but a
//! worker takes the next job as soon as it is free, whichever batch it belongs to; re-runs and
//! shrink candidates go to the front of the queue, first runs to the back, so the shrinking of a
//! failure found early overlaps the rest of the sweep instead of waiting for it.

use crate::errlog::{self, Known};
use crate::py::{dumps_line, fl, obj, py_str, repr};
use crate::repeats::{Ask, Repeats};
use hydo_engine::{BootSpec, Engine, EngineError, Worker};
use hydo_schedule::Schedule;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub type Res = Map<String, Value>;
/// (tag, schedule text, result)
pub type Done = (String, String, Res);

struct Job {
    tag: String,
    text: String,
    reply: Sender<Done>,
    /// Set when the batch no longer needs the job: a worker drops it unrun.
    cancel: Arc<AtomicBool>,
    /// A state search's run (docs/design/state-search.md): its result gets `state`.
    search: Option<hydo_engine::SearchReq>,
}

#[derive(Default)]
struct Queue {
    high: VecDeque<Job>,
    low: VecDeque<Job>,
    /// The shrinks' runs (Milestone 387): they start only when no re-run and no first run
    /// waits, so the first report comes after the first runs and their re-runs.
    later: VecDeque<Job>,
    closed: bool,
    alive: usize,
}

/// Which queue a run waits in. A worker takes the first job of the first queue that has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prio {
    /// Re-runs and the runs of sweeps and searches that a flow waits for.
    High,
    /// First runs.
    Low,
    /// The shrinks' candidates and confirmations (Milestone 387): before it, they went with
    /// the re-runs and took the workers from later first runs, so the report waited for them.
    Later,
}

impl Queue {
    fn pop(&mut self) -> Option<Job> {
        self.high
            .pop_front()
            .or_else(|| self.low.pop_front())
            .or_else(|| self.later.pop_front())
    }

    fn is_empty(&self) -> bool {
        self.high.is_empty() && self.low.is_empty() && self.later.is_empty()
    }

    /// The jobs in the order workers take them.
    fn in_order(&self) -> impl Iterator<Item = &Job> {
        self.high.iter().chain(&self.low).chain(&self.later)
    }

    /// Take the job of `tag` out of whichever queue holds it.
    fn remove_tag(&mut self, tag: &str) -> Option<Job> {
        for q in [&mut self.high, &mut self.low, &mut self.later] {
            if let Some(i) = q.iter().position(|j| j.tag == tag) {
                return q.remove(i);
            }
        }
        None
    }
}

/// Where the per-run host steps (history checks, error logs) find their inputs.
#[derive(Clone)]
pub struct Host {
    pub outdir: PathBuf,
    pub onboard: PathBuf,
    pub known: Option<Known>,
    /// The quiet window and the result cache (`hydo_config::run::Pool`).
    pub pool: hydo_config::run::Pool,
    /// The image's function contracts (`<image>.contracts.json`, Milestone 241).
    pub contracts: Option<std::sync::Arc<hydo_contracts::plan::Plan>>,
    /// How many workers boot at once ([`BootGate`], Milestone 335).
    pub boots: BootGate,
    /// Which workers past the first ones start, from the memory those use ([`MemGate`],
    /// Milestone 500, tentative number).
    pub mem: MemGate,
    /// hvx: the device every worker's engine must open (`HVX_DEV` or `--device`, else
    /// `/dev/hvx`); None for the other engines. A worker whose engine names another device in
    /// its diagnostics stops the program ([`device_mismatch`], Milestone 502, tentative number).
    pub device: Option<String>,
}

/// Milestone 502 (tentative number): the message when a worker's engine opened another hvx
/// device than `want`. `diag` is what the worker's engine wrote to `worker-<i>.err` while it
/// started; the hvx engine names its device there once ([`hydo_engine::hvx::Device::note`],
/// Milestone 494). `sudo` resets the environment, so a wrapper that does not pass `HVX_DEV` on
/// leaves the engine on the main module `/dev/hvx` while the exploration is meant for a side
/// module, and its results and record would name the wrong module. None when the device is the
/// one named, or when the engine names none (an engine older than Milestone 494).
pub fn device_mismatch(diag: &str, want: &str, worker: usize, outdir: &Path) -> Option<String> {
    let d = hydo_engine::hvx::Device::of_output(diag)?;
    (d.path != want).then(|| {
        format!(
            "hydo explore: worker {worker}'s engine opened {} (module {}), not the device HVX_DEV \
             or --device names ({want}); the exploration would measure another module, so it \
             stops (the engine's diagnostics: {})",
            d.path,
            d.module,
            outdir.join(format!("worker-{worker}.err")).display()
        )
    })
}

/// What `path` holds after its first `from` bytes (the lines a worker's engine wrote while it
/// started, in a file an earlier pool of the same folder may have written to).
fn text_after(path: &Path, from: u64) -> String {
    let b = std::fs::read(path).unwrap_or_default();
    String::from_utf8_lossy(b.get(from as usize..).unwrap_or_default()).into_owned()
}

/// At most `n` workers of a pool boot at once (`BootGate::default()`: any number). A Mac engine
/// worker holds all of its guest's RAM while it boots and only the pages its runs write after
/// its first snapshot (Milestone 335, docs/design/mac-cow.md), so the explorer lets only as many
/// boot together as the machine has memory for.
#[derive(Clone, Default)]
pub struct BootGate {
    n: usize,
    busy: Arc<(Mutex<usize>, Condvar)>,
}

impl BootGate {
    pub fn new(n: usize) -> BootGate {
        BootGate {
            n,
            busy: Arc::default(),
        }
    }

    /// `f` once fewer than `n` others are inside.
    fn through<T>(&self, f: impl FnOnce() -> T) -> T {
        if self.n == 0 {
            return f();
        }
        let (m, cv) = &*self.busy;
        {
            let mut b = m.lock().unwrap_or_else(|e| e.into_inner());
            while *b >= self.n {
                b = cv.wait(b).unwrap_or_else(|e| e.into_inner());
            }
            *b += 1;
        }
        let r = f();
        *m.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        cv.notify_one();
        r
    }
}

/// The memory a pool leaves free when it starts more workers, in MiB.
pub const MEM_RESERVE_MIB: u64 = 1024;

/// Milestone 500 (tentative number): the workers of a pool past the first `safe` ones start only
/// when the memory that the first ones use leaves room for them.
///
/// The first `safe` workers fit the engine's estimate of a worker's memory, which must hold for
/// any guest. A guest seldom touches all of its RAM: on GitHub's KVM runners a worker of the
/// voting app (2,048 MiB of guest RAM) used about 1,850 MiB, and a worker of a 16-service system
/// (5,888 MiB) about 2,900 MiB. So once each of the first workers holds S1 (or failed to start),
/// the gate measures what they use: the drop of the machine's available memory since the pool was
/// sized, over the workers that started. The others then start as far as the available memory
/// keeps twice that for each of them, and [`MEM_RESERVE_MIB`] more: room for the workers' growth
/// (the pages their runs write, shrink snapshots, the guests' page caches). The rest never start.
/// A worker's runs give the same results whichever worker runs them, so this changes no result.
///
/// Milestone 504 (tentative number): the gate measured after the first workers' first runs
/// before; it measures at S1 now, so the others start one run earlier. A worker's S0 and S1 hold
/// the pages of its boot: on the 16-service system the first worker used about 2,200 MiB at S1
/// and 1,868 MiB after its first run.
#[derive(Clone, Default)]
pub struct MemGate {
    g: Option<Arc<(Mutex<MemState>, Condvar)>>,
}

struct MemState {
    safe: usize,
    /// Milestone 525 (tentative number): an hvx pool's VM size in MiB (guest RAM and image),
    /// which its engine allocates in full when it makes the VM; None for a pool whose guests
    /// take their memory as they touch it.
    vm: Option<u64>,
    /// The most that one of the first workers' engines said it holds beside its VMs (the READY
    /// line's `held_mib=`).
    held: Option<u64>,
    /// The workers past the first ones that the pool has.
    most: usize,
    avail0: u64,
    /// The machine's available memory now, in MiB ([`hydo_engine::available_mib`]).
    avail: fn() -> Option<u64>,
    /// The first workers that hold S1 or failed to start.
    reported: usize,
    /// How many workers past the first may start, once decided.
    extra: Option<usize>,
}

impl MemGate {
    /// A gate for a pool whose first `safe` workers start at once and whose `most` others wait,
    /// sized when the machine had `avail0` MiB available.
    pub fn new(safe: usize, most: usize, avail0: u64) -> MemGate {
        MemGate::reading(safe, most, avail0, hydo_engine::available_mib)
    }

    /// [`MemGate::new`] with another reader of the available memory (the tests).
    fn reading(safe: usize, most: usize, avail0: u64, avail: fn() -> Option<u64>) -> MemGate {
        MemGate::reading_vm(safe, most, avail0, avail, None)
    }

    /// Milestone 525 (tentative number): a gate for an hvx pool whose engines keep one VM of
    /// `vm` MiB each ([`hvx_extras`]).
    pub fn hvx(safe: usize, most: usize, avail0: u64, vm: u64) -> MemGate {
        MemGate::reading_vm(safe, most, avail0, hydo_engine::available_mib, Some(vm))
    }

    fn reading_vm(
        safe: usize,
        most: usize,
        avail0: u64,
        avail: fn() -> Option<u64>,
        vm: Option<u64>,
    ) -> MemGate {
        MemGate {
            g: Some(Arc::new((
                Mutex::new(MemState {
                    vm,
                    held: None,
                    safe: safe.max(1),
                    most,
                    avail0,
                    avail,
                    reported: 0,
                    extra: None,
                }),
                Condvar::new(),
            ))),
        }
    }

    /// Whether worker `i` starts: at once for the first workers and without a gate; else after
    /// the decision, or false once `closed()` says that no run waits any more.
    fn admit(&self, i: usize, closed: impl Fn() -> bool) -> bool {
        let Some(g) = &self.g else { return true };
        let (m, cv) = &**g;
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        if i < st.safe {
            return true;
        }
        loop {
            if let Some(k) = st.extra {
                return i - st.safe < k;
            }
            if st.reported >= st.safe {
                let now = (st.avail)().unwrap_or(0);
                if let (Some(vm), Some(held)) = (st.vm, st.held) {
                    let (k, per, room) = hvx_extras(st.avail0, now, st.safe, st.most, vm, held);
                    st.extra = Some(k);
                    MEASURED_MIB.store(per, Ordering::SeqCst);
                    eprintln!(
                        "pool: {} holds {held} MiB of snapshots beside its VM of {vm} MiB, and \
                         {room} MiB are available for more: {k} of {} more worker{} start",
                        if st.safe == 1 {
                            "the first worker".to_string()
                        } else {
                            format!("each of the first {} workers", st.safe)
                        },
                        st.most,
                        if st.most == 1 { "" } else { "s" },
                    );
                    cv.notify_all();
                    continue;
                }
                let (k, per) = extras_that_fit(st.avail0, now, st.safe, st.most);
                st.extra = Some(k);
                MEASURED_MIB.store(per, Ordering::SeqCst);
                eprintln!(
                    "pool: {} uses about {per} MiB of this machine's memory, and {now} MiB are \
                     available: {k} of {} more worker{} start",
                    if st.safe == 1 {
                        "the first worker".to_string()
                    } else {
                        format!("each of the first {} workers", st.safe)
                    },
                    st.most,
                    if st.most == 1 { "" } else { "s" },
                );
                cv.notify_all();
                continue;
            }
            if closed() {
                return false;
            }
            st = cv
                .wait_timeout(st, Duration::from_secs(1))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Worker `i` holds S1 or failed to start; only the first workers' reports count. `held`:
    /// what its engine said it holds beside its VMs (Milestone 525, tentative number).
    fn report(&self, i: usize, held: Option<u64>) {
        if let Some(g) = &self.g {
            let (m, cv) = &**g;
            let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
            if i < st.safe {
                st.reported += 1;
                if let Some(h) = held {
                    st.held = Some(st.held.map_or(h, |x| x.max(h)));
                }
                cv.notify_all();
            }
        }
    }

    /// The workers that may start: the first ones and the decided others; None before the
    /// decision or without a gate.
    pub fn allowed(&self) -> Option<usize> {
        let g = self.g.as_ref()?;
        let st = g.0.lock().unwrap_or_else(|e| e.into_inner());
        st.extra.map(|k| st.safe + k)
    }
}

/// What one worker of this process's last gated pool used of the machine's memory, in MiB, as its
/// [`MemGate`] measured it; 0 before such a measure.
static MEASURED_MIB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What a worker of this process's pool used of the machine's memory, as the pool's
/// [`MemGate`] measured it (Milestone 504, tentative number); None when no gate measured one.
pub fn measured_worker_mib() -> Option<u64> {
    Some(MEASURED_MIB.load(Ordering::SeqCst)).filter(|&m| m > 0)
}

/// Milestone 504 (tentative number): how many of `runs` runs from fresh boots go side by side on
/// `threads` free hardware threads with `avail` MiB available, when one run needs `per_run` MiB:
/// as many as the memory holds beside [`MEM_RESERVE_MIB`], the rule of [`MemGate`], and at
/// least 1. Unknown memory (None) limits nothing.
pub fn side_by_side(runs: usize, threads: usize, avail: Option<u64>, per_run: u64) -> usize {
    let by_mem = avail.map_or(usize::MAX, |a| {
        (a.saturating_sub(MEM_RESERVE_MIB) / per_run.max(1)) as usize
    });
    runs.min(threads).min(by_mem).max(1)
}

/// How many more workers fit after `measured` workers took the machine's available memory from
/// `avail0` to `now` MiB, at most `most`, and what one of them uses (at least 256 MiB): each
/// more needs twice that, and [`MEM_RESERVE_MIB`] stays free.
pub fn extras_that_fit(avail0: u64, now: u64, measured: usize, most: usize) -> (usize, u64) {
    let per = (avail0.saturating_sub(now) / measured.max(1) as u64).max(256);
    let k = now.saturating_sub(MEM_RESERVE_MIB) / (2 * per);
    ((k as usize).min(most), per)
}

/// Milestone 525 (tentative number): how many more workers of an hvx pool fit after `measured`
/// workers started, at most `most`; what one of them is counted to hold; and the memory
/// available for more.
///
/// An hvx worker's engine makes its VM of `vm` MiB (guest RAM and the image) in full, and keeps
/// one VM that it resets in place for each run. Beside it, the engine holds S0 and S1 (`held`
/// MiB, from its READY line), its own buffers, and the snapshots that shrinks take. So each
/// worker counts its VM once, 256 MiB, and twice its snapshots. On the bare-metal machine a
/// worker of the voting app (a VM of 4,737 MiB, 541 MiB of snapshots) and one of the
/// four-service stack (3,329 MiB, 609 MiB) each took about 1,040 MiB beside its VM. The
/// memory for more workers is the lower of the memory available now (`now`) and what stays of
/// `avail0` once the first workers hold their counts: a first worker's VM can still be in the
/// making when the gate measures. One more VM (the VM a starting worker boots in) and
/// [`MEM_RESERVE_MIB`] stay free.
pub fn hvx_extras(
    avail0: u64,
    now: u64,
    measured: usize,
    most: usize,
    vm: u64,
    held: u64,
) -> (usize, u64, u64) {
    let per = vm + 256 + 2 * held;
    let steady = avail0.saturating_sub(measured as u64 * per);
    let room = now.min(steady);
    let k = room.saturating_sub(MEM_RESERVE_MIB + vm) / per;
    ((k as usize).min(most), per, room)
}

/// One worker's time (Milestone 336, the statistics of `stats.json`): measured by its thread on
/// the host's clock, so it changes nothing of a run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkerTime {
    /// Seconds starting the engine: the boot to S1, and every start after an engine exited.
    pub starting_s: f64,
    /// Seconds running jobs (a run and the host's checks of it).
    pub busy_s: f64,
    /// Seconds in the quiet window before a job (`$HYDO_QUIET_FILE`).
    pub waiting_s: f64,
    /// Seconds from the thread's start to its end.
    pub life_s: f64,
    pub jobs: u64,
    /// Engine starts after the first one.
    pub restarts: u64,
}

/// The pool's record of its workers' time and of each job's seconds (Milestone 336).
#[derive(Debug, Default)]
pub struct Ledger {
    pub workers: Vec<WorkerTime>,
    /// Each job's seconds on its worker, by tag (the last job of a tag wins).
    pub jobs: HashMap<String, f64>,
}

pub struct Pool {
    q: Arc<(Mutex<Queue>, Condvar)>,
    threads: Vec<std::thread::JoinHandle<()>>,
    pub boot_secs: Arc<Mutex<Vec<Option<f64>>>>,
    /// The workers' time and each job's seconds (Milestone 336); complete after [`Pool::close`].
    pub ledger: Arc<Mutex<Ledger>>,
    pub host: Host,
    cache: Mutex<CacheState>,
    pub cache_hits: Mutex<usize>,
    /// The cache key's image and engine options.
    pub cache_image: String,
    pub cache_engine: String,
    /// The schedules this exploration already ran (Milestone 339, [`crate::repeats`]).
    repeats: Arc<Mutex<Repeats>>,
    /// Shrinks from snapshots (Milestone 340, docs/design/shrink-snapshots.md).
    prefix: Arc<Mutex<Prefix>>,
}

/// Shrinks from snapshots (Milestone 340): whether they are on, and what they did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prefix {
    /// Shrink candidates continue from snapshots of earlier runs of their worker, and the
    /// reruns of a failure and the candidates take snapshots at their step ranges.
    pub on: bool,
    /// `--check-continued`: every run that took or used a snapshot runs again from S1, and the
    /// two are compared; the result is the run from S1's.
    pub check: bool,
    /// The snapshots a worker keeps and a run takes ([`hydo_engine::PrefixReq`]).
    pub keep: usize,
    pub per_run: usize,
    pub stats: PrefixStats,
}

/// What the shrinks from snapshots did in one exploration (Milestone 340).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrefixStats {
    /// Runs that could take or use snapshots (reruns of failures and shrink candidates).
    pub runs: u64,
    /// Of them, the ones that continued from a snapshot.
    pub continued: u64,
    /// The snapshots taken, and the engine's wall seconds for them.
    pub taken: u64,
    pub snap_secs: f64,
    /// The guest clock of those runs from S1, and the part of it that the continued runs did
    /// not run again.
    pub clock: u64,
    pub skipped: u64,
    /// The wall seconds of those runs (with `--check-continued`: with their runs from S1).
    pub secs: f64,
    /// `--check-continued`: the runs compared with their run from S1, and what differed.
    pub checked: u64,
    pub differs: Vec<(String, String)>,
}

/// Which runs take and use snapshots (Milestone 340): a shrink candidate does both, a rerun of a
/// failure only takes them (it confirms the failure from S1), every other run neither.
fn prefix_role(tag: &str) -> Option<hydo_engine::PrefixReq> {
    let cand = crate::repeats::TAGS[1..].iter().any(|p| tag.starts_with(p));
    let rerun = tag.starts_with("repro");
    (cand || rerun).then_some(hydo_engine::PrefixReq {
        continue_: cand,
        take: true,
        // Milestone 536 (tentative number): a failure's run again runs the reported schedule
        // as given, so that it repeats the first run
        exact: rerun,
        ..hydo_engine::PrefixReq::default()
    })
}

#[derive(Default)]
struct CacheState {
    map: HashMap<(String, String, String), Value>,
    pos: u64,
}

// ---------------------------------------------------------------- the quiet window
static QUIET: Mutex<()> = Mutex::new(());
static QUIET_WAITED: Mutex<f64> = Mutex::new(0.0);
const QUIET_MAX: Duration = Duration::from_secs(7200);

/// Seconds the pool waited for quiet windows (the summary's quiet_wait_s).
pub fn quiet_waited() -> f64 {
    *QUIET_WAITED.lock().expect("lock")
}

/// While the quiet file (`HYDO_QUIET_FILE`) exists start no new VM: wait, checking every 30 s,
/// at most 2 hours.
pub fn quiet_wait(file: Option<&Path>) {
    let Some(f) = file else {
        return;
    };
    if !f.exists() {
        return;
    }
    let _g = QUIET.lock().expect("lock");
    let t0 = Instant::now();
    if f.exists() {
        eprintln!("quiet window ({}): waiting", f.display());
    }
    while f.exists() && t0.elapsed() < QUIET_MAX {
        std::thread::sleep(Duration::from_secs(30));
    }
    *QUIET_WAITED.lock().expect("lock") += t0.elapsed().as_secs_f64();
}

// ---------------------------------------------------------------- RESULT lines as explore.py read them
fn result_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // explore.py accepted extras starting tj|xt|pct|qn; hvx_explore also prints qbn= with bursts
    // (qb=), which made every --bursts run an "ERROR worker" there: qbn is accepted here.
    // An agent image's run (M126) also has the lock-step facts stops= typed= inh= and its control
    // hash ctl=; shell images never print them.
    R.get_or_init(|| {
        Regex::new(r"^RESULT (\S+) fp=(\S+) wfp=(\S+) secs=(\S+)((?: (?:tj|xt|pct|qbn|qn|stops=|typed=|inh=|ctl=)\S+)*) verdict=(.*)$")
            .expect("pattern")
    })
}

/// A worker's answer that is not a RESULT line: explore.py's "ERROR worker: <repr(line)>".
pub fn error_result(raw: &str, worker: usize) -> Res {
    let mut r = obj();
    r.insert("fp".into(), json!("0"));
    r.insert("secs".into(), json!(0));
    r.insert(
        "verdict".into(),
        json!(format!("ERROR worker: {}", repr(raw))),
    );
    r.insert("worker".into(), json!(worker));
    r
}

fn extras(r: &mut Res, ex: &str, xt: bool) {
    static TK: OnceLock<Regex> = OnceLock::new();
    static PF: OnceLock<Regex> = OnceLock::new();
    static XN: OnceLock<Regex> = OnceLock::new();
    static QN: OnceLock<Regex> = OnceLock::new();
    let tk = TK.get_or_init(|| Regex::new(r"tjk=(\d+)-(\d+) tjn=(\d+)").expect("p"));
    if let Some(c) = tk.captures(ex) {
        r.insert("tjk".into(), json!([num(&c[1]), num(&c[2])]));
        r.insert("tjn".into(), json!(num(&c[3])));
    }
    if !xt {
        return;
    }
    let pf = PF.get_or_init(|| Regex::new(r"pctf=(\d+) pctw=(\d+)").expect("p"));
    if let Some(c) = pf.captures(ex) {
        r.insert("pctf".into(), json!(num(&c[1])));
        r.insert("pctw".into(), json!(num(&c[2])));
    }
    let xn = XN.get_or_init(|| Regex::new(r"xtn=(\d+)").expect("p"));
    if let Some(c) = xn.captures(ex) {
        r.insert("xtn".into(), json!(num(&c[1])));
    }
    let qn = QN.get_or_init(|| Regex::new(r"qn=(\d+)").expect("p"));
    if let Some(c) = qn.captures(ex) {
        r.insert("qn".into(), json!(num(&c[1])));
    }
}

fn num(s: &str) -> Value {
    s.parse::<u64>().map(Value::from).unwrap_or(Value::Null)
}

/// explore.py `Worker.parse_result`: a RESULT line -> the result dict.
/// The key of a run's result that holds the schedule the worker ran, when it is not the one
/// given ([`hydo_engine::Worker::ran_as`], Milestone 524, tentative number). A failure's record
/// takes its schedule from it, and so does the run's record in `events.jsonl`.
pub const RAN_AS: &str = "schedule";

pub fn parse_result(line: &str, worker: usize) -> Res {
    let Some(c) = result_re().captures(line.trim()) else {
        return error_result(line, worker);
    };
    let mut r = obj();
    r.insert("fp".into(), json!(&c[2]));
    r.insert("wfp".into(), json!(&c[3]));
    r.insert("secs".into(), fl(c[4].parse::<f64>().unwrap_or(0.0)));
    r.insert("verdict".into(), json!(&c[6]));
    r.insert("worker".into(), json!(worker));
    extras(&mut r, &c[5], true);
    if let Some(ctl) = c[5]
        .split(' ')
        .find_map(|w| w.strip_prefix("ctl="))
        .filter(|v| !v.is_empty())
    {
        r.insert("ctl".into(), json!(ctl));
    }
    r
}

// ---------------------------------------------------------------- consoles
/// A console as Python's text mode reads it: lossy UTF-8, `\r\n` and `\r` as `\n`.
pub fn read_text(p: &Path) -> Option<String> {
    let b = std::fs::read(p).ok()?;
    Some(
        String::from_utf8_lossy(&b)
            .replace("\r\n", "\n")
            .replace('\r', "\n"),
    )
}

pub fn console(outdir: &Path, tag: &str, suffix: &str) -> PathBuf {
    outdir.join("consoles").join(format!("{tag}{suffix}.log"))
}

/// explore.py `host_checks`: the history checks (hydo-history) of a run whose console declares
/// them (HYDO-CHECK); their findings and records go into the result (the run's record reports
/// them, the property table reads the records), and the combined verdict replaces the guest's
/// (kept as `guest_verdict`).
pub fn host_checks(h: &Host, tag: &str, res: &mut Res) {
    let d = h.outdir.join("consoles");
    let srcs = hydo_history::console_sources(&d, tag);
    if !hydo_history::has_checks(&srcs) {
        return;
    }
    let verdict = res.get("verdict").cloned().unwrap_or(Value::Null);
    let r =
        match hydo_history::run_checks(&srcs, verdict.as_str(), hydo_history::DEFAULT_BUDGET, None)
        {
            Ok(r) => r,
            Err(e) => {
                // where hydohist.py raised: explore.py stopped with a traceback
                eprintln!("hydo-explore: history checks of {tag}: {e}");
                crate::exit_die();
            }
        };
    crate::results::keep_checks(res, &r);
    res.insert("guest_verdict".into(), verdict);
    res.insert("verdict".into(), json!(r.verdict));
}

/// explore.py `host_errlog`: the error-log analysis (hydo-errors) of a run whose console carries
/// records; it goes into the result (the analysis, for the run's record; errors_new,
/// errors_known, and with `unknown: fail` an OK verdict becomes a VIOLATION).
pub fn host_errlog(h: &Host, tag: &str, text: &str, res: &mut Res) {
    let Some(known) = &h.known else { return };
    if res
        .get("verdict")
        .map(py_str)
        .unwrap_or_default()
        .starts_with("ERROR worker")
    {
        return;
    }
    let prefix = h.outdir.join("consoles").join(tag);
    if let Some(an) = errlog::analyse(&prefix, text, known) {
        res.insert(crate::results::ERRLOG.into(), an.to_json());
        hydo_errors::apply(res, Some(&an), known);
    }
}

/// The function contracts of a run (Milestone 241): the engine's records judged with the
/// image's plan; a broken clause is a finding and turns an OK verdict into a VIOLATION.
pub fn host_contracts(h: &Host, tag: &str, res: &mut Res) {
    let Some(plan) = &h.contracts else { return };
    let p = h
        .outdir
        .join("consoles")
        .join(format!("{tag}{}", hydo_contracts::plan::RECORDS_SUFFIX));
    if let Err(e) = crate::contracts::fold(plan, &p, res) {
        eprintln!("hydo-explore: contracts of {tag}: {e}");
    }
}

/// Whether a run's consoles carried error-log records (explore.py `errlog_of(...) is not None`).
pub fn has_errlog(r: &Res) -> bool {
    r.contains_key(crate::results::ERRLOG)
}

// ---------------------------------------------------------------- the pool
pub const CACHED_TAGS: [&str; 2] = ["seed-", "fctrace-"];

impl Pool {
    /// The result cache (`HYDO_EXPLORE_CACHE`).
    fn cache_file(&self) -> Option<PathBuf> {
        self.host.pool.cache.clone()
    }

    /// Start `n` workers of `engine` for `spec`; each boots in its own thread.
    pub fn new(
        engine: Arc<dyn Engine + Send + Sync>,
        spec: BootSpec,
        n: usize,
        host: Host,
        cache_image: String,
        cache_engine: String,
    ) -> Pool {
        let _ = std::fs::create_dir_all(host.outdir.join("consoles"));
        let q = Arc::new((
            Mutex::new(Queue {
                alive: n,
                ..Queue::default()
            }),
            Condvar::new(),
        ));
        let boot_secs = Arc::new(Mutex::new(vec![None; n]));
        let repeats = Arc::new(Mutex::new(Repeats::default()));
        let prefix = Arc::new(Mutex::new(Prefix::default()));
        let ledger = Arc::new(Mutex::new(Ledger {
            workers: vec![WorkerTime::default(); n],
            jobs: HashMap::new(),
        }));
        let mut threads = Vec::new();
        for i in 0..n {
            let (q2, eng, sp, h, bs, rp, lg, px) = (
                q.clone(),
                engine.clone(),
                spec.clone(),
                host.clone(),
                boot_secs.clone(),
                repeats.clone(),
                ledger.clone(),
                prefix.clone(),
            );
            threads.push(std::thread::spawn(move || {
                worker_main(i, n, q2, eng, sp, h, bs, rp, lg, px)
            }));
        }
        let p = Pool {
            q,
            threads,
            boot_secs,
            ledger,
            host,
            cache: Mutex::new(CacheState::default()),
            cache_hits: Mutex::new(0),
            cache_image,
            cache_engine,
            repeats,
            prefix,
        };
        p.cache_load();
        p
    }

    /// Answer a first run or a shrink candidate whose schedule this pool already ran with the
    /// earlier result, without a VM (Milestone 339; off until the explorer turns it on).
    pub fn answer_repeats(&self, on: bool) {
        self.repeats.lock().expect("lock").set_on(on);
    }

    /// Shrinks from snapshots (Milestone 340): `on` turns them on, `check` compares every run
    /// that took or used a snapshot with its run from S1. Set before the first job.
    pub fn shrink_from_snapshots(&self, on: bool, check: bool, keep: usize, per_run: usize) {
        let mut p = self.prefix.lock().expect("lock");
        p.on = on || check;
        p.check = check;
        p.keep = keep;
        p.per_run = per_run;
    }

    /// What the shrinks from snapshots did so far.
    pub fn prefix_stats(&self) -> PrefixStats {
        self.prefix.lock().expect("lock").stats.clone()
    }

    /// (runs answered with an earlier result, the seconds of those earlier runs)
    pub fn repeat_stats(&self) -> (u64, f64) {
        self.repeats.lock().expect("lock").stats()
    }

    /// Submit one run: Some(its answer) when an earlier run of its schedule answers it, None
    /// when it runs in a VM or waits for the same schedule's run in flight (its answer then
    /// comes on the job's `reply`, and `pending` counts it).
    fn submit(&self, job: Job, prio: Prio, pending: &mut usize) -> Option<Done> {
        let ask = self.repeats.lock().expect("lock").ask(
            &self.host.outdir,
            &job.tag,
            &job.text,
            &job.reply,
            &job.cancel,
        );
        match ask {
            Ask::Ready(r) => return Some((job.tag, job.text, r)),
            Ask::Wait => {
                *pending += 1;
                return None;
            }
            Ask::Run => {}
        }
        *pending += 1;
        self.push(job, prio);
        None
    }

    /// The pool's workers: all of its threads, or those its [`MemGate`] let start once it decided.
    pub fn workers(&self) -> usize {
        self.host
            .mem
            .allowed()
            .map_or(self.threads.len(), |a| a.min(self.threads.len()))
    }

    fn push(&self, job: Job, prio: Prio) {
        // Milestone 328: a stop of the explorer from here on is no refusal (exit status 5)
        crate::mark_started();
        let (m, cv) = &*self.q;
        let mut q = m.lock().expect("lock");
        if q.alive == 0 {
            drop(q);
            let raw = "";
            let res = error_result(raw, 0);
            deliver(&self.repeats, &self.host.outdir, job, res);
            return;
        }
        match prio {
            Prio::High => q.high.push_back(job),
            Prio::Low => q.low.push_back(job),
            Prio::Later => q.later.push_back(job),
        }
        cv.notify_one();
    }

    fn cache_load(&self) {
        let Some(f) = self.cache_file() else { return };
        let Ok(mut fh) = std::fs::File::open(&f) else {
            return;
        };
        use std::io::{Read, Seek, SeekFrom};
        let mut st = self.cache.lock().expect("lock");
        if fh.seek(SeekFrom::Start(st.pos)).is_err() {
            return;
        }
        let mut text = String::new();
        let _ = fh.read_to_string(&mut text);
        for line in text.split_inclusive('\n') {
            if !line.ends_with('\n') {
                break;
            }
            st.pos += line.len() as u64;
            if let Ok(rec) = serde_json::from_str::<Value>(line) {
                // a result of another fingerprint epoch is not this hydo's answer (M155; an entry
                // without one was written before M155, epoch 1)
                if hydo_image::comparable(rec["epoch"].as_u64())
                    != hydo_image::Compare::Fingerprints
                {
                    continue;
                }
                let k = (
                    py_str(&rec["image"]),
                    py_str(&rec["engine"]),
                    py_str(&rec["text"]),
                );
                st.map.insert(k, rec);
            }
        }
    }

    fn cache_key(&self, text: &str) -> (String, String, String) {
        (
            self.cache_image.clone(),
            self.cache_engine.clone(),
            text.to_string(),
        )
    }

    fn cache_get(&self, tag: &str, text: &str) -> Option<Res> {
        self.cache_file()?;
        if !CACHED_TAGS.iter().any(|p| tag.starts_with(p)) {
            return None;
        }
        let rec = self
            .cache
            .lock()
            .expect("lock")
            .map
            .get(&self.cache_key(text))
            .cloned()?;
        let cons = rec["consoles"].as_object()?;
        if !cons.values().all(|c| Path::new(&py_str(c)).exists()) {
            return None;
        }
        let mut r = rec["result"].as_object()?.clone();
        for (suffix, c) in cons {
            if suffix == ".checks" {
                // a cache written before M115 kept the history checks' records as a console
                if !r.contains_key(crate::results::CHECK_RECORDS) {
                    let lines: Vec<Value> = read_text(Path::new(&py_str(c)))
                        .unwrap_or_default()
                        .lines()
                        .map(|l| json!(l))
                        .collect();
                    r.insert(crate::results::CHECK_RECORDS.into(), Value::Array(lines));
                }
                continue;
            }
            let _ = std::fs::copy(py_str(c), console(&self.host.outdir, tag, suffix));
        }
        r.insert("cached".into(), json!(true));
        if r.contains_key("errors_new") {
            if let Some(v) = r.remove("pre_errlog_verdict") {
                r.insert("verdict".into(), v);
            }
            r.remove("errors_new");
            r.remove("errors_known");
            host_errlog(&self.host, tag, text, &mut r);
        }
        *self.cache_hits.lock().expect("lock") += 1;
        Some(r)
    }

    fn cache_put(&self, tag: &str, text: &str, res: &Res) {
        let Some(f) = self.cache_file() else { return };
        if !CACHED_TAGS.iter().any(|p| tag.starts_with(p))
            || py_str(res.get("verdict").unwrap_or(&Value::Null)).starts_with("ERROR worker")
        {
            return;
        }
        let d = PathBuf::from(format!("{}.d", f.display()));
        let _ = std::fs::create_dir_all(&d);
        let (image, engine, _) = self.cache_key(text);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|x| x.as_nanos())
            .unwrap_or(0);
        let h = {
            use sha2::{Digest, Sha256};
            let x = Sha256::digest(format!("{image}|{engine}|{text}|{nonce}").as_bytes());
            x.iter().map(|b| format!("{b:02x}")).collect::<String>()[..16].to_string()
        };
        let mut cons = Map::new();
        // the history checks' records are in the result itself (results::CHECK_RECORDS)
        for suffix in ["", ".recovery"] {
            let src = console(&self.host.outdir, tag, suffix);
            if src.exists() {
                let dst = d.join(format!("{h}{suffix}.log"));
                let _ = std::fs::copy(&src, &dst);
                cons.insert(suffix.into(), json!(dst.display().to_string()));
            }
        }
        let rec = json!({"image": image, "engine": engine, "text": text, "result": res, "consoles": cons, "epoch": hydo_image::EPOCH});
        if let Ok(mut fh) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&f)
        {
            let _ = fh.write_all((dumps_line(&rec) + "\n").as_bytes());
        }
    }

    /// Submit items; their results arrive on the batch in completion order (cached ones first).
    pub fn batch(&self, items: &[(String, String)], high: bool) -> Batch<'_> {
        self.batch_prio(items, if high { Prio::High } else { Prio::Low })
    }

    /// [`Pool::batch`] in the queue `prio`.
    pub fn batch_prio(&self, items: &[(String, String)], prio: Prio) -> Batch<'_> {
        self.cache_load();
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut ready = VecDeque::new();
        let mut pending = 0;
        for (tag, text) in items {
            if let Some(r) = self.cache_get(tag, text) {
                ready.push_back((tag.clone(), text.clone(), r));
                continue;
            }
            let job = Job {
                tag: tag.clone(),
                text: text.clone(),
                reply: tx.clone(),
                cancel: cancel.clone(),
                search: None,
            };
            if let Some(d) = self.submit(job, prio, &mut pending) {
                ready.push_back(d);
            }
        }
        Batch {
            pool: self,
            ready,
            rx,
            tx,
            pending,
            cancel,
            prio,
        }
    }

    /// explore.py `Pool.run_all`: items -> {tag: (text, result)} (waits for all of them).
    pub fn run_all(
        &self,
        items: &[(String, String)],
        high: bool,
    ) -> HashMap<String, (String, Res)> {
        self.run_all_prio(items, if high { Prio::High } else { Prio::Low })
    }

    /// [`Pool::run_all`] in the queue `prio`.
    pub fn run_all_prio(
        &self,
        items: &[(String, String)],
        prio: Prio,
    ) -> HashMap<String, (String, Res)> {
        let mut b = self.batch_prio(items, prio);
        let mut out = HashMap::new();
        while let Some((tag, text, r)) = b.next_done() {
            out.insert(tag, (text, r));
        }
        out
    }

    /// The state search's runs (docs/design/state-search.md), never from the cache: each result
    /// has `state` (the snapshots taken, the features, the guest clock, an invalid branch's
    /// reason) and `job_s` (the worker's wall time for the job). The search runs on one worker,
    /// which holds its snapshots, so the jobs run in the order given.
    pub fn run_search(
        &self,
        items: &[(String, String, hydo_engine::SearchReq)],
    ) -> HashMap<String, (String, Res)> {
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        for (tag, text, req) in items {
            self.push(
                Job {
                    tag: tag.clone(),
                    text: text.clone(),
                    reply: tx.clone(),
                    cancel: cancel.clone(),
                    search: Some(req.clone()),
                },
                Prio::Low,
            );
        }
        let mut out = HashMap::new();
        for _ in items {
            match rx.recv() {
                Ok((tag, text, r)) => {
                    out.insert(tag, (text, r));
                }
                Err(_) => break,
            }
        }
        out
    }

    pub fn close(self) {
        {
            let (m, cv) = &*self.q;
            m.lock().expect("lock").closed = true;
            cv.notify_all();
        }
        for t in self.threads {
            let _ = t.join();
        }
    }

    pub fn mean_boot(&self) -> f64 {
        let b: Vec<f64> = self
            .boot_secs
            .lock()
            .expect("lock")
            .iter()
            .flatten()
            .copied()
            .collect();
        b.iter().sum::<f64>() / (b.len().max(1) as f64)
    }
}

pub struct Batch<'a> {
    pool: &'a Pool,
    ready: VecDeque<Done>,
    rx: Receiver<Done>,
    tx: Sender<Done>,
    pending: usize,
    cancel: Arc<AtomicBool>,
    prio: Prio,
}

impl Batch<'_> {
    /// The rest of this batch is not needed: queued jobs are dropped unrun (running ones finish).
    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.pending = 0;
        self.ready.clear();
    }

    /// Add one more run to this batch (a sliding window: the benchmark runner keeps a fixed number
    /// of schedules in flight and submits the next one as each finishes). Like the batch's own
    /// items, a cached first run is answered at once.
    pub fn add(&mut self, tag: &str, text: &str) {
        if let Some(r) = self.pool.cache_get(tag, text) {
            self.ready.push_back((tag.to_string(), text.to_string(), r));
            return;
        }
        let job = Job {
            tag: tag.to_string(),
            text: text.to_string(),
            reply: self.tx.clone(),
            cancel: self.cancel.clone(),
            search: None,
        };
        if let Some(d) = self.pool.submit(job, self.prio, &mut self.pending) {
            self.ready.push_back(d);
        }
    }

    /// The next finished run of this batch, None when all are done.
    pub fn next_done(&mut self) -> Option<Done> {
        if let Some(d) = self.ready.pop_front() {
            return Some(d);
        }
        if self.pending == 0 {
            return None;
        }
        let (tag, text, r) = self.rx.recv().ok()?;
        self.pending -= 1;
        self.pool.cache_put(&tag, &text, &r);
        Some((tag, text, r))
    }
}

/// [`take`] for a worker that keeps snapshots for shrinks (Milestone 340): among the jobs at the
/// front of the queue that would start now anyway (one per worker), the one this worker would
/// continue from the deepest snapshot; the first job when it continues none of them. It never
/// waits for a job that another worker could take, so no worker stays idle for it.
fn take_for(q: &(Mutex<Queue>, Condvar), w: &mut dyn Worker, workers: usize) -> Option<Job> {
    let (m, cv) = q;
    let front: Vec<(usize, String, String)> = {
        let mut g = m.lock().expect("lock");
        loop {
            if !g.is_empty() {
                break;
            }
            if g.closed {
                return None;
            }
            g = cv.wait(g).expect("lock");
        }
        g.in_order()
            .take(workers.max(1))
            .enumerate()
            .filter(|(_, j)| j.search.is_none() && prefix_role(&j.tag).is_some_and(|r| r.continue_))
            .map(|(i, j)| (i, j.tag.clone(), j.text.clone()))
            .collect()
    };
    let mut best: Option<(u64, String)> = None;
    for (_, tag, text) in &front {
        let Ok(s) = Schedule::parse(text) else {
            continue;
        };
        let g = w.prefix_gain(&s);
        if g > 0 && best.as_ref().is_none_or(|b| g > b.0) {
            best = Some((g, tag.clone()));
        }
    }
    let mut g = m.lock().expect("lock");
    if let Some((_, tag)) = best {
        if let Some(j) = g.remove_tag(&tag) {
            return Some(j);
        }
    }
    loop {
        if let Some(j) = g.pop() {
            return Some(j);
        }
        if g.closed {
            return None;
        }
        g = cv.wait(g).expect("lock");
    }
}

fn take(q: &(Mutex<Queue>, Condvar)) -> Option<Job> {
    let (m, cv) = q;
    let mut g = m.lock().expect("lock");
    loop {
        if let Some(j) = g.pop() {
            return Some(j);
        }
        if g.closed {
            return None;
        }
        g = cv.wait(g).expect("lock");
    }
}

fn start(i: usize, engine: &dyn Engine, spec: &BootSpec, h: &Host) -> Option<Box<dyn Worker>> {
    let outdir = &h.outdir;
    quiet_wait(h.pool.quiet_file.as_deref());
    let err = outdir.join(format!("worker-{i}.err"));
    let before = std::fs::metadata(&err).map(|m| m.len()).unwrap_or(0);
    let started = h.boots.through(|| engine.start(spec, &err));
    match started {
        Ok(w) => {
            if let Some(want) = &h.device {
                if let Some(msg) = device_mismatch(&text_after(&err, before), want, i, outdir) {
                    eprintln!("{msg}");
                    drop(w);
                    crate::exit_die_with(&msg);
                }
            }
            Some(w)
        }
        Err(e) => {
            let line = match &e {
                EngineError::NotReady(l) => l.clone(),
                other => other.to_string(),
            };
            eprintln!("worker {i} failed to start: {}", repr(&line));
            None
        }
    }
}

/// Milestone 420: how many more times a worker runs a schedule whose run the host's lack of
/// memory ended ([`hydo_engine::is_host_error`]), each after a longer wait (`HYDO_HOST_RETRY_S`
/// seconds, then twice that). A run that still ends so counts as not run, never as a failure.
pub const HOST_RETRIES: usize = 2;

/// A worker thread: boot, then run jobs until the queue closes.
#[allow(clippy::too_many_arguments)]
fn worker_main(
    i: usize,
    workers: usize,
    q: Arc<(Mutex<Queue>, Condvar)>,
    engine: Arc<dyn Engine + Send + Sync>,
    spec: BootSpec,
    h: Host,
    boot: Arc<Mutex<Vec<Option<f64>>>>,
    reps: Arc<Mutex<Repeats>>,
    ledger: Arc<Mutex<Ledger>>,
    prefix: Arc<Mutex<Prefix>>,
) {
    // Milestone 340: whether this worker's engine keeps snapshots for shrinks (it says so at
    // its first such run)
    let mut keeps = true;
    // Milestone 336: the worker's time, on the host's clock
    let born = Instant::now();
    let mut tm = WorkerTime::default();
    let done = |tm: &mut WorkerTime| {
        tm.life_s = born.elapsed().as_secs_f64();
        if let Some(x) = ledger.lock().expect("lock").workers.get_mut(i) {
            *x = tm.clone();
        }
    };
    // Milestone 500 (tentative number): a worker past the first ones starts when the memory of
    // the first ones leaves room for it. The wait counts as starting the engine, as a wait for
    // a lock or for memory inside an engine's start does (Milestone 504, tentative number).
    let t = Instant::now();
    if !h
        .mem
        .admit(i, || q.0.lock().map(|g| g.closed).unwrap_or(true))
    {
        tm.starting_s += t.elapsed().as_secs_f64();
        done(&mut tm);
        give_up(&q, &reps, &h.outdir);
        return;
    }
    let mut w = start(i, engine.as_ref(), &spec, &h);
    tm.starting_s += t.elapsed().as_secs_f64();
    if let Some(x) = &w {
        boot.lock().expect("lock")[i] = Some(x.boot_secs());
    }
    // Milestone 504 (tentative number): the first workers report to the memory gate once they
    // hold S1, not after their first run: a worker's snapshots hold the pages of its boot then
    h.mem.report(i, w.as_ref().and_then(|x| x.held_mib()));
    if w.is_none() {
        done(&mut tm);
        give_up(&q, &reps, &h.outdir);
        return;
    }
    loop {
        let (on, check, keep, per_run) = {
            let p = prefix.lock().expect("lock");
            (p.on && keeps, p.check, p.keep, p.per_run)
        };
        let job = match (on, w.as_mut()) {
            (true, Some(wk)) => take_for(&q, wk.as_mut(), workers),
            _ => take(&q),
        };
        let Some(job) = job else { break };
        // a cancelled run still runs when another run of its schedule waits for it (M339)
        if job.cancel.load(Ordering::SeqCst)
            && !reps.lock().expect("lock").needed(&job.tag, &job.text)
        {
            continue;
        }
        let t = Instant::now();
        quiet_wait(h.pool.quiet_file.as_deref());
        tm.waiting_s += t.elapsed().as_secs_f64();
        let job_t0 = Instant::now();
        let mut restart_s = 0.0;
        let mut res = None;
        let mut state: Option<(hydo_engine::SearchRun, f64)> = None;
        let mut pre: Option<(hydo_engine::PrefixRun, f64)> = None;
        // Milestone 420: the runs that the host's lack of memory ended, run again after a wait
        let mut host_tries = 0usize;
        let mut attempt = 0usize;
        // Milestone 461 (tentative number): a line on stderr while the run takes long
        let _watch = crate::slow::Watch::start(i, &job.tag, &job.text, spec.vcpus, engine.kind());
        while attempt < 2 {
            let Some(wk) = w.as_mut() else { break };
            let r = match Schedule::parse(&job.text) {
                // a schedule the engine refuses (a combination its module refuses, a host token
                // it cannot apply): no run, and a verdict that is never a finding (M208)
                Ok(s) => match hydo_engine::refusal_on(engine.kind(), spec.vcpus, spec.epoch, &s) {
                    Some(why) => {
                        res = Some(parse_result(
                            &format!(
                                "RESULT {} fp=0 wfp=0 secs=0 verdict=ERROR refused: {why}",
                                job.tag
                            ),
                            i,
                        ));
                        break;
                    }
                    None => match &job.search {
                        None => match prefix_role(&job.tag).filter(|_| on) {
                            Some(mut req) => {
                                req.check = check;
                                req.keep = keep;
                                req.per_run = per_run;
                                let t0 = Instant::now();
                                match wk.run_prefix(&job.tag, &s, &req) {
                                    Ok((rr, pr)) => {
                                        pre = Some((pr, t0.elapsed().as_secs_f64()));
                                        Ok(rr)
                                    }
                                    // an engine without such snapshots: every run from S1
                                    Err(EngineError::Unsupported(_)) => {
                                        keeps = false;
                                        if req.exact {
                                            wk.run_exact(&job.tag, &s)
                                        } else {
                                            wk.run(&job.tag, &s)
                                        }
                                    }
                                    Err(e) => Err(e),
                                }
                            }
                            None if job.tag.starts_with("repro") => wk.run_exact(&job.tag, &s),
                            None => wk.run(&job.tag, &s),
                        },
                        Some(req) => {
                            let t0 = Instant::now();
                            wk.run_search(&job.tag, &s, req).map(|(rr, sr)| {
                                state = Some((sr, t0.elapsed().as_secs_f64()));
                                rr
                            })
                        }
                    },
                },
                Err(e) => {
                    // a schedule the engines would refuse: no run (explore.py sent it and
                    // got the engine's own error verdict)
                    res = Some(parse_result(
                        &format!(
                            "RESULT {} fp=0 wfp=0 secs=0 verdict=ERROR refused: {}",
                            job.tag, e.message
                        ),
                        i,
                    ));
                    break;
                }
            };
            match r {
                Ok(rr) => {
                    let mut got = parse_result(&rr.line, i);
                    // Milestone 524 (tentative number): the schedule that the worker ran, when it
                    // is not the one given (the loops of its boot in `loop=`)
                    if let Some(ran) = wk.ran_as() {
                        got.insert(RAN_AS.into(), json!(ran.to_string()));
                    }
                    // Milestone 453 (tentative number): `--first-run`'s folder keeps the line
                    if job.tag == crate::run::FIRST_RUN_TAG {
                        got.insert("line".into(), json!(rr.line));
                    }
                    let v = py_str(got.get("verdict").unwrap_or(&Value::Null));
                    if hydo_engine::is_host_error(&v) && host_tries < HOST_RETRIES {
                        host_tries += 1;
                        let wait = h.pool.host_retry_s * host_tries as u64;
                        eprintln!(
                            "worker {i}: the host had no memory for {}'s VM ({v}); running it again \
                             in {wait} s (try {} of {})",
                            job.tag,
                            host_tries + 1,
                            HOST_RETRIES + 1
                        );
                        std::thread::sleep(std::time::Duration::from_secs(wait));
                        state = None;
                        pre = None;
                        continue;
                    }
                    res = Some(got);
                    break;
                }
                Err(EngineError::Protocol(line))
                    if !EngineError::Protocol(line.clone()).engine_gone() =>
                {
                    res = Some(parse_result(&line, i));
                    break;
                }
                Err(e) => {
                    // Milestone 449: the engine's end first, which says whether a person stopped
                    // it (`kill <pid>` of engines.txt): then the run counts as the engine's
                    // error and does not go again, and a new engine takes the next schedule
                    let t = Instant::now();
                    if let Some(old) = w.take() {
                        let _ = old.close();
                    }
                    let stopped = hydo_engine::children::take_stopped_by();
                    if let Some(sig) = stopped {
                        eprintln!(
                            "worker {i}: the engine of {} was stopped (signal {sig}); the run \
                             counts as the engine's error, and a new engine takes the next schedule",
                            job.tag
                        );
                        res = Some(error_result(
                            &format!("the engine was stopped by signal {sig}"),
                            i,
                        ));
                    } else if attempt == 0 {
                        eprintln!(
                            "worker {i}: engine exited during {} ({e}); restarting it",
                            job.tag
                        );
                    }
                    w = start(i, engine.as_ref(), &spec, &h);
                    restart_s += t.elapsed().as_secs_f64();
                    tm.restarts += 1;
                    if attempt == 1 || stopped.is_some() {
                        break;
                    }
                    attempt += 1;
                }
            }
        }
        let mut res = res.unwrap_or_else(|| error_result("", i));
        if let Some((pr, secs)) = pre {
            let mut p = prefix.lock().expect("lock");
            let st = &mut p.stats;
            st.runs += 1;
            st.continued += u64::from(pr.from.is_some());
            st.taken += pr.taken;
            st.snap_secs += pr.snap_secs;
            st.clock += pr.clock;
            st.skipped += pr.skipped;
            st.secs += secs;
            if pr.checked {
                st.checked += 1;
                if let Some(d) = pr.differs {
                    eprintln!(
                        "hydo explore: {} from a snapshot differs from its run from S1: {d}",
                        job.tag
                    );
                    st.differs.push((job.tag.clone(), d));
                }
            }
        }
        if let Some((sr, secs)) = state {
            res.insert("state".into(), search_json(&sr));
            res.insert("job_s".into(), json!(secs));
        }
        if !py_str(&res["verdict"]).starts_with("ERROR worker") {
            host_checks(&h, &job.tag, &mut res);
            host_contracts(&h, &job.tag, &mut res);
            host_errlog(&h, &job.tag, &job.text, &mut res);
        }
        let job_s = (job_t0.elapsed().as_secs_f64() - restart_s).max(0.0);
        tm.starting_s += restart_s;
        tm.busy_s += job_s;
        tm.jobs += 1;
        ledger
            .lock()
            .expect("lock")
            .jobs
            .insert(job.tag.clone(), job_s);
        deliver(&reps, &h.outdir, job, res);
        if w.is_none() {
            done(&mut tm);
            give_up(&q, &reps, &h.outdir);
            return;
        }
    }
    if let Some(x) = w {
        let _ = x.close();
    }
    done(&mut tm);
}

/// A state search run's record as the result carries it.
fn search_json(sr: &hydo_engine::SearchRun) -> Value {
    json!({
        "snaps": sr.snaps.iter().map(|s| json!({
            "name": s.name, "stop": s.stop, "at": s.at, "new": s.new,
        })).collect::<Vec<_>>(),
        "features": sr.features,
        "clock": sr.clock,
        "clock0": sr.clock0,
        "ranges": sr.ranges.iter().map(|r| json!([r.0, r.1, r.2])).collect::<Vec<_>>(),
        "invalid": sr.invalid,
    })
}

/// This worker is gone: when it was the last one, answer every queued job with an error result.
fn give_up(q: &(Mutex<Queue>, Condvar), reps: &Mutex<Repeats>, outdir: &Path) {
    let (m, _) = q;
    let mut g = m.lock().expect("lock");
    g.alive -= 1;
    if g.alive > 0 {
        return;
    }
    let mut jobs: Vec<Job> = g.high.drain(..).collect();
    jobs.extend(g.low.drain(..));
    jobs.extend(g.later.drain(..));
    drop(g);
    for j in jobs {
        deliver(reps, outdir, j, error_result("", 0));
    }
}

/// Send a finished run's result, and the same result to every run that waits for its schedule
/// (Milestone 339).
fn deliver(reps: &Mutex<Repeats>, outdir: &Path, job: Job, res: Res) {
    let more = reps
        .lock()
        .expect("lock")
        .finish(outdir, &job.tag, &job.text, &res);
    let _ = job.reply.send((job.tag, job.text, res));
    for (tx, d) in more {
        let _ = tx.send(d);
    }
}

#[cfg(test)]
mod device_tests {
    use super::{device_mismatch, text_after};
    use std::path::Path;

    const NOTE: &str =
        "hydo-hvx: the device /dev/hvx (module hvx, srcversion 91D86B693F4D4035C368F9B)";

    #[test]
    fn another_device_than_the_named_one_stops() {
        let diag = format!("hydo-hvx: booting\n{NOTE}\nREADY\n");
        let m = device_mismatch(&diag, "/dev/hvxsb", 2, Path::new("/x/out")).expect("mismatch");
        assert!(
            m.contains("worker 2's engine opened /dev/hvx (module hvx)"),
            "{m}"
        );
        assert!(m.contains("names (/dev/hvxsb)"), "{m}");
        assert!(m.contains("/x/out/worker-2.err"), "{m}");
    }

    #[test]
    fn the_named_device_or_no_line_passes() {
        assert_eq!(device_mismatch(NOTE, "/dev/hvx", 0, Path::new("o")), None);
        let side = "hydo-hvx: the device /dev/hvxsb (module hvxsb, srcversion unknown)";
        assert_eq!(device_mismatch(side, "/dev/hvxsb", 0, Path::new("o")), None);
        // an engine older than Milestone 494 names no device
        assert_eq!(
            device_mismatch("READY boot_secs=1\n", "/dev/hvxsb", 0, Path::new("o")),
            None
        );
    }

    #[test]
    fn only_the_lines_of_this_start_count() {
        let d = std::env::temp_dir().join(format!("hydo-devtest-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("worker-0.err");
        // an earlier pool in the same folder ran on the main module
        std::fs::write(&f, format!("{NOTE}\n")).unwrap();
        let before = std::fs::metadata(&f).unwrap().len();
        let side = "hydo-hvx: the device /dev/hvxsb (module hvxsb, srcversion 1)\n";
        std::fs::write(&f, format!("{NOTE}\n{side}")).unwrap();
        let t = text_after(&f, before);
        assert_eq!(t, side);
        assert_eq!(device_mismatch(&t, "/dev/hvxsb", 0, &d), None);
        assert!(device_mismatch(&text_after(&f, 0), "/dev/hvxsb", 0, &d).is_some());
        assert_eq!(text_after(&d.join("none"), 0), "");
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod mem_gate_tests {
    use super::{extras_that_fit, hvx_extras, side_by_side, MemGate};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    /// Milestone 500 (tentative number): the measures of the KVM runners.
    #[test]
    fn the_extras_keep_twice_what_a_worker_used() {
        // one worker of the 16-service system took about 2,000 MiB of 15,472
        assert_eq!(extras_that_fit(15472, 13472, 1, 3), (3, 2000));
        assert_eq!(extras_that_fit(15472, 13472, 1, 2), (2, 2000));
        // three voting workers took 3,900 MiB of 15,242: one more of at most one
        assert_eq!(extras_that_fit(15242, 11342, 3, 1), (1, 1300));
        // a worker that used little counts 256 MiB
        assert_eq!(extras_that_fit(8000, 7990, 1, 9), (9, 256));
        // no room: none, also when the memory grew or is unknown (0)
        assert_eq!(extras_that_fit(6000, 1500, 1, 3).0, 0);
        assert_eq!(extras_that_fit(6000, 0, 1, 3).0, 0);
        assert_eq!(extras_that_fit(4000, 5000, 1, 3), (3, 256));
    }

    /// Milestone 525 (tentative number): an hvx pool's gate counts each worker's VM once and its
    /// engine's snapshots twice, from the lower of the memory available now and what stays once
    /// the first workers hold theirs.
    #[test]
    fn an_hvx_gate_counts_the_vm_once_and_the_snapshots_twice() {
        // the voting app: VMs of 4,737 MiB, 1,300 MiB of snapshots; two workers started with
        // 30,300 MiB available. Each counts 4,737 + 256 + 2 x 1,300 = 7,593 MiB, so 15,114 MiB
        // stay; one more fits beside 5,761 MiB kept free
        assert_eq!(hvx_extras(30300, 18000, 2, 6, 4737, 1300), (1, 7593, 15114));
        // a worker's first VM still in the making: what stays decides, not the memory now
        assert_eq!(hvx_extras(30300, 27000, 2, 6, 4737, 1300).0, 1);
        // another session took memory meanwhile: the memory now decides
        assert_eq!(hvx_extras(30300, 12000, 2, 6, 4737, 1300), (0, 7593, 12000));
        // the four-service stack's 5 first workers (609 MiB each) leave no room for a sixth
        assert_eq!(hvx_extras(30604, 9633, 5, 2, 3329, 609).0, 0);
        // at most `most`
        assert_eq!(hvx_extras(60000, 60000, 1, 2, 1153, 100).0, 2);
        // the gate takes the most that a first worker's engine said
        let g = MemGate::reading_vm(2, 3, 30300, || Some(18000), Some(4737));
        g.report(0, Some(1200));
        g.report(1, Some(1300));
        assert!(g.admit(2, || false));
        assert!(!g.admit(3, || false));
        assert_eq!(g.allowed(), Some(3));
        // an engine that does not say what it holds: Milestone 500's rule
        let g = MemGate::reading_vm(1, 3, 10000, || Some(9000), Some(4737));
        g.report(0, None);
        assert!(g.admit(1, || false));
    }

    /// Milestone 504 (tentative number): the replays from fresh boots after an exploration.
    #[test]
    fn runs_side_by_side_fit_threads_and_memory() {
        // two replays of a 5,888 MiB guest on 4 threads and 15,400 MiB: both
        assert_eq!(side_by_side(2, 4, Some(15400), 6144), 2);
        // twice a measured worker of 1,868 MiB: 3 of 4 fit
        assert_eq!(side_by_side(4, 4, Some(13000), 3736), 3);
        // the threads limit, and at least 1 when nothing fits
        assert_eq!(side_by_side(4, 2, Some(64000), 1280), 2);
        assert_eq!(side_by_side(3, 4, Some(2000), 6144), 1);
        assert_eq!(side_by_side(3, 4, None, 6144), 3);
        assert_eq!(side_by_side(0, 4, None, 6144), 1);
    }

    #[test]
    fn the_first_workers_start_at_once_and_the_others_after_their_reports() {
        assert!(MemGate::default().admit(7, || false), "no gate");
        assert_eq!(MemGate::default().allowed(), None);
        // two workers took 6,000 MiB of 10,000: no third fits beside them
        let g = MemGate::reading(2, 3, 10000, || Some(4000));
        assert!(g.admit(0, || false));
        assert!(g.admit(1, || false));
        let late = {
            let g = g.clone();
            std::thread::spawn(move || g.admit(2, || false))
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!late.is_finished(), "the third waits for the reports");
        g.report(0, None);
        g.report(1, None);
        assert!(!late.join().unwrap());
        assert_eq!(g.allowed(), Some(2));
        // a pool whose queue closed before the reports: the waiting worker does not start
        let g = MemGate::reading(1, 3, 10000, || Some(9000));
        let closed = Arc::new(AtomicBool::new(false));
        let late = {
            let (g, c) = (g.clone(), closed.clone());
            std::thread::spawn(move || g.admit(1, move || c.load(Ordering::SeqCst)))
        };
        closed.store(true, Ordering::SeqCst);
        assert!(!late.join().unwrap());
        assert_eq!(g.allowed(), None);
        // one worker took 1,000 MiB of 10,000: 3 more fit, the fifth worker does not start
        g.report(0, None);
        assert!(g.admit(3, || false));
        assert!(!g.admit(4, || false));
        assert_eq!(g.allowed(), Some(4));
    }
}

#[cfg(test)]
mod boot_gate_tests {
    use super::BootGate;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn at_most_n_go_through_at_once() {
        for n in [1usize, 2, 0] {
            let g = BootGate::new(n);
            let inside = Arc::new(AtomicUsize::new(0));
            let most = Arc::new(AtomicUsize::new(0));
            let hs: Vec<_> = (0..6)
                .map(|_| {
                    let (g, inside, most) = (g.clone(), inside.clone(), most.clone());
                    std::thread::spawn(move || {
                        g.through(|| {
                            let now = inside.fetch_add(1, Ordering::SeqCst) + 1;
                            most.fetch_max(now, Ordering::SeqCst);
                            std::thread::sleep(std::time::Duration::from_millis(30));
                            inside.fetch_sub(1, Ordering::SeqCst);
                        })
                    })
                })
                .collect();
            for h in hs {
                h.join().unwrap();
            }
            let m = most.load(Ordering::SeqCst);
            if n == 0 {
                assert!(m >= 2, "no limit: {m}");
            } else {
                assert!(m <= n, "{m} inside with a gate of {n}");
            }
        }
    }
}
