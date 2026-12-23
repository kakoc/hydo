//! A scripted agent and engine: a [`Link`] whose guest answers every agent command
//! deterministically (like hydo-explore's `tests/fake_engine.rs` for the explorer). It reads the
//! host's lines strictly, as the real agent does (`HostLine::decode`), and keeps a small world:
//! files, processes under handles, the clock. Every answer is a pure function of the world's salt
//! (from the schedule), the command and the world's state; times are virtual (one unit per event)
//! and the engine stops every `cadence` units.
//!
//! The world is made to reach the rare paths of the shell init: a service that dies on its own,
//! one that never gets ready, a failed setup or provisioning, a knob whose `set` fails, a data
//! disk that does not mount, invariants that hold, fail or cannot be evaluated, a workload call
//! that times out, outcomes that failed or stayed unknown.
//!
//! For the features of M122 it also keeps a running realtime clock and the guest's uptime (one
//! unit of virtual time is 25 ms), refuses a later clock change now and then (and any change to
//! a time before 1970), and answers an `eventually` check (a run under `timeout`) the way a
//! system that settles does: it fails for the first few attempts, a few never succeed, some
//! attempts succeed only after the deadline, and some hang until the timeout kills them.

use hydo_agent_proto::frame::frame;
use hydo_agent_proto::line::{AgentLine, ErrorLine, HostLine};
use hydo_agent_proto::msg::*;
use hydo_control::{Ending, EngineAction, Link, LinkError, LinkNext, StopInfo, Why};
use std::collections::BTreeMap;

mod m123; // the processes, logs and reads of the feature controllers of M123

pub fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

pub fn hash(parts: &[&str]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for p in parts {
        for b in p.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h = mix(h ^ 0xff);
    }
    h
}

/// An agent line before it gets its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Reply(u64, Reply),
    /// (re, op, code, msg, errno): the errno only where the agent reports one that the host
    /// reads (a failed mount, M131)
    Refused(u64, String, ErrCode, String, Option<i64>),
    Event(Event),
    Kernel(String),
}

/// What the fake delivered, by stop: the harness merges it with the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivered {
    pub n: u64,
    pub msg: Msg,
}

#[derive(Clone, Debug)]
struct Proc {
    spawn: u64,
    running: bool,
    dying: bool,
    stopped: bool,
    starts: u64,
    /// Milestone 238: `HYDO_FAKE_IGNORE_TERM` in its command: SIGTERM does not end it.
    ignore_term: bool,
}

#[derive(Clone, Debug, Default)]
struct World {
    files: BTreeMap<String, String>,
    procs: BTreeMap<String, Proc>,
    evals: BTreeMap<String, u64>,
    clock: i64,
    calls: u64,
    ext: m123::Ext,
    /// The virtual time at which the clock was last set, and how many times it was set.
    clock_t: u64,
    clock_sets: u64,
    /// The fake outside world (hydo-world), see `fake/world.rs`.
    fw: world::FakeWorld,
    /// qdiscs, the armed freeze (`fake/net.rs`)
    net: net::NetWorld,
    /// Scripted exits waiting for their trigger (M134: `HYDO_FAKE_EXIT=` in a service command).
    deferred: Vec<Deferred>,
    /// The virtual time of the engine's DiskFaultsOff (the workload's end, "go").
    go_t: Option<u64>,
    /// Milestone 305: the relays of kill-now reactions (`killnow:a<i>` spawns).
    relays: Vec<Relay>,
}

/// Milestone 305: a kill-now reaction's relay as the fake plays it: armed at its spawn, it kills
/// its service at the first record of its event that the fake writes after that, and says so on
/// the console, as the guest's relay script does.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Relay {
    name: String,
    event: String,
    svc: String,
    on: bool,
    fired: bool,
    /// Milestone 345: the event's records still to see before the kill (1: the next one).
    left: u64,
}

/// When a scripted exit happens (M134, the restart policies' tests).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Trigger {
    /// units after the process's spawn
    Spawn(u64),
    /// units after the engine's DiskFaultsOff ("go": after the heal's restart passes)
    Go(u64),
    /// units after the first workload call starts (during the workload)
    Workload(u64),
    /// units after the spawn, in a recovery boot only
    Recovery(u64),
}

/// A scripted exit of a service's process, waiting for its trigger.
#[derive(Clone, Debug)]
struct Deferred {
    h: String,
    spawn: u64,
    trigger: Trigger,
    status: u32,
}

/// `HYDO_FAKE_EXIT=<start>/<trigger>/<status>[,...]` in a service's command (no example manifest
/// has it): the exits of its `start`-th process, `trigger` one of `+N` (N units after the spawn),
/// `go+N`, `wl+N` and `rec+N`. With the word present, a start it does not list does not crash
/// on its own either. None: no such word.
fn scripted_exit(argv: &[String], start: u64) -> Option<Option<(Trigger, u32)>> {
    let text = argv.join(" ");
    let spec = text.split("HYDO_FAKE_EXIT=").nth(1)?;
    let spec = spec.split_whitespace().next().unwrap_or("");
    for e in spec.split(',') {
        let f: Vec<&str> = e.split('/').collect();
        if f.len() != 3 || f[0].parse::<u64>().ok() != Some(start) {
            continue;
        }
        let n = |p: &str| f[1].strip_prefix(p).and_then(|x| x.parse::<u64>().ok());
        let trig = if let Some(x) = n("go+") {
            Trigger::Go(x)
        } else if let Some(x) = n("wl+") {
            Trigger::Workload(x)
        } else if let Some(x) = n("rec+") {
            Trigger::Recovery(x)
        } else {
            Trigger::Spawn(n("+").expect("a trigger: +N, go+N, wl+N or rec+N"))
        };
        return Some(Some((trig, f[2].parse().expect("an exit status"))));
    }
    Some(None)
}

// tc, ip, iptables, qlen and the packet trigger (M124)
mod net;
mod world;

#[derive(Clone, Debug)]
struct Pending {
    at: u64,
    ord: u64,
    msg: Msg,
}

/// The guest at a snapshot.
#[derive(Clone, Debug)]
pub struct VmState {
    t: u64,
    seq: u64,
    ord: u64,
    last_reply: u64,
    world: World,
    pending: Vec<Pending>,
}

pub struct Fake {
    pub t: u64,
    n: u64,
    cadence: u64,
    seq: u64,
    ord: u64,
    last_reply: u64,
    world: World,
    pending: Vec<Pending>,
    salt: String,
    first: Option<Why>,
    next_send: u64,
    pub delivered: Vec<Delivered>,
    pub snaps: BTreeMap<String, VmState>,
    pub engine_actions: Vec<(u64, EngineAction)>,
    pub ended: Option<Ending>,
    /// Refusals for lines the real agent would refuse (bad fields, unknown ops, old ids).
    pub bad_lines: Vec<String>,
    max_stops: u64,
    /// The engine turns the workload's end (DiskFaultsOff) into a power cut, as a `cf=` run
    /// whose k-th flush came does (only the tests that ask for it; Milestone 202).
    pub cut_at_go: bool,
    /// Milestone 261: the data disk loses power at this time, as at a `cf=` run's k-th flush:
    /// from then on the stops say so ([`Link::disk_dark`]) and no process ends (no exit, no
    /// done), as every process that touches a dark disk waits forever. Replies still come.
    pub dark_at: Option<u64>,
    /// With `dark_at`: the agent itself waits on the dark disk (its own mount was under way at
    /// the flush), so nothing at all comes after the dark point.
    pub dark_agent: bool,
    /// Milestone 271 (open item 127): the data disk loses power at the next mount of a file
    /// system, as when a `cf=` run's k-th flush is the one that an `L=`'s mount makes. A mount
    /// the agent makes itself (`mount`) leaves the agent waiting ([`Fake::dark_agent`]); a mount
    /// in a child process (`run` of busybox `mount`) leaves only that process waiting.
    pub dark_at_mount: bool,
    dark: bool,
    /// Milestone 328: the engine ends the run by itself at this stop, as when a phase used up
    /// its exit budget (`ERROR check: exit budget exhausted`).
    pub end_at: Option<u64>,
    /// Milestone 467: the host said `QUIET` at the last reported stop, so the next
    /// stops that bring nothing are not reported, as the hvx engine does.
    quiet: bool,
    /// Milestone 467: the stops not reported after `QUIET`.
    pub skipped: u64,
}

impl Fake {
    /// A fresh boot: the hello (and a kernel line) come at the first units.
    pub fn boot(salt: &str, cadence: u64) -> Fake {
        let mut f = Fake {
            t: 0,
            n: 0,
            cadence,
            seq: 0,
            ord: 0,
            last_reply: 0,
            world: World::default(),
            pending: Vec::new(),
            salt: salt.into(),
            first: Some(Why::Start),
            next_send: 0,
            delivered: Vec::new(),
            snaps: BTreeMap::new(),
            engine_actions: Vec::new(),
            ended: None,
            bad_lines: Vec::new(),
            max_stops: 400_000,
            cut_at_go: false,
            dark_at: None,
            dark_agent: false,
            dark_at_mount: false,
            dark: false,
            end_at: None,
            quiet: false,
            skipped: 0,
        };
        f.emit(
            1,
            Msg::Kernel("[    0.000000] Linux version 6.6.35 (fake)".into()),
        );
        f.emit(
            2,
            Msg::Event(Event::Hello(Hello {
                proto: 1,
                agent: "0.1.0".into(),
                ops: Command::NAMES.iter().map(|s| s.to_string()).collect(),
                // the features of the agents the recorded goldens were made with (M131)
                features: ["freeze", "freeze-netns"]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                pid1: true,
            })),
        );
        f.emit(3, Msg::Kernel("random: crng init done".into()));
        f
    }

    /// A conversation from a snapshot, with a new salt (the schedule's).
    pub fn resume(st: &VmState, salt: &str, cadence: u64) -> Fake {
        Fake {
            t: st.t,
            n: 0,
            cadence,
            seq: st.seq,
            ord: st.ord,
            last_reply: st.last_reply,
            world: st.world.clone(),
            pending: st.pending.clone(),
            salt: salt.into(),
            first: Some(Why::Resume),
            next_send: 0,
            delivered: Vec::new(),
            snaps: BTreeMap::new(),
            engine_actions: Vec::new(),
            ended: None,
            bad_lines: Vec::new(),
            max_stops: 400_000,
            cut_at_go: false,
            dark_at: None,
            dark_agent: false,
            dark_at_mount: false,
            dark: false,
            end_at: None,
            quiet: false,
            skipped: 0,
        }
    }

    fn h(&self, parts: &[&str]) -> u64 {
        let mut v = vec![self.salt.as_str()];
        v.extend_from_slice(parts);
        hash(&v)
    }

    fn emit(&mut self, at: u64, msg: Msg) {
        self.ord += 1;
        self.pending.push(Pending {
            at,
            ord: self.ord,
            msg,
        });
    }

    fn reply_at(&mut self, salt: u64) -> u64 {
        let at = (self.t + 1 + salt % 3).max(self.last_reply);
        self.last_reply = at;
        at
    }

    fn line_of(&mut self, m: &Msg) -> Vec<u8> {
        let l = match m {
            Msg::Kernel(t) => return t.clone().into_bytes(),
            Msg::Reply(re, body) => AgentLine::Reply {
                v: 1,
                seq: self.seq,
                re: *re,
                body: body.clone(),
            },
            Msg::Refused(re, op, err, msg, errno) => AgentLine::Error(ErrorLine {
                v: 1,
                seq: self.seq,
                re: Some(*re),
                op: Some(op.clone()),
                err: err.as_str().into(),
                msg: msg.clone(),
                errno: *errno,
            }),
            Msg::Event(e) => AgentLine::Event {
                v: 1,
                seq: self.seq,
                ev: e.clone(),
            },
        };
        self.seq += 1;
        frame(&l.encode()).trim_end().as_bytes().to_vec()
    }

    fn exit_ev(h: &str, id: u64, status: u32, sig: Option<u32>) -> Msg {
        Msg::Event(Event::Exit(Exit {
            h: h.into(),
            id,
            status,
            sig,
            timed_out: None,
        }))
    }

    /// The signal of a process that ended with `status`: 143 is busybox `timeout`'s SIGTERM (the
    /// command runs under it, `timeout` execs into it and its watcher sends SIGTERM), as the
    /// real agent reports it; every other status of the fake is an exit.
    pub fn timeout_sig(status: u32) -> Option<u32> {
        (status == 143).then_some(15)
    }

    fn env_of(env: &Option<Vec<String>>, k: &str) -> Option<String> {
        env.as_ref()?.iter().find_map(|e| {
            e.strip_prefix(k)
                .and_then(|r| r.strip_prefix('='))
                .map(str::to_string)
        })
    }

    fn any_down(&self) -> bool {
        self.world
            .procs
            .iter()
            .filter(|(h, _)| {
                !h.contains(':') && !["workload", "retry", "provision"].contains(&h.as_str())
            })
            .any(|(_, p)| !p.running || p.dying || p.stopped)
    }

    /// The workload's effect: ids [from, to) get outcomes, the ok ones are acknowledged. The
    /// outcomes, in order. `words` (Milestone 521: `HYDO_FAKE_ACKED_WORDS` in the workload's
    /// command): each acknowledgement is a line of three words, `post <id> 0`.
    fn workload(
        &mut self,
        from: u64,
        to: u64,
        retry: bool,
        words: bool,
    ) -> Vec<(u64, &'static str)> {
        let mut got = Vec::new();
        let acked = "/tmp/hydo/acked".to_string();
        let outc = "/tmp/hydo/outcomes".to_string();
        let down = self.any_down();
        let ids: Vec<u64> = if retry {
            // the ids whose last outcome is not ok
            let mut last: BTreeMap<u64, String> = BTreeMap::new();
            for l in self
                .world
                .files
                .get(&outc)
                .cloned()
                .unwrap_or_default()
                .lines()
            {
                let mut w = l.split(' ');
                if let (Some(i), Some(o)) = (w.next(), w.next()) {
                    if let Ok(i) = i.parse() {
                        last.insert(i, o.to_string());
                    }
                }
            }
            last.into_iter()
                .filter(|(_, o)| o != "ok")
                .map(|(i, _)| i)
                .collect()
        } else {
            (from..to).collect()
        };
        for i in ids {
            let r = self.h(&["outcome", &i.to_string(), &retry.to_string()]) % 10;
            let o = if down && r < 6 {
                "failed"
            } else if r == 0 {
                "unknown"
            } else if r == 1 && !retry {
                "failed"
            } else {
                "ok"
            };
            self.world
                .files
                .entry(outc.clone())
                .or_default()
                .push_str(&format!("{i} {o}\n"));
            if o == "ok" {
                self.world
                    .files
                    .entry(acked.clone())
                    .or_default()
                    .push_str(&if words {
                        format!("post {i} 0\n")
                    } else {
                        format!("{i}\n")
                    });
            }
            got.push((i, o));
        }
        got
    }

    /// M139: a schedule with reactions (`A=` in the salt) gets the SDK's assertion records of a
    /// workload call on the console, each at its order's time and once per (id, outcome) and
    /// call, as a process of the SDK writes them: the first acknowledged order's
    /// `server.place_acked`, a failed order's `client.place_failed` and `server.store_error`,
    /// an unknown one's `client.outcome_unknown`, every order's `order.fine` (an `always` that
    /// holds: not an event) and a failed order's `order.broken` (an `always` that fails: an
    /// event). Other schedules get none, so their deliveries are as before.
    fn sdk_records(&mut self, t: u64, outcomes: &[(u64, &'static str)]) {
        if !self.salt.contains(" A=") {
            return;
        }
        let mut seen = std::collections::BTreeSet::new();
        for (k, (i, o)) in outcomes.iter().enumerate() {
            let mut recs: Vec<(&str, &str, bool)> = vec![("always", "order.fine", true)];
            match *o {
                "ok" => recs.push(("sometimes", "server.place_acked", true)),
                "failed" => {
                    recs.push(("sometimes", "client.place_failed", true));
                    recs.push(("sometimes", "server.store_error", true));
                    recs.push(("always", "order.broken", false));
                }
                _ => recs.push(("sometimes", "client.outcome_unknown", true)),
            }
            for (ty, id, ok) in recs {
                if !seen.insert((id, ok)) {
                    continue;
                }
                let line = format!(
                    "HYDO-ASSERT {{\"t\":\"{ty}\",\"id\":\"{id}\",\"ok\":{ok},\"msg\":\"fake\",\"details\":{{\"order\":{i}}}}}"
                );
                let at = t + 10 + 30 * k as u64 + 3;
                self.emit(at, Msg::Kernel(line));
                // Milestone 305: an armed relay kills its service at its event's record
                let event = ok == matches!(ty, "sometimes" | "reachable");
                if event {
                    self.relay_fires(id, at);
                }
            }
        }
    }

    fn command(&mut self, bytes: &[u8]) {
        let bytes = bytes.strip_prefix(&[0x18u8][..]).unwrap_or(bytes);
        let text = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        let hl = match HostLine::decode(text, &[1]) {
            Ok(h) => h,
            Err(r) => {
                self.bad_lines.push(format!(
                    "{} {}: {}",
                    r.err.as_str(),
                    r.msg,
                    String::from_utf8_lossy(text)
                ));
                return;
            }
        };
        let id = hl.id;
        let op = hl.cmd.name().to_string();
        let salt = self.h(&[&id.to_string(), &op]);
        let at = self.reply_at(salt);
        let t = self.t;
        let refuse = |f: &mut Fake, code: ErrCode, msg: &str| {
            f.emit(at, Msg::Refused(id, op.clone(), code, msg.into(), None));
        };
        match hl.cmd {
            Command::Sync(s) => {
                self.emit(at, Msg::Reply(id, Reply::Sync(SyncOk { nonce: s.nonce })))
            }
            Command::Mkdir(_) => self.emit(at, Msg::Reply(id, Reply::Mkdir(MkdirOk {}))),
            Command::Write(w) => {
                let e = self.world.files.entry(w.path).or_default();
                if w.append != Some(true) {
                    e.clear();
                }
                e.push_str(&w.data);
                self.emit(
                    at,
                    Msg::Reply(
                        id,
                        Reply::Write(WriteOk {
                            bytes: w.data.len() as u64,
                        }),
                    ),
                );
            }
            Command::Read(r) => match self.world.files.get(&r.path).cloned() {
                None => refuse(self, ErrCode::OsError, "open: ENOENT (errno 2)"),
                Some(c) => match Fake::m123_read(&c, &r) {
                    Ok(ok) => self.emit(at, Msg::Reply(id, Reply::Read(ok))),
                    Err((code, msg)) => refuse(self, code, &msg),
                },
            },
            Command::Mount(m) => {
                if self.dark_at_mount && self.dark_at.is_none() {
                    self.dark_at = Some(t);
                    self.dark_agent = true;
                }
                // now and then the disk cannot be mounted, with the errno a real agent reports:
                // a corrupt ext4 (EUCLEAN), a bad superblock (EINVAL), a read error (EIO), a bad
                // checksum (EBADMSG), or a read-only device (EROFS: busybox tries again read-only,
                // and that attempt works or fails on its own)
                let ro = m.flags.iter().flatten().any(|f| *f == MountFlag::Ro);
                let fails = if ro {
                    !self.h(&["mount-ro"]).is_multiple_of(2)
                } else {
                    self.h(&["mount"]).is_multiple_of(61)
                };
                if fails {
                    let pick = self.h(&["mount-errno", &ro.to_string()]) % 5;
                    let (n, name) = match pick {
                        0 if !ro => (30, "EROFS"),
                        0 | 1 => (117, "errno 117"),
                        2 => (22, "EINVAL"),
                        3 => (5, "EIO"),
                        _ => (74, "errno 74"),
                    };
                    let msg = format!("mount {} on {}: {name}", m.src, m.dst);
                    self.emit(
                        at,
                        Msg::Refused(id, op.clone(), ErrCode::OsError, msg, Some(n)),
                    );
                } else {
                    self.emit(at, Msg::Reply(id, Reply::Mount(MountOk {})));
                }
            }
            Command::Syncfs(_) => self.emit(at, Msg::Reply(id, Reply::Syncfs(SyncfsOk {}))),
            Command::ClockSet(c) => {
                let want = c.sec.unwrap_or(self.realtime() + c.step.unwrap_or(0));
                if want < 0 {
                    return refuse(self, ErrCode::OsError, "clock_settime: EINVAL (errno 22)");
                }
                // the first change of a boot always works; a later one now and then not
                if self.world.clock_sets > 0
                    && self.h(&["clockset", &id.to_string()]).is_multiple_of(11)
                {
                    return refuse(self, ErrCode::OsError, "clock_settime: EPERM (errno 1)");
                }
                self.world.clock = want;
                self.world.clock_t = t;
                self.world.clock_sets += 1;
                self.emit(
                    at,
                    Msg::Reply(id, Reply::ClockSet(ClockSetOk { sec: want })),
                );
            }
            Command::ClockGet(_) => {
                let ms = t * 25;
                self.emit(
                    at,
                    Msg::Reply(
                        id,
                        Reply::ClockGet(ClockGetOk {
                            sec: self.realtime(),
                            nsec: ((ms % 1000) * 1_000_000) as u32,
                            mono_ms: ms,
                        }),
                    ),
                );
            }
            Command::Run(r) => {
                self.emit(at, Msg::Reply(id, Reply::Run(RunOk {})));
                let a1 = r.argv.get(1).cloned().unwrap_or_default();
                let script = r.argv.get(3).cloned().unwrap_or_default();
                let (dur, status, out) = if r.argv.first().is_some_and(|a| a == world::BIN) {
                    self.world_ctl(&r.argv)
                } else if let Some(x) = self.net_run(id, &r) {
                    x
                } else if let Some(x) = self.m123_run(&r) {
                    x
                } else if a1 == "mount" {
                    // a mount in a child process (Milestone 271)
                    if self.dark_at_mount && self.dark_at.is_none() {
                        self.dark_at = Some(t);
                    }
                    (2, 0, String::new())
                } else if script.contains(" od -An -tx1") {
                    // one byte read in a child process (Milestone 271)
                    (2, 0, format!(" {:02x}\n", self.h(&["byte", &script]) % 256))
                } else if a1 == "rm"
                    && r.argv
                        .get(3)
                        .is_some_and(|f| f.starts_with("/tmp/hydo-killnow/"))
                {
                    // Milestone 305: the end of the steps disarms a relay that saw no event
                    let f = r.argv[3].clone();
                    for x in self.world.relays.iter_mut() {
                        if f == format!("/tmp/hydo-killnow/{}/on", x.name) {
                            x.on = false;
                        }
                    }
                    (2, 0, String::new())
                } else if a1 == "sleep" {
                    let ms: f64 = r.argv.get(2).and_then(|x| x.parse().ok()).unwrap_or(1.0);
                    ((ms * 40.0) as u64 + 3, 0, String::new())
                } else if a1 == "pgrep" {
                    let busy = ["workload", "retry"].iter().any(|h| {
                        self.world
                            .procs
                            .get(*h)
                            .is_some_and(|p| p.running && !p.dying)
                    });
                    (3, if busy { 0 } else { 1 }, String::new())
                } else if let Some(x) = (a1 == "timeout")
                    .then(|| self.needs(&r.argv.get(6).cloned().unwrap_or_default()))
                    .flatten()
                {
                    x
                } else if a1 == "timeout" {
                    self.live_attempt(&r.argv)
                } else if script.contains("echo several") {
                    // Milestone 424: a graceful stop's SIGTERM to the stopped main process; it
                    // ends at SIGTERM as at the tree's, and its pid is its session's id
                    let stopped: Vec<String> = self
                        .world
                        .procs
                        .iter()
                        .filter(|(_, p)| p.running && p.stopped)
                        .map(|(h, _)| h.clone())
                        .collect();
                    match stopped.as_slice() {
                        [h1] => {
                            let p = self.world.procs.get_mut(h1).unwrap();
                            p.stopped = false;
                            let (spawn, ignore) = (p.spawn, p.ignore_term);
                            if !ignore {
                                self.finish(h1, spawn, t + 5, 143, Some(15));
                            }
                            (2, 0, format!("{}\n", 300 + self.h(&["pid", h1]) % 700))
                        }
                        [] => (2, 1, "none\n".to_string()),
                        _ => (2, 1, "several\n".to_string()),
                    }
                } else if script.contains("kill -KILL $p") {
                    // Milestone 424: the rest of a stopped service's session
                    (2, 0, String::new())
                } else if a1 == "ifconfig" || a1 == "ip" || script.contains(".log.old") {
                    (2, 0, String::new())
                } else if script.contains("trigger_fs_error")
                    || (script.contains(" umount ") && script.contains("usleep 50000"))
                {
                    // a service's power loss (M183): the file system is shut down
                    (2, 0, String::new())
                } else if script.contains("dirty_writeback_centisecs") {
                    // a strict power loss (Milestone 245): the old value, then the new one
                    (2, 0, "500\n0\n".to_string())
                } else if script.contains("cat /sys/class/block/") && script.ends_with("/stat") {
                    // a partition's statistics; the seventh number is the sectors written
                    let n = 1000 + self.h(&["stat", &script, &t.to_string()]) % 1000;
                    (2, 0, format!("  120 0 960 4 30 0 {n} 9 0 12 13 0 0 0 0\n"))
                } else if script.contains("^(Dirty|Writeback):") {
                    (2, 0, "Dirty:  1234 kB\nWriteback:  0 kB\n".to_string())
                } else if Self::env_of(&r.env, "HYDO_VALUE").is_some() {
                    let bad = self.h(&["knob", &script]).is_multiple_of(37);
                    (4, if bad { 1 } else { 0 }, String::new())
                } else if let Some(x) = self.needs(&script) {
                    x
                } else if r.argv.get(4).is_some_and(|a| a == "hydo-pause") {
                    // a pause of threads (Milestone 226): the freeze names one thread of the
                    // pattern's name, `none*` matches nothing, and the thaw prints nothing
                    if script.contains("cgroup.freeze") && script.contains("HYDO_FROM") {
                        let pat = r.argv.get(6).cloned().unwrap_or_default();
                        if pat.starts_with("none") {
                            (6, 0, "N 1 pkg.test\nN 3 worker\n".to_string())
                        } else {
                            let tid = 100 + self.h(&["tid", &pat]) % 100;
                            (6, 0, format!("T {tid} /sys/fs/cgroup/hydo-pause {pat}\n"))
                        }
                    } else {
                        (3, 0, String::new())
                    }
                } else if let Some(w) = script.split("HYDO_FAKE_PRIMARY=").nth(1) {
                    // a group's primary probe (M195): prints the service it names
                    let name = w.split_whitespace().next().unwrap_or("");
                    (2, 0, format!("{name}\n"))
                } else {
                    // an invariant: its k-th evaluation
                    let k = self.world.evals.entry(script.clone()).or_default();
                    *k += 1;
                    let k = *k;
                    let r = self.h(&["inv", &script, &k.to_string()]) % 100;
                    let rc = if r < 4 {
                        2
                    } else if r < 16 {
                        1
                    } else {
                        0
                    };
                    let form = self.h(&["form", &script, &rc.to_string()]) % 4;
                    let tag = self.h(&["tag", &script]) % 1000;
                    let out = match (rc, form) {
                        (0, 0) => format!("checked {tag} keys\nHYDO-ORACLE: OK {tag} keys hold\n"),
                        (0, 1) => format!("HYDO-ASSERT {{\"x\":1}}\nall {tag} fine\n\n"),
                        (0, _) => "HYDO-ORACLE: OK\n".to_string(),
                        (1, 0) => format!("HYDO-ORACLE: VIOLATION lost key k{tag}\n"),
                        (1, 1) => format!("missing \"k{tag}\"\tback\\slash\n   \n"),
                        (1, _) => format!(
                            "noise\nHYDO-ORACLE:   VIOLATION   {tag} wrong HYDO-ORACLE: OK inner\n"
                        ),
                        (_, 0) => "cannot connect\n".to_string(),
                        (_, _) => String::new(),
                    };
                    (5, rc, out)
                };
                let kept: String = out
                    .chars()
                    .take(r.capture.unwrap_or(2048) as usize)
                    .collect();
                self.emit(
                    t + 2 + dur,
                    Msg::Event(Event::Done(Done {
                        id,
                        status,
                        sig: Self::timeout_sig(status),
                        timed_out: None,
                        out: kept,
                        out_len: out.len() as u64,
                    })),
                );
            }
            Command::Probe(p) => {
                self.emit(at, Msg::Reply(id, Reply::Probe(ProbeOk {})));
                let alive = p
                    .alive
                    .as_ref()
                    .map(|h| {
                        self.world
                            .procs
                            .get(h)
                            .is_some_and(|x| x.running && !x.dying)
                    })
                    .unwrap_or(true);
                let r = self.h(&[
                    "probe",
                    &format!("{:?}", p.argv),
                    &self.world.calls.to_string(),
                ]);
                self.world.calls += 1;
                let max_tries = (p.deadline_ms / p.every_ms.max(1)).max(1);
                // `HYDO_FAKE_PEERS=<h>,<h>` in a readiness check: it passes only while every
                // named service runs (a cluster whose check needs its peers), else at its deadline
                let peers_down = p.argv.join(" ").split("HYDO_FAKE_PEERS=").nth(1).map(|l| {
                    l.split_whitespace()
                        .next()
                        .unwrap_or("")
                        .split(',')
                        .any(|h| {
                            !self
                                .world
                                .procs
                                .get(h)
                                .is_some_and(|x| x.running && !x.dying)
                        })
                });
                // Milestone 513: `HYDO_FAKE_DEPS=<h>,<h>`: the same, and every named service must
                // also not be paused (a server whose readiness needs its database to answer)
                let deps_down = p.argv.join(" ").split("HYDO_FAKE_DEPS=").nth(1).map(|l| {
                    l.split_whitespace()
                        .next()
                        .unwrap_or("")
                        .split(',')
                        .any(|h| {
                            !self
                                .world
                                .procs
                                .get(h)
                                .is_some_and(|x| x.running && !x.dying && !x.stopped)
                        })
                });
                // and `HYDO_FAKE_ONCE`: only the service's first process gets ready
                let again = p.argv.join(" ").contains("HYDO_FAKE_ONCE").then(|| {
                    p.alive
                        .as_ref()
                        .and_then(|h| self.world.procs.get(h))
                        .is_some_and(|x| x.starts > 1)
                });
                // Milestone 526: `HYDO_FAKE_NET`: it passes only while no netem qdisc drops packets
                // (a check that asks the service's own port through a network fault)
                let net_cut = p
                    .argv
                    .join(" ")
                    .contains("HYDO_FAKE_NET")
                    .then(|| self.world.net.lossy());
                // Milestone 529: `HYDO_FAKE_SLOW=<s>`: while a netem qdisc delays packets, it
                // passes only in a probe of `s` seconds or more (a start that makes many round
                // trips to its database); without a delay at once
                let too_slow = p.argv.join(" ").split("HYDO_FAKE_SLOW=").nth(1).map(|l| {
                    let need: u64 = l
                        .split_whitespace()
                        .next()
                        .and_then(|x| x.parse().ok())
                        .unwrap_or(0);
                    self.world.net.slow() && p.deadline_ms < need * 1000
                });
                let peers_down = match (peers_down, deps_down, again, net_cut, too_slow) {
                    (None, None, None, None, None) => None,
                    (a, b, c, d, e) => Some(
                        a.unwrap_or(false)
                            || b.unwrap_or(false)
                            || c.unwrap_or(false)
                            || d.unwrap_or(false)
                            || e.unwrap_or(false),
                    ),
                };
                let (ok, why, tries) = if !alive {
                    (false, ProbeEnd::Died, 1)
                } else if let Some(down) = peers_down {
                    if down {
                        (false, ProbeEnd::Deadline, max_tries)
                    } else {
                        (true, ProbeEnd::Ok, 1)
                    }
                } else if r.is_multiple_of(53) {
                    (false, ProbeEnd::Deadline, max_tries)
                } else {
                    (true, ProbeEnd::Ok, 1 + r % 3)
                };
                self.emit(
                    t + 3 + 4 * tries,
                    Msg::Event(Event::Probe(ProbeDone {
                        id,
                        ok,
                        why,
                        tries,
                        status: Some(if ok { 0 } else { 1 }),
                    })),
                );
            }
            Command::Spawn(s) => {
                if self.world.procs.get(&s.h).is_some_and(|p| p.running) {
                    return refuse(self, ErrCode::HandleBusy, "still running");
                }
                let starts = self
                    .world
                    .procs
                    .get(&s.h)
                    .map(|p| p.starts + 1)
                    .unwrap_or(1);
                self.world.procs.insert(
                    s.h.clone(),
                    Proc {
                        spawn: id,
                        running: true,
                        dying: false,
                        stopped: false,
                        starts,
                        ignore_term: s.argv.join(" ").contains("HYDO_FAKE_IGNORE_TERM"),
                    },
                );
                self.emit(at, Msg::Reply(id, Reply::Spawn(SpawnOk {})));
                if self.m123_spawn(&s, id, t) {
                    return;
                }
                let h = s.h.clone();
                // Milestone 305: a kill-now reaction's relay (its arguments after the script:
                // $0, busybox, a<i>, the event, the delay, the log file, the service)
                if let Some(name) = h.strip_prefix("killnow:") {
                    let arg = |k: usize| s.argv.get(k).cloned().unwrap_or_default();
                    // Milestone 345: the k-th record of the event (`go=1 k=<k>` in the script)
                    let left = arg(7)
                        .split_once("go=1 k=")
                        .and_then(|(_, r)| r.split_whitespace().next()?.parse().ok())
                        .unwrap_or(1);
                    self.world.relays.push(Relay {
                        name: name.to_string(),
                        event: arg(11),
                        svc: arg(14),
                        on: true,
                        fired: false,
                        left,
                    });
                    self.emit(t + 4, Msg::Kernel(format!("HYDO-KILLNOW {name} armed")));
                    return;
                }
                let from = Self::env_of(&s.env, "HYDO_FROM").and_then(|x| x.parse().ok());
                let to = Self::env_of(&s.env, "HYDO_TO").and_then(|x| x.parse().ok());
                if h.starts_with("fakes:") {
                    self.world_spawn(&h, id, &s);
                } else if h == "workload" || h == "retry" {
                    let (f, t2) = (from.unwrap_or(0u64), to.unwrap_or(0u64));
                    let r = self.h(&[&h, &f.to_string()]) % 29;
                    let status = match r {
                        0 => 143,
                        1 => 1,
                        _ => 0,
                    };
                    let words = s.argv.join(" ").contains("HYDO_FAKE_ACKED_WORDS");
                    let got = self.workload(f, t2, h == "retry", words);
                    // Milestone 528 (tentative number): a client that keeps its sign-in and a
                    // folder of its own in the run's folder
                    if s.argv.join(" ").contains("HYDO_FAKE_KEEP") {
                        self.world
                            .files
                            .insert("/tmp/hydo/api.session".into(), format!("tok-{f} 7 e\n"));
                        self.world
                            .files
                            .insert(format!("/tmp/hydo/st/s{f}"), format!("\u{e9}{f}"));
                        self.world
                            .files
                            .insert("/tmp/hydo/st/bin".into(), "\u{0}".into());
                    }
                    if h == "workload" {
                        self.sdk_records(t, &got);
                    }
                    // a `browser:` workload's screenshots (Milestone 254): one per step
                    if s.argv.join(" ").contains("HYDO_FAKE_SHOTS") {
                        let dir = "/tmp/hydo/web/shots";
                        for i in f..t2 {
                            let file = format!("step-{i}-1.png");
                            self.world.files.insert(
                                format!("{dir}/{file}"),
                                format!("\u{89}PNG step {i} {}", "x".repeat(2000 * i as usize)),
                            );
                            self.world
                                .files
                                .entry(format!("{dir}/index.jsonl"))
                                .or_default()
                                .push_str(&format!(
                                    "{{\"file\":\"{file}\",\"test\":\"step {i}\",\"url\":\"/\",\"why\":\"end of test\"}}\n"
                                ));
                        }
                        // Milestone 264: a recording larger than a run copies out, listed first
                        if s.argv.join(" ").contains("HYDO_FAKE_BIG_SHOT") && f == 0 {
                            let file = "walk-step-0.webm";
                            self.world.files.insert(
                                format!("{dir}/{file}"),
                                "v".repeat(hydo_control::schedule::screens::MAX_BYTES + 1),
                            );
                            let index = self
                                .world
                                .files
                                .entry(format!("{dir}/index.jsonl"))
                                .or_default();
                            *index = format!(
                                "{{\"file\":\"{file}\",\"test\":\"walk step 0\",\"url\":\"\",\"why\":\"the video\"}}\n{index}"
                            );
                        }
                    }
                    // Milestone 334: a walk's filmstrip (two frames a step) and a trace of each step,
                    // which the controller copies only when the run fails
                    if s.argv.join(" ").contains("HYDO_FAKE_FILM") {
                        let dir = "/tmp/hydo/web/shots";
                        for i in f..t2 {
                            for k in 0..2 {
                                let file = format!("film-{i}-{k:03}.jpg");
                                self.world
                                    .files
                                    .insert(format!("{dir}/{file}"), format!("JPG {i}.{k}"));
                                self.world
                                    .files
                                    .entry(format!("{dir}/film.jsonl"))
                                    .or_default()
                                    .push_str(&format!(
                                        "{{\"step\":{i},\"k\":{k},\"file\":\"{file}\",\"what\":\"click button\",\"url\":\"/\",\"notes\":[],\"bytes\":7}}\n"
                                    ));
                            }
                            let trace = format!("walk-step-{i}.trace.zip");
                            self.world
                                .files
                                .insert(format!("{dir}/{trace}"), format!("PK trace {i}"));
                            self.world
                                .files
                                .entry(format!("{dir}/index.jsonl"))
                                .or_default()
                                .push_str(&format!(
                                    "{{\"file\":\"{trace}\",\"test\":\"walk step {i}\",\"url\":\"\",\"why\":\"the trace\",\"only\":\"failed\",\"step\":{i}}}\n"
                                ));
                        }
                    }
                    let dur = 10 + 30 * t2.saturating_sub(f);
                    self.emit(
                        t + dur,
                        Self::exit_ev(&h, id, status, Self::timeout_sig(status)),
                    );
                    if h == "workload" {
                        // scripted exits during the workload (M134)
                        for d in std::mem::take(&mut self.world.deferred) {
                            match d.trigger {
                                Trigger::Workload(n) => {
                                    self.emit(t + n, Self::exit_ev(&d.h, d.spawn, d.status, None))
                                }
                                _ => self.world.deferred.push(d),
                            }
                        }
                    }
                } else if h == "carry-list" {
                    // Milestone 528 (tentative number): `busybox find <paths> -type f` into its
                    // output file, the files of the world under each path in name order
                    let roots: Vec<String> = s
                        .argv
                        .iter()
                        .skip(2)
                        .take_while(|a| a.as_str() != "-type")
                        .cloned()
                        .collect();
                    let mut out = String::new();
                    for r in &roots {
                        let mut hit = false;
                        for f in self.world.files.keys() {
                            if f == r || f.starts_with(&format!("{r}/")) {
                                out.push_str(&format!("{f}\n"));
                                hit = true;
                            }
                        }
                        if !hit {
                            out.push_str(&format!("find: {r}: No such file or directory\n"));
                        }
                    }
                    if let Some(o) = &s.stdout {
                        self.world.files.insert(o.clone(), out);
                    }
                    self.emit(t + 3, Self::exit_ev(&h, id, 0, None));
                } else if h == "show" {
                    // Milestone 399: the pass that opens the pages after a power cut ends at once
                    self.emit(t + 6, Self::exit_ev(&h, id, 0, None));
                } else if h.starts_with("setup:") || h == "provision" {
                    let bad = self.h(&[&h, "fails"]).is_multiple_of(41);
                    self.emit(t + 6, Self::exit_ev(&h, id, if bad { 1 } else { 0 }, None));
                } else if let Some(x) = scripted_exit(&s.argv, starts) {
                    // a scripted exit (M134), or none for this start
                    let recovery = self.salt.ends_with(" recovery");
                    match x {
                        Some((Trigger::Spawn(n), st)) => {
                            self.emit(t + n, Self::exit_ev(&h, id, st, None))
                        }
                        Some((Trigger::Recovery(n), st)) if recovery => {
                            self.emit(t + n, Self::exit_ev(&h, id, st, None))
                        }
                        Some((Trigger::Recovery(_), _)) | None => {}
                        Some((trigger, status)) => self.world.deferred.push(Deferred {
                            h: h.clone(),
                            spawn: id,
                            trigger,
                            status,
                        }),
                    }
                } else if self
                    .h(&[&h, "crash", &starts.to_string()])
                    .is_multiple_of(23)
                {
                    // a service that dies on its own a little later
                    self.emit(t + 40, Self::exit_ev(&h, id, 1, None));
                }
            }
            Command::Signal(sg) => {
                let Some(p) = self.world.procs.get(&sg.h).cloned() else {
                    return refuse(self, ErrCode::NoSuchHandle, "no such handle");
                };
                if !p.running {
                    return refuse(self, ErrCode::NotRunning, "not running");
                }
                match sg.sig {
                    Sig::Kill => self.finish(&sg.h, p.spawn, t + 2, 137, Some(9)),
                    // Milestone 238: a process ends at SIGTERM (an upgrade's stop), unless its
                    // command says HYDO_FAKE_IGNORE_TERM (then the grace period's SIGKILL ends it)
                    Sig::Term if !p.ignore_term => {
                        self.finish(&sg.h, p.spawn, t + 5, 143, Some(15))
                    }
                    Sig::Stop => self.world.procs.get_mut(&sg.h).unwrap().stopped = true,
                    Sig::Cont => self.world.procs.get_mut(&sg.h).unwrap().stopped = false,
                    _ => {}
                }
                self.emit(
                    at,
                    Msg::Reply(
                        id,
                        Reply::Signal(SignalOk {
                            procs: 1,
                            stopped: None,
                        }),
                    ),
                );
            }
            Command::Qlen(q) => {
                let packets = self.qlen(&q.dev);
                self.emit(at, Msg::Reply(id, Reply::Qlen(QlenOk { packets })));
            }
            Command::Freeze(f) => self.freeze(id, at, f),
            Command::Unfreeze(_) => self.unfreeze(id, at),
            other => refuse(
                self,
                ErrCode::UnknownOp,
                &format!("the fake does not do {}", other.name()),
            ),
        }
    }

    /// The realtime clock now: the value it was set to, plus the virtual time since.
    fn realtime(&self) -> i64 {
        self.world.clock + (self.t.saturating_sub(self.world.clock_t) * 25 / 1000) as i64
    }

    /// One attempt of an `eventually` check (`$BB timeout <within+1> $BB sh -c "<check>"`):
    /// (duration, exit status, output). A check needs a few attempts before it holds; one in
    /// seven never holds; an attempt now and then succeeds only after the deadline or hangs
    /// until busybox timeout ends it (status 143).
    fn live_attempt(&mut self, argv: &[String]) -> (u64, u32, String) {
        let limit: u64 = argv.get(2).and_then(|x| x.parse().ok()).unwrap_or(1);
        let script = argv.get(6).cloned().unwrap_or_default();
        let k = self
            .world
            .evals
            .entry(format!("live:{script}"))
            .or_default();
        *k += 1;
        let k = *k;
        let need = self.h(&["need", &script]) % 7;
        let r = self.h(&["live", &script, &k.to_string()]);
        // Milestone 328: a check that never holds, for the tests of an exit budget used up
        let ok = need != 6
            && k > need
            && !script.contains("HYDO_FAKE_NEVER")
            && !script.contains("HYDO_FAKE_DECIDED");
        let mut dur = 4 + r % 30;
        let mut status = if ok {
            0
        } else if r.is_multiple_of(5) {
            2
        } else {
            1
        };
        if ok && self.h(&["late", &script, &k.to_string()]).is_multiple_of(9) {
            dur = (limit - 1) * 40 + 20;
        }
        if r.is_multiple_of(31) {
            dur = limit * 40 + 100;
        }
        if dur > limit * 40 {
            dur = limit * 40;
            status = 143;
        }
        let pending = if status == 0 { 0 } else { k % 5 + 1 };
        // Milestone 432 (tentative number): a check that says its failure is decided
        if script.contains("HYDO_FAKE_DECIDED") {
            return (
                dur,
                1,
                "rows lost\nHYDO-DECIDED: the rows are gone for good\n".into(),
            );
        }
        let out = match self.h(&["lform", &script, &status.to_string()]) % 4 {
            0 => format!("pending={pending}\n"),
            1 => format!("checked \"k\"\tpending={pending}"),
            2 if status == 0 => "HYDO-ORACLE: OK all resolved\n".to_string(),
            2 => format!("HYDO-ORACLE: VIOLATION {pending} pending\n"),
            _ => String::new(),
        };
        (dur, status, out)
    }

    /// The process under `h` (spawn `id`) exits at `at`: it is dying from now (no longer alive
    /// for a probe or pgrep), and it is reaped -- its handle free again -- when its exit line is
    /// written, as in the real agent.
    /// Milestone 305: the relays armed for `event` kill their service now.
    fn relay_fires(&mut self, event: &str, at: u64) {
        for i in 0..self.world.relays.len() {
            let r = self.world.relays[i].clone();
            if r.fired || !r.on || r.event != event {
                continue;
            }
            if r.left > 1 {
                self.world.relays[i].left -= 1;
                continue;
            }
            self.world.relays[i].fired = true;
            match self.world.procs.get(&r.svc).cloned() {
                Some(p) if p.running && !p.dying => {
                    self.emit(
                        at,
                        Msg::Kernel(format!("HYDO-KILLNOW {} killed {} 2", r.name, r.svc)),
                    );
                    self.finish(&r.svc, p.spawn, at + 1, 137, Some(9));
                }
                _ => self.emit(
                    at,
                    Msg::Kernel(format!("HYDO-KILLNOW {} none {}", r.name, r.svc)),
                ),
            }
        }
    }

    fn finish(&mut self, h: &str, id: u64, at: u64, status: u32, sig: Option<u32>) {
        if let Some(p) = self.world.procs.get_mut(h) {
            if p.spawn == id {
                if p.dying {
                    return;
                }
                p.dying = true;
            }
        }
        // a process already on its way out (a crash or the end of a call) exits once
        let exiting = self
            .pending
            .iter()
            .any(|p| matches!(&p.msg, Msg::Event(Event::Exit(e)) if e.h == h && e.id == id));
        if !exiting {
            self.emit(at.max(self.t + 1), Self::exit_ev(h, id, status, sig));
        }
    }

    fn reap(&mut self, m: &Msg) {
        self.net_deliver(m);
        if let Msg::Event(Event::Exit(e)) = m {
            if let Some(p) = self.world.procs.get_mut(&e.h) {
                if p.spawn == e.id {
                    p.running = false;
                }
            }
        }
    }

    /// `HYDO_FAKE_NEEDS=<h>[@<start>]` in a check (M134): it holds once the engine's "go" is 60
    /// units past and the process under `h` runs (its `start`-th process or a later one): a
    /// worker that must be up after the faults to count.
    fn needs(&self, script: &str) -> Option<(u64, u32, String)> {
        let w = script
            .split("HYDO_FAKE_NEEDS=")
            .nth(1)?
            .split_whitespace()
            .next()?;
        let (h, min) = match w.split_once('@') {
            Some((h, k)) => (h, k.parse::<u64>().unwrap_or(1)),
            None => (w, 1),
        };
        let up = self
            .world
            .procs
            .get(h)
            .is_some_and(|p| p.running && !p.dying && p.starts >= min);
        let late = self.world.go_t.is_some_and(|g| self.t >= g + 60);
        Some(if up && late {
            (4, 0, format!("HYDO-ORACLE: OK {h} counted everything\n"))
        } else if up {
            (4, 1, format!("{h} has not counted yet\n"))
        } else {
            (4, 1, format!("{h} is down: nothing counted\n"))
        })
    }

    /// A file of the guest as the conversation left it ("" when there is none).
    pub fn world_file(&self, path: &str) -> String {
        self.world.files.get(path).cloned().unwrap_or_default()
    }

    pub fn state(&self) -> VmState {
        VmState {
            t: self.t,
            seq: self.seq,
            ord: self.ord,
            last_reply: self.last_reply,
            world: self.world.clone(),
            pending: self.pending.clone(),
        }
    }
}

impl Fake {
    /// The next stop as the engine reaches it (every stop, also those `QUIET` skips).
    fn one_stop(&mut self) -> Result<LinkNext, LinkError> {
        let why = match self.first.take() {
            Some(w) => w,
            None => {
                self.t += self.cadence;
                Why::Cadence
            }
        };
        self.n += 1;
        if self.n > self.max_stops {
            return Err(LinkError(format!(
                "the fake stopped {} times: a hang",
                self.n
            )));
        }
        if self.end_at.is_some_and(|e| self.n >= e) {
            return Ok(LinkNext::Done(
                "RESULT run fp=0000000000000001 wfp=0000000000000002 secs=0.1 \
                 verdict=ERROR check: exit budget exhausted"
                    .into(),
            ));
        }
        self.pending.sort_by_key(|p| (p.at, p.ord));
        let k = self.pending.iter().take_while(|p| p.at <= self.t).count();
        let mut due: Vec<Pending> = self.pending.drain(..k).collect();
        self.dark = self.dark_at.is_some_and(|d| self.t >= d);
        if self.dark {
            let agent = self.dark_agent;
            due.retain(|p| !agent && !matches!(p.msg, Msg::Event(Event::Exit(_) | Event::Done(_))));
        }
        let mut lines = Vec::new();
        for p in due {
            self.reap(&p.msg);
            lines.push(self.line_of(&p.msg));
            self.delivered.push(Delivered {
                n: self.n,
                msg: p.msg,
            });
        }
        Ok(LinkNext::Stop {
            stop: StopInfo {
                n: self.n,
                at: self.t,
                why,
                seen: 0,
            },
            lines,
        })
    }
}

impl Link for Fake {
    fn next_stop(&mut self) -> Result<LinkNext, LinkError> {
        loop {
            match self.one_stop()? {
                // Milestone 467: after QUIET a cadence stop with nothing is not reported
                LinkNext::Stop { stop, lines }
                    if self.quiet && lines.is_empty() && stop.why == Why::Cadence && !self.dark =>
                {
                    self.skipped += 1;
                }
                next => {
                    self.quiet = false;
                    return Ok(next);
                }
            }
        }
    }

    fn cont_quiet(&mut self) -> Result<(), LinkError> {
        self.quiet = true;
        Ok(())
    }

    fn send(&mut self, at: u64, bytes: &[u8]) -> Result<u64, LinkError> {
        if at > self.t {
            return Err(LinkError("the fake types every send at once".into()));
        }
        self.next_send += 1;
        self.command(bytes);
        Ok(self.next_send)
    }

    fn ack(&mut self, send: u64) -> Result<(), LinkError> {
        if send == 0 || send > self.next_send {
            return Err(LinkError(format!("ack of an unknown send {send}")));
        }
        Ok(())
    }

    fn snap(&mut self, name: &str) -> Result<(), LinkError> {
        let s = self.state();
        self.snaps.insert(name.into(), s);
        Ok(())
    }

    fn engine(&mut self, a: &EngineAction) -> Result<(), LinkError> {
        self.engine_actions.push((self.n, a.clone()));
        if *a == EngineAction::DiskFaultsOff {
            // "go": the scripted exits that wait for it (M134), of processes still running
            self.world.go_t = Some(self.t);
            let t = self.t;
            for d in std::mem::take(&mut self.world.deferred) {
                match d.trigger {
                    Trigger::Go(n) => {
                        let live = self
                            .world
                            .procs
                            .get(&d.h)
                            .is_some_and(|p| p.spawn == d.spawn && p.running && !p.dying);
                        if live {
                            self.emit(t + n, Self::exit_ev(&d.h, d.spawn, d.status, None));
                        }
                    }
                    _ => self.world.deferred.push(d),
                }
            }
        }
        Ok(())
    }

    fn cont(&mut self) -> Result<(), LinkError> {
        Ok(())
    }

    fn end(&mut self, e: &Ending) -> Result<String, LinkError> {
        self.ended = Some(e.clone());
        Ok(format!("RESULT fake at={} stops={}", self.t, self.n))
    }

    fn disk_dark(&self) -> bool {
        self.dark
    }

    fn engine_cut(&self) -> bool {
        self.cut_at_go
            && self
                .engine_actions
                .last()
                .is_some_and(|(_, a)| *a == EngineAction::DiskFaultsOff)
    }
}
