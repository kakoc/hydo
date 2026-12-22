//! Inspection sessions (docs/design/inspect.md "Sessions"): `hydo inspect start` starts this
//! program again in the background (`hydo inspect __serve <id>`), which replays the run to the
//! stop and holds it; later calls connect to its socket, send one request line and read one
//! answer line. A session lives in `$HYDO_HOME/inspect/<id>/` (`session.json`, `request.json`,
//! `server.log`, the socket, and the engine's own output in `engine/`) and ends by `stop`, or by
//! itself after `--idle` seconds without a call.

use super::drive::{Held, Machine, Recorded, Taker, SNAP};
use super::work::Work;
use super::{answer, err_doc, freeze_work, run_point, target_of, work_for, Args, Problem, Req};
use crate::ctx::Ctx;
use hydo_control::agent::AgentEngine;
use hydo_control::{Ending, Out, Seen, StopInfo};
use hydo_results::{Inspect, InspectSession, RunPoint};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A session's default idle time, seconds: 300 since Milestone 328 (900 before). A session holds
/// a whole guest's memory, and a session that a script or a person forgot held it for 15
/// minutes, during which `hydo run` and `hydo explore` refused for memory. The calls of one
/// look come seconds apart, and a session that ended costs one replay to start again.
pub const IDLE_S: u64 = 300;
/// How long `start` waits for the replay, seconds (a stack run takes minutes).
pub const START_WAIT_S: u64 = 3600;
/// The most engine stops one call may take.
pub const CALL_STOPS: u64 = 200_000;

fn home(ctx: &Ctx) -> PathBuf {
    ctx.config.cli.cache.home.join("inspect")
}

fn dir_of(ctx: &Ctx, id: &str) -> PathBuf {
    home(ctx).join(id)
}

/// The socket: in the session directory when its path is short enough for a Unix socket,
/// else in the temporary directory.
fn sock_of(ctx: &Ctx, id: &str) -> PathBuf {
    let p = dir_of(ctx, id).join("sock");
    if p.as_os_str().len() < 100 {
        p
    } else {
        std::env::temp_dir().join(format!("hydo-inspect-{id}.sock"))
    }
}

fn new_id() -> String {
    use sha2::{Digest, Sha256};
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    // Milestone 504 (tentative number): replays of one exploration run side by side, and two
    // threads can read the same time (macOS's clock counts microseconds)
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let h = Sha256::digest(format!("{t} {} {n}", std::process::id()).as_bytes());
    format!(
        "i-{}",
        h[..4]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

fn now_ms(t0: Instant) -> u64 {
    t0.elapsed().as_millis() as u64
}

fn write_json(p: &Path, v: &Value) {
    let tmp = p.with_extension("tmp");
    let _ = std::fs::write(
        &tmp,
        serde_json::to_string_pretty(v).unwrap_or_default() + "\n",
    );
    let _ = std::fs::rename(&tmp, p);
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

macro_rules! to_value {
    ($x:expr) => {
        serde_json::to_value($x).unwrap_or(Value::Null)
    };
}

/// The engine for a recorded run (this platform's; another engine's run is refused, since its
/// stops are that engine's).
pub fn machine(ctx: &Ctx, rec: &Recorded, outdir: &Path) -> Result<Machine, Problem> {
    let now = ctx.backend_name();
    if !rec.backend.is_empty() && rec.backend != now {
        return Err(Problem::new(
            "refused",
            format!(
                "the run was recorded by the {} engine and this hydo runs {now}: its stops are that \
                 engine's, so it is inspected only there",
                rec.backend
            ),
            if rec.backend == "kvm" || rec.backend == "hvx" {
                vec![format!("hydo inspect start {} --backend {}", rec.dir.display(), rec.backend)]
            } else {
                vec![]
            },
        ));
    }
    let _ = std::fs::create_dir_all(outdir);
    let image = rec.image()?;
    let (eng, spec) = crate::runs::controlled_engine(ctx, &image, outdir, &rec.eargs, true);
    let a = AgentEngine::for_image(eng, &image).map_err(|e| Problem::new("refused", e, vec![]))?;
    // Milestone 383: where `hydo inspect stacks` finds the state, the kernel and the programs
    super::stacks::set_env(super::stacks::Env {
        image: image.clone(),
        kernel: spec.kernel.clone(),
        dir: outdir.to_path_buf(),
    });
    Ok(Machine {
        eng: a.inner.clone(),
        spec,
        plan: a.plan.clone(),
        cadence: a.cadence,
    })
}

// ---------------------------------------------------------------- calls served on a live branch

/// Where a live branch's calls come from, and where the answers go.
pub trait Calls {
    /// The next call (None: no more; the session ends).
    fn next(&mut self) -> Option<Req>;
    fn answer(&mut self, v: Value);
}

/// Serves calls inside the conversation, one after another (see the module documentation of
/// `drive`, "live").
pub struct LiveTaker<'c> {
    pub calls: &'c mut dyn Calls,
    pub plan: hydo_control::Plan,
    pub at: RunPoint,
    pub pre: Option<Work>,
    cur: Option<(Req, Work, Instant)>,
    pub stop: Option<StopInfo>,
    pub served: u64,
    pub status: Value,
}

impl<'c> LiveTaker<'c> {
    pub fn new(
        calls: &'c mut dyn Calls,
        plan: hydo_control::Plan,
        at: RunPoint,
        pre: Option<Work>,
    ) -> LiveTaker<'c> {
        LiveTaker {
            calls,
            plan,
            at,
            pre,
            cur: None,
            stop: None,
            served: 0,
            status: Value::Null,
        }
    }
}

impl Taker for LiveTaker<'_> {
    fn step(&mut self, stop: &StopInfo, seen: &[Seen], out: &mut Out) {
        self.stop = Some(*stop);
        let mut seen = seen;
        if let Some(w) = self.pre.as_mut() {
            w.step(seen, out);
            if !w.finished() {
                return;
            }
            self.pre = None;
            seen = &[];
        }
        loop {
            if let Some((req, w, t0)) = self.cur.as_mut() {
                w.step(seen, out);
                seen = &[];
                if w.stops >= CALL_STOPS && !w.finished() {
                    w.failed = Some(format!(
                        "no answer within {CALL_STOPS} engine stops (the guest may be stuck)"
                    ));
                }
                if !w.finished() {
                    return;
                }
                let v = match answer(req, w, &self.at, "live", now_ms(*t0)) {
                    Ok(a) => to_value!(&a),
                    Err(p) => err_doc(req.op(), &p),
                };
                self.served += 1;
                self.cur = None;
                self.calls.answer(v);
                continue;
            }
            match self.calls.next() {
                None => {
                    out.end(Ending::Verdict("HYDO-ORACLE: OK inspect".into()));
                    return;
                }
                Some(Req::Stop) => {
                    self.calls
                        .answer(json!({"v": 1, "type": "inspect", "op": "stop",
                        "notes": ["the session ended"]}));
                    out.end(Ending::Verdict("HYDO-ORACLE: OK inspect".into()));
                    return;
                }
                Some(Req::Status) => {
                    let s = self.status.clone();
                    self.calls.answer(s);
                }
                Some(Req::Exec {
                    branch: Some(_), ..
                }) => {
                    self.calls.answer(err_doc(
                        "exec",
                        &Problem::new(
                            "usage",
                            "--branch needs a snapshot session (hydo inspect start at a stop that \
                             can be kept as a snapshot); this one is live or one-shot",
                            vec!["hydo inspect start <run dir> --at run:<stop before the workload's end>".into()],
                        ),
                    ));
                }
                Some(req) => match work_for(&req, &self.plan) {
                    Ok(w) => self.cur = Some((req, w, Instant::now())),
                    Err(p) => self.calls.answer(err_doc(req.op(), &p)),
                },
            }
        }
    }
}

/// The calls of a one-shot inspection: one request, its answer kept.
struct One {
    req: Option<Req>,
    out: Option<Value>,
}

impl Calls for One {
    fn next(&mut self) -> Option<Req> {
        self.req.take()
    }
    fn answer(&mut self, v: Value) {
        self.out = Some(v);
    }
}

/// `hydo inspect <op> <run dir> [--at P] ...`: replay to the stop, do the one call there on the
/// live branch, end. Nothing is kept.
pub fn oneshot(ctx: &Ctx, dir: &Path, at: &str, req: Req) -> Result<Value, Problem> {
    let t0 = Instant::now();
    let rec = Recorded::load(dir)?;
    let target = target_of(&rec, at)?;
    let tmp = scratch(ctx, "oneshot");
    let m = machine(ctx, &rec, &tmp)?;
    let mut calls = One {
        req: Some(req),
        out: None,
    };
    let pt = run_point(&rec, target);
    let r = {
        let mut lt = LiveTaker::new(&mut calls, m.plan.clone(), pt, None);
        m.reach(&rec, target, &mut lt, false, &tmp.join("engine.err"))
    };
    let _ = std::fs::remove_dir_all(&tmp);
    let (_, reach) = r?;
    let mut v = calls
        .out
        .ok_or_else(|| Problem::new("engine", "the call got no answer", vec![]))?;
    if let Some(c) = v.get_mut("cost") {
        c["wall_ms"] = json!(now_ms(t0));
        c["stops"] = json!(c["stops"].as_u64().unwrap_or(0) + reach.stops);
    }
    if let Some(n) = v.get_mut("notes").and_then(Value::as_array_mut) {
        n.retain(|x| !x.as_str().is_some_and(|s| s.starts_with("live branch")));
    }
    if let Some(h) = again_hint(ctx, dir, now_ms(t0) / 1000) {
        eprintln!("hydo: hint: {h}");
        if let Some(n) = v.get_mut("notes").and_then(Value::as_array_mut) {
            n.push(json!(h));
        } else if let Some(o) = v.as_object_mut() {
            o.insert("notes".into(), json!([h]));
        }
    }
    Ok(v)
}

/// The calls of [`oneshot_many`]: several requests at one stop, their answers kept in order.
struct Many {
    reqs: std::collections::VecDeque<Req>,
    out: Vec<Value>,
}

impl Calls for Many {
    fn next(&mut self) -> Option<Req> {
        self.reqs.pop_front()
    }
    fn answer(&mut self, v: Value) {
        self.out.push(v);
    }
}

/// [`oneshot`] with several calls at one stop, one after another on the live branch (`hydo
/// explain --why`, Milestone 412): one replay for all of them. Each answer is an `inspect` or an
/// `inspect-error` document, in the order of `reqs`.
pub fn oneshot_many(
    ctx: &Ctx,
    dir: &Path,
    at: &str,
    reqs: Vec<Req>,
) -> Result<Vec<Value>, Problem> {
    let rec = Recorded::load(dir)?;
    let target = target_of(&rec, at)?;
    let tmp = scratch(ctx, "oneshot");
    let m = machine(ctx, &rec, &tmp)?;
    let mut calls = Many {
        reqs: reqs.into(),
        out: Vec::new(),
    };
    let pt = run_point(&rec, target);
    let r = {
        let mut lt = LiveTaker::new(&mut calls, m.plan.clone(), pt, None);
        m.reach(&rec, target, &mut lt, false, &tmp.join("engine.err"))
    };
    let _ = std::fs::remove_dir_all(&tmp);
    r?;
    Ok(calls.out)
}

/// `hydo inspect stacks <run dir> --check-run [--every N]` (Milestone 383): replay the whole run
/// with the engine writing the stop's state at every N-th stop, and compare the replay's
/// fingerprint with the recorded run's: equal values mean that reading the stops left the run as
/// it was.
pub fn check_run(ctx: &Ctx, dir: &Path, every: u64) -> Result<Value, Problem> {
    let t0 = Instant::now();
    let rec = Recorded::load(dir)?;
    let tmp = scratch(ctx, "check");
    let m = machine(ctx, &rec, &tmp)?;
    let path = super::stacks::dump_path();
    let r = m.check_run(
        &rec,
        every,
        &path.display().to_string(),
        &tmp.join("engine.err"),
    );
    let _ = std::fs::remove_dir_all(&tmp);
    let c = r?;
    let recorded = rec.doc.fingerprints.fp.clone();
    let got = c
        .results
        .last()
        .and_then(|(_, l)| super::drive::result_fp(l))
        .unwrap_or_default();
    let mut notes = vec![format!(
        "replayed the run with the engine's state written at one stop in every {every}: {} \
         dumps over {} stops",
        c.dumps, c.stops
    )];
    for (conv, line) in &c.results {
        notes.push(format!("{}: {line}", conv.name()));
    }
    if got != recorded {
        return Err(Problem::new(
            "engine",
            format!(
                "the replay with dumps ended with fp={got}, the recorded run with fp={recorded}"
            ),
            vec![format!("hydo repro {}", dir.display())],
        ));
    }
    notes.push(format!(
        "the fingerprint is the recorded run's: fp={recorded} with the dumps and without them"
    ));
    let a = Inspect {
        op: "stacks".into(),
        state_fp: Some(got),
        notes,
        cost: Some(hydo_results::InspectCost {
            wall_ms: now_ms(t0),
            stops: c.stops,
        }),
        ..Inspect::default()
    };
    Ok(serde_json::to_value(a).unwrap_or(Value::Null))
}

/// How long one-shot calls on one run directory count as one look (Milestone 328).
pub const AGAIN_WINDOW_S: u64 = 600;

/// The hint after the second one-shot call on one run directory within [`AGAIN_WINDOW_S`]
/// (Milestone 328): each such call replays the whole run, and a user's five `exec` calls to read
/// five logs took minutes each. The state is one small file per run directory in the sessions'
/// folder (the run directory itself is never written): the time of the last call.
fn again_hint(ctx: &Ctx, dir: &Path, took_s: u64) -> Option<String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    again_hint_in(&home(ctx), dir, took_s, now)
}

/// [`again_hint`] with the sessions' folder and the time given.
fn again_hint_in(home: &Path, dir: &Path, took_s: u64, now: u64) -> Option<String> {
    use sha2::{Digest, Sha256};
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let h = Sha256::digest(dir.display().to_string().as_bytes());
    let key: String = h[..8].iter().map(|b| format!("{b:02x}")).collect();
    let _ = std::fs::create_dir_all(home);
    let mark = home.join(format!(".again-{key}"));
    let last: Option<u64> = std::fs::read_to_string(&mark)
        .ok()
        .and_then(|t| t.trim().parse().ok());
    let _ = std::fs::write(&mark, format!("{now}\n"));
    last.filter(|l| now.saturating_sub(*l) <= AGAIN_WINDOW_S)?;
    Some(format!(
        "each `hydo inspect <call> {d}` replays the whole run (this one took {took_s} s); \
         `hydo inspect start {d}` replays it once and keeps the guest for later calls \
         (`hydo inspect exec <id> ...`, then `hydo inspect stop <id>`)",
        d = dir.display()
    ))
}

/// A fresh directory for an engine's own files.
pub fn scratch(ctx: &Ctx, what: &str) -> PathBuf {
    let d = home(ctx).join(format!(".{what}-{}", new_id()));
    let _ = std::fs::create_dir_all(&d);
    d
}

// ---------------------------------------------------------------- start, list, call

fn session_doc(ctx: &Ctx, id: &str) -> Option<InspectSession> {
    let v = read_json(&dir_of(ctx, id).join("session.json"))?;
    serde_json::from_value(v.get("session")?.clone()).ok()
}

fn server_alive(ctx: &Ctx, id: &str) -> bool {
    session_pid(ctx, id).is_some()
}

/// The process of session `id` while it runs. Milestone 328: the process must still be the
/// session's (`hydo inspect __serve <id>`), so that a session that ended days ago, whose process
/// number the system has given to another program since, does not count as running (and `hydo
/// inspect stop --all` never signals that program).
fn session_pid(ctx: &Ctx, id: &str) -> Option<i64> {
    let pid = read_json(&dir_of(ctx, id).join("session.json"))
        .and_then(|v| v.get("pid").and_then(Value::as_i64))?;
    // SAFETY: kill with signal 0 only checks that the process exists.
    if unsafe { libc::kill(pid as libc::pid_t, 0) } != 0 {
        return None;
    }
    let out = std::process::Command::new("ps")
        .args(["-o", "command=", "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    match out {
        Ok(o) => (o.status.success()
            && String::from_utf8_lossy(&o.stdout).contains(&format!("__serve {id}")))
        .then_some(pid),
        // no `ps` to ask: the process exists
        Err(_) => Some(pid),
    }
}

/// `hydo inspect start <run dir> [--at P] [--freeze] [--idle S] [--wait S]`.
pub fn start(ctx: &Ctx, rest: &[String]) -> Result<Value, Problem> {
    let t0 = Instant::now();
    let mut a = Args::new(rest);
    let at = a.val("--at")?.unwrap_or_else(|| "end".into());
    let freeze = a.flag("--freeze");
    let idle = a.num("--idle")?.unwrap_or(IDLE_S);
    let wait = a.num("--wait")?.unwrap_or(START_WAIT_S);
    let dir = a.one("a run directory (hydo run --out DIR)")?;
    a.done()?;
    let dir = crate::ctx::abspath(Path::new(&dir));
    // checked here, before anything starts, so a mistake is answered at once
    let rec = Recorded::load(&dir)?;
    let target = target_of(&rec, &at)?;
    let id = new_id();
    let sd = dir_of(ctx, &id);
    std::fs::create_dir_all(&sd)
        .map_err(|e| Problem::new("engine", format!("{}: {e}", sd.display()), vec![]))?;
    write_json(
        &sd.join("request.json"),
        &json!({"run_dir": dir, "at": target.point(), "freeze": freeze, "idle_s": idle,
                "backend": ctx.backend_name(), "ram_mib": ram_of_eargs(&rec.eargs)}),
    );
    let log = std::fs::File::create(sd.join("server.log"))
        .map_err(|e| Problem::new("engine", e.to_string(), vec![]))?;
    let exe = std::env::current_exe().map_err(|e| Problem::new("engine", e.to_string(), vec![]))?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("inspect")
        .arg("__serve")
        .arg(&id)
        .stdin(std::process::Stdio::null())
        .stdout(
            log.try_clone()
                .map_err(|e| Problem::new("engine", e.to_string(), vec![]))?,
        )
        .stderr(log);
    if ctx.kvm {
        cmd.env("HYDO_BACKEND", "kvm");
    }
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid in the child before exec only detaches it from this terminal.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    cmd.spawn()
        .map_err(|e| Problem::new("engine", format!("cannot start the session: {e}"), vec![]))?;
    // wait for the replay
    let deadline = Instant::now() + Duration::from_secs(wait);
    loop {
        if let Some(v) = read_json(&sd.join("session.json")) {
            match v.pointer("/session/status").and_then(Value::as_str) {
                Some("ready") => {
                    let mut out = v.get("answer").cloned().unwrap_or(Value::Null);
                    if let Some(c) = out.get_mut("cost") {
                        c["wall_ms"] = json!(now_ms(t0));
                    }
                    return Ok(out);
                }
                Some("failed") => {
                    return Ok(v.get("answer").cloned().unwrap_or(Value::Null));
                }
                _ => {}
            }
        }
        if Instant::now() > deadline {
            return Err(Problem::new(
                "timeout",
                format!(
                    "the replay to {} did not finish in {wait} s; the session goes on in the \
                     background (its log: {})",
                    target.point(),
                    sd.join("server.log").display()
                ),
                vec![
                    format!("hydo inspect status {id}"),
                    format!("hydo inspect stop {id}"),
                ],
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A running inspection session, as a refusal for memory names it (Milestone 328).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub id: String,
    /// Seconds since `hydo inspect start` (None: unknown).
    pub age_s: Option<u64>,
    /// The guest memory it holds, `guest.ram_mib` of its run (None: unknown).
    pub ram_mib: Option<u64>,
}

/// The guest memory of a recorded run: its engine's `--ram-mib`, else the engines' default.
fn ram_of_eargs(eargs: &[String]) -> u64 {
    eargs
        .windows(2)
        .find(|w| w[0] == "--ram-mib")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(1024)
}

/// The inspection sessions of this user that are running now (each holds a guest's memory),
/// by id.
pub fn running(ctx: &Ctx) -> Vec<Running> {
    let mut ids: Vec<String> = std::fs::read_dir(home(ctx))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| n.starts_with("i-") && server_alive(ctx, n))
        .collect();
    ids.sort();
    ids.into_iter()
        .map(|id| {
            let req = dir_of(ctx, &id).join("request.json");
            let age_s = std::fs::metadata(&req)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|d| d.as_secs());
            // `ram_mib` is in the request of a session started since Milestone 328; an older
            // one's comes from its run's engine arguments
            let ram_mib = read_json(&req).and_then(|v| {
                v["ram_mib"].as_u64().or_else(|| {
                    let dir = v["run_dir"].as_str()?;
                    Recorded::load(Path::new(dir))
                        .ok()
                        .map(|r| ram_of_eargs(&r.eargs))
                })
            });
            Running { id, age_s, ram_mib }
        })
        .collect()
}

/// An age in the largest whole unit: `40 s`, `12 min`, `3 h`, `2 days`.
pub fn age_words(s: u64) -> String {
    match s {
        0..=119 => format!("{s} s"),
        120..=7199 => format!("{} min", s / 60),
        7200..=172_799 => format!("{} h", s / 3600),
        _ => format!("{} days", s / 86_400),
    }
}

/// The sentence a refusal for the host's memory adds (`hydo run`, `hydo explore`): the running
/// inspection sessions that hold a guest, each with its age and its memory, and the line that
/// stops them all; None when none runs.
pub fn memory_hint(running: &[Running]) -> Option<String> {
    let first = running.first()?;
    let each: Vec<String> = running
        .iter()
        .map(|r| {
            let mut what = Vec::new();
            if let Some(m) = r.ram_mib {
                what.push(format!("{m} MiB"));
            }
            if let Some(a) = r.age_s {
                what.push(format!("started {} ago", age_words(a)));
            }
            if what.is_empty() {
                r.id.clone()
            } else {
                format!("{} ({})", r.id, what.join(", "))
            }
        })
        .collect();
    let total: u64 = running.iter().filter_map(|r| r.ram_mib).sum();
    let n = running.len();
    Some(format!(
        "{n} hydo inspect session{} running and hold{} guest memory{}: {}. `hydo inspect stop \
         --all` stops every session, and `hydo inspect stop {}` stops one",
        if n == 1 { " is" } else { "s are" },
        if n == 1 { "s" } else { "" },
        if total > 0 {
            format!(" ({total} MiB)")
        } else {
            String::new()
        },
        each.join(", "),
        first.id,
    ))
}

/// `hydo inspect stop --all` (Milestone 328): stop every running session of this user. A session
/// that does not answer within a few seconds (one still replaying its run answers only when the
/// replay is done) is ended with SIGTERM to its process group, which holds its engine.
pub fn stop_all(ctx: &Ctx) -> Result<Value, Problem> {
    let all = running(ctx);
    let mut stopped = Vec::new();
    let mut notes = Vec::new();
    for r in &all {
        let asked = stop_by_socket(ctx, &r.id, Duration::from_secs(5));
        if !asked || wait_gone(ctx, &r.id, Duration::from_secs(5)) {
            if let Some(pid) = session_pid(ctx, &r.id) {
                // SAFETY: a signal to the session's own process group (it called setsid).
                unsafe {
                    libc::kill(-(pid as libc::pid_t), libc::SIGTERM);
                }
            }
        }
        if wait_gone(ctx, &r.id, Duration::from_secs(10)) {
            notes.push(format!(
                "{} did not end; its log: {}",
                r.id,
                dir_of(ctx, &r.id).join("server.log").display()
            ));
        } else {
            stopped.push(r.id.clone());
        }
    }
    let total: u64 = all
        .iter()
        .filter(|r| stopped.contains(&r.id))
        .filter_map(|r| r.ram_mib)
        .sum();
    notes.insert(
        0,
        match stopped.len() {
            0 if all.is_empty() => "no session was running".to_string(),
            n => format!(
                "stopped {n} session{}{}",
                if n == 1 { "" } else { "s" },
                if total > 0 {
                    format!(", which held {total} MiB of guest memory")
                } else {
                    String::new()
                }
            ),
        },
    );
    let sessions = stopped
        .iter()
        .filter_map(|id| {
            let mut s = session_doc(ctx, id)?;
            s.status = "ended".into();
            Some(s)
        })
        .collect();
    Ok(to_value!(&Inspect {
        op: "stop".into(),
        sessions,
        notes,
        ..Inspect::default()
    }))
}

/// Ask session `id` to stop over its socket; false when it did not take the request in `wait`.
fn stop_by_socket(ctx: &Ctx, id: &str, wait: Duration) -> bool {
    let Ok(mut s) = UnixStream::connect(sock_of(ctx, id)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(wait));
    let _ = s.set_write_timeout(Some(wait));
    let line = serde_json::to_string(&Req::Stop.to_json()).unwrap_or_default() + "\n";
    if s.write_all(line.as_bytes()).is_err() {
        return false;
    }
    let mut r = String::new();
    BufReader::new(s).read_line(&mut r).is_ok()
}

/// Wait up to `wait` for session `id`'s process to end; true when it still runs.
fn wait_gone(ctx: &Ctx, id: &str, wait: Duration) -> bool {
    let end = Instant::now() + wait;
    while server_alive(ctx, id) {
        if Instant::now() > end {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// `hydo inspect list`.
pub fn list(ctx: &Ctx) -> Result<Value, Problem> {
    let mut sessions = Vec::new();
    if let Ok(rd) = std::fs::read_dir(home(ctx)) {
        let mut ids: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|n| n.starts_with("i-"))
            .collect();
        ids.sort();
        for id in ids {
            if let Some(mut s) = session_doc(ctx, &id) {
                if s.status != "failed" && !server_alive(ctx, &id) {
                    s.status = "ended".into();
                }
                sessions.push(s);
            }
        }
    }
    Ok(to_value!(&Inspect {
        op: "list".into(),
        sessions,
        ..Inspect::default()
    }))
}

fn no_session(ctx: &Ctx, id: &str) -> Problem {
    let mut t = vec!["hydo inspect list".to_string()];
    if let Some(req) = read_json(&dir_of(ctx, id).join("request.json")) {
        t.push(format!(
            "hydo inspect start {} --at {}",
            req["run_dir"].as_str().unwrap_or("<run dir>"),
            req["at"].as_str().unwrap_or("end")
        ));
    } else {
        t.push("hydo inspect start <run dir> --at end".into());
    }
    Problem::new(
        "no-session",
        format!("no running inspection session {id:?} (it ended, timed out, or never existed)"),
        t,
    )
}

/// A call on a running session.
pub fn call(ctx: &Ctx, id: &str, req: Req) -> Result<Value, Problem> {
    if !id.starts_with("i-") || id.contains('/') {
        return Err(Problem::new(
            "usage",
            format!("{id:?} is neither a session id (i-xxxxxxxx) nor a run directory (with result.json)"),
            vec!["hydo inspect list".into(), "hydo inspect start <run dir> --at end".into()],
        ));
    }
    if !server_alive(ctx, id) {
        return Err(no_session(ctx, id));
    }
    let mut s = UnixStream::connect(sock_of(ctx, id)).map_err(|_| no_session(ctx, id))?;
    let line = serde_json::to_string(&req.to_json()).unwrap_or_default() + "\n";
    s.write_all(line.as_bytes())
        .map_err(|e| Problem::new("engine", format!("session {id}: {e}"), vec![]))?;
    let mut r = String::new();
    BufReader::new(s)
        .read_line(&mut r)
        .map_err(|e| Problem::new("engine", format!("session {id}: {e}"), vec![]))?;
    if r.trim().is_empty() {
        // a session that was just stopped closes the connection while it ends
        std::thread::sleep(Duration::from_millis(200));
        if !server_alive(ctx, id) {
            return Err(no_session(ctx, id));
        }
        return Err(Problem::new(
            "engine",
            format!(
                "session {id} closed without an answer (its log: {})",
                dir_of(ctx, id).join("server.log").display()
            ),
            vec![format!("hydo inspect status {id}")],
        ));
    }
    serde_json::from_str(&r)
        .map_err(|e| Problem::new("engine", format!("session {id}: {e}"), vec![]))
}

// ---------------------------------------------------------------- the server

/// Requests from the socket, each with where its answer goes.
type Inbox = mpsc::Receiver<(Req, mpsc::Sender<Value>)>;

struct Daemon {
    rx: Inbox,
    idle: Duration,
    reply: Option<mpsc::Sender<Value>>,
    status: InspectSession,
    file: PathBuf,
}

impl Daemon {
    fn save(&self) {
        let mut v = read_json(&self.file).unwrap_or_else(|| json!({}));
        v["session"] = to_value!(&self.status);
        write_json(&self.file, &v);
    }
    fn status_doc(&self) -> Value {
        to_value!(&Inspect {
            op: "status".into(),
            session: Some(self.status.clone()),
            at: Some(self.status.at.clone()),
            ..Inspect::default()
        })
    }
}

impl Calls for Daemon {
    fn next(&mut self) -> Option<Req> {
        loop {
            match self.rx.recv_timeout(self.idle) {
                Ok((Req::Status, tx)) => {
                    let _ = tx.send(self.status_doc());
                }
                Ok((req, tx)) => {
                    self.reply = Some(tx);
                    return Some(req);
                }
                Err(_) => return None,
            }
        }
    }
    fn answer(&mut self, v: Value) {
        self.status.calls += 1;
        self.save();
        if let Some(tx) = self.reply.take() {
            let _ = tx.send(v);
        }
    }
}

fn listen(sock: &Path, tx: mpsc::Sender<(Req, mpsc::Sender<Value>)>) -> std::io::Result<()> {
    let _ = std::fs::remove_file(sock);
    let l = UnixListener::bind(sock)?;
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(match c.try_clone() {
                    Ok(x) => x,
                    Err(_) => return,
                });
                let mut line = String::new();
                if r.read_line(&mut line).is_err() {
                    return;
                }
                let v = match serde_json::from_str::<Value>(&line)
                    .map_err(|e| Problem::new("usage", e.to_string(), vec![]))
                    .and_then(|v| Req::from_json(&v))
                {
                    Ok(req) => {
                        let op = req.op();
                        let (atx, arx) = mpsc::channel();
                        if tx.send((req, atx)).is_err() {
                            err_doc(
                                op,
                                &Problem::new("no-session", "the session is ending", vec![]),
                            )
                        } else {
                            arx.recv().unwrap_or_else(|_| {
                                err_doc(
                                    op,
                                    &Problem::new("no-session", "the session ended", vec![]),
                                )
                            })
                        }
                    }
                    Err(p) => err_doc("?", &p),
                };
                let mut c = c;
                let _ =
                    c.write_all((serde_json::to_string(&v).unwrap_or_default() + "\n").as_bytes());
            });
        }
    });
    Ok(())
}

/// `hydo inspect __serve <id>`: the session's process.
pub fn serve(ctx: &Ctx, id: &str) -> i32 {
    let sd = dir_of(ctx, id);
    let file = sd.join("session.json");
    let fail = |p: &Problem| {
        write_json(
            &file,
            &json!({"pid": std::process::id(), "session": {"id": id, "status": "failed"},
                    "answer": err_doc("start", p)}),
        );
        1
    };
    let Some(req) = read_json(&sd.join("request.json")) else {
        return fail(&Problem::new(
            "engine",
            "the session has no request.json",
            vec![],
        ));
    };
    let dir = PathBuf::from(req["run_dir"].as_str().unwrap_or(""));
    let at = req["at"].as_str().unwrap_or("end").to_string();
    let freeze = req["freeze"].as_bool().unwrap_or(false);
    let idle = Duration::from_secs(req["idle_s"].as_u64().unwrap_or(IDLE_S));
    let rec = match Recorded::load(&dir) {
        Ok(r) => r,
        Err(p) => return fail(&p),
    };
    let target = match target_of(&rec, &at) {
        Ok(t) => t,
        Err(p) => return fail(&p),
    };
    let m = match machine(ctx, &rec, &sd.join("engine")) {
        Ok(m) => m,
        Err(p) => return fail(&p),
    };
    let (tx, rx) = mpsc::channel();
    let sock = sock_of(ctx, id);
    if let Err(e) = listen(&sock, tx) {
        return fail(&Problem::new(
            "engine",
            format!("{}: {e}", sock.display()),
            vec![],
        ));
    }
    let pt = run_point(&rec, target);
    let snapshot = rec.snapshot_ok(target);
    let mut daemon = Daemon {
        rx,
        idle,
        reply: None,
        status: InspectSession {
            id: id.into(),
            run_dir: dir.display().to_string(),
            at: pt.clone(),
            state: if snapshot.is_ok() { "snapshot" } else { "live" }.into(),
            status: "starting".into(),
            idle_timeout_s: idle.as_secs(),
            frozen: freeze.then_some(true),
            engine: ctx.backend_name().into(),
            calls: 0,
        },
        file: file.clone(),
    };
    write_json(
        &file,
        &json!({"pid": std::process::id(), "session": to_value!(&daemon.status)}),
    );
    let started = Instant::now();
    let errlog = sd.join("engine").join("engine.err");
    let ready = |d: &mut Daemon, stops: u64, mut notes: Vec<String>| {
        d.status.status = "ready".into();
        // an onboarding of Milestone 239 left a session running, and the next `hydo run` was
        // refused for the memory it held
        notes.push(format!(
            "this session holds the guest's memory (guest.ram_mib) until `hydo inspect stop {}` \
             (or `hydo inspect stop --all`), or until it is idle for {} s",
            d.status.id, d.status.idle_timeout_s
        ));
        let a = Inspect {
            op: "start".into(),
            id: Some(d.status.id.clone()),
            session: Some(d.status.clone()),
            at: Some(d.status.at.clone()),
            cost: Some(hydo_results::InspectCost {
                wall_ms: now_ms(started),
                stops,
            }),
            notes,
            ..Inspect::default()
        };
        let mut v = read_json(&d.file).unwrap_or_else(|| json!({}));
        v["session"] = to_value!(&d.status);
        v["answer"] = to_value!(&a);
        write_json(&d.file, &v);
    };
    match snapshot {
        Ok(()) => {
            let mut snap = FreezeSnap {
                pre: freeze.then(|| freeze_work(&m.plan)),
            };
            let (held, reach) = match m.reach(&rec, target, &mut snap, true, &errlog) {
                Ok(x) => x,
                Err(p) => return fail(&p),
            };
            let Held::Snapshot {
                mut worker,
                mut point,
            } = held
            else {
                return fail(&Problem::new("engine", "the stop was not kept", vec![]));
            };
            ready(&mut daemon, reach.stops, Vec::new());
            let mut branches = Branches::new();
            let max_branches = max_branches(ctx.backend_name());
            while let Some(req) = daemon.next() {
                if req == Req::Stop {
                    daemon.answer(json!({"v": 1, "type": "inspect", "op": "stop",
                        "notes": ["the session ended"]}));
                    break;
                }
                let t0 = Instant::now();
                let keep = matches!(req, Req::Advance { .. });
                if let Req::Exec {
                    branch: Some(b), ..
                } = &req
                {
                    let v = branch_call(
                        &m,
                        &mut worker,
                        &point,
                        &mut branches,
                        max_branches,
                        &rec,
                        &req,
                        b,
                        &pt,
                        t0,
                    );
                    daemon.answer(v);
                    continue;
                }
                let v = match work_for(&req, &m.plan) {
                    Err(p) => err_doc(req.op(), &p),
                    Ok(mut w) => {
                        match m.call(&mut worker, &mut point, &rec, &mut w, keep, CALL_STOPS) {
                            Err(p) => err_doc(req.op(), &p),
                            Ok(c) => match answer(&req, &w, &pt, "snapshot", now_ms(t0)) {
                                Ok(mut a) => {
                                    a.state_fp = c.fp;
                                    to_value!(&a)
                                }
                                Err(p) => err_doc(req.op(), &p),
                            },
                        }
                    }
                };
                daemon.answer(v);
            }
            let _ = worker.close();
            let _ = std::fs::remove_file(&sock);
            daemon.status.status = "ended".into();
            daemon.save();
            0
        }
        Err(why) => {
            let notes = vec![format!(
                "live session: {why}; calls run one after another on one branch from the stop, \
                 each seeing what the earlier ones left"
            )];
            // the live branch: the replay's conversation serves the calls
            let plan = m.plan.clone();
            let pre = freeze.then(|| freeze_work(&plan));
            // announce readiness at the first call's wait: done by a wrapper
            let mut first = FirstReady {
                d: &mut daemon,
                ready: Some(Box::new(move |d: &mut Daemon, stops| {
                    ready(d, stops, notes.clone())
                })),
            };
            let r = {
                let mut lt = LiveTaker::new(&mut first, plan, pt, pre);
                m.reach(&rec, target, &mut lt, false, &errlog)
            };
            let _ = std::fs::remove_file(&sock);
            match r {
                Ok(_) => {
                    first.d.status.status = "ended".into();
                    first.d.save();
                    0
                }
                Err(p) => fail(&p),
            }
        }
    }
}

/// The named branches of a snapshot session: each the agent's position at the engine's snapshot
/// [`branch_snap`] of its name (docs/design/agent-environments.md).
type Branches = std::collections::BTreeMap<String, hydo_control::AgentPoint>;

/// How many branches a session can hold: the engine's named snapshots (64 on kvm and hvm, 8 on
/// hvx) less the host's S0 and S1 and the session's stop. The engines have no way yet to drop a
/// snapshot, so a name stays taken until the session ends.
fn max_branches(backend: &str) -> usize {
    if backend == "hvx" {
        5
    } else {
        61
    }
}

/// The engine's snapshot that holds a branch.
fn branch_snap(name: &str) -> String {
    format!("b:{name}")
}

/// `exec --branch NAME [--from OTHER]` in a snapshot session: the command runs from the branch's
/// state (a new branch starts from `OTHER`, or from the session's stop), and the state after it
/// is kept as the branch. Every call writes the same output files (Milestone 202), so the same
/// command from the same state leaves the same state on any branch.
#[allow(clippy::too_many_arguments)]
fn branch_call(
    m: &Machine,
    worker: &mut Box<dyn hydo_engine::ControlledWorker>,
    root: &hydo_control::AgentPoint,
    branches: &mut Branches,
    max_branches: usize,
    rec: &Recorded,
    req: &Req,
    b: &super::Branch,
    pt: &RunPoint,
    t0: Instant,
) -> Value {
    let op = req.op();
    let usage = |msg: String| {
        err_doc(
            op,
            &Problem::new(
                "usage",
                msg,
                vec!["hydo inspect exec <session> --branch b1 -- <command>".into()],
            ),
        )
    };
    let ok_name = |n: &str| {
        !n.is_empty()
            && n.len() <= 48
            && n.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    if !ok_name(&b.name) {
        return usage(format!(
            "branch name {:?}: 1 to 48 letters, digits, '-', '_' or '.'",
            b.name
        ));
    }
    let exists = branches.contains_key(&b.name);
    if !exists && branches.len() >= max_branches {
        return usage(format!(
            "this session holds {max_branches} branches already, the most the engine keeps; \
             go on with one of them, or start another session"
        ));
    }
    let (from_snap, from_point) = if exists {
        if b.from.is_some() {
            return usage(format!(
                "branch {} exists; --from only makes a new branch",
                b.name
            ));
        }
        (branch_snap(&b.name), branches[&b.name].clone())
    } else {
        match &b.from {
            None => (SNAP.to_string(), root.clone()),
            Some(f) => match branches.get(f) {
                Some(p) => (branch_snap(f), p.clone()),
                None => {
                    return usage(format!(
                        "no branch {f:?} in this session (its branches: {})",
                        branches.keys().cloned().collect::<Vec<_>>().join(", ")
                    ))
                }
            },
        }
    };
    let mut w = match work_for(req, &m.plan) {
        Ok(w) => w,
        Err(p) => return err_doc(op, &p),
    };
    let keep = branch_snap(&b.name);
    match m.call_from(
        worker,
        (&from_snap, &from_point),
        Some(&keep),
        rec,
        &mut w,
        CALL_STOPS,
    ) {
        Err(p) => err_doc(op, &p),
        Ok(c) => {
            if let Some(p) = c.point {
                branches.insert(b.name.clone(), p);
            }
            match answer(req, &w, pt, "snapshot", now_ms(t0)) {
                Ok(mut a) => {
                    a.branch = Some(hydo_results::InspectBranch {
                        name: b.name.clone(),
                        from: if exists { None } else { b.from.clone() },
                        created: !exists,
                    });
                    a.state_fp = c.fp;
                    a.notes.push(format!(
                        "branch {}: later calls with --branch {} start from the state this call left",
                        b.name, b.name
                    ));
                    to_value!(&a)
                }
                Err(p) => err_doc(op, &p),
            }
        }
    }
}

/// What marks a live session ready (the daemon, the stops the replay took).
type ReadyFn<'d> = Box<dyn FnOnce(&mut Daemon, u64) + 'd>;

/// Calls of a live session: announces the session ready before waiting for the first one.
struct FirstReady<'d> {
    d: &'d mut Daemon,
    ready: Option<ReadyFn<'d>>,
}

impl Calls for FirstReady<'_> {
    fn next(&mut self) -> Option<Req> {
        if let Some(f) = self.ready.take() {
            f(self.d, 0);
        }
        self.d.next()
    }
    fn answer(&mut self, v: Value) {
        self.d.answer(v)
    }
}

/// The snapshot taker with the optional freeze first.
struct FreezeSnap {
    pre: Option<Work>,
}

impl Taker for FreezeSnap {
    fn step(&mut self, _stop: &StopInfo, seen: &[Seen], out: &mut Out) {
        if let Some(w) = self.pre.as_mut() {
            w.step(seen, out);
            if !w.finished() {
                return;
            }
            self.pre = None;
        }
        out.snapshot(SNAP);
        out.end(Ending::AtSnapshot(SNAP.into()));
    }
}

#[cfg(test)]
mod memory_tests {
    use super::Running;

    /// Milestone 328: each session with its memory and age, and the line that stops them all.
    #[test]
    fn a_refusal_for_memory_names_the_running_sessions() {
        assert_eq!(super::memory_hint(&[]), None);
        let one = Running {
            id: "i-1a2b3c4d".into(),
            age_s: Some(3 * 3600 + 5),
            ram_mib: Some(6144),
        };
        assert_eq!(
            super::memory_hint(std::slice::from_ref(&one)).as_deref(),
            Some(
                "1 hydo inspect session is running and holds guest memory (6144 MiB): \
                 i-1a2b3c4d (6144 MiB, started 3 h ago). `hydo inspect stop --all` stops every \
                 session, and `hydo inspect stop i-1a2b3c4d` stops one"
            )
        );
        let two = super::memory_hint(&[
            one,
            Running {
                id: "i-2".into(),
                age_s: Some(40),
                ram_mib: None,
            },
        ])
        .unwrap();
        assert!(
            two.starts_with(
                "2 hydo inspect sessions are running and hold guest memory (6144 MiB): \
                 i-1a2b3c4d (6144 MiB, started 3 h ago), i-2 (started 40 s ago)."
            ),
            "{two}"
        );
        assert_eq!(super::age_words(119), "119 s");
        assert_eq!(super::age_words(600), "10 min");
        assert_eq!(super::age_words(3 * 86_400), "3 days");
    }

    /// Milestone 328: the second one-shot call on a run directory within ten minutes gets the
    /// hint to start a session; the first, and one after a pause, do not.
    #[test]
    fn a_second_one_shot_call_soon_after_the_first_gets_the_hint() {
        let d = std::env::temp_dir().join(format!("hydo-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let home = d.join("inspect");
        let run = d.join("run");
        std::fs::create_dir_all(&run).unwrap();
        assert_eq!(super::again_hint_in(&home, &run, 70, 1000), None);
        let h = super::again_hint_in(&home, &run, 70, 1000 + 120).unwrap();
        assert!(
            h.contains("replays the whole run (this one took 70 s)"),
            "{h}"
        );
        assert!(h.contains("`hydo inspect start "), "{h}");
        // a call 11 minutes after the one before is a new look
        assert_eq!(
            super::again_hint_in(&home, &run, 70, 1120 + super::AGAIN_WINDOW_S + 60),
            None
        );
        // another run directory has its own count
        let other = d.join("other");
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(super::again_hint_in(&home, &other, 70, 2000), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
